import React, { useCallback, useEffect, useRef, useState } from 'react';
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogTitle,
} from '../design-system/components/Dialog';
import {
  assignableRoles,
  canModify,
  changeNeedsConfirm,
  npubOf,
  parsePublicKey,
  ROLE_NAME,
  ROLE_SUMMARY,
  ROLES,
  shortNpub,
  type Role,
} from './roleModel';
import {
  assignRole,
  describeFailure,
  fetchAssignments,
  fetchPairedHeadsets,
  removeRole,
  type Assignment,
  type Failure,
  type Me,
} from './rolesApi';

const FIELD =
  'rounded-md border border-input bg-background px-2 py-1.5 text-sm text-foreground focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring disabled:opacity-60';
const BUTTON =
  'rounded-md border border-input px-3 py-1.5 text-sm text-foreground hover:bg-muted focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring disabled:cursor-not-allowed disabled:opacity-50';
const PRIMARY =
  'rounded-md bg-primary px-3 py-1.5 text-sm font-medium text-primary-foreground hover:bg-primary/90 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring disabled:opacity-50';

const DANGER =
  'rounded-md bg-red-600 px-3 py-1.5 text-sm font-medium text-white hover:bg-red-700 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring';

interface Change {
  pubkey: string;
  current: Role | undefined;
  /** Null removes the stored role. */
  next: Role | null;
  fromForm?: boolean;
  /** Given as plain hex for somebody who is not on the list yet. */
  unproven?: boolean;
}

function when(seconds: number): string {
  if (!seconds) return 'unknown';
  return new Date(seconds * 1000).toLocaleString('en-GB', {
    day: 'numeric',
    month: 'short',
    year: 'numeric',
    hour: '2-digit',
    minute: '2-digit',
  });
}

function done(change: Change, revertedTo: Role | null): string {
  const who = shortNpub(change.pubkey);
  if (change.next) return `${who} now has the ${ROLE_NAME[change.next]} role.`;
  const removed = `Removed the role of ${who}. They can no longer enter shared headset rooms that ask for one.`;
  return revertedTo && revertedTo !== 'viewer'
    ? `${removed} A server setting means they are still treated as ${ROLE_NAME[revertedTo]}: give them Viewer to limit them to reading.`
    : removed;
}

const Person: React.FC<{ pubkey: string; me: Me; headsets: string[] }> = ({ pubkey, me, headsets }) => {
  const [copied, setCopied] = useState(false);
  const short = shortNpub(pubkey);
  const copy = () => {
    void navigator.clipboard?.writeText(npubOf(pubkey)).then(() => setCopied(true), () => setCopied(false));
  };
  return (
    <div className="flex flex-wrap items-center gap-x-2 gap-y-1">
      <span className="whitespace-nowrap font-mono text-xs" title={npubOf(pubkey)}>{short}</span>
      {pubkey === me.pubkey && <span className="rounded-full border border-primary/60 px-1.5 text-[10px]">You</span>}
      {headsets.includes(pubkey) && (
        <span className="rounded-full border border-border px-1.5 text-[10px] text-muted-foreground">Your headset</span>
      )}
      <button
        type="button"
        onClick={copy}
        aria-label={`Copy the full key of ${short}`}
        className="text-[11px] text-muted-foreground underline hover:text-foreground focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"
      >
        {copied ? 'Copied' : 'Copy'}
      </button>
    </div>
  );
};

const RoleRow: React.FC<{
  row: Assignment;
  me: Me;
  headsets: string[];
  busy: boolean;
  onChange: (change: Change) => void;
}> = ({ row, me, headsets, busy, onChange }) => {
  const [chosen, setChosen] = useState<Role>(row.role);
  useEffect(() => setChosen(row.role), [row.role]);
  const short = shortNpub(row.pubkey);
  const mayChange = canModify(me.role, row.role);
  const by =
    row.assignedBy === null || row.assignedBy === 'system'
      ? 'The server'
      : row.assignedBy.startsWith('bootstrap')
        ? 'Server setup'
        : row.assignedBy === me.pubkey
          ? 'You'
          : shortNpub(row.assignedBy);

  return (
    <tr data-testid={`role-row-${row.pubkey}`} className="border-t border-border/60 align-middle">
      <th scope="row" className="py-2 pr-3 text-left font-normal">
        <Person pubkey={row.pubkey} me={me} headsets={headsets} />
      </th>
      <td className="py-2 pr-3">
        {mayChange ? (
          <select
            aria-label={`Role of ${short}`}
            className={`${FIELD} min-w-[6.5rem]`}
            value={chosen}
            disabled={busy}
            onChange={(e) => setChosen(e.target.value as Role)}
          >
            {assignableRoles(me.role).map((role) => (
              <option key={role} value={role}>{ROLE_NAME[role]}</option>
            ))}
          </select>
        ) : (
          <span>{ROLE_NAME[row.role]}</span>
        )}
      </td>
      <td className="py-2 pr-3 text-xs text-muted-foreground">
        <span className={by.startsWith('npub') ? 'font-mono' : undefined}>{by}</span>
        <br />
        {when(row.updatedAt)}
      </td>
      <td className="py-2 text-right">
        {mayChange ? (
          <div className="flex justify-end gap-2">
            <button
              type="button"
              className={BUTTON}
              aria-label={`Change role of ${short}`}
              disabled={busy || chosen === row.role}
              onClick={() => onChange({ pubkey: row.pubkey, current: row.role, next: chosen })}
            >
              Change
            </button>
            <button
              type="button"
              className={BUTTON}
              aria-label={`Remove role of ${short}`}
              disabled={busy}
              onClick={() => onChange({ pubkey: row.pubkey, current: row.role, next: null })}
            >
              Remove
            </button>
          </div>
        ) : (
          <span className="text-xs text-muted-foreground">Only an owner can change this</span>
        )}
      </td>
    </tr>
  );
};

const Confirm: React.FC<{
  change: Change | null;
  me: Me;
  onAnswer: (yes: boolean) => void;
  onClosed: () => void;
}> = ({ change, me, onAnswer, onClosed }) => {
  const cancel = useRef<HTMLButtonElement>(null);
  if (!change) return null;
  const short = shortNpub(change.pubkey);
  const who = change.pubkey === me.pubkey ? `your own account (${short})` : short;
  const removing = change.next === null;
  const title = removing
    ? 'Remove this role?'
    : change.next === 'owner'
      ? 'Make this person an owner?'
      : change.current === 'owner'
        ? 'Change an owner?'
        : 'Is this their public key?';
  const what = removing
    ? `Remove the ${ROLE_NAME[change.current!]} role from ${who}. Without a role they cannot enter shared headset rooms that ask for one.`
    : `Make ${who} ${ROLE_NAME[change.next!]}${change.current ? ` instead of ${ROLE_NAME[change.current]}` : ''}.`;
  const own = change.pubkey === me.pubkey ? ' This is your own role: you may lose access to this screen.' : '';

  return (
    <Dialog open onOpenChange={(open) => !open && onAnswer(false)}>
      <DialogContent
        role="alertdialog"
        className="max-w-md"
        onCloseAutoFocus={(e) => {
          e.preventDefault();
          onClosed();
        }}
        onOpenAutoFocus={(e) => {
          e.preventDefault();
          cancel.current?.focus();
        }}
      >
        <DialogTitle className="text-base">{title}</DialogTitle>
        <DialogDescription>{what + own}</DialogDescription>
        {change.unproven && (
          <p className="text-sm text-amber-400">
            You gave the key as plain hexadecimal. A private key and an event id look just the same, and the key is
            sent to the server and listed. Go on only if you know that it is their public key.
          </p>
        )}
        <p className="break-all font-mono text-xs">{npubOf(change.pubkey)}</p>
        <div className="flex justify-end gap-2">
          <button ref={cancel} type="button" className={BUTTON} onClick={() => onAnswer(false)}>
            Cancel
          </button>
          <button type="button" className={removing ? DANGER : PRIMARY} onClick={() => onAnswer(true)}>
            {removing ? 'Yes, remove role' : 'Yes, change role'}
          </button>
        </div>
      </DialogContent>
    </Dialog>
  );
};

/** The body exists only while the dialog is open, so every opening reads afresh. */
const Body: React.FC<{ me: Me; onOwnRoleChanged: (role: Role | null) => void }> = ({ me, onOwnRoleChanged }) => {
  const [rows, setRows] = useState<Assignment[] | null>(null);
  const [headsets, setHeadsets] = useState<string[]>([]);
  const [loading, setLoading] = useState(true);
  const [busy, setBusy] = useState(false);
  const [failure, setFailure] = useState<Failure | null>(null);
  const [notice, setNotice] = useState('');
  const [keyText, setKeyText] = useState('');
  const [keyError, setKeyError] = useState<string | null>(null);
  const [newRole, setNewRole] = useState<Role>('viewer');
  const [pending, setPending] = useState<Change | null>(null);
  const roleSelect = useRef<HTMLSelectElement>(null);
  const asker = useRef<HTMLElement | null>(null);
  const messages = useRef<HTMLDivElement>(null);

  /** Read the list. A lost right to read it takes the list, and so the controls, away. */
  const load = useCallback(async (): Promise<Failure | null> => {
    try {
      setRows(await fetchAssignments());
      return null;
    } catch (error) {
      const failed = describeFailure(error);
      if (failed.kind === 'signed-out' || failed.kind === 'no-right') setRows(null);
      return failed;
    }
  }, []);

  const reload = useCallback(async () => {
    setLoading(true);
    setFailure(await load());
    setLoading(false);
  }, [load]);

  useEffect(() => {
    void reload();
    void fetchPairedHeadsets().then(setHeadsets);
  }, [reload]);

  const apply = async (change: Change) => {
    setBusy(true);
    setFailure(null);
    setNotice('');
    try {
      // The routes take no expected role, so a change chosen from an old list would silently undo
      // another administrator's. Read again first; only the moment while it is signed is left open.
      let fresh: Assignment[];
      try {
        fresh = await fetchAssignments();
      } catch (error) {
        const failed = describeFailure(error);
        if (failed.kind === 'signed-out' || failed.kind === 'no-right') setRows(null);
        setFailure({ ...failed, message: `${failed.message} Nothing was sent.` });
        return;
      }
      setRows(fresh);
      const now = fresh.find((r) => r.pubkey === change.pubkey)?.role;
      if (now !== change.current) {
        const holds = now ? `now has the ${ROLE_NAME[now]} role` : 'no longer has a role';
        setFailure({
          kind: 'refused',
          message: `Nothing was sent: somebody else changed this person meanwhile. ${shortNpub(change.pubkey)} ${holds}. Look at the list, then choose again.`,
        });
        return;
      }
      let revertedTo: Role | null = null;
      if (change.next) await assignRole(change.pubkey, change.next);
      else revertedTo = await removeRole(change.pubkey);
      setNotice(done(change, revertedTo));
      if (change.fromForm) setKeyText('');
      setFailure(await load());
      if (change.pubkey === me.pubkey) onOwnRoleChanged(change.next ?? revertedTo);
    } catch (error) {
      let failed = describeFailure(error);
      if (failed.kind === 'unreachable') {
        failed = {
          ...failed,
          message: `${failed.message} It is not known whether the change was made: check the list before trying again.`,
        };
      }
      // The list may be out of date, or the right to see it gone.
      const after = await load();
      setFailure(after && (after.kind === 'signed-out' || after.kind === 'no-right') ? after : failed);
    } finally {
      setBusy(false);
    }
  };

  const request = (change: Change) => {
    if (change.unproven || changeNeedsConfirm(change.current, change.next)) {
      asker.current = document.activeElement as HTMLElement | null;
      setPending(change);
    } else void apply(change);
  };

  const known = [me.pubkey, ...headsets, ...(rows ?? []).map((r) => r.pubkey)];

  /** Clears the box and says why, if the text holds a private key. */
  const refusedAsSecret = (value: string): boolean => {
    const parsed = parsePublicKey(value, known);
    if (parsed.ok || parsed.reason !== 'secret') return false;
    setKeyText('');
    setKeyError(parsed.message);
    return true;
  };

  const onKeyText = (value: string) => {
    if (refusedAsSecret(value)) return;
    setKeyText(value);
    setKeyError(null);
  };

  /** Stops a private key before the browser inserts it, so that undo cannot bring it back. */
  const guardInsert = (e: React.SyntheticEvent, data: DataTransfer | null) => {
    if (data && refusedAsSecret(data.getData('text'))) e.preventDefault();
  };

  const onGrant = (e: React.FormEvent) => {
    e.preventDefault();
    if (refusedAsSecret(keyText)) return;
    const parsed = parsePublicKey(keyText);
    if (!parsed.ok) {
      setKeyError(parsed.message);
      return;
    }
    const current = rows?.find((r) => r.pubkey === parsed.hex)?.role;
    if (current === newRole) {
      setKeyError(`They already have the ${ROLE_NAME[newRole]} role.`);
      return;
    }
    request({ pubkey: parsed.hex, current, next: newRole, fromForm: true, unproven: parsed.unproven && !current });
  };

  const parsed = parsePublicKey(keyText);
  const existing = parsed.ok ? rows?.find((r) => r.pubkey === parsed.hex) : undefined;
  const unadmitted = rows ? headsets.filter((h) => !rows.some((r) => r.pubkey === h)) : [];

  return (
    <>
      <dl className="grid gap-x-4 gap-y-1 rounded-md border border-border/60 p-3 text-xs sm:grid-cols-2">
        {ROLES.map((role) => (
          <div key={role} className="flex gap-2">
            <dt className="w-12 shrink-0 font-semibold">{ROLE_NAME[role]}</dt>
            <dd className="text-muted-foreground">{ROLE_SUMMARY[role]}</dd>
          </div>
        ))}
        <p className="text-muted-foreground sm:col-span-2">
          Any role lets a person into shared headset rooms. A private room keeps its own list.
        </p>
      </dl>

      {/* Stays in view: the row that was acted on may be far down a scrolling list. */}
      <div ref={messages} tabIndex={-1} className={failure || notice || busy ? 'sticky top-0 z-10 rounded-md bg-background' : 'sr-only'}>
        {failure && (
          <div role="alert" className="flex items-start justify-between gap-3 rounded-md border border-red-500/50 bg-red-500/10 p-3 text-sm">
            <span>{failure.message}</span>
            {(failure.kind === 'unreachable' || failure.kind === 'failed') && !rows && (
              <button type="button" className={BUTTON} onClick={() => void reload()}>Try again</button>
            )}
          </div>
        )}
        <div role="status" className={notice || busy ? 'rounded-md border border-emerald-500/50 bg-emerald-500/10 p-3 text-sm' : 'sr-only'}>
          {busy ? 'Waiting for your signer and the server…' : notice}
        </div>
      </div>

      {loading && <p className="text-sm text-muted-foreground">Reading roles…</p>}

      {rows && (
        <>
          <form onSubmit={onGrant} noValidate className="space-y-2" aria-label="Give somebody access">
            <h3 className="text-sm font-semibold">Give somebody access</h3>
            <div className="flex flex-wrap items-end gap-2">
              <label className="flex min-w-[16rem] flex-1 flex-col gap-1 text-xs text-muted-foreground">
                Their public key (npub or hex)
                <input
                  className={`${FIELD} font-mono`}
                  value={keyText}
                  onChange={(e) => onKeyText(e.target.value)}
                  onPaste={(e) => guardInsert(e, e.clipboardData)}
                  onDrop={(e) => guardInsert(e, e.dataTransfer)}
                  placeholder="npub1…"
                  autoComplete="off"
                  spellCheck={false}
                  disabled={busy}
                  aria-invalid={keyError ? true : undefined}
                  aria-describedby="people-key-help"
                />
              </label>
              <label className="flex flex-col gap-1 text-xs text-muted-foreground">
                Role to give
                <select
                  ref={roleSelect}
                  className={`${FIELD} min-w-[6.5rem]`}
                  value={newRole}
                  disabled={busy}
                  onChange={(e) => setNewRole(e.target.value as Role)}
                >
                  {assignableRoles(me.role).map((role) => (
                    <option key={role} value={role}>{ROLE_NAME[role]}</option>
                  ))}
                </select>
              </label>
              <button type="submit" className={PRIMARY} disabled={busy}>Give access</button>
            </div>
            <div id="people-key-help" className="text-xs">
              {keyError ? (
                <p role="alert" className="text-red-400">{keyError}</p>
              ) : existing ? (
                <p className="text-amber-400">
                  {shortNpub(existing.pubkey)} already has the {ROLE_NAME[existing.role]} role. This changes it.
                </p>
              ) : parsed.ok ? (
                <p className="text-muted-foreground">
                  Read as <span className="break-all font-mono">{npubOf(parsed.hex)}</span>
                </p>
              ) : (
                <p className="text-muted-foreground">
                  Ask them for their npub. For a headset, use the public key of the key it was started with.
                </p>
              )}
            </div>
            {unadmitted.map((key) => (
              <p key={key} className="flex flex-wrap items-center gap-2 text-xs">
                <span>Your paired headset <span className="font-mono">{shortNpub(key)}</span> has no role.</span>
                <button
                  type="button"
                  className={BUTTON}
                  aria-label={`Use headset ${shortNpub(key)}`}
                  disabled={busy}
                  onClick={() => {
                    onKeyText(npubOf(key));
                    roleSelect.current?.focus();
                  }}
                >
                  Use its key
                </button>
              </p>
            ))}
          </form>

          {rows.length === 0 ? (
            <p className="text-sm text-muted-foreground">Nobody has a role yet.</p>
          ) : (
            <div className="overflow-x-auto">
              <table className="w-full text-sm">
                <caption className="pb-1 text-left text-sm font-semibold">
                  People with a role ({rows.length})
                </caption>
                <thead>
                  <tr className="text-left text-xs text-muted-foreground">
                    <th scope="col" className="py-1 pr-3 font-medium">Public key</th>
                    <th scope="col" className="py-1 pr-3 font-medium">Role</th>
                    <th scope="col" className="py-1 pr-3 font-medium">Given by, when</th>
                    <th scope="col" className="py-1 text-right font-medium">Actions</th>
                  </tr>
                </thead>
                <tbody>
                  {rows.map((row) => (
                    <RoleRow key={row.pubkey} row={row} me={me} headsets={headsets} busy={busy} onChange={request} />
                  ))}
                </tbody>
              </table>
            </div>
          )}
        </>
      )}

      <Confirm
        change={pending}
        me={me}
        onClosed={() => {
          // Back to the button that asked; if the change has disabled or removed it, to the outcome.
          const button = asker.current as HTMLButtonElement | null;
          if (button?.isConnected && !button.disabled) button.focus();
          else messages.current?.focus();
        }}
        onAnswer={(yes) => {
          const change = pending;
          setPending(null);
          if (yes && change) void apply(change);
        }}
      />
    </>
  );
};

export interface PeopleAndRolesDialogProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  me: Me;
  onOwnRoleChanged: (role: Role | null) => void;
  /** Where focus goes when the dialog closes. */
  returnFocus?: React.RefObject<HTMLElement | null>;
}

export const PeopleAndRolesDialog: React.FC<PeopleAndRolesDialogProps> = ({
  open,
  onOpenChange,
  me,
  onOwnRoleChanged,
  returnFocus,
}) => (
  <Dialog open={open} onOpenChange={onOpenChange}>
    <DialogContent
      // Children must not shrink, or the table becomes a second, squashed scroller.
      className="flex max-h-[88vh] w-[min(56rem,94vw)] max-w-none flex-col gap-3 overflow-y-auto text-foreground [&>*]:shrink-0"
      onCloseAutoFocus={(e) => {
        e.preventDefault();
        returnFocus?.current?.focus();
      }}
    >
      <DialogTitle>People and roles</DialogTitle>
      <DialogDescription>
        Who may use this server. The server checks every change; you may be asked to sign it.
      </DialogDescription>
      <Body me={me} onOwnRoleChanged={onOwnRoleChanged} />
    </DialogContent>
  </Dialog>
);
