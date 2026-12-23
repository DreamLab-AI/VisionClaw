/** One ontology validation at a time: what was asked, and what the server answered. */
import { create } from 'zustand';
import { fetchReport, requestValidation, type ValidationMode, type Violation } from '../services/validationService';

export type { Violation };

interface OntologyValidationState {
  /** `none`: nothing validated in this session, which is not the same as valid. */
  phase: 'none' | 'running' | 'done' | 'failed';
  ontologyId: string | null;
  /** The id this session last asked for. The server announces other users' jobs too. */
  requestedId: string | null;
  jobId: string | null;
  violations: Violation[];
  error: string | null;
  finishedAt: number | null;

  validate: (ontologyId: string, mode?: ValidationMode) => Promise<void>;
  /** A finished job announced over the socket: this session's own, or another client's. */
  jobCompleted: (jobId: string, ontologyId: string) => Promise<void>;
}

const POLL_MS = 1500;
const GIVE_UP_MS = 2 * 60_000;
const wait = (ms: number) => new Promise<void>((r) => setTimeout(r, ms));
const messageOf = (e: unknown): string => {
  const err = e as { status?: number; message?: string };
  if (err.status === 401) return 'Sign in to validate (authentication required)';
  if (err.status === 403) return 'Your role does not allow validation';
  return err.message || 'The server did not answer';
};

export const useOntologyStore = create<OntologyValidationState>((set, get) => {
  /** Read a job's report and settle the state with it. Returns false while it is pending. */
  const settle = async (jobId: string): Promise<boolean> => {
    const report = await fetchReport(jobId);
    if (!report) return false;
    // A newer request may have replaced this job while its report was in flight.
    if (get().jobId === jobId) {
      set({ phase: 'done', violations: report.violations, error: null, finishedAt: Date.now() });
    }
    return true;
  };

  return {
    phase: 'none',
    ontologyId: null,
    requestedId: null,
    jobId: null,
    violations: [],
    error: null,
    finishedAt: null,

    validate: async (ontologyId, mode = 'full') => {
      if (get().phase === 'running') return;
      set({ phase: 'running', ontologyId, requestedId: ontologyId, jobId: null, violations: [], error: null });
      try {
        const jobId = await requestValidation(ontologyId, mode);
        set({ jobId });
        // The socket usually announces the end first. The poll covers a lost socket,
        // and failures, which the server does not announce.
        for (let waited = 0; waited < GIVE_UP_MS; waited += POLL_MS) {
          await wait(POLL_MS);
          if (get().phase !== 'running' || (await settle(jobId))) return;
        }
        throw new Error('No report after 2 minutes. The job may still finish on the server');
      } catch (e) {
        set({ phase: 'failed', error: messageOf(e), finishedAt: Date.now() });
      }
    },

    jobCompleted: async (jobId, ontologyId) => {
      if (get().jobId === jobId) {
        try {
          await settle(jobId);
        } catch (e) {
          if (get().jobId === jobId) set({ phase: 'failed', error: messageOf(e), finishedAt: Date.now() });
        }
        return;
      }
      if (get().phase === 'running') return;
      // Another client's job. Its name and its violations replace the shown ones
      // together, and a report that cannot be read leaves the shown result alone.
      const before = get();
      const report = await fetchReport(jobId).catch(() => null);
      if (!report || get() !== before) return;
      set({ phase: 'done', jobId, ontologyId, violations: report.violations, error: null, finishedAt: Date.now() });
    },
  };
});
