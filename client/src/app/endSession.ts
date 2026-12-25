/**
 * Empties the page when the person changes.
 *
 * It runs inside the sign-in service's own notification, before React draws again: neither the sign-in
 * screen nor the next person's first picture can still show the former one's graph. App.tsx then mounts
 * everything anew under the new epoch, which clears what components hold and connects as the present person.
 */
import { nostrAuth } from '../services/nostrAuthService';
import { endSession, onSessionEnd, sessionRefused } from '../services/session';
import { unsavedWork } from '../services/unsavedWork';
import { unifiedApiClient } from '../services/api/UnifiedApiClient';
import { invalidateSettingsCache } from '../api/settings/endpoints';
import { agentTelemetry } from '../telemetry/AgentTelemetry';
import { autoSaveManager } from '../store/autoSaveManager';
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
import { forgetStart } from '../features/bots/startOrder';
import { useGroupingRun } from '../features/control-center/hooks/useGroupingRun';
import { useControlCenterUI } from '../features/control-center/state/useControlCenterUI';
import { clearToasts, toast } from '../features/design-system/components/Toast';
import { exploreStore } from '../features/graph/explore/exploreStore';
import { useNodeFilterCountStore } from '../features/graph/explore/nodeFilterCountStore';
import { graphDataManager } from '../features/graph/managers/graphDataManager';
import { groupNames } from '../features/graph/overview/groupNames';
import { usePathStore } from '../features/graph/paths/pathStore';
import { forgetPins } from '../features/graph/pins/pinStore';
import { highlightMask } from '../features/graph/state/highlightMask';
import { releaseView, trackSelection } from '../features/graph/state/heldView';
import { forgetJoin } from '../features/room-presence/rememberedJoin';
import { showDraftsOf, useOntologyContributionStore } from '../features/ontology/hooks/useOntologyStore';
import { EMPTY_REASONING_REPORT } from '../features/ontology/services/inferredAxiomsService';
import { useInferredEdgesStore } from '../features/ontology/store/useInferredEdgesStore';
import { useOntologyStore } from '../features/ontology/store/useOntologyStore';
import { usePopulationStore } from '../features/ontology/store/usePopulationStore';
import { useMemoryCloudStore } from '../features/visualisation/memoryCloud/memoryCloudInstance';

function forgetAll(): void {
  // What still brings something comes first.
  unifiedApiClient.endStay();
  useWebSocketStore.getState().close();
  useWebSocketStore.getState().clearMessageQueue();
  resetBinaryState();
  clearFilterSnapshot();
  clearFilterResponseExpectation();
  resetTopologyRevision();
  resetGraphReload();
  invalidateSettingsCache();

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

  // Drafts of proposals go and come with their author: showDraftsOf().
  useOntologyContributionStore.setState({ classes: [], properties: [], classTree: [], propertyTree: [], searchQuery: '', selectedNode: null, lastUpdate: null, error: null, loading: false });
  useOntologyStore.setState(useOntologyStore.getInitialState());
  useGroupingRun.setState(useGroupingRun.getInitialState());
  const cloud = useMemoryCloudStore.getInitialState();
  useMemoryCloudStore.getState().clearSpotify();
  useMemoryCloudStore.getState().dispose();
  useMemoryCloudStore.setState({ snapshot: null, vectors: null, health: null, healthError: null, error: null, query: cloud.query, recallHistory: [] });
}

/** The next person may read this: it says what kind of work was dropped, not a word of it. */
function tellDropped(settings: number): void {
  const dropped = unsavedWork();
  if (settings > 0) dropped.unshift(settings === 1 ? '1 settings change' : `${settings} settings changes`);
  if (dropped.length === 0) return;
  toast({ title: 'Dropped at sign-out', description: `Not saved: ${dropped.join(', ')}.`, duration: 15_000 });
}

/** What a person left waiting to be sent, and what is kept of them beyond a reload. */
function forgetPerson(): void {
  const settings = autoSaveManager.endStay();
  clearToasts(); // they can name pages, and are drawn outside what App mounts anew
  tellDropped(settings);
  forgetJoin();
  forgetStart();
  agentTelemetry.forget();
}

const personNow = () => (nostrAuth.isAuthenticated() ? nostrAuth.getCurrentUser()?.pubkey ?? null : null);

/** End the stay whenever the person signed in is another than before. Returns the way to stop watching. */
export function watchPerson(): () => void {
  let person = personNow();
  showDraftsOf(person);
  const offEnd = onSessionEnd(forgetAll);
  const offAuth = nostrAuth.onAuthStateChanged((state) => {
    const now = personNow();
    if (now === person) {
      // The same person signed in once more: that is what a refused stay waits for.
      if (sessionRefused() !== null && state.authenticated) endSession();
      return;
    }
    // Not on arrival: at every start of the page the person comes after nobody, with changes still unsaved.
    if (person !== null) forgetPerson();
    person = now;
    showDraftsOf(now);
    endSession();
  });
  return () => { offEnd(); offAuth(); };
}
