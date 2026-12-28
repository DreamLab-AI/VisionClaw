// D8 swarm observability (PRD-023 WP-3): the AgentOps table-stakes panel.
//
// A swarm-level aggregate view that mounts with the live poll data already carried by
// `BotsDataContext`: agent list with status/health/workload, task success rate,
// cost (tokens) and topology, MAST failure-tag counts when the agent runtime emits them,
// plus the `kg_backend_up` gauge and canary status from the LivenessHarness.
//
// Fires `CANARY-VC-D8-OBS` (one-shot) the first time it mounts with live poll
// data — observed traffic, never a synthetic probe (DDD invariant 5).

import React, { useEffect, useMemo, useRef, useState } from 'react';
import { useBotsDataOptional } from '../contexts/BotsDataContext';
import { computeSwarmSummary, extractMastFailureTags } from '../swarmObservability';
import { useAgentRows } from '../hooks/useAgentRows';
import { isActiveState, type AgentRow } from '../agentRows';
import { sourceSilenceText } from '../sourceSilence';
import { AgentList } from './AgentList';
import { unifiedApiClient } from '../../../services/api/UnifiedApiClient';
import { observeCanary } from '../../../services/livenessCanary';
import { createLogger } from '../../../utils/loggerConfig';

const logger = createLogger('SwarmObservabilityPanel');

interface CanaryRow {
  canary_id?: string;
  canaryId?: string;
  armed?: boolean;
  fired?: boolean;
  observation_count?: number;
  observationCount?: number;
}

interface CanaryStatus {
  kg_backend_up: boolean | null;
  canaries: CanaryRow[];
}

interface SwarmObservabilityPanelProps {
  className?: string;
  selectedKey?: string;
  onSelectAgent?: (row: AgentRow) => void;
  /** What the agents did: shown under the list of them, before the figures. */
  children?: React.ReactNode;
}

export const SwarmObservabilityPanel: React.FC<SwarmObservabilityPanelProps> = ({ className, selectedKey, onSelectAgent, children }) => {
  const context = useBotsDataOptional();
  const botsData = context?.botsData ?? null;
  const rosterDown = !!context?.pollingStatus?.error;
  const silence = sourceSilenceText(context?.pollingStatus?.sourceSilent);
  const summary = useMemo(() => computeSwarmSummary(botsData ?? undefined), [botsData]);
  const mastTags = useMemo(() => extractMastFailureTags(botsData ?? undefined), [botsData]);

  const [canary, setCanary] = useState<CanaryStatus | null>(null);
  const firedRef = useRef(false);

  // D8-OBS canary: fire once when the dashboard is live with real poll data.
  useEffect(() => {
    if (firedRef.current || !summary.hasLiveData) return;
    firedRef.current = true;
    observeCanary(
      'CANARY-VC-D8-OBS',
      `swarm dashboard mounted agents=${summary.agentCount} active=${summary.activeAgents} tasks=${summary.completedTasks ?? 'unknown'}/${summary.totalTasks ?? 'unknown'}`,
    );
  }, [summary.hasLiveData, summary.agentCount, summary.activeAgents, summary.completedTasks, summary.totalTasks]);

  // KG liveness + canary status from the harness (RES-a).
  useEffect(() => {
    let cancelled = false;
    const load = async () => {
      try {
        const resp = await unifiedApiClient.getData<Record<string, unknown>>('/canary/status');
        const payload = (resp?.data ?? resp) as unknown as CanaryStatus;
        if (!cancelled && payload && Array.isArray(payload.canaries)) setCanary(payload);
      } catch (error) {
        logger.debug('canary status unavailable:', error);
      }
    };
    load();
    const interval = setInterval(load, 10000);
    return () => {
      cancelled = true;
      clearInterval(interval);
    };
  }, []);

  const rows = useAgentRows();
  const activeCount = rows.filter(r => isActiveState(r.state)).length;
  const kgUp = canary?.kg_backend_up;

  return (
    <div className={className} data-testid="swarm-observability">
      {rosterDown && (
        <p role="status" data-testid="roster-unavailable" className="mb-2 rounded border border-amber-500/40 bg-amber-500/10 px-2 py-1 text-[11px] text-amber-300">
          Agent roster unavailable: the last request for it failed. Roster records shown are the last received. Retrying.
        </p>
      )}

      {silence && !rosterDown && (
        <p role="status" data-testid="agent-source-silent" className="mb-2 rounded border border-amber-500/40 bg-amber-500/10 px-2 py-1 text-[11px] text-amber-300">
          {silence}
        </p>
      )}

      <h3 className="mb-1 text-sm font-semibold">
        At work <span className="font-normal text-muted-foreground">({activeCount} of {rows.length})</span>
      </h3>
      <AgentList rows={rows} selectedKey={selectedKey} onSelect={onSelectAgent} />

      {children}

      <section aria-label="Agent figures" className="mt-3 border-t border-white/10 pt-2">
        <h3 className="mb-1 text-sm font-semibold">Figures</h3>
        {(summary.successRatePct !== undefined || summary.totalTokens !== undefined || summary.totalTasks !== undefined) && (
          <div className="grid grid-cols-2 gap-2 mb-2">
            {summary.successRatePct !== undefined && (
              <Tile label="Success" value={`${summary.successRatePct.toFixed(1)}%`} sub="of finished tasks" />
            )}
            {summary.totalTasks !== undefined && (
              <Tile label="Tasks" value={`${summary.completedTasks ?? '?'}/${summary.totalTasks}`} sub="done of all" />
            )}
            {summary.totalTokens !== undefined && (
              <Tile label="Tokens" value={summary.totalTokens.toLocaleString()} sub="used so far" />
            )}
          </div>
        )}
        <dl className="grid grid-cols-[auto_1fr] gap-x-3 gap-y-0.5 text-[11px]">
          {Object.keys(summary.topology).length > 0 && (
            <>
              <dt className="text-muted-foreground">Kinds</dt>
              <dd>{Object.entries(summary.topology).map(([type, count]) => `${count} ${type}`).join(', ')}</dd>
            </>
          )}
          <dt className="text-muted-foreground">Graph store</dt>
          <dd style={{ color: kgUp === true ? '#10b981' : kgUp === false ? '#f87171' : undefined }}>
            {kgUp === true ? 'answering' : kgUp === false ? 'not answering' : 'state not reported'}
          </dd>
          {/* Rendered only when the agent runtime emits them. */}
          {mastTags && mastTags.length > 0 && (
            <>
              <dt className="text-muted-foreground">Failures</dt>
              <dd className="text-red-400" data-testid="mast-failures">{mastTags.map(({ tag, count }) => `${count} ${tag}`).join(', ')}</dd>
            </>
          )}
        </dl>
        {canary && canary.canaries.length > 0 && (
          <details className="mt-1 text-[11px]">
            <summary className="cursor-pointer text-muted-foreground">
              Liveness checks: {canary.canaries.filter((c) => c.fired).length} of {canary.canaries.length} seen
            </summary>
            <ul className="mt-1 space-y-0.5">
              {canary.canaries.map((c) => {
                const id = c.canary_id ?? c.canaryId ?? '';
                return (
                  <li key={id} className="flex items-center justify-between">
                    <span className="truncate mr-2 font-mono">{id}</span>
                    <span style={{ color: c.fired ? '#10b981' : '#9ca3af' }}>{c.fired ? 'seen' : 'not yet'}</span>
                  </li>
                );
              })}
            </ul>
          </details>
        )}
      </section>
    </div>
  );
};

const Tile: React.FC<{ label: string; value: string; sub: string }> = ({ label, value, sub }) => (
  <div className="rounded bg-white/5 p-2">
    <div className="text-[11px] text-muted-foreground">{label}</div>
    <div className="text-sm font-semibold">{value}</div>
    <div className="text-[11px] text-muted-foreground">{sub}</div>
  </div>
);

export default SwarmObservabilityPanel;
