import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { expect, it, vi } from 'vitest';

const pod = vi.hoisted(() => ({ initPod: vi.fn(), checkPodExists: vi.fn(), deleteResource: vi.fn() }));
vi.mock('../../../../services/SolidPodService', () => ({ default: pod }));
vi.mock('../../../../services/nostrAuthService', () => ({ nostrAuth: { isAuthenticated: () => true } }));
vi.mock('../../../../hooks/useNostrAuth', () => ({ useNostrAuth: () => ({ authenticated: true }) }));

import { PodSettings } from '../PodSettings';

it('keeps the dialog in place while the server is asked, and closes it when the pod is gone', async () => {
  pod.initPod.mockResolvedValue({ success: true, podUrl: '/solid/npub1p/' });
  let answer!: (deleted: boolean) => void;
  pod.deleteResource.mockImplementation(() => new Promise<boolean>((resolve) => { answer = resolve; }));
  render(<PodSettings />);
  fireEvent.click(await screen.findByRole('button', { name: 'Delete' }));
  const dialog = screen.getByRole('dialog');

  const button = within(dialog).getByRole('button', { name: /Delete Pod/ });
  fireEvent.click(button);
  expect(screen.getByRole('dialog')).toBe(dialog);
  // It runs once, and nothing here looks as if it could be called back.
  expect(button).toBeInTheDocument();
  fireEvent.click(button);
  expect(pod.deleteResource).toHaveBeenCalledOnce();
  expect(within(dialog).getByRole('button', { name: 'Cancel' })).toBeDisabled();
  fireEvent.click(within(dialog).getByRole('button', { name: 'Close' }));
  fireEvent.keyDown(dialog, { key: 'Escape' });
  expect(screen.getByRole('dialog')).toBe(dialog);
  await act(async () => answer(false));
  // The same dialog, with the message added to it: that is what a screen reader reads out.
  expect(screen.getByRole('dialog')).toBe(dialog);
  expect(within(dialog).getByRole('alert').textContent).toMatch(/did not confirm/);

  fireEvent.click(within(dialog).getByRole('button', { name: /Delete Pod/ }));
  await act(async () => answer(true));
  await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());

  // Nor does it wait there for the next pod.
  fireEvent.click(screen.getByRole('button', { name: /Create Pod/ }));
  fireEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: /Create Pod/ }));
  expect(await screen.findByRole('button', { name: 'Delete' })).toBeTruthy();
  expect(screen.queryByRole('dialog')).toBeNull();
});

it('shows that a refresh is running', async () => {
  pod.initPod.mockResolvedValue({ success: true, podUrl: '/solid/npub1p/' });
  render(<PodSettings />);
  const refresh = await screen.findByRole('button', { name: /Refresh/ });
  let done!: (v: unknown) => void;
  pod.initPod.mockImplementation(() => new Promise((resolve) => { done = resolve; }));
  fireEvent.click(refresh);
  expect(screen.queryByRole('button', { name: /Refresh/ })).toBeNull();
  await act(async () => done({ success: true, podUrl: '/solid/npub1p/' }));
  expect(screen.getByRole('button', { name: /Refresh/ })).toBeTruthy();
});
