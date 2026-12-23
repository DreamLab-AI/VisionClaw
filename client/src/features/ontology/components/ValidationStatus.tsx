import React from 'react';
import { AlertCircle, CheckCircle, Clock, HelpCircle } from 'lucide-react';
import { Badge } from '../../design-system/components/Badge';
import { useOntologyStore } from '../store/useOntologyStore';

const VISIBLE = 50;

/** The last validation's outcome. "Not validated yet" is never shown as valid. */
export function ValidationStatus() {
  const { phase, ontologyId, violations, error, finishedAt } = useOntologyStore();

  const summary = {
    none: { Icon: HelpCircle, text: 'Not validated yet' },
    running: { Icon: Clock, text: `Validating ${ontologyId}…` },
    failed: { Icon: AlertCircle, text: `Validation failed: ${error}` },
    done: violations.length === 0
      ? { Icon: CheckCircle, text: `${ontologyId}: no violations found` }
      : { Icon: AlertCircle, text: `${ontologyId}: ${violations.length} ${violations.length === 1 ? 'violation' : 'violations'}` },
  }[phase];
  const { Icon, text } = summary;

  return (
    <div className="space-y-2">
      <p role="status" className="flex items-start gap-2 text-sm">
        <Icon className="mt-0.5 h-4 w-4 flex-shrink-0" aria-hidden="true" />
        <span className="break-words min-w-0">
          {text}
          {finishedAt && phase !== 'running' && (
            <span className="text-muted-foreground"> ({new Date(finishedAt).toLocaleTimeString()})</span>
          )}
        </span>
      </p>
      {violations.length > 0 && (
        <ul className="space-y-1 max-h-64 overflow-y-auto" aria-label="Violations">
          {violations.slice(0, VISIBLE).map((v, i) => (
            <li key={i} className="rounded border bg-muted/30 px-2 py-1.5 text-xs space-y-1">
              <div className="flex items-center gap-2">
                <Badge variant={v.severity === 'error' ? 'destructive' : 'secondary'}>{v.severity}</Badge>
                <span className="font-medium">{v.rule}</span>
              </div>
              <p>{v.message}</p>
              {v.subject && <code className="break-all text-muted-foreground">{v.subject}</code>}
            </li>
          ))}
          {violations.length > VISIBLE && (
            <li className="text-xs text-muted-foreground">and {violations.length - VISIBLE} more</li>
          )}
        </ul>
      )}
    </div>
  );
}
