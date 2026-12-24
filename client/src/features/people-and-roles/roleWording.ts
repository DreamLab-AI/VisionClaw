/**
 * Every sentence on the People and roles screen that states a rule of the server: what a role may
 * do, what having none means, and who may change whom. When the rules change (`rbac_gate.rs`,
 * `rbac.rs`, `role_store.rs`, `room_admission.rs`), this is the one file to edit.
 */
import { ROLE_NAME, shortNpub, type Role } from './roleModel';
import type { Removal } from './rolesApi';
import type { Change } from './useRoleAdmin';

/** The table in ADR-2245. */
export const ROLE_SUMMARY: Record<Role, string> = {
  owner: 'Everything an admin may do, and decides who is an owner or an admin.',
  admin: 'As an editor, and changes settings, decides cases, reloads the corpus, and manages editors and viewers.',
  editor: 'As a viewer, and moves and pins nodes, shares, and starts agents.',
  viewer: 'Reads the graph, and exports what they can read.',
};

export const ROOMS = 'Any role lets a person into shared headset rooms. A private room keeps its own list.';

/** `RBAC_DEFAULT_ROLE` and `POWER_USER_PUBKEYS`, neither of which the server lists. */
export const WITHOUT_A_ROLE =
  'People without a role are not shut out: they get what this server gives everybody who signs in, and keys named in its settings may act as admins. Neither are in this list.';

export const OWNER_ONLY = 'Only an owner can change this';

export const OWNER_ONLY_REFUSED = `Only an owner can give, change or remove the ${ROLE_NAME.owner} and ${ROLE_NAME.admin} roles.`;

export const LAST_OWNER = 'Make somebody else an owner first.';

/** The question asked before a change; `own` when it is the asker's own role. */
export function confirmation(change: Change, own: boolean): { title: string; text: string } {
  const who = own ? `your own account (${shortNpub(change.pubkey)})` : shortNpub(change.pubkey);
  const warning = own ? ' This is your own role: you may lose access to this screen.' : '';
  if (change.next === null) {
    const role = change.current ? `${ROLE_NAME[change.current]} role` : 'role';
    return {
      title: 'Remove this role?',
      text: `Remove the ${role} from ${who}. Without one they cannot enter shared headset rooms that ask for a role, but they keep what this server gives everybody who signs in, which may be more than a viewer has. To limit them to that, give them ${ROLE_NAME.viewer} instead.${warning}`,
    };
  }
  let title = 'Is this their public key?';
  if (change.next === 'owner') title = 'Make this person an owner?';
  else if (change.current === 'owner') title = 'Change an owner?';
  else if (change.next === 'admin') title = 'Make this person an admin?';
  const instead = change.current ? ` instead of ${ROLE_NAME[change.current]}` : '';
  return { title, text: `Make ${who} ${ROLE_NAME[change.next]}${instead}.${warning}` };
}

/** What a change that was made means for the person. */
export function outcomeOf(change: Change, removal: Removal | null): string {
  const who = shortNpub(change.pubkey);
  if (change.next) return `${who} now has the ${ROLE_NAME[change.next]} role.`;
  if (removal && !removal.hadRole) return `${who} already had no role.`;
  const removed = `Removed the role of ${who}. They can no longer enter shared headset rooms that ask for one.`;
  const now = removal?.revertedTo;
  if (!now) return removed;
  const limit = now === 'viewer' ? '' : `: give them ${ROLE_NAME.viewer} to limit them to that`;
  return `${removed} By its own settings the server now treats them as ${ROLE_NAME[now]}${limit}.`;
}
