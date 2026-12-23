/**
 * The signed-in person's own role, from the server. Null while signed out,
 * while unknown, or when the server answers for another key, so the screen
 * shows no controls unless the server has said this person may use them.
 */
import { useCallback, useEffect, useRef, useState } from 'react';
import { nostrAuth, type AuthState } from '../../services/nostrAuthService';
import { fetchMe, type Me } from './rolesApi';

export function useMyRole(): { me: Me | null; refresh: () => void } {
  const [me, setMe] = useState<Me | null>(null);
  const [signedIn, setSignedIn] = useState<string | null>(null);
  const [attempt, setAttempt] = useState(0);
  const known = useRef(false);

  useEffect(
    () =>
      nostrAuth.onAuthStateChanged((state: AuthState) => {
        const pubkey = state.authenticated ? (state.user?.pubkey.toLowerCase() ?? null) : null;
        setSignedIn(pubkey);
        setMe((current) => (current && current.pubkey === pubkey ? current : null));
      }),
    [],
  );

  useEffect(() => {
    known.current = false;
    if (!signedIn) return;
    let stale = false;
    fetchMe().then(
      (answer) => {
        if (stale) return;
        known.current = true;
        // The development token acts as the server's own user, not the tab's stand-in key.
        setMe(answer && (answer.pubkey === signedIn || nostrAuth.isDevMode()) ? answer : null);
      },
      () => {
        if (!stale) setMe(null);
      },
    );
    return () => {
      stale = true;
    };
  }, [signedIn, attempt]);

  // A question that failed is asked again when the network or the person comes back.
  useEffect(() => {
    const retry = () => {
      if (!known.current) setAttempt((n) => n + 1);
    };
    window.addEventListener('online', retry);
    window.addEventListener('focus', retry);
    return () => {
      window.removeEventListener('online', retry);
      window.removeEventListener('focus', retry);
    };
  }, []);

  const refresh = useCallback(() => setAttempt((n) => n + 1), []);
  return { me: signedIn ? me : null, refresh };
}
