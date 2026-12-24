/**
 * Keeps the graph held here the same as the server's.
 *
 * The server says `graphUpdated` when its graph changes, but only to open sockets. So every opening of
 * the socket is a reason to doubt the graph too. The answer to the `filter_update` sent then names the
 * server's graph (topologyRevision.ts): if that is the graph held, nothing is loaded. In every other
 * case the graph is loaded once over REST, and again with growing pauses for as long as that fails.
 */
import { createLogger, createErrorMetadata } from '../../utils/loggerConfig';
import { graphDataManager } from '../../features/graph/managers/graphDataManager';
import { useInferredEdgesStore } from '../../features/ontology/store/useInferredEdgesStore';
import { nostrAuth } from '../../services/nostrAuthService';
import { useSettingsStore } from '../settingsStore';
import { emit } from './connectionManager';
import { doubtMark, graphInDoubt, noteChanged, noteFailedLoad, raiseDoubt, resetDoubt, settleDoubt, useGraphDoubt } from './graphDoubt';
import { reconnectDelay } from './reconnect';
import { heldTopologyRevision } from './topologyRevision';

const logger = createLogger('GraphReload');

/** A burst of signals costs one load. */
const SIGNAL_DEBOUNCE_MS = 750;
/** How long the server has to name its graph after the socket opens. An older server never does. */
export const NAME_WAIT_MS = 10_000;
/** A restart brings all clients back together; their loads are spread over this time. */
const SPREAD_MIN_MS = 500;
const SPREAD_MS = 2500;

let timer: ReturnType<typeof setTimeout> | null = null;
/** The socket has opened and the server has not named its graph yet. */
let waitingForName = false;
/** A load is due whatever the socket does. */
let loadDue = false;
let loading = false;
/** Another load fell due during this one. */
let again = false;
let openedBefore = false;
/** The last graph the server named, or null once it has said that it changed. */
let lastNamed: string | null = null;

function after(ms: number): void {
  if (timer !== null) clearTimeout(timer);
  timer = setTimeout(() => { timer = null; void load(); }, ms);
}

function loadAfter(ms: number): void {
  waitingForName = false;
  loadDue = true;
  after(ms);
}

const spread = () => SPREAD_MIN_MS + Math.random() * SPREAD_MS;

/** The reasoned layer follows the ontology, so it is as old as the graph was. */
function refreshInferred(): void {
  useInferredEdgesStore.getState().refresh().catch(() => { /* refresh() empties itself on failure */ });
}

async function load(): Promise<void> {
  waitingForName = false;
  loadDue = false;
  if (!graphInDoubt()) return; // another load has settled it
  if (loading) { again = true; return; }
  loading = true;
  const mark = doubtMark();
  refreshInferred();
  try {
    await graphDataManager.fetchInitialData();
    settleDoubt(mark);
    reassertFilter();
    if (again && timer === null) loadAfter(0);
  } catch (error) {
    logger.error('Loading the graph again failed:', createErrorMetadata(error));
    // Every attempt would open the signer's window: then only the user starts one.
    const mayRetry = !(nostrAuth.isAuthenticated() && nostrAuth.mayPromptToSign());
    noteFailedLoad(mayRetry);
    if (!mayRetry) return;
    if (timer === null) loadAfter(reconnectDelay(useGraphDoubt.getState().failures));
    else loadDue = true;
  } finally {
    loading = again = false;
  }
}

/** The server said that its graph changed. */
export function graphChanged(): void {
  lastNamed = null;
  raiseDoubt();
  noteChanged();
  loadAfter(SIGNAL_DEBOUNCE_MS);
}

/** The socket has opened. Call before the filter is sent: the answer to it names the graph. */
export function connectionOpened(): void {
  const first = !openedBefore;
  openedBefore = true;
  const loadingFirst = graphDataManager.isRestLoadInFlight();
  if (graphDataManager.nodeIdMap.size === 0 && !loadingFirst) {
    settleDoubt(doubtMark()); // nothing held: the server's own load is taken
    return;
  }
  // The page is starting: this load and the socket were asked for together.
  if (first && loadingFirst) return;
  raiseDoubt();
  waitingForName = true;
  after(NAME_WAIT_MS);
}

/** The socket has closed: what the server says of its graph is missed from now on. */
export function connectionLost(): void {
  if (graphInDoubt()) raiseDoubt();
  if (!waitingForName) return;
  waitingForName = false;
  if (timer !== null) clearTimeout(timer);
  timer = null;
  if (loadDue) loadAfter(spread());
}

/** The counts that answer a filter_update have come, and topologyRevision.ts has taken their name. */
export function serverNamedGraph(revision: unknown): void {
  if (typeof revision !== 'string' || revision === '') return;
  const changed = lastNamed !== null && lastNamed !== revision;
  lastNamed = revision;
  if (!waitingForName) return;
  // Its signal was missed, so it is given here to whoever needs it.
  if (changed) {
    noteChanged();
    emit('graphUpdated', { reason: 'missed_while_disconnected' });
  }
  if (heldTopologyRevision() !== revision || graphDataManager.isRestLoadInFlight()) {
    loadAfter(spread());
    return;
  }
  waitingForName = false;
  loadDue = false;
  if (timer !== null) clearTimeout(timer);
  timer = null;
  settleDoubt(doubtMark());
  if (changed) refreshInferred();
}

/** The server could not answer the filter_update, so it will not name its graph. */
export function serverCannotNameGraph(): void {
  if (waitingForName) loadAfter(spread());
}

/** The user asks for an attempt now. */
export function loadGraphNow(): void {
  if (!loading) loadAfter(0);
}

/**
 * The stream's filter is per connection and the REST load may have widened the view, so removal on
 * the server is asked for again.
 */
function reassertFilter(): void {
  const nf = useSettingsStore.getState().settings?.nodeFilter;
  if (!(nf?.enabled && nf.serverRemove && (nf.filterByQuality || nf.filterByAuthority))) return;
  import('./index').then(({ useWebSocketStore }) => {
    useWebSocketStore.getState().sendFilterUpdate({
      enabled: nf.enabled,
      qualityThreshold: nf.qualityThreshold,
      authorityThreshold: nf.authorityThreshold,
      filterByQuality: nf.filterByQuality,
      filterByAuthority: nf.filterByAuthority,
      filterMode: nf.filterMode,
      includeLinkedPages: nf.includeLinkedPages,
      serverRemove: nf.serverRemove,
    });
  }).catch(() => { /* store unavailable: the next change syncs */ });
}

export function resetGraphReload(): void {
  if (timer !== null) clearTimeout(timer);
  timer = null;
  waitingForName = loadDue = again = openedBefore = false;
  lastNamed = null;
  resetDoubt();
}
