import { useState, useEffect, useRef, useCallback, useMemo } from 'react';
import { agentPollingService, AgentSwarmData, PollingConfig } from '../services/AgentPollingService';
import type { BotsAgent, BotsEdge } from '../types/BotsTypes';
import { figure, reportedFigures } from '../agentFigures';
import { rosterStatus } from '../agentState';
import type { SourceSilence } from '../sourceSilence';
import { createLogger } from '../../../utils/loggerConfig';
import { agentTelemetry } from '../../../telemetry/AgentTelemetry';
import { badgeFromNodeMetadata, edgeInfoFromWire } from '../chain/chainPayments';

const logger = createLogger('useAgentPolling');

/**
 * A node is a genuine swarm agent when it carries an `agent_type` in its
 * metadata (the marker `graph_state_actor` writes on the agent→node path) or
 * its node type is `agent`/`bot` (the server population classifier's markers).
 * The poll requests `/bots/data` (the dedicated agent store), but this guard is
 * defensive: pointed at a mixed endpoint, without it every document node would
 * be mapped to a fake `specialist`/`active` agent.
 */
export function isGenuineAgentNode(node: AgentSwarmData['nodes'][number]): boolean {
  if (node.metadata?.agent_type) return true;
  return node.type === 'agent' || node.type === 'bot';
}

/** Transform the agent-population poll response into BotsAgents and edges. */
export function transformAgentData(data: AgentSwarmData): {
  agents: BotsAgent[];
  edges: BotsEdge[];
} {
  const agentNodes = (data.nodes || []).filter(isGenuineAgentNode);

  const nodeIdToAgentId = new Map<number, string>();
  agentNodes.forEach(node => {
    nodeIdToAgentId.set(node.id, node.metadataId || String(node.id));
  });

  const agents = agentNodes.map(node => {
    const agentType = node.metadata?.agent_type || node.type || 'specialist';

    return {
      id: node.metadataId || String(node.id),
      name: node.label || `Agent-${node.id}`,
      type: agentType as BotsAgent['type'],
      status: rosterStatus(node.metadata?.status),
      wireId: node.id,
      ...reportedFigures(node.metadata),
      createdAt: node.metadata?.created_at || undefined,
      targetNodeId: figure(node.metadata?.target_node_id),
      swarmId: node.metadata?.swarm_id,
      parentQueenId: node.metadata?.parent_queen_id,
      capabilities: node.metadata?.capabilities ?
        node.metadata.capabilities.split(',').map(cap => cap.trim()).filter(cap => cap) :
        undefined,
      did_nostr: node.metadata?.did_nostr || undefined,
      chain: badgeFromNodeMetadata(node.metadata),
    } as BotsAgent;
  });

  // Only edges whose endpoints are both agents survive, mirroring the node
  // filter so a stray non-agent edge never fabricates a phantom connection.
  const edges = (data.edges || [])
    .filter(edge => nodeIdToAgentId.has(edge.source) && nodeIdToAgentId.has(edge.target))
    .map(edge => ({
      id: edge.id,
      source: nodeIdToAgentId.get(edge.source) || String(edge.source),
      target: nodeIdToAgentId.get(edge.target) || String(edge.target),
      sourceWireId: edge.source,
      targetWireId: edge.target,
      type: edge.edgeType,
      chainPayment: edgeInfoFromWire(edge.edgeType, edge.metadata),
      dataVolume: edge.weight * 1000,
      messageCount: Math.floor(edge.weight * 10),
      lastMessageTime: Date.now()
    } as BotsEdge));

  return { agents, edges };
}

/** Whether a polled agent differs from the cached one in anything shown. */
export function agentChanged(prev: BotsAgent, next: BotsAgent): boolean {
  return JSON.stringify(prev) !== JSON.stringify(next);
}

/** Whether a polled edge differs from the cached one in anything drawn. */
export function edgeChanged(prev: BotsEdge, next: BotsEdge): boolean {
  return (
    prev.id !== next.id ||
    prev.dataVolume !== next.dataVolume ||
    prev.messageCount !== next.messageCount ||
    prev.type !== next.type ||
    // S5: a payment moving from unsettled to settled must redraw its label.
    JSON.stringify(prev.chainPayment ?? null) !== JSON.stringify(next.chainPayment ?? null)
  );
}

/** Whether the latest poll's list differs from the one held: a departure counts as much as an arrival. */
function listChanged<T>(prev: T[], next: T[], changed: (a: T, b: T) => boolean): boolean {
  return prev.length !== next.length || next.some((item, i) => changed(prev[i], item));
}

export interface UseAgentPollingOptions {
  enabled?: boolean;
  config?: Partial<PollingConfig>;
  onError?: (error: Error) => void;
}

export interface AgentPollingState {
  agents: BotsAgent[];
  edges: BotsEdge[];
  metadata?: {
    totalAgents: number;
    activeAgents: number;
    totalTasks: number;
    completedTasks: number;
    avgSuccessRate: number;
    totalTokens: number;
  };
  isPolling: boolean;
  activityLevel: 'active' | 'idle';
  lastUpdate: number;
  error: Error | null;
  /** A source of the roster that stopped answering: its agents are old. */
  sourceSilent: SourceSilence | null;
}


export function useAgentPolling(options: UseAgentPollingOptions = {}) {
  const { enabled = true, config, onError } = options;
  
  
  // The latest poll's lists. Replaced, never merged: what the server no longer lists is gone.
  const agentsRef = useRef<BotsAgent[]>([]);
  const edgesRef = useRef<BotsEdge[]>([]);
  const lastUpdateRef = useRef<number>(0);
  const failedRef = useRef(false);
  const silentRef = useRef('null');
  
  const [state, setState] = useState<AgentPollingState>({
    agents: [],
    edges: [],
    metadata: undefined,
    isPolling: false,
    activityLevel: 'idle',
    lastUpdate: 0,
    error: null,
    sourceSilent: null
  });


  const updateStateRef = useRef<(data: AgentSwarmData) => void>(undefined);
  updateStateRef.current = (data: AgentSwarmData) => {
    const { agents, edges } = transformAgentData(data);
    const now = Date.now();


    const hasAgentChanges = listChanged(agentsRef.current, agents, agentChanged);
    const hasEdgeChanges = listChanged(edgesRef.current, edges, edgeChanged);
    if (hasAgentChanges) agentsRef.current = agents;
    if (hasEdgeChanges) edgesRef.current = edges;

    const sourceSilent = data.sourceSilent ?? null;
    const silent = JSON.stringify(sourceSilent);
    const hasSilenceChange = silent !== silentRef.current;
    silentRef.current = silent;

    // The first success is published even when empty; so is the first one after a failure.
    if (
      hasAgentChanges || hasEdgeChanges || hasSilenceChange || failedRef.current ||
      lastUpdateRef.current === 0 || now - lastUpdateRef.current > 5000
    ) {
      lastUpdateRef.current = now;
      failedRef.current = false;

      setState(prev => ({
        ...prev,
        agents: agentsRef.current,
        edges: edgesRef.current,
        metadata: data.metadata ? {
          totalAgents: data.metadata.total_agents,
          activeAgents: data.metadata.active_agents,
          totalTasks: data.metadata.total_tasks,
          completedTasks: data.metadata.completed_tasks,
          avgSuccessRate: data.metadata.avg_success_rate,
          totalTokens: data.metadata.total_tokens
        } : undefined,
        lastUpdate: now,
        error: null,
        sourceSilent
      }));

      
      if (hasAgentChanges) {
        agentTelemetry.logAgentAction('polling', 'update', 'agents_changed', {
          agentCount: agents.length,
          activeCount: agents.filter(a => a.status === 'active').length
        });
      }
    }
  };

  
  const updateState = useCallback((data: AgentSwarmData) => {
    updateStateRef.current?.(data);
  }, []);

  
  const handleErrorRef = useRef<(error: Error) => void>(undefined);
  handleErrorRef.current = (error: Error) => {
    logger.error('Polling error:', error);
    failedRef.current = true;
    setState(prev => ({ ...prev, error }));
    onError?.(error);
  };

  const handleError = useCallback((error: Error) => {
    handleErrorRef.current?.(error);
  }, []);

  
  // Compared by value: `configure` restarts the loop, which polls at once, so a caller passing a new but
  // equal object on every render would defeat both the interval and the backoff.
  const configKey = config ? JSON.stringify(config) : '';
  useEffect(() => {
    if (configKey) {
      agentPollingService.configure(JSON.parse(configKey) as Partial<PollingConfig>);
    }
  }, [configKey]);

  
  useEffect(() => {
    if (!enabled) {
      agentPollingService.stop();
      setState(prev => ({ ...prev, isPolling: false }));
      return;
    }

    
    const unsubscribe = agentPollingService.subscribe(updateState, handleError);

    
    agentPollingService.start();
    setState(prev => ({ ...prev, isPolling: true }));

    
    const statusInterval = setInterval(() => {
      const status = agentPollingService.getStatus();
      setState(prev => {
        
        if (prev.isPolling === status.isPolling && prev.activityLevel === status.activityLevel) {
          return prev;
        }
        return {
          ...prev,
          isPolling: status.isPolling,
          activityLevel: status.activityLevel
        };
      });
    }, 2000);

    return () => {
      unsubscribe();
      agentPollingService.stop();
      clearInterval(statusInterval);
    };
  }, [enabled]); 

  
  const result = useMemo(() => ({
    agents: state.agents,
    edges: state.edges,
    metadata: state.metadata,
    isPolling: state.isPolling,
    activityLevel: state.activityLevel,
    lastUpdate: state.lastUpdate,
    error: state.error,
    sourceSilent: state.sourceSilent,
    
    pollNow: () => agentPollingService.pollNow(),
    getStatus: () => agentPollingService.getStatus(),
    configure: (newConfig: Partial<PollingConfig>) => agentPollingService.configure(newConfig)
  }), [state]);

  return result;
}