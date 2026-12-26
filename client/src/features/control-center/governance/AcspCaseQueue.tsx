// REC-2 / D3 (PRD-023 WP-4): the control-centre broker case queue + the ambient
// ACSP indicator.
//
// An always-mounted glass pill shows the open-case count (the ambient ACSP
// indicator, driven by the broker:new_case / broker:case_decided WS events);
// clicking it expands the pending-judgment queue, each case decidable through
// the WS-9 operator decide route. A decided case round-trips
// `broker:new_case → broker:case_decided`, which fires `CANARY-VC-REC2-CASE`
// server-side.
//
// PRD-augmentation-conditions FR2.3/FR2.4/FR6.5 (EXP-AC-002, EXP-AC-006) — this
// card exists to make a NON-VACUOUS decision possible, so its layout is load-
// bearing, not cosmetic:
//
//   * the full proposal payload renders pretty-printed and UNCLIPPED, with the
//     proposal URN, the reasoning hash and the agent's reasoning, so the human
//     judges the actual proposed change rather than its title;
//   * the human types their own rationale and THAT TEXT is what the decision
//     carries, byte for byte. The UI authors nothing. The former
//     `operator ${outcome} via control centre` template is deleted: a rationale
//     the human did not write is a fabricated judgement (DDD invariant 1);
//   * on a `high`/`critical` tier the decision is disabled until the rationale
//     reaches `MIN_RATIONALE_CHARS`, and the card says why;
//   * the decision is sent as the human's signed kind-31403, so the card says
//     plainly when it cannot be signed (no signed request on the case, no
//     signer) or was not accepted (for example, a key off the roster);
//   * the agent's SELF-ASSESSMENT (declared tier, confidence) renders BELOW the
//     controls so it cannot anchor the reviewer before they have read the
//     proposal, and each field renders only when the agent actually produced it;
//   * a custodial key's decision is shown as custodial wherever it appears: a
//     per-case History disclosure lists each decision with its approver label,
//     and an "Agent-only sign-offs" view lists approvals with no human signer;
//   * the queue sorts oldest first and badges each case's age, so a stalled case
//     is visible rather than silently buried.

import React, { useCallback, useEffect, useMemo, useState } from 'react';
import { Scale } from 'lucide-react';
import { useUnsavedWork } from '../../../services/unsavedWork';
import { CornerPanel, useCornerPanel } from '../primitives/CornerPanel';
import { useBrokerCaseQueue, type DecideResult } from './useBrokerCaseQueue';
import { rationaleShortfall } from './signedDecision';
import { retryCase, useAgentOnlyDecisions, useCaseHistory, useCaseLifecycle, useSupersessions } from './useDecisionHistory';
import {
  agentOnlyPolicyText,
  approverLabelText,
  authorityText,
  supersededPendingReviewText,
  supersededRecordedText,
  supersededStoppedText,
  decideDisclosure,
  formatDecidedAt,
  noHumanSignerText,
  shortKey,
  tripleText,
  caseStatusIsFailure,
  caseStatusText,
  causeText,
  outcomeInForceText,
  publishFailureText,
  retryRefusalSentence,
  forumForwardText,
  forumNotTakenText,
  lifecycleAttentionCount,
  requestUnboundText,
  requestUnconfirmedText,
  transitionLink,
  transitionText,
  type CaseDecision,
  type CaseHistoryView,
  type ForumForward,
  type SupersessionInboxEntry,
} from './decisionHistory';
import {
  MIN_RATIONALE_CHARS,
  canPublishDecision,
  caseAgeLabel,
  rationaleRequired,
  sortOldestFirst,
  type CaseView,
} from './brokerCaseQueue';

/** Pretty-print the proposal payload for review. Never truncated. */
function formatPayload(proposal: unknown): string {
  if (proposal === undefined || proposal === null) return '{}';
  try {
    return JSON.stringify(proposal, null, 2);
  } catch {
    return String(proposal);
  }
}

/** A short key with the full key in its tooltip. */
const KeyText: React.FC<{ value: string | null; label: string }> = ({ value, label }) => (
  <span title={value ?? undefined} className="font-mono">
    {label} {shortKey(value)}
  </span>
);

/** What forwarding a decision to the forum did; loud when the forum did not take it. */
const ForumForwardNote: React.FC<{ forward: ForumForward }> = ({ forward }) =>
  forward.kind === 'published' ? (
    <div data-testid="acsp-forum-forward" data-state="published" className="text-muted-foreground">
      {forumForwardText(forward)}
    </div>
  ) : (
    <div data-testid="acsp-forum-forward" data-state={forward.kind} role="alert" className="mt-1 rounded bg-red-500/15 p-1 text-red-400 font-medium">
      <div>{forumForwardText(forward)}</div>
      <div>{forumNotTakenText}</div>
    </div>
  );

/** A parked or refused supersession with its reason. */
const InboxRow: React.FC<{ entry: SupersessionInboxEntry }> = ({ entry }) => (
  <li data-testid="acsp-inbox-row" data-state={entry.state} className="rounded bg-white/5 p-1 text-[10px]">
    <div className={entry.state === 'refused' ? 'text-red-400 font-medium' : 'text-amber-400 font-medium'}>
      {entry.state === 'refused' ? 'Supersession refused' : 'Supersession awaiting its target'}
    </div>
    <div className="text-muted-foreground break-all">
      <span title={entry.supersedingEventId} className="font-mono">{shortKey(entry.supersedingEventId)}</span>
      {entry.supersededEventId && (
        <> supersedes <span title={entry.supersededEventId} className="font-mono">{shortKey(entry.supersededEventId)}</span></>
      )}
      {entry.signedAtS !== null && <> · signed {formatDecidedAt(entry.signedAtS * 1000)}</>}
    </div>
    {entry.reason && <div className="text-muted-foreground break-words">Reason: {entry.reason}</div>}
  </li>
);

/** The case's state, its reason, the unbound warning, the retry button and the transition log. */
const CaseStateBlock: React.FC<{ caseId: string; view: CaseHistoryView; onChanged: () => void }> = ({ caseId, view, onChanged }) => {
  const [retrying, setRetrying] = useState(false);
  const [retryError, setRetryError] = useState<string | null>(null);
  const retry = async () => {
    setRetrying(true);
    setRetryError(null);
    try {
      const result = await retryCase(caseId);
      if (result.ok) onChanged();
      else {
        const text = result.error ?? 'The retry was refused.';
        setRetryError(result.code ? `${text} (${result.code})` : text);
      }
    } finally {
      setRetrying(false);
    }
  };
  const inForce = outcomeInForceText(view.outcomeInForce);
  return (
    <div className="mb-1 space-y-1" data-testid="acsp-case-state">
      {view.status && (
        <div className="text-[10px]">
          <span
            data-testid="acsp-case-status"
            data-status={view.status}
            className={`px-1 rounded ${caseStatusIsFailure(view.status) ? 'bg-red-500/15 text-red-400' : 'bg-white/10 text-foreground'}`}
          >
            {caseStatusText(view.status)}
          </span>
          {view.statusReason && (
            <span data-testid="acsp-case-status-reason" className="ml-1 text-muted-foreground break-words">
              {view.statusReason}
            </span>
          )}
        </div>
      )}
      {view.requestUnbound && (
        <p data-testid="acsp-request-unbound" role="alert" className="text-[10px] text-amber-400 font-medium">
          {requestUnboundText}
        </p>
      )}
      {view.requestUnconfirmed && (
        <p
          data-testid="acsp-request-unconfirmed"
          data-checks={view.requestUnconfirmed.checks ?? undefined}
          role="status"
          className="text-[10px] text-amber-400 break-words"
        >
          {requestUnconfirmedText(view.requestUnconfirmed)}
          {view.requestUnconfirmed.reason && <span className="text-muted-foreground"> Last answer: {view.requestUnconfirmed.reason}</span>}
        </p>
      )}
      {inForce && (
        <p data-testid="acsp-outcome-in-force" className="text-[10px] text-amber-400 font-medium break-words">
          {inForce}
        </p>
      )}
      {view.status === 'failed' && !view.retry.retryable && (
        <div data-testid="acsp-retry-refused" data-code={view.retry.code ?? undefined} role="status" className="text-[10px] text-amber-400 break-words">
          <p className="font-medium">{retryRefusalSentence(view.retry.code)}</p>
          {view.retry.reason && <p className="text-muted-foreground">{view.retry.reason}</p>}
        </div>
      )}
      {view.status === 'failed' && view.retry.retryable && (
        <div>
          <button
            type="button"
            data-testid="acsp-retry"
            disabled={retrying}
            onClick={() => void retry()}
            className="text-[10px] px-2 py-0.5 rounded bg-amber-500/15 text-amber-400 hover:bg-amber-500/25 disabled:opacity-50"
          >
            {retrying ? 'Retrying…' : 'Retry application'}
          </button>
          {retryError && (
            <p data-testid="acsp-retry-error" role="alert" className="mt-1 text-[10px] text-red-400 break-words">{retryError}</p>
          )}
        </div>
      )}
      {view.supersessionInbox.length > 0 && (
        <ul className="space-y-1" data-testid="acsp-inbox">
          {view.supersessionInbox.map((e) => (
            <InboxRow key={`${e.supersedingEventId}-${e.state}`} entry={e} />
          ))}
        </ul>
      )}
      {view.transitions.length > 0 && (
        <ol className="space-y-0.5 text-[10px] text-muted-foreground" data-testid="acsp-transitions" aria-label="Transition log">
          {view.transitions.map((t, i) => {
            const link = transitionLink(t);
            return (
              <li key={`${t.atMs ?? 'x'}-${i}`} data-testid="acsp-transition">
                <span>{formatDecidedAt(t.atMs)}</span> {transitionText(t)} ({causeText(t.cause)})
                {t.reason && <> — {t.reason}</>}
                {link ? (
                  <> <a href={link} target="_blank" rel="noopener noreferrer" className="underline">pull request</a></>
                ) : (
                  t.detail && <> · {t.detail}</>
                )}
              </li>
            );
          })}
        </ol>
      )}
    </div>
  );
};

/** One decision row; custodial and no-human rows are visibly distinct. */
const DecisionRow: React.FC<{ decision: CaseDecision; forward?: ForumForward }> = ({ decision, forward }) => {
  const custodial = decision.attributed && decision.approverLabel === 'custodial';
  const unsignedAdmin = decision.attribution === 'unsigned-administrative';
  const unverified = decision.attribution === 'unverified';
  const tone = decision.noHumanSigner
    ? 'border-l-2 border-red-400 bg-red-500/10'
    : unsignedAdmin
      ? 'border-l-2 border-sky-400 bg-sky-500/10'
      : unverified
        ? 'border-l-2 border-orange-400 bg-orange-500/10'
        : custodial
          ? 'border-l-2 border-amber-400 bg-amber-500/10'
          : !decision.attributed
            ? 'border-l-2 border-gray-500 bg-white/5'
            : 'border-l-2 border-emerald-400 bg-white/5';
  const kind = decision.noHumanSigner
    ? 'no-human'
    : unsignedAdmin
      ? 'unsigned-administrative'
      : unverified
        ? 'unverified'
        : custodial
          ? 'custodial'
          : decision.attributed
            ? 'human'
            : 'unattributed';
  return (
    <li data-testid="acsp-history-row" data-kind={kind} className={`rounded p-1 text-[10px] ${tone}`}>
      <div className="flex justify-between gap-2">
        <span className="font-medium">{decision.outcome}</span>
        <span className="text-muted-foreground">{formatDecidedAt(decision.decidedAtMs)}</span>
      </div>
      <div data-testid="acsp-history-label" className={custodial ? 'text-amber-400 font-medium' : unsignedAdmin || unverified ? 'text-sky-400 font-medium' : 'text-muted-foreground'}>
        {approverLabelText(decision.approverLabel, decision.attributed, decision.attribution)}
      </div>
      {decision.decidedBy && (
        <div className="text-muted-foreground">
          <KeyText value={decision.decidedBy} label="Deciding key" />
        </div>
      )}
      {decision.noHumanSigner && (
        <div data-testid="acsp-history-no-human" className="text-red-400 font-medium">
          {noHumanSignerText}
        </div>
      )}
      {decision.reasoning && <div className="text-muted-foreground break-words">Reasoning: {decision.reasoning}</div>}
      {forward && <ForumForwardNote forward={forward} />}
    </li>
  );
};

/** The per-case History disclosure; loads on first open. */
const CaseHistory: React.FC<{ caseId: string }> = ({ caseId }) => {
  const [open, setOpen] = useState(false);
  const history = useCaseHistory(caseId);
  const toggle = () => {
    const next = !open;
    setOpen(next);
    if (next && !history.loaded && !history.loading) void history.load();
  };
  return (
    <div className="mt-2" data-testid="acsp-history">
      <button
        type="button"
        data-testid="acsp-history-toggle"
        aria-expanded={open}
        onClick={toggle}
        className="text-[10px] text-muted-foreground hover:text-foreground underline"
      >
        History
      </button>
      {open && (
        <div className="mt-1">
          {history.loading ? (
            <p className="text-[10px] text-muted-foreground">Loading history…</p>
          ) : history.error ? (
            <p role="alert" data-testid="acsp-history-error" className="text-[10px] text-red-400">{history.error}</p>
          ) : (
            <>
              <CaseStateBlock caseId={caseId} view={history.data} onChanged={() => void history.load()} />
              {history.data.decisions.length === 0 ? (
                <p data-testid="acsp-history-empty" className="text-[10px] text-muted-foreground">No decisions yet.</p>
              ) : (
                <ul className="space-y-1">
                  {history.data.decisions.map((d) => (
                    <DecisionRow
                      key={d.activityUrn}
                      decision={d}
                      forward={d.decisionEventId ? history.data.forumForward[d.decisionEventId] : undefined}
                    />
                  ))}
                </ul>
              )}
            </>
          )}
        </div>
      )}
    </div>
  );
};

/** One titled list in the lifecycle panel, with its count. */
const LifecycleSection: React.FC<{ id: string; title: string; hint?: string; count: number; children: React.ReactNode }> = ({
  id,
  title,
  hint,
  count,
  children,
}) => (
  <section data-testid={`acsp-lifecycle-${id}`} data-count={count} className="rounded bg-white/5 p-2 text-[10px]">
    <h4 className="font-medium">
      {title} <span data-testid={`acsp-lifecycle-${id}-count`} className={count > 0 ? 'text-amber-400' : 'text-muted-foreground'}>({count})</span>
    </h4>
    {hint && count > 0 && <p className="text-muted-foreground">{hint}</p>}
    {count > 0 && <ul className="mt-1 space-y-1">{children}</ul>}
  </section>
);

/** The "Case lifecycle" view: the cases the state machine needs a human to look at. */
const LifecycleView: React.FC = () => {
  const state = useCaseLifecycle();
  const { load } = state;
  useEffect(() => {
    void load();
  }, [load]);
  if (state.loading || !state.loaded) return <p className="text-xs text-muted-foreground">Loading case lifecycle…</p>;
  if (state.error) return <p role="alert" data-testid="acsp-lifecycle-error" className="text-xs text-red-400">{state.error}</p>;
  const l = state.data;
  const caseLine = (c: { caseId: string; reason: string | null }, key: string) => (
    <li key={key} data-testid="acsp-lifecycle-row" className="break-words">
      <span className="font-mono">{c.caseId}</span>
      {c.reason && <span className="text-muted-foreground"> — {c.reason}</span>}
    </li>
  );
  return (
    <div className="space-y-2" data-testid="acsp-lifecycle">
      <p data-testid="acsp-lifecycle-total" className="text-[10px] text-muted-foreground">
        {lifecycleAttentionCount(l) === 0 ? 'No case needs attention.' : `${lifecycleAttentionCount(l)} item(s) need attention.`}
      </p>
      <LifecycleSection id="failed" title="Failed" hint="Open the case history to retry the application where it is retryable." count={l.failed.length}>
        {l.failed.map((c) => (
          <li key={c.caseId} data-testid="acsp-lifecycle-row" className="break-words">
            <span className="font-mono">{c.caseId}</span>
            {c.reason && <span className="text-red-400"> — {c.reason}</span>}
            {c.retryable ? (
              <div data-testid="acsp-lifecycle-retryable" className="text-emerald-400">retryable</div>
            ) : (
              <div data-testid="acsp-lifecycle-not-retryable" data-code={c.retryRefusal?.code ?? undefined} className="text-amber-400">
                {retryRefusalSentence(c.retryRefusal?.code ?? null)}
                {c.retryRefusal?.reason && <span className="text-muted-foreground"> {c.retryRefusal.reason}</span>}
              </div>
            )}
            <CaseHistory caseId={c.caseId} />
          </li>
        ))}
      </LifecycleSection>
      <LifecycleSection id="publish-failed" title="Refused publications" count={l.publishFailed.length}>
        {l.publishFailed.map((c) => {
          const text = publishFailureText(c.reasonClass);
          const held = c.reasonClass === 'held_by_another_request';
          return (
            <li key={c.caseId} data-testid="acsp-lifecycle-row" data-class={c.reasonClass} className="break-words">
              <span className="font-mono">{c.caseId}</span>
              {c.reason && <span className="text-muted-foreground"> — {c.reason}</span>}
              {text && (held ? (
                <div data-testid="acsp-lifecycle-held" role="alert" className="mt-0.5 rounded bg-red-500/15 p-1 text-amber-400 font-medium">
                  {text}
                </div>
              ) : (
                <div data-testid="acsp-lifecycle-publish-class" className="text-muted-foreground">{text}</div>
              ))}
            </li>
          );
        })}
      </LifecycleSection>
      <LifecycleSection
        id="elevating-no-pr"
        title="Elevating with no pull request recorded"
        hint="These cases claim to be elevating but name no pull request."
        count={l.elevatingWithoutPullRequest.length}
      >
        {l.elevatingWithoutPullRequest.map((c) => caseLine({ caseId: c.caseId, reason: null }, c.caseId))}
      </LifecycleSection>
      <LifecycleSection id="applying" title="Being applied" count={l.applying.length}>
        {l.applying.map((c) => (
          <li key={c.caseId} data-testid="acsp-lifecycle-row" className="break-words">
            <span className="font-mono">{c.caseId}</span>
            {c.claimedBy && <span data-testid="acsp-lifecycle-claimed-by" className="text-muted-foreground"> — {c.claimedBy}</span>}
            {c.atMs !== null && <span className="text-muted-foreground"> · {formatDecidedAt(c.atMs)}</span>}
          </li>
        ))}
      </LifecycleSection>
      <LifecycleSection
        id="legacy"
        title="Moved at boot from an older version"
        hint="These rows had no way out; they were moved when the server started."
        count={l.legacyReconciled.length}
      >
        {l.legacyReconciled.map((c, i) => (
          <li key={`${c.caseId}-${i}`} data-testid="acsp-lifecycle-row" className="break-words">
            <span className="font-mono">{c.caseId}</span>
            <span className="text-muted-foreground"> — {c.from ?? 'new'} → {c.to ?? 'unknown'} ({causeText('legacy_reconciliation')})</span>
            {c.reason && <span className="text-muted-foreground">: {c.reason}</span>}
            {c.detail && (
              /^https?:\/\//i.test(c.detail) && c.to === 'elevating' ? (
                <> <a href={c.detail} target="_blank" rel="noopener noreferrer" className="underline">pull request</a></>
              ) : (
                <span className="text-muted-foreground"> · {c.detail}</span>
              )
            )}
          </li>
        ))}
      </LifecycleSection>
      <LifecycleSection id="awaiting-application" title="Awaiting application" count={l.awaitingApplication.length}>
        {l.awaitingApplication.map((c) => caseLine(c, c.caseId))}
      </LifecycleSection>
      <LifecycleSection
        id="approved-unsigned"
        title="Approved without a signed decision"
        hint="These were never applied."
        count={l.approvedWithoutSignedDecision.length}
      >
        {l.approvedWithoutSignedDecision.map((c) => caseLine(c, c.caseId))}
      </LifecycleSection>
      <LifecycleSection
        id="pending-no-request"
        title="Pending without a request"
        hint="Re-propose these; they can never be decided."
        count={l.pendingWithoutRequest.length}
      >
        {l.pendingWithoutRequest.map((c) => (
          <li key={c.caseId} data-testid="acsp-lifecycle-row" className="break-words">
            <span className="font-mono">{c.caseId}</span>
            {c.createdAt && <span className="text-muted-foreground"> — created {c.createdAt}</span>}
          </li>
        ))}
      </LifecycleSection>
      <LifecycleSection
        id="unconfirmed"
        title="Requests the relay has not confirmed"
        hint="Each is asked about again every cycle; it counts against the open-case budget until the relay confirms it or the bound closes it."
        count={l.pendingUnconfirmed.length}
      >
        {l.pendingUnconfirmed.map((c) => (
          <li key={c.caseId} data-testid="acsp-lifecycle-row" className="break-words">
            <span className="font-mono">{c.caseId}</span>
            {c.reason && <span className="text-muted-foreground"> — {c.reason}</span>}
            {c.sinceMs !== null && <span className="text-muted-foreground"> · since {formatDecidedAt(c.sinceMs)}</span>}
            {c.checks !== null && <span className="text-muted-foreground"> · {c.checks} re-check(s)</span>}
          </li>
        ))}
      </LifecycleSection>
      <LifecycleSection
        id="unreadable"
        title="Unreadable case rows"
        hint="Every read skips these; a person must repair or remove the row."
        count={l.unreadableCases.length}
      >
        {l.unreadableCases.map((c) => caseLine({ caseId: c.caseId, reason: c.error }, c.caseId))}
      </LifecycleSection>
      <LifecycleSection id="supersessions-awaiting" title="Supersessions awaiting their target" count={l.supersessionsAwaitingTarget.length}>
        {l.supersessionsAwaitingTarget.map((e) => <InboxRow key={`${e.supersedingEventId}-a`} entry={e} />)}
      </LifecycleSection>
      <LifecycleSection id="supersessions-refused" title="Supersessions refused" count={l.supersessionsRefused.length}>
        {l.supersessionsRefused.map((e) => <InboxRow key={`${e.supersedingEventId}-r`} entry={e} />)}
      </LifecycleSection>
      <LifecycleSection
        id="forum-not-published"
        title="Decisions the forum did not take"
        hint={forumNotTakenText}
        count={l.forumForwardNotPublished.length}
      >
        {l.forumForwardNotPublished.map((f, i) => (
          <li key={`${f.caseId}-${f.decisionEventId ?? i}`} data-testid="acsp-lifecycle-row" className="break-words">
            <span className="font-mono">{f.caseId}</span>
            <span className="text-red-400"> — {forumForwardText(f.forumForward)}</span>
          </li>
        ))}
      </LifecycleSection>
    </div>
  );
};

/** The "Agent-only sign-offs" view: approvals no human signed, newest first. */
const AgentOnlyView: React.FC = () => {
  const { data, loading, error } = useAgentOnlyDecisionsOnMount();
  if (loading) return <p className="text-xs text-muted-foreground">Loading sign-offs…</p>;
  if (error) return <p role="alert" data-testid="acsp-agent-only-error" className="text-xs text-red-400">{error}</p>;
  const policy = agentOnlyPolicyText(data.policy);
  const policyLine = policy && (
    <p
      data-testid="acsp-agent-only-policy"
      role="status"
      className={`mb-2 text-[10px] font-medium ${policy.warn ? 'text-red-400' : 'text-muted-foreground'}`}
    >
      {policy.text}
    </p>
  );
  if (data.decisions.length === 0) {
    return (
      <>
        {policyLine}
        <p data-testid="acsp-agent-only-empty" className="text-xs text-muted-foreground">No agent-only sign-offs.</p>
      </>
    );
  }
  return (
    <>
    {policyLine}
    <ul className="space-y-2" data-testid="acsp-agent-only">
      {data.decisions.map((d) => (
        <li key={d.activityUrn} data-testid="acsp-agent-only-row" className="rounded border-l-2 border-red-400 bg-red-500/10 p-2 text-[10px]">
          <div className="flex justify-between gap-2">
            <span className="font-medium break-all">Case {d.caseId}: {d.outcome}</span>
            <span className="text-muted-foreground shrink-0">{formatDecidedAt(d.decidedAtMs)}</span>
          </div>
          <div className="text-red-400 font-medium">{noHumanSignerText}</div>
          <div className="text-muted-foreground">
            <KeyText value={d.requestSigner} label="Proposal signer" />
            {' · '}
            <KeyText value={d.approvingKey} label="Approving key" />
          </div>
          <div data-testid="acsp-agent-only-written" className="text-muted-foreground break-all">
            {d.writtenBack.length === 0 ? (
              'Nothing written back'
            ) : (
              <ul>
                {d.writtenBack.map((t, i) => (
                  <li key={i}>{tripleText(t)}</li>
                ))}
              </ul>
            )}
          </div>
        </li>
      ))}
    </ul>
    </>
  );
};

/** The "Superseded" view: forum supersessions of cases VisionClaw had already decided, newest first. */
const SupersededView: React.FC = () => {
  const { data, loading, error } = useSupersessionsOnMount();
  if (loading) return <p className="text-xs text-muted-foreground">Loading supersessions…</p>;
  if (error) return <p role="alert" data-testid="acsp-superseded-error" className="text-xs text-red-400">{error}</p>;
  if (data.length === 0) {
    return <p data-testid="acsp-superseded-empty" className="text-xs text-muted-foreground">No superseded decisions.</p>;
  }
  return (
    <ul className="space-y-2" data-testid="acsp-superseded">
      {data.map((d) => (
        <li
          key={d.supersedingEventId}
          data-testid="acsp-superseded-row"
          className={`rounded border-l-2 p-2 text-[10px] ${d.pendingReview ? 'border-red-400 bg-red-500/10' : 'border-amber-400 bg-white/5'}`}
        >
          <div className="flex justify-between gap-2">
            <span className="font-medium break-all">
              Case {d.caseId}{d.caseStatus ? ` (${d.caseStatus})` : ''}: {d.supersededOutcome ?? 'decision'} superseded
              {d.action ? ` by ${d.action}` : ''}
            </span>
            <span className="text-muted-foreground shrink-0">
              {formatDecidedAt(d.recordedAtMs ?? (d.signedAtS === null ? null : d.signedAtS * 1000))}
            </span>
          </div>
          {d.pendingReview ? (
            <div data-testid="acsp-superseded-pending-review" className="text-red-400 font-medium">
              {supersededPendingReviewText}
            </div>
          ) : (
            <div data-testid="acsp-superseded-effect" className="text-muted-foreground">
              {d.effect === 'application-stopped' ? supersededStoppedText : supersededRecordedText}
            </div>
          )}
          <div className="text-muted-foreground">
            <KeyText value={d.supersededSigner} label="Superseded signer" />
            {' · '}
            <KeyText value={d.signer} label="Superseded by" />
            {d.approverLabel ? ` (${d.approverLabel})` : ''}
            {' · '}
            Authority: {authorityText(d.authority)}
          </div>
          {d.reasoning && <div className="text-muted-foreground break-words">Reasoning: {d.reasoning}</div>}
        </li>
      ))}
    </ul>
  );
};

/** Loads the supersessions once when the view mounts. */
function useSupersessionsOnMount() {
  const state = useSupersessions();
  const { load } = state;
  useEffect(() => {
    void load();
  }, [load]);
  return { ...state, loading: state.loading || !state.loaded };
}

/** Loads the agent-only rows once when the view mounts. */
function useAgentOnlyDecisionsOnMount() {
  const state = useAgentOnlyDecisions();
  const { load } = state;
  useEffect(() => {
    void load();
  }, [load]);
  return { ...state, loading: state.loading || !state.loaded };
}

interface CaseCardProps {
  view: CaseView;
  busy: boolean;
  now: number;
  /** The outcome of this card's last decision attempt, if it failed. */
  error?: string;
  /** The human's own words. Starts empty and is never seeded by the UI. */
  rationale: string;
  onRationale: (caseId: string, rationale: string) => void;
  onDecide: (caseId: string, outcome: string, rationale: string) => void;
}

const CaseCard: React.FC<CaseCardProps> = ({ view, busy, now, error, rationale, onRationale, onDecide }) => {
  const required = rationaleRequired(view.tier);
  // Approve and reject are gated alike, so one verdict covers both buttons.
  const shortfall = rationaleShortfall(view.tier, 'approve', rationale);
  const signable = view.requestEventId !== undefined;
  const canPublish = signable && canPublishDecision(view.tier, rationale) && !shortfall;
  const age = caseAgeLabel(view.createdAt, now);

  return (
    <li key={view.id} className="rounded bg-white/5 p-2" data-testid="acsp-case">
      <div className="flex items-start justify-between gap-2">
        <div className="text-[11px] font-medium break-words" title={view.title}>
          {view.title}
        </div>
        {age && (
          <span
            data-testid="acsp-case-age"
            title="Time since this case was opened"
            className="shrink-0 text-[10px] px-1 rounded bg-amber-500/15 text-amber-400"
          >
            {age}
          </span>
        )}
      </div>
      <div className="text-[10px] text-muted-foreground mb-1">
        {view.category} · {view.status}
        {view.proposedBy ? ` · ${view.proposedBy.slice(0, 18)}` : ''}
      </div>

      {/* --- the proposed change, in full ---------------------------------- */}
      <pre
        data-testid="acsp-case-payload"
        className="text-[10px] text-muted-foreground bg-black/20 rounded p-1 mb-1 overflow-x-auto whitespace-pre-wrap break-words"
      >
        {formatPayload(view.proposal)}
      </pre>
      {view.proposalUrn && (
        <div data-testid="acsp-case-proposal-urn" className="text-[10px] text-muted-foreground break-all">
          Proposal: {view.proposalUrn}
        </div>
      )}
      {view.reasoningSummary && (
        <div data-testid="acsp-case-reasoning" className="text-[10px] text-muted-foreground mt-1">
          Agent reasoning: {view.reasoningSummary}
        </div>
      )}
      {view.reasoningHash && (
        <div data-testid="acsp-case-reasoning-hash" className="text-[10px] text-muted-foreground break-all">
          Reasoning hash: {view.reasoningHash}
        </div>
      )}
      {view.provenance && (
        <div data-testid="acsp-case-provenance" className="text-[10px] text-muted-foreground mt-1">
          {view.provenance.model && <div>Model: {view.provenance.model}</div>}
          {view.provenance.sourceExcerpt && <div>Source: {view.provenance.sourceExcerpt}</div>}
          {view.provenance.confidence !== undefined && (
            <div>Generation confidence: {view.provenance.confidence}</div>
          )}
        </div>
      )}

      {/* --- the human's rationale, then the controls ----------------------- */}
      <label className="block mt-2 text-[10px] text-muted-foreground" htmlFor={`rationale-${view.id}`}>
        Your rationale{required ? ` (required, ${MIN_RATIONALE_CHARS}+ characters)` : ' (optional)'}
      </label>
      <textarea
        id={`rationale-${view.id}`}
        data-testid="acsp-rationale"
        value={rationale}
        onChange={(e) => onRationale(view.id, e.target.value)}
        rows={2}
        placeholder="Why this decision, in your own words"
        className="w-full mt-1 mb-2 text-[10px] rounded bg-black/20 p-1 text-foreground placeholder:text-muted-foreground"
      />

      {shortfall && (
        <p data-testid="acsp-rationale-shortfall" role="status" className="mb-2 text-[10px] text-amber-400">
          {shortfall}
        </p>
      )}
      {!signable && (
        <p data-testid="acsp-case-unsignable" role="status" className="mb-2 text-[10px] text-amber-400">
          This case has no signed request to answer, so a decision on it cannot be signed or applied here.
        </p>
      )}
      {error && (
        <p data-testid="acsp-decide-error" role="alert" className="mb-2 text-[10px] text-red-400">
          {error}
        </p>
      )}

      <div className="flex gap-2" data-testid="acsp-case-controls">
        <button
          type="button"
          data-testid="acsp-approve"
          disabled={busy || !canPublish}
          onClick={() => onDecide(view.id, 'approve', rationale)}
          className="flex-1 text-[10px] px-2 py-1 rounded bg-emerald-500/15 text-emerald-400 hover:bg-emerald-500/25 disabled:opacity-50"
        >
          Approve
        </button>
        <button
          type="button"
          data-testid="acsp-reject"
          disabled={busy || !canPublish}
          onClick={() => onDecide(view.id, 'reject', rationale)}
          className="flex-1 text-[10px] px-2 py-1 rounded bg-red-500/15 text-red-400 hover:bg-red-500/25 disabled:opacity-50"
        >
          Reject
        </button>
      </div>

      <CaseHistory caseId={view.id} />

      {/* --- the agent's SELF-ASSESSMENT, below the controls ---------------- */}
      {(view.tier || view.confidence !== undefined) && (
        <div data-testid="acsp-case-self-assessment" className="mt-2 text-[10px] text-muted-foreground">
          Agent self-assessment:{view.tier ? ` tier ${view.tier}` : ''}
          {view.confidence !== undefined && (
            <span data-testid="acsp-case-confidence"> · confidence {view.confidence}</span>
          )}
        </div>
      )}
    </li>
  );
};

export const AcspCaseQueue: React.FC = () => {
  const { cases, openCount, loading, decide } = useBrokerCaseQueue();
  const { cornerId, open: expanded, setOpen: setExpanded, toggle } = useCornerPanel('left', 'governance');
  const [busyId, setBusyId] = useState<string | null>(null);
  const [errors, setErrors] = useState<Record<string, string>>({});
  // Kept here, by case: the cards go when another view or another panel takes their place.
  const [rationales, setRationales] = useState<Record<string, string>>({});
  const onRationale = useCallback((caseId: string, text: string) => setRationales((prev) => ({ ...prev, [caseId]: text })), []);
  const [view, setView] = useState<'pending' | 'agent-only' | 'superseded' | 'lifecycle'>('pending');
  // What the last accepted decision says about whose key signed it.
  const [notice, setNotice] = useState<string | null>(null);

  // Oldest first: the longest-waiting judgment is the one the reviewer sees.
  const pending = useMemo(
    () => sortOldestFirst(cases.filter((c) => c.status !== 'decided')),
    [cases],
  );
  useUnsavedWork(pending.some((c) => rationales[c.id]?.trim()) ? 'the reason for a decision' : null);
  const now = Date.now();

  const onDecide = async (caseId: string, outcome: string, rationale: string) => {
    setBusyId(caseId);
    try {
      // The human's text verbatim, or nothing at all — never a template.
      const typed = rationale.trim();
      const result: DecideResult = await decide(caseId, outcome, typed.length > 0 ? rationale : undefined);
      setNotice(result.ok ? (decideDisclosure(result.approverLabel, result.noHumanSigner, result.attribution) ?? null) : null);
      if (result.ok) onRationale(caseId, '');
      setErrors((prev) => {
        const next = { ...prev };
        if (result.ok) delete next[caseId];
        else next[caseId] = result.error ?? 'The decision was not accepted.';
        return next;
      });
    } finally {
      setBusyId(null);
    }
  };

  return (
    <div className="relative flex flex-col items-start gap-2" data-corner-item={cornerId}>
      {expanded && (
        <CornerPanel
          side="left"
          data-testid="acsp-case-queue"
          aria-label="Broker case queue"
        >
          <div className="flex items-center justify-between mb-2">
            <span className="text-sm font-semibold">Governance Queue</span>
            <button
              type="button"
              aria-label="Close case queue"
              onClick={() => setExpanded(false)}
              className="text-xs text-muted-foreground hover:text-foreground"
            >
              ✕
            </button>
          </div>

          <div className="flex gap-2 mb-2" role="tablist" aria-label="Governance views">
            {(['pending', 'agent-only', 'superseded', 'lifecycle'] as const).map((v) => (
              <button
                key={v}
                type="button"
                role="tab"
                data-testid={`acsp-view-${v}`}
                aria-selected={view === v}
                onClick={() => setView(v)}
                className={`text-[10px] px-2 py-0.5 rounded ${view === v ? 'bg-white/15 text-foreground' : 'text-muted-foreground hover:text-foreground'}`}
              >
                {v === 'pending' ? 'Pending' : v === 'agent-only' ? 'Agent-only sign-offs' : v === 'superseded' ? 'Superseded' : 'Case lifecycle'}
              </button>
            ))}
          </div>

          {notice && (
            <p data-testid="acsp-decide-notice" role="status" className="mb-2 text-[10px] text-amber-400">
              {notice}
            </p>
          )}

          {view === 'agent-only' ? (
            <AgentOnlyView />
          ) : view === 'superseded' ? (
            <SupersededView />
          ) : view === 'lifecycle' ? (
            <LifecycleView />
          ) : loading ? (
            <p className="text-xs text-muted-foreground">Loading cases…</p>
          ) : pending.length === 0 ? (
            <p className="text-xs text-muted-foreground">No pending judgments.</p>
          ) : (
            <ul className="space-y-2">
              {pending.map((c) => (
                <CaseCard
                  key={c.id}
                  view={c}
                  busy={busyId === c.id}
                  now={now}
                  error={errors[c.id]}
                  rationale={rationales[c.id] ?? ''}
                  onRationale={onRationale}
                  onDecide={onDecide}
                />
              ))}
            </ul>
          )}
        </CornerPanel>
      )}

      <button
        type="button"
        data-testid="acsp-indicator"
        aria-label={`Governance queue — ${openCount} open case${openCount === 1 ? '' : 's'}`}
        aria-expanded={expanded}
        onClick={toggle}
        className="cc-glass flex items-center gap-1.5 px-3 py-1.5 rounded-full text-xs text-foreground hover:text-primary focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"
      >
        <Scale size={13} aria-hidden="true" />
        Governance
        <span
          className="inline-flex items-center justify-center min-w-[18px] h-[18px] px-1 rounded-full text-[10px]"
          style={{
            background: openCount > 0 ? 'rgba(245,158,11,0.2)' : 'rgba(107,114,128,0.2)',
            color: openCount > 0 ? '#f59e0b' : '#9ca3af',
          }}
        >
          {openCount}
        </span>
      </button>
    </div>
  );
};

AcspCaseQueue.displayName = 'AcspCaseQueue';

export default AcspCaseQueue;
