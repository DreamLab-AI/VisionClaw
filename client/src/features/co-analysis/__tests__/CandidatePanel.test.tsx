/**
 * The Questions panel against a stand-in for the candidate routes: who sees it, that nothing hidden
 * is shown before a verdict, and what each answer of the server leads to (ADR-2281, ADR-2282).
 */
import React from 'react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act, cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';

vi.mock('../../../services/nostrAuthService', async () => ({ nostrAuth: (await import('./testAuth')).nostrAuth }));

import { initializeAuthInterceptor } from '../../../services/api/authInterceptor';
import { unifiedApiClient } from '../../../services/api/UnifiedApiClient';
import {
  CANDIDATE_CONFLICT_WORDING, CANDIDATE_COUNTER_WORDING, CANDIDATE_MISSING_WORDING, CANDIDATE_REFUSAL_WORDING,
  CANDIDATE_ROOM_WORDING, CANDIDATE_SYNTHETIC_LABEL, CANDIDATE_VERDICT_WORDING,
} from '../../../types/generated/candidates';
import { clientDebugState } from '../../../utils/clientDebugState';
import { updateAllLoggers } from '../../../utils/loggerConfig';
import { useControlCenterUI } from '../../control-center/state/useControlCenterUI';
import { DEFAULT_ROOM, roomFrame, setRoomSocket, useRoomStore } from '../../room-presence/roomStore';
import { CandidatePanel } from '../CandidatePanel';
import { useCandidateStore } from '../candidateStore';
import { useMarkStore } from '../markStore';
import { ROOM_FETCHES } from '../roomQuestions';
import { DIM, ERASED, EXPERIMENT, GONE, NOT_AVAILABLE_YET, TOO_OFTEN } from '../wording';
import { ADA, BEN, blind, CANARY, FakeServer, idOf, SCORE, verdictOf } from './fakeServer';
import { signIn } from './testAuth';

let server: FakeServer;
const logs = ['log', 'info', 'warn', 'error', 'debug'] as const;

initializeAuthInterceptor(unifiedApiClient);

beforeEach(() => {
  server = new FakeServer();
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

const button = (name: string | RegExp) => screen.getByRole('button', { name });
const press = (name: string | RegExp) => fireEvent.click(button(name));
const settle = () => act(async () => { await new Promise((r) => setTimeout(r, 0)); });
const page = () => document.body.textContent ?? '';
const askOf = (n: number) => `“heats” is not recorded between Kettle ${n} and Teapot ${n}. Should it be?`;

/** Signed in as Ada, with the list open. */
async function openList() {
  signIn(ADA);
  render(<CandidatePanel />);
  fireEvent.click(await screen.findByRole('button', { name: 'Questions' }));
  return screen.getByRole('region', { name: 'Questions' });
}

async function openQuestion(n = 1) {
  await openList();
  press(new RegExp(`Kettle ${n} `));
  await screen.findByRole('heading', { name: askOf(n) });
}

async function judge(verdict: string) {
  press(verdict);
  press('Give this verdict');
  await screen.findByRole('region', { name: 'How it was found' });
}

describe('where the feature is not there', () => {
  it('draws nothing after a 404, asks once, and writes nothing to the console', async () => {
    server.off = true;
    const spies = logs.map((name) => vi.spyOn(console, name).mockImplementation(() => {}));
    signIn(ADA);
    const { container } = render(<CandidatePanel />);
    await waitFor(() => expect(server.asked()).toHaveLength(1));
    await settle();
    // The same sign-in told of again is no reason to ask again.
    act(() => signIn(ADA));
    await settle();
    expect(server.asked()).toEqual(['GET /api/candidates']);
    expect(container.innerHTML).toBe('');
    for (const spy of spies) expect(spy).not.toHaveBeenCalled();
  });

  it.each([
    ['401', () => new Response('Authentication required', { status: 401 })],
    ['403', () => new Response('Insufficient permissions for this operation', { status: 403 })],
  ])('takes a %s to the first question for the same: draws nothing and asks once', async (_status, answer) => {
    server.instead = answer;
    signIn(ADA);
    const { container } = render(<CandidatePanel />);
    await waitFor(() => expect(server.asked()).toHaveLength(1));
    await settle();
    expect(useCandidateStore.getState().feature).toBe('absent');
    act(() => signIn(ADA));
    await settle();
    expect(server.asked()).toHaveLength(1);
    expect(container.innerHTML).toBe('');
  });

  it('is no error in the log of somebody who has switched logging on', async () => {
    server.off = true;
    const spies = logs.map((name) => vi.spyOn(console, name).mockImplementation(() => {}));
    clientDebugState.set('consoleLogging', true);
    updateAllLoggers();
    try {
      signIn(ADA);
      render(<CandidatePanel />);
      await waitFor(() => expect(server.asked()).toHaveLength(1));
      await settle();
    } finally {
      clientDebugState.set('consoleLogging', false);
      updateAllLoggers();
    }
    const said = spies.flatMap((spy) => spy.mock.calls).map((call) => call.join(' '));
    expect(said.filter((line) => /failed|error|404/i.test(line))).toEqual([]);
  });

  it('asks nothing while nobody is signed in, and asks again for another person', async () => {
    server.off = true;
    const { container } = render(<CandidatePanel />);
    await settle();
    expect(server.asked()).toEqual([]);
    act(() => signIn(ADA));
    await settle();
    act(() => signIn(BEN));
    await settle();
    expect(server.asked()).toHaveLength(2);
    expect(container.innerHTML).toBe('');
  });

  it('draws nothing and does not repeat itself when the server cannot be reached', async () => {
    const lost = vi.fn(async () => { throw new TypeError('no connection'); });
    vi.stubGlobal('fetch', lost);
    signIn(ADA);
    const { container } = render(<CandidatePanel />);
    await settle();
    expect(lost).toHaveBeenCalledTimes(1);
    expect(container.innerHTML).toBe('');
  });

  it('goes away when a later answer is a 404', async () => {
    await openQuestion();
    server.off = true;
    press('Read again');
    await waitFor(() => expect(screen.queryByRole('button', { name: 'Questions' })).toBeNull());
    expect(useCandidateStore.getState().items).toEqual([]);
    expect(useControlCenterUI.getState().cornerPanel.left).toBeNull();
  });
});

describe('the list', () => {
  it('says that it is an experiment, and labels only what is made up', async () => {
    server.questions = [blind(1), blind(2, { synthetic: true })];
    const panel = await openList();
    expect(within(panel).getByText(EXPERIMENT)).toBeInTheDocument();
    expect(button(/Kettle 1 /)).not.toHaveTextContent(CANDIDATE_SYNTHETIC_LABEL);
    expect(button(/Kettle 2 /)).toHaveTextContent(CANDIDATE_SYNTHETIC_LABEL);
    press(/Kettle 2 /);
    await screen.findByRole('heading', { name: askOf(2) });
    expect(screen.getByText(CANDIDATE_SYNTHETIC_LABEL)).toBeInTheDocument();
  });

  it('is read page by page in the order of the server, and gives no number', async () => {
    server.questions = [5, 3, 4, 1, 2].map((n) => blind(n));
    server.pageSize = 2;
    const panel = await openList();
    const shown = () => within(screen.getByRole('list', { name: 'Questions' })).getAllByRole('button')
      .map((b) => Number(/Kettle (\d)/.exec(b.textContent ?? '')![1]));
    expect(shown()).toEqual([5, 3]);
    press('More questions');
    await waitFor(() => expect(shown()).toEqual([5, 3, 4, 1]));
    press('More questions');
    await waitFor(() => expect(shown()).toEqual([5, 3, 4, 1, 2]));
    expect(screen.queryByRole('button', { name: 'More questions' })).toBeNull();
    expect(server.asked()).toEqual([
      'GET /api/candidates', `GET /api/candidates?after=${idOf(3)}`, `GET /api/candidates?after=${idOf(1)}`,
    ]);
    expect(panel.textContent?.replace(/(Kettle|Teapot) \d/g, '')).not.toMatch(/\d/);
  });

  it('puts words in the place of a question of an unknown kind', async () => {
    server.questions = [blind(1), blind(2, { question: { kind: 'shared-structure', pages: [] } as never })];
    await openList();
    const entries = within(screen.getByRole('list', { name: 'Questions' })).getAllByRole('listitem');
    expect(entries).toHaveLength(2);
    expect(entries[1]).toHaveTextContent('cannot show');
  });

  it('gives the focus back to the question that was open', async () => {
    await openQuestion(2);
    expect(screen.getByRole('heading', { name: askOf(2) })).toHaveFocus();
    press('All questions');
    expect(button(/Kettle 2 /)).toHaveFocus();
  });
});

describe('before the verdict', () => {
  const leak = {
    findings: [{ method: { name: CANARY, version: CANARY }, generation: CANARY, finding: { score: SCORE, simplest: { status: 'not-checked' }, comparison: null, novelty: null } }],
    verdicts: [verdictOf(BEN, 'wrong', { generation: CANARY })],
    verdictRemoved: true,
    method: CANARY,
    score: SCORE,
    note: CANARY,
  };

  it('shows the question and its evidence in the words of the server', async () => {
    await openQuestion();
    for (const text of [
      'The kettle fills the teapot.',
      'This page has changed since the run, so the passage is not shown.',
      CANDIDATE_COUNTER_WORDING['one-source'].replace('{pages}', 'Kettle 1, Teapot 1'),
      CANDIDATE_MISSING_WORDING['no-outside-source'],
      'Kettle 1 “part-of” Teapot 1',
    ]) expect(screen.getByText(text)).toBeInTheDocument();
    expect(within(screen.getByRole('region', { name: 'Passages against' })).queryByText(/fills/)).toBeNull();
    for (const words of Object.values(CANDIDATE_VERDICT_WORDING)) expect(button(words)).toBeEnabled();
  });

  it('neither shows nor keeps what a wrong reply has too much', async () => {
    server.leak = leak;
    await openQuestion();
    const everything = page() + document.body.innerHTML + JSON.stringify(useCandidateStore.getState());
    expect(everything).not.toContain(CANARY);
    expect(everything).not.toContain(String(SCORE));
    expect(everything).not.toContain(BEN);
    expect(screen.queryByRole('region', { name: 'How it was found' })).toBeNull();
    expect(screen.queryByRole('region', { name: 'Verdicts' })).toBeNull();
    expect(page()).not.toContain('removed');
  });

  it('asks for the one question that was opened, and for nothing else', async () => {
    await openQuestion(2);
    await settle();
    expect(server.asked()).toEqual(['GET /api/candidates', `GET /api/candidates/${idOf(2)}`]);
  });
});

describe('the first verdict', () => {
  it('is asked about once more, sent signed with its basis, and opens what was hidden', async () => {
    server.others.set(idOf(1), [verdictOf(BEN, 'wrong')]);
    server.removed = true;
    await openQuestion();
    press('Cannot tell');
    const confirm = screen.getByRole('group', { name: 'Confirm your first verdict' });
    expect(confirm).toHaveFocus();
    expect(server.asked('POST')).toEqual([]);
    press('Not yet');
    expect(button('Cannot tell')).toHaveFocus();
    expect(page()).not.toContain(CANARY);

    await judge('Cannot tell');
    const sent = server.calls.find((c) => c.method === 'POST')!;
    expect(JSON.parse(sent.body as string)).toEqual({ verdict: 'cannot-tell', basis: 'basis-of-1' });
    expect(sent.signed).toBe(`Nostr a1:POST:${sent.body}`);
    const found = screen.getByRole('region', { name: 'How it was found' });
    expect(found).toHaveTextContent(`${CANARY}-method 1`);
    expect(found).toHaveTextContent(String(SCORE));
    expect(found).toHaveTextContent('No simpler method finds it.');
    expect(found).toHaveTextContent('Supported but not confirmed');
    const verdicts = screen.getByRole('region', { name: 'Verdicts' });
    expect(within(verdicts).getAllByRole('listitem').map((li) => li.textContent)).toEqual([
      expect.stringMatching(/^npub1.*: WrongFirst verdict/), expect.stringMatching(/^You: Cannot tellFirst verdict/),
    ]);
    expect(verdicts).toHaveTextContent('A verdict was removed at its author’s request.');
  });

  it('names the shared room it is given in', async () => {
    useRoomStore.setState({ status: 'in', room: 'urn:visionclaw:room:sha256-12-0123456789ab' });
    await openQuestion();
    expect(page()).toContain('recorded as given in a room');
    await judge('Wrong');
    const sent = server.calls.find((c) => c.method === 'POST')!;
    expect(JSON.parse(sent.body as string).room).toBe('urn:visionclaw:room:sha256-12-0123456789ab');
  });

  it('is asked for again, never sent again, when the evidence has changed', async () => {
    server.leak = { method: CANARY };
    await openQuestion();
    server.questions[0] = blind(1, {
      basis: 'newer', passagesFor: [{ reference: { page: 'kettle-1' }, state: { status: 'shown', text: 'The kettle is empty.' } }],
    });
    press('Wrong');
    press('Give this verdict');
    expect(await screen.findByText(CANDIDATE_CONFLICT_WORDING['basis-changed'])).toBeInTheDocument();
    expect(screen.getByRole('heading', { name: askOf(1) })).toHaveFocus();
    expect(screen.getByText('The kettle is empty.')).toBeInTheDocument();
    expect(screen.queryByText('The kettle fills the teapot.')).toBeNull();
    expect(screen.queryByRole('group', { name: 'Confirm your first verdict' })).toBeNull();
    await settle();
    expect(server.asked('POST')).toHaveLength(1);
    expect(page()).not.toContain(CANARY);

    server.leak = {};
    await judge('Wrong');
    const sent = server.calls.filter((c) => c.method === 'POST').map((c) => JSON.parse(c.body as string).basis);
    expect(sent).toEqual(['basis-of-1', 'newer']);
  });

  it('given before in another window: says so and shows the stored one', async () => {
    await openQuestion();
    server.verdicts.set(idOf(1), [verdictOf(ADA, 'already-known')]);
    await judge('Wrong');
    expect(screen.getByText(CANDIDATE_CONFLICT_WORDING['already-given'])).toBeInTheDocument();
    expect(screen.getByRole('region', { name: 'Verdicts' })).toHaveTextContent('You: Already known');
    expect(server.asked('POST')).toHaveLength(1);
  });

  it('is not claimed to be stored when the connection was lost', async () => {
    await openQuestion();
    vi.stubGlobal('fetch', vi.fn(async () => { throw new TypeError('gone'); }));
    press('Wrong');
    press('Give this verdict');
    expect(await screen.findByRole('alert')).toHaveTextContent('not known whether your verdict was stored');
    expect(fetch).toHaveBeenCalledTimes(1);
  });

  it('shows a refusal in the words of the server', async () => {
    await openQuestion();
    vi.stubGlobal('fetch', vi.fn(async () => Response.json({ error: 'not-in-room' }, { status: 403 })));
    press('Wrong');
    press('Give this verdict');
    expect(await screen.findByText(CANDIDATE_REFUSAL_WORDING['not-in-room'])).toBeInTheDocument();
  });
});

describe('after the first verdict', () => {
  it('a revision takes one press and stands beside the first', async () => {
    await openQuestion();
    await judge('Wrong');
    press('Already known');
    await waitFor(() => expect(screen.getByRole('region', { name: 'Verdicts' })).toHaveTextContent(/Already knownRevision/));
    expect(screen.getByRole('region', { name: 'Verdicts' })).toHaveTextContent(/WrongFirst verdict/);
    expect(JSON.parse(server.calls.filter((c) => c.method === 'POST')[1].body as string))
      .toEqual({ verdict: 'already-known', basis: 'basis-of-1', revision: true });
  });

  it('a revision on changed evidence stays a revision', async () => {
    await openQuestion();
    await judge('Wrong');
    server.questions[0] = blind(1, { basis: 'newer' });
    press('Already known');
    await screen.findByText(CANDIDATE_CONFLICT_WORDING['basis-changed']);
    expect(page()).not.toContain(CANARY);
    press('Already known');
    await screen.findByRole('region', { name: 'How it was found' });
    expect(JSON.parse(server.calls.filter((c) => c.method === 'POST')[2].body as string))
      .toEqual({ verdict: 'already-known', basis: 'newer', revision: true });
  });

  it('nothing to revise, because it was erased elsewhere: hides again what a verdict had opened', async () => {
    await openQuestion();
    await judge('Wrong');
    server.verdicts.clear();
    press('Already known');
    expect(await screen.findByText(CANDIDATE_CONFLICT_WORDING['nothing-to-revise'])).toBeInTheDocument();
    expect(page()).not.toContain(CANARY);
    expect(button('Wrong')).toHaveAttribute('aria-pressed', 'false');
  });

  it('offers a draft only while the latest verdict is "worth pursuing", and says that nothing was written', async () => {
    const copied = vi.fn(async (_text: string) => {});
    vi.stubGlobal('navigator', Object.assign(Object.create(navigator), { clipboard: { writeText: copied } }));
    await openQuestion();
    expect(screen.queryByRole('button', { name: 'Draft a proposal' })).toBeNull();
    await judge('Wrong');
    expect(screen.queryByRole('button', { name: 'Draft a proposal' })).toBeNull();
    press('Worth pursuing');
    fireEvent.click(await screen.findByRole('button', { name: 'Draft a proposal' }));
    const draft = await screen.findByRole('region', { name: 'Draft proposal' });
    expect(within(draft).getByText(/Nothing has been written/).parentElement).toHaveFocus();
    expect(draft).toHaveTextContent('Nothing has been written to the graph');
    expect(draft).toHaveTextContent('0123456789abcdef0123456789abcdef');
    press('Copy the draft');
    await screen.findByText('Copied.');
    expect(copied.mock.lastCall![0]).toContain('Page: kettle-1');
    press('Wrong');
    await waitFor(() => expect(screen.queryByRole('region', { name: 'Draft proposal' })).toBeNull());
    await waitFor(() => expect(button('Wrong')).toBeEnabled());
    expect(screen.queryByRole('button', { name: 'Draft a proposal' })).toBeNull();
  });

  it('erases one’s own verdicts after a second question, and the question is blind again', async () => {
    await openQuestion();
    await judge('Wrong');
    press('All questions');
    press('Erase my verdicts…');
    expect(screen.getByRole('group', { name: 'Confirm erasing your verdicts' })).toHaveFocus();
    press('Keep them');
    expect(button('Erase my verdicts…')).toHaveFocus();
    expect(server.asked('DELETE')).toEqual([]);
    press('Erase my verdicts…');
    press('Erase them');
    expect(await screen.findByText(ERASED)).toBeInTheDocument();
    expect(server.asked('DELETE')).toEqual(['DELETE /api/candidates/verdicts/mine']);
    expect(JSON.stringify(useCandidateStore.getState())).not.toContain(CANARY);
    press(/Kettle 1 /);
    await screen.findByRole('heading', { name: askOf(1) });
    expect(page()).not.toContain(CANARY);
  });
});

describe('answers that are none', () => {
  it('says "not available yet" after a 503, and asks again only by hand', async () => {
    server.notYet = true;
    await openList();
    expect(screen.getByRole('alert')).toHaveTextContent(`${NOT_AVAILABLE_YET} ${CANDIDATE_REFUSAL_WORDING.unavailable}`);
    await settle();
    expect(server.asked()).toHaveLength(1);
    server.notYet = false;
    press('Try again');
    expect(await screen.findByRole('button', { name: /Kettle 1 / })).toBeInTheDocument();
    expect(screen.queryByRole('alert')).toBeNull();
  });

  it('goes away when a verdict is refused as on an unknown path, because the role went', async () => {
    await openQuestion();
    server.instead = () => new Response('Insufficient permissions for this operation', { status: 403 });
    press(CANDIDATE_VERDICT_WORDING.wrong);
    press('Give this verdict');
    await waitFor(() => expect(screen.queryByRole('button', { name: 'Questions' })).toBeNull());
    expect(useCandidateStore.getState().feature).toBe('absent');
  });

  it('says so when it was asked too often', async () => {
    await openList();
    server.instead = () => new Response('Rate limit exceeded', { status: 429 });
    press(/Kettle 1 /);
    expect(await screen.findByText(new RegExp(TOO_OFTEN))).toBeInTheDocument();
    server.instead = null;
    press('Try again');
    await screen.findByRole('heading', { name: askOf(1) });
  });

  it('goes back to the list when a question is gone', async () => {
    await openList();
    server.questions.shift();
    press(/Kettle 1 /);
    expect(await screen.findByText(GONE)).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /Kettle 1 / })).toBeNull();
  });
});

describe('an answer that comes too late', () => {
  it('is not shown in the place of the question opened since', async () => {
    await openList();
    server.hold();
    press(/Kettle 1 /);
    await settle();
    const letFirstGo = server.release;
    press('All questions');
    server.hold();
    press(/Kettle 2 /);
    await settle();
    letFirstGo();
    await settle();
    expect(useCandidateStore.getState().open).toMatchObject({ id: idOf(2), record: null });
    server.release();
    expect(await screen.findByRole('heading', { name: askOf(2) })).toBeInTheDocument();
  });
});

describe('another person, or nobody', () => {
  it('signing out empties everything, the mark in the graph too', async () => {
    await openQuestion();
    await judge('Worth pursuing');
    expect(useMarkStore.getState().question?.pages).toEqual(['kettle-1', 'teapot-1']);
    expect(useMarkStore.getState().question?.paths).toEqual(blind(1).paths);
    act(() => signIn(null));
    expect(document.body.textContent).toBe('');
    expect(useCandidateStore.getState()).toMatchObject({ person: null, feature: 'unknown', items: [], open: null });
    expect(useMarkStore.getState().question).toBeNull();
  });

  it('an answer that was on its way is not shown to the next person', async () => {
    await openQuestion();
    server.hold();
    press('Wrong');
    press('Give this verdict');
    await settle();
    act(() => signIn(BEN));
    server.release();
    await settle();
    expect(useCandidateStore.getState()).toMatchObject({ person: BEN, open: null });
    expect(JSON.stringify(useCandidateStore.getState())).not.toContain(CANARY);
  });
});

describe('loading a run', () => {
  it('is offered to an administrator only, and sends the file as it is', async () => {
    await openList();
    await settle();
    expect(screen.queryByLabelText(/Load a run/)).toBeNull();
    cleanup();
    server.role = 'admin';
    await openList();
    const bundle = '{"digest": "x",  "content": "y"}';
    fireEvent.change(await screen.findByLabelText(/Load a run/), {
      target: { files: [Object.assign(new File([bundle], 'run.json'), { text: async () => bundle })] },
    });
    press('Load the bundle');
    expect(await screen.findByText('The run has been loaded.')).toBeInTheDocument();
    expect(server.calls.find((c) => c.path === '/api/candidates/runs')).toMatchObject({ body: bundle, signed: `Nostr a1:POST:${bundle}` });
  });
});

describe('in a shared room', () => {
  const SHOW = CANDIDATE_ROOM_WORDING.show;
  const STOP = CANDIDATE_ROOM_WORDING.stop;
  const BENS_DID = `did:nostr:${BEN}`;
  let sent: Array<[string, unknown]>;
  const states = () => sent.filter(([type]) => type === 'roomState').map(([, data]) => data);
  const enter = () => act(() => {
    sent = [];
    setRoomSocket({ isOpen: () => true, send: (type, data) => { sent.push([type, data]); } });
    useRoomStore.getState().join(DEFAULT_ROOM, 'Ada');
    roomFrame({ type: 'roomJoined', data: { room: DEFAULT_ROOM } });
    sent = [];
  });
  /** What the room says of Ben at his desk. */
  const benShows = (candidate?: string) => act(() => roomFrame({
    type: 'roomParticipants',
    data: { participants: [{ did: BENS_DID, name: 'Ben', surface: 'desk', ...(candidate && { candidate }) }] },
  }));
  const fetched = (n: number) => server.asked().filter((call) => call === `GET /api/candidates/${idOf(n)}`);

  it('offers to show the open question only there, and tells the room only when asked to', async () => {
    await openQuestion();
    expect(screen.queryByRole('button', { name: SHOW })).toBeNull();
    enter();
    expect(states()).toEqual([]);
    press(SHOW);
    expect(states()).toEqual([{ selected: null, held: [], candidate: idOf(1) }]);
    expect(page()).toContain(CANDIDATE_ROOM_WORDING.shown);
    press(STOP);
    expect(states().slice(1)).toEqual([{ selected: null, held: [] }]);
  });

  it('a verdict sends nothing to the room and takes nothing back', async () => {
    await openQuestion();
    enter();
    press(SHOW);
    sent = [];
    await judge('Wrong');
    expect(sent).toEqual([]);
    expect(button(STOP)).toBeTruthy();
    expect(JSON.stringify(useRoomStore.getState())).not.toContain(CANARY);
  });

  it('closing the question, or the panel, takes it back', async () => {
    await openQuestion();
    enter();
    press(SHOW);
    press(/All questions/);
    expect(states().at(-1)).toEqual({ selected: null, held: [] });
    press(/Kettle 2 /);
    await screen.findByRole('heading', { name: askOf(2) });
    expect(button(SHOW)).toBeTruthy();
    press(SHOW);
    press('Questions');
    expect(states().at(-1)).toEqual({ selected: null, held: [] });
  });

  it('shows whose question is open, what it asks and its mark, and opens it', async () => {
    await openList();
    enter();
    benShows(idOf(2));
    await screen.findByText('Ben has a question open in the room.');
    const shown = screen.getByRole('list', { name: 'Open in the room' });
    expect(shown.textContent).toContain(askOf(2));
    expect(screen.getByTestId('questions-in-room')).toBeTruthy();
    expect(useMarkStore.getState().inRoom?.pages).toEqual(['kettle-2', 'teapot-2']);
    expect(useMarkStore.getState().inRoom?.paths).toEqual(blind(2).paths);
    // Each time he says more of himself is no reason to ask again.
    benShows(idOf(2));
    await settle();
    expect(fetched(2)).toHaveLength(1);
    fireEvent.click(within(shown).getByRole('button', { name: CANDIDATE_ROOM_WORDING['open-theirs'] }));
    await screen.findByRole('heading', { name: askOf(2) });
    expect(page()).toContain('Ben has this question open too.');
    expect(states()).toEqual([]);
    benShows();
    expect(page()).not.toContain('Ben has');
    expect(useMarkStore.getState().inRoom).toBeNull();
  });

  it('keeps nothing that a verdict opened, though its reader has judged the question', async () => {
    await openQuestion(2);
    await judge('Wrong');
    press(/All questions/);
    enter();
    benShows(idOf(2));
    await screen.findByText('Ben has a question open in the room.');
    expect(page()).not.toContain(CANARY);
    expect(page()).not.toContain('Wrong');
  });

  it('shows nothing at all of one that the server does not give this person', async () => {
    await openList();
    enter();
    benShows(idOf(9));
    await waitFor(() => expect(fetched(9)).toHaveLength(1));
    await settle();
    expect(page()).not.toContain('Ben');
    expect(screen.queryByTestId('questions-in-room')).toBeNull();
    expect(useMarkStore.getState().inRoom).toBeNull();
  });

  it('asks for nothing where the feature is not there', async () => {
    server.off = true;
    signIn(ADA);
    const { container } = render(<CandidatePanel />);
    await waitFor(() => expect(server.asked()).toHaveLength(1));
    enter();
    benShows(idOf(2));
    await act(async () => { await new Promise((r) => setTimeout(r, 600)); });
    expect(server.asked()).toHaveLength(1);
    expect(container.innerHTML).toBe('');
  });

  it('asks only for the one that stays, when somebody opens and closes many', async () => {
    await openList();
    enter();
    for (let n = 3; n < 40; n++) benShows(idOf(n));
    benShows(idOf(2));
    await screen.findByText('Ben has a question open in the room.');
    const others = server.asked().filter((call) => /candidates\/urn/.test(call));
    expect(others).toEqual([`GET /api/candidates/${idOf(2)}`]);
  });

  describe('whose people change what they show all the time', () => {
    /** People of these tests only: what the room has used up is counted for each. */
    const reader = (n: number) => n.toString(16).padStart(64, 'c');
    const pass = (ms: number) => act(() => vi.advanceTimersByTimeAsync(ms));
    const listed = async (n: number) => {
      vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout', 'Date', 'performance'] });
      signIn(reader(n));
      render(<CandidatePanel />);
      await pass(0);
      fireEvent.click(button('Questions'));
      enter();
    };
    /** What the panel says the room shows. The list of all questions is beside it, so not the whole page. */
    const shownHere = () => screen.queryByRole('list', { name: 'Open in the room' })?.textContent ?? '';
    const ofRoom = () => server.asked().filter((call) => /candidates\/urn/.test(call));
    afterEach(() => { vi.useRealTimers(); });

    it('asks once for each of two that take turns', async () => {
      await listed(1);
      // The review of pull request 228: 420 ms each and 180 ms of nothing were 98 requests a minute.
      for (let turn = 0; turn < 100; turn++) {
        benShows(idOf(1 + (turn % 2)));
        await pass(420);
        benShows();
        await pass(180);
      }
      expect(ofRoom()).toEqual([1, 2].map((n) => `GET /api/candidates/${idOf(n)}`));
      benShows(idOf(1));
      expect(shownHere()).toContain(askOf(1));
      // Later it is another matter: a page of it may have changed since.
      benShows();
      await pass(60_000);
      benShows(idOf(1));
      expect(shownHere()).not.toContain(askOf(1));
      await pass(420);
      expect(shownHere()).toContain(askOf(1));
      expect(ofRoom()).toHaveLength(3);
    });

    it('does not keep for ever an answer that came after the question was taken back', async () => {
      await listed(3);
      const { fetch } = server;
      const slow: typeof fetch = async (...call) => {
        await new Promise((r) => setTimeout(r, 500));
        return fetch(...call);
      };
      vi.stubGlobal('fetch', vi.fn(slow));
      benShows(idOf(1));
      await pass(420);
      benShows();
      await pass(1_000);
      expect(ofRoom()).toHaveLength(1);
      // Kept for a while, as any other.
      benShows(idOf(1));
      expect(shownHere()).toContain(askOf(1));
      benShows();
      await pass(500);
      benShows(idOf(2));
      await pass(420);
      benShows();
      await pass(1_000);
      expect(ofRoom()).toHaveLength(2);
      // Nothing was shown since, so nothing but its own time tells how old this answer is.
      await pass(60_000);
      benShows(idOf(2));
      expect(shownHere()).not.toContain(askOf(2));
      await pass(1_000);
      expect(shownHere()).toContain(askOf(2));
      expect(ofRoom()).toHaveLength(3);
    });

    it('asks for so many a minute and no more, says so of the next, and never stands in the way of its reader', async () => {
      server.questions = Array.from({ length: ROOM_FETCHES + 5 }, (_, n) => blind(n + 1));
      await listed(2);
      const last = ROOM_FETCHES + 1;
      for (let n = 1; n <= last; n++) {
        benShows(idOf(n));
        await pass(420);
      }
      expect(ofRoom()).toHaveLength(ROOM_FETCHES);
      const shown = screen.getByRole('list', { name: 'Open in the room' });
      expect(shown.textContent).toContain('Ben has a question open in the room.');
      expect(shown.textContent).toContain(CANDIDATE_ROOM_WORDING.unread);
      expect(shown.textContent).not.toContain(askOf(last));
      fireEvent.click(within(shown).getByRole('button', { name: CANDIDATE_ROOM_WORDING['open-theirs'] }));
      await pass(0);
      expect(screen.getByRole('heading', { name: askOf(last) })).toBeTruthy();
      press(/All questions/);
      expect(ofRoom()).toHaveLength(ROOM_FETCHES + 1);
      // The one that stays is read by itself when the minute is over.
      await pass(60_000);
      expect(screen.getByRole('list', { name: 'Open in the room' }).textContent).toContain(askOf(last));
      expect(ofRoom()).toHaveLength(ROOM_FETCHES + 2);
    });
  });
});

describe('the switch for the dimmed graph', () => {
  const dims = () => (screen.getByRole('checkbox', { name: DIM }) as HTMLInputElement).checked;
  afterEach(() => localStorage.clear());

  it('is on until somebody turns it off, and is remembered for them alone', async () => {
    const [cleo, dan] = ['d4'.repeat(32), 'e5'.repeat(32)];
    localStorage.setItem(`visionclaw.co-analysis.dim.${dan}`, 'off');
    signIn(cleo);
    render(<CandidatePanel />);
    const open = async () => {
      // Whoever signs in finds the panel closed.
      fireEvent.click(await screen.findByRole('button', { name: 'Questions', expanded: false }));
      fireEvent.click(await screen.findByRole('button', { name: /Kettle 1 / }));
      await screen.findByRole('heading', { name: askOf(1) });
    };
    await open();
    expect(dims()).toBe(true);
    fireEvent.click(screen.getByRole('checkbox', { name: DIM }));
    expect(dims()).toBe(false);
    expect(localStorage.getItem(`visionclaw.co-analysis.dim.${cleo}`)).toBe('off');
    act(() => signIn(ADA));
    await open();
    expect(dims()).toBe(true);
    act(() => signIn(dan));
    await open();
    expect(dims()).toBe(false);
  });

  it('is off for a system that asks for less transparency or more contrast, unless they turn it on', async () => {
    vi.stubGlobal('matchMedia', (query: string) => ({ matches: /reduced-transparency|contrast/.test(query) }));
    await openQuestion();
    expect(dims()).toBe(false);
    fireEvent.click(screen.getByRole('checkbox', { name: DIM }));
    expect(dims()).toBe(true);
  });
});
