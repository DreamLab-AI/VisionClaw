// api/settings/endpoints.ts
// Fetch / PUT wrappers for all settings API endpoints

import { unifiedApiClient, type ApiResponse } from '../../services/api/UnifiedApiClient';
import { nostrAuth } from '../../services/nostrAuthService';
import { physicsPatchEntry } from './physicsPatch';
import { createLogger } from '../../utils/loggerConfig';
import type {
  PhysicsSettings,
  ConstraintSettings,
  RenderingSettings,
  NodeFilterSettings,
  QualityGateSettings,
  AllSettings,
  SettingsProfile,
  SaveProfileRequest,
  ProfileIdResponse,
} from './types';
import { DEFAULT_PHYSICS_SETTINGS } from './defaults';
import { GROUP_DATA } from '../../features/control-center/registry/manifest';
import { PHYSICS_PREFIX } from '../../features/control-center/registry/physicsSettings';
import { stripRemovedPaths } from '../../store/settings/retiredPaths';
import {
  transformApiToClientSettings,
  isVisualSettingsPath,
  isUnsettablePath,
  toVisualKey,
  setNestedFromDotPath,
  getNestedValue,
  emptyAllSettings,
  isServerRenderingPath,
  storedClientPaths,
} from './schemaMappings';

const logger = createLogger('settingsApi');

// One attempt per read: the callers that retry (autoSaveManager, the retry manager) do it
// themselves, and a setting changed meanwhile must not wait behind a backoff.
const ONCE = { retries: 0 };

// ============================================================================
// Simple in-memory cache for getAll()
// ============================================================================

let _cachedAllSettings: Record<string, unknown> | null = null;
let _cachedAllTimestamp = 0;
const CACHE_TTL_MS = 2000;
let _storedServerPaths: Set<string> = new Set();
// Concurrent per-section reads share one /api/settings/all (one NIP-98 signature,
// since the server accepts each token once). Cleared on settle: not a cache.
let _inFlightAll: Promise<Record<string, unknown>> | null = null;
let _allGeneration = 0;

/** Drop the cached /api/settings/all copy, so the next read sees the server's current state
 * (a peer's broadcast must not be answered from a copy up to 2 s old). */
export const invalidateSettingsCache = (): void => {
  _cachedAllSettings = null;
  _cachedAllTimestamp = 0;
  _inFlightAll = null;
  _allGeneration++;
};

/** The client paths the last /api/settings/all response actually stored (not defaults). */
export const getStoredServerPaths = (): Set<string> => _storedServerPaths;

// ============================================================================
// Physics
// ============================================================================

export const getPhysics = (): Promise<ApiResponse<PhysicsSettings>> =>
  unifiedApiClient.get('/settings/physics', ONCE);

export const updatePhysics = async (
  settings: Partial<PhysicsSettings>
): Promise<ApiResponse<void>> => {
  logger.debug('[SETTINGS-DIAG] updatePhysics called with:', settings);
  logger.debug('[SETTINGS-DIAG] auth: authenticated=', nostrAuth.isAuthenticated());
  try {
    const current = await unifiedApiClient.get('/settings/physics', ONCE);
    logger.debug('[SETTINGS-DIAG] updatePhysics GET current:', current.status, current.data);
    const currentData = current.data?.data ?? current.data ?? {};
    const merged = { ...currentData, ...settings };
    logger.debug('[SETTINGS-DIAG] updatePhysics PUT merged:', merged);
    const result = await unifiedApiClient.put('/settings/physics', merged);
    logger.debug('[SETTINGS-DIAG] updatePhysics PUT response:', result.status, result.data);
    return result;
  } catch (err) {
    logger.debug('[SETTINGS-DIAG] updatePhysics FAILED:', err);
    throw err;
  }
};

// ============================================================================
// Constraints
// ============================================================================

export const getConstraints = (): Promise<ApiResponse<ConstraintSettings>> =>
  unifiedApiClient.get('/settings/constraints', ONCE);

export const updateConstraints = async (
  settings: Partial<ConstraintSettings>
): Promise<ApiResponse<void>> => {
  const current = await unifiedApiClient.get('/settings/constraints', ONCE);
  const currentData = current.data?.data ?? current.data ?? {};
  const merged = { ...currentData, ...settings };
  return unifiedApiClient.put('/settings/constraints', merged);
};

// ============================================================================
// Rendering
// ============================================================================

export const getRendering = (): Promise<ApiResponse<RenderingSettings>> =>
  unifiedApiClient.get('/settings/rendering', ONCE);

export const updateRendering = async (
  settings: Partial<RenderingSettings>
): Promise<ApiResponse<void>> => {
  const current = await unifiedApiClient.get('/settings/rendering', ONCE);
  const currentData = current.data?.data ?? current.data ?? {};
  const merged = { ...currentData, ...settings };
  return unifiedApiClient.put('/settings/rendering', merged);
};

// ============================================================================
// Node filter
// ============================================================================

export const getNodeFilter = (): Promise<ApiResponse<NodeFilterSettings>> =>
  unifiedApiClient.get('/settings/node-filter', ONCE);

export const updateNodeFilter = async (
  settings: Partial<NodeFilterSettings>
): Promise<ApiResponse<void>> => {
  const current = await unifiedApiClient.get('/settings/node-filter', ONCE);
  const currentData = current.data?.data ?? current.data ?? {};
  const merged = { ...currentData, ...settings };
  return unifiedApiClient.put('/settings/node-filter', merged);
};

// ============================================================================
// Quality gates
// ============================================================================

export const getQualityGates = (): Promise<ApiResponse<QualityGateSettings>> =>
  unifiedApiClient.get('/settings/quality-gates', ONCE);

export const updateQualityGates = async (
  settings: Partial<QualityGateSettings>
): Promise<ApiResponse<void>> => {
  const current = await unifiedApiClient.get('/settings/quality-gates', ONCE);
  const currentData = current.data?.data ?? current.data ?? {};
  // `layoutMode` is a deprecated read-only echo of `physics.layoutMode` (ADR-2140): sending it
  // back would name a mode this call never meant to change. A caller that really wants a mode
  // passes it in `settings`, and that value is kept.
  const { layoutMode: _echo, ...currentGates } = currentData;
  const merged = { ...currentGates, ...settings };
  return unifiedApiClient.put('/settings/quality-gates', merged);
};

// ============================================================================
// Visual settings
// ============================================================================

export const getVisualSettings = (): Promise<ApiResponse<Record<string, unknown>>> =>
  unifiedApiClient.get('/settings/visual', ONCE);

export const updateVisualSettings = async (
  patch: Record<string, unknown>
): Promise<ApiResponse<Record<string, unknown>>> =>
  unifiedApiClient.put('/settings/visual', patch);

/** Put one stored setting of the visual document back to "not set" (`isUnsettablePath`). */
export const deleteVisualSetting = async (path: string): Promise<void> => {
  await unifiedApiClient.delete(`/settings/visual/${encodeURIComponent(toVisualKey(path))}`);
};

// ============================================================================
// All settings (composite)
// ============================================================================

export const getAll = (): Promise<ApiResponse<AllSettings>> =>
  unifiedApiClient.get('/settings/all', ONCE);

export const getSettingsByPaths = async (
  paths: string[]
): Promise<Record<string, unknown>> => {
  try {
    let allSettings: Record<string, unknown>;
    const now = Date.now();

    if (_cachedAllSettings && (now - _cachedAllTimestamp) < CACHE_TTL_MS) {
      allSettings = _cachedAllSettings;
    } else {
      if (!_inFlightAll) {
        const generation = _allGeneration
        const request: Promise<Record<string, unknown>> = (async () => {
          const response = await unifiedApiClient.get('/settings/all', ONCE);
          // ADR-2189: the server document may still carry settings the menus no longer
          // have (e.g. visionclaw.nodes.opacity on the shared GraphSettings struct). Drop
          // them at the boundary so they never re-enter the store or localStorage.
          const fresh = stripRemovedPaths(transformApiToClientSettings(response.data));
          // A request dropped by invalidateSettingsCache must not repopulate it.
          if (generation === _allGeneration) {
            _storedServerPaths = storedClientPaths(response.data);
            _cachedAllSettings = fresh;
            _cachedAllTimestamp = Date.now();
          }
          return fresh;
        })().finally(() => {
          if (_inFlightAll === request) _inFlightAll = null;
        });
        _inFlightAll = request;
      }
      allSettings = await _inFlightAll;
    }

    const result: Record<string, unknown> = {};
    for (const path of paths) {
      const value = getNestedValue(allSettings, path);
      if (value !== undefined) {
        result[path] = value;
      }
    }

    return allSettings;
  } catch (error) {
    logger.error('[settingsApi] Failed to get settings:', error);
    return transformApiToClientSettings(emptyAllSettings());
  }
};

export const getSettingByPath = async <T>(path: string): Promise<T> => {
  const allSettings = await getSettingsByPaths([path]);
  const parts = path.split('.');
  let current: unknown = allSettings;
  for (const part of parts) {
    if (current === undefined || current === null || typeof current !== 'object') break;
    current = (current as Record<string, unknown>)[part];
  }
  return current as T;
};

// ============================================================================
// Profiles
// ============================================================================

export const saveProfile = (
  request: SaveProfileRequest
): Promise<ApiResponse<ProfileIdResponse>> =>
  unifiedApiClient.post('/settings/profiles', request);

export const listProfiles = (): Promise<ApiResponse<SettingsProfile[]>> =>
  unifiedApiClient.get('/settings/profiles', ONCE);

export const loadProfile = (id: number): Promise<ApiResponse<AllSettings>> =>
  unifiedApiClient.get(`/settings/profiles/${id}`, ONCE);

export const deleteProfile = (id: number): Promise<ApiResponse<void>> =>
  unifiedApiClient.delete(`/settings/profiles/${id}`);

// ============================================================================
// Composite path-based update (batches by endpoint)
// ============================================================================

export const updateSettingByPath = async <T>(path: string, value: T): Promise<void> => {
  try {
    if (path.startsWith('visualisation.graphs.') && path.includes('.physics')) {
      await updatePhysics({ [path.split('.').pop()!]: value } as Partial<PhysicsSettings>);
    } else if (isServerRenderingPath(path)) {
      await updateRendering({ [path.split('.').pop()!]: value } as Partial<RenderingSettings>);
    } else if (path.startsWith('qualityGates')) {
      await updateQualityGates({ [path.split('.').pop()!]: value } as Partial<QualityGateSettings>);
    } else if (path.startsWith('nodeFilter')) {
      await updateNodeFilter({ [path.split('.').pop()!]: value } as Partial<NodeFilterSettings>);
    } else if (path.startsWith('constraints')) {
      await updateConstraints({ [path.split('.').pop()!]: value });
    } else if (value === undefined && isUnsettablePath(path)) {
      await deleteVisualSetting(path);
    } else if (isVisualSettingsPath(path)) {
      const visualKey = toVisualKey(path);
      const nested: Record<string, unknown> = {};
      setNestedFromDotPath(nested, visualKey, value);
      await updateVisualSettings(nested);
    } else {
      logger.debug(`[settingsApi] Path "${path}" persisted to localStorage only (no server endpoint)`);
    }
  } catch (error: unknown) {
    const status = (error as { status?: number } | undefined)?.status;
    if (status === 401) {
      window.dispatchEvent(new CustomEvent('settings-auth-failed', { detail: { path } }));
      logger.error(`Auth required for "${path}" — settings PUT returned 401`, error);
    } else {
      logger.warn(`Server update failed for "${path}", value persisted locally`, error);
    }
    // Rethrow: the retry manager and setByPath record the loss; swallowing it made every
    // retry look like a success.
    throw error;
  }
};

/** Merge `patch` into `target`, descending into objects so two sliders of one group in the same
 * debounce window both survive (a shallow assign would keep only the last). */
function mergeInto(target: Record<string, unknown>, patch: Record<string, unknown>): void {
  for (const [k, v] of Object.entries(patch)) {
    const cur = target[k];
    if (v && typeof v === 'object' && !Array.isArray(v) && cur && typeof cur === 'object' && !Array.isArray(cur)) {
      mergeInto(cur as Record<string, unknown>, v as Record<string, unknown>);
    } else {
      target[k] = v;
    }
  }
}

export const updateSettingsByPaths = async (
  updates: Array<{ path: string; value: unknown }>
): Promise<void> => {
  logger.debug(`[SETTINGS-DIAG] updateSettingsByPaths called with ${updates.length} updates:`, updates.map(u => u.path));

  const physicsUpdates: Record<string, unknown> = {};
  const renderingUpdates: Record<string, unknown> = {};
  const qualityGatesUpdates: Record<string, unknown> = {};
  const nodeFilterUpdates: Record<string, unknown> = {};
  const constraintsUpdates: Record<string, unknown> = {};
  const visualUpdates: Record<string, unknown> = {};
  const localOnlyPaths: string[] = [];
  const unset: string[] = [];

  for (const { path, value } of updates) {
    if (path.startsWith('visualisation.graphs.') && path.includes('.physics.')) {
      const entry = physicsPatchEntry(path, value)!;
      mergeInto(physicsUpdates, entry);
      logger.debug(`[SETTINGS-DIAG] routing ${path} → physics ${JSON.stringify(entry)}`);
    } else if (isServerRenderingPath(path)) {
      const key = path.split('.').pop()!;
      renderingUpdates[key] = value;
      logger.debug(`[SETTINGS-DIAG] routing ${path} → rendering.${key} = ${value}`);
    } else if (path.startsWith('qualityGates.')) {
      qualityGatesUpdates[path.split('.').pop()!] = value;
    } else if (path.startsWith('nodeFilter.')) {
      nodeFilterUpdates[path.split('.').pop()!] = value;
    } else if (path.startsWith('constraints.')) {
      constraintsUpdates[path.split('.').pop()!] = value;
    } else if (value === undefined && isUnsettablePath(path)) {
      unset.push(path);
    } else if (isVisualSettingsPath(path)) {
      setNestedFromDotPath(visualUpdates, toVisualKey(path), value);
      logger.debug(`[SETTINGS-DIAG] routing ${path} → visual.${toVisualKey(path)} = ${value}`);
    } else {
      localOnlyPaths.push(path);
      logger.debug(`[SETTINGS-DIAG] routing ${path} → LOCAL ONLY (no server endpoint)`);
    }
  }

  if (localOnlyPaths.length > 0) {
    logger.debug(`[settingsApi] ${localOnlyPaths.length} paths persisted to localStorage only:`, localOnlyPaths);
  }

  const promises: Promise<unknown>[] = [];
  if (Object.keys(physicsUpdates).length > 0) promises.push(updatePhysics(physicsUpdates as Partial<PhysicsSettings>));
  if (Object.keys(renderingUpdates).length > 0) promises.push(updateRendering(renderingUpdates as Partial<RenderingSettings>));
  if (Object.keys(qualityGatesUpdates).length > 0) promises.push(updateQualityGates(qualityGatesUpdates as Partial<QualityGateSettings>));
  if (Object.keys(nodeFilterUpdates).length > 0) promises.push(updateNodeFilter(nodeFilterUpdates as Partial<NodeFilterSettings>));
  if (Object.keys(constraintsUpdates).length > 0) promises.push(updateConstraints(constraintsUpdates as Partial<ConstraintSettings>));
  if (Object.keys(visualUpdates).length > 0 || unset.length > 0) {
    // One after another: the server reads, changes and writes the whole visual document each time.
    promises.push((async () => {
      if (Object.keys(visualUpdates).length > 0) await updateVisualSettings(visualUpdates);
      for (const path of unset) await deleteVisualSetting(path);
    })());
  }

  if (promises.length > 0) {
    await Promise.all(promises);
  }
};

// ============================================================================
// Reset / export / import
// ============================================================================

/** The physics defaults of what the panels show. A reset leaves the rest as stored: nobody could see it change. */
export const shownPhysicsDefaults = (): Partial<PhysicsSettings> => {
  const shown = new Set(GROUP_DATA.flatMap((g) => g.fields.map((f) => f.path)));
  const keep = (doc: object, prefix: string): Record<string, unknown> => Object.fromEntries(
    Object.entries(doc).flatMap(([key, value]): [string, unknown][] => {
      if (shown.has(prefix + key)) return [[key, value]];
      if (value === null || typeof value !== 'object' || Array.isArray(value)) return [];
      const inner = keep(value, `${prefix}${key}.`);
      return Object.keys(inner).length > 0 ? [[key, inner]] : [];
    }),
  );
  return keep(DEFAULT_PHYSICS_SETTINGS, PHYSICS_PREFIX) as Partial<PhysicsSettings>;
};

export const resetSettings = async (): Promise<void> => {
  invalidateSettingsCache();
  try {
    await updatePhysics(shownPhysicsDefaults());
  } catch (e) {
    // Someone who may not change the shared settings, or has not signed in, still resets their own
    // view. A session that has expired is a failure.
    const status = (e as { status?: unknown } | null)?.status;
    if (status !== 403 && !(status === 401 && !nostrAuth.isAuthenticated())) throw e;
    logger.warn('[settingsApi] Shared physics not reset: not allowed for this role');
  }
  localStorage.removeItem('graph-viz-settings-v2');
  invalidateSettingsCache();
};

export const exportSettings = (settings: Record<string, unknown>): string =>
  JSON.stringify(settings, null, 2);

export const importSettings = (jsonString: string): Record<string, unknown> => {
  const parsed = JSON.parse(jsonString);

  if (typeof parsed !== 'object' || parsed === null || Array.isArray(parsed)) {
    throw new Error('Invalid settings format: expected a JSON object');
  }

  const knownSections = [
    'physics', 'constraints', 'rendering', 'nodeFilter', 'qualityGates',
    'visualisation', 'system', 'xr', 'auth',
  ];
  const hasKnownSection = Object.keys(parsed).some(key => knownSections.includes(key));
  if (!hasKnownSection) {
    throw new Error(
      `Invalid settings structure: expected at least one of [${knownSections.join(', ')}]`
    );
  }

  // An export from before a unit changed carries the old keys.
  return stripRemovedPaths(parsed);
};

export const flushPendingUpdates = async (): Promise<void> => {
  // Updates are synchronous; reserved for future batching.
};
