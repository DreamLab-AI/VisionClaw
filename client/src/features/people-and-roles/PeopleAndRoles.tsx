/**
 * The way in to People and roles: a corner chip and a command-palette entry,
 * both present only while the server says the signed-in person is an owner or
 * an admin.
 */
import React, { useEffect, useRef, useState } from 'react';
import { Users } from 'lucide-react';
import { commandRegistry } from '../command-palette/CommandRegistry';
import { PeopleAndRolesDialog } from './PeopleAndRolesDialog';
import { canManageRoles } from './roleModel';
import { useMyRole } from './useMyRole';
import { useRoleAdmin } from './useRoleAdmin';

const COMMAND_ID = 'people.roles';

export const PeopleAndRoles: React.FC = () => {
  const { me, refresh, adopt } = useMyRole();
  const [open, setOpen] = useState(false);
  const chip = useRef<HTMLButtonElement>(null);
  const admin = useRoleAdmin(me, (role) => (role ? adopt(role) : refresh()));
  const allowed = me !== null && canManageRoles(me.role);
  // Somebody who has just given up the right keeps the open dialog long enough to read the outcome.
  const shown = me !== null && (allowed || open);

  useEffect(() => {
    if (!me) setOpen(false);
  }, [me]);

  useEffect(() => {
    if (!allowed) return;
    commandRegistry.registerCommand({
      id: COMMAND_ID,
      title: 'People and roles',
      description: 'See who has a role, and give, change or remove one',
      category: 'system',
      keywords: ['users', 'access', 'admit', 'headset', 'permissions', 'owner', 'admin', 'npub'],
      icon: Users,
      handler: () => setOpen(true),
    });
    return () => commandRegistry.unregisterCommand(COMMAND_ID);
  }, [allowed]);

  if (!shown) return null;

  const onOpenChange = (next: boolean) => {
    setOpen(next);
    if (next) return;
    // Somebody told that they have no right to this has no use for the way in.
    if (admin.failure?.kind === 'no-right') adopt(null);
    else refresh();
  };

  return (
    <div data-corner-item="people-and-roles">
      <button
        ref={chip}
        type="button"
        aria-haspopup="dialog"
        aria-expanded={open}
        onClick={() => setOpen(true)}
        className="cc-glass flex items-center gap-1.5 rounded-full px-3 py-1.5 text-xs text-foreground hover:text-primary focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"
      >
        <Users size={13} aria-hidden="true" />
        People and roles
      </button>
      <PeopleAndRolesDialog
        open={open}
        onOpenChange={onOpenChange}
        me={me}
        admin={admin}
        returnFocus={chip}
      />
    </div>
  );
};

PeopleAndRoles.displayName = 'PeopleAndRoles';
