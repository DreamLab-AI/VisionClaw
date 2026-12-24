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

const auth = vi.hoisted(() => ({ signedIn: true, notify: (_: { authenticated: boolean }) => {} }));
vi.mock('../../services/nostrAuthService', () => ({
  nostrAuth: {
    isAuthenticated: () => auth.signedIn,
    onAuthStateChanged: (handler: (state: { authenticated: boolean }) => void) => {
      auth.notify = handler;
      return () => {};
    },
  },
}));

import { useSettingsStore } from '../../store/settingsStore';
import { ConnectionWarning } from '../ConnectionWarning';

describe('ConnectionWarning', () => {
  beforeEach(() => { socket.ready = false; auth.signedIn = true; });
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

  it('tells a signed-out visitor to sign in, not that the server is down', () => {
    auth.signedIn = false;
    render(<ConnectionWarning />);
    expect(screen.getByText('You are signed out')).toBeTruthy();
    expect(screen.queryByText('Connection to Backend Failed')).toBeNull();
    expect(screen.queryByText('Retry')).toBeNull();
    // the banner knows only that nobody is signed in: not whether this server shows them a graph
    expect(screen.queryByText(/graph still loads/)).toBeNull();
    expect(screen.getByText(/reload the page to see later changes/)).toBeTruthy();
    act(() => auth.notify({ authenticated: true }));
    expect(screen.getByText('Connection to Backend Failed')).toBeTruthy();
  });

  // `#root > div { height: 100% }` (styles/base.css) stretched the banner over the whole graph.
  it('stays a strip at the top, whatever the root rule says of its height', () => {
    const { container } = render(<ConnectionWarning />);
    expect((container.firstElementChild as HTMLElement).classList.contains('h-auto')).toBe(true);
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
