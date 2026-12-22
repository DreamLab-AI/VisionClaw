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
    expect(screen.getByText('Connecting to server...')).toBeInTheDocument();
    expect(screen.getAllByText('Your change was stored.')).toHaveLength(1);
  });
});
