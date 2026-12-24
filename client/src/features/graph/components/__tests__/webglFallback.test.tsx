import React from 'react';
import { act, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

const fallBackToWebGL = vi.hoisted(() => vi.fn<() => boolean>());
vi.mock('../../../../rendering/rendererFactory', () => ({ fallBackToWebGL }));
vi.mock('../GraphCanvas', () => ({ default: () => null }));
vi.mock('../GraphLoadOverlay', () => ({ GraphLoadOverlay: () => null }));

import { watchDeviceLoss } from '../../../../rendering/deviceLoss';
import { AUTO_RESTORE_DELAY_MS, DeviceLossGuard, REPEAT_LOSS_MS } from '../DeviceLossGuard';
import { CanvasErrorBoundary } from '../GraphCanvasWrapper';

describe('fallback to WebGL2 after WebGPU failed while running', () => {
  let working = false;
  const Canvas = () => {
    if (!working) throw new Error('device gone');
    return <div>picture</div>;
  };

  beforeEach(() => {
    working = false;
    fallBackToWebGL.mockReset();
    vi.spyOn(console, 'error').mockImplementation(() => undefined);
  });
  afterEach(() => {
    vi.restoreAllMocks();
    vi.useRealTimers();
  });

  it('draws again by itself when WebGL2 works', () => {
    fallBackToWebGL.mockImplementationOnce(() => (working = true)).mockReturnValue(false);
    render(<CanvasErrorBoundary><Canvas /></CanvasErrorBoundary>);
    expect(screen.getByText('picture')).toBeTruthy();
    expect(screen.queryByText('3D Rendering Error')).toBeNull();
  });

  it('shows an error that stays, and Retry tries again', () => {
    fallBackToWebGL.mockReturnValueOnce(true).mockReturnValue(false);
    render(<CanvasErrorBoundary><Canvas /></CanvasErrorBoundary>);
    expect(screen.getByText('3D Rendering Error')).toBeTruthy();
    working = true;
    fireEvent.click(screen.getByRole('button', { name: 'Retry' }));
    expect(screen.getByText('picture')).toBeTruthy();
  });

  it('answers a second device loss with WebGL2, and a third with the message', () => {
    vi.useFakeTimers();
    fallBackToWebGL.mockReturnValueOnce(true).mockReturnValue(false);
    const renderer: { onDeviceLost?: (info: object) => void } = {};
    watchDeviceLoss(renderer);
    const lose = () => act(() => renderer.onDeviceLost?.({}));
    const pass = (ms: number) => act(() => { vi.advanceTimersByTime(ms); });
    render(<DeviceLossGuard><p>canvas</p></DeviceLossGuard>);
    lose();
    pass(AUTO_RESTORE_DELAY_MS);
    expect(fallBackToWebGL).not.toHaveBeenCalled();
    lose();
    pass(AUTO_RESTORE_DELAY_MS);
    expect(fallBackToWebGL).toHaveBeenCalledTimes(1);
    expect(screen.queryByRole('alert')).toBeNull();
    lose();
    pass(REPEAT_LOSS_MS * 2);
    expect(screen.getByRole('button', { name: 'Restore' })).toBeTruthy();
  });
});
