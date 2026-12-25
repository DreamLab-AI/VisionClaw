import React from 'react';
import { nostrAuth } from '../../../services/nostrAuthService';
import { useSettingsStore } from '../../../store/settingsStore';
import { useControlCenterUI } from '../../control-center/state/useControlCenterUI';
import { graphDataManager } from '../managers/graphDataManager';
import { useGraphLoadStatus } from '../managers/graphLoadStatus';

function emptyReason(nodeFilterRemoves: boolean): string {
  const population = graphDataManager.getGraphTypeFilter();
  if (population && population !== 'all') return `The view is limited to the ${population} population, which has no nodes you can see.`;
  if (nodeFilterRemoves) return 'The node filter is set to remove nodes, and it removes all of them.';
  return 'The server has no nodes to show you.';
}

const button = 'mt-3 rounded-md bg-white/15 px-3 py-1.5 text-sm font-medium hover:bg-white/25';

/** Says why there is no graph on screen: still loading, failed (with Retry), or empty. */
export const GraphLoadOverlay: React.FC = () => {
  const status = useGraphLoadStatus((s) => s.status);
  const nodeFilterRemoves = useSettingsStore((s) => {
    const filter = s.settings?.nodeFilter;
    return Boolean(filter?.enabled && filter.serverRemove);
  });
  const openGroup = useControlCenterUI((s) => s.openGroup);

  if (status.phase === 'idle' || status.phase === 'ready') return null;

  let title: string;
  let detail: string | null = null;
  let action: React.ReactNode = null;
  switch (status.phase) {
    case 'loading':
      title = 'Loading the graph';
      break;
    case 'server-loading':
      title = 'The server is still loading its graph';
      detail = 'It will appear here when it is ready.';
      break;
    case 'failed':
      title = 'The graph could not be loaded';
      detail = status.reason;
      if (status.refused) {
        detail += ' It is not asked for again until you sign in again, or somebody else does.';
        // Leads to the sign-in screen, where both are possible.
        action = nostrAuth.isAuthenticated() && (
          <button type="button" className={button} onClick={() => { void nostrAuth.logout(); }}>
            Sign out
          </button>
        );
        break;
      }
      action = (
        // The manager records a failure in the status, which this overlay then shows.
        <button type="button" className={button} onClick={() => { graphDataManager.fetchInitialData().catch(() => undefined); }}>
          Retry
        </button>
      );
      break;
    case 'empty':
      title = 'No nodes to show';
      detail = emptyReason(nodeFilterRemoves);
      action = (
        <button type="button" className={button} onClick={() => openGroup('layers')}>
          Open Layers
        </button>
      );
      break;
  }

  return (
    <div className="pointer-events-none fixed inset-0 z-10 flex items-center justify-center">
      <div
        role={status.phase === 'failed' ? 'alert' : 'status'}
        className="pointer-events-auto max-w-sm rounded-lg border border-white/15 bg-black/75 px-6 py-5 text-center text-white"
      >
        <p className="text-base font-semibold">{title}</p>
        {detail && <p className="mt-1 text-sm text-white/80">{detail}</p>}
        {action}
      </div>
    </div>
  );
};
