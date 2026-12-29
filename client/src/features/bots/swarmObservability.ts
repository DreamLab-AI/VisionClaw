// D8 swarm observability (PRD-023 WP-3): pure aggregation of the already-polled
// bots data into the swarm-level summary the AgentOps panel renders.
//
// Renderer-free and DOM-free so the aggregate maths (task success rate, cost,
// topology, health/workload) and the MAST failure-tag extraction are
// unit-testable without React. The panel that renders these is
// `SwarmObservabilityPanel`.

import { isActiveState } from './agentState';
import type { BotsAgent } from './types/BotsTypes';

/** The subset of `BotsData` this module needs (kept structural to avoid a
 *  circular import from BotsDataContext). */
export interface SwarmObservabilityInput {
  agents?: BotsAgent[];
  multiAgentMetrics?: {
    totalAgents?: number;
    activeAgents?: number;
    totalTasks?: number;
    completedTasks?: number;
    avgSuccessRate?: number;
    totalTokens?: number;
  } | null;
  tokenCount?: number;
  // MAST failure tags may ride the metrics blob once the agent runtime emits them
  // (this wave). Structural + optional: rendered only when present.
  mastFailureTags?: Record<string, number> | null;
}

export interface SwarmSummary {
  agentCount: number;
  activeAgents: number;
  // Each figure below is undefined when no producer reports it: unknown is not zero.
  totalTasks?: number;
  completedTasks?: number;
  /** Task success rate, 0–100. */
  successRatePct?: number;
  /** Total tokens — the cost proxy the dashboard surfaces. */
  totalTokens?: number;
  /** Mean agent health, 0–100, over the agents that report it. */
  avgHealthPct?: number;
  /** Mean agent workload, 0–100, over the agents that report it. */
  avgWorkloadPct?: number;
  /** Agent-type → count (the swarm topology). */
  topology: Record<string, number>;
  /** True once the poll has carried at least one live agent. */
  hasLiveData: boolean;
}

function round1(n: number | undefined): number | undefined {
  return n === undefined ? undefined : Math.round(n * 10) / 10;
}

/** The sum of the values actually reported, or undefined when none is. */
function sum(values: Array<number | undefined>): number | undefined {
  const known = values.filter((v): v is number => v !== undefined);
  return known.length ? known.reduce((a, b) => a + b, 0) : undefined;
}

/** Over those that are known; undefined when none is. */
export function mean(values: Array<number | undefined>): number | undefined {
  const total = sum(values);
  return total === undefined ? undefined : total / values.filter((v) => v !== undefined).length;
}

/** Compute the swarm-level summary from the polled bots data. */
export function computeSwarmSummary(input: SwarmObservabilityInput | null | undefined): SwarmSummary {
  const agents = input?.agents ?? [];
  const metrics = input?.multiAgentMetrics ?? undefined;

  const agentCount = agents.length;
  const activeAgents =
    metrics?.activeAgents ??
    agents.filter((a) => isActiveState(a.status)).length;

  const completedTasks = metrics?.completedTasks ?? sum(agents.map((a) => a.tasksCompleted));
  const totalTasks =
    metrics?.totalTasks ?? sum([...agents.map((a) => a.tasksActive), ...agents.map((a) => a.tasksCompleted)]);

  // Prefer the server-supplied success rate; else derive from completed/total.
  const successRatePct =
    metrics?.avgSuccessRate ?? (totalTasks && completedTasks !== undefined ? (completedTasks / totalTasks) * 100 : undefined);

  // `tokenCount` is 0 when the poll carried no token figure at all.
  const totalTokens = metrics?.totalTokens ?? (input?.tokenCount || sum(agents.map((a) => a.tokens)));

  const avgHealthPct = mean(agents.map((a) => a.health));
  const avgWorkloadPct = mean(agents.map((a) => a.workload));

  const topology: Record<string, number> = {};
  for (const a of agents) {
    const t = a.type ?? 'unknown';
    topology[t] = (topology[t] ?? 0) + 1;
  }

  return {
    agentCount,
    activeAgents,
    totalTasks,
    completedTasks,
    successRatePct: round1(successRatePct),
    totalTokens,
    avgHealthPct: round1(avgHealthPct),
    avgWorkloadPct: round1(avgWorkloadPct),
    topology,
    hasLiveData: agentCount > 0,
  };
}

/**
 * Extract MAST (Multi-Agent System failure Taxonomy) failure-tag counts, sorted
 * most-frequent first, or `null` when no such fields are present. The agent runtime emits
 * these this wave; the panel renders the row only when this returns a non-empty
 * result, and hides it otherwise (PRD-023 WP-3: "render if fields present, hide
 * otherwise").
 */
export function extractMastFailureTags(
  input: SwarmObservabilityInput | null | undefined,
): Array<{ tag: string; count: number }> | null {
  const acc: Record<string, number> = {};

  const merge = (bag: unknown) => {
    if (!bag || typeof bag !== 'object') return;
    for (const [tag, count] of Object.entries(bag as Record<string, unknown>)) {
      const n = typeof count === 'number' ? count : Number(count);
      if (Number.isFinite(n) && n > 0) acc[tag] = (acc[tag] ?? 0) + n;
    }
  };

  // Top-level blob, and a per-metrics blob if the agent runtime nests it there.
  merge(input?.mastFailureTags);
  merge((input?.multiAgentMetrics as Record<string, unknown> | undefined)?.mastFailureTags);

  // Per-agent MAST tags, if any agent carries them.
  for (const a of input?.agents ?? []) {
    merge((a as unknown as Record<string, unknown>).mastFailureTags);
  }

  const entries = Object.entries(acc);
  if (entries.length === 0) return null;
  return entries
    .map(([tag, count]) => ({ tag, count }))
    .sort((x, y) => y.count - x.count);
}
