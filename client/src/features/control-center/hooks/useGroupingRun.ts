/**
 * The one grouping run (POST /analytics/clustering/run) and its outcome.
 *
 * The route answers as soon as the task is queued, so its reply says nothing about
 * the result. The run is followed by task id through /analytics/clustering/status
 * until the server reports completed or failed. The state is module-wide: closing
 * the settings panel does not lose a run, and the button and the Ask box agree.
 */
import { create } from 'zustand';
import { sessionEpoch } from '../../../services/session';
import { serverReason, unifiedApiClient } from '../../../services/api/UnifiedApiClient';

export type GroupingPhase = 'idle' | 'running' | 'completed' | 'failed';

export interface GroupingRun {
  phase: GroupingPhase;
  method: string | null;
  taskId: string | null;
  /** One plain sentence about the run, or null before the first. */
  message: string | null;
}

export interface GroupingOutcome {
  ok: boolean;
  message: string;
}

export const useGroupingRun = create<GroupingRun>(() => ({ phase: 'idle', method: null, taskId: null, message: null }));

const POLL_MS = 1000;
/** Longer than any run seen. Past it we stop asking and say so. */
const GIVE_UP_MS = 5 * 60_000;
const MAX_POLL_ERRORS = 3;

const statusOf = (err: unknown) => (err as { status?: number } | null | undefined)?.status;

function reasonOf(err: unknown, fallback: string): string {
  if (statusOf(err) === 401) return 'Sign in to run grouping (authentication required)';
  if (statusOf(err) === 403) return 'Your role does not allow grouping runs';
  return serverReason(err) ?? fallback;
}

/** Replies come as the body or wrapped in the server's `{ success, data }` envelope. */
function unwrap<T>(body: unknown): Partial<T> {
  const b = body as { data?: Partial<T> } | null | undefined;
  return (b?.data ?? b ?? {}) as Partial<T>;
}

const wait = (ms: number) => new Promise<void>((r) => setTimeout(r, ms));

/** Start a run and follow it to the end. Never throws: the outcome says what happened. */
export async function runGrouping(method: string, params: Record<string, number>): Promise<GroupingOutcome> {
  if (useGroupingRun.getState().phase === 'running') {
    return { ok: false, message: 'A grouping run is already in progress' };
  }
  const epoch = sessionEpoch();
  const settle = (ok: boolean, message: string): GroupingOutcome => {
    if (epoch === sessionEpoch()) useGroupingRun.setState({ phase: ok ? 'completed' : 'failed', message });
    return { ok, message };
  };

  useGroupingRun.setState({ phase: 'running', method, taskId: null, message: `Starting grouping (${method})…` });

  let taskId: string | undefined;
  try {
    const res = await unifiedApiClient.post('/analytics/clustering/run', { method, params });
    const reply = unwrap<{ taskId: string; error: string }>(res.data);
    if (reply.error) return settle(false, `Grouping did not start: ${reply.error}`);
    taskId = reply.taskId;
  } catch (err) {
    return settle(false, reasonOf(err, 'Grouping did not start: the server did not accept the request'));
  }
  if (!taskId) return settle(false, 'The server sent no task id, so the result of this run is unknown');
  useGroupingRun.setState({ taskId, message: `Grouping running (${method})…` });

  let errors = 0;
  for (let waited = 0; waited < GIVE_UP_MS; waited += POLL_MS) {
    await wait(POLL_MS);
    if (epoch !== sessionEpoch()) return settle(false, 'The person signed in has changed');
    try {
      const res = await unifiedApiClient.get(
        `/analytics/clustering/status?task_id=${encodeURIComponent(taskId)}`,
        { retries: 0 }, // lost polls are counted here
      );
      const status = unwrap<{ status: string; error: string }>(res.data);
      errors = 0;
      if (status.status === 'completed') return settle(true, `Grouping finished (${method})`);
      if (status.status === 'failed') {
        return settle(false, `Grouping failed: ${status.error || 'the server gave no reason'}`);
      }
    } catch (err) {
      if (statusOf(err) === 404) {
        return settle(false, 'The server no longer knows this run (it may have restarted). Run it again');
      }
      if (++errors >= MAX_POLL_ERRORS) {
        return settle(false, 'Lost contact with the server, so the result of this run is unknown');
      }
    }
  }
  return settle(false, 'No result after 5 minutes. The run may still finish on the server');
}
