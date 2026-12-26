/** Under Layout › Hierarchy: says when two shapes are on at once, and offers to keep one of them. */
import React, { useMemo } from 'react';
import { useSettingsStore } from '../../../store/settingsStore';
import { hierarchyConflict } from '../registry/hierarchyShapes';
import { applySettingWrites } from '../state/settingWrites';

export const HierarchyNotice: React.FC = () => {
  const settings = useSettingsStore((s) => s.settings);
  const conflict = useMemo(
    () => hierarchyConflict((path) => path.split('.').reduce<unknown>((o, k) => (o as Record<string, unknown> | undefined)?.[k], settings)),
    [settings]
  );
  if (!conflict) return null;
  const names = conflict.on.map((s) => s.label.toLowerCase());
  return (
    <div role="status" data-testid="hierarchy-conflict" className="cc-row rounded-md border border-amber-500/40 px-2 py-1.5">
      <p className="text-[11px] text-foreground">
        {`${names.slice(0, -1).join(', ')} and ${names[names.length - 1]}`.replace(/^./, (c) => c.toUpperCase())} are on
        together and arrange the same nodes in different ways. One at a time gives a clear shape.
      </p>
      <div className="mt-1 flex flex-wrap gap-1.5">
        {conflict.keep.map(({ shape, writes }) => (
          <button
            key={shape.id}
            type="button"
            data-testid={`hierarchy-keep-${shape.id}`}
            onClick={() => applySettingWrites(writes)}
            className="rounded border border-border/60 px-2 py-1 text-[11px] text-foreground hover:bg-white/5 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"
          >
            Keep only {shape.label.toLowerCase()}
          </button>
        ))}
      </div>
    </div>
  );
};

export default HierarchyNotice;
