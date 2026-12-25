
import { createLogger } from '../../../utils/loggerConfig';
import { unifiedApiClient } from '../../../services/api/UnifiedApiClient';
import type { BotsAgent, BotsEdge } from '../types/BotsTypes';
import type { SourceSilence } from '../sourceSilence';
import { PollingPerformanceMonitor } from '../utils/pollingPerformance';

const logger = createLogger('AgentPollingService');

export interface AgentSwarmData {
  nodes: Array<{
    id: number;
    metadataId: string; 
    label: string;
    type?: string; 
    data?: {
      nodeId?: number;
      x?: number;
      y?: number;
      z?: number;
      vx?: number;
      vy?: number;
      vz?: number;
      position?: { x: number; y: number; z: number };
      velocity?: { x: number; y: number; z: number };
    };
    metadata?: {
      agent_type?: string;
      status?: string;
      health?: string;
      cpu_usage?: string;
      memory_usage?: string;
      workload?: string;
      tokens?: string;
      created_at?: string;
      age?: string;
      swarm_id?: string;
      parent_queen_id?: string;
      capabilities?: string;
      did_nostr?: string;
      target_node_id?: string;
      // S5 chain badge keys (server `chain_payments::node_keys`).
      chain_id?: string;
      chain_settled_sats?: string;
      chain_fold_height?: string;
      chain_balance_tier?: string;
      chain_anchor?: string;
      chain_anchor_label?: string;
    };
  }>;
  edges: Array<{
    id: string;
    source: number;
    target: number;
    weight: number;
    /** Server `Edge.edge_type` (camelCase on the wire); `chain_payment` for S5. */
    edgeType?: string;
    metadata?: Record<string, string>;
  }>;
  /** Null unless a source of the roster answered and then stopped; an older server does not say. */
  sourceSilent?: SourceSilence | null;
  metadata?: {
    total_agents: number;
    active_agents: number;
    total_tasks: number;
    completed_tasks: number;
    avg_success_rate: number;
    total_tokens: number;
  };
}

export interface PollingConfig {
  activePollingInterval: number; 
  idlePollingInterval: number;   
  enableSmartPolling: boolean;   
  retryDelay: number;
  maxRetryDelay: number;
}

type PollingCallback = (data: AgentSwarmData) => void;
type ErrorCallback = (error: Error) => void;

export class AgentPollingService {
  private static instance: AgentPollingService;
  private pollingTimer: NodeJS.Timeout | null = null;
  private config: PollingConfig;
  private callbacks: Set<PollingCallback> = new Set();
  private errorCallbacks: Set<ErrorCallback> = new Set();
  private isPolling: boolean = false;
  private lastPollTime: number = 0;
  private lastDataHash: string = '';
  private retryCount: number = 0;
  private currentInterval: number;
  private activityLevel: 'active' | 'idle' = 'idle';
  private lastActivityCheck: number = 0;
  private performanceMonitor: PollingPerformanceMonitor;
  private subscriberCount: number = 0;

  private constructor() {
    this.config = {
      activePollingInterval: 2000,  
      idlePollingInterval: 10000,   
      enableSmartPolling: true,
      retryDelay: 2000,
      maxRetryDelay: 60000
    };
    this.currentInterval = this.config.idlePollingInterval;
    this.performanceMonitor = new PollingPerformanceMonitor();
  }

  public static getInstance(): AgentPollingService {
    if (!AgentPollingService.instance) {
      AgentPollingService.instance = new AgentPollingService();
    }
    return AgentPollingService.instance;
  }

  
  public configure(config: Partial<PollingConfig>): void {
    this.config = { ...this.config, ...config };
    logger.debug('Polling configuration updated:', this.config);
    
    
    if (this.isPolling) {
      this.stop();
      this.start();
    }
  }

  public start(): void {
    this.subscriberCount++;
    if (this.subscriberCount === 1) {
      if (this.isPolling) {
        logger.warn('Polling already active');
        return;
      }
      logger.debug('Starting agent swarm polling');
      this.isPolling = true;
      this.poll();
    } else {
      logger.debug(`Polling subscriber added (count: ${this.subscriberCount})`);
    }
  }

  public stop(): void {
    this.subscriberCount = Math.max(0, this.subscriberCount - 1);
    if (this.subscriberCount === 0) {
      if (this.pollingTimer) {
        clearTimeout(this.pollingTimer);
        this.pollingTimer = null;
      }
      this.isPolling = false;
      logger.debug('Agent swarm polling stopped');
    } else {
      logger.debug(`Polling subscriber removed (count: ${this.subscriberCount})`);
    }
  }

  
  public subscribe(callback: PollingCallback, errorCallback?: ErrorCallback): () => void {
    this.callbacks.add(callback);
    if (errorCallback) {
      this.errorCallbacks.add(errorCallback);
    }

    
    return () => {
      this.callbacks.delete(callback);
      if (errorCallback) {
        this.errorCallbacks.delete(errorCallback);
      }
    };
  }

  
  public async pollNow(): Promise<void> {
    if (!this.isPolling) {
      logger.warn('Cannot poll now - polling is not active');
      return;
    }
    
    
    if (this.pollingTimer) {
      clearTimeout(this.pollingTimer);
      this.pollingTimer = null;
    }
    
    await this.poll();
  }

  
  public getPerformanceMetrics() {
    return this.performanceMonitor.getMetrics();
  }

  
  public resetPerformanceMetrics(): void {
    this.performanceMonitor.reset();
  }

  
  public getStatus() {
    return {
      isPolling: this.isPolling,
      currentInterval: this.currentInterval,
      activityLevel: this.activityLevel,
      lastPollTime: this.lastPollTime,
      retryCount: this.retryCount,
      subscriberCount: this.callbacks.size,
      performance: this.performanceMonitor.getSummary()
    };
  }

  
  private async poll(): Promise<void> {
    if (!this.isPolling) return;

    let delay: number;
    try {
      const startTime = Date.now();

      // Request the agent population only. /api/bots/data is the
      // server's RosterFeed view (agent_roster_feed.rs): agents are never merged into the main graph, so
      // /graph/data?graph_type=agent always returns empty (its PopulationFilter
      // can only match main-graph nodes).
      const raw = await unifiedApiClient.getData<Record<string, unknown>>('/bots/data');
      // The server wraps responses in the accepted! envelope
      // ({success, data:{nodes, edges}, ...}); older builds returned the body
      // bare. Unwrap defensively (envelope.data ?? envelope) — without this the
      // callbacks receive the envelope and read `.nodes` off the wrong level,
      // so the pipeline reports zero agents forever.
      const envelope = raw as unknown as { data?: AgentSwarmData } & AgentSwarmData;
      const data: AgentSwarmData = envelope.data?.nodes ? envelope.data : envelope;
      
      const pollDuration = Date.now() - startTime;
      this.lastPollTime = Date.now();
      this.retryCount = 0; 

      
      const dataHash = this.hashData(data);
      const hasChanged = dataHash !== this.lastDataHash;
      this.lastDataHash = dataHash;
      
      
      this.performanceMonitor.recordPoll(pollDuration, hasChanged);

      
      if (this.config.enableSmartPolling) {
        this.updateActivityLevel(data, hasChanged);
      }

      
      if (hasChanged || Date.now() - this.lastActivityCheck > 10000) {
        logger.debug('Poll completed', {
          duration: pollDuration,
          hasChanged,
          activityLevel: this.activityLevel,
          nodeCount: data.nodes?.length || 0,
          activeAgents: data.metadata?.active_agents || 0
        });
        this.lastActivityCheck = Date.now();
      }

      
      // Every successful poll is delivered, changed or not: the consumer decides what to redraw, and
      // it needs the success itself to clear an earlier error and to see an empty roster.
      this.callbacks.forEach(callback => {
        try {
          callback(data);
        } catch (error) {
          logger.error('Error in polling callback:', error);
        }
      });

      delay = this.currentInterval;
    } catch (error) {
      delay = this.handlePollingError(error as Error);
    }

    this.schedule(delay);
  }

  /** The only place a poll is scheduled: there is never more than one pending timer. */
  private schedule(delay: number): void {
    if (this.pollingTimer) clearTimeout(this.pollingTimer);
    this.pollingTimer = this.isPolling ? setTimeout(() => this.poll(), delay) : null;
  }

  
  private updateActivityLevel(data: AgentSwarmData, hasChanged: boolean): void {
    const activeAgents = data.metadata?.active_agents || 0;
    const totalAgents = data.metadata?.total_agents || 0;
    const activeRatio = totalAgents > 0 ? activeAgents / totalAgents : 0;

    
    const wasActive = this.activityLevel === 'active';
    
    
    
    
    
    if (activeRatio > 0.2 || hasChanged || (data.metadata?.total_tasks || 0) > (data.metadata?.completed_tasks || 0)) {
      this.activityLevel = 'active';
      this.currentInterval = this.config.activePollingInterval;
    } else {
      this.activityLevel = 'idle';
      this.currentInterval = this.config.idlePollingInterval;
    }

    
    if (wasActive !== (this.activityLevel === 'active')) {
      logger.info(`Activity level changed to ${this.activityLevel}, interval: ${this.currentInterval}ms`);
    }
  }

  
  /** Report the failure and say how long to wait. Polling never gives up: a restarted server comes back. */
  private handlePollingError(error: Error): number {
    this.retryCount++;
    logger.error('Polling error:', error, { retryCount: this.retryCount });
    
    this.performanceMonitor.recordError();
    
    this.errorCallbacks.forEach(callback => {
      try {
        callback(error);
      } catch (err) {
        logger.error('Error in error callback:', err);
      }
    });

    return Math.min(this.config.retryDelay * Math.pow(2, this.retryCount - 1), this.config.maxRetryDelay);
  }

  
  private hashData(data: AgentSwarmData): string {
    const relevant = {
      nodeCount: data.nodes?.length || 0,
      edgeCount: data.edges?.length || 0,
      activeAgents: data.metadata?.active_agents || 0,
      totalTasks: data.metadata?.total_tasks || 0,
      completedTasks: data.metadata?.completed_tasks || 0,
      // Structural identity only — positions change every physics tick
      // and must NOT be included or the service stays permanently "active"
      nodeIds: data.nodes?.map(n => n.id).join(','),
      states: data.nodes?.map(n => `${n.metadata?.status}:${n.metadata?.workload}`).join(',')
    };
    return JSON.stringify(relevant);
  }
}

// Export singleton instance
export const agentPollingService = AgentPollingService.getInstance();