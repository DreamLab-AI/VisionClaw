import React, { useState, useEffect } from 'react';
import { createLogger } from '../utils/loggerConfig';
import { webSocketService } from '../store/websocketStore';
import { useSettingsStore } from '../store/settingsStore';
import { nostrAuth } from '../services/nostrAuthService';
import { WifiOff, RefreshCw } from 'lucide-react';

const logger = createLogger('ConnectionWarning');

/** How long the banner stays open after a loss before it folds into the chip. */
const FOLD_AFTER_MS = 8000;

const clockTime = (at: Date) => at.toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' });


export const ConnectionWarning: React.FC = () => {
  const [isConnected, setIsConnected] = useState(false);
  const [isReconnecting, setIsReconnecting] = useState(false);
  const [isDismissed, setIsDismissed] = useState(false);
  /** When an open connection was lost; null while none has been open yet. */
  const [lostAt, setLostAt] = useState<Date | null>(null);
  const [signedIn, setSignedIn] = useState(() => nostrAuth.isAuthenticated());
  const debugEnabled = useSettingsStore((state) => state.settings?.system?.debug?.enabled === true);

  useEffect(() => {

    let open = webSocketService.isReady();
    const handleConnectionChange = (connected: boolean) => {
      setIsConnected(connected);
      if (open && !connected) {
        logger.warn('Lost connection to backend server');
        setLostAt(new Date());
        setIsDismissed(false);
      }
      open = connected;
    };


    const unsubscribe = webSocketService.onConnectionStatusChange(handleConnectionChange);


    setIsConnected(open);
    const unsubscribeAuth = nostrAuth.onAuthStateChanged((state) => setSignedIn(state.authenticated));

    return () => {
      unsubscribeAuth();
      if (typeof unsubscribe === 'function') {
        unsubscribe();
      }
    };
  }, []);

  // The banner folds by itself so that it does not cover the top of the graph for
  // good. Timed from the loss: timed from the start of the session, a connection
  // lost later was never announced at all.
  useEffect(() => {
    if (isConnected) return undefined;
    const fold = setTimeout(() => setIsDismissed(true), FOLD_AFTER_MS);
    return () => clearTimeout(fold);
  }, [isConnected, lostAt]);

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


  if (isConnected) {
    return null;
  }

  const lost = lostAt ? clockTime(lostAt) : null;

  // Folded: still says what is wrong, without covering the graph.
  if (isDismissed) {
    return (
      <button
        onClick={() => setIsDismissed(false)}
        className="fixed top-2 right-2 z-40 flex items-center space-x-1.5 px-2.5 py-1.5 bg-orange-800 hover:bg-orange-700 text-white rounded-md text-xs font-medium transition-colors"
        title={signedIn ? 'The graph is not updating. Show details' : 'Signed out, so no live updates. Show details'}
      >
        <WifiOff className="h-3.5 w-3.5" aria-hidden="true" />
        <span>{!signedIn ? 'Signed out' : lost ? `Not live since ${lost}` : 'Not connected'}</span>
      </button>
    );
  }

  return (
    <div
      role={signedIn ? 'alert' : 'status'}
      className="fixed top-0 left-0 right-0 h-auto z-40 bg-orange-800 text-white px-4 py-2 shadow-lg pointer-events-auto"
    >
      <div className="max-w-7xl mx-auto flex items-center justify-between">
        <div className="flex items-center space-x-3">
          <WifiOff className="h-4 w-4" aria-hidden="true" />

          <div className="flex flex-col">
            <div className="font-semibold text-sm">
              {!signedIn ? 'You are signed out' : lost ? `Connection to the server lost at ${lost}` : 'The server cannot be reached'}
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
            onClick={() => setIsDismissed(true)}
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
