/**
 * MacroDial — radial dial control for the L1 macro row (Density, Luminosity,
 * Motion, Focus, Atmosphere). design-spec.md §1.1, §5, §6.2.
 *
 * Pointer drag (vertical delta), keyboard arrows (± step), full ARIA slider
 * semantics. Fires onChange continuously during drag (immediate, no
 * transition on the indicator per §5.3) and onCommit once on release/keyup
 * so callers can pulse an echo without spamming it per-tick.
 */

import React, { useCallback, useRef, useState } from 'react';
import type { LucideIcon } from 'lucide-react';
import { Users } from 'lucide-react';
import { cn } from '../../../utils/classNameUtils';
import type { DialTravel } from '../registry/types';
import '../styles/control-center.css';

export interface MacroDialProps {
  id: string;
  label: string;
  icon: LucideIcon;
  /** Normalised dial position, 0..1. */
  value: number;
  onChange: (t: number) => void;
  /** Fired once on drag release / keyup, with the last position; not when nothing was moved. */
  onCommit?: (t: number) => void;
  /** Takes the arrow keys' steps in place of onChange. */
  onStep?: (by: number) => void;
  /** Where a drag starts and how far it may go, asked when it begins; else `value`, 0 to 1. */
  travel?: () => DialTravel;
  step?: number;
  disabled?: boolean;
  size?: number;
  accentColor?: string;
  /** Plain-language readout of what the dial currently sets (announced as aria-valuetext). */
  valueText?: string;
  /** The dial writes the shared layout document: show the "affects everyone" marker. */
  shared?: boolean;
  /** Storage scope of the dial's writes (data-scope; ADR-2189 §2). */
  scope?: 'shared' | 'server' | 'browser';
  /** Plain text for a non-shared scope, appended to the accessible value. */
  scopeText?: string;
  /** A further line of the tooltip and accessible value, such as the layout mode. */
  context?: string;
}

/** Text appended to a shared dial's tooltip and accessible value (ADR-2189 §2). */
export const SHARED_DIAL_TEXT = 'Changes the layout for everyone';

const CLAMP = (n: number) => Math.min(1, Math.max(0, n));
// Drag distance (px) that spans the full 0..1 range.
const DRAG_RANGE_PX = 140;
// Arc sweep: 270° gauge, starting at -135° (pointing up-left) through +135°.
const ARC_START_DEG = -135;
const ARC_SWEEP_DEG = 270;

export const MacroDial: React.FC<MacroDialProps> = ({
  id,
  label,
  icon: Icon,
  value,
  onChange,
  onCommit,
  onStep,
  travel,
  step = 0.05,
  disabled = false,
  size = 48,
  accentColor,
  valueText,
  shared = false,
  scope,
  scopeText,
  context,
}) => {
  const pct = Math.round(CLAMP(value) * 100);
  const where = shared ? SHARED_DIAL_TEXT : scopeText;
  const ariaValueText = `${pct}%${valueText ? ` — ${valueText}` : ''}${context ? `. ${context}` : ''}${where ? `. ${where}` : ''}`;
  const title = [`${label}: ${valueText ?? `${pct}%`}`, context, where].filter(Boolean).join('\n');
  const [dragging, setDragging] = useState(false);
  const dragStartRef = useRef<({ y: number; last?: number } & DialTravel) | null>(null);
  const reach = useCallback((): DialTravel => travel?.() ?? { at: value, min: 0, max: 1 }, [travel, value]);

  const radius = size / 2 - 4;
  const circumference = (ARC_SWEEP_DEG / 360) * 2 * Math.PI * radius;
  const dashOffset = circumference * (1 - CLAMP(value));

  const handlePointerDown = useCallback(
    (e: React.PointerEvent<HTMLDivElement>) => {
      if (disabled) return;
      (e.target as Element).setPointerCapture?.(e.pointerId);
      dragStartRef.current = { y: e.clientY, ...reach() };
      setDragging(true);
    },
    [disabled, reach]
  );

  const handlePointerMove = useCallback(
    (e: React.PointerEvent<HTMLDivElement>) => {
      if (!dragging || !dragStartRef.current) return;
      const dy = dragStartRef.current.y - e.clientY;
      if (dy === 0 && dragStartRef.current.last === undefined) return; // touched, not moved
      const { at, min, max } = dragStartRef.current;
      const next = Math.min(max, Math.max(min, at + dy / DRAG_RANGE_PX));
      dragStartRef.current.last = next;
      onChange(next);
    },
    [dragging, onChange]
  );

  const endDrag = useCallback(
    (e: React.PointerEvent<HTMLDivElement>) => {
      if (!dragging) return;
      (e.target as Element).releasePointerCapture?.(e.pointerId);
      setDragging(false);
      const last = dragStartRef.current?.last;
      dragStartRef.current = null;
      if (last !== undefined) onCommit?.(last);
    },
    [dragging, onCommit]
  );

  const handleKeyDown = useCallback(
    (e: React.KeyboardEvent<HTMLDivElement>) => {
      if (disabled) return;
      const by = { ArrowUp: step, ArrowRight: step, ArrowDown: -step, ArrowLeft: -step }[e.key];
      if (onStep && by !== undefined) {
        e.preventDefault();
        onStep(by);
        return;
      }
      let next: number | null = null;
      switch (e.key) {
        case 'ArrowUp':
        case 'ArrowRight':
          next = CLAMP(value + step);
          break;
        case 'ArrowDown':
        case 'ArrowLeft':
          next = CLAMP(value - step);
          break;
        case 'Home':
          next = reach().min;
          break;
        case 'End':
          next = reach().max;
          break;
        default:
          return;
      }
      e.preventDefault();
      onChange(next);
      onCommit?.(next);
    },
    [disabled, onChange, onCommit, onStep, reach, step, value]
  );

  return (
    <div
      className="flex flex-col items-center gap-1"
      style={{ width: size + 16 }}
    >
      <div
        id={id}
        data-testid={`macro-${id}`}
        data-dragging={dragging}
        role="slider"
        tabIndex={disabled ? -1 : 0}
        aria-label={label}
        aria-valuemin={0}
        aria-valuemax={1}
        aria-valuenow={Number(value.toFixed(3))}
        aria-valuetext={ariaValueText}
        title={title}
        data-scope={scope ?? (shared ? 'shared' : 'browser')}
        aria-disabled={disabled}
        aria-orientation="vertical"
        className={cn('cc-macro-dial relative', disabled && 'opacity-50 pointer-events-none')}
        style={{ width: size, height: size }}
        onPointerDown={handlePointerDown}
        onPointerMove={handlePointerMove}
        onPointerUp={endDrag}
        onPointerCancel={endDrag}
        onKeyDown={handleKeyDown}
      >
        <svg width={size} height={size} viewBox={`0 0 ${size} ${size}`} className="pointer-events-none">
          <circle
            cx={size / 2}
            cy={size / 2}
            r={radius}
            fill="none"
            stroke="hsl(var(--secondary))"
            strokeWidth={3}
            strokeDasharray={`${circumference} ${circumference}`}
            strokeDashoffset={0}
            strokeLinecap="round"
            transform={`rotate(${ARC_START_DEG} ${size / 2} ${size / 2})`}
            opacity={0.35}
          />
          <circle
            cx={size / 2}
            cy={size / 2}
            r={radius}
            fill="none"
            stroke={accentColor ?? 'hsl(var(--primary))'}
            strokeWidth={3}
            strokeDasharray={`${circumference} ${circumference}`}
            strokeDashoffset={dashOffset}
            strokeLinecap="round"
            transform={`rotate(${ARC_START_DEG} ${size / 2} ${size / 2})`}
            className="cc-macro-dial-indicator"
          />
        </svg>
        <Icon
          size={size * 0.32}
          className="absolute top-1/2 left-1/2 -translate-x-1/2 -translate-y-1/2 text-foreground pointer-events-none"
        />
        {shared && (
          <span
            aria-hidden="true"
            data-testid={`macro-${id}-shared`}
            className="absolute -top-0.5 -right-0.5 flex items-center justify-center h-4 w-4 rounded-full bg-amber-500/90 text-black pointer-events-none"
          >
            <Users size={9} />
          </span>
        )}
      </div>
      <span className="cc-field-label select-none">{label}</span>
    </div>
  );
};

MacroDial.displayName = 'MacroDial';

export default MacroDial;
