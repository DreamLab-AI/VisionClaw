/**
 * The orders to stop an agent, by its id. They outlive the panel that gives them: while one is out, or has been
 * carried out, there must be no second one, whatever agent is looked at meanwhile.
 */
import { create } from 'zustand';
import { createLogger } from '../../utils/loggerConfig';
import { unifiedApiClient } from '../../services/api/UnifiedApiClient';
import { onSessionEnd, sessionEpoch } from '../../services/session';
import { agentState, isFinishedState } from './agentState';
import { STOPPING_TAKES_EDITOR, certainlyNot, statusOf } from './agentOrders';
import type { BotsAgent } from './types/BotsTypes';

const logger = createLogger('stopOrders');

/** How long the roster may take to show that an agent has stopped. It is read every few seconds. */
export const TOLD_FOR_MS = 60_000;

export interface StopOrder {
  /**
   * `asking`: no answer yet. `told`: carried out, the roster does not show it yet. `open`: may be given again,
   * for the reason in `message`. `closed`: there is nothing to stop from here.
   */
  phase: 'asking' | 'told' | 'open' | 'closed';
  tone: 'busy' | 'good' | 'unsure' | 'bad';
  message: string;
  /** An order may have arrived, so the task may have ended by it. */
  mayHaveStopped: boolean;
}

export const useStopOrders = create<Record<string, StopOrder>>(() => ({}));
const orderFor = (id: string): StopOrder | undefined => useStopOrders.getState()[id];
const put = (id: string, order: StopOrder) => useStopOrders.setState({ [id]: order });
onSessionEnd(() => useStopOrders.setState({}, true));

/** The server found no running task by this id. */
const hasNoTask = (status: number | undefined, body: unknown): boolean => {
  const b = (body ?? {}) as Record<string, unknown>;
  return status === 422 || b.resolution === 'unresolved' || b.interruptible === false;
};

/** What an answer other than "stopped" means, whether it came as a body or as an error. */
function refusal(name: string, before: boolean, error: { status?: number; data?: unknown }): StopOrder {
  const status = statusOf(error);
  const resolution = (error.data as { resolution?: unknown } | null | undefined)?.resolution;
  const unknownId = hasNoTask(status, error.data);
  // The list is in the memory of the service that starts the agents, and they can outlive it. So this is no
  // proof that the agent has stopped, and may be asked again.
  if (resolution === 'not_listed' || (unknownId && before)) {
    return {
      phase: 'open', tone: 'unsure', mayHaveStopped: before,
      message: `${name} is no longer on the task list. It may still be running. You can ask again.`,
    };
  }
  if (unknownId) {
    return {
      phase: 'closed', tone: 'unsure', mayHaveStopped: before,
      message: 'It was not started through the task list, so it cannot be stopped from here.',
    };
  }
  if (resolution === 'still_running') {
    return {
      phase: 'open', tone: 'bad', mayHaveStopped: before,
      message: `${name} could not be stopped. It is still at work.`,
    };
  }
  if (resolution === 'ended') {
    return {
      phase: 'closed', tone: 'unsure', mayHaveStopped: before,
      message: `${name} is not at work any more, so there is nothing left to stop.`,
    };
  }
  if (!certainlyNot(error, 'stopped')) {
    return {
      phase: 'open', tone: 'unsure', mayHaveStopped: true,
      message: `It is not known whether ${name} was stopped. The list of agents says whether it is still at work.`,
    };
  }
  const why = status === 403 ? ` ${STOPPING_TAKES_EDITOR}`
    : status === 401 ? ' You are not signed in.'
    : status === 409 ? ' More than one task was made for it, so none was chosen.' : '';
  return { phase: 'open', tone: 'bad', mayHaveStopped: before, message: `${name} was not stopped.${why}` };
}

/**
 * Stops this agent and nobody else: the server looks the id up among the running tasks (as a task's id, or as
 * the swarm agent it was made for) and ends that task's process. It cannot be resumed.
 */
export async function orderStop(id: string, name: string): Promise<void> {
  const last = orderFor(id);
  if (last && last.phase !== 'open') return;
  const before = last?.mayHaveStopped ?? false;
  const epoch = sessionEpoch();
  put(id, { phase: 'asking', tone: 'busy', message: `Stopping ${name}…`, mayHaveStopped: before });
  let answer: StopOrder;
  try {
    // `taskId` is another name of the same field: with both, the server refuses the request.
    const { data } = await unifiedApiClient.post('/bots/interrupt', { agentId: id });
    answer = data?.success
      ? { phase: 'told', tone: 'good', message: `${name} was told to stop.`, mayHaveStopped: true }
      : refusal(name, before, { data });
  } catch (error) {
    logger.error('Failed to stop agent:', error);
    answer = refusal(name, before, (error ?? {}) as { status?: number; data?: unknown });
  }
  // Somebody else's by now.
  if (epoch !== sessionEpoch()) return;
  put(id, answer);
  if (answer.phase !== 'told') return;
  setTimeout(() => {
    if (orderFor(id) !== answer) return;
    put(id, { ...answer, phase: 'open', tone: 'unsure', message: `${name} was told to stop a minute ago and is still listed as at work.` });
  }, TOLD_FOR_MS);
}

/** Forget the orders whose agent has left the roster or finished. One still out is kept for its answer. */
export function settleStopOrders(agents: BotsAgent[]): void {
  const orders = useStopOrders.getState();
  const atWork = new Set(agents.filter((a) => !isFinishedState(agentState(undefined, a))).map((a) => a.id));
  const kept = Object.entries(orders).filter(([id, order]) => order.phase === 'asking' || atWork.has(id));
  if (kept.length < Object.keys(orders).length) useStopOrders.setState(Object.fromEntries(kept), true);
}
