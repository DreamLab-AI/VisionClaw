/**
 * Silhouette edges of convex hulls. An edge of a convex solid lies on its
 * outline exactly when one of its two faces points at the viewer and the other
 * away, so the edge list carries both face normals and the vertex shader
 * (rendering/materials/HullOutlineMaterial.ts) decides per frame. Nothing is
 * recomputed on the CPU while the camera moves.
 */
import type * as THREE from 'three';

/** Per edge: endpoint a, endpoint b, normal of each adjacent face (xyz each). */
export interface HullEdges { count: number; a: Float32Array; b: Float32Array; n1: Float32Array; n2: Float32Array }

/** Edges of a non-indexed triangle geometry with flat normals (three's ConvexGeometry). */
export function hullEdges(geometry: THREE.BufferGeometry): HullEdges {
  const p = geometry.getAttribute('position');
  const n = geometry.getAttribute('normal');
  const key = (i: number) => `${p.getX(i)},${p.getY(i)},${p.getZ(i)}`;
  const open = new Map<string, number>();
  const a: number[] = [], b: number[] = [], n1: number[] = [], n2: number[] = [];
  for (let t = 0; t + 2 < p.count; t += 3) {
    for (let e = 0; e < 3; e++) {
      const i = t + e, j = t + ((e + 1) % 3);
      const ki = key(i), kj = key(j);
      // Outward faces run their shared edge in opposite directions.
      const twin = open.get(`${kj}|${ki}`);
      if (twin === undefined) { open.set(`${ki}|${kj}`, i); continue; }
      open.delete(`${kj}|${ki}`);
      const dot = n.getX(i) * n.getX(twin) + n.getY(i) * n.getY(twin) + n.getZ(i) * n.getZ(twin);
      if (dot > 0.999999) continue; // a diagonal inside one flat face
      a.push(p.getX(i), p.getY(i), p.getZ(i));
      b.push(p.getX(j), p.getY(j), p.getZ(j));
      n1.push(n.getX(i), n.getY(i), n.getZ(i));
      n2.push(n.getX(twin), n.getY(twin), n.getZ(twin));
    }
  }
  return {
    count: a.length / 3,
    a: Float32Array.from(a), b: Float32Array.from(b), n1: Float32Array.from(n1), n2: Float32Array.from(n2),
  };
}

/** The shader's test, for one edge and a viewer at (x, y, z). */
export function isSilhouette(e: HullEdges, k: number, x: number, y: number, z: number): boolean {
  const o = k * 3;
  const vx = x - e.a[o], vy = y - e.a[o + 1], vz = z - e.a[o + 2];
  const f1 = e.n1[o] * vx + e.n1[o + 1] * vy + e.n1[o + 2] * vz;
  const f2 = e.n2[o] * vx + e.n2[o + 1] * vy + e.n2[o + 2] * vz;
  return f1 > 0 !== f2 > 0;
}
