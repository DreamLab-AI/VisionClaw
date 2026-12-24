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
  ROLES,
  shortNpub,
  type Role,
} from './roleModel';
import { confirmation, OWNER_ONLY, ROLE_SUMMARY, ROOMS, WITHOUT_A_ROLE } from './roleWording';
import { fetchPairedHeadsets, type Assignment, type Me } from './rolesApi';
import type { Change, RoleAdmin } from './useRoleAdmin';

// The theme's field border, focus ring and primary button are too faint on this background (1.4:1,
// 3:1 and 3.5:1), so the controls that decide access use stronger ones.
const FIELD =
  'rounded-md border border-slate-500 bg-background px-2 py-1.5 text-sm text-foreground focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-blue-400 disabled:opacity-60';
const BUTTON =
  'rounded-md border border-input px-3 py-1.5 text-sm text-foreground hover:bg-muted focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-blue-400 disabled:cursor-not-allowed disabled:opacity-50';
const PRIMARY =
  'rounded-md bg-blue-600 px-3 py-1.5 text-sm font-medium text-white hover:bg-blue-700 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-blue-400 disabled:opacity-50';

const DANGER =
  'rounded-md bg-red-600 px-3 py-1.5 text-sm font-medium text-white hover:bg-red-700 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-blue-400';

/** A change as asked for on this screen. */
interface Request extends Change {
  /** Given as plain hex for somebody who is not on the list yet. */
  unproven?: boolean;
  fromForm?: boolean;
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

const Person: React.FC<{ pubkey: string; me: Me; headsets: string[] }> = ({ pubkey, me, headsets }) => {
  const [copied, setCopied] = useState<boolean | null>(null);
  const short = shortNpub(pubkey);
  const copy = async () => {
    try {
      await navigator.clipboard.writeText(npubOf(pubkey)); // Absent on a page that is not secure.
      setCopied(true);
    } catch {
      setCopied(false);
    }
  };
  const copyText = copied === null ? 'Copy' : copied ? 'Copied' : 'Could not copy';
  return (
    <div className="flex flex-wrap items-center gap-x-2 gap-y-1">
      <span className="whitespace-nowrap font-mono text-xs" title={npubOf(pubkey)}>{short}</span>
      {pubkey === me.pubkey && <span className="rounded-full border border-primary/60 px-1.5 text-[10px]">You</span>}
      {headsets.includes(pubkey) && (
        <span className="rounded-full border border-border px-1.5 text-[10px] text-muted-foreground">Your headset</span>
      )}
      <button
        type="button"
        onClick={() => void copy()}
        aria-label={`${copyText} the full key of ${short}`}
        className="text-[11px] text-muted-foreground underline hover:text-foreground focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-blue-400"
      >
        {copyText}
      </button>
    </div>
  );
};

const RoleRow: React.FC<{
  row: Assignment;
  me: Me;
  headsets: string[];
  busy: boolean;
  /** Counts questions answered no. */
  cancelled: number;
  onChange: (change: Request) => void;
}> = ({ row, me, headsets, busy, cancelled, onChange }) => {
  const [chosen, setChosen] = useState<Role>(row.role);
  // A choice that was cancelled or refused must not stay looking like the role the person has.
  useEffect(() => {
    if (!busy) setChosen(row.role);
  }, [row.role, busy, cancelled]);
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
          <span className="text-xs text-muted-foreground">{OWNER_ONLY}</span>
        )}
      </td>
    </tr>
  );
};

const Confirm: React.FC<{
  change: Request | null;
  me: Me;
  onAnswer: (yes: boolean) => void;
  onClosed: () => void;
}> = ({ change, me, onAnswer, onClosed }) => {
  const cancel = useRef<HTMLButtonElement>(null);
  if (!change) return null;
  const removing = change.next === null;
  const { title, text } = confirmation(change, change.pubkey === me.pubkey);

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
        <DialogDescription>{text}</DialogDescription>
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
            {removing ? 'Yes, remove role' : change.current ? 'Yes, change role' : 'Yes, give role'}
          </button>
        </div>
      </DialogContent>
    </Dialog>
  );
};

/** The body exists only while the dialog is open, so every opening reads afresh. */
const Body: React.FC<{ me: Me; admin: RoleAdmin }> = ({ me, admin }) => {
  const { rows, outOfDate, loading, busy, failure, notice, read, send, dismiss } = admin;
  const [headsets, setHeadsets] = useState<string[]>([]);
  const [keyText, setKeyText] = useState('');
  const [keyError, setKeyError] = useState<string | null>(null);
  const [newRole, setNewRole] = useState<Role>('viewer');
  const [pending, setPending] = useState<Request | null>(null);
  const [cancelled, setCancelled] = useState(0);
  const keyInput = useRef<HTMLInputElement>(null);
  const roleSelect = useRef<HTMLSelectElement>(null);
  const asker = useRef<HTMLElement | null>(null);
  const messages = useRef<HTMLDivElement>(null);

  useEffect(() => {
    void read();
    void fetchPairedHeadsets().then(setHeadsets);
    return dismiss;
  }, [read, dismiss]);

  /** Back to the control that asked or, if the change has disabled or removed it, near it. */
  const returnFocus = useCallback(() => {
    const button = asker.current as HTMLButtonElement | null;
    const near = button?.closest('tr')?.querySelector('select');
    const target = [button, near].find((el) => el?.isConnected && !el.disabled);
    (target ?? messages.current)?.focus();
  }, []);

  // A control loses the focus when it is disabled, so it waits on the outcome until there is one.
  useEffect(() => {
    const at = document.activeElement;
    if (!busy && asker.current && (at === messages.current || at === document.body)) returnFocus();
  }, [busy, returnFocus]);

  const submit = async (change: Request) => {
    if ((await send(change)) && change.fromForm) setKeyText('');
  };

  const request = (change: Request) => {
    asker.current = change.fromForm ? keyInput.current : (document.activeElement as HTMLElement | null);
    if (change.unproven || changeNeedsConfirm(change.current, change.next)) {
      setPending(change);
      return;
    }
    messages.current?.focus();
    void submit(change);
  };

  const giveable = assignableRoles(me.role);
  /** An owner who has become an admin may still have an owner's choice selected. */
  const roleToGive = giveable.includes(newRole) ? newRole : 'viewer';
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
      keyInput.current?.focus();
      return;
    }
    const current = rows?.find((r) => r.pubkey === parsed.hex)?.role;
    if (current === roleToGive) {
      setKeyError(`They already have the ${ROLE_NAME[roleToGive]} role.`);
      return;
    }
    request({ pubkey: parsed.hex, current, next: roleToGive, fromForm: true, unproven: parsed.unproven && !current });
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
      </dl>
      <p className="text-xs text-muted-foreground">{ROOMS} {WITHOUT_A_ROLE}</p>

      {/* Stays in view: the row that was acted on may be far down a scrolling list. */}
      <div ref={messages} tabIndex={-1} role="group" aria-label="Outcome" className={failure || notice || busy ? 'sticky top-0 z-10 rounded-md bg-background focus:outline-none' : 'sr-only'}>
        {failure && (
          <div role="alert" className="flex items-start justify-between gap-3 rounded-md border border-red-500/50 bg-red-500/10 p-3 text-sm">
            <span>{failure.message}</span>
            {(outOfDate || (!rows && failure.kind !== 'no-right')) && (
              <button type="button" className={BUTTON} onClick={() => void read()}>Read the list again</button>
            )}
          </div>
        )}
        <div role="status" className={notice || busy ? 'rounded-md border border-emerald-500/50 bg-emerald-500/10 p-3 text-sm' : 'sr-only'}>
          {busy ? 'Waiting for your signer and the server. If your signer asks, approve within a minute.' : notice}
        </div>
      </div>

      {loading && !rows && <p className="text-sm text-muted-foreground">Reading roles…</p>}

      {rows && (
        <>
          <form onSubmit={onGrant} noValidate className="space-y-2" aria-label="Give somebody access">
            <h3 className="text-sm font-semibold">Give somebody access</h3>
            <div className="flex flex-wrap items-end gap-2">
              <label className="flex min-w-[16rem] flex-1 flex-col gap-1 text-xs text-muted-foreground">
                Their public key (npub or hex)
                <input
                  ref={keyInput}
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
                  value={roleToGive}
                  disabled={busy}
                  onChange={(e) => setNewRole(e.target.value as Role)}
                >
                  {giveable.map((role) => (
                    <option key={role} value={role}>{ROLE_NAME[role]}</option>
                  ))}
                </select>
              </label>
              <button type="submit" className={PRIMARY} disabled={busy}>Give access</button>
            </div>
            <div id="people-key-help" className="text-xs">
              {keyError ? (
                <p role="alert" className="text-red-400">{keyError}</p>
              ) : null}
              <div aria-live="polite">
                {keyError ? null : existing ? (
                  <p className="text-amber-400">
                    {shortNpub(existing.pubkey)} already has the {ROLE_NAME[existing.role]} role. This changes it.
                  </p>
                ) : parsed.ok ? (
                  <p className="text-muted-foreground">
                    Read as <span className="break-all font-mono">{npubOf(parsed.hex)}</span>
                  </p>
                ) : (
                  <p className="text-muted-foreground">
                    Ask them for their npub. For a headset, use the public key that belongs to the secret key it was
                    started with, never that secret itself.
                  </p>
                )}
              </div>
            </div>
            {unadmitted.map((key) => (
              <p key={key} className="flex flex-wrap items-center gap-2 text-xs">
                <span>Your paired headset <span className="font-mono">{shortNpub(key)}</span> has no role.</span>
                <button
                  type="button"
                  className={BUTTON}
                  aria-label={`Use its key: headset ${shortNpub(key)}`}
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
            <p className="text-sm text-muted-foreground">Nobody has been given a role yet.</p>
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
                    <RoleRow key={row.pubkey} row={row} me={me} headsets={headsets} busy={busy} cancelled={cancelled} onChange={request} />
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
        onClosed={returnFocus}
        onAnswer={(yes) => {
          const change = pending;
          setPending(null);
          if (yes && change) void submit(change);
          else setCancelled((n) => n + 1);
        }}
      />
    </>
  );
};

export interface PeopleAndRolesDialogProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  me: Me;
  admin: RoleAdmin;
  /** Where focus goes when the dialog closes. */
  returnFocus?: React.RefObject<HTMLElement | null>;
}

export const PeopleAndRolesDialog: React.FC<PeopleAndRolesDialogProps> = ({
  open,
  onOpenChange,
  me,
  admin,
  returnFocus,
}) => (
  <Dialog open={open} onOpenChange={onOpenChange}>
    <DialogContent
      // Children must not shrink, or the table becomes a second, squashed scroller.
      className="flex max-h-[88vh] w-[min(56rem,94vw)] max-w-none flex-col gap-3 scroll-pt-20 overflow-y-auto text-foreground [&>*]:shrink-0"
      onCloseAutoFocus={(e) => {
        e.preventDefault();
        returnFocus?.current?.focus();
      }}
    >
      <DialogTitle>People and roles</DialogTitle>
      <DialogDescription>
        Who has been given a role on this server. The server checks every change; you may be asked to sign it.
      </DialogDescription>
      <Body me={me} admin={admin} />
    </DialogContent>
  </Dialog>
);
