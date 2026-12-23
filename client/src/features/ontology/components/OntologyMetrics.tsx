import React, { useEffect, useState } from 'react';
import { fetchOntologyMetrics, type OntologyMetricsData } from '../services/validationService';

/** Counts of the live ontology, from the server. A failed read says so; it never shows zeros. */
export function OntologyMetrics() {
  const [metrics, setMetrics] = useState<OntologyMetricsData | null>(null);
  const [failed, setFailed] = useState(false);

  useEffect(() => {
    let cancelled = false;
    fetchOntologyMetrics().then(
      (m) => { if (!cancelled) setMetrics(m); },
      () => { if (!cancelled) setFailed(true); },
    );
    return () => { cancelled = true; };
  }, []);

  if (failed) return <p className="text-sm text-muted-foreground">The server did not return the ontology counts.</p>;
  if (!metrics) return <p className="text-sm text-muted-foreground">Loading counts…</p>;

  const rows: Array<[string, string]> = [
    ['Classes', metrics.classCount.toLocaleString()],
    ['Properties', metrics.propertyCount.toLocaleString()],
    ['Axioms', metrics.axiomCount.toLocaleString()],
    ['Deepest level', metrics.maxDepth.toLocaleString()],
    ['Subclasses per class', metrics.averageBranchingFactor.toFixed(1)],
  ];
  return (
    <dl className="grid grid-cols-[1fr_auto] gap-x-4 gap-y-1 text-sm">
      {rows.map(([label, value]) => (
        <React.Fragment key={label}>
          <dt className="text-muted-foreground">{label}</dt>
          <dd className="text-right tabular-nums">{value}</dd>
        </React.Fragment>
      ))}
    </dl>
  );
}
