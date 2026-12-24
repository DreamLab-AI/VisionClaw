import { createLogger, createErrorMetadata } from '../../../utils/loggerConfig';
import { debugState } from '../../../utils/clientDebugState';
import { useSettingsStore } from '../../../store/settingsStore';
import { endSession, refusalOf, sessionEpoch, sessionRefused } from '../../../services/session';
import { restNodeFilterSnapshot } from '../../../store/websocket/filterSync';
import { doubtMark, settleDoubt } from '../../../store/websocket/graphDoubt';
import type { WebSocketAdapter } from '../../../store/websocketStore';
import { graphWorkerProxy } from './graphWorkerProxy';
import type { GraphData, Node, Edge } from './graphWorkerProxy';
import { useWorkerErrorStore } from '../../../store/workerErrorStore';
import {
  describeLoadFailure, graphNotReadyCode, setGraphLoadStatus, STORED_GRAPH_FAILED, WAITING_NEEDS_SIGNER, type GraphNotReady,
} from './graphLoadStatus';
import { waitForWorkerReady } from './dataManager/workerWait';

// Sub-modules
import { ensureNodeHasValidPosition, validateNodeMappings, dropLinkedPageStubs } from './dataManager/nodeUtils';
import { buildNodeIdMaps, upsertNodeIdEntry, setDataAndNotify, topologyHash } from './dataManager/topology';
import { ListenerRegistry } from './dataManager/listeners';
import type { GraphType } from '../types/graphTypes';
import { fetchGraphData, scheduleEmptyDataRetry, type FetchedGraph, type GraphTypeFilter } from './dataManager/restClient';
import { handleBinaryFrame } from './dataManager/wsClient';
import { mayAskUnprompted } from './dataManager/mayAsk';
import { LayoutFollow, LAYOUT_PLACED_EVENT } from './dataManager/layoutFollow';

// Re-export types for backward compat
export type { Node, Edge, GraphData, NodeMetadata } from './graphWorkerProxy';
export type GraphNode = Node;

const logger = createLogger('GraphDataManager');

/** The server's Retry-After while its stored graph is loading. */
const SERVER_LOADING_POLL_MS = 5000;

/** Shortest and longest time between topology refetches for unknown nodes in the stream. */
const UNKNOWN_NODES_COOLDOWN_MS = 30_000;
const UNKNOWN_NODES_MAX_WAIT_MS = 600_000;

class GraphDataManager {
  private static instance: GraphDataManager;

  // ── WebSocket / binary ──────────────────────────────────────────────────
  public webSocketService: WebSocketAdapter | null = null;
  private lastBinaryUpdateTime: number = 0;

  // ── Listeners (ADR-03 D5) ───────────────────────────────────────────────
  private listenerRegistry = new ListenerRegistry();

  // ── Topology cache (ADR-03 D5) ─────────────────────────────────────────
  private lastGraphData:     GraphData | null = null;
  private lastGraphDataHash: string | null    = null;
  private graphVersion:      number           = 0;

  // ── Node ID maps ────────────────────────────────────────────────────────
  public  nodeIdMap:        Map<string, number> = new Map();
  private reverseNodeIdMap: Map<number, string> = new Map();

  // ── Worker / graph type ─────────────────────────────────────────────────
  private workerInitialized: boolean = false;
  private graphType: 'knowledge' | 'visionclaw' = 'knowledge';
  // Server-side population filter (PRD-018 WS-4). null/'all' = whole graph.
  private graphTypeFilter: GraphTypeFilter = null;
  private workerUnsubscribers: Array<() => void> = [];

  // ── Empty-graph retry timer (T6) ────────────────────────────────────────
  private retryTimeout: number | null = null;

  // REST topology authority (startup race). While a REST `/graph/data` load
  // is in flight, a server-pushed WS graph load must neither seed nor replace
  // the topology: the connect-time push is capped (INITIAL_NODE_LIMIT_DEFAULT)
  // and would leave the full binary stream full of unknown ids until REST
  // lands. The latest such load is held here and resolved when REST settles.
  private readonly restLoads = new Set<number>();
  private heldServerLoad: { data: GraphData; isFilterResponse: boolean; number: number } | null = null;

  // Every load has a number: a REST load from when it is asked for, a server load from when it
  // arrives. An answer with a lower number than the graph held is older than it and is left out.
  private lastLoad: number = 0;
  private appliedLoad: number = 0;

  /** Next look at a server that was still loading its stored graph. */
  private serverLoadingPoll: number | null = null;

  private updateCount: number = 0;

  /** Asks for the positions again while no stream brings them (ADR-2251). */
  private readonly layoutFollow = new LayoutFollow({
    streamLive: () => this.webSocketService?.isReady() ?? true,
    mayAsk: mayAskUnprompted,
    ask: () => this.requestGraph(true),
    place: nodes => this.placeKnownNodes(nodes),
  });

  // ── Unknown-node refetch state (see refetchForUnknownNodes) ────────────
  private unknownNodesWait: number = UNKNOWN_NODES_COOLDOWN_MS;
  private lastUnknownNodesRefetch: number = -Infinity;
  private unknownNodesTimer: number | null = null;

  private constructor() {
    this.waitForWorker();
  }

  // ── Worker initialisation ─────────────────────────────────────────────

  private async waitForWorker(): Promise<void> {
    try {
      if (debugState.isEnabled()) logger.debug('Waiting for worker to be ready...');

      // The worker is started after sign-in; the clock runs from that request,
      // not from this constructor (which runs on the sign-in screen).
      const outcome = await waitForWorkerReady(graphWorkerProxy, {
        pollMs: 10,
        readyTimeoutMs: 12_000,
      });

      if (outcome === 'timeout') {
        logger.warn('Graph worker proxy not ready 12 seconds after initialisation was requested');
        this.workerInitialized = false;
        useWorkerErrorStore.getState().setWorkerError(
          'The graph visualization worker failed to initialize.',
          'Worker initialization timed out after 12 seconds. Click retry to attempt reinitialization.',
        );
        return;
      }

      this.workerInitialized = true;
      if (debugState.isEnabled()) logger.info('Worker is ready!');
      this.setupWorkerListeners();
      if (debugState.isEnabled()) logger.info('Graph worker proxy is ready');
    } catch (error) {
      logger.error('Failed to wait for graph worker proxy:', createErrorMetadata(error));
      this.workerInitialized = false;
    }
  }

  private setupWorkerListeners(): void {
    // ADR-03 D7: worker no longer emits graph-data or position-update events.
    // Retained as a no-op for legacy call paths (e.g. ensureWorkerReady).
    this.workerUnsubscribers.forEach(unsub => unsub());
    this.workerUnsubscribers = [];
  }

  public static getInstance(): GraphDataManager {
    if (!GraphDataManager.instance) {
      GraphDataManager.instance = new GraphDataManager();
    }
    return GraphDataManager.instance;
  }

  // ── Public accessors ──────────────────────────────────────────────────

  public get reverseNodeIds(): Map<number, string> {
    return this.reverseNodeIdMap;
  }

  /** Always returns null — worker data is async-only. Callers should use fallback positioning. */
  public getCachedGraphData(): GraphData | null {
    return null;
  }

  /** Public read-only accessor for the cached topology (ADR-03 D5). */
  public getLastGraphData(): GraphData | null {
    return this.lastGraphData;
  }

  public async ensureWorkerReady(): Promise<boolean> {
    if (this.workerInitialized) return true;

    if (debugState.isEnabled()) logger.debug('ensureWorkerReady called, checking worker status...');

    if (graphWorkerProxy.isReady()) {
      this.workerInitialized = true;
      this.setupWorkerListeners();
      if (debugState.isEnabled()) logger.info('Worker is now ready (late initialization)');
      return true;
    }

    for (let i = 0; i < 100; i++) {
      await new Promise(resolve => setTimeout(resolve, 10));
      if (graphWorkerProxy.isReady()) {
        this.workerInitialized = true;
        this.setupWorkerListeners();
        if (debugState.isEnabled()) logger.info('Worker became ready after additional wait');
        return true;
      }
    }

    logger.warn('Worker still not ready after ensureWorkerReady');
    return false;
  }

  // ── Configuration ─────────────────────────────────────────────────────

  public setWebSocketService(service: WebSocketAdapter): void {
    this.webSocketService = service;
    if (debugState.isDataDebugEnabled()) logger.debug('WebSocket service set');
  }

  // Send-side API: only the current vocabulary (ADR-2115 retired `logseq`).
  public setGraphType(type: GraphType): void {
    this.graphType = type;
    if (debugState.isEnabled()) logger.info(`Graph type set to: ${this.graphType}`);
  }

  public getGraphType(): 'knowledge' | 'visionclaw' {
    return this.graphType;
  }

  /**
   * Set the server-side population filter (PRD-018 WS-4). When set to a concrete
   * population the next `fetchInitialData` sends `?graph_type=` so only that
   * subset is transferred instead of the whole graph. `null`/`'all'` clears it.
   */
  public setGraphTypeFilter(filter: GraphTypeFilter): void {
    this.graphTypeFilter = filter;
    if (debugState.isEnabled()) logger.info(`Graph type filter set to: ${filter ?? 'all'}`);
  }

  public getGraphTypeFilter(): GraphTypeFilter {
    return this.graphTypeFilter;
  }

  // ── REST data fetch ───────────────────────────────────────────────────

  public async fetchInitialData(): Promise<GraphData> {
    const refused = sessionRefused();
    if (refused !== null) throw Object.assign(new Error('The server refused this person the graph'), { status: refused });
    const load = ++this.lastLoad;
    this.restLoads.add(load);
    this.layoutFollow.pause();
    this.stopServerLoadingPoll();
    if (this.nodeIdMap.size === 0) setGraphLoadStatus({ phase: 'loading' });
    let failure: { error: unknown } | null = null;
    const mark = doubtMark();
    try {
      const data = await this._fetchInitialDataInner(load);
      settleDoubt(mark);
      return data;
    } catch (error) {
      failure = { error };
      throw error;
    } finally {
      // False when the person has changed since: the load was theirs, and so was its outcome.
      if (this.restLoads.delete(load) && this.restLoads.size === 0) {
        await this.resolveHeldServerLoad(failure === null);
        this.settleLoadStatus(failure);
        // The graph on screen is the one from before: go on following it.
        if (failure) this.layoutFollow.resume();
      }
    }
  }

  /** A failure is reported only when it leaves nothing on screen. */
  private settleLoadStatus(failure: { error: unknown } | null): void {
    const serverLoading = failure !== null && graphNotReadyCode(failure.error) === 'graph_loading';
    if (serverLoading) this.pollLoadingServer();
    if (this.nodeIdMap.size > 0) setGraphLoadStatus({ phase: 'ready' });
    else if (serverLoading) setGraphLoadStatus({ phase: 'server-loading' });
    else if (failure) setGraphLoadStatus({ phase: 'failed', reason: describeLoadFailure(failure.error) });
    else setGraphLoadStatus({ phase: 'empty' });
  }

  private pollLoadingServer(): void {
    this.stopServerLoadingPoll();
    this.serverLoadingPoll = window.setTimeout(() => {
      this.serverLoadingPoll = null;
      if (!mayAskUnprompted()) {
        if (this.nodeIdMap.size === 0) setGraphLoadStatus({ phase: 'failed', reason: WAITING_NEEDS_SIGNER });
        return;
      }
      this.fetchInitialData().catch(err => logger.warn('Graph load after waiting failed:', createErrorMetadata(err)));
    }, SERVER_LOADING_POLL_MS);
  }

  private stopServerLoadingPoll(): void {
    if (this.serverLoadingPoll !== null) window.clearTimeout(this.serverLoadingPoll);
    this.serverLoadingPoll = null;
  }

  /** The socket's word on the stored graph. A REST load in flight brings its own answer. */
  public noteServerLoadState(state: GraphNotReady): void {
    if (this.nodeIdMap.size > 0 || this.isRestLoadInFlight()) return;
    if (state === 'graph_loading') {
      setGraphLoadStatus({ phase: 'server-loading' });
      this.pollLoadingServer();
    } else {
      this.noteServerLoadError(STORED_GRAPH_FAILED);
    }
  }

  /** The server could not answer a request for the graph. Matters only when none is held. */
  public noteServerLoadError(reason: string): void {
    if (this.nodeIdMap.size > 0 || this.isRestLoadInFlight()) return;
    setGraphLoadStatus({ phase: 'failed', reason });
  }

  /**
   * `positionsOnly` asks to move the nodes already held: no edges or metadata, and neither the
   * population nor the node filter, which could leave out some of them and strand those in place.
   */
  private requestGraph(positionsOnly = false): Promise<FetchedGraph> {
    // Drop linked_page stubs at source unless the user has opted to include
    // them — mirrors the ingestion gate in setGraphData and the server param.
    const includeLinkedPages =
      useSettingsStore.getState().settings?.nodeFilter?.includeLinkedPages ?? false;
    const epoch = sessionEpoch();
    return fetchGraphData(
      this.graphType,
      positionsOnly ? null : this.graphTypeFilter,
      !includeLinkedPages,
      positionsOnly ? null : restNodeFilterSnapshot(),
      positionsOnly,
    ).catch((error: unknown) => {
      const status = refusalOf(error);
      // What is on screen may no longer be read by the person before it.
      if (status !== null && epoch === sessionEpoch()) {
        endSession(status);
        setGraphLoadStatus({ phase: 'failed', reason: describeLoadFailure(error), refused: true });
      }
      throw error;
    });
  }

  /**
   * Move the nodes held here to where `nodes` puts them, and change nothing else: the user may have
   * expanded or narrowed the graph since. The label guards against ids renumbered by a restart.
   */
  private async placeKnownNodes(nodes: Node[]): Promise<void> {
    const labels = new Map(this.lastGraphData?.nodes.map(n => [n.id, n.label]));
    const known = nodes.filter(n => labels.has(n.id) && labels.get(n.id) === n.label);
    if (known.length === 0) return;
    const positions = new Float32Array(known.length * 3);
    known.forEach(({ position: p }, i) => positions.set([p.x, p.y, p.z], i * 3));
    await graphWorkerProxy.placeNodes(known.map(n => n.id), positions);
    window.dispatchEvent(new Event(LAYOUT_PLACED_EVENT));
  }

  private async _fetchInitialDataInner(load: number): Promise<GraphData> {
    const { settlement, ...validatedData } = await this.requestGraph();
    if (load < this.appliedLoad) {
      logger.info('Leaving out an answer older than the graph held');
      return this.lastGraphData ?? { nodes: [], edges: [] };
    }
    this.appliedLoad = load;

    const heldBefore = (this.lastGraphData?.nodes.length ?? 0) > 0;
    await this.setGraphData(validatedData);
    // The worker keeps the positions of nodes it already holds; without the stream only this
    // answer can move them (a retry or a population change).
    if (heldBefore && !(this.webSocketService?.isReady() ?? true)) await this.placeKnownNodes(validatedData.nodes);
    this.layoutFollow.start({ ...validatedData, settlement });

    const currentData = this.lastGraphData ?? validatedData;
    if (debugState.isEnabled()) logger.info(`Graph data loaded: ${currentData.nodes.length} nodes`);

    // T6 fix: backend is up but Oxigraph is empty. Schedule periodic re-fetches.
    if (currentData.nodes.length === 0) {
      const epoch = sessionEpoch();
      scheduleEmptyDataRetry(
        1,
        this.retryTimeout,
        () => this.fetchInitialData(),
        handle => { this.retryTimeout = handle; },
        this.graphTypeFilter,
        () => epoch === sessionEpoch() && mayAskUnprompted(),
      );
    }

    return currentData;
  }

  /** True while a REST `/graph/data` load is in flight. */
  public isRestLoadInFlight(): boolean {
    return this.restLoads.size > 0;
  }

  /**
   * Offer a server-pushed graph load (WS `initialGraphLoad`). Applied at once
   * when no REST load is in flight; otherwise held (latest wins) until REST
   * settles, then dropped on REST success unless it answers our own
   * filter_update (a narrowing of REST), and applied on REST failure.
   */
  public async offerServerGraphLoad(
    data: GraphData,
    opts: { isFilterResponse: boolean },
  ): Promise<'applied' | 'deferred'> {
    const number = ++this.lastLoad;
    if (this.isRestLoadInFlight()) {
      this.heldServerLoad = { data, isFilterResponse: opts.isFilterResponse, number };
      logger.info(
        `Holding server graph load (${data.nodes.length} nodes, filterResponse=${opts.isFilterResponse}) ` +
        'until the in-flight REST load settles',
      );
      return 'deferred';
    }
    this.appliedLoad = number;
    await this.setGraphData(data);
    return 'applied';
  }

  private async resolveHeldServerLoad(restSucceeded: boolean): Promise<void> {
    const held = this.heldServerLoad;
    this.heldServerLoad = null;
    if (!held) return;
    if (restSucceeded && !held.isFilterResponse) {
      logger.info(`Dropping held server graph load (${held.data.nodes.length} nodes): REST topology is authoritative`);
      return;
    }
    if (held.number < this.appliedLoad) return;
    this.appliedLoad = held.number;
    try {
      await this.setGraphData(held.data);
    } catch (err) {
      logger.warn('Failed to apply held server graph load:', createErrorMetadata(err));
    }
  }

  // ── Topology management ───────────────────────────────────────────────

  public async setGraphData(data: GraphData): Promise<void> {
    this.graphVersion++;
    if (debugState.isEnabled()) {
      logger.info(`Setting ${this.graphType} graph data: ${data.nodes.length} nodes, ${data.edges.length} edges`);
    }

    const storeState = useSettingsStore.getState();
    const includeLinkedPages = storeState.settings?.nodeFilter?.includeLinkedPages ?? false;

    // Population gate (ingestion): drop linked_page wikilink-stub nodes before
    // they reach the worker/topology/render pipeline. This is the dominant
    // node-count reduction — ~14.7k of 17.1k nodes are linked_page stubs that
    // the render gate already hides; dropping them here removes the worker and
    // edge-buffer churn that otherwise blocks the constrained sidecar.
    const gatedData = dropLinkedPageStubs(data, includeLinkedPages);

    let validatedData = gatedData;

    if (gatedData && gatedData.nodes) {
      validatedData = {
        ...gatedData,
        nodes: gatedData.nodes.map(node => ensureNodeHasValidPosition(node)),
      };

      if (debugState.isEnabled()) logger.info(`Validated ${validatedData.nodes.length} nodes with positions`);
    } else {
      validatedData = { nodes: [], edges: data?.edges || [] };
      logger.warn('Initialized with empty graph data');
    }

    buildNodeIdMaps(validatedData.nodes, this.nodeIdMap, this.reverseNodeIdMap);
    // While a REST load is in flight an empty graph is not yet the answer.
    if (validatedData.nodes.length > 0) setGraphLoadStatus({ phase: 'ready' });
    else if (!this.isRestLoadInFlight()) setGraphLoadStatus({ phase: 'empty' });

    // ADR-03 D5: single cached delivery path
    setDataAndNotify(
      validatedData,
      this.lastGraphDataHash,
      this.listenerRegistry.graphDataSet,
      (data, hash) => {
        this.lastGraphData     = data;
        this.lastGraphDataHash = hash;
      },
    );

    // ADR-03 D7: deliver topology to worker for binary frame resolution
    if (graphWorkerProxy.isReady()) {
      try {
        await graphWorkerProxy.setGraphTopology(validatedData);
      } catch (err) {
        logger.warn('Failed to deliver topology to worker:', createErrorMetadata(err));
      }
    }

    if (debugState.isDataDebugEnabled()) {
      logger.debug(`Graph data updated: ${validatedData.nodes.length} nodes, ${validatedData.edges.length} edges`);
    }
  }

  /**
   * The person has changed: forget their graph, what was planned for it and what is still on its way.
   * The listeners stay. The graph is gone from here when this returns, before the first await.
   */
  public endSession(): void {
    this.layoutFollow.stop();
    this.heldServerLoad = null;
    this.restLoads.clear();
    this.appliedLoad = ++this.lastLoad;
    this.graphTypeFilter = null;
    this.stopServerLoadingPoll();
    this.stopUnknownNodesRefetch();
    if (this.retryTimeout !== null) window.clearTimeout(this.retryTimeout);
    this.retryTimeout = null;
    void this.setGraphData({ nodes: [], edges: [] });
    setGraphLoadStatus({ phase: 'idle' });
  }

  private stopUnknownNodesRefetch(): void {
    if (this.unknownNodesTimer !== null) window.clearTimeout(this.unknownNodesTimer);
    this.unknownNodesTimer = null;
    this.lastUnknownNodesRefetch = -Infinity;
    this.unknownNodesWait = UNKNOWN_NODES_COOLDOWN_MS;
  }

  /** Changes on every load, edit or clearing of the graph, even one that turns out identical. */
  public getGraphVersion(): number {
    return this.graphVersion;
  }

  // ── Graph queries ─────────────────────────────────────────────────────

  public async getGraphData(): Promise<GraphData> {
    return this.lastGraphData ?? { nodes: [], edges: [] };
  }

  public async getVisibleNodes(): Promise<Node[]> {
    return this.lastGraphData?.nodes ?? [];
  }

  // ── Mutation helpers ──────────────────────────────────────────────────

  public async addNode(node: Node): Promise<void> {
    upsertNodeIdEntry(node, this.nodeIdMap, this.reverseNodeIdMap);
    const current = this.lastGraphData ?? { nodes: [], edges: [] };
    await this.setGraphData({
      nodes: [...current.nodes.filter(n => n.id !== node.id), node],
      edges: current.edges,
    });
  }

  public async addEdge(edge: Edge): Promise<void> {
    const current = this.lastGraphData ?? { nodes: [], edges: [] };
    const edges = [...current.edges];
    const idx = edges.findIndex(e => e.id === edge.id);
    if (idx >= 0) edges[idx] = { ...edges[idx], ...edge };
    else edges.push(edge);
    await this.setGraphData({ nodes: current.nodes, edges });
  }

  /**
   * Additive expansion merge (Graph2VR desktop migration). Merges freshly
   * fetched nodes/edges into the current graph WITHOUT re-laying-out the
   * existing population: every existing node object is preserved verbatim (its
   * live position, metadata, and worker index stay put), and only genuinely new
   * nodes are appended. New nodes are seeded near the anchor so physics settles
   * just the additions instead of teleporting them from the origin.
   *
   * Id-type discipline (a known trap here): expansion payload ids are numeric
   * u32; every comparison and map key is String()-coerced to match the
   * string-keyed topology.
   *
   * @param anchorPosition The anchor's LIVE world position (from the worker/SAB
   *   buffer, captured at right-click time). Required to avoid seeding from the
   *   stale cached `node.position` — the origin-spawn / zero-length-edge trap
   *   this codebase has hit before (physics owns positions post-load; the cached
   *   value is the initial-load snapshot, not where the node currently is).
   *   Falls back to the cached anchor position, then the origin, when absent.
   * @returns counts of nodes/edges actually added (post-dedup).
   */
  public async mergeGraphData(
    newNodes: Node[],
    newEdges: Edge[],
    anchorNodeId?: string,
    anchorPosition?: { x: number; y: number; z: number },
  ): Promise<{ nodesAdded: number; edgesAdded: number }> {
    const current = this.lastGraphData ?? { nodes: [], edges: [] };

    const existingNodeIds = new Set(current.nodes.map(n => String(n.id)));
    const cachedAnchor = anchorNodeId
      ? current.nodes.find(n => String(n.id) === String(anchorNodeId))
      : undefined;
    // Prefer the live worker/SAB position passed by the caller; the cached
    // node.position is a last resort (it may be the stale load-time value).
    const anchorPos = anchorPosition ?? cachedAnchor?.position ?? { x: 0, y: 0, z: 0 };

    // Seed new nodes on a small jittered shell around the anchor. Deterministic
    // enough to avoid a degenerate all-at-one-point cluster, cheap, and
    // physics-friendly (the settler pulls them onto their edges from here).
    const SEED_RADIUS = 12;
    const addedNodes: Node[] = [];
    let seedIndex = 0;
    for (const node of newNodes) {
      const id = String(node.id);
      if (existingNodeIds.has(id)) continue;
      existingNodeIds.add(id);
      const angle = seedIndex * 2.399963; // golden angle — even angular spread
      const ring = 1 + Math.floor(seedIndex / 8);
      seedIndex++;
      const seeded: Node = {
        ...node,
        id,
        position: node.position && (node.position.x || node.position.y || node.position.z)
          ? node.position
          : {
              x: anchorPos.x + Math.cos(angle) * SEED_RADIUS * ring * 0.4,
              y: anchorPos.y + Math.sin(angle * 1.7) * SEED_RADIUS * 0.5,
              z: anchorPos.z + Math.sin(angle) * SEED_RADIUS * ring * 0.4,
            },
      };
      addedNodes.push(seeded);
    }

    // Merge edges, deduped by id (fall back to a source-target-type key when the
    // payload omits ids). Existing edges are kept untouched.
    const edgeKey = (e: Edge): string =>
      e.id ?? `${String(e.source)}-${String(e.target)}-${e.edgeType ?? e.label ?? ''}`;
    const existingEdgeKeys = new Set(current.edges.map(edgeKey));
    const addedEdges: Edge[] = [];
    for (const edge of newEdges) {
      const normalised: Edge = { ...edge, source: String(edge.source), target: String(edge.target) };
      const key = edgeKey(normalised);
      if (existingEdgeKeys.has(key)) continue;
      existingEdgeKeys.add(key);
      addedEdges.push(normalised);
    }

    if (addedNodes.length === 0 && addedEdges.length === 0) {
      return { nodesAdded: 0, edgesAdded: 0 };
    }

    await this.setGraphData({
      nodes: [...current.nodes, ...addedNodes],
      edges: [...current.edges, ...addedEdges],
    });

    if (debugState.isEnabled()) {
      logger.info(
        `[expansion] additive merge: +${addedNodes.length} nodes, +${addedEdges.length} edges ` +
          `(anchor=${anchorNodeId ?? 'none'})`,
      );
    }
    return { nodesAdded: addedNodes.length, edgesAdded: addedEdges.length };
  }

  public async removeNode(nodeId: string): Promise<void> {
    const numericId = this.nodeIdMap.get(nodeId);
    const current = this.lastGraphData ?? { nodes: [], edges: [] };
    await this.setGraphData({
      nodes: current.nodes.filter(n => n.id !== nodeId),
      edges: current.edges.filter(
        e => String(e.source) !== String(nodeId) && String(e.target) !== String(nodeId),
      ),
    });
    if (numericId !== undefined) {
      this.nodeIdMap.delete(nodeId);
      this.reverseNodeIdMap.delete(numericId);
    }
  }

  public async removeEdge(edgeId: string): Promise<void> {
    const current = this.lastGraphData ?? { nodes: [], edges: [] };
    await this.setGraphData({
      nodes: current.nodes,
      edges: current.edges.filter(e => e.id !== edgeId),
    });
  }

  // ── WebSocket / binary ────────────────────────────────────────────────

  public async updateNodePositions(positionData: ArrayBuffer): Promise<void> {
    this.updateCount = (this.updateCount || 0) + 1;
    const unknown = await handleBinaryFrame(
      positionData,
      this.lastBinaryUpdateTime,
      t => { this.lastBinaryUpdateTime = t; },
    );
    if (unknown > 0) this.refetchForUnknownNodes();
  }

  /**
   * The stream named nodes this client has never learned, so the server's topology is ahead of
   * ours (a graphUpdated signal was missed): fetch it. The worker holds the positions meanwhile.
   *
   * The server names a still node only once (ADR-2141), so a chunk that arrives during the
   * cooldown is remembered with a timer. A refetch that changes nothing doubles the wait: an
   * older server streams linked-page stubs that this client drops on purpose.
   */
  private refetchForUnknownNodes(): void {
    if (this.nodeIdMap.size === 0) return; // topology not loaded yet
    // Opted-in server-side removal makes the local graph an intentional SUBSET:
    // binary frames may legitimately reference ids we dropped, and a refetch
    // here would fight the filter — re-expanding the view the user just
    // narrowed. This only applies to the unfiltered view.
    const nf = useSettingsStore.getState().settings?.nodeFilter;
    if (nf?.enabled && nf.serverRemove && (nf.filterByQuality || nf.filterByAuthority)) return;
    if (this.unknownNodesTimer !== null) return;

    const remaining = this.lastUnknownNodesRefetch + this.unknownNodesWait - Date.now();
    if (remaining > 0) {
      this.unknownNodesTimer = window.setTimeout(() => {
        this.unknownNodesTimer = null;
        this.refetchForUnknownNodes();
      }, remaining);
      return;
    }

    this.lastUnknownNodesRefetch = Date.now();
    if (!mayAskUnprompted()) { this.refetchForUnknownNodes(); return; } // looks again after the cooldown
    const before = this.lastGraphDataHash;
    const epoch = sessionEpoch();
    logger.info('The position stream names nodes missing from the topology: fetching it again');
    this.fetchInitialData().then(
      () => {
        this.unknownNodesWait = this.lastGraphDataHash === before
          ? Math.min(this.unknownNodesWait * 2, UNKNOWN_NODES_MAX_WAIT_MS)
          : UNKNOWN_NODES_COOLDOWN_MS;
      },
      err => {
        logger.error('Topology refetch for unknown nodes failed:', createErrorMetadata(err));
        if (epoch !== sessionEpoch()) return;
        this.refetchForUnknownNodes(); // after the cooldown: the nodes may not be named again
      },
    );
  }

  // ── Listeners ─────────────────────────────────────────────────────────

  /**
   * Subscribe to graph-data changes (ADR-03 D5).
   * Duplicate registrations of the same callback are coalesced.
   * New subscribers receive the cached snapshot via queueMicrotask.
   */
  public onGraphDataChange(listener: (data: GraphData) => void): () => void {
    return this.listenerRegistry.onGraphDataChange(listener, this.lastGraphData);
  }

  public onPositionUpdate(listener: (positions: Float32Array) => void): () => void {
    return this.listenerRegistry.onPositionUpdate(listener);
  }

  /** Alias kept for backward compatibility. */
  public subscribeToUpdates(listener: (data: GraphData) => void): () => void {
    return this.onGraphDataChange(listener);
  }

  // ── Node utilities ────────────────────────────────────────────────────

  public ensureNodeHasValidPosition(node: Node): Node {
    return ensureNodeHasValidPosition(node);
  }

  // ── Dispose ───────────────────────────────────────────────────────────

  public dispose(): void {
    this.layoutFollow.stop();
    this.heldServerLoad = null;
    this.restLoads.clear();
    this.stopServerLoadingPoll();
    this.stopUnknownNodesRefetch();
    if (this.retryTimeout !== null) {
      window.clearTimeout(this.retryTimeout);
      this.retryTimeout = null;
    }

    this.workerUnsubscribers.forEach(unsub => unsub());
    this.workerUnsubscribers = [];

    this.listenerRegistry.clear();
    this.lastGraphData     = null;
    this.lastGraphDataHash = null;
    this.webSocketService  = null;
    this.nodeIdMap.clear();
    this.reverseNodeIdMap.clear();

    if (debugState.isEnabled()) logger.info('GraphDataManager disposed');
  }
}

export const graphDataManager = GraphDataManager.getInstance();
