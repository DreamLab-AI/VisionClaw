/**
 * reconnect.ts — when the graph socket retries
 *
 * There is no attempt limit: a tab left open must outlive any server restart. One timer is
 * pending at most, so one failure costs one increment whichever path reports it.
 */

import { createLogger, createErrorMetadata } from '../../utils/loggerConfig';
import type { ConnectionState, WebSocketState } from './types';

const logger = createLogger('WebSocketStore');

const BASE_DELAY_MS = 1000;
const MAX_DELAY_MS = 30_000;

type Get = () => Pick<WebSocketState, 'socket' | 'reconnectAttempts' | 'connect'>;
type Set = (partial: Partial<Pick<WebSocketState, 'reconnectAttempts' | 'connectionState'>>) => void;

let timer: number | null = null;
/** True from connect() until close(). The close code cannot say this: a server that drops a
 *  silent peer also closes cleanly, with 1001. */
let wanted = false;
let removeWakeListeners: (() => void) | null = null;

export function getReconnectTimer(): number | null {
  return timer;
}

function clearTimer() {
  if (timer !== null) window.clearTimeout(timer);
  timer = null;
}

/** connect() was called: this attempt replaces any retry that was waiting. */
export function beginConnecting() {
  wanted = true;
  clearTimer();
}

/** close() was called: nothing may reopen the socket until the next connect(). */
export function stopReconnecting() {
  wanted = false;
  clearTimer();
}

/** Exponential up to the cap; the upper half is random so clients do not return in step. */
export function reconnectDelay(failures: number, random: () => number = Math.random): number {
  const ceiling = Math.min(BASE_DELAY_MS * 2 ** failures, MAX_DELAY_MS);
  return Math.round(ceiling * (0.5 + 0.5 * random()));
}

export function scheduleReconnect(
  get: Get,
  set: Set,
  updateConnectionState: (status: ConnectionState['status'], lastError?: string) => void,
) {
  if (!wanted || timer !== null) return;
  const failures = get().reconnectAttempts;
  const delay = reconnectDelay(failures);
  set({ reconnectAttempts: failures + 1 });
  updateConnectionState('reconnecting', `Reconnecting in ${delay}ms`);
  timer = window.setTimeout(() => {
    timer = null;
    // Only logged: the socket's close, or connect() itself, schedules the next retry.
    get().connect().catch(error => {
      logger.warn('Reconnect attempt failed:', createErrorMetadata(error));
    });
  }, delay);
}

/** Retry at once when the network returns or the page is shown again. Installed once. */
export function installWakeListeners(get: Get, set: Set) {
  if (removeWakeListeners || typeof window === 'undefined') return;
  const wake = () => {
    const { socket } = get();
    const live = socket?.readyState === WebSocket.OPEN || socket?.readyState === WebSocket.CONNECTING;
    if (!wanted || live) return;
    set({ reconnectAttempts: 0 });
    get().connect().catch(error => {
      logger.warn('Reconnect on wake failed:', createErrorMetadata(error));
    });
  };
  const onVisibility = () => {
    if (document.visibilityState === 'visible') wake();
  };
  window.addEventListener('online', wake);
  document.addEventListener('visibilitychange', onVisibility);
  removeWakeListeners = () => {
    window.removeEventListener('online', wake);
    document.removeEventListener('visibilitychange', onVisibility);
  };
}

export function resetReconnect() {
  stopReconnecting();
  removeWakeListeners?.();
  removeWakeListeners = null;
}

/**
 * A position frame was applied, so the connection works. Opening proves less: a server that
 * accepts and then drops every socket would otherwise be retried at the shortest delay for ever.
 */
export function markStreamLive(
  get: () => Partial<Pick<WebSocketState, 'socket' | 'reconnectAttempts' | 'connectionState'>>,
  set: Set,
) {
  const { socket, reconnectAttempts, connectionState } = get();
  if (!reconnectAttempts || !connectionState || socket?.readyState !== WebSocket.OPEN) return;
  set({ reconnectAttempts: 0, connectionState: { ...connectionState, reconnectAttempts: 0 } });
}
