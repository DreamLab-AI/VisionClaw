/**
 * Empties the page when the person changes.
 *
 * It runs inside the sign-in service's own notification, before React draws again: neither the sign-in
 * screen nor the next person's first picture can still show the former one's graph. App.tsx then mounts
 * everything anew under the new epoch, which clears what components hold and connects as the present person.
 */
import { nostrAuth } from '../services/nostrAuthService';
import { endSession, onSessionEnd, sessionRefused } from '../services/session';
import { unifiedApiClient } from '../services/api/UnifiedApiClient';
import { useAgentTargetStore } from '../store/agentTargetStore';
import { useTimelineStore } from '../store/timelineStore';
import { useTransientBeamStore } from '../store/transientBeamStore';
import { useWebSocketStore } from '../store/websocketStore';
import { dropHeldActions } from '../store/websocket/agentActionDispatch';
import { resetBinaryState } from '../store/websocket/binaryProtocol';
import { clearFilterResponseExpectation, clearFilterSnapshot } from '../store/websocket/filterSync';
import { resetGraphReload } from '../store/websocket/graphReload';
import { resetTopologyRevision } from '../store/websocket/topologyRevision';
import { nodeAnalyticsStore } from '../features/analytics/store/nodeAnalyticsStore';
import { useAgentActivityStore } from '../features/bots/agentActivityStore';
import { useSelectedAgent } from '../features/bots/selectedAgentStore';
import { useGroupingRun } from '../features/control-center/hooks/useGroupingRun';
import { useControlCenterUI } from '../features/control-center/state/useControlCenterUI';
import { exploreStore } from '../features/graph/explore/exploreStore';
import { useNodeFilterCountStore } from '../features/graph/explore/nodeFilterCountStore';
import { graphDataManager } from '../features/graph/managers/graphDataManager';
import { groupNames } from '../features/graph/overview/groupNames';
import { usePathStore } from '../features/graph/paths/pathStore';
import { ACK_TIMEOUT_MS, usePinStore } from '../features/graph/pins/pinStore';
import { highlightMask } from '../features/graph/state/highlightMask';
import { releaseView, trackSelection } from '../features/graph/state/heldView';
import { useOntologyContributionStore } from '../features/ontology/hooks/useOntologyStore';
import { EMPTY_REASONING_REPORT } from '../features/ontology/services/inferredAxiomsService';
import { useInferredEdgesStore } from '../features/ontology/store/useInferredEdgesStore';
import { useOntologyStore } from '../features/ontology/store/useOntologyStore';
import { usePopulationStore } from '../features/ontology/store/usePopulationStore';
import { useMemoryCloudStore } from '../features/visualisation/memoryCloud/memoryCloudInstance';

/** The server keeps a pin with its page; what goes here is this page's record of who pinned what. */
function forgetPins(): void {
  const { pending } = usePinStore.getState();
  usePinStore.setState({ pinned: new Set(), unconfirmed: new Set(), pending: new Map(), problems: new Map() });
  // A request still waiting names its page as unanswered when its time is up, unless the next person
  // has asked for the same page by then.
  const waiting = new Set(pending.keys());
  if (waiting.size === 0) return;
  const off = usePinStore.subscribe((s) => {
    for (const page of s.pending.keys()) waiting.delete(page);
    if ([...waiting].some((page) => s.problems.has(page))) {
      usePinStore.setState({ problems: new Map([...s.problems].filter(([page]) => !waiting.has(page))) });
    }
  });
  setTimeout(off, ACK_TIMEOUT_MS + 1000);
}

function forgetAll(): void {
  // What still brings something comes first.
  unifiedApiClient.endReads();
  useWebSocketStore.getState().close();
  useWebSocketStore.getState().clearMessageQueue();
  resetBinaryState();
  clearFilterSnapshot();
  clearFilterResponseExpectation();
  resetTopologyRevision();
  resetGraphReload();

  graphDataManager.endSession();
  usePopulationStore.setState({ population: 'all', loading: false, error: null });
  useInferredEdgesStore.setState({ report: EMPTY_REASONING_REPORT, inferredEdges: [], loading: false });
  nodeAnalyticsStore.clear();
  groupNames.set([]);

  // What was asked of the graph.
  highlightMask.clearAll();
  exploreStore.reset();
  usePathStore.setState({ distanceFrom: null, pathFrom: null, distances: null, path: null });
  useNodeFilterCountStore.getState().reset();
  useTimelineStore.getState().reset();
  trackSelection(null);
  releaseView();
  forgetPins();
  useControlCenterUI.setState({ drawerTab: null, previousDrawerTab: null, roomPanelOpen: false });

  dropHeldActions();
  useAgentActivityStore.getState().clear();
  useAgentTargetStore.getState().clear();
  useTransientBeamStore.getState().clear();
  useSelectedAgent.setState({}, true);

  // Drafts of proposals are stored in this browser and stay.
  useOntologyContributionStore.setState({ classes: [], properties: [], classTree: [], propertyTree: [], searchQuery: '', selectedNode: null });
  useOntologyStore.setState(useOntologyStore.getInitialState());
  useGroupingRun.setState(useGroupingRun.getInitialState());
  const cloud = useMemoryCloudStore.getInitialState();
  useMemoryCloudStore.getState().dispose();
  useMemoryCloudStore.setState({ snapshot: null, vectors: null, health: null, healthError: null, error: null, query: cloud.query, recallHistory: [] });
}

const personNow = () => (nostrAuth.isAuthenticated() ? nostrAuth.getCurrentUser()?.pubkey ?? null : null);

/** End the stay whenever the person signed in is another than before. Returns the way to stop watching. */
export function watchPerson(): () => void {
  let person = personNow();
  const offEnd = onSessionEnd(forgetAll);
  const offAuth = nostrAuth.onAuthStateChanged((state) => {
    const now = personNow();
    if (now === person) {
      // The same person signed in once more: that is what a refused stay waits for.
      if (sessionRefused() !== null && state.authenticated) endSession();
      return;
    }
    person = now;
    endSession();
  });
  return () => { offEnd(); offAuth(); };
}
