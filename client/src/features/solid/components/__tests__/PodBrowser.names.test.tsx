import React from 'react';
import { fireEvent, render, screen } from '@testing-library/react';
import { expect, it, vi } from 'vitest';

const pod = vi.hoisted(() => ({ fetchJsonLd: vi.fn() }));
const info = vi.hoisted(() => ({ podUrl: '/p/' }));
const file = vi.hoisted(() => ({ resource: { name: 'x' }, metadata: {}, isLoading: false, error: null, fetch: vi.fn(), save: vi.fn() }));
vi.mock('../../../../services/SolidPodService', () => ({ default: pod }));
vi.mock('../../hooks/useSolidPod', () => ({ useSolidPod: () => ({ podInfo: { exists: true, podUrl: info.podUrl }, isLoading: false, error: null }) }));
vi.mock('../../hooks/useSolidResource', () => ({ useSolidResource: () => file }));

import { PodBrowser } from '../PodBrowser';
import { ResourceEditor } from '../ResourceEditor';

it('asks for the file picked, and calls it by its name', async () => {
  pod.fetchJsonLd.mockResolvedValue({ 'ldp:contains': [{ '@id': '/p/what?.jsonld' }, { '@id': '/p/what' }] });
  const picked = vi.fn();
  render(<PodBrowser onResourceSelect={picked} />);
  fireEvent.click(await screen.findByText('what?.jsonld'));
  expect(picked).toHaveBeenCalledWith('/p/what%3F.jsonld');
  expect(screen.getByRole('button', { name: 'what?.jsonld' })).toBeTruthy(); // the breadcrumb

  const row = screen.getAllByText('what?.jsonld').find((e) => e.tagName === 'SPAN')!.parentElement!;
  fireEvent.mouseEnter(row);
  // Copying its address is all that a row offers; nothing here deletes a file.
  const copy = vi.fn();
  Object.defineProperty(navigator, 'clipboard', { value: { writeText: copy }, configurable: true });
  const buttons = [...row.querySelectorAll('button')];
  buttons.forEach((b) => fireEvent.click(b));
  expect(copy).toHaveBeenCalledExactlyOnceWith('/p/what%3F.jsonld');
});

it('goes back to a folder by its address, not by its name', async () => {
  pod.fetchJsonLd.mockImplementation(async (folder: string) => ({ 'ldp:contains': folder === '/p/' ? [{ '@id': '/p/d%41/', '@type': ['ldp:Container'] }] : [{ '@id': '/p/d%41/x' }] }));
  render(<PodBrowser />);
  const folder = await screen.findByText('d%41');
  fireEvent.click(folder.parentElement!.querySelector('button')!);
  fireEvent.click(await screen.findByText('x'));
  fireEvent.click(screen.getByRole('button', { name: 'd%41' }));
  fireEvent.click(screen.getByRole('button', { name: 'd%41' }));
  expect(screen.getByRole('button', { name: 'd%41' })).toBeTruthy();
});

it('shows one step per folder under the pod, though a listing names them without the proxy\'s prefix', async () => {
  // The server lists `/<pod>/…`; the browser knows the pod as `/solid/<pod>/`.
  info.podUrl = '/solid/npub1p/';
  const odd = 'a?b #1 100%';
  const escaped = '/npub1p/a%3Fb %231 100%25/';
  pod.fetchJsonLd.mockImplementation(async (folder: string) => ({
    'ldp:contains': folder === '/solid/npub1p/'
      ? [{ '@id': `/npub1p/${odd}/`, '@type': ['ldp:Container'] }]
      : [{ '@id': `/npub1p/${odd}/x.jsonld` }],
  }));
  try {
    render(<PodBrowser />);
    const crumbs = () => screen.getByRole('button', { name: 'Pod' }).parentElement!.querySelectorAll('button');
    const names = () => [...crumbs()].map((b) => b.textContent);
    const folder = await screen.findByText(odd);
    fireEvent.click(folder.parentElement!.querySelector('button')!);
    expect(pod.fetchJsonLd).toHaveBeenLastCalledWith(escaped);
    fireEvent.click(await screen.findByText('x.jsonld'));
    expect(names()).toEqual(['Pod', odd, 'x.jsonld']);
    // Back to the folder by its crumb: its row is the one marked.
    fireEvent.click(crumbs()[1]);
    expect(names()).toEqual(['Pod', odd]);
    const row = screen.getAllByText(odd).find((e) => e.tagName === 'SPAN')!.parentElement!;
    expect(row.className).toContain(' bg-accent');
  } finally {
    info.podUrl = '/p/';
  }
});

it('titles the editor with the name of the file', () => {
  render(<ResourceEditor resourceUrl="/p/50%2525.jsonld" />);
  expect(screen.getByText('50%25.jsonld')).toBeTruthy();
});
