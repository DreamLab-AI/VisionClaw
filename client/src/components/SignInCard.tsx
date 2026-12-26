import React, { useState } from 'react';
import { nip19 } from 'nostr-tools';
import { getPublicKey } from 'nostr-tools/pure';
import { hexToBytes } from 'nostr-tools/utils';
import { useNostrAuth } from '../hooks/useNostrAuth';
import { nostrAuth } from '../services/nostrAuthService';
import './SignInCard.css';

/** The secret key in `text` (nsec1… or 64 hex characters), or what is wrong with it. */
export function readSecretKey(text: string): { key: Uint8Array } | { problem: string } {
  const typed = text.trim();
  if (typed.startsWith('nsec1')) {
    try {
      const decoded = nip19.decode(typed);
      if (decoded.type === 'nsec') return { key: decoded.data };
    } catch { /* a wrong checksum: said below */ }
    return { problem: 'This nsec key is not valid. Check it for a typing mistake.' };
  }
  if (/^[0-9a-f]{64}$/i.test(typed)) return { key: hexToBytes(typed.toLowerCase()) };
  if (/^[0-9a-f]*$/i.test(typed)) return { problem: `A hex key has 64 characters, this has ${typed.length}.` };
  return { problem: 'Enter a key that starts with nsec1, or one of 64 hex characters.' };
}

/** Sign in with a Nostr signing extension or one's own key. App shows it until the auth service reports a user. */
export const SignInCard: React.FC = () => {
  const { isDevLoginAvailable, devLogin, hasNip07, login } = useNostrAuth();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const [text, setText] = useState('');
  const [shown, setShown] = useState(false);

  const signIn = async (how: () => Promise<unknown>) => {
    setBusy(true);
    setError('');
    try {
      await how();
    } catch (e) {
      setError(e instanceof Error ? e.message : 'Signing in failed');
    } finally {
      setBusy(false);
    }
  };

  const signInWithKey = (event: React.FormEvent) => {
    event.preventDefault();
    const read = readSecretKey(text);
    if ('problem' in read) {
      setError(read.problem);
      return;
    }
    void signIn(async () => {
      await nostrAuth.loginWithPasskey(getPublicKey(read.key), read.key);
      setText('');
    });
  };

  return (
    <main className="sign-in-screen">
      <div className="sign-in-card">
        <h1>VisionClaw</h1>
        <p>See your knowledge in three dimensions.</p>
        {hasNip07 ? (
          <button className="sign-in-button" disabled={busy} onClick={() => void signIn(login)}>
            {busy ? 'Waiting for the extension…' : 'Sign in with your signing extension'}
          </button>
        ) : (
          <p className="sign-in-note">
            You sign in with a Nostr key. The safest place for it is a signing extension in this browser, and none was
            found. Once one is installed, a button for it appears here.
          </p>
        )}
        {error && <p className="sign-in-error" role="alert">{error}</p>}
        <details open={!hasNip07 || undefined}>
          <summary>Use a private key</summary>
          <form onSubmit={signInWithKey}>
            <label htmlFor="sign-in-key">Private key</label>
            <div className="sign-in-key">
              <input
                id="sign-in-key"
                type={shown ? 'text' : 'password'}
                placeholder="nsec1… or 64 hex characters"
                value={text}
                onChange={(e) => { setText(e.target.value); setError(''); }}
                autoComplete="off"
                spellCheck={false}
              />
              <button type="button" aria-pressed={shown} onClick={() => setShown(!shown)}>Show</button>
            </div>
            <p>Only on a device you trust. The key stays in this tab&apos;s memory; after a reload you enter it again.</p>
            <button className="sign-in-button sign-in-button-second" disabled={busy || !text.trim()}>Sign in with this key</button>
          </form>
        </details>
        {isDevLoginAvailable && (
          <button className="sign-in-button sign-in-button-dev" disabled={busy} onClick={() => void signIn(devLogin)}>
            Development sign-in
          </button>
        )}
      </div>
    </main>
  );
};
