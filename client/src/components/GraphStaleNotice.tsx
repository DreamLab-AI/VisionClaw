import React from 'react';
import { RefreshCw } from 'lucide-react';
import { useWebSocketStore } from '../store/websocketStore';
import { useGraphDoubt } from '../store/websocket/graphDoubt';
import { loadGraphNow } from '../store/websocket/graphReload';

/** Says that the graph on screen may be an old one, once loading the present one has failed or needs the user. */
export const GraphStaleNotice: React.FC = () => {
  const { inDoubt, failures, retrying, needsUser } = useGraphDoubt();
  // Without a connection ConnectionWarning says so.
  const connected = useWebSocketStore((s) => s.isConnected);
  const shown = inDoubt && (failures > 0 || needsUser) && connected;

  return (
    <div
      // h-auto: base.css makes every direct child div of #root full height.
      className={`fixed h-auto top-2 left-1/2 -translate-x-1/2 z-40 ${shown
        ? 'flex items-center space-x-2 max-w-md px-2.5 py-1.5 bg-orange-800 text-white rounded-md text-xs pointer-events-auto'
        : 'pointer-events-none'}`}
    >
      {/* Always there: a screen reader reads what enters a live region, not one that comes with its text. */}
      <span role="status">
        {shown && (failures > 0
          ? 'The graph shown may be out of date: loading the present one failed.'
          : 'The graph shown may be out of date. Loading the present one needs your signature.')}
        {shown && retrying && ' The page keeps trying.'}
      </span>
      {shown && <button
        onClick={loadGraphNow}
        className="flex shrink-0 items-center space-x-1 px-2 py-1 bg-white/20 hover:bg-white/30 rounded-md transition-colors"
      >
        <RefreshCw className="h-3 w-3" aria-hidden="true" />
        <span className="font-medium">Load now</span>
      </button>}
    </div>
  );
};
