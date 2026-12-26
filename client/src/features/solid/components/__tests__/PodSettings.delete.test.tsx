import { fireEvent, render, screen, within } from '@testing-library/react';
import { expect, it, vi } from 'vitest';

const pod = vi.hoisted(() => ({ deletePod: vi.fn(), error: null as string | null }));
vi.mock('../../hooks/useSolidPod', () => ({
  useSolidPod: () => ({ podInfo: { exists: true, podUrl: '/solid/npub1p/' }, isLoading: false, error: pod.error, checkPod: vi.fn(), createPod: vi.fn(), deletePod: pod.deletePod }),
}));

import { PodSettings } from '../PodSettings';

it('says in the open dialog that the pod was not deleted, and not again when it is opened anew', async () => {
  pod.deletePod.mockImplementation(async () => { pod.error = 'not confirmed'; return false; });
  render(<PodSettings />);
  const open = () => fireEvent.click(screen.getByRole('button', { name: 'Delete' }));
  open();
  expect(within(screen.getByRole('dialog')).queryByRole('alert')).toBeNull();
  fireEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Delete Pod' }));
  expect((await within(screen.getByRole('dialog')).findByRole('alert')).textContent).toBe('not confirmed');
  fireEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Cancel' }));
  open();
  expect(within(screen.getByRole('dialog')).queryByRole('alert')).toBeNull();
});
