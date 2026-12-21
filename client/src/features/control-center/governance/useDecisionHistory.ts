// Fetches the decision-history routes (power-user gated, like the inbox):
// `GET /api/broker/cases/{id}/history`, `GET /api/broker/decisions/agent-only` and
// `GET /api/broker/decisions/superseded`.
// Same client and fail-soft logging as `useBrokerCaseQueue`.

import { useCallback, useState } from 'react';
import { unifiedApiClient, type ApiError } from '../../../services/api/UnifiedApiClient';
import { createLogger } from '../../../utils/loggerConfig';
import {
  parseAgentOnlyView,
  parseCaseHistoryView,
  parseCaseLifecycle,
  EMPTY_CASE_HISTORY,
  EMPTY_CASE_LIFECYCLE,
  type CaseHistoryView,
  type CaseLifecycle,
  type RetryResult,
  parseSupersessions,
  type AgentOnlyView,
  type Supersession,
} from './decisionHistory';

const logger = createLogger('decisionHistory');

/** Fetch one case's decisions (newest first) and state-machine position. Rejects so the caller can say it failed. */
export async function fetchCaseHistory(caseId: string): Promise<CaseHistoryView> {
  const resp = await unifiedApiClient.getData<unknown>(`/broker/cases/${encodeURIComponent(caseId)}/history`);
  return parseCaseHistoryView(resp);
}

/** Fetch the lifecycle report: every case the state machine needs a human to look at. */
export async function fetchCaseLifecycle(): Promise<CaseLifecycle> {
  const resp = await unifiedApiClient.getData<unknown>('/broker/cases/lifecycle');
  return parseCaseLifecycle(resp);
}

/** Move a `failed` elevation case back to `approved`. The server's error text is returned on refusal. */
export async function retryCase(caseId: string): Promise<RetryResult> {
  try {
    const resp = await unifiedApiClient.post(`/broker/cases/${encodeURIComponent(caseId)}/retry`);
    return resp.data?.success === true
      ? { ok: true }
      : {
          ok: false,
          error: resp.data?.error ?? 'The retry was not accepted.',
          ...(typeof resp.data?.code === 'string' && resp.data.code ? { code: resp.data.code as string } : {}),
        };
  } catch (error) {
    logger.debug('retry failed:', error);
    const apiError = error as Partial<ApiError> | null;
    if (apiError?.isApiError) {
      const text = apiError.data?.error;
      const code = apiError.data?.code;
      return {
        ok: false,
        error: typeof text === 'string' && text ? text : (apiError.message ?? 'The retry was refused.'),
        ...(typeof code === 'string' && code ? { code } : {}),
      };
    }
    return { ok: false, error: 'The retry could not be sent.' };
  }
}

/** Fetch every approval with no human signer, newest first, with the server's effective policy. */
export async function fetchAgentOnlyDecisions(): Promise<AgentOnlyView> {
  const resp = await unifiedApiClient.getData<unknown>('/broker/decisions/agent-only');
  return parseAgentOnlyView(resp);
}

/** Fetch every verified supersession against an already-decided case, newest first. */
export async function fetchSupersessions(): Promise<Supersession[]> {
  const resp = await unifiedApiClient.getData<unknown>('/broker/decisions/superseded');
  return parseSupersessions(resp);
}

export interface LoadState<T> {
  data: T;
  loading: boolean;
  /** Set when the last load failed; `data` is then empty, not stale. */
  error?: string;
  /** True once a load has finished (successfully or not). */
  loaded: boolean;
}

function useLoader<T>(empty: T, load: () => Promise<T>, what: string) {
  const [state, setState] = useState<LoadState<T>>({ data: empty, loading: false, loaded: false });
  const run = useCallback(async () => {
    setState((s) => ({ ...s, loading: true, error: undefined }));
    try {
      const data = await load();
      setState({ data, loading: false, loaded: true });
    } catch (error) {
      logger.debug(`${what} fetch failed:`, error);
      setState({ data: empty, loading: false, loaded: true, error: `The ${what} could not be loaded.` });
    }
    // `empty` and `load` are stable per call site.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);
  return { ...state, load: run };
}

const NO_AGENT_ONLY: AgentOnlyView = { decisions: [], policy: null };
const NO_SUPERSESSIONS: Supersession[] = [];

/** Lazy loader for one case's history; call `load` when the disclosure opens. */
export function useCaseHistory(caseId: string) {
  return useLoader(EMPTY_CASE_HISTORY, () => fetchCaseHistory(caseId), 'decision history');
}

/** Lazy loader for the agent-only sign-offs; call `load` when the view opens. */
export function useAgentOnlyDecisions() {
  return useLoader(NO_AGENT_ONLY, fetchAgentOnlyDecisions, 'agent-only sign-offs');
}

/** Lazy loader for the supersessions; call `load` when the view opens. */
export function useSupersessions() {
  return useLoader(NO_SUPERSESSIONS, fetchSupersessions, 'supersessions');
}

/** Lazy loader for the case lifecycle report; call `load` when the view opens. */
export function useCaseLifecycle() {
  return useLoader(EMPTY_CASE_LIFECYCLE, fetchCaseLifecycle, 'case lifecycle');
}
