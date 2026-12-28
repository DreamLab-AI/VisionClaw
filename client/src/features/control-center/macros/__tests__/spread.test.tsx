/** Spread moves the stored numbers by a ratio; the way back gives them again (ADR-2272). */
import React from 'react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act, cleanup, fireEvent, render, screen } from '@testing-library/react';
import { MACROS_BY_ID } from '../../registry/macros';
import { spreadPosition, spreadStep, spreadWrites } from '../../registry/spread';
import { PHYSICS_PREFIX as P } from '../../registry/physicsSettings';
import { applySettingWrites } from '../../state/settingWrites';
import { useSettingsStore } from '../../../../store/settingsStore';
import { autoSaveManager } from '../../../../store/autoSaveManager';
import { MacroDial } from '../../primitives/MacroDial';
import { useMacro } from '../useMacro';

const OWNER = { linLogMode: true, scalingRatio: 0.1, centerGravityK: 0.13, repelK: 135.26, restLength: 221.57 };
type Numbers = Record<string, number | boolean>;
const reader = (n: Numbers) => (path: string) => n[path.slice(P.length)];
const after = (n: Numbers, writes: { path: string; value: number }[]): Numbers => ({ ...n, ...Object.fromEntries(writes.map((w) => [w.path.slice(P.length), w.value])) });
const step = (n: Numbers, by: number) => after(n, spreadStep(by, reader(n)));
/** What the server keeps and serves again. */
const kept = (n: Numbers): Numbers => Object.fromEntries(Object.entries(n).map(([k, v]) => [k, typeof v === 'number' ? Math.fround(v) : v]));

describe('a step', () => {
  it.each([true, false])('and its opposite leave the stored numbers, LinLog %s', (linLogMode) => {
    const start = { ...OWNER, linLogMode };
    for (const by of [0.1, -0.1, 0.05, -0.05]) {
      const once = step(start, by);
      expect(once).not.toEqual(start);
      expect(step(once, -by)).toEqual(start);
      expect(step(step(step(step(start, by), by), -by), -by)).toEqual(start);
      // read again from the server in between, which keeps 32 bits
      const there = step(kept(start), by);
      expect(kept(step(kept(step(start, by)), -by))).toEqual(kept(start));
    }
  });

  it('brings any number back, on this device to the last bit', () => {
    for (let i = 1; i < 400; i++) {
      const start: Numbers = { linLogMode: true, scalingRatio: 0.012 * 1.011 ** i, centerGravityK: 0.9 / (1 + i / 7) };
      for (const by of [0.1, -0.1]) {
        const there = step(start, by);
        if (there.scalingRatio === start.scalingRatio) continue; // refused
        expect(step(there, -by)).toEqual(start);
        const elsewhere = spreadWrites(-by, reader(kept(there)), 'stop');
        expect(Math.abs(elsewhere[0].value / (start.scalingRatio as number) - 1)).toBeLessThan(1e-6);
        expect(kept(step(kept(step(start, by)), -by))).toEqual(kept(start));
      }
    }
  });

  it('starts from what somebody else has stored since', () => {
    const there = step(OWNER, 0.1);
    const other = { ...there, centerGravityK: 0.3 };
    const back = step(other, -0.1);
    expect(back.centerGravityK).toBeCloseTo(0.3 * 4 ** 0.1, 6);
    expect(back.scalingRatio).toBeCloseTo(0.1, 6);
  });

  it('is refused for all of them when one would pass its end', () => {
    for (const n of [
      { ...OWNER, scalingRatio: 0.8 },
      { ...OWNER, linLogMode: false, restLength: 390 },
    ]) expect(spreadStep(0.1, reader(n))).toEqual([]);
    expect(spreadStep(-0.1, reader({ ...OWNER, centerGravityK: 0.95 }))).toEqual([]);
  });

  it('reaches the end itself, and lets a number beyond it come back only', () => {
    let n: Numbers = OWNER;
    for (let i = 0; i < 5; i++) n = step(n, 0.1);
    expect(n.scalingRatio).toBeCloseTo(1, 9);
    expect(step(n, 0.1)).toEqual(n);
    const beyond = { ...OWNER, scalingRatio: 20 };
    expect(step(beyond, 0.1)).toEqual(beyond);
    expect(step(beyond, -0.1).scalingRatio).toBeLessThan(20);
  });

  it('leaves a 0 alone, and a repulsion of 0 altogether', () => {
    expect(step({ ...OWNER, centerGravityK: 0 }, 0.1).centerGravityK).toBe(0);
    expect(spreadWrites(0.1, reader({ ...OWNER, linLogMode: false, repelK: 0 }), 'stop')).toEqual([]);
  });
});

const Dial: React.FC = () => {
  const { value, valueText, onChange, onCommit, onStep, travel } = useMacro(MACROS_BY_ID.density);
  return <MacroDial id="density" label="Spread" icon={() => null as never} value={value} valueText={valueText} onChange={onChange} onCommit={onCommit} onStep={onStep} travel={travel} />;
};
const now = (): Numbers => Object.fromEntries(Object.keys(OWNER).map((k) => [k, useSettingsStore.getState().get(`${P}${k}` as never) as number]));

describe('the dial', () => {
  const queued = vi.spyOn(autoSaveManager, 'queueChange');
  beforeEach(() => {
    applySettingWrites(Object.entries(OWNER).map(([k, value]) => ({ path: P + k, value })));
    vi.stubGlobal('requestAnimationFrame', (f: FrameRequestCallback) => { f(0); return 1; });
    queued.mockClear();
    render(<Dial />);
  });
  afterEach(() => { cleanup(); vi.unstubAllGlobals(); });
  const dial = () => screen.getByTestId('macro-density');
  // jsdom has no PointerEvent, and testing-library's stand-in drops clientY.
  const at = (name: 'down' | 'move' | 'up', dy: number) => fireEvent(dial(), new MouseEvent(`pointer${name}`, { bubbles: true, clientY: 200 - dy }));

  it('stands at the middle for the stored 0.1', () => {
    expect(spreadPosition(reader(OWNER))).toBeCloseTo(0.5, 9);
    expect(Number(dial().getAttribute('aria-valuenow'))).toBe(0.5);
  });

  it('writes nothing when it is touched and not moved', () => {
    at('down', 0);
    at('move', 0);
    at('up', 0);
    expect(queued).not.toHaveBeenCalled();
    expect(now()).toEqual(OWNER);
  });

  it('moves from the stored numbers without a jump', () => {
    at('down', 0);
    at('move', 1);
    expect(now().centerGravityK).toBeCloseTo(0.13 * 0.25 ** (1 / 140), 6);
    expect(now().scalingRatio).toBeCloseTo(0.1 * 100 ** (1 / 140), 6);
    expect([now().repelK, now().restLength]).toEqual([135.26, 221.57]);
  });

  it('back where the drag began the stored numbers are back, from beyond an end too', () => {
    at('down', 0);
    for (const dy of [3, 40, 400, -400, 17]) at('move', dy);
    expect(now()).not.toEqual(OWNER);
    at('move', 0);
    at('up', 0);
    expect(now()).toEqual(OWNER);
  });

  it('stops for all of them together', () => {
    act(() => applySettingWrites([{ path: `${P}centerGravityK`, value: 0.8 }]));
    at('down', 0);
    at('move', -70);
    at('up', -70);
    const turns = Math.log(1 / 0.8) / Math.log(4);
    expect(now().centerGravityK).toBeCloseTo(1, 6);
    expect(now().scalingRatio).toBeCloseTo(0.1 * 100 ** -turns, 6);
  });

  it('keeps a number stored beyond the dial while it is let go', () => {
    act(() => applySettingWrites([{ path: `${P}scalingRatio`, value: 5 }]));
    at('down', 0);
    at('move', -14);
    const moved = now();
    expect(moved.scalingRatio).toBeCloseTo(5 * 100 ** -0.1, 6);
    at('up', -14);
    expect(now()).toEqual(moved);
  });

  const drag = (dy: number) => { at('down', 0); at('move', dy); at('up', dy); };

  it('goes back past its end as far as the number it brought in from there, and no further', () => {
    act(() => applySettingWrites([{ path: `${P}scalingRatio`, value: 5 }]));
    const start = now();
    drag(-14);
    expect(now().scalingRatio).toBeCloseTo(5 * 100 ** -0.1, 6);
    drag(14);
    expect(now().scalingRatio).toBeCloseTo(5, 6);
    expect(now().centerGravityK).toBeCloseTo(start.centerGravityK as number, 6);
    drag(70);
    expect(now().scalingRatio).toBeCloseTo(5, 6);
    drag(-140);
    fireEvent.keyDown(dial(), { key: 'End' });
    expect(now().scalingRatio).toBeCloseTo(5, 6);
  });

  it('forgets where a number was once somebody else has written it', () => {
    act(() => applySettingWrites([{ path: `${P}scalingRatio`, value: 5 }]));
    drag(-14);
    act(() => applySettingWrites([{ path: `${P}scalingRatio`, value: 2 }]));
    drag(70);
    expect(now().scalingRatio).toBe(2);
  });

  it('an arrow key and its opposite leave the stored numbers', () => {
    for (const key of ['ArrowUp', 'ArrowUp', 'ArrowDown', 'ArrowDown', 'ArrowDown', 'ArrowUp']) fireEvent.keyDown(dial(), { key });
    expect(now()).toEqual(OWNER);
    fireEvent.keyDown(dial(), { key: 'ArrowUp' });
    expect(now()).not.toEqual(OWNER);
  });
});

it('any dial that is touched and not moved asks for nothing', () => {
  const onChange = vi.fn();
  const onCommit = vi.fn();
  render(<MacroDial id="x" label="X" icon={() => null as never} value={0.4} onChange={onChange} onCommit={onCommit} />);
  const dial = screen.getByTestId('macro-x');
  for (const name of ['pointerdown', 'pointermove', 'pointerup']) fireEvent(dial, new MouseEvent(name, { bubbles: true, clientY: 200 }));
  expect(onChange).not.toHaveBeenCalled();
  expect(onCommit).not.toHaveBeenCalled();
  cleanup();
});
