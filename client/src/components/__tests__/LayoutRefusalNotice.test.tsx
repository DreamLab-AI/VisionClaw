import { act, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

const { handlers } = vi.hoisted(() => ({
  handlers: new Map<string, (data: unknown) => void>(),
}));
vi.mock('../../store/websocketStore', () => ({
  webSocketService: {
    on: (name: string, handler: (data: unknown) => void) => {
      handlers.set(name, handler);
      return () => handlers.delete(name);
    },
  },
}));

import { LayoutRefusalNotice } from '../LayoutRefusalNotice';

const refuse = (message: string) =>
  act(() => handlers.get('layoutWriteRefused')?.({ message, role: 'viewer', requires: 'editor' }));

describe('LayoutRefusalNotice', () => {
  beforeEach(() => vi.useFakeTimers());
  afterEach(() => vi.useRealTimers());

  it('shows the server\'s reason, and nothing before one arrives', () => {
    render(<LayoutRefusalNotice />);
    expect(screen.queryByRole('alert')).toBeNull();
    refuse('Your role is Viewer. Moving nodes needs the Editor role.');
    expect(screen.getByRole('alert').textContent).toContain('needs the Editor role');
  });

  it('goes when dismissed, and by itself after a while', () => {
    render(<LayoutRefusalNotice />);
    refuse('first');
    fireEvent.click(screen.getByRole('button', { name: 'Dismiss' }));
    expect(screen.queryByRole('alert')).toBeNull();

    refuse('second');
    act(() => vi.advanceTimersByTime(8000));
    // A new refusal starts the time again.
    refuse('third');
    act(() => vi.advanceTimersByTime(8000));
    expect(screen.getByRole('alert').textContent).toContain('third');
    act(() => vi.advanceTimersByTime(3000));
    expect(screen.queryByRole('alert')).toBeNull();
  });

  it('stops listening when it is removed', () => {
    const { unmount } = render(<LayoutRefusalNotice />);
    unmount();
    expect(handlers.has('layoutWriteRefused')).toBe(false);
  });
});
