/**
 * Whether there is anything for the person signed in, asked once for each of them.
 *
 * The list route is the only sign that the feature exists (ADR-2279, point 5): there is no setting.
 * Nobody signed in is nobody to ask for, so then nothing is sent.
 */
import { useEffect } from 'react';
import { nostrAuth, type AuthState } from '../../services/nostrAuthService';
import { useCandidateStore } from './candidateStore';

export function useCandidateSession(): void {
  useEffect(() => {
    const { signedInAs } = useCandidateStore.getState();
    const stop = nostrAuth.onAuthStateChanged((state: AuthState) => {
      void signedInAs(state.authenticated ? (state.user?.pubkey.toLowerCase() ?? null) : null);
    });
    return () => {
      stop();
      void signedInAs(null);
    };
  }, []);
}
