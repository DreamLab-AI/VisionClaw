import { act, fireEvent, render, screen } from '@testing-library/react';
import { expect, it, vi } from 'vitest';

const pod = vi.hoisted(() => ({ initPod: vi.fn(), checkPodExists: vi.fn() }));
vi.mock('../../../../services/SolidPodService', () => ({ default: pod }));
vi.mock('../../../../services/nostrAuthService', () => ({ nostrAuth: { isAuthenticated: () => true } }));
vi.mock('../../../../hooks/useNostrAuth', () => ({ useNostrAuth: () => ({ authenticated: true }) }));

import { PodSettings } from '../PodSettings';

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

it('offers no deletion of the pod, which the server cannot do', async () => {
  pod.initPod.mockResolvedValue({ success: true, podUrl: '/solid/npub1p/' });
  render(<PodSettings />);
  await screen.findByRole('button', { name: /Refresh/ });
  expect(screen.queryByRole('button', { name: /delete/i })).toBeNull();
});
