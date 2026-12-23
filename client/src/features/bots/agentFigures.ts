/**
 * Which of the figures on a `/bots/data` record are the agent's own.
 *
 * The server fills what a producer did not measure with constants and sends them like measurements
 * (nothing on the record says which producer it came from), so the known constants are recognised here:
 *  - `AgentMonitorActor` (Management API tasks) hard-codes health 1.0 and workload 0.8, and gives every
 *    task the whole container's CPU and memory (`task_to_agent_status`);
 *  - the MCP client and `POST /bots/update` fall back to a fixed set (`parse_performance_data`,
 *    `default_*` in `bots_client.rs`).
 * An agent that reports some of the last group and leaves the rest cannot be told apart from here.
 */
import type { BotsAgent } from './types/BotsTypes';

type Figures = Pick<BotsAgent, 'cpuUsage' | 'memoryUsage' | 'health' | 'workload' | 'containerFigures'>;

/** cpu, memory, health, workload of an agent that reported nothing: MCP, then REST. */
const PLACEHOLDERS = [[25, 35, 100, 0.5], [50, 30, 90, 0.7]];

/** Health is 0-100 everywhere else, so 1 is the monitor actor's constant, not a dying agent. */
const MONITOR_HEALTH = 1;

/** A numeric metadata field, or undefined when the producer did not send a number. */
export function figure(value: string | undefined): number | undefined {
  const n = parseFloat(value ?? '');
  return Number.isFinite(n) ? n : undefined;
}

export function reportedFigures(metadata: Record<string, string | undefined> | undefined): Figures {
  const cpuUsage = figure(metadata?.cpu_usage);
  const memoryUsage = figure(metadata?.memory_usage);
  const health = figure(metadata?.health);
  const workload = figure(metadata?.workload);
  if (health === MONITOR_HEALTH) return { cpuUsage, memoryUsage, containerFigures: true };
  const sent = [cpuUsage, memoryUsage, health, workload];
  if (PLACEHOLDERS.some(p => p.every((v, i) => v === sent[i]))) return {};
  return { cpuUsage, memoryUsage, health, workload };
}
