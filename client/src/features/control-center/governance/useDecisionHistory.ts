// Fetches the decision-history routes (power-user gated, like the inbox):
// `GET /api/broker/cases/{id}/history` and `GET /api/broker/decisions/agent-only`.
// Same client and fail-soft logging as `useBrokerCaseQueue`.

import { useCallback, useState } from 'react';
import { unifiedApiClient } from '../../../services/api/UnifiedApiClient';
import { createLogger } from '../../../utils/loggerConfig';
import {
  parseAgentOnlyDecisions,
  parseCaseHistory,
  type AgentOnlyDecision,
  type CaseDecision,
} from './decisionHistory';

const logger = createLogger('decisionHistory');

/** Fetch one case's decisions, newest first. Rejects so the caller can say it failed. */
export async function fetchCaseHistory(caseId: string): Promise<CaseDecision[]> {
  const resp = await unifiedApiClient.getData<unknown>(`/broker/cases/${encodeURIComponent(caseId)}/history`);
  return parseCaseHistory(resp);
}

/** Fetch every approval with no human signer, newest first. */
export async function fetchAgentOnlyDecisions(): Promise<AgentOnlyDecision[]> {
  const resp = await unifiedApiClient.getData<unknown>('/broker/decisions/agent-only');
  return parseAgentOnlyDecisions(resp).decisions;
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

const NO_DECISIONS: CaseDecision[] = [];
const NO_AGENT_ONLY: AgentOnlyDecision[] = [];

/** Lazy loader for one case's history; call `load` when the disclosure opens. */
export function useCaseHistory(caseId: string) {
  return useLoader(NO_DECISIONS, () => fetchCaseHistory(caseId), 'decision history');
}

/** Lazy loader for the agent-only sign-offs; call `load` when the view opens. */
export function useAgentOnlyDecisions() {
  return useLoader(NO_AGENT_ONLY, fetchAgentOnlyDecisions, 'agent-only sign-offs');
}
