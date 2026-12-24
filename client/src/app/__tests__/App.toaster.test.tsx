import { act, render, screen } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';

const auth = vi.hoisted(() => ({
  state: { authenticated: false, isLoading: true, user: null as null | { pubkey: string; isPowerUser: boolean } },
}));
vi.mock('../../hooks/useNostrAuth', () => ({ useNostrAuth: () => auth.state }));
vi.mock('../../features/bots/hooks/useBotsWebSocketIntegration', () => ({
  useBotsWebSocketIntegration: () => ({}),
}));
vi.mock('../../services/SolidPodService', () => ({
  default: { connectWebSocket: vi.fn(), disconnect: vi.fn() },
}));
vi.mock('../../components/OnboardingWizard', () => ({ OnboardingWizard: () => <p>sign in</p> }));
vi.mock('../MainLayout', () => ({ default: () => <p>graph</p> }));
vi.mock('../AppInitializer', () => ({ default: () => null }));

import App from '../App';
import { useAgentActivityStore } from '../../features/bots/agentActivityStore';
import { useAgentTargetStore } from '../../store/agentTargetStore';
import { dispatchAgentActions } from '../../store/websocket/agentActionDispatch';
import { doubtMark, raiseDoubt, settleDoubt } from '../../store/websocket/graphDoubt';
import { toast } from '../../features/design-system/components/Toast';

describe('the application root shows toasts', () => {
  it('renders a toast once on every screen: checking sign-in, signing in, and the app', () => {
    const { rerender } = render(<App />);
    act(() => {
      toast({ title: 'Saved', description: 'Your change was stored.', duration: 60_000 });
    });
    expect(screen.getAllByText('Your change was stored.')).toHaveLength(1);

    auth.state = { ...auth.state, isLoading: false };
    rerender(<App />);
    expect(screen.getByText('sign in')).toBeInTheDocument();
    expect(screen.getAllByText('Your change was stored.')).toHaveLength(1);

    auth.state = { authenticated: true, isLoading: false, user: { pubkey: 'ab'.repeat(32), isPowerUser: true } };
    rerender(<App />);
    expect(screen.getByText('Loading the graph')).toBeInTheDocument();
    expect(screen.getAllByText('Your change was stored.')).toHaveLength(1);
  });
});

describe('agent records and sign-out', () => {
  const user = (pubkey: string) => ({ authenticated: true, isLoading: false, user: { pubkey, isPowerUser: true } });
  const heard = () => act(() => {
    const events = [{ sourceAgentId: 0x82000005, targetNodeId: 1, actionType: 0, timestamp: 1, durationMs: 0 }];
    useAgentTargetStore.getState().pushActions(events);
    useAgentActivityStore.getState().push(events);
  });
  const held = () => [useAgentActivityStore.getState().entries.length, useAgentTargetStore.getState().seenAt.size];

  it('does not show one person\'s agent history to the next', () => {
    auth.state = user('ab'.repeat(32));
    const { rerender } = render(<App />);
    heard();
    auth.state = user('ab'.repeat(32)); // the same person, a fresh object
    rerender(<App />);
    expect(held()).toEqual([1, 1]);
    auth.state = { authenticated: false, isLoading: false, user: null };
    rerender(<App />);
    expect(held()).toEqual([0, 0]);
    heard(); // the socket may still deliver before it closes
    auth.state = user('cd'.repeat(32));
    rerender(<App />);
    expect(held()).toEqual([0, 0]);
  });

  it('does not release to the next person what was held back while the graph was in doubt', () => {
    auth.state = user('ab'.repeat(32));
    const { rerender } = render(<App />);
    act(() => raiseDoubt());
    act(() => dispatchAgentActions([{ sourceAgentId: 0x82000005, targetNodeId: 1, actionType: 0, timestamp: 1, durationMs: 0 }]));
    auth.state = user('cd'.repeat(32));
    rerender(<App />);
    act(() => settleDoubt(doubtMark()));
    expect(held()).toEqual([0, 0]);
  });
});
