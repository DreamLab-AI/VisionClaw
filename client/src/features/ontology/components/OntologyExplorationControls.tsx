/**
 * Explore controls for the Ontology tab: show or hide the class tree, focus the
 * selected class in the graph, choose which population the server sends, and show
 * inferred edges.
 */

import React, { useCallback } from 'react';
import { Card, CardContent, CardHeader, CardTitle } from '@/features/design-system/components/Card';
import { Button } from '@/features/design-system/components/Button';
import { Switch } from '@/features/design-system/components/Switch';
import { Label } from '@/features/design-system/components/Label';
import { Crosshair, Filter, GitBranch } from 'lucide-react';
import { useOntologyContributionStore } from '../hooks/useOntologyStore';
import { useClassLabel } from '../hooks/useClassLabel';
import { useInferredEdgesStore } from '../store/useInferredEdgesStore';
import { usePopulationStore, POPULATION_LABELS, type Population } from '../store/usePopulationStore';

interface OntologyExplorationControlsProps {
  showClassTree: boolean;
  onShowClassTreeChange: (show: boolean) => void;
  className?: string;
}

const POPULATIONS = Object.keys(POPULATION_LABELS) as Population[];

export function OntologyExplorationControls({
  showClassTree,
  onShowClassTreeChange,
  className,
}: OntologyExplorationControlsProps) {
  const selectedNode = useOntologyContributionStore((s) => s.selectedNode);
  const classLabel = useClassLabel();
  const selectedLabel = selectedNode ? classLabel(selectedNode) : null;

  const showInferred = useInferredEdgesStore((s) => s.showInferred);
  const setShowInferred = useInferredEdgesStore((s) => s.setShowInferred);
  const { population, loading, error, setPopulation } = usePopulationStore();

  // Select the class in the 3D graph through the established search event.
  const handleFocus = useCallback(() => {
    if (!selectedLabel) return;
    window.dispatchEvent(new CustomEvent('visionclaw:search', { detail: { query: selectedLabel } }));
  }, [selectedLabel]);

  const handleOntologyOnly = useCallback(async () => {
    if (await setPopulation('ontology')) handleFocus();
  }, [setPopulation, handleFocus]);

  return (
    <Card className={className} role="region" aria-label="Ontology exploration controls">
      <CardHeader>
        <CardTitle className="flex items-center gap-2">
          <GitBranch className="h-5 w-5" />
          Explore
        </CardTitle>
      </CardHeader>
      <CardContent className="space-y-4">
        <div className="flex items-center justify-between">
          <Label htmlFor="show-class-tree">Show class tree</Label>
          <Switch id="show-class-tree" checked={showClassTree} onCheckedChange={onShowClassTreeChange} />
        </div>

        <div className="space-y-2">
          <p className="text-sm">
            <span className="text-muted-foreground">Selected class: </span>
            <span className="break-words" title={selectedNode ?? undefined}>{selectedLabel ?? 'none'}</span>
          </p>
          <div className="grid grid-cols-2 gap-2">
            <Button variant="outline" size="sm" onClick={handleFocus} disabled={!selectedNode}>
              <Crosshair className="mr-1 h-4 w-4" /> Focus
            </Button>
            <Button
              variant="outline"
              size="sm"
              onClick={handleOntologyOnly}
              disabled={!selectedNode || loading}
              title="Load only the ontology nodes, then focus the selected class"
            >
              <Filter className="mr-1 h-4 w-4" /> Ontology only
            </Button>
          </div>
        </div>

        {/* The server filters, so nodes outside the population are not loaded at all. */}
        <div className="space-y-2">
          <Label>Load nodes from</Label>
          <div className="grid grid-cols-2 gap-1" role="group" aria-label="Graph population">
            {POPULATIONS.map((p) => (
              <Button
                key={p}
                variant={population === p ? 'default' : 'outline'}
                size="sm"
                onClick={() => void setPopulation(p)}
                disabled={loading}
                aria-pressed={population === p}
              >
                {POPULATION_LABELS[p]}
              </Button>
            ))}
          </div>
          {error && <p role="alert" className="text-xs text-red-400">{error}</p>}
        </div>

        {/* Inferred-edge differentiation toggle (ADR-099 D4) */}
        <div className="flex items-center justify-between pt-2 border-t">
          <Label htmlFor="show-inferred">Show inferred edges (dashed amber)</Label>
          <Switch id="show-inferred" checked={showInferred} onCheckedChange={setShowInferred} />
        </div>
      </CardContent>
    </Card>
  );
}

export default OntologyExplorationControls;
