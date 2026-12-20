import { describe, it, expect } from 'vitest';
import {
  headsetSignerErrorMessage,
  parseErrorCode,
  parseHeadsetPairing,
  parseHeadsetPairings,
  validatePairingInput,
} from '../headsetSigner';

const DEVICE = 'ab'.repeat(32);
const SIGNER = 'cd'.repeat(32);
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
    const r = validatePairingInput(` ${DEVICE.toUpperCase()} `, ' bunker://abc?relay=wss%3A%2F%2Fr ');
    expect(r).toEqual({ ok: true, devicePubkey: DEVICE, bunkerUri: 'bunker://abc?relay=wss%3A%2F%2Fr' });
  });

  it('rejects a malformed device key', () => {
    for (const bad of ['', 'abc', 'zz'.repeat(32), 'ab'.repeat(31), 'ab'.repeat(33)]) {
      const r = validatePairingInput(bad, 'bunker://x');
      expect(r.ok).toBe(false);
      if (!r.ok) expect(r.field).toBe('deviceKey');
    }
  });

  it('refuses a nostrconnect URI with a clear message', () => {
    const r = validatePairingInput(DEVICE, 'nostrconnect://abc');
    expect(r.ok).toBe(false);
    if (!r.ok) {
      expect(r.field).toBe('bunkerUri');
      expect(r.message).toContain('bunker://');
      expect(r.message).toContain('nostrconnect://');
    }
  });

  it('rejects other or empty URIs', () => {
    for (const bad of ['', 'https://x', 'bunker://', 'BUNKER x']) {
      const r = validatePairingInput(DEVICE, bad);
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
