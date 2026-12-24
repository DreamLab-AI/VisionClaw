/**
 * What the last attempt to load the graph came to, for the overlay that explains a scene with
 * nothing in it. GraphDataManager is the only writer, bar the refresh that clears the graph.
 */
import { create } from 'zustand';

export type GraphLoadStatus =
  | { phase: 'idle' | 'loading' | 'server-loading' | 'ready' | 'empty' }
  /** `refused`: this person may not read it, so nothing is asked again until the sign-in changes. */
  | { phase: 'failed'; reason: string; refused?: true };

export const useGraphLoadStatus = create<{ status: GraphLoadStatus }>(() => ({ status: { phase: 'idle' } }));

export const setGraphLoadStatus = (status: GraphLoadStatus) => useGraphLoadStatus.setState({ status });

/** The server's own codes for a 503 on `/graph/data`; the socket sends the same names. */
export type GraphNotReady = 'graph_loading' | 'graph_load_failed';

interface ApiFailure { status?: number; data?: { error?: unknown } | null }

export function graphNotReadyCode(error: unknown): GraphNotReady | null {
  const code = (error as ApiFailure | null)?.data?.error;
  return code === 'graph_loading' || code === 'graph_load_failed' ? code : null;
}

export const STORED_GRAPH_FAILED = 'The server could not load its stored graph.';

/** The next look at a loading server would open the signer's window, which only the user may cause. */
export const WAITING_NEEDS_SIGNER =
  'The server was still loading its graph. Asking again needs your signer, so it waits for you.';

export function describeLoadFailure(error: unknown): string {
  if (graphNotReadyCode(error) === 'graph_load_failed') return STORED_GRAPH_FAILED;
  const status = (error as ApiFailure | null)?.status;
  if (status === 401) return 'The server did not accept your sign-in (HTTP 401).';
  if (status === 403) return 'Your account may not read this graph (HTTP 403).';
  if (status) return `The server answered with an error (HTTP ${status}).`;
  if (status === 0) return 'The server could not be reached.';
  return 'The graph data could not be read.';
}
