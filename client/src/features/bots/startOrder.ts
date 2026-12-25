/**
 * The order to start a new agent. It outlives the form that gives it: while one is out, or its agent is at work,
 * a form that is opened again shows it and gives no second one.
 */
import { create } from 'zustand';
import { createLogger } from '../../utils/loggerConfig';
import { unifiedApiClient } from '../../services/api/UnifiedApiClient';
import { onSessionEnd, sessionEpoch } from '../../services/session';
import { STARTING_TAKES_EDITOR, certainlyNot, statusOf } from './agentOrders';

const logger = createLogger('startOrder');

/** The kind of agent that `/bots/submit-task` starts for the form. */
export const NEW_AGENT_TYPE = 'researcher';
const POLL_MS = 2_000;
const POLL_FOR_MS = 300_000;
const NOT_KNOWN = 'It is not known whether a new agent was started. Look at the list of agents before you start another one.';

export interface StartOrder {
  /** What the new agent is to do. Kept until it is certain that one has it. */
  text: string;
  phase: 'idle' | 'starting' | 'running' | 'completed' | 'unknown' | 'error';
  id?: string;
  message?: string;
}

const NONE: StartOrder = { text: '', phase: 'idle' };
export const useStartOrder = create<StartOrder>(() => NONE);
onSessionEnd(() => useStartOrder.setState(NONE, true));

export const setStartText = (text: string): void => useStartOrder.setState({ text });
const put = (order: Omit<StartOrder, 'text'>, text = useStartOrder.getState().text): StartOrder => {
  const next = { ...order, text };
  useStartOrder.setState(next, true);
  return next;
};

/** Ask after the new agent until it ends, the person leaves, or nobody can say any more. */
function follow(id: string): void {
  const epoch = sessionEpoch();
  const until = Date.now() + POLL_FOR_MS;
  const poll = setInterval(async () => {
    if (epoch !== sessionEpoch()) { clearInterval(poll); return; }
    const lost = () => {
      clearInterval(poll);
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
      const done = put({ phase: 'completed', id, message: 'The new agent has finished.' });
      setTimeout(() => { if (useStartOrder.getState() === done) put({ phase: 'idle' }, ''); }, 3_000);
    } else if (status === 'failed' || status === 'error' || status === 'stopped') {
      clearInterval(poll);
      put({ phase: 'error', id, message: status === 'stopped' ? 'The new agent was stopped.' : 'The new agent failed.' });
    }
  }, POLL_MS);
}

/** Why no agent can be named: there is none, or nobody knows. */
function failed(error: { status?: number; data?: unknown }): void {
  if (!certainlyNot(error, 'started')) { put({ phase: 'unknown', message: NOT_KNOWN }); return; }
  const status = statusOf(error);
  const why = status === 403 ? ` ${STARTING_TAKES_EDITOR}` : status === 401 ? ' You are not signed in.' : '';
  put({ phase: 'error', message: `No new agent was started.${why}` });
}

export async function orderStart(): Promise<void> {
  const { text, phase } = useStartOrder.getState();
  if (!text.trim() || phase === 'starting' || phase === 'running' || phase === 'completed') return;
  const epoch = sessionEpoch();
  put({ phase: 'starting', message: 'Starting a new agent…' });
  try {
    const response = (await unifiedApiClient.post('/bots/submit-task', { task: text, agentType: NEW_AGENT_TYPE })).data;
    if (epoch !== sessionEpoch()) return;
    if (!response?.taskId) {
      failed({ data: response });
      return;
    }
    put({ phase: 'running', id: response.taskId, message: `A new ${NEW_AGENT_TYPE} has started on this task.` });
    follow(response.taskId);
  } catch (error) {
    logger.error('Failed to start an agent:', error);
    if (epoch === sessionEpoch()) failed((error ?? {}) as { status?: number; data?: unknown });
  }
}
