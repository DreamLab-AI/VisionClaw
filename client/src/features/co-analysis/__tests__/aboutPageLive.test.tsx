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
import { MORE_QUESTIONS } from '../wording';
import { connectTo, withKey } from './liveServer';

interface Told {
  origin: string;
  /** Secret key, in hex. */
  person: string;
  page: string;
  narrowed: boolean;
  /** Whether they read the list to its end first. */
  readsOn: boolean;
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
    /** What the person did, each with the requests that went out before they did the next thing. */
    const did: Array<{ press: string; sent: unknown[] }> = [];
    connectTo(live.origin, (...request) => { did[did.length - 1].sent.push(request); });
    const store = () => useCandidateStore.getState();
    const count = () => did.reduce((n, { sent }) => n + sent.length, 0);
    /** Nothing was sent for a while, and no answer is waited for. */
    const quiet = async () => {
      for (let still = 0, had = count(); still < 5;) {
        await act(async () => { await new Promise((done) => setTimeout(done, 100)); });
        still = count() === had && !store().busy && !store().open?.busy ? still + 1 : 0;
        had = count();
      }
    };
    const step = async (press: string, action: () => unknown) => {
      did.push({ press, sent: [] });
      await action();
      await quiet();
    };
    let container!: HTMLElement;
    await step('sign in', async () => {
      // As the app starts: the panel hears of nobody before that.
      await nostrAuth.initialize();
      await withKey(live.person);
      ({ container } = render(<CandidatePanel />));
      await waitFor(() => expect(store().feature).toBe(live.lists ? 'present' : 'absent'), { timeout: 10_000 });
    });
    const select = () => step('select the page', () => act(() => {
      window.dispatchEvent(new CustomEvent('visionclaw:node-selected', {
        detail: { nodeId: '1', metadataId: live.page, metadata: {} },
      }));
    }));
    let offer: string | null = null;
    let shown: string[] = [];
    let opened: string | null = null;
    if (live.lists) {
      await step('open the panel', () => fireEvent.click(screen.getByRole('button', { name: 'Questions' })));
      await select();
      const about = () => screen.getByRole('button', { name: /^About this page/ });
      if (live.narrowed) await step('narrow the list', () => fireEvent.click(about()));
      for (let more; live.readsOn && (more = screen.queryByRole('button', { name: MORE_QUESTIONS }));) {
        const had = store().items.length;
        await step('more questions', () => fireEvent.click(more!));
        expect(store().items.length).toBeGreaterThan(had);
      }
      offer = about().textContent;
      const entries = () => within(screen.getByRole('list', { name: 'Questions' })).getAllByRole('button');
      shown = entries().map((entry) => entry.textContent ?? '');
      // The first question about the page, found by eye if the list has all.
      const { item } = store().items.find((entry) => entry.item?.question.pages.includes(live.page))!;
      const title = item!.pages.find(({ page }) => page === live.page)!.title;
      await step('open a question', () => fireEvent.click(entries().find((entry) => entry.textContent?.includes(title))!));
      expect(store().open?.record?.view).toBe('blind');
      opened = store().open!.id;
    } else {
      await select();
      await step('narrow the list', () => act(() => store().showAbout(live.narrowed)));
    }
    writeFileSync(live.seen, JSON.stringify({
      did, offer, shown, opened, html: live.lists ? null : container.innerHTML, items: store().items.length,
    }));
  }, 60_000);
});
