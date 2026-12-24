// What the screen says about roles, held against the server's own source, so that a change to the
// gates or to the default role fails here until the words are looked at again.

import { readFileSync } from 'node:fs';
import path from 'node:path';
import { describe, expect, it } from 'vitest';
import { confirmation, outcomeOf, ROLE_SUMMARY, WITHOUT_A_ROLE } from '../roleWording';

const server = (file: string) => readFileSync(path.resolve(__dirname, '../../../../../src', file), 'utf8');
const KEY = 'ab'.repeat(32);

describe('what each role may do', () => {
  it('matches the access level the server gives it', () => {
    const levels = server('models/rbac.rs');
    expect(levels).toContain('UserRole::Owner | UserRole::Admin => AccessLevel::Admin');
    expect(levels).toContain('UserRole::Editor => AccessLevel::Authenticated');
    expect(levels).toContain('UserRole::Viewer => AccessLevel::ReadOnly');
    const gate = server('middleware/rbac_gate.rs');
    expect(gate).toMatch(/"settings-command"\]\s*\{\s*Some\(AccessLevel::WriteSettings\)\s*\} else \{\s*Some\(AccessLevel::WriteGraph\)/);
    // Only what needs WriteSettings or Admin may be said of an admin alone.
    expect(ROLE_SUMMARY.admin).toMatch(/settings.*cases.*corpus/);
    expect(ROLE_SUMMARY.editor).toMatch(/moves and pins nodes, shares, and starts agents/);
    expect(ROLE_SUMMARY.editor).not.toMatch(/settings|corpus|cases/);
    expect(ROLE_SUMMARY.viewer).toMatch(/exports/);
    expect(ROLE_SUMMARY.viewer).not.toMatch(/only|moves|pins|changes/);
  });
});

describe('what is said about having no role', () => {
  it('does not claim that the list is everybody who may use the server', () => {
    expect(WITHOUT_A_ROLE).toMatch(/not shut out/);
    expect(WITHOUT_A_ROLE).toMatch(/Neither are in this list/);
  });

  it('warns before a removal that it may leave, or give, more than reading', () => {
    const { text } = confirmation({ pubkey: KEY, current: 'viewer', next: null }, false);
    expect(text).toMatch(/what this server gives/);
    expect(text).toMatch(/give them Viewer instead/);
  });

  it('says what the server now treats them as, whether that is less or more than before', () => {
    const raised = outcomeOf({ pubkey: KEY, current: 'viewer', next: null }, { revertedTo: 'editor', hadRole: true });
    expect(raised).toContain('now treats them as Editor');
    expect(raised).not.toContain('still');
    const plain = outcomeOf({ pubkey: KEY, current: 'editor', next: null }, { revertedTo: 'viewer', hadRole: true });
    expect(plain).toContain('now treats them as Viewer');
  });
});

describe('the question before a change', () => {
  it('names what is about to happen', () => {
    expect(confirmation({ pubkey: KEY, current: undefined, next: 'owner' }, false).title).toBe('Make this person an owner?');
    expect(confirmation({ pubkey: KEY, current: 'editor', next: 'admin' }, false).title).toBe('Make this person an admin?');
    expect(confirmation({ pubkey: KEY, current: 'owner', next: 'admin' }, false).title).toBe('Change an owner?');
    expect(confirmation({ pubkey: KEY, current: 'owner', next: 'editor' }, false).title).toBe('Change an owner?');
    expect(confirmation({ pubkey: KEY, current: 'editor', next: null }, false).title).toBe('Remove this role?');
  });

  it('warns about your own role', () => {
    expect(confirmation({ pubkey: KEY, current: 'owner', next: 'viewer' }, true).text).toContain('may lose access');
    expect(confirmation({ pubkey: KEY, current: 'owner', next: 'viewer' }, false).text).not.toContain('may lose access');
  });
});
