/**
 * StatusFlyout jsdom coverage — the expanded body's sections and the SpacePilot
 * connect / guidance contract.
 *
 * The heavy data sources are mocked (constraint-stats polling, inferred-edges
 * store, graph manager, layout-motion sampler, settings store, bots context) so
 * the test asserts composition and interaction, not live telemetry. The
 * SpacePilot state is handed in as a prop, so the connect callback and the
 * support/secure-context guidance are driven directly.
 */

import React from 'react';
import { describe, it, expect, vi, afterEach } from 'vitest';
import { render, screen, fireEvent, cleanup } from '@testing-library/react';

const bots = {
  current: { botsData: { nodeCount: 3, edgeCount: 2, tokenCount: 500, mcpConnected: true, dataSource: 'live', multiAgentMetrics: { activeAgents: 2 } } } as {
    botsData: Record<string, unknown> | null;
    pollingStatus?: Record<string, unknown>;
  },
};

vi.mock('../../../bots/contexts/BotsDataContext', () => ({
  useBotsDataOptional: () => bots.current,
}));
vi.mock('../../../bots/components', () => ({
  MultiAgentInitializationPrompt: () => <div data-testid="mock-init-prompt" />,
}));
vi.mock('../../../ontology/hooks/useConstraintStats', () => ({
  useConstraintStats: () => ({
    stats: { activeConstraints: 0, axiomsProcessed: 0, gpuFailureCount: 0, cpuFallbackCount: 0 },
    loading: false,
    refresh: () => {},
  }),
}));
vi.mock('../../../ontology/store/useInferredEdgesStore', () => ({
  useInferredEdgesStore: (sel: (s: unknown) => unknown) =>
    sel({ report: { count: 0 }, refresh: () => Promise.resolve() }),
}));
vi.mock('../../../graph/managers/graphDataManager', () => ({
  graphDataManager: { getLastGraphData: () => graph, onGraphDataChange: () => () => {} },
}));
vi.mock('../../agents/AgentOpsSurface', () => ({
  OPEN_AGENT_OPS_EVENT: 'visionclaw:open-agent-ops',
}));
const physicsState = vi.hoisted(() => ({
  current: { isSettled: false, stableFrameCount: 0, kineticEnergy: 0.207, telemetryLive: true, physicsRunning: true, engineMissing: false, engineFailed: false } as
    | { isSettled: boolean; stableFrameCount: number; kineticEnergy: number; telemetryLive: boolean; physicsRunning: boolean; engineMissing: boolean; engineFailed: boolean }
    | null,
}));
const person = vi.hoisted(() => ({ current: {} as { authenticated?: boolean; user?: { isPowerUser: boolean; pubkey: string } } }));
const graph = vi.hoisted(() => ({ nodes: [] as object[] }));
vi.mock('../usePhysicsState', () => ({ usePhysicsState: () => physicsState.current }));
vi.mock('../useConnectionTelemetry', () => ({
  useLayoutMotion: () => ({ motion: 'settled', ratePerSec: 0, feedFresh: true }),
}));
vi.mock('../../../../store/settingsStore', () => ({
  useSettingsStore: (sel: (s: unknown) => unknown) =>
    sel({ settingsSyncEnabled: true, setSettingsSyncEnabled: () => {}, ...person.current }),
}));

import { StatusFlyout } from '../StatusFlyout';
import { useOwnRole } from '../../../../services/powerUserStatus';
import type { SpacePilotState } from '../useSpacePilot';

const makeSpacePilot = (o: Partial<SpacePilotState> = {}): SpacePilotState => ({
  isSupported: true,
  isSecureContext: true,
  isLocalhost: false,
  connected: false,
  deviceName: undefined,
  buttons: [],
  connect: vi.fn(async () => {}),
  ...o,
});

afterEach(() => {
  cleanup();
  bots.current = {
    botsData: { nodeCount: 3, edgeCount: 2, tokenCount: 500, mcpConnected: true, dataSource: 'live', multiAgentMetrics: { activeAgents: 2 } },
  };
});

describe('StatusFlyout', () => {
  it('renders every section: connection, agents, SpacePilot, motion', () => {
    render(<StatusFlyout websocketStatus="connected" spacePilot={makeSpacePilot()} onClose={() => {}} />);
    expect(screen.getByTestId('status-flyout')).toBeInTheDocument();
    expect(screen.getByTestId('status-connection')).toBeInTheDocument();
    expect(screen.getByTestId('status-ws')).toBeInTheDocument();
    expect(screen.getByTestId('status-meta')).toBeInTheDocument();
    expect(screen.getByTestId('status-mcp')).toBeInTheDocument();
    expect(screen.getByTestId('status-agents')).toBeInTheDocument();
    expect(screen.getByTestId('status-spacepilot')).toBeInTheDocument();
    expect(screen.getByTestId('status-motion')).toBeInTheDocument();
  });

  it('shows the server physics state, and says so plainly when the GPU is not reporting', () => {
    const { rerender } = render(<StatusFlyout websocketStatus="connected" spacePilot={makeSpacePilot({})} onClose={() => {}} />);
    expect(screen.getByTestId('status-physics')).toHaveTextContent('Settling');
    expect(screen.getByTestId('status-physics')).toHaveTextContent('KE 0.21');

    physicsState.current = { isSettled: true, stableFrameCount: 5, kineticEnergy: 0, telemetryLive: false, physicsRunning: true };
    rerender(<StatusFlyout websocketStatus="connected" spacePilot={makeSpacePilot({})} onClose={() => {}} />);
    expect(screen.getByTestId('status-physics')).toHaveTextContent('GPU not reporting');

    physicsState.current = null;
    rerender(<StatusFlyout websocketStatus="connected" spacePilot={makeSpacePilot({})} onClose={() => {}} />);
    expect(screen.getByTestId('status-physics')).toHaveTextContent('Unavailable');
  });

  it('counts agents apart from the nodes of the graph', () => {
    graph.nodes = [{ metadata: { type: 'page' } }, { metadata: { type: 'page' } }, { metadata: { type: 'owl_class' } }];
    render(<StatusFlyout websocketStatus="connected" spacePilot={makeSpacePilot()} onClose={() => {}} />);
    expect(screen.getByText('3 total')).toBeInTheDocument();
    expect(screen.queryByText('Agent nodes')).toBeNull();
    expect(screen.getByTestId('status-agents')).toHaveTextContent('Agents3');
    graph.nodes = [];
  });

  it('says settings go to the server only to a person whose settings it takes', () => {
    const KEY = 'ab'.repeat(32);
    const show = (who: typeof person.current, role: string | null) => {
      person.current = who;
      useOwnRole.setState(role ? { pubkey: KEY, role } : null, true);
      render(<StatusFlyout websocketStatus="connected" spacePilot={makeSpacePilot()} onClose={() => {}} />);
      const sent = screen.queryByText('Settings are sent to the server') !== null;
      const said = screen.queryByTestId('status-sync-readonly')?.textContent ?? null;
      cleanup();
      return [sent, said];
    };
    const user = { isPowerUser: false, pubkey: KEY };
    expect(show({ authenticated: false }, null)).toEqual([false, 'Settings you change stay in this browser: you are not signed in.']);
    expect(show({ authenticated: true, user }, 'viewer')).toEqual([false, 'Settings you change stay in this browser: the viewer role cannot save them on the server.']);
    expect(show({ authenticated: true, user }, 'admin')).toEqual([true, null]);
    expect(show({ authenticated: true, user: { ...user, isPowerUser: true } }, 'viewer')).toEqual([true, null]);
    expect(show({ authenticated: true, user }, null)).toEqual([true, null]);
    person.current = {};
  });

  it('fires the SpacePilot connect callback when a device can be connected', () => {
    const sp = makeSpacePilot({ isSupported: true, isSecureContext: true, connected: false });
    render(<StatusFlyout websocketStatus="connected" spacePilot={sp} onClose={() => {}} />);

    const connectBtn = screen.getByTestId('status-spacepilot-connect');
    fireEvent.click(connectBtn);
    expect(sp.connect).toHaveBeenCalledTimes(1);
  });

  it('shows secure-context guidance (and no connect button) in an insecure context', () => {
    const sp = makeSpacePilot({ isSupported: true, isSecureContext: false });
    render(<StatusFlyout websocketStatus="connected" spacePilot={sp} onClose={() => {}} />);

    expect(screen.getByTestId('status-spacepilot-guidance')).toHaveTextContent(/secure context/i);
    expect(screen.queryByTestId('status-spacepilot-connect')).not.toBeInTheDocument();
  });

  it('shows unsupported-browser guidance when WebHID is absent', () => {
    const sp = makeSpacePilot({ isSupported: false });
    render(<StatusFlyout websocketStatus="connected" spacePilot={sp} onClose={() => {}} />);

    expect(screen.getByTestId('status-spacepilot-guidance')).toHaveTextContent(/not supported/i);
  });

  it('shows the device name once connected', () => {
    const sp = makeSpacePilot({ connected: true, deviceName: 'SpaceMouse Pro' });
    render(<StatusFlyout websocketStatus="connected" spacePilot={sp} onClose={() => {}} />);

    expect(screen.getByTestId('status-spacepilot')).toHaveTextContent('SpaceMouse Pro');
    expect(screen.queryByTestId('status-spacepilot-connect')).not.toBeInTheDocument();
  });

  it('has no Disconnect: the server has no route for it', () => {
    render(<StatusFlyout websocketStatus="connected" spacePilot={makeSpacePilot()} onClose={() => {}} />);
    expect(screen.getByTestId('status-agents')).toHaveTextContent('Agents');
    expect(screen.queryByRole('button', { name: 'Disconnect' })).toBeNull();
  });

  it('offers Initialize when there are no active agents', () => {
    bots.current = { botsData: { nodeCount: 0, edgeCount: 0, tokenCount: 0, mcpConnected: false, dataSource: 'live' } };
    render(<StatusFlyout websocketStatus="connected" spacePilot={makeSpacePilot()} onClose={() => {}} />);

    const initBtn = screen.getByTestId('status-agents-initialize');
    expect(initBtn).toBeInTheDocument();
    fireEvent.click(initBtn);
    expect(screen.getByTestId('mock-init-prompt')).toBeInTheDocument();
  });
});

describe('StatusFlyout agent figures (agents-4)', () => {
  it('says that the source is silent, not that there are no agents', () => {
    bots.current = {
      botsData: { nodeCount: 0, edgeCount: 0, tokenCount: 0, mcpConnected: false, dataSource: 'live' },
      pollingStatus: { sourceSilent: { lastAnswer: '2026-12-01T00:00:00Z', everySource: true } },
    };
    render(<StatusFlyout websocketStatus="connected" spacePilot={makeSpacePilot()} onClose={() => {}} />);
    expect(screen.getByTestId('status-agents')).toHaveTextContent(/Agents as of .*, source not answering/);
    expect(screen.getByTestId('status-agents')).not.toHaveTextContent('No agents reporting');
  });

  it('says no agents reporting, and nothing of a source, when none ever answered', () => {
    bots.current = {
      botsData: { nodeCount: 0, edgeCount: 0, tokenCount: 0, mcpConnected: false, dataSource: 'live' },
      pollingStatus: { error: null, sourceSilent: null },
    };
    render(<StatusFlyout websocketStatus="connected" spacePilot={makeSpacePilot()} onClose={() => {}} />);
    expect(screen.getByTestId('status-agents')).toHaveTextContent('No agents reporting');
    expect(screen.queryByTestId('status-agents-notice')).toBeNull();
    expect(screen.getByTestId('status-mcp')).toHaveTextContent('Agent server' + 'disconnected');
  });

  it('shows no Active figure when the roster reports none', () => {
    bots.current = { botsData: { nodeCount: 3, edgeCount: 2, tokenCount: 0, mcpConnected: true, dataSource: 'live' } };
    render(<StatusFlyout websocketStatus="connected" spacePilot={makeSpacePilot()} onClose={() => {}} />);
    expect(screen.getByTestId('status-agents')).not.toHaveTextContent('Active');
  });
});

describe('StatusFlyout with demo agents and an empty roster (agents-4)', () => {
  it('counts them, says they are demo, and still offers Initialize', async () => {
    const { useAgentTargetStore } = await import('../../../../store/agentTargetStore');
    useAgentTargetStore.getState().pushActions([{ sourceAgentId: 0x8000d001, targetNodeId: 1, actionType: 0, timestamp: 1, durationMs: 0 }]);
    bots.current = { botsData: { nodeCount: 0, edgeCount: 0, tokenCount: 0, mcpConnected: false, dataSource: 'live' } };
    render(<StatusFlyout websocketStatus="connected" spacePilot={makeSpacePilot()} onClose={() => {}} />);
    expect(screen.getByTestId('status-agents')).toHaveTextContent('1 of these are demo agents');
    expect(screen.getByTestId('status-agents-initialize')).toBeInTheDocument();
    useAgentTargetStore.getState().clear();
  });

  it('names what is connected in words, for the eye and for a screen reader', () => {
    render(<StatusFlyout websocketStatus="disconnected" spacePilot={makeSpacePilot()} onClose={() => {}} />);
    expect(screen.getByTestId('status-ws')).toHaveTextContent('Live updates' + 'disconnected');
    expect(screen.getByTestId('status-meta')).toHaveTextContent('Graph data' + 'loading');
    expect(screen.getByTestId('status-mcp')).toHaveTextContent('Agent server' + 'connected');
    expect(screen.queryByText(/^(WS|Meta|MCP|Know|Onto)$/)).toBeNull();
  });
});
