import { describe, it, expect } from 'vitest';
import * as THREE from 'three';
import {
  densityAlphaScale, edgeGeometryStats, edgeDensityScale, edgeAlphaScales, densityDistance, SELECTION_BACKGROUND_SCALE, DENSITY_MIN_ALPHA, DENSITY_TARGET_COVERAGE,
} from '../edgeDensity';
import { edgeOverdrawCoverage, OVERVIEW_EDGE_BASE_OPACITY } from '../edgeStyle';
import { separatedFrame, place, Vertex } from '../../triLayout';

// the shape of the live graph: 20,000 drawn edges, mean length ~49 units in a ~200-unit body
const live = { edgeCount: 20_000, meanLength: 49, radius: 200, centres: [[0, 0, 0]] as [number, number, number][] };
const view = { viewHeightPx: 1000, fovDeg: 75, widthPx: 1.2 };

describe('densityAlphaScale', () => {
  it('leaves a sparse graph alone', () => {
    expect(densityAlphaScale(0.01, 0.6)).toBe(1);
    expect(densityAlphaScale(0, 0.6)).toBe(1);
    expect(densityAlphaScale(Number.NaN, 0.6)).toBe(1);
  });

  it('holds a dense graph at the target coverage', () => {
    const exposure = 4; // at alpha 1
    const alpha = 0.6 * densityAlphaScale(exposure, 0.6);
    expect(1 - Math.exp(-exposure * alpha)).toBeCloseTo(DENSITY_TARGET_COVERAGE, 6);
  });

  it('never fades lines below the floor', () => {
    expect(0.6 * densityAlphaScale(1e6, 0.6)).toBeCloseTo(DENSITY_MIN_ALPHA, 6);
  });
});

describe('edgeDensityScale', () => {
  const at = (distance: number, edgeCount = live.edgeCount) =>
    edgeDensityScale({ ...live, edgeCount }, { ...view, distance });

  it('turns the live overview from a slab into a texture', () => {
    const scale = at(430);
    const pxPerUnit = 1000 / (2 * Math.tan((75 * Math.PI) / 360) * 430);
    const coverage = (alpha: number) => edgeOverdrawCoverage({
      edgeCount: live.edgeCount, areaPx: Math.PI * (200 * pxPerUnit) ** 2, meanLengthPx: 49 * pxPerUnit, widthPx: 1.2, alpha,
    });
    expect(coverage(OVERVIEW_EDGE_BASE_OPACITY)).toBeGreaterThan(0.85);
    expect(coverage(OVERVIEW_EDGE_BASE_OPACITY * scale)).toBeLessThan(DENSITY_TARGET_COVERAGE + 0.01);
  });

  it('strengthens as the camera comes closer and weakens with more edges', () => {
    expect(at(100)).toBeGreaterThan(at(430));
    expect(at(430, 180_000)).toBeLessThan(at(430));
    expect(at(430, 200)).toBe(1);
  });

  it('is 1 without stats or with a degenerate view', () => {
    expect(edgeDensityScale(null, { ...view, distance: 100 })).toBe(1);
    expect(at(0)).toBe(1);
  });
});

describe('densityUserBlend', () => {
  it('gives the density scale at or below the default Edge Opacity and none at the top of the slider', async () => {
    const { densityUserBlend } = await import('../edgeDensity');
    expect(densityUserBlend(0.2, 0.15, 0.15, 0.3)).toBeCloseTo(0.2, 9);
    expect(densityUserBlend(0.2, 0.05, 0.15, 0.3)).toBeCloseTo(0.2, 9);
    expect(densityUserBlend(0.2, 0.3, 0.15, 0.3)).toBeCloseTo(1, 9);
    expect(densityUserBlend(0.2, 0.225, 0.15, 0.3)).toBeCloseTo(0.6, 9);
    expect(densityUserBlend(0.2, undefined, 0.15, 0.3)).toBeCloseTo(0.2, 9);
  });
});

describe('edgeGeometryStats', () => {
  const positions = new Float32Array([0, 0, 0, 10, 0, 0, 0, 10, 0, 10, 10, 0]);

  it('measures the mean length of the drawn edges and the body radius', () => {
    const s = edgeGeometryStats(positions, 4, { count: 2, src: [0, 2], tgt: [1, 3], pick: null })!;
    expect(s.edgeCount).toBe(2);
    expect(s.meanLength).toBeCloseTo(10, 6);
    expect(s.radius).toBeCloseTo(new THREE.Vector3(5, 5, 0).length(), 4);
  });

  it('follows the pick of a truncated set and samples a large one', () => {
    const picked = edgeGeometryStats(positions, 4, { count: 1, src: [0, 0], tgt: [1, 3], pick: [1] })!;
    expect(picked.meanLength).toBeCloseTo(Math.hypot(10, 10), 4);
    const n = 100_000;
    const big = edgeGeometryStats(positions, 4, { count: n, src: new Uint32Array(n), tgt: new Uint32Array(n).fill(1), pick: null })!;
    expect(big.meanLength).toBeCloseTo(10, 6);
    expect(big.edgeCount).toBe(n);
  });

  it('counts only the accepted edges and the nodes they touch', () => {
    // three edges among the first four nodes, one to a node far away
    const far = new Float32Array([...positions, 5000, 0, 0]);
    const edges = { count: 4, src: [0, 0, 1, 0], tgt: [1, 2, 3, 4], pick: null };
    const near = edgeGeometryStats(far, 5, edges, (e) => e !== 3)!;
    expect(near.edgeCount).toBe(3);
    expect(near.meanLength).toBeCloseTo(10, 6);
    expect(near.radius).toBeLessThan(10);
    expect(edgeGeometryStats(far, 5, edges, () => false)).toBeNull();
  });

  it('measures two bodies as two: the space between them is not area the lines share', () => {
    const f = separatedFrame();
    const local = Array.from({ length: 200 }, (_, i) => [Math.cos(i) * 50, Math.sin(i * 1.3) * 50, Math.sin(i) * 50] as [number, number, number]);
    const body = (v: Vertex) => local.flatMap((p) => place(f, v, p));
    const edges = (from: number) => local.map((_, i) => [from + i, from + ((i + 1) % 200)]);
    const stats = (rows: number[], e: number[][]) => edgeGeometryStats(new Float32Array(rows), rows.length / 3, { count: e.length, src: e.map((x) => x[0]), tgt: e.map((x) => x[1]) })!;
    const one = stats(body(Vertex.Ontology), edges(0));
    const two = stats([...body(Vertex.Knowledge), ...body(Vertex.Ontology)], [...edges(0), ...edges(200)]);
    expect(two.centres).toHaveLength(2);
    // twice the edges over twice the area: the same density
    expect(two.edgeCount / two.radius ** 2).toBeCloseTo(one.edgeCount / one.radius ** 2, 3);
    const [x, y, z] = two.centres[1];
    expect(densityDistance(two, { x: x + 30, y, z })).toBeCloseTo(30, 6);
  });

  it('is null with nothing to measure', () => {
    expect(edgeGeometryStats(positions, 4, { count: 0, src: [], tgt: [], pick: null })).toBeNull();
    expect(edgeGeometryStats(new Float32Array(0), 0, { count: 1, src: [0], tgt: [1], pick: null })).toBeNull();
  });
});

describe('edgeAlphaScales', () => {
  const input = {
    camera: { x: 0, y: 0, z: 430 }, fovDeg: 75, viewHeightPx: 1000, widthPx: 1.2,
    setting: 0.15, settingDefault: 0.15, settingMax: 0.3, selection: false,
  };
  const few = { ...live, edgeCount: 200 };

  it('links left after a filter come up to strength; the greyed ones stay as thin as the whole set needs', () => {
    const before = edgeAlphaScales(live, live, input);
    const after = edgeAlphaScales(live, few, input);
    expect(before.lit).toBeLessThan(0.5);
    expect(after.lit).toBe(1);
    expect(after.grey).toBeCloseTo(before.lit, 9);
  });

  it('a selection steps everything else back', () => {
    const plain = edgeAlphaScales(live, live, input);
    const chosen = edgeAlphaScales(live, live, { ...input, selection: true });
    expect(chosen.lit).toBeCloseTo(plain.lit * SELECTION_BACKGROUND_SCALE, 9);
    expect(chosen.grey).toBeCloseTo(plain.grey * SELECTION_BACKGROUND_SCALE, 9);
  });

  it('nothing measured yet: the shipped opacities', () => {
    expect(edgeAlphaScales(null, null, input)).toEqual({ lit: 1, grey: 1 });
  });
});
