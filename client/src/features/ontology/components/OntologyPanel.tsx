import React, { useEffect, useState } from 'react';
import { RefreshCw } from 'lucide-react';
import { Card, CardContent, CardHeader, CardTitle } from '../../design-system/components/Card';
import { Button } from '../../design-system/components/Button';
import { Input } from '../../design-system/components/Input';
import { Label } from '../../design-system/components/Label';
import { useSettingsStore } from '../../../store/settingsStore';
import { ValidationStatus } from './ValidationStatus';
import { OntologyMetrics } from './OntologyMetrics';
import { useOntologyStore } from '../store/useOntologyStore';
import { useOntologyWebSocket } from '../hooks/useOntologyWebSocket';
import { fetchLoadedOntologies } from '../services/validationService';

/**
 * Validate, for users who may. The server validates only an ontology that was loaded
 * through its API, and has no route that lists their ids, so the id is typed.
 */
function ValidateControl() {
  const { phase, ontologyId: lastId, validate } = useOntologyStore();
  const [typed, setTyped] = useState<string | null>(null);
  const [loaded, setLoaded] = useState<number | null | undefined>(undefined);
  const id = (typed ?? lastId ?? '').trim();

  useEffect(() => {
    let cancelled = false;
    fetchLoadedOntologies().catch(() => null).then((n) => { if (!cancelled) setLoaded(n); });
    return () => { cancelled = true; };
  }, []);

  const reason =
    loaded === undefined ? 'Checking which ontologies the server has loaded…'
    : loaded === 0 ? 'The server has no ontology loaded for validation. Load one through its API first.'
    : loaded === null ? 'The server did not say how many ontologies are loaded.'
    : `The server has ${loaded} ${loaded === 1 ? 'ontology' : 'ontologies'} loaded for validation. Enter the id it returned on load.`;

  return (
    <form
      className="space-y-2"
      onSubmit={(e) => { e.preventDefault(); if (id) void validate(id); }}
    >
      <Label htmlFor="validate-ontology-id">Ontology id</Label>
      <div className="flex gap-2">
        <Input
          id="validate-ontology-id"
          value={typed ?? lastId ?? ''}
          onChange={(e) => setTyped(e.target.value)}
          disabled={loaded === 0}
          aria-describedby="validate-reason"
        />
        <Button type="submit" variant="outline" disabled={!id || !loaded || phase === 'running'}>
          <RefreshCw className={`w-4 h-4 mr-2 ${phase === 'running' ? 'animate-spin' : ''}`} aria-hidden="true" />
          Validate
        </Button>
      </div>
      <p id="validate-reason" className="text-xs text-muted-foreground">{reason}</p>
    </form>
  );
}

export function OntologyPanel() {
  const canValidate = useSettingsStore((s) => s.isPowerUser);
  useOntologyWebSocket();

  return (
    <div className="space-y-4">
      <Card>
        <CardHeader><CardTitle>Ontology counts</CardTitle></CardHeader>
        <CardContent><OntologyMetrics /></CardContent>
      </Card>
      <Card>
        <CardHeader><CardTitle>Validation</CardTitle></CardHeader>
        <CardContent className="space-y-3">
          {canValidate && <ValidateControl />}
          <ValidationStatus />
        </CardContent>
      </Card>
    </div>
  );
}
