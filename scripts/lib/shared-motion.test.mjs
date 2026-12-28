import assert from 'node:assert/strict';
import { test } from 'node:test';
import { arrivals, delays, longestGap, median } from './shared-motion.mjs';

const sent = [0, 1, 2, 3, 3, 3].map((x, i) => ({ t: i * 10, at: [x, 0, 0] }));

test('a delay runs from the first message with the position', () => {
  const seen = [{ t: 25, at: [1, 0, 0] }, { t: 45, at: [3, 0, 0] }, { t: 55, at: [3, 0, 0] }];
  assert.deepEqual(delays(sent, seen), [15, 15]);
});

test('positions the hand never had, or had later, give no delay', () => {
  assert.deepEqual(delays(sent, [{ t: 25, at: [9, 0, 0] }]), []);
  assert.deepEqual(delays(sent, [{ t: 5, at: [2, 0, 0] }]), []);
});

test('only frames with the node count as arrivals', () => {
  const log = [{ t: 1, positions: new Map([[7, [1, 2, 3]]]) }, { t: 2, positions: new Map() }];
  assert.deepEqual(arrivals(log, 7), [{ t: 1, at: [1, 2, 3] }]);
});

test('the median of an even list is the middle of the two', () => {
  assert.equal(median([4, 1, 3, 2]), 2.5);
  assert.equal(median([5, 1, 3]), 3);
});

test('the longest gap counts the time before the first position and after the last', () => {
  const seen = [2, 30, 50].map((t) => ({ t }));
  assert.equal(longestGap(seen, 10, 60), 20);
  assert.equal(longestGap(seen, 10, 100), 50);
  assert.equal(longestGap([], 10, 100), 90);
});
