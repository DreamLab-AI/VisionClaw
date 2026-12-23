/**
 * The reasoning report: the triples the server's reasoner has written to
 * `urn:ngm:graph:ontology:inferred` (ADR-099 D3/D4). Read only. The client cannot
 * start a reasoning run, because the server has no route for one (ADR-2066).
 */

import React from 'react';
import { Card, CardContent } from '@/features/design-system/components/Card';
import { Button } from '@/features/design-system/components/Button';
import { Badge } from '@/features/design-system/components/Badge';
import { GitMerge, RefreshCw } from 'lucide-react';
import { useClassLabel } from '../hooks/useClassLabel';
import type { ReasoningReport } from '../services/inferredAxiomsService';

interface InferencePanelProps {
  /** Omitted or empty shows "no inferred axioms yet"; it never fabricates data. */
  report?: ReasoningReport;
  /** True while the report is being (re)fetched. */
  reportLoading?: boolean;
  /** Re-pull the reasoning report from the server. */
  onRefreshReport?: () => void;
}

export function InferencePanel({ report, reportLoading = false, onRefreshReport }: InferencePanelProps) {
  const classLabel = useClassLabel();
  return (
    <Card>
      <CardContent className="pt-4">
        {/* Reasoning report — materialised inferred axioms (ADR-099 D3/D4) */}
        <div role="region" aria-label="Reasoning report">
          <div className="flex items-center justify-between mb-2">
            <h4 className="font-medium flex items-center gap-2">
              <GitMerge className="h-4 w-4" />
              Inferred Axioms
              {report && report.count > 0 && <Badge>{report.count}</Badge>}
            </h4>
            {onRefreshReport && (
              <Button
                variant="ghost"
                size="sm"
                onClick={onRefreshReport}
                disabled={reportLoading}
                aria-label="Refresh reasoning report"
              >
                <RefreshCw className={`h-4 w-4 ${reportLoading ? 'animate-spin' : ''}`} />
              </Button>
            )}
          </div>

          {reportLoading ? (
            <p className="text-sm text-muted-foreground py-4 text-center">Loading inferred axioms…</p>
          ) : !report || report.count === 0 ? (
            <p className="text-sm text-muted-foreground py-4 text-center">
              No inferred axioms materialised yet. Inferences appear here once the reasoner writes to{' '}
              <code className="text-xs">urn:ngm:graph:ontology:inferred</code>.
            </p>
          ) : (
            <>
            {report.partial && (
              <p className="text-xs text-muted-foreground mb-1" role="status">
                Showing {report.triples.length} of {report.count} inferred axioms.
              </p>
            )}
            <ul className="space-y-1 max-h-64 overflow-y-auto" aria-label="Inferred triples">
              {report.triples.map((t, i) => (
                <li
                  key={`${t.subject}-${t.predicate}-${t.object}-${i}`}
                  className="rounded border bg-muted/30 px-2 py-1.5 text-xs flex flex-wrap items-center gap-1"
                >
                  <span className="break-words" title={t.subject}>{classLabel(t.subject)}</span>
                  <span className="text-amber-500 font-medium">{t.predicate}</span>
                  <span className="break-words" title={t.object}>{classLabel(t.object)}</span>
                  {t.justification && (
                    <Badge variant="secondary" className="ml-auto text-[10px]">
                      {t.justification}
                    </Badge>
                  )}
                </li>
              ))}
            </ul>
            </>
          )}
        </div>
      </CardContent>
    </Card>
  );
}
