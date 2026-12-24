import React, { useState, useEffect, useRef } from 'react';
import { createLogger } from '../utils/loggerConfig';
import { clockTime } from '../utils/clockTime';
import { webSocketService } from '../store/websocketStore';
import { useSettingsStore } from '../store/settingsStore';
import { nostrAuth } from '../services/nostrAuthService';
import { useSession } from '../services/session';
import { WifiOff, RefreshCw } from 'lucide-react';

const logger = createLogger('ConnectionWarning');

/** Most cuts mend themselves sooner than this: until then only the chip says so. */
export const QUIET_MS = 3000;
/** How long the banner stays open after a loss before it folds into the chip. */
const FOLD_AFTER_MS = 8000;
/** A connection that has held this long is steady again. A loss before that belongs to the one already announced. */
export const STEADY_MS = 30_000;
/** Behind a proxy whose server is down an attempt opens and closes at once: that is not yet a connection. */
export const HELD_MS = 1000;

/**
 * What is on screen while there is no connection: the chip alone at first, then the banner (once for a
 * connection that comes and goes), then the chip that says since when. `opened` is the banner on request.
 */
type Notice = 'quiet' | 'banner' | 'folded' | 'opened';

export const ConnectionWarning: React.FC = () => {
  const [isConnected, setIsConnected] = useState(false);
  const refused = useSession((s) => s.refused !== null);
  const [isReconnecting, setIsReconnecting] = useState(false);
  const [notice, setNotice] = useState<Notice>('quiet');
  const announced = useRef(false);
  const shown = useRef<Notice>(notice);
  shown.current = notice;
  /** When the server was last heard before the connection was lost; null while none has been open yet. */
  const [lostAt, setLostAt] = useState<number | null>(null);
  const [signedIn, setSignedIn] = useState(() => nostrAuth.isAuthenticated());
  const debugEnabled = useSettingsStore((state) => state.settings?.system?.debug?.enabled === true);

  useEffect(() => {

    let open = webSocketService.isReady();
    let held: ReturnType<typeof setTimeout> | undefined;
    const handleConnectionChange = (connected: boolean) => {
      clearTimeout(held);
      if (connected && !open && shown.current !== 'quiet') {
        held = setTimeout(() => { open = true; setIsConnected(true); }, HELD_MS);
        return;
      }
      setIsConnected(connected);
      if (open && !connected) {
        logger.warn('Lost connection to backend server');
        // A dead connection is noticed up to 75 s late, so the time of noticing would claim too much.
        setLostAt(webSocketService.lastHeardAt() ?? Date.now());
        setNotice('quiet');
      }
      open = connected;
    };


    const unsubscribe = webSocketService.onConnectionStatusChange(handleConnectionChange);


    setIsConnected(open);
    const unsubscribeAuth = nostrAuth.onAuthStateChanged((state) => setSignedIn(state.authenticated));

    return () => {
      clearTimeout(held);
      unsubscribeAuth();
      if (typeof unsubscribe === 'function') {
        unsubscribe();
      }
    };
  }, []);

  useEffect(() => {
    if (isConnected) {
      const steady = setTimeout(() => { announced.current = false; }, STEADY_MS);
      return () => clearTimeout(steady);
    }
    if (notice === 'quiet') {
      const speak = setTimeout(() => {
        setNotice(announced.current ? 'folded' : 'banner');
        // A slow first connection is no loss: one that follows it is still announced.
        if (lostAt !== null) announced.current = true;
      }, QUIET_MS);
      return () => clearTimeout(speak);
    }
    if (notice === 'banner') {
      // The banner folds by itself so that it does not cover the top of the graph for good.
      const fold = setTimeout(() => setNotice('folded'), FOLD_AFTER_MS);
      return () => clearTimeout(fold);
    }
    return undefined;
  }, [isConnected, notice, lostAt]);

  const handleReconnect = async () => {
    setIsReconnecting(true);
    try {
      logger.info('Attempting manual reconnection...');
      await webSocketService.connect();
      
      
      const { initialize } = useSettingsStore.getState();
      await initialize();
      
      logger.info('Reconnection successful');
    } catch (error) {
      logger.error('Manual reconnection failed:', error);
    } finally {
      setIsReconnecting(false);
    }
  };


  // Refused: the page has hung up itself, and GraphLoadOverlay says why.
  if (isConnected || refused) {
    return null;
  }

  const lost = lostAt !== null ? clockTime(lostAt, { hour: '2-digit', minute: '2-digit' }) : null;
  // Being signed out is not a fault that may mend itself: that is said at once.
  const quiet = signedIn && notice === 'quiet';

  // The chip says what is wrong without covering the graph.
  if (quiet || notice === 'folded') {
    return (
      <button
        onClick={() => setNotice('opened')}
        className="fixed top-2 right-2 z-40 flex items-center space-x-1.5 px-2.5 py-1.5 bg-orange-800 hover:bg-orange-700 text-white rounded-md text-xs font-medium transition-colors"
        title={signedIn ? 'The graph is not updating. Show details' : 'Signed out, so no live updates. Show details'}
      >
        <WifiOff className="h-3.5 w-3.5" aria-hidden="true" />
        <span>{!signedIn ? 'Signed out' : quiet ? (lost ? 'Reconnecting…' : 'Connecting…') : lost ? `Not live since ${lost}` : 'Not connected'}</span>
      </button>
    );
  }

  return (
    <div
      role={signedIn && notice === 'banner' ? 'alert' : 'status'}
      className="fixed top-0 left-0 right-0 h-auto z-40 bg-orange-800 text-white px-4 py-2 shadow-lg pointer-events-auto"
    >
      <div className="max-w-7xl mx-auto flex items-center justify-between">
        <div className="flex items-center space-x-3">
          <WifiOff className="h-4 w-4" aria-hidden="true" />

          <div className="flex flex-col">
            <div className="font-semibold text-sm">
              {!signedIn ? 'You are signed out' : lost ? `Connection to the server lost. Last heard from it at ${lost}` : 'The server cannot be reached'}
            </div>
            <div className="text-xs">
              {!signedIn
                ? 'Live updates need a sign-in. If this server shows its graph to visitors, reload the page to see later changes.'
                : lost
                  ? 'The graph and the agents are shown as they were then. The page keeps trying to reconnect.'
                  : 'Nothing on this page updates until there is a connection. The page keeps trying to connect.'}
            </div>
          </div>
        </div>

        <div className="flex items-center space-x-2">
          {signedIn && <button
            onClick={handleReconnect}
            disabled={isReconnecting}
            className="flex items-center space-x-1 px-2 py-1 bg-white/20 hover:bg-white/30 rounded-md transition-colors disabled:opacity-50 disabled:cursor-not-allowed"
            title="Attempt to reconnect to server"
          >
            <RefreshCw className={`h-3 w-3 ${isReconnecting ? 'animate-spin' : ''}`} />
            <span className="text-xs font-medium">
              {isReconnecting ? 'Reconnecting...' : 'Retry'}
            </span>
          </button>}
          <button
            onClick={() => setNotice('folded')}
            className="flex items-center px-1.5 py-1 bg-white/10 hover:bg-white/20 rounded-md transition-colors"
            title="Fold into the corner"
            aria-label="Fold the connection notice"
          >
            <span className="text-xs">✕</span>
          </button>
        </div>
      </div>

      {debugEnabled && (
        <div className="max-w-7xl mx-auto mt-1 text-xs font-mono">
          <div>WebSocket: disconnected</div>
        </div>
      )}
    </div>
  );
};

export default ConnectionWarning;
