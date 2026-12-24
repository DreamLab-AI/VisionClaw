/**
 * One stay of one person. Whatever was read from the server belongs to it, and ends with it.
 *
 * A stay ends when the person signs out, somebody else signs in, or the server refuses this person the
 * graph. `epoch` rises then: an answer to a question from an earlier epoch is nobody's any more.
 * app/endSession.ts watches the sign-in and does the clearing; nothing here knows what there is to clear.
 */
import { create } from 'zustand';

interface Session {
  epoch: number;
  /** The HTTP status with which the server refused the graph. Nothing is asked again in this stay. */
  refused: number | null;
}

export const useSession = create<Session>(() => ({ epoch: 0, refused: null }));

export const sessionEpoch = () => useSession.getState().epoch;
export const sessionRefused = () => useSession.getState().refused;

const enders = new Set<() => void>();

/** Called at once, before anything is drawn again. */
export function onSessionEnd(clear: () => void): () => void {
  enders.add(clear);
  return () => { enders.delete(clear); };
}

export function endSession(refused: number | null = null): void {
  // The epoch first: what the clearing sets off must already find the new stay.
  useSession.setState((s) => ({ epoch: s.epoch + 1, refused }));
  for (const clear of enders) clear();
}

/**
 * The status, if this failure says that the person may not read. An expired session key is not that:
 * the same person signs once more (ADR-2205). Nor is the answer to a request without their signature,
 * which they may have declined.
 */
export function refusalOf(error: unknown): number | null {
  const { status, data, unsigned } = (error ?? {}) as { status?: number; data?: { code?: unknown } | null; unsigned?: boolean };
  if (unsigned) return null;
  return status === 403 || (status === 401 && data?.code !== 'session_key_expired') ? status : null;
}
