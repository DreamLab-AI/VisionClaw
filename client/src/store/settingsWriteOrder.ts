/** Longer than a slow write: reading and writing back a document takes up to two 30 s requests. */
const LONGEST_REQUEST_MS = 120_000;

let last: Promise<unknown> = Promise.resolve();
/** Rises when the person changes: what they queued is not sent, nor its outcome noted, for the next one. */
let writer = 0;

export const currentWriter = () => writer;
export const dropQueuedWrites = () => { writer++; };

/**
 * Run one settings write after every write before it has ended. Two at once can arrive in the other
 * order, and a physics write reads the whole document and puts it all back, so they undo each other.
 * Every request inside must be `limited`, or one that never ends stops all settings.
 */
export function inOrder<T>(write: () => Promise<T>): Promise<T> {
  const mine = writer;
  const run = last.then(() => {
    if (mine !== writer) throw new Error('Not sent: the person has changed');
    return write();
  });
  last = run.catch(() => undefined);
  return run;
}

/**
 * Fail a request that has not ended after two minutes, so it takes the way of any other failure. The
 * API client's own limit covers neither a stalled answer nor an unanswered signing prompt.
 */
export function limited<T>(request: Promise<T>): Promise<T> {
  return new Promise<T>((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error('The server did not answer in time')), LONGEST_REQUEST_MS);
    request.then(resolve, reject).finally(() => clearTimeout(timer));
  });
}
