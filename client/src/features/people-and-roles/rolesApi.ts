/**
 * The existing RBAC routes (`src/handlers/admin_rbac_handler.rs`). The shared
 * client signs each request; it and the server keep role writes on the
 * account's own signer (ADR-2205), so nothing about signing happens here.
 */
import { unifiedApiClient, type ApiError } from '../../services/api/UnifiedApiClient';
import { parseHeadsetPairings } from '../control-center/governance/headsetSigner';
import { isRole, ROLE_NAME, type Role } from './roleModel';

export interface Assignment {
  pubkey: string;
  role: Role;
  assignedBy: string | null;
  /** Unix seconds. */
  updatedAt: number;
}

export interface Me {
  pubkey: string;
  role: Role;
}

const USERS = '/admin/rbac/users';
// A repeated write would ask the signer again for a change the person asked for once.
const ONCE = { retries: 0 };

/**
 * How long to wait for a signer that shows no answer. The shared client's own time limit starts
 * only once the request is signed. The server refuses a signature made for a request over 60
 * seconds old, and the request itself may take 30, so after this a late approval changes nothing.
 */
const NO_ANSWER_MS = 95_000;

async function answered<T>(request: Promise<T>): Promise<T> {
  let timer: ReturnType<typeof setTimeout> | undefined;
  const late = new Promise<never>((_resolve, reject) => {
    timer = setTimeout(() => reject({ status: 0, late: true }), NO_ANSWER_MS);
  });
  try {
    return await Promise.race([request, late]);
  } finally {
    clearTimeout(timer);
  }
}

export async function fetchMe(): Promise<Me | null> {
  const { data } = await unifiedApiClient.get<{ pubkey?: unknown; role?: unknown }>('/admin/rbac/whoami');
  return data && typeof data.pubkey === 'string' && isRole(data.role)
    ? { pubkey: data.pubkey.toLowerCase(), role: data.role }
    : null;
}

export async function fetchAssignments(): Promise<Assignment[]> {
  const { data } = await answered(unifiedApiClient.get<{ users?: unknown }>(USERS));
  if (!data || !Array.isArray(data.users)) throw new Error('The server sent a list this screen cannot read.');
  return data.users.flatMap((raw: Record<string, unknown>) =>
    typeof raw?.pubkey === 'string' && isRole(raw.role)
      ? [{
          pubkey: raw.pubkey,
          role: raw.role,
          assignedBy: typeof raw.assigned_by === 'string' ? raw.assigned_by : null,
          updatedAt: typeof raw.updated_at === 'number' ? raw.updated_at : 0,
        }]
      : [],
  );
}

export async function assignRole(pubkey: string, role: Role): Promise<void> {
  await answered(unifiedApiClient.put(`${USERS}/${pubkey}/role`, { role }, ONCE));
}

export interface Removal {
  /** The role the server now treats the key as holding, if it said. */
  revertedTo: Role | null;
  /** False when there was no stored role left to remove. */
  hadRole: boolean;
}

export async function removeRole(pubkey: string): Promise<Removal> {
  const { data } = await answered(
    unifiedApiClient.delete<{ reverted_to?: unknown; had_explicit_role?: unknown }>(`${USERS}/${pubkey}/role`, ONCE),
  );
  return {
    revertedTo: isRole(data?.reverted_to) ? data.reverted_to : null,
    hadRole: data?.had_explicit_role !== false,
  };
}

/** Device keys of the headsets the signed-in person has paired. Empty when that cannot be read. */
export async function fetchPairedHeadsets(): Promise<string[]> {
  try {
    const data = await unifiedApiClient.getData<unknown>('/broker/headset-signer/pairings');
    return parseHeadsetPairings(data).map((p) => p.devicePubkey);
  } catch {
    // An extra convenience: the screen works without it.
    return [];
  }
}

export interface Failure {
  /** 'signed-out' and 'no-right' mean no control should be offered any more. */
  kind: 'signed-out' | 'no-right' | 'unreachable' | 'refused' | 'failed';
  message: string;
}

export const NO_RIGHT: Failure = { kind: 'no-right', message: 'Your account does not let you manage roles.' };

/** A server or network failure in words a person can act on. */
export function describeFailure(error: unknown): Failure {
  const e = error as Partial<ApiError> | undefined;
  const status = e?.status;
  const said = (e?.data as { error?: unknown } | undefined)?.error;
  const reason = typeof said === 'string' ? said : null;

  if ((error as { late?: boolean } | undefined)?.late) {
    return {
      kind: 'unreachable',
      message: 'There was no answer in time from your signer or the server. Approving the old request now changes nothing.',
    };
  }
  // 502 and 504 come from a proxy that lost the server, which may still have done what was asked.
  if (status === 0 || status === 502 || status === 504) {
    return { kind: 'unreachable', message: 'The server could not be reached.' };
  }
  if (status === 401) {
    return {
      kind: 'signed-out',
      message: 'The server did not accept your sign-in, or the request was not signed. Read the list again and approve it in your signer. If that does not help, sign in again.',
    };
  }
  if (status === 403) {
    if (!reason) return NO_RIGHT;
    const hint = /may not/.test(reason)
      ? ` Only an owner can give, change or remove the ${ROLE_NAME.owner} and ${ROLE_NAME.admin} roles.`
      : '';
    return { kind: 'refused', message: `The server refused: ${reason}.${hint}` };
  }
  if (status === 409) {
    const hint = reason && /last Owner/i.test(reason) ? ' Make somebody else an owner first.' : '';
    const lead = reason?.startsWith('refused') ? 'The server' : 'The server refused:';
    return { kind: 'refused', message: `${lead} ${reason ?? 'the change'}.${hint}` };
  }
  if (status === 429) return { kind: 'failed', message: 'Too many requests. Wait a minute, then try again.' };
  const detail = reason ?? e?.message ?? 'no reason given';
  return { kind: 'failed', message: `The server could not do that: ${detail}.` };
}
