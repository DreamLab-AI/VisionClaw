// REC-2 / D3 (PRD-023 WP-4): the stateful broker case-queue hook.
//
// Fetches `GET /api/broker/inbox` (WS-12), subscribes to the multiplexed graph
// socket for `broker:new_case` / `broker:case_decided` (P0 `broker_events.rs`),
// and decides a case through the WS-9 operator route
// `POST /api/broker/cases/{id}/decide`. The open-case count it exposes drives
// the ambient ACSP indicator.
//
// A decision is sent as the human's signed kind-31403 (`signedDecision.ts`),
// signed with the human's own key through `nostrAuth.signHumanEvent`; the
// server attributes and applies only a decision that arrives that way.

import { useCallback, useEffect, useRef, useState } from 'react';
import { unifiedApiClient } from '../../../services/api/UnifiedApiClient';
import { webSocketService } from '../../../store/websocketStore';
import { createLogger } from '../../../utils/loggerConfig';
import { nostrAuth } from '../../../services/nostrAuthService';
import type { ApiError } from '../../../services/api/UnifiedApiClient';
import { parseDecideAttribution, type ApproverLabel, type DecideAttribution } from './decisionHistory';
import { signDecision } from './signedDecision';
import {
  applyBrokerEvent,
  openCaseIds,
  parseBrokerEvent,
  toCaseView,
  type CaseView,
  type InboxCase,
} from './brokerCaseQueue';

const logger = createLogger('brokerCaseQueue');

/** What happened to a decision the human made. */
export interface DecideResult {
  ok: boolean;
  /** The server attributed the decision to the human's key and may apply it. */
  attributed?: boolean;
  /** How the server attributed it; `unsigned-administrative` is never a human review. */
  attribution?: DecideAttribution;
  /** Whose key approved: the owner's own (`human`) or an agent-held backup (`custodial`). */
  approverLabel?: ApproverLabel | null;
  /** No human signed anything: an agent's key approved an agent's proposal. */
  noHumanSigner?: boolean;
  /** Why the decision was not sent or not accepted, for the human to read. */
  error?: string;
}

export interface BrokerCaseQueue {
  cases: CaseView[];
  openCount: number;
  loading: boolean;
  refresh: () => Promise<void>;
  decide: (caseId: string, outcome: string, reasoning?: string) => Promise<DecideResult>;
}

/** Server refusal codes a human can act on, in their words. */
function refusalMessage(code: string | undefined, fallback: string): string {
  switch (code) {
    case 'decision_signer_not_approver':
      return 'Your key is not on this server\'s approver roster, so the decision was not accepted.';
    case 'decision_self_approval':
      return 'The key that proposed this case cannot approve it.';
    case 'rationale_required':
      return fallback;
    case 'decision_request_missing':
    case 'decision_binding_mismatch':
      return 'The decision does not match the request this case was opened with; refresh and try again.';
    default:
      return fallback;
  }
}

export function useBrokerCaseQueue(): BrokerCaseQueue {
  const [cases, setCases] = useState<CaseView[]>([]);
  const [openIds, setOpenIds] = useState<ReadonlySet<string>>(new Set());
  const [loading, setLoading] = useState(true);
  const openIdsRef = useRef<ReadonlySet<string>>(openIds);
  openIdsRef.current = openIds;
  const casesRef = useRef<CaseView[]>(cases);
  casesRef.current = cases;

  const refresh = useCallback(async () => {
    try {
      const resp = await unifiedApiClient.getData<{ cases?: InboxCase[] }>('/broker/inbox');
      const inbox = (resp?.cases ?? []) as InboxCase[];
      setCases(inbox.map(toCaseView));
      setOpenIds(openCaseIds(inbox));
    } catch (error) {
      // Fail-soft: an unauthenticated/unavailable inbox leaves an empty queue
      // rather than crashing the control centre.
      logger.debug('broker inbox fetch skipped:', error);
    } finally {
      setLoading(false);
    }
  }, []);

  // Initial load.
  useEffect(() => {
    refresh();
  }, [refresh]);

  // Live broker events over the multiplexed graph socket.
  useEffect(() => {
    const unsubscribe = webSocketService.onMessage((message: unknown) => {
      const event = parseBrokerEvent(message);
      if (!event) return;
      // Ambient count reacts instantly…
      setOpenIds((prev) => applyBrokerEvent(prev, event));
      // …and the rendered list refreshes to carry the full case metadata.
      refresh();
    });
    return unsubscribe;
  }, [refresh]);

  const decide = useCallback(
    async (caseId: string, outcome: string, reasoning?: string): Promise<DecideResult> => {
      const view = casesRef.current.find((c) => c.id === caseId);
      const typed = reasoning ?? '';
      let signedDecision;
      try {
        // Built and checked against the contract, then signed by the human's
        // own key (an extension prompt for NIP-07 users).
        signedDecision = await signDecision(
          {
            caseId,
            requestEventId: view?.requestEventId ?? '',
            action: outcome,
            reasoning: typed,
            tier: view?.tier,
          },
          (template) => nostrAuth.signHumanEvent(template),
        );
      } catch (error) {
        logger.warn('decision not signed:', error);
        return { ok: false, error: error instanceof Error ? error.message : String(error) };
      }
      try {
        const apiResponse = await unifiedApiClient.post(`/broker/cases/${encodeURIComponent(caseId)}/decide`, {
          outcome,
          reasoning: typed.trim().length > 0 ? typed : undefined,
          signed_decision: signedDecision,
        });
        const ok = !!apiResponse.data?.success;
        if (ok) {
          // Optimistically close; the broker:case_decided event will confirm.
          setOpenIds((prev) => {
            const next = new Set(prev);
            next.delete(caseId);
            return next;
          });
          refresh();
        }
        const label = apiResponse.data?.approver_label;
        const attributedFlag = apiResponse.data?.attributed === true;
        const attribution = parseDecideAttribution(apiResponse.data?.attribution, attributedFlag);
        return {
          ok,
          // Attributed means signed and nothing else.
          attributed: attributedFlag && attribution === 'signed',
          attribution,
          approverLabel:
            attribution === 'signed' && (label === 'human' || label === 'custodial') ? label : null,
          noHumanSigner: apiResponse.data?.no_human_signer === true,
        };
      } catch (error) {
        logger.error('decide failed:', error);
        const apiError = error as Partial<ApiError> | null;
        if (apiError?.isApiError) {
          return { ok: false, error: refusalMessage(apiError.data?.code, apiError.message ?? 'The decision was refused.') };
        }
        return { ok: false, error: 'The decision could not be sent.' };
      }
    },
    [refresh],
  );

  return { cases, openCount: openIds.size, loading, refresh, decide };
}
