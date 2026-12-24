// The pure rules the screen uses to draw itself: who may change whom, what a
// typed key means, and when to ask before acting. The server decides; these
// only keep the screen honest.

import { describe, it, expect } from 'vitest';
import { nip19 } from 'nostr-tools';
import { getPublicKey } from 'nostr-tools/pure';
import { hexToBytes } from 'nostr-tools/utils';
import {
  ROLES,
  assignableRoles,
  canManageRoles,
  canModify,
  changeNeedsConfirm,
  parsePublicKey,
  shortNpub,
} from '../roleModel';

const HEX = '3bf0c63fcb93463407af97a5e5ee64fa883d107ef9e558472c4eb9aaaefa459d';
const NPUB = nip19.npubEncode(HEX);

describe('parsePublicKey', () => {
  it.each([
    ['hex', HEX],
    ['upper-case hex', HEX.toUpperCase()],
    ['npub', NPUB],
    ['nostr: link', `nostr:${NPUB}`],
    ['did:nostr', `did:nostr:${HEX}`],
    ['surrounding space', `  ${NPUB}\n`],
  ])('accepts %s', (_name, input) => {
    expect(parsePublicKey(input)).toMatchObject({ ok: true, hex: HEX });
  });

  it.each([
    ['too short', HEX.slice(1)],
    ['too long', `${HEX}a`],
    ['not hex', `${HEX.slice(1)}g`],
    ['damaged npub', `${NPUB.slice(0, -1)}${NPUB.endsWith('q') ? 'p' : 'q'}`],
    ['an event id', nip19.noteEncode(HEX)],
    ['words', 'my headset'],
  ])('refuses a malformed key: %s', (_name, input) => {
    const result = parsePublicKey(input);
    expect(result).toMatchObject({ ok: false, reason: 'malformed' });
  });

  it('asks for a key when there is none', () => {
    expect(parsePublicKey('   ')).toMatchObject({ ok: false, reason: 'empty' });
  });

  // An nsec is a private key: it must never be decoded or kept.
  it.each(['nsec1qqqqqqqq', 'NSEC1ABC', `nostr:nsec1${'q'.repeat(58)}`, 'ncryptsec1qqqq'])(
    'recognises a private key without reading it: %s',
    (input) => {
      const result = parsePublicKey(input);
      expect(result).toMatchObject({ ok: false, reason: 'secret' });
      expect(JSON.stringify(result)).not.toContain(input);
    },
  );
});

describe('private keys that do not look like one at first', () => {
  const NSEC = nip19.nsecEncode(hexToBytes(HEX));
  it.each([
    ['in quotation marks', `"${NSEC}"`],
    ['after a label', `nsec: ${NSEC}`],
    ['with a hidden character inside', `ns\u200bec1${NSEC.slice(5)}`],
    ['with a hidden character in front', `\ufeff${NSEC}`],
    ['broken over lines', `${NSEC.slice(0, 3)}\n${NSEC.slice(3)}`],
    ['inside a link', `https://example.org/?k=${NSEC}&x=1`],
    ['in full-width letters', `ｎｓｅｃ1${NSEC.slice(5)}`],
    ['without its prefix', NSEC.slice(5)],
  ])('recognises one %s', (_name, input) => {
    expect(parsePublicKey(input)).toMatchObject({ ok: false, reason: 'secret' });
  });

  it('recognises raw hex that is the private key of somebody it knows', () => {
    const owner = getPublicKey(hexToBytes(HEX));
    expect(parsePublicKey(HEX, [owner])).toMatchObject({ ok: false, reason: 'secret' });
    expect(parsePublicKey(`did:nostr:${HEX.toUpperCase()}`, [owner])).toMatchObject({ ok: false, reason: 'secret' });
    expect(parsePublicKey(owner, [owner])).toMatchObject({ ok: true, hex: owner });
  });

  it('says when nothing in the text shows that it is a public key', () => {
    expect(parsePublicKey(HEX)).toEqual({ ok: true, hex: HEX, unproven: true });
    expect(parsePublicKey(NPUB)).toEqual({ ok: true, hex: HEX, unproven: false });
    expect(parsePublicKey(`did:nostr:${HEX}`)).toEqual({ ok: true, hex: HEX, unproven: false });
  });
});

describe('shortNpub', () => {
  it('shows the start and end of the npub', () => {
    expect(shortNpub(HEX)).toBe(`${NPUB.slice(0, 10)}…${NPUB.slice(-6)}`);
  });

  it('shows what it was given when it is not a key', () => {
    expect(shortNpub('bootstrap')).toBe('bootstrap');
  });
});

describe('who may change whom (mirrors UserRole::can_assign)', () => {
  it('lets owners and admins manage roles, and nobody else', () => {
    expect(ROLES.filter(canManageRoles)).toEqual(['owner', 'admin']);
  });

  it('lets an owner give any role', () => {
    expect(assignableRoles('owner')).toEqual(ROLES);
  });

  it('lets an admin give and change only editor and viewer', () => {
    expect(assignableRoles('admin')).toEqual(['editor', 'viewer']);
    expect(canModify('admin', 'owner')).toBe(false);
    expect(canModify('admin', 'admin')).toBe(false);
    expect(canModify('admin', 'editor')).toBe(true);
  });
});

describe('changeNeedsConfirm', () => {
  it('asks before any removal and before any change that touches an owner', () => {
    expect(changeNeedsConfirm('viewer', null)).toBe(true);
    expect(changeNeedsConfirm('owner', 'admin')).toBe(true);
    expect(changeNeedsConfirm('admin', 'owner')).toBe(true);
    expect(changeNeedsConfirm(undefined, 'owner')).toBe(true);
  });

  it('asks before making an admin', () => {
    expect(changeNeedsConfirm(undefined, 'admin')).toBe(true);
    expect(changeNeedsConfirm('editor', 'admin')).toBe(true);
  });

  it('does not ask for an ordinary grant', () => {
    expect(changeNeedsConfirm('admin', 'editor')).toBe(false);
    expect(changeNeedsConfirm(undefined, 'viewer')).toBe(false);
    expect(changeNeedsConfirm('viewer', 'editor')).toBe(false);
  });
});
