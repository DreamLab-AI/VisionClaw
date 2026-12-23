import React, { useEffect, useState } from 'react';
import { Lock } from 'lucide-react';
import { webSocketService } from '../store/websocketStore';
import type { LayoutWriteRefusedMessage } from '../types/websocketTypes';

/** How long a refusal stays on screen. */
const SHOWN_MS = 10_000;

/**
 * Says why the server refused to move or pin a node (ADR-2010). Without it a
 * user whose role is too low sees a dragged node spring back for no reason.
 */
export const LayoutRefusalNotice: React.FC = () => {
  // A new object for each refusal, so a repeat starts the time again.
  const [refusal, setRefusal] = useState<{ message: string } | null>(null);

  useEffect(
    () =>
      webSocketService.on('layoutWriteRefused', (data: unknown) => {
        const { message } = data as LayoutWriteRefusedMessage['data'];
        setRefusal({ message });
      }),
    [],
  );

  useEffect(() => {
    if (!refusal) return;
    const timer = setTimeout(() => setRefusal(null), SHOWN_MS);
    return () => clearTimeout(timer);
  }, [refusal]);

  if (!refusal) return null;

  return (
    <div
      role="alert"
      // h-auto: base.css makes every direct child div of #root full height.
      className="fixed h-auto bottom-4 left-1/2 -translate-x-1/2 z-40 flex items-center space-x-3 max-w-lg px-4 py-2 bg-orange-600/95 text-white text-xs rounded-md shadow-lg backdrop-blur-sm pointer-events-auto"
    >
      <Lock className="h-4 w-4 shrink-0" />
      <span>{refusal.message}</span>
      <button
        onClick={() => setRefusal(null)}
        className="px-1.5 py-1 bg-white/10 hover:bg-white/20 rounded-md transition-colors"
        aria-label="Dismiss"
      >
        ✕
      </button>
    </div>
  );
};
