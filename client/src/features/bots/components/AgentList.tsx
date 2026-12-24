/** One entry per agent: name, state, what it says it is doing, and the node it is working on. */
import React from 'react';
import type { AgentRow } from '../agentRows';
import { stateColour } from '../agentState';
import { useNodeLabels } from '../hooks/useNodeLabels';
import { NodeTarget } from './NodeTarget';
import { DemoBadge } from './DemoBadge';

export interface AgentListProps {
  rows: AgentRow[];
  selectedKey?: string;
  onSelect?: (row: AgentRow) => void;
}

export const AgentList: React.FC<AgentListProps> = ({ rows, selectedKey, onSelect }) => {
  const nodeLabel = useNodeLabels();

  if (rows.length === 0) {
    return (
      <p className="text-xs text-muted-foreground">
        No agents reporting. They appear here when an agent source sends activity or a roster, or while the demo runs.
      </p>
    );
  }

  return (
    <ul className="space-y-1 max-h-56 overflow-y-auto" aria-label="Agents">
      {rows.map((row) => {
        const selected = row.key === selectedKey;
        const { record } = row;
        return (
          <li
            key={row.key}
            data-testid="agent-row"
            className={`rounded border px-1.5 py-1 text-[11px] ${selected ? 'border-primary bg-primary/10' : 'border-transparent bg-white/5'}`}
          >
            <button
              type="button"
              aria-pressed={selected}
              onClick={() => onSelect?.(row)}
              className="flex w-full items-center gap-1.5 rounded text-left focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"
            >
              <span
                aria-hidden="true"
                className="inline-block h-2 w-2 flex-shrink-0 rounded-full"
                style={{ background: stateColour(row.state) }}
              />
              <span className="min-w-0 break-words font-medium">{row.name}</span>
              {row.demo && <DemoBadge />}
              <span className="ml-auto flex-shrink-0 text-muted-foreground">{row.stateText}</span>
            </button>
            {(record || !row.live) && (
              <div className="flex gap-2 pl-3.5 text-[10px] text-muted-foreground">
                {record && <span>{record.type}</span>}
                {record?.health !== undefined && <span>health {record.health.toFixed(0)}%</span>}
                {record?.workload !== undefined && <span>workload {Math.round(record.workload * 100)}%</span>}
                {!row.live && <span title="No activity or state frame in the last minute, so no marker is drawn">no live signal</span>}
              </div>
            )}
            {/* What is said about a page goes only with the page: it can name one that may no longer be read. */}
            {row.intent && (row.targetNodeId === undefined || nodeLabel(row.targetNodeId) !== undefined) && (
              <div data-testid="agent-intent" className="pl-3.5 break-words" title="The intent the agent declared">
                {row.intent}
              </div>
            )}
            {row.targetNodeId !== undefined && (
              <div className="pl-3.5">
                <NodeTarget nodeId={row.targetNodeId} label={nodeLabel(row.targetNodeId)} />
              </div>
            )}
          </li>
        );
      })}
    </ul>
  );
};
