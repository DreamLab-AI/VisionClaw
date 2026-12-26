/** The sign-in card offers what works here, and says what is wrong with a key. */
import React from 'react';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { nip19 } from 'nostr-tools';
import { getPublicKey } from 'nostr-tools/pure';

const auth = vi.hoisted(() => ({ hasNip07: false, isDevLoginAvailable: false, login: vi.fn(), devLogin: vi.fn(), withKey: vi.fn() }));
vi.mock('../../hooks/useNostrAuth', () => ({ useNostrAuth: () => auth }));
vi.mock('../../services/nostrAuthService', () => ({ nostrAuth: { loginWithPasskey: auth.withKey } }));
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

it('refuses a hex number that is no key', async () => {
  expect(readSecretKey('0'.repeat(64))).toHaveProperty('key');
  render(<SignInCard />);
  type('0'.repeat(64));
  press('Sign in with this key');
  await screen.findByRole('alert');
  expect(auth.withKey).not.toHaveBeenCalled();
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
});

it('offers the development sign-in where the build has it', async () => {
  auth.isDevLoginAvailable = true;
  render(<SignInCard />);
  press('Development sign-in');
  await waitFor(() => expect(auth.devLogin).toHaveBeenCalledOnce());
});
