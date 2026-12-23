/**
 * The server's ontology validator (src/handlers/api_handler/ontology/mod.rs).
 *
 * POST /ontology/validate queues a job against an ontology the server has loaded,
 * and GET /ontology/reports/{jobId} returns its report. Validation runs only on an
 * ontology loaded through the API: the live graph is not one of those, so the panel
 * reads the loaded count from GET /ontology/health before it offers the button.
 */
import { unifiedApiClient } from '@/services/api/UnifiedApiClient';

export type ValidationMode = 'quick' | 'full' | 'incremental';

export interface Violation {
  severity: 'error' | 'warning' | 'info';
  rule: string;
  message: string;
  subject?: string;
}

export interface ValidationResult {
  violations: Violation[];
  durationMs: number;
}

/** Replies come as the body or wrapped in the server's `{ success, data }` envelope. */
const unwrap = (body: unknown): Record<string, unknown> => {
  const b = body as { data?: unknown } | null | undefined;
  return ((b?.data ?? b ?? {}) as Record<string, unknown>);
};

/** Queue one validation; resolves with the job id. The client signs the request (NIP-98). */
export async function requestValidation(ontologyId: string, mode: ValidationMode): Promise<string> {
  const res = await unifiedApiClient.post<unknown>('/ontology/validate', { ontologyId, mode });
  const jobId = unwrap(res.data).jobId;
  if (typeof jobId !== 'string' || !jobId) throw new Error('The server sent no job id');
  return jobId;
}

/** The finished report, or null while the job is pending. Throws when the job failed. */
export async function fetchReport(jobId: string): Promise<ValidationResult | null> {
  const res = await unifiedApiClient.get<unknown>(`/ontology/reports/${encodeURIComponent(jobId)}`);
  const report = unwrap(res.data);
  if (report.graph_signature === 'pending') return null;
  const violations = (Array.isArray(report.violations) ? report.violations : []).map((v): Violation => ({
    severity: String(v.severity ?? 'error').toLowerCase() as Violation['severity'],
    rule: String(v.rule ?? ''),
    message: String(v.message ?? ''),
    subject: typeof v.subject === 'string' ? v.subject : undefined,
  }));
  if (report.graph_signature === 'failed') {
    throw new Error(violations[0]?.message || 'The validation job failed on the server');
  }
  return { violations, durationMs: Number(report.duration_ms ?? 0) };
}

/** How many ontologies the validator holds, or null when the server did not say. */
export async function fetchLoadedOntologies(): Promise<number | null> {
  const res = await unifiedApiClient.get<unknown>('/ontology/health');
  const health = unwrap(res.data).health as { loadedOntologies?: unknown } | undefined;
  return typeof health?.loadedOntologies === 'number' ? health.loadedOntologies : null;
}

export interface OntologyMetricsData {
  classCount: number;
  propertyCount: number;
  axiomCount: number;
  maxDepth: number;
  averageBranchingFactor: number;
}

/** Counts of the ontology the graph is drawn from. */
export async function fetchOntologyMetrics(): Promise<OntologyMetricsData> {
  const res = await unifiedApiClient.get<unknown>('/ontology/metrics');
  const m = unwrap(res.data);
  return {
    classCount: Number(m.class_count ?? 0),
    propertyCount: Number(m.property_count ?? 0),
    axiomCount: Number(m.axiom_count ?? 0),
    maxDepth: Number(m.max_depth ?? 0),
    averageBranchingFactor: Number(m.average_branching_factor ?? 0),
  };
}
