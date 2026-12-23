// @ts-ignore - vitest types may not be available in all environments
import { describe, it, expect, beforeEach, vi } from 'vitest';

/**
 * ADR-2099 — agent-action (0x23) frame routing.
 *
 * An agent-action frame is a bare one-byte tag before the batch, so the decoder must be handed
 * everything after exactly one byte. No other unframed tag may reach it or the position path.
 */

// --- Mock all external dependencies before importing the module under test ---

vi.mock('../../../utils/loggerConfig', () => ({
  createLogger: () => ({
    info: vi.fn(),
    warn: vi.fn(),
    error: vi.fn(),
    debug: vi.fn(),
  }),
  createErrorMetadata: vi.fn((e: unknown) => e),
}));

vi.mock('../../../utils/clientDebugState', () => ({
  debugState: {
    isEnabled: () => false,
    isDataDebugEnabled: () => false,
  },
}));

vi.mock('../../settingsStore', () => ({
  useSettingsStore: {
    getState: () => ({ settings: {} }),
  },
}));

vi.mock('../../../features/graph/managers/graphDataManager', () => ({
  graphDataManager: {
    getGraphType: () => 'knowledge',
    updateNodePositions: vi.fn().mockResolvedValue(undefined),
  },
}));

vi.mock('../../../features/analytics/store/nodeAnalyticsStore', () => ({
  nodeAnalyticsStore: { ingest: vi.fn() },
}));

vi.mock('../../transientBeamStore', () => ({
  pushTransientBeams: vi.fn(),
}));

vi.mock('../connectionManager', () => ({
  emit: vi.fn(),
}));

vi.mock('../../../services/BinaryWebSocketProtocol', async (original) => {
  const real = await original<typeof import('../../../services/BinaryWebSocketProtocol')>();
  return { ...real, binaryProtocol: { ...real.binaryProtocol, decodeAgentActions: vi.fn(() => []) } };
});

import { processBinaryData } from '../binaryProtocol';
import { binaryProtocol } from '../../../services/BinaryWebSocketProtocol';
import { graphDataManager } from '../../../features/graph/managers/graphDataManager';
import { emit } from '../connectionManager';
import { pushTransientBeams } from '../../transientBeamStore';

const AGENT_ACTION_TAG = 0x23;

/** A bare-tag agent-action frame: `[0x23][count:u16][…]`, padded to `byteLength`. */
function agentActionFrame(byteLength: number): ArrayBuffer {
  const buf = new ArrayBuffer(byteLength);
  new DataView(buf).setUint8(0, AGENT_ACTION_TAG);
  return buf;
}

const noopGet = () => ({ socket: null });
const noopSet = () => {};

describe('ADR-2099: agent-action 0x23 frame routing', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    (binaryProtocol.decodeAgentActions as ReturnType<typeof vi.fn>).mockReturnValue([]);
  });

  it('decodes a tagged 0x23 frame by peeling exactly one byte', async () => {
    const frame = agentActionFrame(64);

    await processBinaryData(frame, noopGet, noopSet);

    expect(binaryProtocol.decodeAgentActions).toHaveBeenCalledTimes(1);
    const payload = (binaryProtocol.decodeAgentActions as ReturnType<typeof vi.fn>).mock.calls[0][0];
    expect(payload.byteLength).toBe(frame.byteLength - 1);
  });

  it('fans decoded actions out to both sinks', async () => {
    const actions = [{ agent_id: 'a1', action_type: 1 }];
    (binaryProtocol.decodeAgentActions as ReturnType<typeof vi.fn>).mockReturnValue(actions);

    await processBinaryData(agentActionFrame(64), noopGet, noopSet);

    expect(emit).toHaveBeenCalledWith('agent-action', actions);
    expect(pushTransientBeams).toHaveBeenCalledWith(actions);
  });

  it('ADR-2142: a state frame reaches the registry only: no transcript/heat event, no beam', async () => {
    const enc = (o: object) => new TextEncoder().encode(JSON.stringify(o));
    const ev = (payload: object, target = 0) => ({ sourceAgentId: 0x82000009, targetNodeId: target, actionType: 0, timestamp: 1, durationMs: 0, payload: enc(payload) });
    const state = ev({ intent: 'x', name: 'agent task-9', state: 'working' });
    const work = ev({ intent: 'edit' }, 5);
    (binaryProtocol.decodeAgentActions as ReturnType<typeof vi.fn>).mockReturnValue([state]);
    await processBinaryData(agentActionFrame(64), noopGet, noopSet);
    expect(emit).not.toHaveBeenCalledWith('agent-action', expect.anything());
    expect(pushTransientBeams).not.toHaveBeenCalled();
    const { useAgentTargetStore } = await import('../../agentTargetStore');
    expect(useAgentTargetStore.getState().agents.get(0x82000009)?.name).toBe('agent task-9');

    (binaryProtocol.decodeAgentActions as ReturnType<typeof vi.fn>).mockReturnValue([state, work]);
    await processBinaryData(agentActionFrame(64), noopGet, noopSet);
    expect(emit).toHaveBeenCalledWith('agent-action', [work]);
    expect(pushTransientBeams).toHaveBeenCalledWith([work]);
    useAgentTargetStore.getState().clear();
  });

  it('dispatches nothing for a runt frame below the minimum batch size', async () => {
    await processBinaryData(agentActionFrame(17), noopGet, noopSet);

    expect(binaryProtocol.decodeAgentActions).not.toHaveBeenCalled();
    expect(emit).not.toHaveBeenCalledWith('agent-action', expect.anything());
    expect(pushTransientBeams).not.toHaveBeenCalled();
  });

  it('emits nothing when the decoder yields an empty batch', async () => {
    (binaryProtocol.decodeAgentActions as ReturnType<typeof vi.fn>).mockReturnValue([]);

    await processBinaryData(agentActionFrame(64), noopGet, noopSet);

    expect(binaryProtocol.decodeAgentActions).toHaveBeenCalledTimes(1);
    expect(pushTransientBeams).not.toHaveBeenCalled();
  });

  it.each([0x01, 0x02, 0x10, 0x99])('fails closed on lead byte %i: neither actions nor positions (ADR-2078)', async (lead) => {
    const buf = new ArrayBuffer(64);
    new DataView(buf).setUint8(0, lead);

    await processBinaryData(buf, noopGet, noopSet);

    expect(binaryProtocol.decodeAgentActions).not.toHaveBeenCalled();
    expect(pushTransientBeams).not.toHaveBeenCalled();
    expect(graphDataManager.updateNodePositions).not.toHaveBeenCalled();
  });
});
