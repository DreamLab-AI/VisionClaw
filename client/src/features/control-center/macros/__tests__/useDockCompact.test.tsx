import React from 'react';
import { act, cleanup, render, renderHook, screen, waitFor } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { useDockCompact } from '../useDockCompact';
import { MacroBar } from '../MacroBar';

afterEach(() => { cleanup(); vi.unstubAllGlobals(); vi.restoreAllMocks(); });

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
    w.resize(801);
    expect(result.current.compact).toBe(false);
    w.resize(800);
    expect(result.current.compact).toBe(true);
    unmount();
    expect(w.listeners.size).toBe(0);
  });

  it('is told from a narrow one, where the Physics switch keeps its word below it', () => {
    windowOf(768);
    const { rerender } = render(<div className="cc-dock-body"><MacroBar /></div>);
    const bar = screen.getByTestId('macro-bar');
    const physics = () => screen.getByText('Physics').parentElement!.className;
    expect(bar.dataset.compact).toBe('true');
    expect(physics()).not.toContain('flex-col');
    expect(screen.getByText('Fit knowledge')).toBeTruthy();

    // The dock's content is wider than the room for it.
    vi.spyOn(HTMLElement.prototype, 'scrollWidth', 'get').mockReturnValue(840);
    vi.spyOn(HTMLElement.prototype, 'clientWidth', 'get').mockReturnValue(766);
    act(() => { window.dispatchEvent(new Event('resize')); });
    rerender(<div className="cc-dock-body"><MacroBar /></div>);
    expect(physics()).toContain('flex-col');
    expect(screen.queryByText('Fit knowledge')).toBeNull();
    expect(screen.getByRole('button', { name: 'Fit knowledge' })).toBeTruthy();
    expect(bar.dataset.compact).toBe('true');
  });

  it('folds in a high but narrow window too', () => {
    windowOf(950);
    vi.spyOn(HTMLElement.prototype, 'scrollWidth', 'get').mockReturnValue(1200);
    vi.spyOn(HTMLElement.prototype, 'clientWidth', 'get').mockReturnValue(766);
    render(<div className="cc-dock-body"><MacroBar /></div>);
    expect(screen.getByTestId('macro-bar').dataset.compact).toBe('true');
  });

  it('gives the folded dials to the keyboard: a dialog that takes the focus and leaves Tab alone', async () => {
    windowOf(768);
    render(<MacroBar />);
    const button = screen.getByTestId('dock-dials-menu');
    act(() => { button.focus(); button.click(); });
    const dials = await screen.findByRole('dialog', { name: 'Dials' });
    const sliders = [...dials.querySelectorAll<HTMLElement>('[role="slider"]')];
    expect(sliders).toHaveLength(5);
    expect(sliders.every((s) => s.tabIndex === 0)).toBe(true);
    expect(dials.contains(document.activeElement)).toBe(true);
    const tab = new KeyboardEvent('keydown', { key: 'Tab', bubbles: true, cancelable: true });
    act(() => { sliders[0].focus(); sliders[0].dispatchEvent(tab); });
    expect(tab.defaultPrevented).toBe(false);
    act(() => { document.activeElement!.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true })); });
    expect(screen.queryByRole('dialog', { name: 'Dials' })).toBeNull();
    await waitFor(() => expect(document.activeElement).toBe(button));
  });

  it('unfolds when the window grows wider, and measures anew when its height changes', () => {
    const w = windowOf(950);
    let content = 1200;
    vi.spyOn(HTMLElement.prototype, 'scrollWidth', 'get').mockImplementation(() => content);
    vi.spyOn(HTMLElement.prototype, 'clientWidth', 'get').mockReturnValue(1000);
    const at = window.innerWidth;
    const bar = () => screen.getByTestId('macro-bar').dataset.compact;
    const flat = () => !screen.getByText('Physics').parentElement!.className.includes('flex-col');
    render(<div className="cc-dock-body"><MacroBar /></div>);
    expect([bar(), flat()]).toEqual(['true', false]);

    content = 900; // folded, and now low: there is room for the words
    w.resize(768);
    expect([bar(), flat()]).toEqual(['true', true]);

    content = 1200;
    w.resize(950);
    expect(bar()).toBe('true');
    content = 900;
    vi.stubGlobal('innerWidth', at + 49);
    act(() => { window.dispatchEvent(new Event('resize')); });
    expect(bar()).toBe('false');
  });

  it('keeps the dials above their button when the window changes', async () => {
    windowOf(768);
    render(<MacroBar />);
    const button = screen.getByTestId('dock-dials-menu');
    let left = 260;
    button.getBoundingClientRect = () => ({ left, top: 700 }) as DOMRect;
    act(() => button.click());
    const dials = await screen.findByRole('dialog', { name: 'Dials' });
    expect(dials.style.left).toBe('260px');
    expect(dials.style.bottom).toBe(`${window.innerHeight - 700 + 8}px`);
    left = 78;
    act(() => { window.dispatchEvent(new Event('resize')); });
    expect(dials.style.left).toBe('78px');
  });
});
