import React, { useState, useEffect } from 'react';
import { useBotsData } from '../contexts/BotsDataContext';
import { Card } from '../../design-system/components/Card';
import { Select, SelectTrigger, SelectValue, SelectContent, SelectItem } from '../../design-system/components/Select';
import { Button } from '../../design-system/components/Button';
import { useAgentTargetStore } from '../../../store/agentTargetStore';
import { agentState, agentStateText, isFinishedState, stateColour } from '../agentState';
import { StartAgentForm } from './StartAgentForm';
import { agentWireId } from '../virtualAgents';
import type { BotsAgent } from '../types/BotsTypes';
import { STOPPING_TAKES_EDITOR, useIsViewer } from '../agentOrders';
import { orderStop, settleStopOrders, useStopOrders, type StopOrder } from '../stopOrders';

const TONE: Record<StopOrder['tone'], string> = {
  busy: 'bg-sky-500/10 text-sky-300',
  good: 'bg-emerald-500/10 text-emerald-300',
  unsure: 'bg-amber-500/10 text-amber-300',
  bad: 'bg-red-500/10 text-red-300',
};

const STOP_LABEL: Record<StopOrder['phase'], string> = {
  asking: 'Stopping…',
  told: 'Told to stop',
  open: 'Stop this agent',
  closed: 'Cannot be stopped from here',
};

interface AgentDetailPanelProps {
  className?: string;
  selectedAgentId?: string;
  onAgentSelect?: (agentId: string) => void;
}

export const AgentDetailPanel: React.FC<AgentDetailPanelProps> = ({
  className,
  selectedAgentId,
  onAgentSelect
}) => {
  const { botsData } = useBotsData();
  const [pickedId, setPickedId] = useState<string | undefined>(undefined);
  const isViewer = useIsViewer();
  const orders = useStopOrders();

  // Read from the roster on every render: a held record goes stale, and the agent may have left.
  const agents = botsData?.agents ?? [];
  // The first agent is only the starting choice. It is then held: this panel can stop an agent, so the one it
  // acts on must not change because another left or sorted ahead.
  const currentId = selectedAgentId ?? pickedId ?? agents[0]?.id;
  if (currentId !== undefined && currentId !== pickedId) setPickedId(currentId);
  const selectedAgent: BotsAgent | null = agents.find(a => a.id === currentId) ?? null;
  const wireId = selectedAgent?.wireId;
  const lifecycle = useAgentTargetStore(s => (wireId === undefined ? undefined : s.agents.get(agentWireId(wireId))));
  const state = agentState(lifecycle, selectedAgent ?? undefined);

  const order = selectedAgent ? orders[selectedAgent.id] : undefined;
  const roster = botsData?.agents;
  useEffect(() => { if (roster) settleStopOrders(roster); }, [roster, orders]);

  const handleAgentChange = (value: string) => {
    const agent = botsData?.agents.find(a => a.id === value);
    setPickedId(agent?.id);
    if (onAgentSelect && agent) {
      onAgentSelect(agent.id);
    }
  };

  if (!botsData || !botsData.agents || botsData.agents.length === 0) {
    return (
      <Card className={className}>
        <div className="p-4">
          <h3 className="text-sm font-semibold mb-1">Agent Details</h3>
          <p className="text-xs text-muted-foreground">No agents on the roster.</p>
          <StartAgentForm key="start-agent" />
        </div>
      </Card>
    );
  }

  const formatDuration = (ms: number) => {
    const seconds = Math.floor(ms / 1000);
    const minutes = Math.floor(seconds / 60);
    const hours = Math.floor(minutes / 60);

    if (hours > 0) return `${hours}h ${minutes % 60}m`;
    if (minutes > 0) return `${minutes}m ${seconds % 60}s`;
    return `${seconds}s`;
  };

  return (
    <Card className={className}>
      <div className="p-4">
        <div className="flex flex-col gap-2 mb-3">
          <h3 className="text-sm font-semibold">Agent Details</h3>
          <div className="w-48">
          <Select
            value={selectedAgent?.id || ''}
            onValueChange={handleAgentChange}
          >
            <SelectTrigger>
              <SelectValue placeholder="Select Agent" />
            </SelectTrigger>
            <SelectContent>
              {botsData.agents.map(agent => (
                <SelectItem key={agent.id} value={agent.id}>
                  {agent.name || agent.id} ({agent.type})
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
          </div>
        </div>

        {selectedAgent ? (
          <div className="space-y-4">
            {}
            <div className="flex items-center gap-3">
              <div data-testid="agent-state-dot" aria-hidden="true" className="w-3 h-3 rounded-full" style={{ background: stateColour(state) }} />
              <div className="min-w-0">
                <h4 className="break-words font-semibold">{selectedAgent.name || selectedAgent.id}</h4>
                <p className="text-sm text-muted-foreground">
                  {selectedAgent.type} • {agentStateText(lifecycle, selectedAgent)}
                </p>
              </div>
            </div>

            {}
            {/* Only the figures the producer sent. */}
            <div className="grid grid-cols-2 gap-3">
              {([
                ['Health', selectedAgent.health, '%'],
                ['Success Rate', selectedAgent.successRate, '%'],
                ['CPU Usage', selectedAgent.cpuUsage, '%'],
                // The producers name no unit for memory.
                ['Memory Usage', selectedAgent.memoryUsage, ''],
              ] as Array<[string, number | undefined, string]>).map(([label, value, unit]) => value !== undefined && (
                <div key={label} className="bg-muted rounded p-3">
                  <div className="text-xs text-muted-foreground">{label}</div>
                  <div className="text-lg font-semibold">{value.toFixed(1)}{unit}</div>
                </div>
              ))}
            </div>

            {[selectedAgent.tasksActive, selectedAgent.tasksCompleted, selectedAgent.declaredIntent, selectedAgent.currentTask].some(v => v !== undefined && v !== '') && (
            <div>
              <h5 className="font-semibold text-sm mb-2">Task Activity</h5>
              <div className="space-y-2 text-sm">
                {selectedAgent.tasksActive !== undefined && (
                  <div className="flex justify-between">
                    <span className="text-muted-foreground">Active Tasks:</span>
                    <span className="font-medium">{selectedAgent.tasksActive}</span>
                  </div>
                )}
                {selectedAgent.tasksCompleted !== undefined && (
                  <div className="flex justify-between">
                    <span className="text-muted-foreground">Completed Tasks:</span>
                    <span className="font-medium">{selectedAgent.tasksCompleted}</span>
                  </div>
                )}
                {/* D7 (PRD-023 / ADR-130 register position — pre-action intent
                    legibility): the DECLARED intent, shown before the agent acts,
                    so the operator sees "about to: <declared action>" and not only
                    past activity. Rendered only when the producer declared an
                    intent; absent otherwise (never fabricated). */}
                {selectedAgent.declaredIntent && (
                  <div className="mt-2 p-2 bg-amber-500/10 rounded border border-amber-500/40">
                    <div className="text-xs text-amber-300 font-semibold">Declared Intent</div>
                    <div className="text-sm mt-1">About to: {selectedAgent.declaredIntent}</div>
                  </div>
                )}
                {selectedAgent.currentTask && (
                  <div className="mt-2 p-2 bg-sky-500/10 rounded">
                    <div className="text-xs text-sky-300 font-semibold">Current Task</div>
                    <div className="text-sm mt-1">{selectedAgent.currentTask}</div>
                  </div>
                )}
              </div>
            </div>
            )}

            {}
            {selectedAgent.capabilities && selectedAgent.capabilities.length > 0 && (
              <div>
                <h5 className="font-semibold text-sm mb-2">Capabilities</h5>
                <div className="flex flex-wrap gap-1">
                  {selectedAgent.capabilities.map((cap, index) => (
                    <span
                      key={index}
                      className="text-xs px-2 py-1 bg-sky-500/15 text-sky-300 rounded"
                    >
                      {cap}
                    </span>
                  ))}
                </div>
              </div>
            )}

            {}
            {selectedAgent.tokens !== undefined && (
              <div>
                <h5 className="font-semibold text-sm mb-2">Token Usage</h5>
                <div className="space-y-1 text-sm">
                  <div className="flex justify-between">
                    <span className="text-muted-foreground">Total Tokens:</span>
                    <span className="font-medium">{selectedAgent.tokens.toLocaleString()}</span>
                  </div>
                  {selectedAgent.tokenRate !== undefined && (
                    <div className="flex justify-between">
                      <span className="text-muted-foreground">Token Rate:</span>
                      <span className="font-medium">{selectedAgent.tokenRate.toFixed(1)} tokens/min</span>
                    </div>
                  )}
                </div>
              </div>
            )}

            {}
            {!!(selectedAgent as unknown as Record<string, unknown>).multiAgentId && (
              <div>
                <h5 className="font-semibold text-sm mb-2">Multi-Agent Information</h5>
                <div className="space-y-1 text-sm">
                  <div className="flex justify-between">
                    <span className="text-muted-foreground">Multi-Agent ID:</span>
                    <span className="font-mono text-xs">{String((selectedAgent as unknown as Record<string, unknown>).multiAgentId)}</span>
                  </div>
                  <div className="flex justify-between">
                    <span className="text-muted-foreground">Mode:</span>
                    <span className="font-medium">{selectedAgent.agentMode || 'unknown'}</span>
                  </div>
                  {selectedAgent.parentQueenId && (
                    <div className="flex justify-between">
                      <span className="text-muted-foreground">Parent:</span>
                      <span className="font-mono text-xs">{selectedAgent.parentQueenId}</span>
                    </div>
                  )}
                </div>
              </div>
            )}

            {/* Not offered for a finished agent: there is nothing left to stop. */}
            {!isFinishedState(state) && (
              <div className="space-y-2 border-t border-border pt-3">
                <Button
                  className="w-full"
                  variant="destructive"
                  aria-describedby="stop-agent-note"
                  disabled={isViewer || (order !== undefined && order.phase !== 'open')}
                  onClick={() => void orderStop(selectedAgent.id, selectedAgent.name || selectedAgent.id)}
                >
                  {STOP_LABEL[order?.phase ?? 'open']}
                </Button>
                <p id="stop-agent-note" className="text-xs text-muted-foreground">
                  {isViewer
                    ? STOPPING_TAKES_EDITOR
                    : `Ends the task of ${selectedAgent.name || selectedAgent.id} for good. No other agent is stopped.`}
                </p>
                {order && (
                  <div role="status" className={`p-2 rounded text-xs ${TONE[order.tone]}`}>{order.message}</div>
                )}
              </div>
            )}

            {}
            {selectedAgent.age !== undefined && (
              <div className="pt-3 border-t border-border text-xs text-muted-foreground">
                Agent Age: {formatDuration(selectedAgent.age)}
              </div>
            )}
          </div>
        ) : (
          <p className="text-sm text-muted-foreground">Select an agent to view details</p>
        )}
        <StartAgentForm key="start-agent" />
      </div>
    </Card>
  );
};