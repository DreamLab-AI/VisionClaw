// Headset signer pairing panel (NIP-46 / Nostr Connect).
//
// The human pairs their own remote signer here so a headset, which holds only a
// device key, can ask that signer to sign each governance decision. The panel
// lists the human's paired headsets and lets them unpair one; unpairing deletes
// the server's per-pairing client key, so the headset can no longer request
// signatures. Same pill-and-glass-panel shape as the case queue beside it.

import React, { useState } from 'react';
import { Smartphone } from 'lucide-react';
import { GlassPanel } from '../primitives/GlassPanel';
import { shortKey } from './decisionHistory';
import { validatePairingInput } from './headsetSigner';
import { useHeadsetSigner } from './useHeadsetSigner';

const INPUT_CLASS =
  'w-full rounded bg-white/5 px-2 py-1 text-xs text-foreground placeholder:text-muted-foreground focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring';

export const HeadsetSignerPairing: React.FC = () => {
  const { pairings, loading, loadError, pairing, pair, unpair } = useHeadsetSigner();
  const [expanded, setExpanded] = useState(false);
  const [deviceKey, setDeviceKey] = useState('');
  const [bunkerUri, setBunkerUri] = useState('');
  const [error, setError] = useState<string | null>(null);
  const [removing, setRemoving] = useState<string | null>(null);

  const onPair = async (e: React.FormEvent) => {
    e.preventDefault();
    const checked = validatePairingInput(deviceKey, bunkerUri);
    if (!checked.ok) {
      setError(checked.message);
      return;
    }
    setError(null);
    const result = await pair(deviceKey, bunkerUri);
    if (result.ok) {
      setDeviceKey('');
      setBunkerUri('');
    } else {
      setError(result.error ?? 'The headset could not be paired.');
    }
  };

  const onUnpair = async (devicePubkey: string) => {
    setRemoving(devicePubkey);
    try {
      const result = await unpair(devicePubkey);
      setError(result.ok ? null : (result.error ?? 'The headset could not be unpaired.'));
    } finally {
      setRemoving(null);
    }
  };

  return (
    <div className="relative flex flex-col items-start gap-2" data-corner-item="headset-signer">
      {expanded && (
        <GlassPanel
          elevation="overlay"
          data-testid="headset-signer-panel"
          role="region"
          aria-label="Headset signer"
          className="w-80 max-h-[60vh] overflow-y-auto p-3 text-foreground"
        >
          <div className="flex items-center justify-between mb-2">
            <span className="text-sm font-semibold">Headset signer</span>
            <button
              type="button"
              aria-label="Close headset signer"
              onClick={() => setExpanded(false)}
              className="text-xs text-muted-foreground hover:text-foreground"
            >
              ✕
            </button>
          </div>

          <p className="mb-2 text-[11px] text-muted-foreground">
            The headset asks your own signer to sign each decision, and you approve it on your signer.
            Your key never leaves your signer.
          </p>

          <form onSubmit={onPair} className="space-y-2 mb-3">
            <label className="block text-[10px] text-muted-foreground">
              Headset device key
              <input
                type="text"
                data-testid="headset-device-key"
                value={deviceKey}
                onChange={(e) => setDeviceKey(e.target.value)}
                placeholder="64 hex characters, shown on the headset"
                autoComplete="off"
                spellCheck={false}
                disabled={pairing}
                className={INPUT_CLASS}
              />
            </label>
            <label className="block text-[10px] text-muted-foreground">
              Signer bunker URI
              <input
                type="text"
                data-testid="headset-bunker-uri"
                value={bunkerUri}
                onChange={(e) => setBunkerUri(e.target.value)}
                placeholder="bunker://…"
                autoComplete="off"
                spellCheck={false}
                disabled={pairing}
                className={INPUT_CLASS}
              />
            </label>
            <button
              type="submit"
              data-testid="headset-pair"
              disabled={pairing}
              className="text-xs px-2 py-1 rounded bg-white/15 hover:bg-white/25 disabled:opacity-60"
            >
              {pairing ? 'Waiting for your signer: approve the connection there' : 'Pair'}
            </button>
          </form>

          {(error || loadError) && (
            <p data-testid="headset-signer-error" role="alert" className="mb-2 text-[11px] text-red-400">
              {error ?? loadError}
            </p>
          )}

          {loading ? (
            <p className="text-xs text-muted-foreground">Loading paired headsets…</p>
          ) : pairings.length === 0 ? (
            <p className="text-xs text-muted-foreground">No headsets paired.</p>
          ) : (
            <ul className="space-y-2" aria-label="Paired headsets">
              {pairings.map((p) => (
                <li key={p.devicePubkey} data-testid="headset-pairing" className="rounded bg-white/5 p-2 text-[11px]">
                  <div>
                    Headset <span title={p.devicePubkey}>{shortKey(p.devicePubkey)}</span>
                  </div>
                  <div className="text-muted-foreground">
                    Signer <span title={p.signerPubkey}>{shortKey(p.signerPubkey)}</span>
                  </div>
                  {p.relays.length > 0 && (
                    <div className="text-muted-foreground break-all">Relays: {p.relays.join(', ')}</div>
                  )}
                  <button
                    type="button"
                    aria-label={`Unpair headset ${shortKey(p.devicePubkey)}`}
                    disabled={removing === p.devicePubkey}
                    onClick={() => onUnpair(p.devicePubkey)}
                    className="mt-1 text-[10px] px-2 py-0.5 rounded bg-white/10 hover:bg-white/20 disabled:opacity-60"
                  >
                    Unpair
                  </button>
                </li>
              ))}
            </ul>
          )}
        </GlassPanel>
      )}

      <button
        type="button"
        data-testid="headset-signer-indicator"
        aria-label="Headset signer"
        aria-expanded={expanded}
        onClick={() => setExpanded((v) => !v)}
        className="cc-glass flex items-center gap-1.5 px-3 py-1.5 rounded-full text-xs text-foreground hover:text-primary focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"
      >
        <Smartphone size={13} aria-hidden="true" />
        Headset signer
      </button>
    </div>
  );
};

HeadsetSignerPairing.displayName = 'HeadsetSignerPairing';

export default HeadsetSignerPairing;
