import React from 'react';
import { expect, it, vi } from 'vitest';
import { fireEvent, render, screen } from '@testing-library/react';

const solid = vi.hoisted(() => ({ resource: { name: 'note' }, metadata: {}, isLoading: false, error: null, fetch: vi.fn(), save: vi.fn() }));
vi.mock('../../hooks/useSolidResource', () => ({ useSolidResource: () => solid }));

import { unsavedWork } from '../../../../services/unsavedWork';
import { ResourceEditor } from '../ResourceEditor';

it('reports a changed file as unsaved work, by kind, until it is closed', () => {
  const { unmount } = render(<ResourceEditor resourceUrl="https://pod.example/note" />);
  expect(unsavedWork()).toEqual([]);
  fireEvent.change(screen.getByPlaceholderText('Enter JSON-LD content...'), { target: { value: '{"name":"secret"}' } });
  expect(unsavedWork()).toEqual(['a pod file']);
  unmount();
  expect(unsavedWork()).toEqual([]);
});
