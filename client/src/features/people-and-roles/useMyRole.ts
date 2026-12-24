/**
 * The signed-in person's own role, from the server. Null while signed out,
 * while unknown, or when the server answers for another key, so the screen
 * shows no controls unless the server has said this person may use them.
 *
 * Only an answer changes what is known: a question that failed (no connection,
 * a signature refused) leaves it as it was. The server checks every request.
 */
import { useCallback, useEffect, useRef, useState } from 'react';
import { nostrAuth, type AuthState } from '../../services/nostrAuthService';
import type { Role } from './roleModel';
import { fetchMe, type Me } from './rolesApi';

export interface MyRole {
  me: Me | null;
  /** Ask the server again, unless that would open the signer's window. */
  refresh: () => void;
  /** Take the role the server has just reported for this person; null: it is no longer known. */
  adopt: (role: Role | null) => void;
}

export function useMyRole(): MyRole {
  // The answer is kept with the sign-in it was asked for, so that an account change can never
  // show the previous person's role, and a repeated notice of the same sign-in changes nothing.
  const [answer, setAnswer] = useState<{ askedFor: string; me: Me } | null>(null);
  const [signedIn, setSignedIn] = useState<string | null>(null);
  const [attempt, setAttempt] = useState(0);
  const known = useRef(false);
  /** Counts questions: only the answer to the latest is used. */
  const question = useRef(0);

  useEffect(
    () =>
      nostrAuth.onAuthStateChanged((state: AuthState) => {
        const pubkey = state.authenticated ? (state.user?.pubkey.toLowerCase() ?? null) : null;
        if (!pubkey) setAnswer(null);
        setSignedIn(pubkey);
        // The same person signing in again is the moment to repeat a question that failed.
        if (pubkey && !known.current) setAttempt((n) => n + 1);
      }),
    [],
  );

  useEffect(() => {
    if (!signedIn) {
      known.current = false;
      return;
    }
    const mine = ++question.current;
    fetchMe().then(
      (me) => {
        if (mine !== question.current) return;
        known.current = true;
        // The development token acts as the server's own user, not the tab's stand-in key.
        const isMe = me && (me.pubkey === signedIn || nostrAuth.isDevMode());
        setAnswer(isMe ? { askedFor: signedIn, me } : null);
      },
      () => {
        if (mine === question.current) known.current = false;
      },
    );
    return () => {
      question.current += 1;
    };
  }, [signedIn, attempt]);

  const refresh = useCallback(() => {
    if (!nostrAuth.mayPromptToSign()) setAttempt((n) => n + 1);
  }, []);

  // A role may have been taken away while the person was elsewhere. A signer's window takes the
  // focus and gives it back, so a question that opened one here would be asked again for ever.
  useEffect(() => {
    const online = () => {
      if (!known.current) setAttempt((n) => n + 1);
    };
    window.addEventListener('online', online);
    window.addEventListener('focus', refresh);
    return () => {
      window.removeEventListener('online', online);
      window.removeEventListener('focus', refresh);
    };
  }, [refresh]);

  const adopt = useCallback((role: Role | null) => {
    question.current += 1; // An answer still on its way is older than this.
    if (!role) known.current = false;
    setAnswer((was) => (was && role ? { ...was, me: { ...was.me, role } } : null));
  }, []);

  return { me: answer && answer.askedFor === signedIn ? answer.me : null, refresh, adopt };
}
