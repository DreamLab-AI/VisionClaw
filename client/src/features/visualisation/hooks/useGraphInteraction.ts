import { useCallback, useRef, useState, useEffect } from 'react';
import { createLogger } from '../../../utils/loggerConfig';
import { debugState } from '../../../utils/clientDebugState';

const logger = createLogger('useGraphInteraction');

export interface GraphInteractionState {
  hasActiveInteractions: boolean;
  interactionCount: number;
  lastInteractionTime: number;
  isUserInteracting: boolean; 
}

export interface UseGraphInteractionOptions {
  interactionTimeoutMs?: number;
  onInteractionStateChange?: (isInteracting: boolean) => void;
}

export const useGraphInteraction = (options: UseGraphInteractionOptions = {}) => {
  const {
    interactionTimeoutMs = 500,
    onInteractionStateChange
  } = options;

  const [interactionState, setInteractionState] = useState<GraphInteractionState>({
    hasActiveInteractions: false,
    interactionCount: 0,
    lastInteractionTime: 0,
    isUserInteracting: false
  });

  const activeInteractionsRef = useRef(new Set<string>());
  const interactionTimeoutRef = useRef<NodeJS.Timeout | null>(null);
  const lastInteractionTimeRef = useRef(Date.now());

  const startInteraction = useCallback((nodeId: string) => {
    activeInteractionsRef.current.add(nodeId);

    const now = Date.now();
    const newInteractionCount = activeInteractionsRef.current.size;
    const wasInteracting = interactionState.isUserInteracting;

    lastInteractionTimeRef.current = now;
    setInteractionState(prev => ({
      ...prev,
      hasActiveInteractions: true,
      interactionCount: newInteractionCount,
      lastInteractionTime: now,
      isUserInteracting: true
    }));

    if (interactionTimeoutRef.current) {
      clearTimeout(interactionTimeoutRef.current);
      interactionTimeoutRef.current = null;
    }

    if (!wasInteracting) {
      if (onInteractionStateChange) {
        onInteractionStateChange(true);
      }
    }

    if (debugState.isEnabled()) {
      logger.debug(`Started interaction for node ${nodeId}. Active interactions: ${newInteractionCount}`);
    }
  }, [interactionState.isUserInteracting, onInteractionStateChange]);

  const endInteraction = useCallback((nodeId: string | null) => {
    if (!nodeId) return;

    activeInteractionsRef.current.delete(nodeId);

    const newInteractionCount = activeInteractionsRef.current.size;
    const hasInteractions = newInteractionCount > 0;

    setInteractionState(prev => ({
      ...prev,
      hasActiveInteractions: hasInteractions,
      interactionCount: newInteractionCount,
      isUserInteracting: hasInteractions
    }));

    if (!hasInteractions) {
      interactionTimeoutRef.current = setTimeout(() => {
        
        if (activeInteractionsRef.current.size === 0) {
          setInteractionState(prev => ({
            ...prev,
            isUserInteracting: false
          }));

          if (onInteractionStateChange) {
            onInteractionStateChange(false);
          }

          if (debugState.isEnabled()) {
            logger.debug('All interactions ended');
          }
        }
        interactionTimeoutRef.current = null;
      }, interactionTimeoutMs);
    }

    if (debugState.isEnabled()) {
      logger.debug(`Ended interaction for node ${nodeId}. Active interactions: ${newInteractionCount}`);
    }
  }, [interactionTimeoutMs, onInteractionStateChange]);

  const shouldSendPositionUpdates = useCallback(() => {
    return activeInteractionsRef.current.size > 0;
  }, []);

  const getActiveNodes = useCallback(() => {
    return Array.from(activeInteractionsRef.current);
  }, []);

  useEffect(() => {
    return () => {
      if (interactionTimeoutRef.current) {
        clearTimeout(interactionTimeoutRef.current);
      }
      activeInteractionsRef.current.clear();
    };
  }, []);

  return {
    interactionState,
    lastInteractionTimeRef,
    startInteraction,
    endInteraction,
    shouldSendPositionUpdates,
    getActiveNodes
  };
};

export default useGraphInteraction;