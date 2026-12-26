import { act, renderHook, waitFor } from '@testing-library/react';
import { beforeEach, expect, it, vi } from 'vitest';

const pod = vi.hoisted(() => ({ initPod: vi.fn(), checkPodExists: vi.fn(), deleteResource: vi.fn() }));
vi.mock('../../../../services/SolidPodService', () => ({ default: pod }));
vi.mock('../../../../services/nostrAuthService', () => ({ nostrAuth: { isAuthenticated: () => true } }));
vi.mock('../../../../hooks/useNostrAuth', () => ({ useNostrAuth: () => ({ authenticated: true }) }));

import { useSolidPod } from '../useSolidPod';

beforeEach(() => {
  pod.initPod.mockResolvedValue({ success: true, podUrl: 'http://localhost:3001/solid/npub1p/', webId: 'http://localhost:3001/solid/npub1p/profile/card#me' });
});

it('shows the pod at the address the browser reaches it at', async () => {
  const { result } = renderHook(() => useSolidPod());
  await waitFor(() => expect(result.current.podInfo?.podUrl).toBe('/solid/npub1p/'));
  expect(result.current.podInfo?.webId).toBe('/solid/npub1p/profile/card#me');
});

it('says so when the server does not delete the pod, and keeps showing it', async () => {
  pod.deleteResource.mockResolvedValue(false);
  const { result } = renderHook(() => useSolidPod());
  await waitFor(() => expect(result.current.podInfo?.exists).toBe(true));
  await act(async () => { expect(await result.current.deletePod()).toBe(false); });
  expect(pod.deleteResource).toHaveBeenCalledWith('/solid/npub1p/');
  expect(result.current.error).toMatch(/did not confirm/);
  expect(result.current.podInfo?.exists).toBe(true);
});
