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

/** The alphabet of the one-time pairing code a headset displays (no I, L, O, 0 or 1). */
const DEVICE_CODE = /^[ABCDEFGHJKMNPQRSTUVWXYZ23456789]{8}$/;

/** Result of checking the pairing code the human read off the headset. */
export type DeviceCodeResult = { ok: true; deviceCode: string } | { ok: false; message: string };

/**
 * Normalise and check the headset's one-time pairing code: spaces and hyphens
 * are dropped and letters upper-cased, then exactly 8 characters of the code
 * alphabet must remain.
 */
export function validateDeviceCode(input: string): DeviceCodeResult {
  const code = input.replace(/[\s-]+/g, '').toUpperCase();
  if (!DEVICE_CODE.test(code)) {
    return {
      ok: false,
      message:
        'The pairing code shown on the headset must be 8 characters (letters and digits; it has no I, L, O, 0 or 1).',
    };
  }
  return { ok: true, deviceCode: code };
}

/** What the human typed, checked and normalised for the pair request. */
export type PairingInputResult =
  | { ok: true; devicePubkey: string; bunkerUri: string; deviceCode: string }
  | { ok: false; field: 'deviceKey' | 'bunkerUri' | 'deviceCode'; message: string };

/** Check the two inputs before anything is sent. The device key is normalised to lowercase. */
export function validatePairingInput(deviceKey: string, bunkerUri: string, deviceCode: string): PairingInputResult {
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
        'This is a nostrconnect:// link. This field takes the signer\'s own bunker:// URI; to pair with a code your signer scans, use Pair by code instead.',
    };
  }
  if (!uri.startsWith('bunker://') || uri.length <= 'bunker://'.length) {
    return {
      ok: false,
      field: 'bunkerUri',
      message: 'The signer URI must start with bunker://, as given by your signer.',
    };
  }
  const code = validateDeviceCode(deviceCode);
  if (!code.ok) return { ok: false, field: 'deviceCode', message: code.message };
  return { ok: true, devicePubkey: device.toLowerCase(), bunkerUri: uri, deviceCode: code.deviceCode };
}

/** The most relays a pair-by-code request may name (the server's limit). */
export const MAX_NOSTRCONNECT_RELAYS = 8;

/** What the human typed for pairing by code, checked and normalised for the start request. */
export type NostrConnectInputResult =
  | { ok: true; devicePubkey: string; relays: string[]; deviceCode: string }
  | { ok: false; field: 'deviceKey' | 'relays' | 'deviceCode'; message: string };

/**
 * Check the device key and the relay list (separated by spaces, commas or new lines) before
 * anything is sent. Relays must be ws:// or wss:// addresses; duplicates are dropped.
 */
export function validateNostrConnectInput(
  deviceKey: string,
  relaysText: string,
  deviceCode: string,
): NostrConnectInputResult {
  const device = deviceKey.trim();
  if (!HEX_64.test(device)) {
    return {
      ok: false,
      field: 'deviceKey',
      message: 'The headset device key must be 64 hexadecimal characters, as shown on the headset.',
    };
  }
  const relays = Array.from(new Set(relaysText.split(/[\s,]+/).filter((r) => r.length > 0)));
  if (relays.length === 0) {
    return { ok: false, field: 'relays', message: 'Give at least one relay your signer is connected to.' };
  }
  if (relays.length > MAX_NOSTRCONNECT_RELAYS) {
    return { ok: false, field: 'relays', message: `Give at most ${MAX_NOSTRCONNECT_RELAYS} relays.` };
  }
  const bad = relays.find((r) => !/^wss?:\/\/[^/\s]+/i.test(r));
  if (bad) {
    return { ok: false, field: 'relays', message: `"${bad}" is not a relay address; it must start with wss:// or ws://.` };
  }
  const code = validateDeviceCode(deviceCode);
  if (!code.ok) return { ok: false, field: 'deviceCode', message: code.message };
  return { ok: true, devicePubkey: device.toLowerCase(), relays, deviceCode: code.deviceCode };
}

/** The server's answer to starting a pairing by code. */
export interface NostrConnectOffer {
  pairingId: string;
  /** The `nostrconnect://` URI the human's signer scans. */
  uri: string;
  /** How long the server listens for the signer, in seconds. */
  expiresInSecs: number;
}

/** Parse the start answer; `null` when it has no id or no `nostrconnect://` URI. */
export function parseNostrConnectOffer(raw: unknown): NostrConnectOffer | null {
  if (!raw || typeof raw !== 'object') return null;
  const r = raw as Record<string, unknown>;
  const pairingId = str(r.pairing_id);
  const uri = str(r.uri);
  if (!pairingId || !uri || !uri.toLowerCase().startsWith('nostrconnect://')) return null;
  const expires = typeof r.expires_in_secs === 'number' && r.expires_in_secs > 0 ? r.expires_in_secs : 300;
  return { pairingId, uri, expiresInSecs: expires };
}

/** Where a pairing by code stands, as the status route reports it. */
export type NostrConnectStatus =
  | { state: 'waiting' }
  | { state: 'paired'; pairing: HeadsetPairing }
  | { state: 'failed'; code: string | undefined; error: string }
  | { state: 'timed_out' };

/** Parse the status answer; `null` for anything that is not a known state (the poll keeps waiting). */
export function parseNostrConnectStatus(raw: unknown): NostrConnectStatus | null {
  if (!raw || typeof raw !== 'object') return null;
  const r = raw as Record<string, unknown>;
  switch (r.state) {
    case 'waiting':
      return { state: 'waiting' };
    case 'timed_out':
      return { state: 'timed_out' };
    case 'paired': {
      const pairing = parseHeadsetPairing(r.pairing);
      return pairing ? { state: 'paired', pairing } : null;
    }
    case 'failed':
      return {
        state: 'failed',
        code: str(r.code) ?? undefined,
        error: str(r.error) ?? 'The headset could not be paired.',
      };
    default:
      return null;
  }
}

/** True once the status will not change again. */
export function isFinalNostrConnectStatus(status: NostrConnectStatus): boolean {
  return status.state !== 'waiting';
}

/** A server error code in plain words for the human; `fallback` covers unknown codes. */
export function headsetSignerErrorMessage(code: string | undefined, fallback: string): string {
  switch (code) {
    case 'relays_invalid':
      return 'One of the relay addresses is not valid. Use wss:// addresses of relays your signer is connected to.';
    case 'nostrconnect_pairing_not_found':
      return 'That pairing code is no longer known to the server. Start again.';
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
    case 'device_proof_required':
      return 'The pairing code is missing, wrong, used or expired; ask the headset for a new one.';
    case 'device_paired_to_other':
      return 'This headset is paired to someone else; they must unpair it first.';
    case 'pairing_not_found':
      return 'That headset is no longer paired.';
    default:
      return fallback;
  }
}
