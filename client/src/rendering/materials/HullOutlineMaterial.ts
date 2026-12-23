/**
 * Hull outlines (ADR-2206 D6): one instanced quad per hull edge, drawn at a
 * constant CSS-px width and only while the edge is on the hull's silhouette
 * (features/graph/utils/hullOutline.ts). One mesh and one draw for every hull.
 *
 * Instance attributes: aA, aB (world endpoints), aN1, aN2 (normals of the two
 * faces that meet there), aColor (linear RGB). Quad vertex `position`:
 * x = side (-1 | +1), y = endpoint (0 = a, 1 = b).
 */
import * as THREE from 'three';

export const OUTLINE_ATTRIBUTES = ['aA', 'aB', 'aN1', 'aN2', 'aColor'] as const;

export interface HullOutlineUniforms {
  uResolution: { value: THREE.Vector2 };
  uWidth: { value: number };
  uOpacity: { value: number };
  uNear: { value: number };
}

export function createHullOutlineUniforms(): HullOutlineUniforms {
  return { uResolution: { value: new THREE.Vector2(1, 1) }, uWidth: { value: 1.75 }, uOpacity: { value: 0.8 }, uNear: { value: 0.1 } };
}

export function createHullOutlineGeometry(capacity: number): THREE.InstancedBufferGeometry {
  const geo = new THREE.InstancedBufferGeometry();
  geo.setAttribute('position', new THREE.BufferAttribute(new Float32Array([-1, 0, 0, 1, 0, 0, 1, 1, 0, -1, 1, 0]), 3));
  geo.setIndex([0, 1, 2, 0, 2, 3]);
  for (const name of OUTLINE_ATTRIBUTES) {
    const attr = new THREE.InstancedBufferAttribute(new Float32Array(Math.max(1, capacity) * 3), 3);
    attr.setUsage(THREE.DynamicDrawUsage);
    geo.setAttribute(name, attr);
  }
  geo.instanceCount = 0;
  return geo;
}

/** Async because three/webgpu and three/tsl load on demand, as on the edge path. */
export async function createTslHullOutlineMaterial(
  uniforms: HullOutlineUniforms,
  geometry: THREE.InstancedBufferGeometry,
): Promise<THREE.Material> {
  const W = await import('three/webgpu');
  // eslint-disable-next-line @typescript-eslint/no-explicit-any -- TSL node builder types have no stable public typing
  const T = (await import('three/tsl')) as any;
  const {
    Fn, If, Discard, float, vec2, vec3, vec4, uniform, instancedBufferAttribute, positionGeometry, cameraPosition,
    cameraViewMatrix, cameraProjectionMatrix, varyingProperty, select, length, mix, dot, abs, clamp,
  } = T;
  const res = uniform(new THREE.Vector2()).onRenderUpdate(() => uniforms.uResolution.value);
  const width = uniform(1).onRenderUpdate(() => uniforms.uWidth.value);
  const opacity = uniform(1).onRenderUpdate(() => uniforms.uOpacity.value);
  const near = uniform(0.1).onRenderUpdate(() => uniforms.uNear.value);
  const attr = (name: string) => vec3(instancedBufferAttribute(geometry.getAttribute(name)));
  const aA = attr('aA'), aB = attr('aB'), aN1 = attr('aN1'), aN2 = attr('aN2'), aColor = attr('aColor');
  const vColor = varyingProperty('vec3', 'vHullColor');
  const vSide = varyingProperty('float', 'vHullSide');

  const vertex = Fn(() => {
    const out = vec4(2, 2, 2, 1).toVar();
    const toViewer = cameraPosition.sub(aA);
    const facing1 = dot(aN1, toViewer).greaterThan(0);
    const facing2 = dot(aN2, toViewer).greaterThan(0);
    const va = cameraViewMatrix.mul(vec4(aA, 1)).toVar();
    const vb = cameraViewMatrix.mul(vec4(aB, 1)).toVar();
    const zn = near.negate().mul(1.0001);
    const aBehind = va.z.greaterThan(zn);
    const bBehind = vb.z.greaterThan(zn);
    If(facing1.notEqual(facing2).and(aBehind.and(bBehind).not()), () => {
      If(aBehind, () => { va.xyz.assign(mix(va.xyz, vb.xyz, zn.sub(va.z).div(vb.z.sub(va.z)))); });
      If(bBehind, () => { vb.xyz.assign(mix(vb.xyz, va.xyz, zn.sub(vb.z).div(va.z.sub(vb.z)))); });
      const ca = cameraProjectionMatrix.mul(va).toVar();
      const cb = cameraProjectionMatrix.mul(vb).toVar();
      const half = res.mul(0.5);
      const d = cb.xy.div(cb.w).sub(ca.xy.div(ca.w)).mul(half).toVar();
      const len = length(d).toVar();
      const dir = select(len.greaterThan(1e-4), d.div(len), vec2(1, 0));
      const c = select(positionGeometry.y.lessThan(0.5), ca, cb).toVar();
      // half a pixel more on each side for the feathered edge
      const reach = width.mul(0.5).add(0.5);
      c.xy.addAssign(vec2(dir.y.negate(), dir.x).mul(positionGeometry.x).mul(reach).div(half).mul(c.w));
      out.assign(c);
    });
    vColor.assign(aColor);
    vSide.assign(positionGeometry.x);
    return out;
  })();

  const material = new W.MeshBasicNodeMaterial({ transparent: true, depthWrite: false, depthTest: true, side: THREE.DoubleSide });
  material.name = 'HullOutlineNodeMaterial';
  (material as unknown as { vertexNode: unknown }).vertexNode = vertex;
  (material as unknown as { colorNode: unknown }).colorNode = Fn(() => {
    const reach = width.mul(0.5).add(0.5);
    const alpha = clamp(reach.sub(abs(vSide).mul(reach)), 0, 1).mul(opacity);
    If(alpha.lessThanEqual(float(0.004)), () => { Discard(); });
    return vec4(vColor, alpha);
  })();
  return material as unknown as THREE.Material;
}
