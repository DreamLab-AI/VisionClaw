import { act, renderHook } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { useDockCompact } from '../useDockCompact';

afterEach(() => vi.unstubAllGlobals());

/** A window whose height answers the media query and can be changed. */
function windowOf(height: number) {
  const listeners = new Set<() => void>();
  const state = { height };
  vi.stubGlobal('matchMedia', (query: string) => {
    const limit = Number(/max-height: (\d+)px/.exec(query)?.[1]);
    return {
      get matches() { return state.height <= limit; },
      addEventListener: (_: string, fn: () => void) => listeners.add(fn),
      removeEventListener: (_: string, fn: () => void) => listeners.delete(fn),
    };
  });
  return { resize: (h: number) => act(() => { state.height = h; listeners.forEach((fn) => fn()); }), listeners };
}

describe('the dock in a low window', () => {
  it('folds its dials on a laptop screen and opens them again in a higher window', () => {
    const w = windowOf(768);
    const { result, unmount } = renderHook(() => useDockCompact<HTMLDivElement>());
    expect(result.current.compact).toBe(true);
    w.resize(950);
    expect(result.current.compact).toBe(false);
    w.resize(700);
    expect(result.current.compact).toBe(true);
    unmount();
    expect(w.listeners.size).toBe(0);
  });
});
