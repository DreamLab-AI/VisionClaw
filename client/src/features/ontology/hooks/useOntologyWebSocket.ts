import { useEffect } from 'react';
import { webSocketService } from '../../../store/websocketStore';
import { useOntologyStore } from '../store/useOntologyStore';

/**
 * The server's `ontology_validation_update` (src/actors/ontology_actor.rs). It is
 * flat, with no `data` wrapper, and `violations` is a count: the violations
 * themselves are read from the job's report. Only finished jobs are announced.
 */
interface OntologyValidationMessage {
  type: 'ontology_validation_update';
  status: string;
  jobId?: string;
  ontologyId?: string;
}

export function useOntologyWebSocket() {
  const jobCompleted = useOntologyStore((s) => s.jobCompleted);

  useEffect(
    () =>
      webSocketService.onMessage((message: unknown) => {
        const m = message as Partial<OntologyValidationMessage> | null;
        if (m?.type !== 'ontology_validation_update' || m.status !== 'completed' || !m.jobId) return;
        void jobCompleted(m.jobId, m.ontologyId ?? '');
      }),
    [jobCompleted],
  );
}
