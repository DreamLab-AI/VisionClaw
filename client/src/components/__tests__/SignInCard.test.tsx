/** The sign-in card offers what works here, and says what is wrong with a key. */
import React from 'react';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { nip19 } from 'nostr-tools';
import { getPublicKey } from 'nostr-tools/pure';

const auth = vi.hoisted(() => ({ hasNip07: false, isDevLoginAvailable: false, login: vi.fn(), devLogin: vi.fn(), withKey: vi.fn() }));
vi.mock('../../hooks/useNostrAuth', () => ({ useNostrAuth: () => auth }));
vi.mock('../../services/nostrAuthService', () => ({ nostrAuth: { loginWithKey: auth.withKey } }));
import { SignInCard, readSecretKey } from '../SignInCard';

// Made up for this test.
const KEY = new Uint8Array(32).fill(7);
const HEX = '07'.repeat(32);
const type = (value: string) => fireEvent.change(screen.getByLabelText('Private key'), { target: { value } });
const press = (name: string) => fireEvent.click(screen.getByRole('button', { name }));

beforeEach(() => { Object.assign(auth, { hasNip07: false, isDevLoginAvailable: false }); vi.clearAllMocks(); });
afterEach(cleanup);

it.each([['hex', HEX], ['hex in capitals and spaces', `  ${HEX.toUpperCase()} `], ['nsec', nip19.nsecEncode(KEY)]])('signs in with a key as %s, and forgets what was typed', async (_, typed) => {
  render(<SignInCard />);
  type(typed);
  press('Sign in with this key');
  await waitFor(() => expect(auth.withKey).toHaveBeenCalledWith(getPublicKey(KEY), KEY));
  await waitFor(() => expect(screen.getByLabelText<HTMLInputElement>('Private key').value).toBe(''));
});

it.each([['0707', /has 4/], [nip19.nsecEncode(KEY).slice(0, -1) + 'x', /not valid/], [nip19.npubEncode(getPublicKey(KEY)), /starts with nsec1/]])('says what is wrong with %s and signs nobody in', (typed, said) => {
  render(<SignInCard />);
  type(typed);
  press('Sign in with this key');
  expect(screen.getByRole('alert').textContent).toMatch(said);
  expect(auth.withKey).not.toHaveBeenCalled();
});

it('refuses a hex number that is no key, in plain words', () => {
  for (const no of ['0'.repeat(64), 'f'.repeat(64)]) expect(readSecretKey(no)).toEqual({ problem: 'This number is not a possible key.' });
});

it('keeps the key out of logs, storage, the address and what is said', async () => {
  const written: unknown[] = [];
  const spies = (['log', 'info', 'warn', 'error', 'debug'] as const).map((m) => vi.spyOn(console, m).mockImplementation((...a) => { written.push(...a); }));
  spies.push(vi.spyOn(Storage.prototype, 'setItem').mockImplementation((...a) => { written.push(...a); }) as never);
  auth.withKey.mockRejectedValueOnce(new Error('no room to store the person'));
  render(<SignInCard />);
  const field = screen.getByLabelText<HTMLInputElement>('Private key');
  expect([field.type, field.autocomplete, field.name]).toEqual(['password', 'off', '']);
  type(HEX);
  const sent = fireEvent.submit(field.form!);
  expect(sent, 'the browser must not submit the form').toBe(false);
  expect((await screen.findByRole('alert')).textContent).toBe('no room to store the person');
  const nsec = nip19.nsecEncode(KEY);
  type(`${nsec.slice(0, -1)}${nsec.endsWith('q') ? 'p' : 'q'}`);
  press('Sign in with this key');
  expect(screen.getByRole('alert').textContent).not.toContain(nsec.slice(5, 15));
  type(`${HEX}ab`);
  press('Sign in with this key');
  expect(screen.getByRole('alert').textContent).not.toContain('0707');
  expect(field.getAttribute('aria-describedby')).toBe(screen.getByRole('alert').id);
  expect(JSON.stringify(written) + window.location.href).not.toContain('0707');
  spies.forEach((s) => s.mockRestore());
});

it('keeps the form open, with what was typed, when an extension is found meanwhile', () => {
  const { rerender } = render(<SignInCard />);
  type('nsec1half');
  auth.hasNip07 = true;
  rerender(<SignInCard />);
  expect(screen.getByRole('button', { name: /signing extension/ })).toBeTruthy();
  expect(screen.getByLabelText('Private key').closest('details')!.open).toBe(true);
  expect(screen.getByLabelText<HTMLInputElement>('Private key').value).toBe('nsec1half');
});

it('lets one use a key while the extension does not answer', async () => {
  auth.hasNip07 = true;
  auth.login.mockReturnValueOnce(new Promise(() => {}));
  render(<SignInCard />);
  expect(screen.getByLabelText('Private key').closest('details')!.open).toBe(false);
  press('Sign in with your signing extension');
  await screen.findByText('Waiting for the extension…');
  type(HEX);
  press('Sign in with this key');
  await waitFor(() => expect(auth.withKey).toHaveBeenCalledOnce());
  // The key is done, the extension is still being asked: no second prompt.
  press('Waiting for the extension…');
  expect(auth.login).toHaveBeenCalledOnce();
});

it('offers the extension only where there is one, and says when it refuses', async () => {
  const { unmount } = render(<SignInCard />);
  expect(screen.queryByRole('button', { name: /extension/ })).toBeNull();
  expect(screen.queryByRole('button', { name: /Development/ })).toBeNull();
  unmount();
  auth.hasNip07 = true;
  auth.login.mockRejectedValueOnce(new Error('declined'));
  render(<SignInCard />);
  press('Sign in with your signing extension');
  expect((await screen.findByRole('alert')).textContent).toBe('declined');
  press('Sign in with your signing extension');
  await waitFor(() => expect(auth.login).toHaveBeenCalledTimes(2));
});

it('offers the development sign-in where the build has it', async () => {
  auth.isDevLoginAvailable = true;
  render(<SignInCard />);
  press('Development sign-in');
  await waitFor(() => expect(auth.devLogin).toHaveBeenCalledOnce());
});

it('says why a sign-in has ended, until somebody tries again', async () => {
  render(<SignInCard notice="Your signing extension now uses another account. Sign in again." />);
  expect(screen.getByRole('status').textContent).toMatch(/another account/);
  type('abc');
  press('Sign in with this key');
  expect(screen.queryByRole('status')).toBeNull();
  expect(screen.getByRole('alert')).toBeTruthy();
});
