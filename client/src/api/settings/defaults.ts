// api/settings/defaults.ts
// Default settings objects — must mirror Rust backend defaults exactly

import type { PhysicsSettings, QualityGateSettings, SemanticForceSettings } from './types';
import semanticDoc from '../../features/control-center/registry/semanticFields.json';
import physicsDoc from '../../features/control-center/registry/physicsFields.json';
import headsetDoc from '../../features/control-center/registry/headsetFields.json';
import { PHYSICS_FIELD_DEFAULTS } from '../../features/control-center/registry/physicsSettings';

/**
 * Defaults of the physics `semantic` group, taken from the document the Rust definition emits
 * (so a client-side reset can never disagree with the server's defaults, and nothing here is
 * typed in by hand).
 */
export function semanticDefaults(): SemanticForceSettings {
  const out: SemanticForceSettings = {};
  for (const row of (semanticDoc as { fields: { path: string; default: number | boolean }[] }).fields) {
    const [group, field] = row.path.split('.');
    (out[group] ??= {})[field] = row.default;
  }
  return out;
}

// =====================================================================
// Physics defaults
// =====================================================================
/** The server's own defaults, from the document its settings table emits. */
export const DEFAULT_PHYSICS_SETTINGS: Partial<PhysicsSettings> = {
  ...(PHYSICS_FIELD_DEFAULTS as Partial<PhysicsSettings>),
  autoPause: physicsDoc.autoPause as PhysicsSettings['autoPause'],
  semantic: semanticDefaults(),
};

// =====================================================================
// Visual effect defaults (used when API doesn't provide them)
// =====================================================================
export const DEFAULT_GLOW_SETTINGS = {
  enabled: true,
  intensity: 0.5,
  radius: 0.3,
  threshold: 0.3,
  baseColor: '#ffffff',
  opacity: 1.0,
  pulseSpeed: 1.0,
  flowSpeed: 0.5,
  // emission of a tube at rest; drawn as stored
  edgeEmission: 0.0045,
};

/** The server's `RenderingSettings` defaults, for the frames before its document arrives. */
export const DEFAULT_LIGHTS = {
  ambientLightIntensity: 0.5,
  directionalLightIntensity: 0.4,
};

/** The edges' glass; the nodes have none (ADR-2273). */
export const DEFAULT_GEM_MATERIAL = {
  ior: 2.42,
};

export const DEFAULT_SCENE_EFFECTS = {
  enabled: true,
  particleCount: 128,
  particleOpacity: 0.3,
  particleDrift: 0.5,
  particleColor: '#6680E6',
  wispsEnabled: true,
  wispCount: 32,
  wispOpacity: 0.4,
  wispDriftSpeed: 1.0,
  wispColor: '#668FCC',
  fogEnabled: false,
  fogOpacity: 0.05,
  atmosphereResolution: 128,
};

export const DEFAULT_CLUSTER_HULLS = {
  // ADR-031 D6: the hull layer renders ONLY server-provided clusters. Enabled by
  // default so correct server clusters draw hulls; the JS spatial-grid fallback
  // is a separate opt-in (spatialFallback, default off) and never fabricates hulls.
  enabled: true,
  // The outline carries the shape; the fill only tints what is inside. Without
  // an outline 0.12 was invisible at the auto-fit zoom, and the 0.25 that fixed
  // it hid the nodes, so the two go together.
  opacity: 0.08,
  outlineOpacity: 0.8,
  padding: 0.15,
  updateInterval: 30,
  maxHulls: 32,
  slabThickness: 35,
  // ADR-031 D6: opt-in fabricated spatial-grid hulls. Default OFF — when server
  // clusters are absent, show an empty state, never a fabricated grid.
  spatialFallback: false,
  // ADR-031 D6: opt-in Louvain-community hulls. Default OFF — community_id is
  // real but optimised for modularity not spatial locality, so its hulls overlap
  // into a blob. The honest default community signal is per-node colour
  // (nodes.colorScheme: 'community'); enable this only when you want the volumes.
  communityFallback: false,
  // ADR-2206: labels at community core centroids (on); bridge highlighting (off).
  labelsEnabled: true,
  bridgesEnabled: false,
};

// ADR-031 D6: ship qualityGates defaults so correct server analytics render by
// default. Absent defaults made the whole analytics subsystem invisible.
export const DEFAULT_QUALITY_GATES: QualityGateSettings = {
  gpuAcceleration: true,
  layoutMode: 'force-directed',
  showAnomalies: true,
  showCentrality: true,
  showSSSP: false,
  ruvectorEnabled: false,
  minFpsThreshold: 30,
  autoAdjust: true,
  ontologyReasoning: true,
  materialiseDomainRoots: true,
  materialiseInferredEdges: true,
};

export const DEFAULT_PROVENANCE_SETTINGS = {
  showAttribution: false,
  enableTimeline: false,
  diffMode: false,
  showFooting: false,
};

export const DEFAULT_EMBEDDING_CLOUD = {
  // Off by default: the RuVector memory cloud fills the scene with a second
  // 50k-point field that obscures the graph itself at rest (operator call,
  // 2026-07-17 — 'to get a clear view'). Opt in via Atmosphere → Embedding Cloud.
  enabled: false,
  // point diameter in the cloud's own units
  pointSizeInCloud: 1.5,
  opacity: 0.12,
  colorBy: 'namespace' as const,
  // radians per second
  rotationRate: 0.03,
  maxPoints: 50000,
  // radius of the cloud, counted in radii of the graph
  radiusInGraphs: 10,
  trajectoryView: 'canopy' as const,
  routeGlow: 1.2,
  playbackSpeed: 1,
  showRejected: true,
  dimOffRoute: 0.75,
  learningEnabled: true,
  learningTargetRecall: 0.9,
  learningRate: 0.2,
  cinematic: false,
};

// ADR-2271: from the document the Rust definition emits; the headset loads the same one.
export const DEFAULT_HEADSET: Record<string, number> = Object.fromEntries(
  headsetDoc.fields.map((row) => [row.key, row.default]),
);

// ADR-2179..2186 graph-view overview. Client-only, persisted in the opaque
// `visual` blob under `graphView`; the render/explore/menu lanes consume it.
export const DEFAULT_GRAPH_VIEW = {
  // ADR-2180 D1: the default fit frames the knowledge body only.
  fitTarget: 'knowledge' as 'knowledge' | 'graphs' | 'scene',
  overviewEdges: {
    enabled: true,
    widthPx: 1,
    maxWidthPx: 3,
    opacity: 0.6,
    // ADR-2181 D2: cosmos.gl's linkVisibilityDistanceRange [50, 150] and
    // linkVisibilityMinTransparency 0.25.
    fadeNearPx: 50,
    fadeFarPx: 150,
    minOpacity: 0.25,
    capacity: 'auto' as 'auto' | number,
    glassAtCloseZoom: true,
  },
  nodes: {
    spriteSizePx: 4,
    // ADR-2182 D2. The focus-body fit (ADR-2180) of one graph of robust radius
    // LIVE_GRAPH_RADIUS = 152 (triLayout.ts) at fov 75° sits at about
    // 152 / tan(37.5°) ≈ 200 world units. A sphere of radius r at distance d
    // covers ≈ 704·r/d px on a 1080 px viewport. The smallest knowledge gem is
    // computeNodeScale 1 × its stored size 1.0 = 1.0 world unit, so it reaches 8 px
    // (twice the 4 px sprite, where gem facets start to read) at d ≈ 88. At 90
    // the fit frame is all sprites and every gem drawn is at least ~8 px.
    gemLodDistance: 90,
    // ADR-2182 D4: glow only on selected / hovered / search hits.
    bloomScope: 'emphasis' as 'emphasis' | 'scene' | 'off',
  },
  explore: {
    // 'scheme' = DEFAULT_NODE_ENCODER under nodes.colorScheme (today's look); a column name is column-driven.
    colorBy: 'scheme',
    sizeBy: 'none',
    showLegend: true,
    // ADR-2189 §5: filters grey out; true removes filtered nodes instead (useGraphFiltering).
    hideFiltered: false,
    // ADR-2183 D3: cosmos.gl linkGreyoutOpacity 0.1.
    greyoutOpacity: 0.1,
    greyoutMix: 0.65,
  },
  labels: {
    // ADR-2186 D1 tiers: overview, dynamic (viewport), selection.
    budget: 40,
    dynamicBudget: 40,
    selectedBudget: 100,
    fontPx: 13,
  },
};

export const DEFAULT_ANIMATION_SETTINGS = {
  enableNodeAnimations: true,
  selectionWaveEnabled: true,
  pulseEnabled: true,
  pulseSpeed: 1.0,
  // radians per second
  waveRate: 3.0,
};

export const DEFAULT_INTERACTION_SETTINGS = {
  selectionHighlightColor: '#ffff00',
};

export const DEFAULT_NODES_SETTINGS = {
  baseColor: '#4a6fa5',
  // ADR-031 D6: default to 'community' so the live Louvain partition renders out
  // of the box. Nodes the server left unclustered (community_id 0) fall through
  // to per-type colouring in computeColor, so the default is never all-grey.
  colorScheme: 'community' as 'type' | 'domain' | 'base' | 'community' | 'cluster' | 'centrality' | 'sssp' | 'cycles',
  metalness: 0.1,
  opacity: 1.0,
  roughness: 0.6,
  nodeSize: 0.4,
  largestSetSize: 1.0,
  quality: 'high' as const,
  nodeTypeVisibility: {
    knowledge: true,
    ontology: true,
    agent: true,
  }
};

export const DEFAULT_EDGES_SETTINGS = {
  baseWidth: 0.1,
  enableArrows: false,
  opacity: 0.15,
  quality: 'high' as const,
  flowSpeed: 1.0,
  glowStrength: 0.3,
};

export const DEFAULT_LABELS_SETTINGS = {
  enableLabels: true,
  textColor: '#F2F5F8',
  textPadding: 0.3,
  showMetadata: true,
  maxWidthEm: 12.5
};

export const DEFAULT_GRAPH_TYPE_VISUALS = {
  knowledgeGraph: {
    metalness: 0.6,
    roughness: 0.15,
    // emission of a gem at rest, and how much its pulse adds
    gemGlow: 0.375,
    gemPulse: 0.1,
    authorityScaleFactor: 0.5,
    connectionInfluence: 0.4,
    nodeSize: 1.0,
    // File-attention heat: knowledge/ontology nodes glow as agents touch them
    // (0x23), decaying with this half-life (seconds). Consumed by GemNodes.
    attentionHeatEnabled: true,
    attentionHeatHalfLife: 20,
  },
  ontology: {
    glowStrength: 1.8,
    hierarchyScaleFactor: 0.15,
    minScale: 0.4,
    instanceCountInfluence: 0.1,
  },
  agent: {
    workloadInfluence: 0.3,
    tokenRateInfluence: 100,
    tokenRateCap: 0.5,
    // Action-beam (0x23) styling consumed by TransientBeamsLayer via GraphManager.
    beamRadius: 0.35,
    beamOpacity: 0.85,
    // Motion-trail ribbons behind each agent (AgentOverlay → AgentTrail). Client-only.
    showTrails: true,
    trailLength: 24,
    // Nameplate LOD (W3D): declutter dense swarms — full nameplate only close in
    // or hovered/selected/queen, name-only mid-range, hidden far, with hysteresis.
    nameplateLod: true,
    nameplateFullDistance: 40,
  },
};
