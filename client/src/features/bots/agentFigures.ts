/** The figures of a `/bots/data` record. The server leaves out what its source did not tell. */
import type { BotsAgent } from './types/BotsTypes';

type Figures = Pick<BotsAgent, 'cpuUsage' | 'memoryUsage' | 'health' | 'workload' | 'tokens' | 'age'>;

/** A numeric metadata field, or undefined when the producer did not send a number. */
export function figure(value: string | undefined): number | undefined {
  const n = parseFloat(value ?? '');
  return Number.isFinite(n) ? n : undefined;
}

export function reportedFigures(metadata: Record<string, string | undefined> | undefined): Figures {
  return {
    cpuUsage: figure(metadata?.cpu_usage),
    memoryUsage: figure(metadata?.memory_usage),
    health: figure(metadata?.health),
    workload: figure(metadata?.workload),
    tokens: figure(metadata?.tokens),
    age: figure(metadata?.age),
  };
}
