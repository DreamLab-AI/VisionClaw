import { describe, it, expect } from 'vitest';
import * as THREE from 'three';
import { ANALYTICS_CENTRALITY_OFFSET, ANALYTICS_STRIDE } from '../../../analytics/analyticsLayout';
import { anomalyRgb, centralityRank, rampColor } from '../analyticColours';

const luminance = (c: THREE.Color) => 0.2126 * c.r + 0.7152 * c.g + 0.0722 * c.b;

describe('analytic colour formulas (one copy)', () => {
  it('the sequential ramp only gets lighter, and starts at 3:1 on the background', () => {
    const l = Array.from({ length: 101 }, (_, i) => luminance(rampColor(i / 100, new THREE.Color())));
    for (let i = 1; i < l.length; i++) expect(l[i], `${i}%`).toBeGreaterThan(l[i - 1]);
    expect((l[0] + 0.05) / (luminance(new THREE.Color('#000033')) + 0.05)).toBeGreaterThanOrEqual(3);
  });

  it('centrality is placed by rank: a hub cannot flatten the rest, ties share a place, zero is left out', () => {
    const values = [0, 0.001, 0.002, 0.002, 0.003, 0.9];
    const a = new Float32Array(values.length * ANALYTICS_STRIDE);
    values.forEach((v, i) => { a[i * ANALYTICS_STRIDE + ANALYTICS_CENTRALITY_OFFSET] = v; });
    const rank = (i: number) => centralityRank(a, a[i * ANALYTICS_STRIDE + ANALYTICS_CENTRALITY_OFFSET]);
    expect([1, 2, 3, 4, 5].map(rank)).toEqual([0, 0.375, 0.375, 0.75, 1]);
  });

  it('the anomaly overlay is the old red ramp', () => {
    for (const a of [0.02, 0.3, 1, 2]) {
      const t = Math.min(a, 1);
      expect(anomalyRgb(a)).toEqual([0.9 * t + 0.1, 0.15 * (1 - t), 0.1]);
    }
  });
});
