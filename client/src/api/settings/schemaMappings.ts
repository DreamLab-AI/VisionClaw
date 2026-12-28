// api/settings/schemaMappings.ts
// Path mapping: client dot-notation paths → API endpoints and visual blob keys
// Also houses the transform from flat API response to nested client structure

import type { AllSettings, PhysicsSettings, ConstraintSettings, RenderingSettings, NodeFilterSettings } from './types';
import { fillNewKeys } from './convertVisual';
import { NODE_FILTER_DEFAULTS } from '../../features/graph/explore/nodeFilter';
import {
  DEFAULT_GLOW_SETTINGS,
  DEFAULT_GRAPH_TYPE_VISUALS,
  DEFAULT_GEM_MATERIAL,
  DEFAULT_SCENE_EFFECTS,
  DEFAULT_CLUSTER_HULLS,
  DEFAULT_EMBEDDING_CLOUD,
  DEFAULT_GRAPH_VIEW,
  DEFAULT_HEADSET,
  DEFAULT_ANIMATION_SETTINGS,
  DEFAULT_INTERACTION_SETTINGS,
  DEFAULT_NODES_SETTINGS,
  DEFAULT_EDGES_SETTINGS,
  DEFAULT_LABELS_SETTINGS,
  DEFAULT_QUALITY_GATES,
} from './defaults';

// ============================================================================
// Deep merge helper — stored server values win over local defaults
// ============================================================================

export function deepMergeVisual(
  defaults: Record<string, unknown>,
  stored: Record<string, unknown>
): Record<string, unknown> {
  const result = { ...defaults };
  for (const [key, value] of Object.entries(stored)) {
    if (
      value && typeof value === 'object' && !Array.isArray(value) &&
      result[key] && typeof result[key] === 'object' && !Array.isArray(result[key])
    ) {
      result[key] = deepMergeVisual(
        result[key] as Record<string, unknown>,
        value as Record<string, unknown>
      );
    } else {
      result[key] = value;
    }
  }
  return result;
}

// ============================================================================
// Transform flat API response → nested client structure
// ============================================================================

export function transformApiToClientSettings(
  apiResponse: AllSettings
): Record<string, unknown> {
  // Before the defaults go under it: a missing new key must be seen as missing.
  const v = structuredClone(apiResponse.visual || {}) as Record<string, Record<string, unknown>>;
  fillNewKeys(v);
  const vGraphs = (v.graphs || {}) as Record<string, Record<string, unknown> | undefined>;
  // The stale `logseq` subtree of visual.graphs is not read.
  const knowledgeTweening = vGraphs.knowledge?.tweening;
  return {
    visualisation: {
      // The server RenderingSettings document wins for the keys it owns; the keys it has no
      // field for (agentColors, maxEdgesCeiling, softwareFallback) are kept
      // in the visual bucket under `rendering` (see routeRenderingPath).
      rendering: deepMergeVisual(
        (v.rendering || {}) as Record<string, unknown>,
        (apiResponse.rendering || {}) as unknown as Record<string, unknown>,
      ),
      glow: deepMergeVisual(DEFAULT_GLOW_SETTINGS, v.glow || {}),
      graphTypeVisuals: deepMergeVisual(DEFAULT_GRAPH_TYPE_VISUALS, v.graphTypeVisuals || {}),
      gemMaterial: deepMergeVisual(DEFAULT_GEM_MATERIAL, v.gemMaterial || {}),
      sceneEffects: deepMergeVisual(DEFAULT_SCENE_EFFECTS, v.sceneEffects || {}),
      clusterHulls: deepMergeVisual(DEFAULT_CLUSTER_HULLS, v.clusterHulls || {}),
      embeddingCloud: deepMergeVisual(DEFAULT_EMBEDDING_CLOUD, v.embeddingCloud || {}),
      graphView: deepMergeVisual(DEFAULT_GRAPH_VIEW, v.graphView || {}),
      headset: deepMergeVisual(DEFAULT_HEADSET, v.headset || {}),
      animations: deepMergeVisual(DEFAULT_ANIMATION_SETTINGS, v.animations || {}),
      interaction: deepMergeVisual(DEFAULT_INTERACTION_SETTINGS, v.interaction || {}),
      graphs: {
        knowledge: {
          ...(knowledgeTweening && typeof knowledgeTweening === 'object' ? { tweening: knowledgeTweening } : {}),
          physics: apiResponse.physics || {},
          nodes: deepMergeVisual(DEFAULT_NODES_SETTINGS, v.nodes || {}),
          edges: deepMergeVisual(DEFAULT_EDGES_SETTINGS, v.edges || {}),
          labels: deepMergeVisual(DEFAULT_LABELS_SETTINGS, v.labels || {})
        }
      }
    },
    system: {
      debug: {
        enabled: false,
        enableDataDebug: false,
        enableWebsocketDebug: false,
        logBinaryHeaders: false,
        logFullJson: false
      },
      persistSettings: true
    },
    xr: {
      enabled: false,
      mode: 'inline' as const,
      enableHandTracking: false,
      enableHaptics: false,
      quality: 'medium' as const
    },
    auth: {
      provider: 'nostr' as const,
    },
    // ADR-031 D6: merge defaults UNDER the server response so a partial
    // qualityGates payload still ships render-by-default values (and the new
    // showCentrality / showSSSP gates) rather than dropping every default.
    qualityGates: { ...DEFAULT_QUALITY_GATES, ...(apiResponse.qualityGates || {}) },
    nodeFilter: {
      // The shipped defaults (explore/nodeFilter.ts NODE_FILTER_DEFAULTS, mirrored
      // by NodeFilterSettings::default()); the persisted server document wins.
      ...NODE_FILTER_DEFAULTS,
      ...(apiResponse.nodeFilter || {}),
    }
  };
}

// ============================================================================
// Path routing helpers
// ============================================================================

/**
 * Returns true when the client path should be routed to /api/settings/visual.
 * Excludes paths already handled by dedicated endpoints (rendering, physics).
 */
/**
 * The keys of the server's RenderingSettings struct (crates/visionclaw-domain
 * config/visualisation.rs). PUT /api/settings/rendering deserialises into that struct,
 * so any other key is silently dropped by serde; those go to the visual bucket instead.
 */
export const SERVER_RENDERING_KEYS: ReadonlySet<string> = new Set([
  'ambientLightIntensity', 'backgroundColor', 'directionalLightIntensity',
  'enableAmbientOcclusion', 'enableAntialiasing', 'enableShadows', 'environmentIntensity',
  'shadowMapSize', 'shadowBias', 'context',
]);

/**
 * Per-device performance budgets: browser-only. They tune this machine's GPU and CPU, so
 * a shared server value would let one weak laptop set them for every viewer.
 */
export const DEVICE_LOCAL_RENDERING_KEYS: ReadonlySet<string> = new Set([
  'maxEdgesCeiling', 'softwareFallback',
]);

const isDeviceLocalRenderingPath = (path: string): boolean =>
  path.startsWith('visualisation.rendering.')
  && DEVICE_LOCAL_RENDERING_KEYS.has(path.slice('visualisation.rendering.'.length).split('.')[0]);

/**
 * Maps of the visual document whose keys may be absent ("not set"). The server deletes one of
 * their keys (`UNSETTABLE_VISUAL_MAPS` in settings_routes.rs) and, where it stores the map, the
 * map as a whole is what the server says it is.
 */
export const UNSETTABLE_MAPS: readonly string[] = ['visualisation.rendering.agentColors'];

export const isUnsettablePath = (path: string): boolean =>
  UNSETTABLE_MAPS.some((map) => path.startsWith(`${map}.`) && !path.slice(map.length + 1).includes('.'));

/** True for a `visualisation.rendering.<key>` path the server rendering document stores. */
export function isServerRenderingPath(path: string): boolean {
  if (!path.startsWith('visualisation.rendering.')) return false;
  const rest = path.slice('visualisation.rendering.'.length);
  return !rest.includes('.') && SERVER_RENDERING_KEYS.has(rest);
}

/** The server bucket a client path is written to, or null for browser-only paths. */
export function serverBucketForPath(path: string): 'physics' | 'rendering' | 'qualityGates' | 'nodeFilter' | 'constraints' | 'visual' | null {
  if (path.startsWith('visualisation.graphs.') && path.includes('.physics.')) return 'physics';
  if (path.startsWith('visualisation.rendering.')) {
    if (isDeviceLocalRenderingPath(path)) return null;
    return isServerRenderingPath(path) ? 'rendering' : 'visual';
  }
  if (path.startsWith('qualityGates.')) return 'qualityGates';
  if (path.startsWith('nodeFilter.')) return 'nodeFilter';
  if (path.startsWith('constraints.')) return 'constraints';
  return isVisualSettingsPath(path) ? 'visual' : null;
}

export function isVisualSettingsPath(path: string): boolean {
  if (path.startsWith('visualisation.rendering.')) return !isServerRenderingPath(path) && !isDeviceLocalRenderingPath(path);
  if (path.startsWith('visualisation.rendering')) return false;
  if (path.startsWith('visualisation.graphs.') && path.includes('.physics')) return false;
  if (path.startsWith('visualisation.')) return true;
  return false;
}

/**
 * Convert a client settings path to its key within the visual blob stored on the server.
 *
 * Mappings:
 *   visualisation.graphs.knowledge.nodes.X  → nodes.X   (retired `logseq` mapped on receive)
 *   visualisation.graphs.knowledge.edges.X  → edges.X
 *   visualisation.graphs.knowledge.labels.X → labels.X
 *   visualisation.<category>.X           → <category>.X
 */
export function toVisualKey(path: string): string {
  // Receive-side shim: a path built from persisted browser state may still use
  // the retired `logseq` segment; map it onto `knowledge`. The server has
  // rejected `logseq` since ADR-2115, and the mapped path is what gets sent.
  const p = path.startsWith('visualisation.graphs.logseq.')
    ? path.replace('visualisation.graphs.logseq.', 'visualisation.graphs.knowledge.')
    : path;
  for (const bucket of ['nodes', 'edges', 'labels'] as const) {
    const prefix = `visualisation.graphs.knowledge.${bucket}`;
    if (p.startsWith(prefix)) return p.replace(prefix, bucket);
  }
  return p.replace('visualisation.', '');
}

/** Build a nested object from a dot-notation path and a leaf value. */
export function setNestedFromDotPath(
  obj: Record<string, unknown>,
  dotPath: string,
  value: unknown
): void {
  const parts = dotPath.split('.');
  let current: Record<string, unknown> = obj;
  for (let i = 0; i < parts.length - 1; i++) {
    if (!(parts[i] in current) || typeof current[parts[i]] !== 'object') {
      current[parts[i]] = {};
    }
    current = current[parts[i]] as Record<string, unknown>;
  }
  current[parts[parts.length - 1]] = value;
}

/** Read a value from a nested object by dot-notation path. */
export function getNestedValue(obj: Record<string, unknown>, path: string): unknown {
  const parts = path.split('.');
  let current: unknown = obj;
  for (const part of parts) {
    if (current === undefined || current === null || typeof current !== 'object') return undefined;
    current = (current as Record<string, unknown>)[part];
  }
  return current;
}

// Re-export empty skeleton used in error fallback. ADR-031 D6: qualityGates
// ships full defaults even on the error path so analytics never silently
// disappear when a settings fetch fails.
export function emptyAllSettings(): AllSettings {
  return {
    physics: {} as PhysicsSettings,
    constraints: {} as ConstraintSettings,
    rendering: {} as RenderingSettings,
    nodeFilter: {} as NodeFilterSettings,
    qualityGates: { ...DEFAULT_QUALITY_GATES },
  };
}

/** Inverse of toVisualKey: a key within the visual blob → the client path it came from. */
export function fromVisualKey(key: string): string {
  const head = key.split('.')[0];
  if (head === 'nodes' || head === 'edges' || head === 'labels') return `visualisation.graphs.knowledge.${key}`;
  return `visualisation.${key}`;
}

function leafPaths(obj: unknown, prefix: string, out: Set<string>): void {
  if (obj && typeof obj === 'object' && !Array.isArray(obj)) {
    for (const [k, v] of Object.entries(obj as Record<string, unknown>)) leafPaths(v, prefix ? `${prefix}.${k}` : k, out);
  } else if (prefix) {
    out.add(prefix);
  }
}

/**
 * The client paths the server actually stores in this response, as opposed to the
 * defaults transformApiToClientSettings fills in. Used at load to decide where the
 * server wins over a value this browser kept.
 */
export function storedClientPaths(apiResponse: AllSettings): Set<string> {
  const out = new Set<string>();
  const visual = new Set<string>();
  leafPaths(apiResponse.visual || {}, '', visual);
  for (const k of visual) if (!k.startsWith('graphs.logseq')) out.add(fromVisualKey(k));
  leafPaths(apiResponse.rendering || {}, 'visualisation.rendering', out);
  leafPaths(apiResponse.physics || {}, 'visualisation.graphs.knowledge.physics', out);
  leafPaths(apiResponse.qualityGates || {}, 'qualityGates', out);
  leafPaths(apiResponse.nodeFilter || {}, 'nodeFilter', out);
  return out;
}
