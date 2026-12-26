import { renderHook, waitFor } from '@testing-library/react';
import { expect, it, vi } from 'vitest';

const pod = vi.hoisted(() => ({ fetchJsonLd: vi.fn(), subscribe: vi.fn(() => () => {}) }));
vi.mock('../../../../services/SolidPodService', () => ({ default: pod }));

import { useSolidContainer } from '../useSolidContainer';

it('gives each file an address of its own, and shows its name as it is', async () => {
  const names = ['what', 'what?.jsonld', 'a#b.jsonld', '100%25.jsonld', 'plain.jsonld'];
  pod.fetchJsonLd.mockResolvedValue({ 'ldp:contains': names.map((n) => ({ '@id': `/p/${n}` })) });
  const { result } = renderHook(() => useSolidContainer('/p/'));
  await waitFor(() => expect(result.current.items).toHaveLength(names.length));
  expect(Object.fromEntries(result.current.items.map((i) => [i.name, i.url]))).toEqual({
    what: '/p/what', 'what?.jsonld': '/p/what%3F.jsonld', 'a#b.jsonld': '/p/a%23b.jsonld', '100%25.jsonld': '/p/100%25.jsonld', 'plain.jsonld': '/p/plain.jsonld',
  });
});
