import { act, render, screen } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

const socket = vi.hoisted(() => ({ ready: false, notify: (_: boolean) => {} }));
vi.mock('../../store/websocketStore', () => ({
  webSocketService: {
    isReady: () => socket.ready,
    onConnectionStatusChange: (handler: (connected: boolean) => void) => {
      socket.notify = handler;
      return () => {};
    },
    connect: vi.fn(),
  },
}));

import { useSettingsStore } from '../../store/settingsStore';
import { ConnectionWarning } from '../ConnectionWarning';

describe('ConnectionWarning', () => {
  beforeEach(() => { socket.ready = false; });
  afterEach(() => localStorage.removeItem('settings'));

  it('goes once connected, whatever local storage holds', () => {
    localStorage.setItem('settings', '{}');
    const { container } = render(<ConnectionWarning />);
    expect(screen.getByText('Connection to Backend Failed')).toBeTruthy();
    act(() => socket.notify(true));
    expect(container.innerHTML).toBe('');
    act(() => socket.notify(false));
    expect(screen.getByText('Connection to Backend Failed')).toBeTruthy();
  });

  it('renders again only for the one setting it reads', () => {
    const debug = (enabled: boolean, other = 0) =>
      act(() => useSettingsStore.setState({ settings: { system: { debug: { enabled } }, other } as never }));
    debug(false);
    const warning = vi.fn();
    const Counted = () => { warning(); return ConnectionWarning({}) as React.ReactElement; };
    render(<Counted />);
    const before = warning.mock.calls.length;
    debug(false, 1);
    expect(warning.mock.calls.length).toBe(before);
    debug(true);
    expect(warning.mock.calls.length).toBeGreaterThan(before);
  });
});
