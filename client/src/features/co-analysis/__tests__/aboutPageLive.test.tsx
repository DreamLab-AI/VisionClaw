/**
 * The panel as one person has it, against a running server: they select a page and, if told to, narrow
 * the list to the questions about it and open one. It writes down what was sent and what was on the screen,
 * and scripts/co-analysis-acceptance.mjs compares that between people, pages and ways.
 *
 * It runs only from there, which writes the file that `ABOUT_PAGE_LIVE` names.
 */
import React from 'react';
import { readFileSync, writeFileSync } from 'node:fs';
import { afterAll, describe, expect, it, vi } from 'vitest';
import { act, cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { nostrAuth } from '../../../services/nostrAuthService';
import { CandidatePanel } from '../CandidatePanel';
import { useCandidateStore } from '../candidateStore';
import { connectTo, withKey } from './liveServer';

interface Told {
  origin: string;
  /** Secret key, in hex. */
  person: string;
  page: string;
  narrowed: boolean;
  /** Whether the server lists questions for this person. */
  lists: boolean;
  /** Where to write what was seen. */
  seen: string;
}

// See live.test.ts.
vi.stubGlobal('Uint8Array', Object.getPrototypeOf(Buffer));
const file = process.env.ABOUT_PAGE_LIVE;
const told: Told | null = file ? (JSON.parse(readFileSync(file, 'utf8')) as Told) : null;

describe.skipIf(!told)('the panel with a page selected, against a running server', () => {
  const live = told as Told;
  afterAll(async () => {
    cleanup();
    await nostrAuth.logout();
    vi.unstubAllGlobals();
  });

  it('goes through its questions and writes down what it did', async () => {
    const sent: unknown[] = [];
    connectTo(live.origin, (...request) => { sent.push(request); });
    // As the app starts: the panel hears of nobody before that.
    await nostrAuth.initialize();
    await withKey(live.person);
    const { container } = render(<CandidatePanel />);
    const store = () => useCandidateStore.getState();
    await waitFor(() => expect(store().feature).toBe(live.lists ? 'present' : 'absent'), { timeout: 10_000 });
    const choose = () => act(() => {
      window.dispatchEvent(new CustomEvent('visionclaw:node-selected', {
        detail: { nodeId: '1', metadataId: live.page, metadata: {} },
      }));
    });
    let offer: string | null = null;
    let shown: string[] = [];
    let opened: string | null = null;
    if (live.lists) {
      fireEvent.click(screen.getByRole('button', { name: 'Questions' }));
      choose();
      const about = () => screen.getByRole('button', { name: /^About this page/ });
      if (live.narrowed) fireEvent.click(about());
      for (let more; (more = screen.queryByRole('button', { name: 'More questions' }));) {
        const had = store().items.length;
        fireEvent.click(more);
        await waitFor(() => expect(store().items.length).toBeGreaterThan(had), { timeout: 10_000 });
      }
      offer = about().textContent;
      const entries = () => within(screen.getByRole('list', { name: 'Questions' })).getAllByRole('button');
      shown = entries().map((entry) => entry.textContent ?? '');
      // The first question about the page, found by eye if the list has all.
      const { item } = store().items.find((entry) => entry.item?.question.pages.includes(live.page))!;
      const title = item!.pages.find(({ page }) => page === live.page)!.title;
      fireEvent.click(entries().find((entry) => entry.textContent?.includes(title))!);
      await waitFor(() => expect(store().open?.record).toBeTruthy(), { timeout: 10_000 });
      expect(store().open?.record?.view).toBe('blind');
      opened = store().open!.id;
    } else {
      choose();
      act(() => store().showAbout(live.narrowed));
      await act(async () => { await new Promise((done) => setTimeout(done, 500)); });
    }
    writeFileSync(live.seen, JSON.stringify({
      sent, offer, shown, opened, html: live.lists ? null : container.innerHTML, items: store().items.length,
    }));
  }, 60_000);
});
