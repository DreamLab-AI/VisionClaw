/**
 * The one grouping run (POST /analytics/clustering/run) and its outcome.
 *
 * The route answers as soon as the task is queued, so its reply says nothing about
 * the result. The run is followed by task id through /analytics/clustering/status
 * until the server reports completed or failed. The state is module-wide: closing
 * the settings panel does not lose a run, and the button and the Ask box agree.
 *
 * axios, not unifiedApiClient, because that client repeats a POST that fails.
 */
import { create } from 'zustand';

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

interface ErrorLike { response?: { status?: number; data?: { error?: unknown } }; message?: string }

function reasonOf(err: unknown, fallback: string): string {
  const e = err as ErrorLike;
  if (e.response?.status === 401) return 'Sign in to run grouping (authentication required)';
  if (e.response?.status === 403) return 'Your role does not allow grouping runs';
  const reason = e.response?.data?.error;
  return typeof reason === 'string' && reason ? reason : fallback;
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
  const settle = (ok: boolean, message: string): GroupingOutcome => {
    useGroupingRun.setState({ phase: ok ? 'completed' : 'failed', message });
    return { ok, message };
  };

  useGroupingRun.setState({ phase: 'running', method, taskId: null, message: `Starting grouping (${method})…` });
  const { default: axios } = await import('axios');

  let taskId: string | undefined;
  try {
    const res = await axios.post('/api/analytics/clustering/run', { method, params });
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
    try {
      const res = await axios.get(`/api/analytics/clustering/status?task_id=${encodeURIComponent(taskId)}`);
      const status = unwrap<{ status: string; error: string }>(res.data);
      errors = 0;
      if (status.status === 'completed') return settle(true, `Grouping finished (${method})`);
      if (status.status === 'failed') {
        return settle(false, `Grouping failed: ${status.error || 'the server gave no reason'}`);
      }
    } catch (err) {
      if ((err as ErrorLike).response?.status === 404) {
        return settle(false, 'The server no longer knows this run (it may have restarted). Run it again');
      }
      if (++errors >= MAX_POLL_ERRORS) {
        return settle(false, 'Lost contact with the server, so the result of this run is unknown');
      }
    }
  }
  return settle(false, 'No result after 5 minutes. The run may still finish on the server');
}
