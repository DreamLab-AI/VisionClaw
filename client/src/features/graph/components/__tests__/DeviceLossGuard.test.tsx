import React, { useEffect } from 'react';
import { act, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { reportStart, watchDeviceLoss } from '../../../../rendering/deviceLoss';
import { AUTO_RESTORE_DELAY_MS, DeviceLossGuard, REPEAT_LOSS_MS } from '../DeviceLossGuard';
import { heldCamera, heldSelection, trackCamera, trackSelection } from '../../state/heldView';

describe('DeviceLossGuard', () => {
  const mounted = vi.fn();
  const own = vi.fn();
  let renderer: { onDeviceLost: (info: object) => void };
  const Canvas = () => {
    useEffect(() => { mounted(); }, []);
    return <div>canvas</div>;
  };
  const lose = () => act(() => renderer.onDeviceLost({ api: 'WebGPU', message: 'gone' }));
  const pass = (ms: number) => act(() => { vi.advanceTimersByTime(ms); });

  beforeEach(() => {
    vi.useFakeTimers();
    mounted.mockClear();
    own.mockClear();
    renderer = { onDeviceLost: own };
    watchDeviceLoss(renderer);
  });
  afterEach(() => vi.useRealTimers());

  it('says the device was reset, and Restore rebuilds the canvas', () => {
    render(<DeviceLossGuard><Canvas /></DeviceLossGuard>);
    lose();
    expect(own).toHaveBeenCalledTimes(1);
    expect(screen.getByRole('alert').textContent).toContain('The graphics device was reset');
    fireEvent.click(screen.getByRole('button', { name: 'Restore' }));
    expect(screen.queryByRole('alert')).toBeNull();
    expect(mounted).toHaveBeenCalledTimes(2);
    // The click replaced the automatic rebuild.
    pass(REPEAT_LOSS_MS);
    expect(mounted).toHaveBeenCalledTimes(2);
  });

  it('rebuilds by itself once, then waits for the user', () => {
    render(<DeviceLossGuard><Canvas /></DeviceLossGuard>);
    lose();
    pass(AUTO_RESTORE_DELAY_MS);
    expect(mounted).toHaveBeenCalledTimes(2);
    lose();
    pass(REPEAT_LOSS_MS * 2);
    expect(mounted).toHaveBeenCalledTimes(2);
    expect(screen.getByRole('button', { name: 'Restore' })).toBeTruthy();
  });

  it('holds the camera and selection for the new canvas, and drops them when it goes', () => {
    const stop = trackCamera(() => ({ position: [1, 2, 3], target: [4, 5, 6] }));
    trackSelection('7');
    const { unmount } = render(<DeviceLossGuard><Canvas /></DeviceLossGuard>);
    expect(heldSelection()).toBeNull();
    lose();
    pass(AUTO_RESTORE_DELAY_MS);
    expect(heldCamera()).toEqual({ position: [1, 2, 3], target: [4, 5, 6] });
    expect(heldSelection()).toBe('7');
    unmount();
    expect(heldCamera()).toBeNull();
    stop();
    trackSelection(null);
  });

  const start = (create: () => Promise<unknown>, canvas = { isConnected: true }) =>
    act(async () => { await reportStart(canvas, create).catch(() => undefined); });
  const refuse = () => Promise.reject(new Error('no adapter'));

  it('says so when the rebuilt canvas gets no renderer, and keeps the camera for the next try', async () => {
    const stop = trackCamera(() => ({ position: [1, 2, 3], target: [4, 5, 6] }));
    render(<DeviceLossGuard><Canvas /></DeviceLossGuard>);
    lose();
    pass(AUTO_RESTORE_DELAY_MS);
    expect(screen.queryByRole('alert')).toBeNull();
    // The failed canvas has no camera of its own.
    stop();
    await start(refuse);
    expect(screen.getByRole('alert').textContent).toContain('The graph could not be drawn');
    pass(REPEAT_LOSS_MS * 2);
    expect(mounted).toHaveBeenCalledTimes(2);
    fireEvent.click(screen.getByRole('button', { name: 'Try again' }));
    expect(mounted).toHaveBeenCalledTimes(3);
    expect(heldCamera()).toEqual({ position: [1, 2, 3], target: [4, 5, 6] });
    await start(() => Promise.resolve({}));
    expect(screen.queryByRole('alert')).toBeNull();
  });

  it('clears the message when a later attempt works, and ignores a canvas already replaced', async () => {
    render(<DeviceLossGuard><Canvas /></DeviceLossGuard>);
    await start(refuse, { isConnected: false });
    expect(screen.queryByRole('alert')).toBeNull();
    await start(refuse);
    expect(screen.getByRole('alert')).toBeTruthy();
    await start(() => Promise.resolve({}));
    expect(screen.queryByRole('alert')).toBeNull();
  });
});
