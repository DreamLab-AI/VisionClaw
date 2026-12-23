/** Marks an agent from the server's reserved demo range, so it is never mistaken for real work. */
import React from 'react';

export const DemoBadge: React.FC = () => (
  <span className="flex-shrink-0 rounded border border-amber-500/50 px-1 text-[9px] uppercase tracking-wide text-amber-300">
    demo
  </span>
);
