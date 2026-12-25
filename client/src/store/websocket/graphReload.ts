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
import { mayAskUnprompted } from '../../features/graph/managers/dataManager/mayAsk';
import { useInferredEdgesStore } from '../../features/ontology/store/useInferredEdgesStore';
import { useSettingsStore } from '../settingsStore';
import { emit, probeConnection } from './connectionManager';
import { doubtMark, graphInDoubt, noteChanged, noteFailedLoad, noteNeedsUser, raiseDoubt, resetDoubt, settleDoubt, useGraphDoubt } from './graphDoubt';
import { reconnectDelay } from './reconnect';
import { heldTopologyRevision } from './topologyRevision';

const logger = createLogger('GraphReload');

/** A burst of signals costs one load. */
const SIGNAL_DEBOUNCE_MS = 750;
/** How long the server has to name its graph after the socket opens. An older server never does. */
export const NAME_WAIT_MS = 10_000;
/** The name follows the graph it names at once, so it is only a moment behind the answer to a ping. */
const NAME_GRACE_MS = 1000;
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
/** This is the first connection, and nothing has been named or signalled on it: nothing can have been missed. */
let untold = false;
/** The last graph the server named, or null once it has said that it changed. */
let lastNamed: string | null = null;
/** Changes when the person does, so that the end of an earlier load changes nothing. */
let run = 0;

function after(ms: number, then: () => void = attempt): void {
  if (timer !== null) clearTimeout(timer);
  timer = setTimeout(() => { timer = null; then(); }, ms);
}

function loadAfter(ms: number, then?: () => void): void {
  waitingForName = false;
  loadDue = true;
  after(ms, then);
}

/** Nobody asked for this load, and the session key may have lapsed since it was planned. */
function attempt(): void {
  if (!graphInDoubt()) { waitingForName = loadDue = false; return; }
  if (mayAskUnprompted()) { void load(); return; }
  waitingForName = loadDue = false;
  noteNeedsUser();
}

/**
 * No name in time. A whole graph on a slow line holds back everything behind it, so the answer to a ping
 * tells the two apart: it comes at once unless something is still arriving.
 */
function askWhetherArriving(): void {
  probeConnection(() => { if (waitingForName) after(NAME_GRACE_MS); });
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
  const mine = run;
  const mark = doubtMark();
  refreshInferred();
  try {
    await graphDataManager.fetchInitialData();
    if (mine !== run) return;
    settleDoubt(mark);
    reassertFilter();
    if (again && timer === null) loadAfter(0);
  } catch (error) {
    if (mine !== run) return;
    logger.error('Loading the graph again failed:', createErrorMetadata(error));
    if (!graphInDoubt()) return; // another load has settled it meanwhile
    // Every attempt would open the signer's window: then only the user starts one.
    const mayRetry = mayAskUnprompted();
    noteFailedLoad(mayRetry);
    if (!mayRetry) return;
    if (timer === null) loadAfter(reconnectDelay(useGraphDoubt.getState().failures));
    else loadDue = true;
  } finally {
    if (mine === run) loading = again = false;
  }
}

/** The server said that its graph changed. */
export function graphChanged(): void {
  lastNamed = null;
  untold = false;
  raiseDoubt();
  noteChanged();
  loadAfter(SIGNAL_DEBOUNCE_MS);
}

/** The socket has opened. Call before the filter is sent: the answer to it names the graph. */
export function connectionOpened(): void {
  const first = !openedBefore;
  openedBefore = true;
  untold = first;
  const loadingFirst = graphDataManager.isRestLoadInFlight();
  if (graphDataManager.nodeIdMap.size === 0 && !loadingFirst) {
    settleDoubt(doubtMark()); // nothing held: the server's own load is taken
    return;
  }
  // The page is starting: this load and the socket were asked for together.
  if (first && loadingFirst) return;
  raiseDoubt();
  waitingForName = true;
  after(NAME_WAIT_MS, askWhetherArriving);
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
  // Without a name from before (a signal takes it away) nobody can say that nothing was missed.
  const changed = !untold && lastNamed !== revision;
  lastNamed = revision;
  untold = false;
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
  if (changed && mayAskUnprompted()) refreshInferred();
}

/** The server could not answer the filter_update, so it will not name its graph. */
export function serverCannotNameGraph(): void {
  if (waitingForName) loadAfter(spread());
}

/** The user asks for an attempt now. */
export function loadGraphNow(): void {
  if (!loading) loadAfter(0, () => void load());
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
  run++;
  waitingForName = loadDue = loading = again = openedBefore = untold = false;
  lastNamed = null;
  resetDoubt();
}
