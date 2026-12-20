// Headset signer pairing (NIP-46 / Nostr Connect).
//
// A VR headset holds only a device key. To make an attributed governance
// decision from the headset, the human pairs their own remote signer (for
// example a bunker app on their phone) from the control centre; the server then
// asks that signer to sign each headset decision and the human approves it on
// the signer. The human's key never reaches the headset or the server.
//
// This module is the pure part: wire types, defensive parsers for unknown JSON,
// the client-side input validator, and the plain-language error sentences.

/** One pairing as the server returns it. It carries no secrets. */
export interface HeadsetPairing {
  /** The headset's device key, 64 lowercase hex. */
  devicePubkey: string;
  /** The signed-in human's key. */
  humanPubkey: string;
  /** The key the human's signer signs with. */
  signerPubkey: string;
  /** Relays the server talks to the signer over. */
  relays: string[];
  /** The server's per-pairing client key. */
  clientPubkey: string;
}

const HEX_64 = /^[0-9a-fA-F]{64}$/;

function str(v: unknown): string | null {
  return typeof v === 'string' && v.length > 0 ? v : null;
}

/** Parse one pairing object; `null` when it is not a usable pairing. */
export function parseHeadsetPairing(raw: unknown): HeadsetPairing | null {
  if (!raw || typeof raw !== 'object') return null;
  const r = raw as Record<string, unknown>;
  const device = str(r.device_pubkey);
  const signer = str(r.signer_pubkey);
  if (!device || !signer || !HEX_64.test(device)) return null;
  const relays = Array.isArray(r.relays)
    ? r.relays.filter((x): x is string => typeof x === 'string' && x.length > 0)
    : [];
  return {
    devicePubkey: device.toLowerCase(),
    humanPubkey: str(r.human_pubkey) ?? '',
    signerPubkey: signer,
    relays,
    clientPubkey: str(r.client_pubkey) ?? '',
  };
}

/** Parse `GET .../pairings`; malformed input gives an empty list, bad rows are dropped. */
export function parseHeadsetPairings(raw: unknown): HeadsetPairing[] {
  if (!raw || typeof raw !== 'object') return [];
  const list = (raw as { pairings?: unknown }).pairings;
  if (!Array.isArray(list)) return [];
  const out: HeadsetPairing[] = [];
  for (const row of list) {
    const parsed = parseHeadsetPairing(row);
    if (parsed) out.push(parsed);
  }
  return out;
}

/** The `code` of a server error body (`{ success: false, code, error }`), if present. */
export function parseErrorCode(body: unknown): string | undefined {
  if (!body || typeof body !== 'object') return undefined;
  const code = (body as { code?: unknown }).code;
  return typeof code === 'string' && code.length > 0 ? code : undefined;
}

/** What the human typed, checked and normalised for the pair request. */
export type PairingInputResult =
  | { ok: true; devicePubkey: string; bunkerUri: string }
  | { ok: false; field: 'deviceKey' | 'bunkerUri'; message: string };

/** Check the two inputs before anything is sent. The device key is normalised to lowercase. */
export function validatePairingInput(deviceKey: string, bunkerUri: string): PairingInputResult {
  const device = deviceKey.trim();
  if (!HEX_64.test(device)) {
    return {
      ok: false,
      field: 'deviceKey',
      message: 'The headset device key must be 64 hexadecimal characters, as shown on the headset.',
    };
  }
  const uri = bunkerUri.trim();
  if (uri.toLowerCase().startsWith('nostrconnect://')) {
    return {
      ok: false,
      field: 'bunkerUri',
      message:
        'This is a nostrconnect:// link. The server only accepts the signer\'s own bunker:// URI; copy that from your signer instead.',
    };
  }
  if (!uri.startsWith('bunker://') || uri.length <= 'bunker://'.length) {
    return {
      ok: false,
      field: 'bunkerUri',
      message: 'The signer URI must start with bunker://, as given by your signer.',
    };
  }
  return { ok: true, devicePubkey: device.toLowerCase(), bunkerUri: uri };
}

/** A server error code in plain words for the human; `fallback` covers unknown codes. */
export function headsetSignerErrorMessage(code: string | undefined, fallback: string): string {
  switch (code) {
    case 'signer_uri_invalid':
      return 'The signer URI is not a valid bunker:// address. Copy it again from your signer.';
    case 'device_key_invalid':
      return 'The headset device key is not valid. Check it against the key shown on the headset.';
    case 'signer_user_mismatch':
      return 'That signer signs as a different person from the one signed in here, so it cannot be paired. Use your own signer.';
    case 'signer_refused':
      return 'Your signer refused the connection. Approve it on your signer and try again.';
    case 'signer_protocol_error':
      return 'Your signer answered in a way the server could not understand. Check that it supports Nostr Connect and try again.';
    case 'signer_timed_out':
      return 'Your signer did not answer in time. Open it, approve the connection when it asks, and try again.';
    case 'signer_unreachable':
      return 'The server could not reach your signer through its relays. Check the signer is online and try again.';
    case 'headset_signer_unavailable':
      return 'Headset signing is not available on this server right now.';
    case 'pairing_not_found':
      return 'That headset is no longer paired.';
    default:
      return fallback;
  }
}
