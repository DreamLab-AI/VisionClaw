/**
 * The list of roles, and one change to it at a time. This lives outside the dialog, because a
 * signer may take a minute to answer: closing the dialog does not call back a request it is
 * holding, so on opening again the screen must still say so and must not send a second.
 */
import { useCallback, useEffect, useRef, useState } from 'react';
import { canManageRoles, ROLE_NAME, shortNpub, type Role } from './roleModel';
import {
  assignRole,
  describeFailure,
  fetchAssignments,
  NO_RIGHT,
  removeRole,
  type Assignment,
  type Failure,
  type Me,
  type Removal,
} from './rolesApi';

export interface Change {
  pubkey: string;
  /** The role shown when the change was chosen. */
  current: Role | undefined;
  /** Null removes the stored role. */
  next: Role | null;
}

interface State {
  rows: Assignment[] | null;
  /** The rows are from before something that may have changed them. */
  outOfDate: boolean;
  loading: boolean;
  busy: boolean;
  /** Why the list could not be read. */
  unread: Failure | null;
  /** What became of the last change. */
  refusal: Failure | null;
  notice: string;
}

const EMPTY: State = {
  rows: null,
  outOfDate: false,
  loading: false,
  busy: false,
  unread: null,
  refusal: null,
  notice: '',
};

export interface RoleAdmin {
  rows: Assignment[] | null;
  outOfDate: boolean;
  loading: boolean;
  busy: boolean;
  failure: Failure | null;
  notice: string;
  read: () => Promise<void>;
  /** Resolves true when the change is known to have been made. */
  send: (change: Change) => Promise<boolean>;
  /** The screen has closed: forget the list and the last outcome. A change still awaited is kept. */
  dismiss: () => void;
}

/** The right to read the list is gone, so nothing already read may stay on the screen. */
const barred = (failure: Failure) => failure.kind === 'signed-out' || failure.kind === 'no-right';

function done(change: Change, removal: Removal | null): string {
  const who = shortNpub(change.pubkey);
  if (change.next) return `${who} now has the ${ROLE_NAME[change.next]} role.`;
  if (removal && !removal.hadRole) return `${who} already had no role.`;
  const removed = `Removed the role of ${who}. They can no longer enter shared headset rooms that ask for one.`;
  const now = removal?.revertedTo;
  return now && now !== 'viewer'
    ? `${removed} A server setting means they are still treated as ${ROLE_NAME[now]}: give them Viewer to limit them to reading.`
    : removed;
}

export function useRoleAdmin(me: Me | null, onOwnRole: (role: Role | null) => void): RoleAdmin {
  const [state, setState] = useState<State>(EMPTY);
  const account = me?.pubkey ?? null;
  /** Whose screen this is: an answer for the previous account is dropped. */
  const session = useRef(0);
  const reading = useRef(0);
  const writing = useRef(false);
  const ownRole = useRef(onOwnRole);
  useEffect(() => {
    ownRole.current = onOwnRole;
  });

  useEffect(
    () => () => {
      session.current += 1;
      writing.current = false;
      setState(EMPTY);
    },
    [account],
  );

  const read = useCallback(async () => {
    if (writing.current) return; // The change in hand reads the list when it settles.
    const mine = session.current;
    const turn = ++reading.current;
    setState((s) => ({ ...s, loading: true, unread: null }));
    const result = await fetchAssignments().then(
      (rows) => ({ rows, outOfDate: false, unread: null }),
      (error) => {
        const unread = describeFailure(error);
        return barred(unread) ? { rows: null, unread } : { unread };
      },
    );
    if (mine !== session.current || turn !== reading.current) return;
    setState((s) => ({ ...s, ...result, loading: false }));
  }, []);

  const send = useCallback(async (change: Change): Promise<boolean> => {
    if (writing.current) return false;
    writing.current = true;
    reading.current += 1; // A read already under way is older than this change.
    const mine = session.current;
    const update = (next: Partial<State>) => {
      if (mine === session.current) setState((s) => ({ ...s, ...next }));
    };
    const settle = (next: Partial<State>) => {
      if (mine === session.current) writing.current = false;
      update({ ...next, busy: false });
    };
    update({ busy: true, loading: false, unread: null, refusal: null, notice: '' });

    // The routes take no expected role, so a change chosen from an old list would silently undo
    // another administrator's. Read again first; only the moment while it is signed is left open.
    let before: Assignment[];
    try {
      before = await fetchAssignments();
    } catch (error) {
      const failed = describeFailure(error);
      settle({
        ...(barred(failed) ? { rows: null } : { outOfDate: true }),
        refusal: { ...failed, message: `${failed.message} Nothing was sent.` },
      });
      return false;
    }
    if (mine !== session.current) return false;
    update({ rows: before, outOfDate: false });
    const now = before.find((r) => r.pubkey === change.pubkey)?.role;
    if (now !== change.current) {
      const holds = now ? `now has the ${ROLE_NAME[now]} role` : 'no longer has a role';
      settle({
        refusal: {
          kind: 'refused',
          message: `Nothing was sent: somebody else changed this person meanwhile. ${shortNpub(change.pubkey)} ${holds}. Look at the list, then choose again.`,
        },
      });
      return false;
    }

    let removal: Removal | null = null;
    let failed: Failure | null = null;
    try {
      if (change.next) await assignRole(change.pubkey, change.next);
      else removal = await removeRole(change.pubkey);
    } catch (error) {
      failed = describeFailure(error);
      if (failed.kind === 'no-right') {
        settle({ rows: null, refusal: failed });
        return false;
      }
    }

    let after: Assignment[] | null = null;
    let unread: Failure | null = null;
    try {
      after = await fetchAssignments();
    } catch (error) {
      unread = describeFailure(error);
    }
    const list: Partial<State> = after
      ? { rows: after, outOfDate: false }
      : unread && barred(unread)
        ? { rows: null, unread }
        : { outOfDate: true };

    // An answer that never came says nothing about the change, but the list does.
    const lost = failed?.kind === 'unreachable';
    const shown = after !== null && (after.find((r) => r.pubkey === change.pubkey)?.role ?? null) === change.next;
    if (failed && !(lost && shown)) {
      let message = failed.message;
      if (failed.kind === 'signed-out') {
        message =
          'Nothing was changed: the server got no valid signature for it. Try again, and approve it in your signer within a minute, with the account you are signed in with.';
      } else if (lost) {
        message += ' It is not known whether the change was made: ';
        message += after
          ? 'the list has been read again and does not show it.'
          : 'the list below may be out of date, so read it again before you try again.';
      }
      settle({ ...list, refusal: { kind: failed.kind === 'signed-out' ? 'refused' : failed.kind, message } });
      return false;
    }

    let notice = done(change, removal);
    if (lost) notice += ' The answer was lost, but the list has been read again and shows it.';
    else if (!after && list.outOfDate) notice += ' The list below may be out of date.';
    settle({ ...list, notice });
    if (mine === session.current && change.pubkey === account) ownRole.current(change.next ?? removal?.revertedTo ?? null);
    return true;
  }, [account]);

  const dismiss = useCallback(() => {
    if (!writing.current) setState(EMPTY);
  }, []);

  const { unread, refusal, ...rest } = state;
  const actions = { read, send, dismiss };
  // The role was taken away, or given up, while the screen was open.
  if (me && !canManageRoles(me.role)) return { ...rest, rows: null, outOfDate: false, failure: NO_RIGHT, ...actions };
  return { ...rest, failure: unread && barred(unread) ? unread : (refusal ?? unread), ...actions };
}
