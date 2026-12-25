/**
 * The order to start a new agent. It outlives the form that gives it: while one is out, or its agent is at work,
 * a form that is opened again shows it and gives no second one. Beyond a reload it is kept for this tab, with an
 * id by which the server knows it again.
 */
import { create } from 'zustand';
import { createLogger } from '../../utils/loggerConfig';
import { unifiedApiClient } from '../../services/api/UnifiedApiClient';
import { nostrAuth } from '../../services/nostrAuthService';
import { onSessionEnd, sessionEpoch } from '../../services/session';
import { STARTING_TAKES_EDITOR, certainlyNot, statusOf } from './agentOrders';

const logger = createLogger('startOrder');

/** The kind of agent that `/bots/submit-task` starts for the form. */
export const NEW_AGENT_TYPE = 'researcher';
const POLL_MS = 2_000;
const POLL_FOR_MS = 300_000;
const NOT_KNOWN = 'It is not known whether a new agent was started. Look at the list of agents before you start another one.';

/** Shorter than the server remembers an order (`REMEMBERED_FOR` in src/actors/task_orders.rs). */
const REPEAT_FOR_MS = 600_000;
const NOT_KNOWN_YET = 'It is not known whether a new agent was started. Look at the list of agents, or start again with the same text: within ten minutes that asks for the same agent and not for a second one.';

/** An order that was sent, and what came of it so far. */
interface Kept {
  id: string;
  text: string;
  at: number;
  /** Whose it is: a sign-in can end without a sign-out. */
  by: string;
  taskId?: string;
}

const KEY = 'visionclaw.startOrder';
/** Also here, for a browser that keeps nothing. */
let kept: Kept | null = null;
const me = (): string => nostrAuth.getCurrentUser()?.pubkey ?? '';

function keep(order: Kept | null): void {
  kept = order;
  try {
    if (order) sessionStorage.setItem(KEY, JSON.stringify(order));
    else sessionStorage.removeItem(KEY);
  } catch { /* then a reload forgets it */ }
}

function recall(): Kept | null {
  let order = kept;
  try { order ??= JSON.parse(sessionStorage.getItem(KEY) ?? 'null') as Kept | null; } catch { /* nothing is kept */ }
  if (!order || order.by !== me()) return null;
  const age = Date.now() - order.at;
  return age >= 0 && age < (order.taskId ? POLL_FOR_MS : REPEAT_FOR_MS) ? order : null;
}

/** For the next person at this tab. */
export const forgetStart = (): void => keep(null);

/** Not `crypto.randomUUID`: a page without TLS has none. */
const newId = (): string => Array.from(crypto.getRandomValues(new Uint8Array(16)), (b) => b.toString(16).padStart(2, '0')).join('');

export interface StartOrder {
  /** What the new agent is to do. Kept until it is certain that one has it. */
  text: string;
  phase: 'idle' | 'starting' | 'running' | 'completed' | 'unknown' | 'error';
  id?: string;
  message?: string;
}

const NONE: StartOrder = { text: '', phase: 'idle' };
export const useStartOrder = create<StartOrder>(() => NONE);
// A stay also ends when the person arrives after a reload, so what the tab keeps goes at sign-out (app/endSession.ts).
onSessionEnd(() => { kept = null; useStartOrder.setState(NONE, true); });

export const setStartText = (text: string): void => useStartOrder.setState({ text });
const put = (order: Omit<StartOrder, 'text'>, text = useStartOrder.getState().text): StartOrder => {
  const next = { ...order, text };
  useStartOrder.setState(next, true);
  return next;
};

/** Ask after the new agent until it ends, the person leaves, or nobody can say any more. */
function follow(id: string, since = Date.now()): void {
  const epoch = sessionEpoch();
  const until = since + POLL_FOR_MS;
  const poll = setInterval(async () => {
    if (epoch !== sessionEpoch()) { clearInterval(poll); return; }
    const lost = () => {
      clearInterval(poll);
      keep(null);
      put({ phase: 'idle', id, message: 'No more news of the new agent here. The list of agents says whether it is still at work.' }, '');
    };
    if (Date.now() > until) { lost(); return; }
    let status: unknown;
    try {
      status = (await unifiedApiClient.get(`/bots/task-status/${id}`)).data.status;
    } catch (error) {
      logger.error('Failed to poll task status:', error);
      if (epoch === sessionEpoch()) lost();
      return;
    }
    // Somebody else's by now, or an earlier question has had its answer.
    if (epoch !== sessionEpoch() || useStartOrder.getState().phase !== 'running') return;
    if (status === 'completed') {
      clearInterval(poll);
      keep(null);
      const done = put({ phase: 'completed', id, message: 'The new agent has finished.' });
      setTimeout(() => { if (useStartOrder.getState() === done) put({ phase: 'idle' }, ''); }, 3_000);
    } else if (status === 'failed' || status === 'error' || status === 'stopped') {
      clearInterval(poll);
      keep(null);
      put({ phase: 'error', id, message: status === 'stopped' ? 'The new agent was stopped.' : 'The new agent failed.' });
    }
  }, POLL_MS);
}

/**
 * Why no agent can be named: there is none, or nobody knows. `repeated`: the order was sent before, so that this
 * request was refused says nothing of the first one.
 */
function failed(error: { status?: number; data?: unknown }, repeated: boolean): void {
  const status = statusOf(error);
  const why = status === 403 ? ` ${STARTING_TAKES_EDITOR}` : status === 401 ? ' You are not signed in.' : '';
  const word = (error.data ?? {}) as { started?: unknown; success?: unknown };
  if (word.started === false || (!repeated && certainlyNot(error, 'started'))) {
    keep(null);
    put({ phase: 'error', message: `No new agent was started.${why}` });
  } else if (word.success === false && !(status && status < 500)) {
    // The server's own word on this order, which it would only repeat.
    keep(null);
    put({ phase: 'unknown', message: NOT_KNOWN });
  } else {
    put({ phase: 'unknown', message: `${NOT_KNOWN_YET}${why}` });
  }
}

/** Show what this tab knows of an order from before a reload. Nothing is sent: that takes the person. */
export function resumeStart(): void {
  if (useStartOrder.getState() !== NONE) return;
  const order = recall();
  if (!order) return;
  if (order.taskId) running(order.taskId, order.text, order.at);
  else put({ phase: 'unknown', message: NOT_KNOWN_YET }, order.text);
}

function running(id: string, text: string, since?: number): void {
  put({ phase: 'running', id, message: `A new ${NEW_AGENT_TYPE} has started on this task.` }, text);
  follow(id, since);
}

export async function orderStart(): Promise<void> {
  const { text, phase } = useStartOrder.getState();
  if (!text.trim() || phase === 'starting' || phase === 'running' || phase === 'completed') return;
  const epoch = sessionEpoch();
  const before = recall();
  const repeated = !!before && before.text.trim() === text.trim();
  const order: Kept = repeated ? before : { id: newId(), text, at: Date.now(), by: me() };
  keep(order);
  put({ phase: 'starting', message: 'Starting a new agent…' });
  try {
    const response = (await unifiedApiClient.post('/bots/submit-task', { task: text, agentType: NEW_AGENT_TYPE, orderId: order.id })).data;
    if (epoch !== sessionEpoch()) return;
    if (!response?.taskId) {
      failed({ data: response }, repeated);
      return;
    }
    keep({ ...order, at: Date.now(), taskId: response.taskId });
    running(response.taskId, text);
  } catch (error) {
    logger.error('Failed to start an agent:', error);
    if (epoch === sessionEpoch()) failed((error ?? {}) as { status?: number; data?: unknown }, repeated);
  }
}
