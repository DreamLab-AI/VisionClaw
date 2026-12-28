// What two people saw of one movement, from the frames each of them received.

export const distance = (a, b) => Math.hypot(a[0] - b[0], a[1] - b[1], a[2] - b[2]);

export function median(list) {
  const sorted = [...list].sort((a, b) => a - b);
  const mid = sorted.length >> 1;
  return sorted.length % 2 ? sorted[mid] : (sorted[mid - 1] + sorted[mid]) / 2;
}

/** The positions of `node` in a client's frame log, as `{t, at}`. */
export function arrivals(log, node) {
  return log.filter((f) => f.positions.has(node)).map((f) => ({ t: f.t, at: f.positions.get(node) }));
}

/**
 * How long after a hand was somewhere it was seen there: for each position seen, the time since the
 * first message with that position. Positions the hand never had (before the grab, after the
 * release, or where the graph took the node) are left out, and so are repeated ones.
 */
export function delays(sent, seen, eps = 0.01) {
  const out = [];
  let from = 0;
  let last = null;
  for (const { t, at } of seen) {
    if (last && distance(at, last) <= eps) continue;
    const i = sent.findIndex((s, k) => k >= from && s.t <= t && distance(s.at, at) <= eps);
    if (i < 0) continue;
    from = i;
    last = at;
    out.push(t - sent[i].t);
  }
  return out;
}

/** The longest time without a new position between `from` and `to`, their ends included. */
export function longestGap(seen, from, to) {
  const times = [from, ...seen.map((s) => s.t).filter((t) => t > from && t < to), to];
  return Math.max(...times.slice(1).map((t, i) => t - times[i]));
}
