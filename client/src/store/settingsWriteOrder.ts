/** Longer than a slow write: reading and writing back a document takes up to two 30 s requests. */
const LONGEST_WAIT_MS = 120_000;

let last: Promise<void> = Promise.resolve();

/** Resolves when `write` has ended either way, or after the longest wait. */
function ended(write: Promise<unknown>): Promise<void> {
  return new Promise((resolve) => {
    const timer = setTimeout(resolve, LONGEST_WAIT_MS);
    const done = () => { clearTimeout(timer); resolve(); };
    write.then(done, done);
  });
}

/**
 * Run one settings write after every write before it has ended. Two at once can arrive in the other
 * order, and a physics write reads the whole document and puts it all back, so they undo each other.
 * A write that never ends (a stalled answer, an unanswered signing prompt) holds up the next one for
 * two minutes, not for ever.
 */
export function inOrder<T>(write: () => Promise<T>): Promise<T> {
  return new Promise<T>((resolve, reject) => {
    last = last.then(() => {
      // `async`, so a write that throws at once counts as one that failed.
      const run = (async () => write())();
      run.then(resolve, reject);
      return ended(run);
    });
  });
}
