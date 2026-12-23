import { describe, it, expect } from 'vitest';
import * as THREE from 'three';
import { ConvexGeometry } from 'three/examples/jsm/geometries/ConvexGeometry.js';
import { hullEdges, isSilhouette } from '../hullOutline';

const cube = () => new ConvexGeometry([-1, 1].flatMap((x) => [-1, 1].flatMap((y) => [-1, 1].map((z) => new THREE.Vector3(x, y, z)))));

describe('hull outline edges', () => {
  it('a cube has its twelve edges, not the diagonals of its faces', () => {
    expect(hullEdges(cube()).count).toBe(12);
  });

  it('face-on, the outline is the four edges of the near face; corner-on, six edges', () => {
    const e = hullEdges(cube());
    const visible = (x: number, y: number, z: number) =>
      Array.from({ length: e.count }, (_, k) => k).filter((k) => isSilhouette(e, k, x, y, z)).length;
    expect(visible(0, 0, 10)).toBe(4);
    expect(visible(10, 10, 10)).toBe(6);
    expect(visible(0, 0, 0)).toBe(0); // from inside there is no outline
  });

  it('the outline of any hull is a closed loop: every vertex on it has two outline edges', () => {
    let seed = 3;
    const rnd = () => (seed = (seed * 16807) % 2147483647) / 2147483647 - 0.5;
    const e = hullEdges(new ConvexGeometry(Array.from({ length: 200 }, () => new THREE.Vector3(rnd(), rnd() * 2, rnd() * 3))));
    const degree = new Map<string, number>();
    for (let k = 0; k < e.count; k++) {
      if (!isSilhouette(e, k, 4, 5, 6)) continue;
      for (const end of [e.a, e.b]) {
        const id = Array.from(end.subarray(k * 3, k * 3 + 3)).join();
        degree.set(id, (degree.get(id) ?? 0) + 1);
      }
    }
    expect(degree.size).toBeGreaterThan(5);
    expect([...degree.values()].every((d) => d === 2)).toBe(true);
  });
});
