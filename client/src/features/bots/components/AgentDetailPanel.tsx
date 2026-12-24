import React, { useState, useEffect } from 'react';
import { useBotsData } from '../contexts/BotsDataContext';
import { Card } from '../../design-system/components/Card';
import { Select, SelectTrigger, SelectValue, SelectContent, SelectItem } from '../../design-system/components/Select';
import { Button } from '../../design-system/components/Button';
import { Input } from '../../design-system/components/Input';
import { useAgentTargetStore } from '../../../store/agentTargetStore';
import { agentState, agentStateText, stateColour } from '../agentState';
import { agentWireId } from '../virtualAgents';
import type { BotsAgent } from '../types/BotsTypes';
import { createLogger } from '../../../utils/loggerConfig';
import { sessionEpoch } from '@/services/session';
import { useUnsavedWork } from '@/services/unsavedWork';
import { unifiedApiClient } from '../../../services/api/UnifiedApiClient';

const logger = createLogger('AgentDetailPanel');

// D2 (PRD-023 WP-3) final close — honest capability boundary. The panel sends
// `selectedAgent.id` (a claude-flow swarm agent_id). When the server cannot
// resolve that id to a Management-API task, the agent was spawned OUTSIDE the
// task registry (e.g. an MCP-native claude-flow agent) — and the MCP surface has
// NO terminate verb, so it is genuinely not interruptible from here. The server
// signals this distinctly (HTTP 422, `resolution: "unresolved"`,
// `interruptible: false`); the panel discloses a disabled explanatory state
// instead of spinning a dead retrying button.
const NOT_INTERRUPTIBLE_MESSAGE = 'Externally spawned — not interruptible from here';

/** The server's distinct "no resolvable task" signal, from a 2xx body. */
const bodyIsNotInterruptible = (body: unknown): boolean => {
  if (!body || typeof body !== 'object') return false;
  const b = body as Record<string, unknown>;
  return b.resolution === 'unresolved' || b.interruptible === false;
};

/** The same signal carried on a thrown ApiError (the 422 the client does not retry). */
const errorIsNotInterruptible = (error: unknown): boolean => {
  if (!error || typeof error !== 'object') return false;
  const e = error as { status?: number; data?: unknown };
  return e.status === 422 || bodyIsNotInterruptible(e.data);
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
  const [taskDescription, setTaskDescription] = useState('');
  const [taskStatus, setTaskStatus] = useState<{
    id?: string;
    status: 'idle' | 'submitting' | 'running' | 'completed' | 'error';
    message?: string;
    progress?: number;
  }>({ status: 'idle' });
  // Once handed in, its text stays in the box for a while.
  const handedIn = taskStatus.status === 'submitting' || taskStatus.status === 'running' || taskStatus.status === 'completed';
  useUnsavedWork(taskDescription.trim() && !handedIn ? 'a task for an agent' : null);
  const [taskPriority, setTaskPriority] = useState<'low' | 'medium' | 'high' | 'critical'>('medium');
  const [interruptStatus, setInterruptStatus] = useState<{
    status: 'idle' | 'interrupting' | 'done' | 'error' | 'not-interruptible';
    message?: string;
  }>({ status: 'idle' });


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

  // A newly-selected agent may have a different interruptibility, so clear any
  // disclosed "not interruptible" state when the selection changes.
  useEffect(() => {
    setInterruptStatus({ status: 'idle' });
  }, [selectedAgent?.id]);

  const handleAgentChange = (value: string) => {
    const agent = botsData?.agents.find(a => a.id === value);
    setPickedId(agent?.id);
    if (onAgentSelect && agent) {
      onAgentSelect(agent.id);
    }
  };

  // D2 steering: interrupt/stop the selected agent's current task. `selectedAgent.id`
  // is a claude-flow swarm agent_id — a disjoint namespace from the Management-API
  // task_id the backend stops. It is sent as-is; the server (`interrupt_task` →
  // `InterruptAgentTask`) resolves the id (task_id OR swarm agent_id) to a concrete
  // task_id before issuing the stop, so the interrupt no longer 404s.
  const handleInterrupt = async () => {
    if (!selectedAgent) return;
    // Once disclosed as externally-spawned the control is terminal — do not retry.
    if (interruptStatus.status === 'not-interruptible') return;
    try {
      setInterruptStatus({ status: 'interrupting', message: 'Interrupting agent…' });
      const apiResponse = await unifiedApiClient.post('/bots/interrupt', {
        taskId: selectedAgent.id,
        agentId: selectedAgent.id,
        swarmId: selectedAgent.swarmId || 'default',
      });
      const response = apiResponse.data;
      if (response?.success) {
        setInterruptStatus({ status: 'done', message: response.message || 'Agent interrupted' });
        setTimeout(() => setInterruptStatus({ status: 'idle' }), 3000);
      } else if (bodyIsNotInterruptible(response)) {
        setInterruptStatus({ status: 'not-interruptible', message: NOT_INTERRUPTIBLE_MESSAGE });
      } else {
        setInterruptStatus({ status: 'error', message: response?.error || 'Interrupt failed' });
      }
    } catch (error) {
      // The server returns a DISTINCT 422 for an id with no resolvable task — an
      // externally-spawned / MCP-native agent with no terminate verb on the MCP
      // surface. Disclose the disabled explanatory state on this first failure
      // rather than leaving a dead retrying button (4xx is not retried).
      if (errorIsNotInterruptible(error)) {
        setInterruptStatus({ status: 'not-interruptible', message: NOT_INTERRUPTIBLE_MESSAGE });
        return;
      }
      logger.error('Failed to interrupt agent:', error);
      setInterruptStatus({ status: 'error', message: 'Failed to interrupt agent' });
    }
  };

  if (!botsData || !botsData.agents || botsData.agents.length === 0) {
    return (
      <Card className={className}>
        <div className="p-4">
          <h3 className="text-sm font-semibold mb-1">Agent Details</h3>
          <p className="text-xs text-muted-foreground">No roster agents to steer.</p>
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
                [selectedAgent.containerFigures ? 'Container CPU' : 'CPU Usage', selectedAgent.cpuUsage, '%'],
                // Only the container's memory has a stated unit; the MCP and REST producers name none.
                selectedAgent.containerFigures
                  ? ['Container Memory', selectedAgent.memoryUsage, ' MB']
                  : ['Memory Usage', selectedAgent.memoryUsage, ''],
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

            {}
            <div className="pt-3 border-t border-border">
              <h5 className="font-semibold text-sm mb-2">Submit Task to Swarm</h5>
              <div className="space-y-2">
                <div>
                  <label className="text-xs text-muted-foreground">Task Description</label>
                  <textarea
                    className="w-full mt-1 p-2 text-sm border border-input bg-background rounded resize-none"
                    rows={3}
                    placeholder="Enter task description..."
                    value={taskDescription}
                    onChange={(e) => setTaskDescription(e.target.value)}
                    disabled={taskStatus.status === 'submitting' || taskStatus.status === 'running'}
                  />
                </div>
                <div>
                  <label className="text-xs text-muted-foreground">Priority</label>
                  <select
                    className="w-full mt-1 p-2 text-sm border border-input bg-background rounded"
                    value={taskPriority}
                    onChange={(e) => setTaskPriority(e.target.value as 'low' | 'medium' | 'high' | 'critical')}
                    disabled={taskStatus.status === 'submitting' || taskStatus.status === 'running'}
                  >
                    <option value="low">Low</option>
                    <option value="medium">Medium</option>
                    <option value="high">High</option>
                    <option value="critical">Critical</option>
                  </select>
                </div>
                <Button
                  className="w-full"
                  variant={taskStatus.status === 'error' ? 'destructive' : 'default'}
                  disabled={!taskDescription.trim() || taskStatus.status === 'submitting' || taskStatus.status === 'running'}
                  onClick={async () => {
                    try {
                      setTaskStatus({ status: 'submitting', message: 'Submitting task to swarm...' });

                      const apiResponse = await unifiedApiClient.post('/bots/submit-task', {
                        task: taskDescription,
                        priority: taskPriority,
                        strategy: 'adaptive',
                        swarmId: selectedAgent.swarmId || 'default'
                      });
                      const response = apiResponse.data;

                      if (response.taskId) {
                        setTaskStatus({
                          id: response.taskId,
                          status: 'running',
                          message: `Task ${response.taskId} submitted successfully`,
                          progress: 0
                        });

                        
                        const epoch = sessionEpoch();
                        const pollInterval = setInterval(async () => {
                          if (epoch !== sessionEpoch()) { clearInterval(pollInterval); return; }
                          try {
                            const statusApiResponse = await unifiedApiClient.get(`/bots/task-status/${response.taskId}`);
                            const statusRes = statusApiResponse.data;

                            if (statusRes.status === 'completed') {
                              setTaskStatus({
                                id: response.taskId,
                                status: 'completed',
                                message: 'Task completed successfully',
                                progress: 100
                              });
                              clearInterval(pollInterval);
                              
                              setTimeout(() => {
                                setTaskDescription('');
                                setTaskStatus({ status: 'idle' });
                              }, 3000);
                            } else if (statusRes.status === 'error' || statusRes.status === 'failed') {
                              setTaskStatus({
                                id: response.taskId,
                                status: 'error',
                                message: statusRes.error || 'Task failed',
                                progress: statusRes.progress || 0
                              });
                              clearInterval(pollInterval);
                            } else {
                              setTaskStatus({
                                id: response.taskId,
                                status: 'running',
                                message: statusRes.message || 'Task in progress...',
                                progress: statusRes.progress || 0
                              });
                            }
                          } catch (error) {
                            logger.error('Failed to poll task status:', error);
                            clearInterval(pollInterval);
                          }
                        }, 2000); 

                        
                        setTimeout(() => clearInterval(pollInterval), 300000);
                      } else {
                        setTaskStatus({
                          status: 'error',
                          message: response.error || 'Failed to submit task'
                        });
                      }
                    } catch (error) {
                      logger.error('Failed to submit task:', error);
                      setTaskStatus({
                        status: 'error',
                        message: 'Failed to submit task to swarm'
                      });
                    }
                  }}
                >
                  {taskStatus.status === 'submitting' ? 'Submitting...' :
                   taskStatus.status === 'running' ? `Running... ${taskStatus.progress || 0}%` :
                   taskStatus.status === 'completed' ? 'Completed!' :
                   taskStatus.status === 'error' ? 'Retry Task' :
                   'Submit Task'}
                </Button>

                {/* D2 interrupt/stop control. Disabled while interrupting, and
                    terminally disabled once the server discloses the agent is
                    externally spawned (not interruptible from here). */}
                <Button
                  className="w-full"
                  variant="destructive"
                  disabled={interruptStatus.status === 'interrupting' || interruptStatus.status === 'not-interruptible'}
                  onClick={handleInterrupt}
                >
                  {interruptStatus.status === 'interrupting' ? 'Interrupting…' :
                   interruptStatus.status === 'done' ? 'Interrupted' :
                   interruptStatus.status === 'not-interruptible' ? 'Not interruptible' :
                   'Interrupt / Stop Agent'}
                </Button>

                {interruptStatus.message && (
                  <div className={`p-2 rounded text-xs ${
                    interruptStatus.status === 'error' ? 'bg-red-500/10 text-red-300' :
                    interruptStatus.status === 'not-interruptible' ? 'bg-amber-500/10 text-amber-300' :
                    interruptStatus.status === 'done' ? 'bg-emerald-500/10 text-emerald-300' :
                    'bg-sky-500/10 text-sky-300'
                  }`}>
                    {interruptStatus.message}
                  </div>
                )}

                {}
                {taskStatus.message && (
                  <div className={`p-2 rounded text-xs ${
                    taskStatus.status === 'error' ? 'bg-red-500/10 text-red-300' :
                    taskStatus.status === 'completed' ? 'bg-emerald-500/10 text-emerald-300' :
                    taskStatus.status === 'running' || taskStatus.status === 'submitting' ? 'bg-sky-500/10 text-sky-300' :
                    'bg-muted text-muted-foreground'
                  }`}>
                    {taskStatus.message}
                    {taskStatus.id && (
                      <div className="font-mono text-xs opacity-75 mt-1">
                        Task ID: {taskStatus.id}
                      </div>
                    )}
                    {taskStatus.status === 'running' && taskStatus.progress !== undefined && (
                      <div className="mt-2">
                        <div className="w-full bg-muted rounded-full h-1.5">
                          <div
                            className="bg-sky-500/100 h-1.5 rounded-full transition-all duration-300"
                            style={{ width: `${taskStatus.progress}%` }}
                          />
                        </div>
                      </div>
                    )}
                  </div>
                )}
              </div>
            </div>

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
      </div>
    </Card>
  );
};