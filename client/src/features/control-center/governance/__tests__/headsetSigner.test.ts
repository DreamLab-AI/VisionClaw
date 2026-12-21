import { describe, it, expect } from 'vitest';
import {
  headsetSignerErrorMessage,
  parseErrorCode,
  parseHeadsetPairing,
  parseHeadsetPairings,
  isFinalNostrConnectStatus,
  parseNostrConnectOffer,
  parseNostrConnectStatus,
  validateDeviceCode,
  validateNostrConnectInput,
  validatePairingInput,
} from '../headsetSigner';

const DEVICE = 'ab'.repeat(32);
const SIGNER = 'cd'.repeat(32);
const CODE = 'K7QM2XWP';
const row = (over: Record<string, unknown> = {}) => ({
  device_pubkey: DEVICE,
  human_pubkey: 'ef'.repeat(32),
  signer_pubkey: SIGNER,
  relays: ['wss://relay.example'],
  client_pubkey: '12'.repeat(32),
  ...over,
});

describe('validatePairingInput', () => {
  it('accepts a good pair and lowercases the device key', () => {
    const r = validatePairingInput(` ${DEVICE.toUpperCase()} `, ' bunker://abc?relay=wss%3A%2F%2Fr ', CODE);
    expect(r).toEqual({ ok: true, devicePubkey: DEVICE, bunkerUri: 'bunker://abc?relay=wss%3A%2F%2Fr', deviceCode: CODE });
  });

  it('rejects a malformed device key', () => {
    for (const bad of ['', 'abc', 'zz'.repeat(32), 'ab'.repeat(31), 'ab'.repeat(33)]) {
      const r = validatePairingInput(bad, 'bunker://x', CODE);
      expect(r.ok).toBe(false);
      if (!r.ok) expect(r.field).toBe('deviceKey');
    }
  });

  it('refuses a nostrconnect URI with a clear message', () => {
    const r = validatePairingInput(DEVICE, 'nostrconnect://abc', CODE);
    expect(r.ok).toBe(false);
    if (!r.ok) {
      expect(r.field).toBe('bunkerUri');
      expect(r.message).toContain('bunker://');
      expect(r.message).toContain('nostrconnect://');
    }
  });

  it('rejects other or empty URIs', () => {
    for (const bad of ['', 'https://x', 'bunker://', 'BUNKER x']) {
      const r = validatePairingInput(DEVICE, bad, CODE);
      expect(r.ok).toBe(false);
      if (!r.ok) expect(r.field).toBe('bunkerUri');
    }
  });
});

describe('headset signer parsers', () => {
  it('parses a pairing and normalises the device key', () => {
    expect(parseHeadsetPairing(row({ device_pubkey: DEVICE.toUpperCase() }))).toEqual({
      devicePubkey: DEVICE,
      humanPubkey: 'ef'.repeat(32),
      signerPubkey: SIGNER,
      relays: ['wss://relay.example'],
      clientPubkey: '12'.repeat(32),
    });
  });

  it('drops non-string relays and tolerates missing optional fields', () => {
    const p = parseHeadsetPairing({ device_pubkey: DEVICE, signer_pubkey: SIGNER, relays: ['wss://a', 3, null, ''] });
    expect(p?.relays).toEqual(['wss://a']);
    expect(p?.humanPubkey).toBe('');
  });

  it('rejects malformed pairings', () => {
    for (const bad of [null, undefined, 'x', 7, [], {}, row({ device_pubkey: 'short' }), row({ signer_pubkey: 5 })]) {
      expect(parseHeadsetPairing(bad)).toBeNull();
    }
  });

  it('parses a list, skipping bad rows, and survives garbage', () => {
    expect(parseHeadsetPairings({ pairings: [row(), { nope: 1 }, null] })).toHaveLength(1);
    for (const bad of [null, undefined, 'x', 3, [], {}, { pairings: 'no' }]) {
      expect(parseHeadsetPairings(bad)).toEqual([]);
    }
  });

  it('reads an error code only when it is a non-empty string', () => {
    expect(parseErrorCode({ success: false, code: 'signer_refused' })).toBe('signer_refused');
    for (const bad of [null, 'x', {}, { code: 4 }, { code: '' }]) {
      expect(parseErrorCode(bad)).toBeUndefined();
    }
  });
});

describe('headsetSignerErrorMessage', () => {
  const codes = [
    'signer_uri_invalid',
    'device_key_invalid',
    'signer_user_mismatch',
    'signer_refused',
    'signer_protocol_error',
    'signer_timed_out',
    'signer_unreachable',
    'headset_signer_unavailable',
    'pairing_not_found',
    'device_proof_required',
    'device_paired_to_other',
  ];

  it('gives each known code its own plain sentence, not the fallback', () => {
    const seen = new Set<string>();
    for (const code of codes) {
      const msg = headsetSignerErrorMessage(code, 'FALLBACK');
      expect(msg).not.toBe('FALLBACK');
      expect(msg.endsWith('.')).toBe(true);
      seen.add(msg);
    }
    expect(seen.size).toBe(codes.length);
  });

  it('tells the human to approve on the signer when it times out', () => {
    expect(headsetSignerErrorMessage('signer_timed_out', 'x')).toContain('approve');
  });

  it('falls back for unknown or missing codes', () => {
    expect(headsetSignerErrorMessage('mystery', 'FALLBACK')).toBe('FALLBACK');
    expect(headsetSignerErrorMessage(undefined, 'FALLBACK')).toBe('FALLBACK');
  });
});

describe('validateDeviceCode', () => {
  it('strips spaces and hyphens and upper-cases', () => {
    expect(validateDeviceCode(' k7qm-2xwp ')).toEqual({ ok: true, deviceCode: CODE });
    expect(validateDeviceCode('k7 qm 2x wp')).toEqual({ ok: true, deviceCode: CODE });
  });

  it('rejects the wrong length or characters outside the alphabet', () => {
    for (const bad of ['', 'K7QM2XW', 'K7QM2XWPA', 'K7QM2XW0', 'K7QM2XW1', 'K7QM2XWI', 'K7QM2XWL', 'K7QM2XWO', 'K7QM_2XW']) {
      expect(validateDeviceCode(bad).ok).toBe(false);
    }
  });

  it('is required by both pairing validators, reported on the deviceCode field', () => {
    const pair = validatePairingInput(DEVICE, 'bunker://x', 'abc');
    expect(pair.ok).toBe(false);
    if (!pair.ok) expect(pair.field).toBe('deviceCode');
    const connect = validateNostrConnectInput(DEVICE, 'wss://a.example', '');
    expect(connect.ok).toBe(false);
    if (!connect.ok) expect(connect.field).toBe('deviceCode');
  });

  it('words the two device-proof refusals', () => {
    expect(headsetSignerErrorMessage('device_proof_required', 'x')).toContain('ask the headset for a new one');
    expect(headsetSignerErrorMessage('device_paired_to_other', 'x')).toContain('they must unpair it first');
  });
});

describe('validateNostrConnectInput', () => {
  it('accepts a device key and relays split by spaces, commas or lines, dropping duplicates', () => {
    const r = validateNostrConnectInput(` ${DEVICE.toUpperCase()} `, 'wss://a.example, wss://b.example\nwss://a.example  ws://c.example', CODE);
    expect(r).toEqual({
      ok: true,
      devicePubkey: DEVICE,
      relays: ['wss://a.example', 'wss://b.example', 'ws://c.example'],
      deviceCode: CODE,
    });
  });

  it('rejects a bad device key, no relays, too many relays and non-relay addresses', () => {
    const badDevice = validateNostrConnectInput('abc', 'wss://a.example', CODE);
    expect(badDevice.ok).toBe(false);
    if (!badDevice.ok) expect(badDevice.field).toBe('deviceKey');
    for (const text of ['', '  ,  ']) {
      const r = validateNostrConnectInput(DEVICE, text, CODE);
      expect(r.ok).toBe(false);
      if (!r.ok) expect(r.field).toBe('relays');
    }
    const many = Array.from({ length: 9 }, (_, i) => `wss://r${i}.example`).join(' ');
    expect(validateNostrConnectInput(DEVICE, many, CODE).ok).toBe(false);
    const http = validateNostrConnectInput(DEVICE, 'https://a.example', CODE);
    expect(http.ok).toBe(false);
    if (!http.ok) expect(http.message).toContain('https://a.example');
  });
});

describe('nostrconnect parsers', () => {
  it('parses the start answer and refuses one without a nostrconnect URI', () => {
    expect(
      parseNostrConnectOffer({ pairing_id: 'p1', uri: 'nostrconnect://abc?x=1', expires_in_secs: 300 }),
    ).toEqual({ pairingId: 'p1', uri: 'nostrconnect://abc?x=1', expiresInSecs: 300 });
    expect(parseNostrConnectOffer({ pairing_id: 'p1', uri: 'nostrconnect://abc' })?.expiresInSecs).toBe(300);
    expect(parseNostrConnectOffer({ pairing_id: 'p1', uri: 'bunker://abc' })).toBeNull();
    expect(parseNostrConnectOffer({ uri: 'nostrconnect://abc' })).toBeNull();
    expect(parseNostrConnectOffer(null)).toBeNull();
  });

  it('parses each state and ignores unknown or malformed ones', () => {
    expect(parseNostrConnectStatus({ state: 'waiting', pairing_id: 'p' })).toEqual({ state: 'waiting' });
    expect(parseNostrConnectStatus({ state: 'timed_out' })).toEqual({ state: 'timed_out' });
    expect(parseNostrConnectStatus({ state: 'failed', code: 'signer_user_mismatch', error: 'x' })).toEqual({
      state: 'failed',
      code: 'signer_user_mismatch',
      error: 'x',
    });
    const paired = parseNostrConnectStatus({ state: 'paired', pairing: row() });
    expect(paired && paired.state === 'paired' && paired.pairing.devicePubkey).toBe(DEVICE);
    expect(parseNostrConnectStatus({ state: 'paired', pairing: { nope: 1 } })).toBeNull();
    expect(parseNostrConnectStatus({ state: 'mystery' })).toBeNull();
    expect(parseNostrConnectStatus('waiting')).toBeNull();
  });

  it('knows which states are final', () => {
    expect(isFinalNostrConnectStatus({ state: 'waiting' })).toBe(false);
    expect(isFinalNostrConnectStatus({ state: 'timed_out' })).toBe(true);
    expect(isFinalNostrConnectStatus({ state: 'failed', code: undefined, error: 'x' })).toBe(true);
  });

  it('words the new error codes', () => {
    expect(headsetSignerErrorMessage('relays_invalid', 'fb')).not.toBe('fb');
    expect(headsetSignerErrorMessage('nostrconnect_pairing_not_found', 'fb')).not.toBe('fb');
  });
});
