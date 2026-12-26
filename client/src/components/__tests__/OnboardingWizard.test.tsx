/** The sign-in card: both ways in are offered at once, and a key can be imported. */
import React from 'react';
import { afterEach, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen } from '@testing-library/react';

vi.mock('../../hooks/useNostrAuth', () => ({ useNostrAuth: () => ({ isDevLoginAvailable: false, devLogin: vi.fn(), hasNip07: false, login: vi.fn() }) }));
import { OnboardingWizard } from '../OnboardingWizard';

afterEach(cleanup);
const press = (name: string | RegExp) => fireEvent.click(screen.getByRole('button', { name }));

it('leads to a new identity', () => {
  render(<OnboardingWizard onComplete={vi.fn()} />);
  press('Create an identity');
  expect(screen.getByRole('heading', { name: 'Choose a username' })).toBeTruthy();
});

it('leads to the ways of signing in, and offers no development sign-in where there is none', () => {
  render(<OnboardingWizard onComplete={vi.fn()} />);
  expect(screen.queryByRole('button', { name: /Development/ })).toBeNull();
  press('Sign in');
  expect(screen.getByRole('button', { name: 'Sign in with a passkey' })).toBeTruthy();
  press(/Import a private key/);
  expect(screen.getByRole<HTMLButtonElement>('button', { name: 'Sign in with this key' }).disabled).toBe(true);
});
