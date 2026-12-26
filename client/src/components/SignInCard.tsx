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
  if (/^[0-9a-f]{64}$/i.test(typed)) {
    const key = hexToBytes(typed.toLowerCase());
    try {
      getPublicKey(key);
      return { key };
    } catch {
      return { problem: 'This number is not a possible key.' };
    }
  }
  if (/^[0-9a-f]*$/i.test(typed)) return { problem: `A hex key has 64 characters, this has ${typed.length}.` };
  return { problem: 'Enter a key that starts with nsec1, or one of 64 hex characters.' };
}

type Way = 'extension' | 'key' | 'dev';

/**
 * Sign in with a Nostr signing extension or one's own key. App shows it until the auth service reports a user.
 * `notice` says why a sign-in has ended.
 */
export const SignInCard: React.FC<{ notice?: string }> = ({ notice }) => {
  const { isDevLoginAvailable, devLogin, hasNip07, login } = useNostrAuth();
  // An extension that never answers holds up its own button only.
  const [busy, setBusy] = useState<readonly Way[]>([]);
  const [error, setError] = useState<{ way: Way; text: string } | null>(null);
  // Its own state: an extension found while a key is typed must not close the form.
  const [keyOpen, setKeyOpen] = useState(!hasNip07);
  const [text, setText] = useState('');
  const [shown, setShown] = useState(false);

  const signIn = async (way: Way, how: () => Promise<unknown>) => {
    if (busy.includes(way)) return;
    setBusy((ways) => [...ways, way]);
    setError(null);
    try {
      await how();
    } catch (e) {
      setError({ way, text: e instanceof Error ? e.message : 'Signing in failed' });
    } finally {
      setBusy((ways) => ways.filter((w) => w !== way));
    }
  };

  const signInWithKey = (event: React.FormEvent) => {
    event.preventDefault();
    const read = readSecretKey(text);
    if ('problem' in read) {
      setError({ way: 'key', text: read.problem });
      return;
    }
    void signIn('key', async () => {
      await nostrAuth.loginWithKey(getPublicKey(read.key), read.key);
      setText('');
    });
  };

  return (
    <main className="sign-in-screen">
      <div className="sign-in-card">
        <h1>VisionClaw</h1>
        <p>See your knowledge in three dimensions.</p>
        {hasNip07 ? (
          <button className="sign-in-button" aria-disabled={busy.includes('extension')} onClick={() => void signIn('extension', login)}>
            {busy.includes('extension') ? 'Waiting for the extension…' : 'Sign in with your signing extension'}
          </button>
        ) : (
          <p className="sign-in-note">
            You sign in with a Nostr key. The safest place for it is a signing extension in this browser, and none was
            found. Install one and reload this page.
          </p>
        )}
        {notice && !error && busy.length === 0 && <p className="sign-in-error" role="status">{notice}</p>}
        {error && <p id="sign-in-error" className="sign-in-error" role="alert">{error.text}</p>}
        <details open={keyOpen} onToggle={(e) => setKeyOpen(e.currentTarget.open)}>
          <summary>Use a private key</summary>
          <form onSubmit={signInWithKey}>
            <label htmlFor="sign-in-key">Private key</label>
            <div className="sign-in-key">
              <input
                id="sign-in-key"
                type={shown ? 'text' : 'password'}
                placeholder="nsec1… or 64 hex characters"
                value={text}
                onChange={(e) => { setText(e.target.value); setError(null); }}
                aria-invalid={error?.way === 'key'}
                aria-describedby={error?.way === 'key' ? 'sign-in-error' : undefined}
                autoComplete="off"
                spellCheck={false}
              />
              <button type="button" aria-label="Show the key" aria-pressed={shown} onClick={() => setShown(!shown)}>Show</button>
            </div>
            <p>Only on a device you trust. The key is kept in this tab&apos;s memory only, and a reload forgets it.</p>
            <button className="sign-in-button sign-in-button-second" disabled={!text.trim()} aria-disabled={busy.includes('key')}>Sign in with this key</button>
          </form>
        </details>
        {isDevLoginAvailable && (
          <button className="sign-in-button sign-in-button-dev" onClick={() => void signIn('dev', devLogin)}>
            Development sign-in
          </button>
        )}
      </div>
    </main>
  );
};
