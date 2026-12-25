import { StateCreator } from 'zustand'
import { createLogger } from '../../utils/loggerConfig'
import { debugState } from '../../utils/clientDebugState'
import { SettingsState, WarmupSettings } from './settingsTypes'
import { Settings } from '../../features/settings/config/settings'

const logger = createLogger('SettingsStore')

export type PhysicsSlice = Pick<
  SettingsState,
  | 'updateWarmupSettings'
  | 'updateTweening'
  | 'notifyTweeningUpdate'
>

export const createPhysicsSlice: StateCreator<SettingsState, [], [], PhysicsSlice> = (_set, get) => ({
  updateWarmupSettings: (settings: WarmupSettings) => {
    const state = get();
    state.updateSettings((draft: Settings) => {
      const d = draft as unknown as Record<string, unknown>;
      if (!d.performance) {
        d.performance = {};
      }
      Object.assign(d.performance as Record<string, unknown>, settings);
    });
  },

  updateTweening: (graphName: string, params: Partial<{ enabled: boolean; responseMs: number; snapThreshold: number; maxDivergence: number }>) => {
    if (typeof graphName !== 'string' || !graphName || graphName === '[object Object]') {
      logger.warn('updateTweening called with invalid graphName, defaulting to "knowledge":', graphName);
      graphName = 'knowledge';
    }
    // Receive-side shim: a graph name read from persisted browser state may still
    // be the retired `logseq`; map it so localStorage keeps working. The
    // server rejects `logseq` since ADR-2115, so it is never sent.
    if (graphName === 'logseq') {
      graphName = 'knowledge';
    }
    const state = get();

    // Validate ranges
    const validatedParams = { ...params };
    if (validatedParams.responseMs !== undefined) {
      validatedParams.responseMs = Math.max(5, Math.min(1000, validatedParams.responseMs));
    }
    if (validatedParams.snapThreshold !== undefined) {
      validatedParams.snapThreshold = Math.max(0.01, Math.min(1.0, validatedParams.snapThreshold));
    }
    if (validatedParams.maxDivergence !== undefined) {
      validatedParams.maxDivergence = Math.max(1, Math.min(100, validatedParams.maxDivergence));
    }

    state.updateSettings((draft: Settings) => {
      const d = draft as unknown as Record<string, unknown>;
      if (!d.visualisation) d.visualisation = { graphs: {} };
      const vis = d.visualisation as Record<string, unknown>;
      if (!vis.graphs) vis.graphs = {};

      const graphs = vis.graphs as Record<string, unknown>;
      if (!graphs[graphName]) graphs[graphName] = {};
      const graph = graphs[graphName] as Record<string, unknown>;
      if (!graph.tweening) graph.tweening = {};

      Object.assign(graph.tweening as Record<string, unknown>, validatedParams);

      // Also update top-level clientTweening for backward compatibility
      if (!d.clientTweening) d.clientTweening = {};
      Object.assign(d.clientTweening as Record<string, unknown>, validatedParams);
    });

    // Dispatch event so the graph worker picks up the change in real-time
    state.notifyTweeningUpdate(validatedParams);
  },

  notifyTweeningUpdate: (params: Partial<{ enabled: boolean; responseMs: number; snapThreshold: number; maxDivergence: number }>) => {
    if (typeof window !== 'undefined') {
      const event = new CustomEvent('tweeningSettingsUpdated', {
        detail: params
      });
      window.dispatchEvent(event);
    }
  },
})
