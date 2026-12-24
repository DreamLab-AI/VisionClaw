import React from 'react';
import { RefreshCw } from 'lucide-react';
import { useWebSocketStore } from '../store/websocketStore';
import { useGraphDoubt } from '../store/websocket/graphDoubt';
import { loadGraphNow } from '../store/websocket/graphReload';

/** Says that the graph on screen may be an old one, once loading the present one has failed. */
export const GraphStaleNotice: React.FC = () => {
  const { inDoubt, failures, retrying } = useGraphDoubt();
  // Without a connection ConnectionWarning says so, in the same place.
  const connected = useWebSocketStore((s) => s.isConnected);
  if (!inDoubt || failures === 0 || !connected) return null;

  return (
    <div
      role="status"
      // h-auto: base.css makes every direct child div of #root full height.
      className="fixed h-auto top-2 right-2 z-40 flex items-center space-x-2 max-w-sm px-2.5 py-1.5 bg-orange-800 text-white rounded-md text-xs pointer-events-auto"
    >
      <span>
        The graph shown may be out of date: loading the present one failed.
        {retrying && ' The page keeps trying.'}
      </span>
      <button
        onClick={loadGraphNow}
        className="flex shrink-0 items-center space-x-1 px-2 py-1 bg-white/20 hover:bg-white/30 rounded-md transition-colors"
      >
        <RefreshCw className="h-3 w-3" aria-hidden="true" />
        <span className="font-medium">Load now</span>
      </button>
    </div>
  );
};
