/** A sign-in that a test can change. It signs with a text that says what was signed. */
import { vi } from 'vitest';

interface State {
  authenticated: boolean;
  user?: { pubkey: string };
}

const listeners = new Set<(s: State) => void>();
let state: State = { authenticated: false };

export const signIn = (pubkey: string | null): void => {
  state = pubkey ? { authenticated: true, user: { pubkey } } : { authenticated: false };
  listeners.forEach((l) => l(state));
};

export const nostrAuth = {
  isAuthenticated: () => state.authenticated,
  getCurrentUser: () => state.user ?? null,
  getCurrentAuthState: () => state,
  isDevMode: () => false,
  mayPromptToSign: () => true,
  getDevSessionToken: () => 'none',
  rebindSessionKey: async () => false,
  signRequest: vi.fn(async (_url: string, method: string, body?: string) => `${state.user?.pubkey.slice(0, 2)}:${method}:${body ?? ''}`),
  onAuthStateChanged: (l: (s: State) => void) => {
    listeners.add(l);
    l(state);
    return () => { listeners.delete(l); };
  },
};
