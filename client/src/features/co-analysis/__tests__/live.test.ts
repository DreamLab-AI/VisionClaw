/**
 * The desktop client's own API layer, readers, store and sign-in against a running server: nothing of
 * the client is replaced, and each request is signed with a real key.
 *
 * It runs only from scripts/co-analysis-acceptance.sh, which starts the server, loads the questions and
 * writes the file that `CO_ANALYSIS_LIVE` names. The tests build on one another, in this order.
 */
import { readFileSync } from 'node:fs';
import { afterAll, beforeAll, describe, expect, it, vi } from 'vitest';
import { finalizeEvent, getPublicKey, type EventTemplate } from 'nostr-tools/pure';
import { initializeAuthInterceptor } from '../../../services/api/authInterceptor';
import { unifiedApiClient } from '../../../services/api/UnifiedApiClient';
import { nostrAuth } from '../../../services/nostrAuthService';
import * as api from '../candidateApi';
import { useCandidateStore } from '../candidateStore';

interface Told {
  origin: string;
  /** Secret keys, in hex. */
  editor: string;
  second: string;
  admin: string;
  viewer: string;
  /** A question that nobody has judged. */
  question: string;
  /** One whose evidence is another one after `nextRun` is loaded. */
  changing: string;
  nextRun: string;
  unknown: string;
  total: number;
  blindKeys: string[];
}

// jsdom has a `Uint8Array` of its own, and the signing library refuses the one that its `TextEncoder`
// gives. In a browser there is one. `Buffer` is built on the one of Node.
vi.stubGlobal('Uint8Array', Object.getPrototypeOf(Buffer));

const file = process.env.CO_ANALYSIS_LIVE;
const told: Told | null = file ? (JSON.parse(readFileSync(file, 'utf8')) as Told) : null;
const bytes = (hex: string): Uint8Array => Uint8Array.from(hex.match(/../g) ?? [], (pair) => parseInt(pair, 16));
const store = () => useCandidateStore.getState();

/** Sign in with a key typed in, so that each request is signed with it. */
async function withKey(hex: string): Promise<string> {
  await nostrAuth.logout();
  const secret = bytes(hex);
  const pubkey = getPublicKey(secret);
  await nostrAuth.loginWithKey(pubkey, secret);
  return pubkey;
}

/** Sign in with a signing extension: one signature of the person, then those of a session key. */
async function withExtension(hex: string): Promise<string> {
  await nostrAuth.logout();
  const secret = bytes(hex);
  const pubkey = getPublicKey(secret);
  window.nostr = {
    getPublicKey: async () => pubkey,
    signEvent: async (event: EventTemplate) => finalizeEvent(event, secret),
  } as unknown as typeof window.nostr;
  await nostrAuth.login();
  return pubkey;
}

async function blindOf(id: string) {
  const answer = await api.fetchCandidate(id);
  if (!answer.ok) throw new Error(JSON.stringify(answer.why));
  return answer.value;
}

describe.skipIf(!told)('the desktop client against a running server', () => {
  const live = told as Told;

  beforeAll(() => {
    // The page is at the server's address, as in a browser, and its addresses are read from there.
    (globalThis as unknown as { jsdom: { reconfigure(to: { url: string }): void } }).jsdom.reconfigure({ url: live.origin });
    const send = globalThis.fetch;
    vi.stubGlobal('fetch', (to: string, how?: RequestInit) => {
      // jsdom's signal is not one that the fetch of Node takes.
      const { signal: _, ...rest } = how ?? {};
      return send(new URL(to, window.location.href), rest);
    });
    initializeAuthInterceptor(unifiedApiClient);
  });
  afterAll(async () => {
    await nostrAuth.logout();
    vi.unstubAllGlobals();
  });

  it('signs in with an extension and a session key, and reads the whole list', async () => {
    const pubkey = await withExtension(live.editor);
    expect(nostrAuth.hasSessionKey()).toBe(true);
    await store().signedInAs(pubkey);
    expect(store()).toMatchObject({ feature: 'present', trouble: null });
    while (store().more) {
      const had = store().items.length;
      await store().readMore();
      expect(store().items.length).toBeGreaterThan(had);
    }
    expect(store().items).toHaveLength(live.total);
    expect(store().items.every((entry) => entry.item?.synthetic)).toBe(true);
  });

  it('reads a question blind, and every field of it', async () => {
    const record = await blindOf(live.question);
    expect(record.view).toBe('blind');
    expect(Object.keys(record).sort()).toEqual([...live.blindKeys].sort());
    expect(record.passagesFor[0].state.status).toBe('shown');
    const raw = await unifiedApiClient.get(`/candidates/${live.question}`);
    expect(raw.data).toEqual(record);
  });

  it('gives a verdict and shows what was hidden', async () => {
    await store().openQuestion(live.question);
    await store().giveVerdict('worth-pursuing');
    const { open } = store();
    expect(open).toMatchObject({ judged: true, trouble: null });
    if (open?.record?.view !== 'revealed') throw new Error('not revealed');
    expect(open.record.findings[0].method.name).toBe('KW');
    expect(open.record.verdicts).toMatchObject([{ own: true, verdict: 'worth-pursuing', revision: false }]);
    const raw = await unifiedApiClient.get(`/candidates/${live.question}`);
    expect(raw.data).toEqual(open.record);
    await store().draftProposal();
    expect(store().open?.draft?.reference).toMatch(/^[0-9a-f]{32}$/);
  });

  it('understands that a verdict was given already', async () => {
    const { basis } = await blindOf(live.question);
    const again = await api.sendVerdict(live.question, { verdict: 'wrong', basis });
    expect(again).toEqual({ ok: false, conflict: 'already-given' });
  });

  it('is blind for a second person, signed in with their key, until their own verdict', async () => {
    const pubkey = await withKey(live.second);
    await store().signedInAs(pubkey);
    await store().openQuestion(live.question);
    expect(store().open?.record?.view).toBe('blind');
    // The order is by the second in which a person first judged.
    await new Promise((resolve) => setTimeout(resolve, 1100));
    await store().giveVerdict('cannot-tell');
    const record = store().open?.record;
    if (record?.view !== 'revealed') throw new Error('not revealed');
    expect(record.verdicts.map((v) => [v.own, v.verdict])).toEqual([[false, 'worth-pursuing'], [true, 'cannot-tell']]);
  });

  it('shows the new evidence when a run was loaded meanwhile', async () => {
    const editor = await withKey(live.editor);
    await store().signedInAs(editor);
    await store().openQuestion(live.changing);
    const old = store().open?.record?.basis;
    expect(store().open?.record?.view).toBe('blind');
    // Somebody else, elsewhere: this client's store does not hear of it.
    const { open } = store();
    await withKey(live.admin);
    expect(await api.sendRun(readFileSync(live.nextRun, 'utf8'))).toEqual({ ok: true, value: true });
    await withKey(live.editor);
    useCandidateStore.setState({ open });
    await store().giveVerdict('wrong');
    const now = store().open;
    expect(now).toMatchObject({ judged: false, busy: false, trouble: null, record: { view: 'blind' } });
    expect(now?.record?.basis).not.toBe(old);
    expect(now?.notice).toBeTruthy();
    await store().giveVerdict('wrong');
    expect(store().open?.record?.view).toBe('revealed');
  });

  it('takes the 404 for what it is', async () => {
    expect(await api.fetchCandidate(live.unknown)).toEqual({ ok: false, why: { kind: 'not-found' } });
    const viewer = await withKey(live.viewer);
    await store().signedInAs(viewer);
    expect(store()).toMatchObject({ feature: 'absent', items: [], trouble: null });
  });

  it('erases the verdicts of the person signed in', async () => {
    const pubkey = await withKey(live.editor);
    await store().signedInAs(pubkey);
    await store().eraseMine();
    expect(store().trouble).toBeNull();
    expect((await blindOf(live.question)).view).toBe('blind');
  });
});
