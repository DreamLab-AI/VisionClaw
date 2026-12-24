let last: Promise<unknown> = Promise.resolve();

/**
 * Run one settings write after every write before it has ended. Two at once can arrive in the other
 * order, and a physics write reads the whole document and puts it all back, so they undo each other.
 * The API client times a request out, so a silent server does not hold the queue for ever.
 */
export function inOrder<T>(write: () => Promise<T>): Promise<T> {
  const run = last.then(write);
  last = run.catch(() => undefined);
  return run;
}
