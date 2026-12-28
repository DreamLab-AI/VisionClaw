// Headset signer pairing panel (NIP-46 / Nostr Connect).
//
// The human pairs their own remote signer here so a headset, which holds only a
// device key, can ask that signer to sign each governance decision. The panel
// lists the human's paired headsets and lets them unpair one; unpairing deletes
// the server's per-pairing client key, so the headset can no longer request
// signatures. Same pill-and-glass-panel shape as the case queue beside it.

import React, { useMemo, useState } from 'react';
import { Smartphone } from 'lucide-react';
import { encode } from 'uqr';
import { CornerPanel, useCornerPanel } from '../primitives/CornerPanel';
import { shortKey } from './decisionHistory';
import { headsetSignerErrorMessage, validateNostrConnectInput, validatePairingInput } from './headsetSigner';
import { useHeadsetSigner } from './useHeadsetSigner';

const INPUT_CLASS =
  'w-full rounded bg-white/5 px-2 py-1 text-xs text-foreground placeholder:text-muted-foreground focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring';

/** The code as a picture for the signer's camera: black on white with its quiet zone, on any theme. */
const CodePicture: React.FC<{ text: string }> = ({ text }) => {
  const { size, path } = useMemo(() => {
    const code = encode(text, { ecc: 'M', border: 4 });
    const squares = code.data.flatMap((row, y) => row.flatMap((dark, x) => (dark ? [`M${x} ${y}h1v1h-1z`] : [])));
    return { size: code.size, path: squares.join('') };
  }, [text]);
  return (
    <svg
      role="img"
      aria-label="QR code of the nostrconnect code"
      data-testid="headset-code-qr"
      viewBox={`0 0 ${size} ${size}`}
      shapeRendering="crispEdges"
      className="block w-full max-w-64"
    >
      <rect width={size} height={size} fill="#fff" />
      <path d={path} fill="#000" />
    </svg>
  );
};

export const HeadsetSignerPairing: React.FC = () => {
  const { pairings, loading, loadError, pairing, pair, unpair, codePairing, startCode, cancelCode } =
    useHeadsetSigner();
  const { cornerId, open: expanded, setOpen: setExpanded, toggle } = useCornerPanel('left', 'headset-signer');
  const [deviceKey, setDeviceKey] = useState('');
  const [bunkerUri, setBunkerUri] = useState('');
  const [deviceCode, setDeviceCode] = useState('');
  const [error, setError] = useState<string | null>(null);
  const [removing, setRemoving] = useState<string | null>(null);
  const [relaysText, setRelaysText] = useState('');
  const [codeError, setCodeError] = useState<string | null>(null);
  const [startingCode, setStartingCode] = useState(false);
  const [copied, setCopied] = useState(false);

  const onPairByCode = async () => {
    const checked = validateNostrConnectInput(deviceKey, relaysText, deviceCode);
    if (!checked.ok) {
      setCodeError(checked.message);
      return;
    }
    setCodeError(null);
    setStartingCode(true);
    try {
      const result = await startCode(deviceKey, relaysText, deviceCode);
      if (!result.ok) setCodeError(result.error ?? 'A pairing code could not be made.');
    } finally {
      setStartingCode(false);
    }
  };

  const onCopy = async (uri: string) => {
    try {
      await navigator.clipboard.writeText(uri);
      setCopied(true);
    } catch {
      setCopied(false);
      setCodeError('The code could not be copied; select it and copy it by hand.');
    }
  };

  const onPair = async (e: React.FormEvent) => {
    e.preventDefault();
    const checked = validatePairingInput(deviceKey, bunkerUri, deviceCode);
    if (!checked.ok) {
      setError(checked.message);
      return;
    }
    setError(null);
    const result = await pair(deviceKey, bunkerUri, deviceCode);
    if (result.ok) {
      setDeviceKey('');
      setBunkerUri('');
      setDeviceCode('');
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
    <div className="relative flex flex-col items-start gap-2" data-corner-item={cornerId}>
      {expanded && (
        <CornerPanel
          side="left"
          data-testid="headset-signer-panel"
          aria-label="Headset signer"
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
              Pairing code shown on the headset
              <input
                type="text"
                data-testid="headset-device-code"
                value={deviceCode}
                onChange={(e) => setDeviceCode(e.target.value)}
                placeholder="8 characters, e.g. K7QM-2XWP"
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

          <div className="mb-3 space-y-2 border-t border-white/10 pt-2" data-testid="headset-code-section">
            <span className="block text-[11px] font-semibold">Pair by code</span>
            <p className="text-[10px] text-muted-foreground">
              Uses the device key and pairing code above. Your signer scans the code instead of you pasting a bunker URI.
            </p>
            <label className="block text-[10px] text-muted-foreground">
              Relays your signer uses (space or comma separated)
              <input
                type="text"
                data-testid="headset-code-relays"
                value={relaysText}
                onChange={(e) => setRelaysText(e.target.value)}
                placeholder="wss://relay.example"
                autoComplete="off"
                spellCheck={false}
                disabled={startingCode || codePairing?.status.state === 'waiting'}
                className={INPUT_CLASS}
              />
            </label>
            <button
              type="button"
              data-testid="headset-code-start"
              onClick={onPairByCode}
              disabled={startingCode || codePairing?.status.state === 'waiting'}
              className="text-xs px-2 py-1 rounded bg-white/15 hover:bg-white/25 disabled:opacity-60"
            >
              Pair by code
            </button>
            {codeError && (
              <p data-testid="headset-code-error" role="alert" className="text-[11px] text-red-400">
                {codeError}
              </p>
            )}
            {codePairing && (
              <div data-testid="headset-code-panel" className="rounded bg-white/5 p-2 text-[11px] space-y-1">
                {codePairing.status.state === 'waiting' && (
                  <>
                    <p data-testid="headset-code-waiting">
                      Waiting for your signer: scan this code with it and approve the connection. The code
                      works for {Math.round(codePairing.offer.expiresInSecs / 60)} minutes.
                    </p>
                    <CodePicture text={codePairing.offer.uri} />
                    <textarea
                      readOnly
                      data-testid="headset-code-uri"
                      aria-label="nostrconnect code"
                      value={codePairing.offer.uri}
                      onFocus={(e) => e.currentTarget.select()}
                      rows={4}
                      className={`${INPUT_CLASS} break-all`}
                    />
                    <button
                      type="button"
                      data-testid="headset-code-copy"
                      onClick={() => onCopy(codePairing.offer.uri)}
                      className="text-[10px] px-2 py-0.5 rounded bg-white/10 hover:bg-white/20"
                    >
                      {copied ? 'Copied' : 'Copy code'}
                    </button>{' '}
                    <button
                      type="button"
                      data-testid="headset-code-cancel"
                      onClick={() => {
                        cancelCode();
                        setCopied(false);
                      }}
                      className="text-[10px] px-2 py-0.5 rounded bg-white/10 hover:bg-white/20"
                    >
                      Cancel
                    </button>
                  </>
                )}
                {codePairing.status.state === 'paired' && (
                  <p data-testid="headset-code-paired">
                    Paired: headset {shortKey(codePairing.status.pairing.devicePubkey)} is bound to your signer.
                  </p>
                )}
                {codePairing.status.state === 'failed' && (
                  <p data-testid="headset-code-failed" role="alert" className="text-red-400">
                    {headsetSignerErrorMessage(codePairing.status.code, codePairing.status.error)}
                  </p>
                )}
                {codePairing.status.state === 'timed_out' && (
                  <p data-testid="headset-code-timed-out" role="alert" className="text-red-400">
                    Nobody scanned the code in time. Start again to get a new one.
                  </p>
                )}
                {codePairing.status.state !== 'waiting' && (
                  <button
                    type="button"
                    data-testid="headset-code-dismiss"
                    onClick={() => {
                      cancelCode();
                      setCopied(false);
                    }}
                    className="text-[10px] px-2 py-0.5 rounded bg-white/10 hover:bg-white/20"
                  >
                    Dismiss
                  </button>
                )}
              </div>
            )}
          </div>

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
        </CornerPanel>
      )}

      <button
        type="button"
        data-testid="headset-signer-indicator"
        aria-label="Headset signer"
        aria-expanded={expanded}
        onClick={toggle}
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
