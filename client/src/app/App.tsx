import { useEffect, useCallback, useState } from 'react'
import AppInitializer from './AppInitializer'
import { useSettingsStore } from '../store/settingsStore';
import { createLogger } from '../utils/loggerConfig';
import MainLayout from './MainLayout';
import { BotsDataProvider } from '../features/bots/contexts/BotsDataContext';
import { useAgentActivityStore } from '../features/bots/agentActivityStore';
import { useForgetPages } from '../features/bots/useForgetPages';
import { useSession } from '../services/session';
import { watchPerson } from './endSession';
import { useAgentTargetStore } from '../store/agentTargetStore';
import { dropHeldActions } from '../store/websocket/agentActionDispatch';
import { CommandPalette } from '../features/command-palette/components/CommandPalette';
import { initializeCommandPalette } from '../features/command-palette/defaultCommands';
import { registerSettingsCommands } from '../features/control-center/registry/paletteCommands';
import { HelpProvider } from '../features/help/components/HelpProvider';
import { registerSettingsHelp } from '../features/help/settingsHelp';
import { OnboardingProvider } from '../features/onboarding/components/OnboardingProvider';
import { Toaster } from '../features/design-system/components/Toast';
import { TooltipProvider } from '../features/design-system/components/Tooltip';
import { useBotsWebSocketIntegration } from '../features/bots/hooks/useBotsWebSocketIntegration';
import { DebugControlPanel } from '../components/DebugControlPanel';
import { ConnectionWarning } from '../components/ConnectionWarning';
import { GraphStaleNotice } from '../components/GraphStaleNotice';
import { LayoutRefusalNotice } from '../components/LayoutRefusalNotice';
import { useAutoBalanceNotifications } from '../hooks/useAutoBalanceNotifications';
import ErrorBoundary from '../components/ErrorBoundary';
import { useNostrAuth } from '../hooks/useNostrAuth';
import { OnboardingWizard } from '../components/OnboardingWizard';
import { LoadingScreen, StartupError } from '../components/LoadingScreen';
import { WorkerErrorModal } from '../components/WorkerErrorModal';
import solidPodService from '../services/SolidPodService';
import { fetchPowerUserStatus } from '../services/powerUserStatus';

const logger = createLogger('App');

// From before the first sign-in, and ahead of every component that listens to it.
watchPerson();

function App() {
  // Each stay of a person starts the page anew, except one that the server has refused the graph.
  const { epoch, refused } = useSession();
  const [start, setStart] = useState<{ epoch: number; state: 'initialized' | 'error'; error?: Error } | null>(null);
  const initializationState = start?.epoch === epoch ? start.state : refused !== null ? 'initialized' : 'loading';
  const initialized = useSettingsStore(state => state.initialized);

  // Auth state
  const { authenticated, isLoading: isAuthLoading, user } = useNostrAuth();

  useBotsWebSocketIntegration();

  useAutoBalanceNotifications();

  useForgetPages();

  // What agents did belongs to the session that watched it. These stores outlive the graph's components, so
  // they are emptied when the person changes, not on every renewal of the same sign-in.
  const pubkey = authenticated ? user?.pubkey : undefined;
  useEffect(() => {
    useAgentActivityStore.getState().clear();
    useAgentTargetStore.getState().clear();
    dropHeldActions();
  }, [pubkey]);

  // Update settings store with auth state and connect Solid WebSocket
  useEffect(() => {
    if (authenticated && user) {
      const settingsStore = useSettingsStore.getState();
      settingsStore.setAuthenticated(true);
      settingsStore.setUser({
        isPowerUser: user.isPowerUser,
        pubkey: user.pubkey
      });

      // The sign-in paths cannot know the power-user flag, so ask the server
      // (ER-26). Only an answer for this same user is applied.
      if (!user.isPowerUser) {
        const pubkey = user.pubkey;
        fetchPowerUserStatus(pubkey).then((isPowerUser) => {
          if (isPowerUser === null) return;
          const store = useSettingsStore.getState();
          if (store.user?.pubkey === pubkey) {
            store.setUser({ isPowerUser, pubkey });
          }
        });
      }

      // Connect Solid WebSocket for real-time pod notifications
      solidPodService.connectWebSocket();
    } else {
      const settingsStore = useSettingsStore.getState();
      settingsStore.setAuthenticated(false);
      settingsStore.setUser(null);

      // Disconnect Solid WebSocket when user logs out
      solidPodService.disconnect();
    }

    // Cleanup on unmount
    return () => {
      solidPodService.disconnect();
    };
  }, [authenticated, user]);

  

  useEffect(() => {
    
    if (initialized) {
      initializeCommandPalette();
      registerSettingsCommands();
      registerSettingsHelp();
    }
  }, [initialized])

  const handleInitialized = useCallback(() => {
    setStart({ epoch, state: 'initialized' });
    const settings = useSettingsStore.getState().settings;
    const debugEnabled = settings?.system?.debug?.enabled === true;
    if (debugEnabled) {
      logger.debug('Application initialized');
    }
  }, [epoch]);

  const handleInitializationError = useCallback((error: Error) => {
    setStart({ epoch, state: 'error', error });
  }, [epoch]);

  // Show loading screen while checking auth
  if (isAuthLoading) {
    return <LoadingScreen message="Checking your sign-in" />;
  }

  // A production demo build may bypass only the client-side onboarding screen.
  // Backend authorization remains enforced for protected API operations.
  const isDevelopment = process.env.NODE_ENV === 'development';
  const isPublicDemo = import.meta.env.VITE_PUBLIC_DEMO === 'true' &&
    window.location.hostname === 'junkiejarvis.com';
  const skipAuth = isPublicDemo || (isDevelopment && (
    window.location.search.includes('skipAuth=true') ||
    window.location.search.includes('test=visual')
  ));

  // Show login screen if not authenticated (unless testing bypass in dev mode)
  if (!authenticated && !skipAuth) {
    return <OnboardingWizard onComplete={() => {
      // Auth state update happens inside the wizard via nostrAuth
      // React re-renders automatically via useNostrAuth subscription
    }} />;
  }

  const renderContent = () => {
    switch (initializationState) {
      case 'loading':
        return <LoadingScreen message="Loading the graph" />;
      case 'error':
        return <StartupError reason={start?.error?.message} />;
      case 'initialized':
        return (
          <BotsDataProvider>
            <MainLayout />
          </BotsDataProvider>
        );
    }
  };

  return (
    <>
      <a href="#main-content" className="sr-only focus:not-sr-only focus:absolute focus:z-50 focus:p-4 focus:bg-white focus:text-black">Skip to graph</a>
      <TooltipProvider delayDuration={300} skipDelayDuration={100}>
        <HelpProvider>
          <OnboardingProvider>
            <ErrorBoundary key={epoch}>
              <div id="main-content">
              {renderContent()}
              </div>
              {initializationState === 'loading' && (
                <AppInitializer onInitialized={handleInitialized} onError={handleInitializationError} />
              )}
              {initializationState === 'initialized' && (
                <>
                  <ConnectionWarning />
                  <GraphStaleNotice />
                  <LayoutRefusalNotice />
                  <CommandPalette />
                  <DebugControlPanel />
                  <WorkerErrorModal />
                </>
              )}
            </ErrorBoundary>
          </OnboardingProvider>
        </HelpProvider>
      </TooltipProvider>
    </>
  );
}

// The one place toasts are shown: beside App, so it stays mounted while App
// moves between its loading, sign-in and main screens.
export default function AppRoot() {
  return (
    <>
      <App />
      <Toaster />
    </>
  );
}
