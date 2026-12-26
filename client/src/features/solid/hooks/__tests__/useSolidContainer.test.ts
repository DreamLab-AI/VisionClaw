import { renderHook, waitFor } from '@testing-library/react';
import { expect, it, vi } from 'vitest';

const pod = vi.hoisted(() => ({ fetchJsonLd: vi.fn(), subscribe: vi.fn(() => () => {}) }));
vi.mock('../../../../services/SolidPodService', () => ({ default: pod }));

import { nameInAddress, useSolidContainer } from '../useSolidContainer';

it('gives each file an address of its own, and shows its name as it is', async () => {
  const names = ['what', 'what?.jsonld', 'a#b#c.jsonld', '50%.jsonld', '50%25.jsonld', 'plain.jsonld', 'd%41/'];
  pod.fetchJsonLd.mockResolvedValue({ 'ldp:contains': names.map((n) => ({ '@id': `/p/${n}` })) });
  const { result } = renderHook(() => useSolidContainer('/p/'));
  await waitFor(() => expect(result.current.items).toHaveLength(names.length));
  expect(Object.fromEntries(result.current.items.map((i) => [i.name, i.url]))).toEqual({
    what: '/p/what', 'what?.jsonld': '/p/what%3F.jsonld', 'a#b#c.jsonld': '/p/a%23b%23c.jsonld', '50%.jsonld': '/p/50%25.jsonld', '50%25.jsonld': '/p/50%2525.jsonld', 'plain.jsonld': '/p/plain.jsonld', 'd%41': '/p/d%2541/',
  });
  for (const item of result.current.items) expect(nameInAddress(item.url)).toBe(item.name);
  expect(nameInAddress('/p/100%')).toBe('100%');
});
