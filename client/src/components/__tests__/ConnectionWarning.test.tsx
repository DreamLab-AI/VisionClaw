import { act, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

const socket = vi.hoisted(() => ({ ready: false, heard: null as number | null, notify: (_: boolean) => {} }));
vi.mock('../../store/websocketStore', () => ({
  webSocketService: {
    isReady: () => socket.ready,
    lastHeardAt: () => socket.heard,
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
import { ConnectionWarning, HELD_MS, QUIET_MS, STEADY_MS } from '../ConnectionWarning';

describe('ConnectionWarning', () => {
  beforeEach(() => { vi.useFakeTimers(); socket.ready = false; socket.heard = null; auth.signedIn = true; });
  afterEach(() => { vi.useRealTimers(); localStorage.removeItem('settings'); });
  const pass = (ms: number) => act(() => { vi.advanceTimersByTime(ms); });

  it('goes once connected, whatever local storage holds', () => {
    localStorage.setItem('settings', '{}');
    const { container } = render(<ConnectionWarning />);
    pass(QUIET_MS);
    expect(screen.getByText('The server cannot be reached')).toBeTruthy();
    act(() => socket.notify(true));
    pass(HELD_MS);
    expect(container.innerHTML).toBe('');
    act(() => socket.notify(false));
    pass(QUIET_MS);
    expect(screen.getByText(/^Connection to the server lost/)).toBeTruthy();
  });

  it('tells a signed-out visitor to sign in, not that the server is down', () => {
    auth.signedIn = false;
    render(<ConnectionWarning />);
    expect(screen.getByText('You are signed out')).toBeTruthy();
    expect(screen.queryByText('The server cannot be reached')).toBeNull();
    expect(screen.queryByText('Retry')).toBeNull();
    // the banner knows only that nobody is signed in: not whether this server shows them a graph
    expect(screen.queryByText(/graph still loads/)).toBeNull();
    expect(screen.getByText(/reload the page to see later changes/)).toBeTruthy();
    act(() => auth.notify({ authenticated: true }));
    pass(QUIET_MS);
    expect(screen.getByText('The server cannot be reached')).toBeTruthy();
  });

  it('announces a loss that comes long after the start, and says since when once folded', () => {
    vi.useFakeTimers();
    try {
      vi.setSystemTime(new Date(2026, 0, 5, 9, 0));
      socket.ready = true;
      render(<ConnectionWarning />);
      act(() => { vi.advanceTimersByTime(30 * 60_000); });
      act(() => socket.notify(false));
      expect(screen.queryByRole('alert')).toBeNull();
      pass(QUIET_MS);
      const banner = screen.getByRole('alert');
      expect(banner.textContent).toMatch(/Last heard from it at 0?9:30/);
      expect(banner.textContent).toMatch(/shown as they were then/);
      act(() => { vi.advanceTimersByTime(8000); });
      expect(screen.queryByRole('alert')).toBeNull();
      expect(screen.getByRole('button').textContent).toMatch(/Not live since 0?9:30/);
    } finally {
      vi.useRealTimers();
    }
  });

  it('keeps the time of the loss while attempts to reconnect fail', () => {
    vi.useFakeTimers();
    try {
      vi.setSystemTime(new Date(2026, 0, 5, 9, 0));
      socket.ready = true;
      render(<ConnectionWarning />);
      act(() => socket.notify(false));
      pass(QUIET_MS);
      pass(10 * 60_000);
      act(() => socket.notify(false));
      expect(screen.getByRole('button').textContent).toMatch(/Not live since 0?9:00/);
    } finally {
      vi.useRealTimers();
    }
  });

  it('announces a second loss in full, and folds it again after its own eight seconds', () => {
    vi.useFakeTimers();
    try {
      socket.ready = true;
      render(<ConnectionWarning />);
      act(() => socket.notify(false));
      act(() => { vi.advanceTimersByTime(QUIET_MS); });
      act(() => { vi.advanceTimersByTime(8000); });
      expect(screen.queryByRole('alert')).toBeNull();
      act(() => socket.notify(true));
      pass(HELD_MS);
      pass(60_000);
      act(() => socket.notify(false));
      pass(QUIET_MS);
      expect(screen.getByRole('alert')).toBeTruthy();
      act(() => { vi.advanceTimersByTime(7999); });
      expect(screen.getByRole('alert')).toBeTruthy();
      act(() => { vi.advanceTimersByTime(1); });
      expect(screen.queryByRole('alert')).toBeNull();
    } finally {
      vi.useRealTimers();
    }
  });

  it('says a short cut in the chip only, however often it happens', () => {
    socket.ready = true;
    render(<ConnectionWarning />);
    for (let i = 0; i < 5; i++) {
      act(() => socket.notify(false));
      expect(screen.getByRole('button').textContent).toBe('Reconnecting…');
      pass(600);
      expect(screen.queryByRole('alert')).toBeNull();
      act(() => socket.notify(true));
      expect(screen.queryByRole('button')).toBeNull();
      pass(1000);
    }
  });

  it('announces a connection that comes and goes once, and again after it has been steady', () => {
    socket.ready = true;
    render(<ConnectionWarning />);
    let alerts = 0;
    const cut = () => {
      act(() => socket.notify(false));
      pass(QUIET_MS);
      if (screen.queryByRole('alert')) alerts++;
      else expect(screen.getByRole('button').textContent).toMatch(/^Not live since/);
      act(() => socket.notify(true));
    };
    for (let i = 0; i < 5; i++) { cut(); pass(2000); }
    expect(alerts).toBe(1);
    pass(STEADY_MS);
    cut();
    expect(alerts).toBe(2);
  });

  it('announces a loss soon after a slow first connection', () => {
    render(<ConnectionWarning />);
    pass(QUIET_MS);
    expect(screen.getByRole('alert').textContent).toMatch(/cannot be reached/);
    act(() => socket.notify(true));
    pass(1000);
    act(() => socket.notify(false));
    pass(QUIET_MS);
    expect(screen.getByRole('alert').textContent).toMatch(/Last heard/);
  });

  it('keeps its notice while attempts open for a moment and close again', () => {
    socket.ready = true;
    render(<ConnectionWarning />);
    act(() => socket.notify(false));
    pass(QUIET_MS);
    const banner = screen.getByRole('alert');
    const attempt = () => { act(() => socket.notify(true)); pass(50); act(() => socket.notify(false)); };
    attempt();
    // The same element: one put in anew would be announced again.
    expect(screen.getByRole('alert')).toBe(banner);
    pass(8000);
    expect(screen.getByRole('button').textContent).toMatch(/^Not live since/);
    attempt();
    expect(screen.getByRole('button').textContent).toMatch(/^Not live since/);
    act(() => socket.notify(true));
    pass(HELD_MS);
    expect(screen.queryByRole('button')).toBeNull();
  });

  it('gives the time the server was last heard, not the time the loss was noticed', () => {
    vi.setSystemTime(new Date(2026, 0, 5, 9, 31));
    socket.ready = true;
    socket.heard = new Date(2026, 0, 5, 9, 29).getTime();
    render(<ConnectionWarning />);
    act(() => socket.notify(false));
    pass(QUIET_MS);
    expect(screen.getByRole('alert').textContent).toMatch(/Last heard from it at 0?9:29/);
    pass(8000);
    fireEvent.click(screen.getByRole('button'));
    // Opened on request: read, not announced again.
    expect(screen.queryByRole('alert')).toBeNull();
    expect(screen.getByRole('status').textContent).toMatch(/0?9:29/);
  });

  // `#root > div { height: 100% }` (styles/base.css) stretched the banner over the whole graph.
  it('stays a strip at the top, whatever the root rule says of its height', () => {
    const { container } = render(<ConnectionWarning />);
    pass(QUIET_MS);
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
