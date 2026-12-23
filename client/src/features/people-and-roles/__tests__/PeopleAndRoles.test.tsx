// The People and roles screen against a stand-in for the server's RBAC routes:
// who sees it, what it sends, and how it reports a refusal, a lost connection
// and an expired sign-in.

import React from 'react';
import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { render, screen, fireEvent, waitFor, within, cleanup, act } from '@testing-library/react';
import { nip19 } from 'nostr-tools';
import { getPublicKey } from 'nostr-tools/pure';
import { hexToBytes } from 'nostr-tools/utils';

const api = vi.hoisted(() => ({ get: vi.fn(), put: vi.fn(), delete: vi.fn(), getData: vi.fn() }));
const auth = vi.hoisted(() => {
  const listeners = new Set<(s: unknown) => void>();
  const state = { current: { authenticated: false } as { authenticated: boolean; user?: { pubkey: string } } };
  return {
    listeners,
    state,
    set(next: { authenticated: boolean; user?: { pubkey: string } }) {
      state.current = next;
      listeners.forEach((l) => l(next));
    },
  };
});

const devMode = vi.hoisted(() => ({ on: false }));
const signer = vi.hoisted(() => ({ wouldPrompt: false }));
vi.mock('../../../services/api/UnifiedApiClient', () => ({ unifiedApiClient: api }));
vi.mock('../../../services/nostrAuthService', () => ({
  nostrAuth: {
    getCurrentAuthState: () => auth.state.current,
    isDevMode: () => devMode.on,
    mayPromptToSign: () => signer.wouldPrompt,
    onAuthStateChanged: (l: (s: unknown) => void) => {
      auth.listeners.add(l);
      l(auth.state.current);
      return () => auth.listeners.delete(l);
    },
  },
}));

import { PeopleAndRoles } from '../PeopleAndRoles';
import { commandRegistry } from '../../command-palette/CommandRegistry';
import { shortNpub } from '../roleModel';

const OWNER = '11'.repeat(32);
const ADMIN = '22'.repeat(32);
const EDITOR = '33'.repeat(32);
const NEWCOMER = '44'.repeat(32);
const NEWCOMER_NPUB = nip19.npubEncode(NEWCOMER);
const HEADSET = '55'.repeat(32);

const row = (pubkey: string, role: string, assigned_by: string | null = OWNER) => ({
  pubkey,
  role,
  assigned_by,
  updated_at: 1_795_000_000,
});

function apiError(status: number, error?: string, code?: string) {
  return Object.assign(new Error(error ?? `HTTP ${status}`), {
    isApiError: true,
    status,
    data: error === undefined ? '' : { error, code },
  });
}

let myRole = 'owner';
let users = [row(OWNER, 'owner', 'bootstrap:env'), row(ADMIN, 'admin'), row(EDITOR, 'editor')];
let pairings: unknown[] = [];
let listFailure: Error | null = null;

function serve(me: string) {
  api.get.mockImplementation(async (url: string) => {
    if (url === '/admin/rbac/whoami') return { data: { pubkey: me, role: myRole, is_power_user: false } };
    if (url === '/admin/rbac/users') {
      if (listFailure) throw listFailure;
      return { data: { users } };
    }
    throw apiError(404);
  });
  api.getData.mockImplementation(async () => ({ pairings }));
}

/** Renders signed in as `me` and opens the screen. */
async function open(role = 'owner', me = role === 'owner' ? OWNER : ADMIN) {
  myRole = role;
  serve(me);
  auth.state.current = { authenticated: true, user: { pubkey: me } };
  render(<PeopleAndRoles />);
  fireEvent.click(await screen.findByRole('button', { name: 'People and roles' }));
  const dialog = await screen.findByRole('dialog', { name: 'People and roles' });
  await waitFor(() => expect(within(dialog).queryByText('Reading roles…')).toBeNull());
  return dialog;
}

const rowOf = (pubkey: string) => screen.getByTestId(`role-row-${pubkey}`);
const keyBox = () => screen.getByLabelText('Their public key (npub or hex)');
const grant = () => screen.getByRole('button', { name: 'Give access' });

beforeEach(() => {
  vi.clearAllMocks();
  auth.listeners.clear();
  auth.state.current = { authenticated: false };
  users = [row(OWNER, 'owner', 'bootstrap:env'), row(ADMIN, 'admin'), row(EDITOR, 'editor')];
  pairings = [];
  listFailure = null;
  devMode.on = false;
  signer.wouldPrompt = false;
});
afterEach(() => {
  cleanup();
  commandRegistry.unregisterCommand('people.roles');
});

describe('who sees it', () => {
  it('shows nothing to somebody signed out, and asks the server nothing', () => {
    serve(OWNER);
    const { container } = render(<PeopleAndRoles />);
    expect(container.innerHTML).toBe('');
    expect(api.get).not.toHaveBeenCalled();
    expect(commandRegistry.getCommand('people.roles')).toBeUndefined();
  });

  it.each(['editor', 'viewer'])('shows nothing to a %s', async (role) => {
    myRole = role;
    serve(EDITOR);
    auth.state.current = { authenticated: true, user: { pubkey: EDITOR } };
    render(<PeopleAndRoles />);
    await waitFor(() => expect(api.get).toHaveBeenCalled());
    await act(async () => {});
    expect(screen.queryByRole('button', { name: 'People and roles' })).toBeNull();
    expect(commandRegistry.getCommand('people.roles')).toBeUndefined();
  });

  it('ignores an answer about somebody else', async () => {
    myRole = 'owner';
    serve(NEWCOMER);
    auth.state.current = { authenticated: true, user: { pubkey: EDITOR } };
    render(<PeopleAndRoles />);
    await waitFor(() => expect(api.get).toHaveBeenCalled());
    await act(async () => {});
    expect(screen.queryByRole('button', { name: 'People and roles' })).toBeNull();
  });

  it('keeps the way in when the same sign-in is announced again', async () => {
    myRole = 'owner';
    serve(OWNER);
    // The development sign-in: the tab's key is a stand-in, and the server answers as its own user.
    devMode.on = true;
    auth.state.current = { authenticated: true, user: { pubkey: NEWCOMER } };
    render(<PeopleAndRoles />);
    await screen.findByRole('button', { name: 'People and roles' });
    act(() => auth.set({ authenticated: true, user: { pubkey: NEWCOMER } }));
    await act(async () => {});
    expect(screen.getByRole('button', { name: 'People and roles' })).toBeTruthy();
  });

  it('can be opened from the command palette, and is withdrawn on sign-out', async () => {
    myRole = 'admin';
    serve(ADMIN);
    auth.state.current = { authenticated: true, user: { pubkey: ADMIN } };
    render(<PeopleAndRoles />);
    await screen.findByRole('button', { name: 'People and roles' });
    await act(async () => {
      await commandRegistry.getCommand('people.roles')!.handler();
    });
    expect(screen.getByRole('dialog', { name: 'People and roles' })).toBeTruthy();

    act(() => auth.set({ authenticated: false }));
    expect(screen.queryByRole('dialog')).toBeNull();
    expect(screen.queryByRole('button', { name: 'People and roles' })).toBeNull();
    expect(commandRegistry.getCommand('people.roles')).toBeUndefined();
  });

  it('asks again when the connection returns after the first question failed', async () => {
    serve(OWNER);
    api.get.mockRejectedValueOnce(apiError(0));
    myRole = 'owner';
    auth.state.current = { authenticated: true, user: { pubkey: OWNER } };
    render(<PeopleAndRoles />);
    await act(async () => {});
    expect(screen.queryByRole('button', { name: 'People and roles' })).toBeNull();
    act(() => void window.dispatchEvent(new Event('online')));
    expect(await screen.findByRole('button', { name: 'People and roles' })).toBeTruthy();
  });
});

describe('when the right to it changes while the page is open', () => {
  const chip = () => screen.queryByRole('button', { name: 'People and roles' });
  const focusWindow = () => act(async () => void window.dispatchEvent(new Event('focus')));
  const signInAs = async (role: string, key: string) => {
    myRole = role;
    serve(key);
    auth.state.current = { authenticated: true, user: { pubkey: key } };
    render(<PeopleAndRoles />);
    await act(async () => {});
  };

  it('withdraws the way in on return to the page, once the role was taken away', async () => {
    await signInAs('admin', ADMIN);
    expect(chip()).toBeTruthy();
    myRole = 'viewer';
    await focusWindow();
    expect(chip()).toBeNull();
    expect(commandRegistry.getCommand('people.roles')).toBeUndefined();
  });

  it('takes the list off an open screen, and says why', async () => {
    await open('admin');
    myRole = 'editor';
    await focusWindow();
    expect(screen.queryByTestId(`role-row-${OWNER}`)).toBeNull();
    expect(screen.queryByRole('button', { name: 'Give access' })).toBeNull();
    expect(screen.getByRole('alert').textContent).toContain('does not let you manage roles');
  });

  it('asks nothing on return when the signer would open its window, which itself returns focus', async () => {
    await signInAs('owner', OWNER);
    signer.wouldPrompt = true;
    const asked = api.get.mock.calls.length;
    await focusWindow();
    expect(api.get.mock.calls.length).toBe(asked);
    expect(chip()).toBeTruthy();
  });

  it('withdraws the way in from somebody the list was refused to, without asking the signer', async () => {
    listFailure = apiError(403);
    const dialog = await open('admin');
    expect(screen.getByRole('alert').textContent).toContain('does not let you manage roles');
    signer.wouldPrompt = true;
    fireEvent.click(within(dialog).getByRole('button', { name: 'Close' }));
    expect(chip()).toBeNull();
  });

  it('keeps the way in when the server cannot be asked, or a signature is refused', async () => {
    await signInAs('owner', OWNER);
    for (const status of [401, 0, 503]) {
      api.get.mockRejectedValueOnce(apiError(status));
      await focusWindow();
      expect(chip()).toBeTruthy();
    }
  });

  it('asks again when the same person signs in again after a failure', async () => {
    serve(OWNER);
    myRole = 'owner';
    api.get.mockRejectedValueOnce(apiError(401));
    auth.state.current = { authenticated: true, user: { pubkey: OWNER } };
    render(<PeopleAndRoles />);
    await act(async () => {});
    expect(chip()).toBeNull();
    await act(async () => auth.set({ authenticated: true, user: { pubkey: OWNER } }));
    expect(chip()).toBeTruthy();
  });

  it("never shows one person's right to the next while the server is asked", async () => {
    await signInAs('owner', OWNER);
    api.get.mockReturnValue(new Promise(() => {}));
    await act(async () => auth.set({ authenticated: true, user: { pubkey: EDITOR } }));
    expect(chip()).toBeNull();
  });

  it('keeps the screen up for somebody who gave up their own role, until they have read so', async () => {
    users = [row(OWNER, 'owner'), row(ADMIN, 'owner')];
    const dialog = await open();
    api.put.mockImplementation(async () => {
      users = [row(OWNER, 'viewer'), row(ADMIN, 'owner')];
      myRole = 'viewer';
      listFailure = apiError(403);
      return { data: {} };
    });
    fireEvent.change(within(rowOf(OWNER)).getByRole('combobox'), { target: { value: 'viewer' } });
    fireEvent.click(within(rowOf(OWNER)).getByRole('button', { name: /^Change/ }));
    const confirm = await screen.findByRole('alertdialog');
    expect(confirm.textContent).toContain('may lose access');
    fireEvent.click(within(confirm).getByRole('button', { name: /^Yes/ }));
    await waitFor(() => expect(screen.getByRole('status').textContent).toContain('now has the Viewer role'));
    expect(screen.queryByTestId(`role-row-${ADMIN}`)).toBeNull();
    signer.wouldPrompt = true; // Nothing more need be asked for the way in to go.
    fireEvent.click(within(dialog).getByRole('button', { name: 'Close' }));
    expect(chip()).toBeNull();
  });

  it('offers an owner who became an admin only what an admin may give', async () => {
    users = [row(OWNER, 'owner'), row(ADMIN, 'owner')];
    await open();
    fireEvent.change(screen.getByLabelText('Role to give'), { target: { value: 'owner' } });
    api.put.mockImplementation(async () => {
      users = [row(OWNER, 'admin'), row(ADMIN, 'owner')];
      return { data: {} };
    });
    fireEvent.change(within(rowOf(OWNER)).getByRole('combobox'), { target: { value: 'admin' } });
    fireEvent.click(within(rowOf(OWNER)).getByRole('button', { name: /^Change/ }));
    signer.wouldPrompt = true;
    fireEvent.click(await screen.findByRole('button', { name: /^Yes/ }));
    await waitFor(() => expect(within(rowOf(ADMIN)).queryByRole('combobox')).toBeNull());
    api.put.mockClear();
    fireEvent.change(keyBox(), { target: { value: NEWCOMER_NPUB } });
    fireEvent.click(grant());
    await waitFor(() => expect(api.put).toHaveBeenCalledTimes(1));
    expect(api.put.mock.calls[0][1]).toEqual({ role: 'viewer' });
  });
});

describe('what it shows', () => {
  it('lists who has a role, what it is, who gave it and when', async () => {
    await open();
    const admin = rowOf(ADMIN);
    expect(admin.textContent).toContain(shortNpub(ADMIN));
    expect(admin.textContent).not.toContain(ADMIN);
    expect((within(admin).getByRole('combobox') as HTMLSelectElement).value).toBe('admin');
    expect(admin.textContent).toContain('You');
    expect(rowOf(EDITOR).textContent).toContain('You');
    expect(admin.textContent).toMatch(/2026/);
    expect(rowOf(OWNER).textContent).toContain('Server setup');
    expect(rowOf(OWNER).textContent).toContain('You');
  });

  it('says what each role may do and that any role enters shared rooms', async () => {
    const dialog = await open();
    for (const name of ['Owner', 'Admin', 'Editor', 'Viewer']) {
      expect(within(dialog).getAllByText(name, { selector: 'dt' })).toHaveLength(1);
    }
    expect(dialog.textContent).toContain('Any role lets a person into shared headset rooms');
  });

  it('marks your own paired headset and offers one that has no role', async () => {
    pairings = [{ device_pubkey: HEADSET, signer_pubkey: OWNER, relays: [] }];
    await open();
    fireEvent.click(await screen.findByRole('button', { name: `Use its key: headset ${shortNpub(HEADSET)}` }));
    expect((keyBox() as HTMLInputElement).value).toBe(nip19.npubEncode(HEADSET));
    expect(document.activeElement).toBe(screen.getByLabelText('Role to give'));
  });
});

describe('who gave it', () => {
  it('shows another giver by their short key', async () => {
    await open('admin');
    expect(rowOf(EDITOR).textContent).toContain(shortNpub(OWNER));
    expect(rowOf(EDITOR).textContent).not.toContain(OWNER);
  });
});

describe('giving a role', () => {
  it('sends the hex key and role once, then reads the list again', async () => {
    await open();
    api.put.mockImplementation(async () => {
      users = [row(NEWCOMER, 'viewer'), ...users];
      return { data: {} };
    });
    fireEvent.change(keyBox(), { target: { value: nip19.npubEncode(NEWCOMER) } });
    fireEvent.click(grant());
    expect(await screen.findByTestId(`role-row-${NEWCOMER}`)).toBeTruthy();
    await waitFor(() => expect((keyBox() as HTMLInputElement).value).toBe(''));
    expect(api.put).toHaveBeenCalledTimes(1);
    expect(api.put).toHaveBeenCalledWith(`/admin/rbac/users/${NEWCOMER}/role`, { role: 'viewer' }, { retries: 0 });
    expect(screen.getByRole('status').textContent).toContain('Viewer');
  });

  it('says what is wrong with a malformed key and sends nothing', async () => {
    await open();
    fireEvent.change(keyBox(), { target: { value: 'npub1notakey' } });
    fireEvent.click(grant());
    expect(screen.getByRole('alert').textContent).toContain('not a public key');
    expect(keyBox().getAttribute('aria-invalid')).toBe('true');
    expect(api.put).not.toHaveBeenCalled();
  });

  it('clears a pasted private key at once and sends nothing', async () => {
    await open();
    fireEvent.change(keyBox(), { target: { value: `nsec1${'q'.repeat(58)}` } });
    expect((keyBox() as HTMLInputElement).value).toBe('');
    expect(screen.getByRole('alert').textContent).toContain('private key');
    expect(api.put).not.toHaveBeenCalled();
  });

  it.each(['paste', 'drop'] as const)('stops a private key before a %s puts it in the box', async (how) => {
    await open();
    const data = { getData: () => `my key: "nsec1${'q'.repeat(58)}"` };
    const went = how === 'paste'
      ? fireEvent.paste(keyBox(), { clipboardData: data })
      : fireEvent.drop(keyBox(), { dataTransfer: data });
    expect(went).toBe(false); // the browser's own insertion was prevented, so there is nothing to undo
    expect(screen.getByRole('alert').textContent).toContain('private key');
  });

  it('refuses the private key of the signed-in person given as plain hex', async () => {
    const secret = '66'.repeat(32);
    const me = getPublicKey(hexToBytes(secret));
    users = [row(me, 'owner'), row(EDITOR, 'editor')];
    await open('owner', me);
    fireEvent.change(keyBox(), { target: { value: secret } });
    expect((keyBox() as HTMLInputElement).value).toBe('');
    expect(screen.getByRole('alert').textContent).toContain('private key');
    fireEvent.click(grant());
    expect(api.put).not.toHaveBeenCalled();
  });

  it('asks before using plain hex, which a private key or an event id also looks like', async () => {
    await open();
    fireEvent.change(keyBox(), { target: { value: NEWCOMER } });
    fireEvent.click(grant());
    const confirm = await screen.findByRole('alertdialog');
    expect(confirm.textContent).toContain('private key');
    expect(confirm.textContent).toContain(NEWCOMER_NPUB);
    expect(api.put).not.toHaveBeenCalled();
    fireEvent.click(within(confirm).getByRole('button', { name: /^Yes/ }));
    await waitFor(() => expect(api.put).toHaveBeenCalledTimes(1));
  });

  it('does not question plain hex that is already on the list', async () => {
    await open();
    api.put.mockResolvedValue({ data: {} });
    fireEvent.change(keyBox(), { target: { value: EDITOR } });
    fireEvent.click(grant());
    await waitFor(() => expect(api.put).toHaveBeenCalledTimes(1));
  });

  it('shows the whole key before it is used, not only its ends', async () => {
    const dialog = await open();
    fireEvent.change(keyBox(), { target: { value: NEWCOMER_NPUB } });
    expect(within(dialog).getByText(/^Read as/).textContent).toContain(NEWCOMER_NPUB);
  });

  it('shows the server refusal when an admin attempts an owner-only change', async () => {
    await open('admin');
    api.put.mockRejectedValue(apiError(403, 'admin may not modify a user currently holding owner'));
    fireEvent.change(keyBox(), { target: { value: OWNER } });
    fireEvent.change(screen.getByLabelText('Role to give'), { target: { value: 'viewer' } });
    fireEvent.click(grant());
    // It changes an owner, so it is confirmed first.
    fireEvent.click(await screen.findByRole('button', { name: 'Yes, change role' }));
    const alert = await screen.findByRole('alert');
    expect(alert.textContent).toContain('The server refused');
    expect(alert.textContent).toContain('admin may not modify a user currently holding owner');
    expect(alert.textContent).toContain('Only an owner');
  });

  it('offers an admin no control over owners and admins, and says why', async () => {
    await open('admin');
    for (const key of [OWNER, ADMIN]) {
      expect(within(rowOf(key)).queryByRole('combobox')).toBeNull();
      expect(within(rowOf(key)).queryByRole('button', { name: /^Remove/ })).toBeNull();
      expect(rowOf(key).textContent).toContain('Only an owner can change this');
    }
    const options = Array.from((screen.getByLabelText('Role to give') as HTMLSelectElement).options);
    expect(options.map((o) => o.value)).toEqual(['editor', 'viewer']);
  });
});

describe('while a change is waiting to be signed', () => {
  it('says so, and offers no second change', async () => {
    await open();
    let finish!: (v: unknown) => void;
    api.put.mockReturnValue(new Promise((resolve) => (finish = resolve)));
    fireEvent.change(keyBox(), { target: { value: NEWCOMER_NPUB } });
    fireEvent.click(grant());
    expect(screen.getByRole('status').textContent).toContain('Waiting for your signer');
    expect(screen.getByRole('status').closest('.sr-only')).toBeNull();
    expect((grant() as HTMLButtonElement).disabled).toBe(true);
    expect((within(rowOf(EDITOR)).getByRole('button', { name: /^Remove/ }) as HTMLButtonElement).disabled).toBe(true);
    await act(async () => finish({ data: {} }));
  });
});

describe('a change whose fate is not simple', () => {
  const chooseViewerFor = (key: string) => {
    fireEvent.change(keyBox(), { target: { value: nip19.npubEncode(key) } });
    fireEvent.click(grant());
  };

  it('is still waiting after the screen is closed and opened again, and then says what happened', async () => {
    const dialog = await open();
    let finish!: (v: unknown) => void;
    api.put.mockReturnValue(new Promise((resolve) => (finish = resolve)));
    chooseViewerFor(NEWCOMER);
    await waitFor(() => expect(api.put).toHaveBeenCalledTimes(1));
    fireEvent.click(within(dialog).getByRole('button', { name: 'Close' }));
    expect(screen.queryByRole('dialog')).toBeNull();

    fireEvent.click(screen.getByRole('button', { name: 'People and roles' }));
    expect((await screen.findByRole('status')).textContent).toContain('Waiting for your signer');
    expect((grant() as HTMLButtonElement).disabled).toBe(true);

    users = [row(NEWCOMER, 'viewer'), ...users];
    await act(async () => finish({ data: {} }));
    await waitFor(() => expect(screen.getByRole('status').textContent).toContain('now has the Viewer role'));
    expect(rowOf(NEWCOMER)).toBeTruthy();
    expect((grant() as HTMLButtonElement).disabled).toBe(false);
  });

  it('forgets an outcome once it has been read and the screen closed', async () => {
    const dialog = await open();
    api.put.mockResolvedValue({ data: {} });
    chooseViewerFor(NEWCOMER);
    await waitFor(() => expect(screen.getByRole('status').textContent).toContain('now has'));
    fireEvent.click(within(dialog).getByRole('button', { name: 'Close' }));
    fireEvent.click(screen.getByRole('button', { name: 'People and roles' }));
    await screen.findByTestId(`role-row-${OWNER}`);
    expect(screen.getByRole('status').textContent).toBe('');
  });

  it('stops waiting for a signer that never answers', async () => {
    await open();
    api.put.mockReturnValue(new Promise(() => {}));
    vi.useFakeTimers();
    try {
      chooseViewerFor(NEWCOMER);
      await act(async () => void (await vi.advanceTimersByTimeAsync(61_000)));
      // An approval may still be on its way to the server.
      expect(screen.getByRole('status').textContent).toContain('Waiting');
      await act(async () => void (await vi.advanceTimersByTimeAsync(60_000)));
      expect(screen.getByRole('alert').textContent).toContain('no answer in time');
      expect((grant() as HTMLButtonElement).disabled).toBe(false);
    } finally {
      vi.useRealTimers();
    }
  });

  it('says that a refused signature changed nothing, and does not ask for a new sign-in', async () => {
    await open();
    // The shared client sends the request unsigned when the signer says no.
    api.put.mockRejectedValue(apiError(401));
    chooseViewerFor(NEWCOMER);
    const alert = await screen.findByRole('alert');
    expect(alert.textContent).toContain('Nothing was changed');
    expect(alert.textContent).toContain('signer');
    expect(alert.textContent).not.toMatch(/sign in again/i);
    expect(rowOf(EDITOR)).toBeTruthy();
  });

  it.each([0, 502, 504])('looks at the list when the answer to a change that worked is lost (%i)', async (status) => {
    await open();
    api.put.mockImplementation(async () => {
      users = [row(NEWCOMER, 'viewer'), ...users];
      throw apiError(status);
    });
    chooseViewerFor(NEWCOMER);
    await waitFor(() => expect(screen.getByRole('status').textContent).toContain('now has the Viewer role'));
    expect(screen.getByRole('status').textContent).toContain('answer was lost');
    expect(screen.queryByRole('alert')).toBeNull();
  });

  it('does not send somebody to a list that could not be read again', async () => {
    await open();
    api.put.mockImplementation(async () => {
      listFailure = apiError(0);
      throw apiError(0);
    });
    chooseViewerFor(NEWCOMER);
    const alert = await screen.findByRole('alert');
    expect(alert.textContent).toContain('list below may be out of date');
    listFailure = null;
    users = [row(NEWCOMER, 'viewer'), ...users];
    fireEvent.click(screen.getByRole('button', { name: 'Read the list again' }));
    expect(await screen.findByTestId(`role-row-${NEWCOMER}`)).toBeTruthy();
  });

  it('drops the list and controls at a refusal of the right itself, even if the list cannot be read after', async () => {
    await open();
    api.put.mockImplementation(async () => {
      listFailure = apiError(0);
      throw apiError(403);
    });
    chooseViewerFor(NEWCOMER);
    await waitFor(() => expect(screen.queryByRole('button', { name: 'Give access' })).toBeNull());
    expect(screen.queryByTestId(`role-row-${OWNER}`)).toBeNull();
  });

  it('says so when the person already had no role to remove', async () => {
    await open();
    api.delete.mockResolvedValue({ data: { reverted_to: 'viewer', had_explicit_role: false } });
    fireEvent.click(within(rowOf(EDITOR)).getByRole('button', { name: /^Remove/ }));
    fireEvent.click(await screen.findByRole('button', { name: 'Yes, remove role' }));
    await waitFor(() => expect(screen.getByRole('status').textContent).toContain('already had no role'));
  });
});

describe('when another administrator changed the same person meanwhile', () => {
  const promoteEditor = () => {
    users = users.map((u) => (u.pubkey === EDITOR ? row(EDITOR, 'owner', ADMIN) : u));
  };

  it('does not send a change that was chosen against an old role', async () => {
    await open();
    promoteEditor();
    fireEvent.change(within(rowOf(EDITOR)).getByRole('combobox'), { target: { value: 'viewer' } });
    fireEvent.click(within(rowOf(EDITOR)).getByRole('button', { name: /^Change role/ }));
    const alert = await screen.findByRole('alert');
    expect(alert.textContent).toContain('Nothing was sent');
    expect(alert.textContent).toContain('Owner');
    expect(api.put).not.toHaveBeenCalled();
    expect((within(rowOf(EDITOR)).getByRole('combobox') as HTMLSelectElement).value).toBe('owner');
  });

  it('does not send a removal confirmed against an old role', async () => {
    await open();
    fireEvent.click(within(rowOf(EDITOR)).getByRole('button', { name: /^Remove/ }));
    const yes = await screen.findByRole('button', { name: 'Yes, remove role' });
    promoteEditor();
    fireEvent.click(yes);
    expect((await screen.findByRole('alert')).textContent).toContain('Nothing was sent');
    expect(api.delete).not.toHaveBeenCalled();
  });

  it('does not give a role to somebody who has just been given another', async () => {
    await open();
    users = [row(NEWCOMER, 'admin', ADMIN), ...users];
    fireEvent.change(keyBox(), { target: { value: NEWCOMER_NPUB } });
    fireEvent.click(grant());
    expect((await screen.findByRole('alert')).textContent).toContain('Nothing was sent');
    expect(api.put).not.toHaveBeenCalled();
  });

  it('sends nothing when the list cannot be read first', async () => {
    await open();
    listFailure = apiError(0);
    fireEvent.change(keyBox(), { target: { value: NEWCOMER_NPUB } });
    fireEvent.click(grant());
    expect((await screen.findByRole('alert')).textContent).toContain('Nothing was sent');
    expect(api.put).not.toHaveBeenCalled();
  });
});

describe('changing and removing', () => {
  it('changes an ordinary role without asking', async () => {
    await open();
    api.put.mockResolvedValue({ data: {} });
    fireEvent.change(within(rowOf(EDITOR)).getByRole('combobox'), { target: { value: 'viewer' } });
    fireEvent.click(within(rowOf(EDITOR)).getByRole('button', { name: /^Change role/ }));
    await waitFor(() => expect(api.put).toHaveBeenCalledTimes(1));
  });

  it('confirms before making an owner, and cancelling sends nothing', async () => {
    await open();
    fireEvent.change(within(rowOf(ADMIN)).getByRole('combobox'), { target: { value: 'owner' } });
    fireEvent.click(within(rowOf(ADMIN)).getByRole('button', { name: /^Change role/ }));
    const confirm = await screen.findByRole('alertdialog');
    expect(confirm.textContent).toContain(shortNpub(ADMIN));
    expect(document.activeElement).toBe(within(confirm).getByRole('button', { name: 'Cancel' }));
    fireEvent.click(within(confirm).getByRole('button', { name: 'Cancel' }));
    expect(screen.queryByRole('alertdialog')).toBeNull();
    expect(api.put).not.toHaveBeenCalled();
  });

  it('returns focus to the button that asked, when cancelled', async () => {
    await open();
    const remove = within(rowOf(EDITOR)).getByRole('button', { name: /^Remove/ });
    remove.focus();
    fireEvent.click(remove);
    fireEvent.click(within(await screen.findByRole('alertdialog')).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(document.activeElement).toBe(remove));
  });

  it('confirms before removing, then says what the person can no longer do', async () => {
    await open();
    api.delete.mockImplementation(async () => {
      users = users.filter((u) => u.pubkey !== EDITOR);
      return { data: { reverted_to: 'viewer', had_explicit_role: true } };
    });
    fireEvent.click(within(rowOf(EDITOR)).getByRole('button', { name: /^Remove/ }));
    expect(api.delete).not.toHaveBeenCalled();
    fireEvent.click(await screen.findByRole('button', { name: 'Yes, remove role' }));
    await waitFor(() => expect(screen.queryByTestId(`role-row-${EDITOR}`)).toBeNull());
    expect(api.delete).toHaveBeenCalledWith(`/admin/rbac/users/${EDITOR}/role`, { retries: 0 });
    expect(screen.getByRole('status').textContent).toContain('shared headset rooms');
  });

  it('warns when removal leaves more than reading behind', async () => {
    await open();
    api.delete.mockResolvedValue({ data: { reverted_to: 'admin', had_explicit_role: true } });
    fireEvent.click(within(rowOf(EDITOR)).getByRole('button', { name: /^Remove/ }));
    fireEvent.click(await screen.findByRole('button', { name: 'Yes, remove role' }));
    await waitFor(() => expect(screen.getByRole('status').textContent).toContain('now treats them as Admin'));
  });

  it('shows the server refusal to remove the last owner', async () => {
    await open();
    api.delete.mockRejectedValue(apiError(409, 'refused: this would remove the last Owner'));
    fireEvent.click(within(rowOf(OWNER)).getByRole('button', { name: /^Remove/ }));
    const confirm = await screen.findByRole('alertdialog');
    expect(confirm.textContent).toContain('your own');
    fireEvent.click(within(confirm).getByRole('button', { name: 'Yes, remove role' }));
    expect((await screen.findByRole('alert')).textContent).toContain('this would remove the last Owner');
    expect(rowOf(OWNER)).toBeTruthy();
  });

  it('withdraws the controls once you have given up the right to use them', async () => {
    await open('admin');
    api.delete.mockImplementation(async () => {
      listFailure = apiError(403);
      return { data: { reverted_to: 'viewer' } };
    });
    // Only an owner can remove an admin, so the server's answer is what takes the right away.
    fireEvent.click(within(rowOf(EDITOR)).getByRole('button', { name: /^Remove/ }));
    fireEvent.click(await screen.findByRole('button', { name: 'Yes, remove role' }));
    await waitFor(() => expect(screen.queryByTestId(`role-row-${OWNER}`)).toBeNull());
    expect(screen.queryByRole('button', { name: 'Give access' })).toBeNull();
    expect(screen.getByRole('alert').textContent).toContain('does not let you manage roles');
  });
});

describe('using it without a mouse, or without seeing it', () => {
  const messages = () => screen.getByRole('group', { name: 'Outcome' });

  it('puts focus back in the key box after giving a role', async () => {
    await open();
    api.put.mockResolvedValue({ data: {} });
    fireEvent.change(keyBox(), { target: { value: NEWCOMER_NPUB } });
    grant().focus();
    fireEvent.click(grant());
    expect(document.activeElement).toBe(messages()); // not lost on a disabled button
    await waitFor(() => expect(document.activeElement).toBe(keyBox()));
  });

  it('puts focus on the outcome when the row that was acted on has gone', async () => {
    await open();
    api.delete.mockImplementation(async () => {
      users = users.filter((u) => u.pubkey !== EDITOR);
      return { data: { reverted_to: 'viewer', had_explicit_role: true } };
    });
    const remove = within(rowOf(EDITOR)).getByRole('button', { name: /^Remove/ });
    remove.focus();
    fireEvent.click(remove);
    fireEvent.click(await screen.findByRole('button', { name: 'Yes, remove role' }));
    await waitFor(() => expect(screen.queryByTestId(`role-row-${EDITOR}`)).toBeNull());
    await waitFor(() => expect(document.activeElement).toBe(messages()));
  });

  it('shows the role a person has, not the one that was refused or cancelled', async () => {
    await open();
    const select = () => within(rowOf(ADMIN)).getByRole('combobox') as HTMLSelectElement;
    const choose = () => {
      fireEvent.change(select(), { target: { value: 'owner' } });
      const change = within(rowOf(ADMIN)).getByRole('button', { name: /^Change/ });
      change.focus();
      fireEvent.click(change);
    };
    choose();
    fireEvent.click(await screen.findByRole('button', { name: 'Cancel' }));
    expect(select().value).toBe('admin');
    await waitFor(() => expect(document.activeElement).toBe(select()));

    api.put.mockRejectedValue(apiError(500, 'disk full'));
    choose();
    fireEvent.click(await screen.findByRole('button', { name: /^Yes/ }));
    await screen.findByRole('alert');
    expect(select().value).toBe('admin');
  });

  it.each([
    ['Escape', () => fireEvent.keyDown(document.activeElement!, { key: 'Escape' })],
    ['the close button', () => fireEvent.click(within(screen.getByRole('alertdialog')).getByRole('button', { name: 'Close' }))],
  ])('takes %s as no', async (_name, leave) => {
    await open();
    fireEvent.click(within(rowOf(EDITOR)).getByRole('button', { name: /^Remove/ }));
    await screen.findByRole('alertdialog');
    leave();
    await waitFor(() => expect(screen.queryByRole('alertdialog')).toBeNull());
    expect(api.delete).not.toHaveBeenCalled();
    expect(screen.getByRole('dialog', { name: 'People and roles' })).toBeTruthy();
  });

  it('returns focus to the way in when closed', async () => {
    const dialog = await open();
    fireEvent.click(within(dialog).getByRole('button', { name: 'Close' }));
    await waitFor(() =>
      expect(document.activeElement).toBe(screen.getByRole('button', { name: 'People and roles' })),
    );
  });

  it('copies the whole key, and says when it could not', async () => {
    const writeText = vi.fn().mockResolvedValueOnce(undefined).mockRejectedValueOnce(new Error('denied'));
    vi.stubGlobal('navigator', Object.assign(Object.create(navigator), { clipboard: { writeText } }));
    try {
      await open();
      const copy = () => within(rowOf(EDITOR)).getByRole('button', { name: /cop/i });
      fireEvent.click(copy());
      await waitFor(() => expect(copy().getAttribute('aria-label')).toMatch(/^Copied/));
      expect(writeText).toHaveBeenCalledWith(nip19.npubEncode(EDITOR));
      fireEvent.click(copy());
      await waitFor(() => expect(copy().textContent).toBe('Could not copy'));
    } finally {
      vi.unstubAllGlobals();
    }
  });

  it('announces that the person already has a role', async () => {
    await open();
    fireEvent.change(keyBox(), { target: { value: nip19.npubEncode(EDITOR) } });
    expect(screen.getByText(/already has the Editor role/).closest('[aria-live="polite"]')).toBeTruthy();
  });

  it('puts nothing but terms and descriptions in the description list', async () => {
    const dialog = await open();
    expect(dialog.querySelector('dl p')).toBeNull();
  });
});

describe('what the controls allow', () => {
  it('offers an admin only editor and viewer in a row', async () => {
    await open('admin');
    const options = Array.from((within(rowOf(EDITOR)).getByRole('combobox') as HTMLSelectElement).options);
    expect(options.map((o) => o.value)).toEqual(['editor', 'viewer']);
  });

  it('holds back a row change already chosen while another is being signed', async () => {
    await open();
    fireEvent.change(within(rowOf(EDITOR)).getByRole('combobox'), { target: { value: 'viewer' } });
    let finish!: (v: unknown) => void;
    api.put.mockReturnValue(new Promise((resolve) => (finish = resolve)));
    fireEvent.change(keyBox(), { target: { value: NEWCOMER_NPUB } });
    fireEvent.click(grant());
    const change = within(rowOf(EDITOR)).getByRole('button', { name: /^Change/ }) as HTMLButtonElement;
    expect(change.disabled).toBe(true);
    await waitFor(() => expect(api.put).toHaveBeenCalledTimes(1));
    await act(async () => finish({ data: {} }));
  });

  it('marks your paired headset in the list', async () => {
    pairings = [{ device_pubkey: EDITOR, signer_pubkey: OWNER, relays: [] }];
    await open();
    await waitFor(() => expect(rowOf(EDITOR).textContent).toContain('Your headset'));
    expect(rowOf(ADMIN).textContent).not.toContain('Your headset');
  });

  it('sends a row change for that person and role, and leaves a key being typed alone', async () => {
    await open();
    api.put.mockResolvedValue({ data: {} });
    fireEvent.change(keyBox(), { target: { value: NEWCOMER_NPUB } });
    fireEvent.change(within(rowOf(EDITOR)).getByRole('combobox'), { target: { value: 'viewer' } });
    fireEvent.click(within(rowOf(EDITOR)).getByRole('button', { name: /^Change/ }));
    await waitFor(() => expect(api.put).toHaveBeenCalledTimes(1));
    expect(api.put).toHaveBeenCalledWith(`/admin/rbac/users/${EDITOR}/role`, { role: 'viewer' }, { retries: 0 });
    await waitFor(() => expect(screen.getByRole('status').textContent).toContain('now has'));
    await act(async () => {});
    expect((keyBox() as HTMLInputElement).value).toBe(NEWCOMER_NPUB);
  });
});

describe('when things go wrong', () => {
  it('does not claim to know the outcome of a write when the connection is lost', async () => {
    await open();
    api.put.mockRejectedValue(apiError(0));
    fireEvent.change(keyBox(), { target: { value: NEWCOMER_NPUB } });
    fireEvent.click(grant());
    const alert = await screen.findByRole('alert');
    expect(alert.textContent).toContain('could not be reached');
    expect(alert.textContent).toContain('not known whether');
    // The key is still there to try again.
    expect((keyBox() as HTMLInputElement).value).toBe(NEWCOMER_NPUB);
  });

  it('offers to try again when the list cannot be read', async () => {
    listFailure = apiError(0);
    await open();
    expect(screen.getByRole('alert').textContent).toContain('could not be reached');
    listFailure = null;
    fireEvent.click(screen.getByRole('button', { name: 'Read the list again' }));
    expect(await screen.findByTestId(`role-row-${EDITOR}`)).toBeTruthy();
  });

  it('shows no controls when the sign-in has expired', async () => {
    listFailure = apiError(401);
    await open();
    expect(screen.getByRole('alert').textContent).toMatch(/sign in again/i);
    expect(screen.queryByRole('button', { name: 'Give access' })).toBeNull();
    expect(screen.queryByRole('combobox')).toBeNull();
  });

  it('drops the controls when a write finds the sign-in expired', async () => {
    await open();
    api.put.mockImplementation(async () => {
      listFailure = apiError(401);
      throw apiError(401);
    });
    fireEvent.change(keyBox(), { target: { value: NEWCOMER_NPUB } });
    fireEvent.click(grant());
    await waitFor(() => expect(screen.queryByRole('button', { name: 'Give access' })).toBeNull());
    expect(screen.getByRole('alert').textContent).toMatch(/sign in again/i);
  });
});
