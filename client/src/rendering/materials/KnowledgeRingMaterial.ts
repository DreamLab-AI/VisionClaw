/**
 * Knowledge rings: one instanced torus per ringed gem, spun by the vertex
 * shader. The instance attributes change only when a ring is added, moves or
 * is recoloured, so a settled graph uploads nothing for them.
 *
 * Instance attributes: aCenter (world), aPhase (radians: start angle and tilt),
 * aColor (linear RGB).
 */
import * as THREE from 'three';

export interface RingUniforms {
  /** Spin angle, radians. */
  uAngle: { value: number };
  uScale: { value: number };
  uOpacity: { value: number };
}

export function createRingGeometry(torus: THREE.BufferGeometry, capacity: number): THREE.InstancedBufferGeometry {
  const geo = new THREE.InstancedBufferGeometry();
  geo.setIndex(torus.getIndex());
  geo.setAttribute('position', torus.getAttribute('position'));
  const cap = Math.max(1, capacity);
  for (const [name, stride] of [['aCenter', 3], ['aPhase', 1], ['aColor', 3]] as const) {
    const attr = new THREE.InstancedBufferAttribute(new Float32Array(cap * stride), stride);
    attr.setUsage(THREE.DynamicDrawUsage);
    geo.setAttribute(name, attr);
  }
  geo.instanceCount = 0;
  return geo;
}

/** Async because three/webgpu and three/tsl load on demand, as on the edge path. */
export async function createTslRingMaterial(uniforms: RingUniforms, geometry: THREE.InstancedBufferGeometry): Promise<THREE.Material> {
  const W = await import('three/webgpu');
  // eslint-disable-next-line @typescript-eslint/no-explicit-any -- TSL node builder types have no stable public typing
  const T = (await import('three/tsl')) as any;
  const {
    Fn, vec3, vec4, uniform, instancedBufferAttribute, positionGeometry, cameraViewMatrix, cameraProjectionMatrix,
    varyingProperty, sin, cos,
  } = T;
  const angle = uniform(0).onRenderUpdate(() => uniforms.uAngle.value);
  const scale = uniform(1).onRenderUpdate(() => uniforms.uScale.value);
  const opacity = uniform(1).onRenderUpdate(() => uniforms.uOpacity.value);
  const aCenter = vec3(instancedBufferAttribute(geometry.getAttribute('aCenter')));
  const aPhase = instancedBufferAttribute(geometry.getAttribute('aPhase'));
  const aColor = vec3(instancedBufferAttribute(geometry.getAttribute('aColor')));
  const vColor = varyingProperty('vec3', 'vRingColor');

  const vertex = Fn(() => {
    vColor.assign(aColor);
    // tilt about z, spin about y, tilt about x: the Euler XYZ order the rings always had
    const c = cos(aPhase.cos().mul(0.2)), s = sin(aPhase.cos().mul(0.2));
    const p = positionGeometry;
    const a = vec3(p.x.mul(c).sub(p.y.mul(s)), p.x.mul(s).add(p.y.mul(c)), p.z).toVar();
    const spin = angle.add(aPhase);
    const cy = cos(spin), sy = sin(spin);
    const b = vec3(a.x.mul(cy).add(a.z.mul(sy)), a.y, a.z.mul(cy).sub(a.x.mul(sy))).toVar();
    const cx = cos(aPhase.sin().mul(0.3)), sx = sin(aPhase.sin().mul(0.3));
    const r = vec3(b.x, b.y.mul(cx).sub(b.z.mul(sx)), b.y.mul(sx).add(b.z.mul(cx)));
    return cameraProjectionMatrix.mul(cameraViewMatrix).mul(vec4(r.mul(scale).add(aCenter), 1));
  })();

  const material = new W.MeshBasicNodeMaterial({ transparent: true, depthWrite: false, depthTest: true, toneMapped: false });
  material.name = 'KnowledgeRingNodeMaterial';
  (material as unknown as { vertexNode: unknown }).vertexNode = vertex;
  (material as unknown as { colorNode: unknown }).colorNode = Fn(() => vec4(vColor, opacity))();
  return material as unknown as THREE.Material;
}
