/**
 * The questions about the page selected in the graph (ADR-2282, point 9), and what must not follow from
 * it: another order, another request, a word to the room, or a sign to somebody without the role.
 */
import React from 'react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act, cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';

vi.mock('../../../services/nostrAuthService', async () => ({ nostrAuth: (await import('./testAuth')).nostrAuth }));

import shared from '../../../../../tests/candidate-replies.json';
import fixture from '../../../../../tests/questions-about-page.json';
import { initializeAuthInterceptor } from '../../../services/api/authInterceptor';
import { unifiedApiClient } from '../../../services/api/UnifiedApiClient';
import { CANDIDATE_ROOM_WORDING } from '../../../types/generated/candidates';
import { useControlCenterUI } from '../../control-center/state/useControlCenterUI';
import { DEFAULT_ROOM, roomFrame, setRoomSocket, useRoomStore } from '../../room-presence/roomStore';
import { questionsAbout } from '../aboutPage';
import { CandidatePanel } from '../CandidatePanel';
import { useCandidateStore } from '../candidateStore';
import { useMarkStore } from '../markStore';
import { readList } from '../readReply';
import { aboutText, ALL_QUESTIONS, askedText, BACK_TO_ABOUT, GONE, MORE_QUESTIONS, NONE_ABOUT, NONE_ABOUT_SO_FAR, titlesOf } from '../wording';
import { ADA, BEN, blind, CANARY, FakeServer, idOf, SCORE, verdictOf } from './fakeServer';
import { signIn } from './testAuth';

let server: FakeServer;
initializeAuthInterceptor(unifiedApiClient);

/** What the graph says when a node is chosen (`useGraphSelection.ts`). */
const tell = (type: 'selected' | 'updated', detail: object | null) =>
  act(() => { window.dispatchEvent(new CustomEvent(`visionclaw:node-${type}`, { detail })); });
const choose = (page: string | null) =>
  tell('selected', page === null ? null : { nodeId: `node of ${page}`, metadataId: page, metadata: {} });

beforeEach(() => {
  server = new FakeServer();
  // Question 3 and 5 share the page `kettle-1` with question 1.
  const with1 = (n: number) => blind(n, {
    question: { ...blind(n).question, pages: ['kettle-1', `teapot-${n}`] },
    pages: [{ page: 'kettle-1', title: 'Kettle 1' }, { page: `teapot-${n}`, title: `Teapot ${n}` }],
  });
  server.questions = [with1(5), blind(4), with1(3), blind(2), blind(1)];
  vi.stubGlobal('fetch', vi.fn(server.fetch));
  signIn(null);
});
afterEach(() => {
  cleanup();
  useControlCenterUI.setState({ cornerPanel: { left: null, right: null } });
  act(() => { useRoomStore.getState().leave(); useRoomStore.setState({ status: 'out' }); });
  setRoomSocket(null);
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

const settle = () => act(async () => { await new Promise((r) => setTimeout(r, 0)); });
const button = (name: string | RegExp) => screen.getByRole('button', { name });
const press = (name: string | RegExp) => fireEvent.click(button(name));
const about = () => screen.queryByRole('button', { name: /^About this page/ });
/** The second page of each question in the list, by number: no two have the same. */
const shown = () => {
  const list = screen.queryByRole('list', { name: 'Questions' });
  return list ? within(list).getAllByRole('button').map((b) => Number(/Teapot (\d+)/.exec(b.textContent ?? '')![1])) : [];
};

async function openList() {
  signIn(ADA);
  render(<CandidatePanel />);
  fireEvent.click(await screen.findByRole('button', { name: 'Questions' }));
}

describe('the fixture that the headset reads too', () => {
  const numbers = (items: readonly { id: string }[]) => items.map(({ id }) => parseInt(id.slice(-12), 16));
  const read = readList(shared.list[0])!.items;

  it.each(fixture.names)('knows which questions name “$page”', ({ page, questions }) => {
    expect(numbers(questionsAbout(read, page))).toEqual(questions);
  });

  it('has the words of this panel', () => {
    const { all, about: whole, aboutSoFar, more, none, noneSoFar } = fixture.words;
    expect([ALL_QUESTIONS, MORE_QUESTIONS, NONE_ABOUT, NONE_ABOUT_SO_FAR]).toEqual([all, more, none, noneSoFar]);
    expect([aboutText(7, false), aboutText(7, true)]).toEqual([whole, aboutSoFar].map((words) => words.replace('{n}', '7')));
  });

  it.each(fixture.walks)('is walked through in the panel: $what', async ({ more, steps }) => {
    let items = shared.list[0].items;
    vi.stubGlobal('fetch', vi.fn(async (to: string) =>
      (/candidates$/.test(String(to)) ? Response.json({ items, more }) : new Response(null, { status: 404 }))));
    await openList();
    const list = () => screen.queryByRole('list', { name: 'Questions' });
    const words = new Map(read.map(({ id, item }) => [numbers([{ id }])[0], item && askedText(item.wording, item.question, titlesOf(item.pages))]));
    expect(new Set(words.values()).size).toBe(read.length);
    for (const step of steps as Array<{ do: { select?: string | null; about?: boolean; erased?: number }; shown: number[]; offer: string | null; none?: string }>) {
      const what = JSON.stringify(step.do);
      if (step.do.select !== undefined) choose(step.do.select);
      if (step.do.about !== undefined) {
        // Where there is no button there is no way to ask for it, and asking changes nothing.
        if (about()) press(step.do.about ? /^About this page/ : ALL_QUESTIONS);
        else act(() => useCandidateStore.getState().showAbout(step.do.about as boolean));
      }
      if (step.do.erased !== undefined) {
        items = items.filter(({ id }) => parseInt(id.slice(-12), 16) !== step.do.erased);
        press('Read the list again');
        await settle();
      }
      const asked = list() ? within(list()!).getAllByRole('button').map((b) => b.firstChild?.textContent) : [];
      expect(asked, what).toEqual(step.shown.map((n) => words.get(n)));
      expect(about()?.textContent ?? null, what).toBe(step.offer);
      if (step.none) expect(screen.getByText(step.none)).toHaveAttribute('role', 'status');
    }
  });
});

describe('the questions about the selected page', () => {
  it('are offered with their number only once a page is selected, and shown at a press', async () => {
    await openList();
    expect(about()).toBeNull();
    expect(screen.queryByRole('group', { name: 'Which questions' })).toBeNull();
    choose('kettle-1');
    expect(shown()).toEqual([5, 4, 3, 2, 1]);
    const which = screen.getByRole('group', { name: 'Which questions' });
    expect(within(which).getAllByRole('button').map((b) => [b.textContent, b.getAttribute('aria-pressed')]))
      .toEqual([['All questions', 'true'], ['About this page (3)', 'false']]);
    press(/^About this page/);
    expect(shown()).toEqual([5, 3, 1]);
    expect(within(which).getAllByRole('button').map((b) => b.getAttribute('aria-pressed'))).toEqual(['false', 'true']);
    press(ALL_QUESTIONS);
    expect(shown()).toEqual([5, 4, 3, 2, 1]);
  });

  it('stay in the order of the server, whatever else a wrong reply says of them', async () => {
    const answer = server.fetch;
    vi.stubGlobal('fetch', vi.fn(async (...call: Parameters<typeof answer>) => {
      const reply = await answer(...call);
      const { items, ...rest } = await reply.json();
      // A score that rises from the first to the last, and a method for some.
      return Response.json({ ...rest, items: items.map((item: object, i: number) => ({ ...item, score: SCORE + i, method: CANARY, verdicts: i })) });
    }));
    await openList();
    choose('kettle-1');
    press(/^About this page/);
    expect(shown()).toEqual([5, 3, 1]);
    expect(document.body.innerHTML + JSON.stringify(useCandidateStore.getState())).not.toContain(CANARY);
    expect(document.body.textContent).not.toContain(String(SCORE));
  });

  it('follow the selection, and are all of them again when it is let go', async () => {
    await openList();
    choose('kettle-1');
    press(/^About this page/);
    choose('teapot-4');
    expect([shown(), about()?.textContent]).toEqual([[4], 'About this page (1)']);
    // The same page under another number in a new graph, and hidden by a filter for a while.
    tell('updated', { nodeId: '77', previousNodeId: 'node of teapot-4', metadataId: 'teapot-4' });
    tell('updated', { nodeId: '77', notShown: true, metadata: {} });
    expect(shown()).toEqual([4]);
    // Fresh detail for a node that is not the chosen one.
    tell('updated', { nodeId: '78', metadataId: 'kettle-1' });
    expect(shown()).toEqual([4]);
    choose(null);
    expect([shown(), about()]).toEqual([[5, 4, 3, 2, 1], null]);
    // The next page does not begin with a list that the person did not ask for.
    choose('kettle-1');
    expect(shown()).toEqual([5, 4, 3, 2, 1]);
  });

  it('are not offered for an agent or a node that is no page', async () => {
    await openList();
    choose('kettle-1');
    press(/^About this page/);
    // Even one that says the name of a page.
    tell('selected', { nodeId: '9', metadataId: 'kettle-1', metadata: { node_type: 'agent' } });
    expect([shown(), about()]).toEqual([[5, 4, 3, 2, 1], null]);
    tell('selected', { nodeId: '10', metadata: {} });
    expect(about()).toBeNull();
  });

  it('are said to be none in so many words, and that is no fault', async () => {
    await openList();
    choose('no-such-page');
    press('About this page (0)');
    expect(screen.getByText(NONE_ABOUT)).toHaveAttribute('role', 'status');
    expect([shown(), screen.queryByRole('alert')]).toEqual([[], null]);
    expect(document.body.textContent).not.toContain('There are no questions to show.');
  });

  it('are counted as far as the list was read, and reading on asks what it always asks', async () => {
    server.pageSize = 2;
    await openList();
    choose('kettle-1');
    press('About this page (1 so far)');
    expect(shown()).toEqual([5]);
    press('More questions');
    await waitFor(() => expect(shown()).toEqual([5, 3]));
    await waitFor(() => expect(button(/Teapot 3\b/)).toHaveFocus());
    // Of the next ones none is about this page: the choice of questions gets the focus.
    choose('teapot-4');
    press('More questions');
    await waitFor(() => expect(about()?.textContent).toBe('About this page (1)'));
    await waitFor(() => expect(about()).toHaveFocus());
    expect(server.asked()).toEqual([
      'GET /api/candidates', `GET /api/candidates?after=${idOf(4)}`, `GET /api/candidates?after=${idOf(2)}`,
    ]);
  });

  it('send nothing by being chosen, counted or shown', async () => {
    await openList();
    // `LoadRun` asks for the person's role once the panel is open, whatever is selected.
    await waitFor(() => expect(server.calls.map((c) => c.path)).toContain('/api/admin/rbac/whoami'));
    await settle();
    const before = server.calls.length;
    for (const page of ['kettle-1', 'teapot-4', 'no-such-page', null, 'kettle-1']) choose(page);
    press(/^About this page/);
    press(ALL_QUESTIONS);
    press(/^About this page/);
    await settle();
    expect(server.calls).toHaveLength(before);
    expect(Object.keys(localStorage).filter((key) => /about|page/i.test(key))).toEqual([]);
  });

  it('are opened, marked and judged as from the whole list, blind until the verdict', async () => {
    server.others.set(idOf(3), [verdictOf(BEN, 'wrong')]);
    server.leak = { method: CANARY, score: SCORE };
    const visit = async (narrowed: boolean) => {
      server.calls = [];
      server.verdicts.clear();
      await openList();
      choose('kettle-1');
      if (narrowed) press(/^About this page/);
      press(/Teapot 3\b/);
      await screen.findByRole('heading', { name: /Teapot 3\b/ });
      const seen = [document.body.innerHTML.replace(narrowed ? BACK_TO_ABOUT : ALL_QUESTIONS, 'back').replace(/_r_\w+_/g, 'id'), useMarkStore.getState().question];
      expect(document.body.innerHTML).not.toContain(CANARY);
      press('Wrong');
      press('Give this verdict');
      await screen.findByRole('region', { name: 'How it was found' });
      // `LoadRun` asks for the role each time somebody signs in, whichever list there is.
      const sent = server.calls.filter((c) => c.path.startsWith('/api/candidates')).map(({ method, path, body }) => ({ method, path, body }));
      press(narrowed ? BACK_TO_ABOUT : ALL_QUESTIONS);
      expect(shown()).toEqual(narrowed ? [5, 3, 1] : [5, 4, 3, 2, 1]);
      expect(button(/Teapot 3\b/)).toHaveFocus();
      cleanup();
      signIn(null);
      useControlCenterUI.setState({ cornerPanel: { left: null, right: null } });
      return { seen, sent };
    };
    const whole = await visit(false);
    expect(await visit(true)).toEqual(whole);
    expect(whole.sent.map((c) => c.method)).toEqual(['GET', 'GET', 'POST']);
  });

  it('keep an open question open when another page is selected, and the list is about that one after it', async () => {
    await openList();
    choose('kettle-1');
    press(/^About this page/);
    press(/Teapot 3\b/);
    await screen.findByRole('heading', { name: /Teapot 3\b/ });
    choose('teapot-4');
    expect(screen.getByRole('heading', { name: /Teapot 3\b/ })).toBeInTheDocument();
    press(BACK_TO_ABOUT);
    expect(shown()).toEqual([4]);
    expect(about()).toHaveFocus();
  });

  it('lose those of a page that is deleted, as the whole list does', async () => {
    await openList();
    choose('kettle-1');
    press(/^About this page/);
    // The sync has erased what names the page `teapot-3`. The graph may not have heard of it yet.
    server.questions = server.questions.filter((q) => q.id !== idOf(3));
    press(/Teapot 3\b/);
    await screen.findByText(GONE);
    expect([shown(), about()?.textContent]).toEqual([[5, 1], 'About this page (2)']);
    // And now the selected page itself goes, with all its questions.
    server.questions = server.questions.filter((q) => !q.question.pages.includes('kettle-1'));
    press('Read the list again');
    await waitFor(() => expect(about()?.textContent).toBe('About this page (0)'));
    expect(screen.getByText(NONE_ABOUT)).toBeInTheDocument();
    choose(null);
    expect(shown()).toEqual([4, 2]);
    expect(document.body.textContent).not.toMatch(/Kettle 1\b/);
  });

  it('are forgotten when somebody else signs in', async () => {
    await openList();
    choose('kettle-1');
    press(/^About this page/);
    act(() => signIn(BEN));
    await settle();
    expect(useCandidateStore.getState()).toMatchObject({ person: BEN, about: false });
  });
});

describe('somebody who may not list questions', () => {
  it.each([
    ['404', () => new Response(null, { status: 404 })],
    ['403', () => new Response('Insufficient permissions for this operation', { status: 403 })],
  ])('sees and causes the same whether or not the selected page has questions (%s)', async (_status, answer) => {
    server.instead = answer;
    const visit = async (page: string | null) => {
      server.calls = [];
      const says = vi.spyOn(console, 'log');
      signIn(ADA);
      const { container } = render(<CandidatePanel />);
      await waitFor(() => expect(server.asked()).toHaveLength(1));
      await settle();
      const draws = vi.fn();
      const stop = new MutationObserver(draws);
      stop.observe(document.body, { subtree: true, childList: true, attributes: true, characterData: true });
      if (page) choose(page);
      act(() => useCandidateStore.getState().showAbout(true));
      await settle();
      stop.disconnect();
      const { items, feature, notice, trouble } = useCandidateStore.getState();
      const seen = { html: container.innerHTML, drawn: draws.mock.calls.length, sent: server.asked(), said: says.mock.calls, items, feature, notice, trouble };
      cleanup();
      signIn(null);
      says.mockRestore();
      return seen;
    };
    const without = await visit(null);
    expect(without).toEqual({ html: '', drawn: 0, sent: ['GET /api/candidates'], said: [], items: [], feature: 'absent', notice: null, trouble: null });
    expect(await visit('kettle-1')).toEqual(without);
    expect(await visit('no-such-page')).toEqual(without);
  });
});

describe('in a shared room', () => {
  it('nobody is told that the list is narrowed, and a question of it is shown as any other', async () => {
    const sent: unknown[] = [];
    await openList();
    act(() => {
      setRoomSocket({ isOpen: () => true, send: (type, data) => { sent.push([type, data]); } });
      useRoomStore.getState().join(DEFAULT_ROOM, 'Ada');
      roomFrame({ type: 'roomJoined', data: { room: DEFAULT_ROOM } });
    });
    const visit = async (narrowed: boolean) => {
      sent.length = 0;
      choose('kettle-1');
      if (narrowed) press(/^About this page/);
      expect(sent).toEqual([]);
      press(/Teapot 3\b/);
      await screen.findByRole('heading', { name: /Teapot 3\b/ });
      press(CANDIDATE_ROOM_WORDING.show);
      // Another page in the graph while the question is shown does not take it back.
      choose('teapot-4');
      press(narrowed ? BACK_TO_ABOUT : ALL_QUESTIONS);
      choose(null);
      return [...sent];
    };
    const whole = await visit(false);
    expect(whole).toEqual([
      ['roomState', { selected: null, held: [], candidate: idOf(3) }], ['roomState', { selected: null, held: [] }],
    ]);
    expect(await visit(true)).toEqual(whole);
  });
});
