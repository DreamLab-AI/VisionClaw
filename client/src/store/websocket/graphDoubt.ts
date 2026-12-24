/**
 * Whether the graph on screen may differ from the server's.
 *
 * Node numbers mean something only in one graph, so while this is in doubt nothing new may be put
 * under a label. graphReload.ts raises and settles it; graphDataManager settles it after a REST load.
 */
import { create } from 'zustand';

interface GraphDoubt {
  inDoubt: boolean;
  /** The server said that its graph changed: numbers heard just before may already be the new ones. */
  changed: boolean;
  /** Rises with every reason to doubt: a load begun before the last one proves nothing. */
  raised: number;
  /** Loads that failed since the doubt arose. */
  failures: number;
  /** Whether the next attempt starts by itself. */
  retrying: boolean;
  /** Loading would open the signer's window, so it waits for the user to ask. */
  needsUser: boolean;
}

const SETTLED = { inDoubt: false, changed: false, failures: 0, retrying: false, needsUser: false };

export const useGraphDoubt = create<GraphDoubt>(() => ({ ...SETTLED, raised: 0 }));

export const graphInDoubt = () => useGraphDoubt.getState().inDoubt;

/** Take before a load; `settleDoubt` needs it to tell what the load can have seen. */
export const doubtMark = () => useGraphDoubt.getState().raised;

export const raiseDoubt = () => useGraphDoubt.setState((s) => ({ inDoubt: true, raised: s.raised + 1 }));

export const noteChanged = () => useGraphDoubt.setState({ changed: true });

/** The graph held is the server's as of `mark`. */
export function settleDoubt(mark: number): void {
  const { inDoubt, raised } = useGraphDoubt.getState();
  if (inDoubt && mark === raised) useGraphDoubt.setState(SETTLED);
}

export const noteFailedLoad = (retrying: boolean) =>
  useGraphDoubt.setState((s) => ({ failures: s.failures + 1, retrying, needsUser: false }));

/** Nothing more is tried until the user asks. */
export const noteNeedsUser = () => useGraphDoubt.setState({ retrying: false, needsUser: true });

export const resetDoubt = () => useGraphDoubt.setState((s) => ({ ...SETTLED, raised: s.raised + 1 }));
