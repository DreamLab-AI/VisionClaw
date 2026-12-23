/**
 * The role rules as the screen needs them. The server is the authority
 * (`UserRole::can_assign` and the role store); these mirror it only so that the
 * screen does not offer what will be refused.
 */
import { nip19 } from 'nostr-tools';

/** Highest first, the order they are listed in. */
export const ROLES = ['owner', 'admin', 'editor', 'viewer'] as const;
export type Role = (typeof ROLES)[number];

export const ROLE_NAME: Record<Role, string> = {
  owner: 'Owner',
  admin: 'Admin',
  editor: 'Editor',
  viewer: 'Viewer',
};

export const ROLE_SUMMARY: Record<Role, string> = {
  owner: 'Everything, including who is an owner or an admin.',
  admin: 'Changes settings, and manages editors and viewers.',
  editor: 'Reads and changes the graph.',
  viewer: 'Reads only.',
};

export function isRole(value: unknown): value is Role {
  return typeof value === 'string' && (ROLES as readonly string[]).includes(value);
}

export function canManageRoles(role: Role): boolean {
  return role === 'owner' || role === 'admin';
}

export function canModify(caller: Role, target: Role): boolean {
  return caller === 'owner' || (caller === 'admin' && (target === 'editor' || target === 'viewer'));
}

export function assignableRoles(caller: Role): Role[] {
  return ROLES.filter((role) => canModify(caller, role));
}

/** Removals, and anything that makes or unmakes an owner, are confirmed first. `next` null means removal. */
export function changeNeedsConfirm(current: Role | undefined, next: Role | null): boolean {
  return next === null || next === 'owner' || current === 'owner';
}

export type ParsedKey =
  | { ok: true; hex: string }
  | { ok: false; reason: 'empty' | 'secret' | 'malformed'; message: string };

const HEX_64 = /^[0-9a-f]{64}$/;

/**
 * Read a public key typed or pasted as hex, npub, `nostr:npub…` or `did:nostr:<hex>`.
 * A private key is recognised by its prefix alone and never decoded.
 */
export function parsePublicKey(input: string): ParsedKey {
  const text = input.trim().replace(/^(nostr:|did:nostr:)/i, '').toLowerCase();
  if (!text) return { ok: false, reason: 'empty', message: 'Enter their public key first.' };
  if (text.startsWith('nsec1') || text.startsWith('ncryptsec1')) {
    return {
      ok: false,
      reason: 'secret',
      message:
        'That is a private key, so it has been cleared and nothing was sent. Never share it: ask for the public key, which starts with npub1.',
    };
  }
  if (HEX_64.test(text)) return { ok: true, hex: text };
  if (text.startsWith('npub1')) {
    try {
      const decoded = nip19.decode(text);
      if (decoded.type === 'npub' && HEX_64.test(decoded.data)) return { ok: true, hex: decoded.data };
    } catch {
      // A mistyped npub fails its checksum; reported below.
    }
  }
  return {
    ok: false,
    reason: 'malformed',
    message: 'That is not a public key. Paste an npub (npub1…) or 64 hexadecimal characters.',
  };
}

export function npubOf(hex: string): string {
  return HEX_64.test(hex) ? nip19.npubEncode(hex) : hex;
}

export function shortNpub(hex: string): string {
  if (!HEX_64.test(hex)) return hex;
  const npub = nip19.npubEncode(hex);
  return `${npub.slice(0, 10)}…${npub.slice(-6)}`;
}
