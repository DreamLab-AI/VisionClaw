/**
 * CornerPanel: what a chip in a bottom corner opens (ADR-2189 §4). Every one is pinned to its edge of
 * the screen, above the dock, beside the settings panel or the drawer where one is open. It never moves the chips and never
 * lies on the dock's controls, and the legend and the camera keep clear of it. One is open per side.
 */
import React, { useCallback, useEffect } from 'react';
import { cn } from '../../../utils/classNameUtils';
import { useControlCenterUI, type CornerSide } from '../state/useControlCenterUI';
import { GlassPanel, type GlassPanelProps } from './GlassPanel';

export interface CornerPanelState {
  /** Goes on the element around chip and panel as `data-corner-item`: Escape finds the panel by it. */
  cornerId: string;
  open: boolean;
  /** Opening one closes the other of its side. */
  setOpen: (open: boolean) => void;
  toggle: () => void;
  /** Open only where no other panel is in use: for a panel that opens by itself. */
  offer: () => void;
}

/** The open state of the panel `id` at `side`. */
export function useCornerPanel(side: CornerSide, id: string): CornerPanelState {
  const open = useControlCenterUI((s) => s.cornerPanel[side] === id);
  const setOpen = useCallback((next: boolean) => {
    const { cornerPanel, setCornerPanel } = useControlCenterUI.getState();
    if (next) setCornerPanel(side, id);
    else if (cornerPanel[side] === id) setCornerPanel(side, null);
  }, [side, id]);
  const toggle = useCallback(() => setOpen(useControlCenterUI.getState().cornerPanel[side] !== id), [side, id, setOpen]);
  const offer = useCallback(() => {
    if (useControlCenterUI.getState().cornerPanel[side] === null) setOpen(true);
  }, [side, setOpen]);
  useEffect(() => () => setOpen(false), [setOpen]);
  return { cornerId: id, open, setOpen, toggle, offer };
}

export interface CornerPanelProps extends GlassPanelProps {
  side: CornerSide;
}

export const CornerPanel: React.FC<CornerPanelProps> = ({ side, className, style, ...rest }) => {
  const drawerOpen = useControlCenterUI((s) => s.drawerTab !== null);
  const settingsWidth = useControlCenterUI((s) => (s.openPanel ? s.panelWidth : null));
  const neighbour = side === 'right' ? (drawerOpen ? 'var(--cc-drawer-width)' : null)
    : settingsWidth === null ? null : `${settingsWidth}px`;
  // Beside its neighbour as far as the window reaches, and never out of it.
  const edge = neighbour
    ? `min(var(--cc-edge) + ${neighbour} + 0.5rem, 100vw - var(--cc-corner-panel-width) - var(--cc-edge))` : 'var(--cc-edge)';
  return (
    <GlassPanel
      elevation="overlay"
      role="region"
      data-scene-occluder=""
      className={cn('cc-corner-panel overflow-y-auto p-3 text-foreground', className)}
      style={{ position: 'fixed', [side]: edge, ...style }}
      {...rest}
    />
  );
};
