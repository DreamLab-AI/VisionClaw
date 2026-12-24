/**
 * Overview node sprite material (ADR-2182 D1, ADR-2183 D3).
 *
 * Camera-facing instanced quads sized in CSS pixels: the centre is fetched
 * from the node position texture by render index (nodePositionTexture.ts),
 * projected, and the corner offset added in clip space (the PointsNodeMaterial
 * technique, done by hand). Flat
 * soft-edged disc with a thin darker rim for contrast on dark backgrounds.
 * Unlit, alpha-blended, depth-tested.
 *
 * The highlight level arrives in the texture's w: greyed nodes are
 * desaturated and mixed `uGreyMix` toward the background at `uGreyOpacity`,
 * and sit at the back of the depth range so they never hide what is not greyed;
 * emphasised nodes are drawn `uEmphScale` larger and brighter. In halo mode
 * (the emphasis overlay that feeds selective bloom; max-blended) only emphasised nodes
 * draw, as a larger soft glow.
 *
 * Instance attributes: aIndex float (render index), aColor vec3 (linear RGB),
 * aSize float (CSS px before emphasis). Quad `position`: x, y ∈ {−1, +1}.
 */
import * as THREE from 'three';

export interface OverviewNodeUniforms {
  uPos: { value: THREE.Texture };
  uTexWidth: { value: number };
  uResolution: { value: THREE.Vector2 };
  uGreyMix: { value: number };
  uGreyOpacity: { value: number };
  uBg: { value: THREE.Color };
  uEmphScale: { value: number };
  uEmphBrighten: { value: number };
  /** 1 = halo overlay: emphasised nodes only, 2.5× size, soft glow. */
  uHalo: { value: number };
}

export function createOverviewNodeUniforms(posTex: THREE.Texture, texWidth: number, halo: boolean): OverviewNodeUniforms {
  return {
    uPos: { value: posTex },
    uTexWidth: { value: texWidth },
    uResolution: { value: new THREE.Vector2(1, 1) },
    uGreyMix: { value: 0.65 },
    uGreyOpacity: { value: 0.1 },
    uBg: { value: new THREE.Color(0, 0, 0) },
    uEmphScale: { value: 1.35 },
    uEmphBrighten: { value: 1.25 },
    uHalo: { value: halo ? 1 : 0 },
  };
}

export function createOverviewNodeGeometry(capacity: number): THREE.InstancedBufferGeometry {
  const geo = new THREE.InstancedBufferGeometry();
  geo.setAttribute('position', new THREE.BufferAttribute(new Float32Array([
    -1, -1, 0, 1, -1, 0, 1, 1, 0, -1, 1, 0,
  ]), 3));
  geo.setIndex([0, 1, 2, 0, 2, 3]);
  const cap = Math.max(1, capacity);
  geo.setAttribute('aIndex', new THREE.InstancedBufferAttribute(new Float32Array(cap), 1));
  geo.setAttribute('aColor', new THREE.InstancedBufferAttribute(new Float32Array(cap * 3), 3));
  geo.setAttribute('aSize', new THREE.InstancedBufferAttribute(new Float32Array(cap), 1));
  geo.instanceCount = 0;
  return geo;
}

/** Sprite sizes (CSS px) between which the dark rim fades in. */
export const SPRITE_RIM_FROM_PX = 5;
export const SPRITE_RIM_FULL_PX = 10;

/** Halo size multiple (the bloom source is wider than the sprite). */
export const HALO_SCALE = 2.5;

/**
 * Least diameter (CSS px) of the ring round the selected or hovered node. In the
 * halo pass that node is drawn in front of everything, so it can be found under
 * its neighbours and at any distance.
 */
export const FOCAL_RING_PX = 40;

/** The sprite material (TSL; WebGPURenderer compiles it for either backend). */
export async function createTslOverviewNodeMaterial(
  uniforms: OverviewNodeUniforms,
  geometry: THREE.InstancedBufferGeometry,
): Promise<THREE.Material> {
  const W = await import('three/webgpu');
  // eslint-disable-next-line @typescript-eslint/no-explicit-any -- TSL node builder types have no stable public typing
  const T = (await import('three/tsl')) as any;
  const {
    Fn, float, int, vec3, vec4, ivec2, uniform, instancedBufferAttribute, positionGeometry,
    cameraViewMatrix, cameraProjectionMatrix, varyingProperty, select, clamp, max, mix, dot, length, smoothstep,
    Discard, If,
  } = T;
  const halo = uniforms.uHalo.value > 0.5;
  const u = {
    pos: T.texture(uniforms.uPos.value).onRenderUpdate(() => uniforms.uPos.value),
    texWidth: uniform(uniforms.uTexWidth.value).onRenderUpdate(() => uniforms.uTexWidth.value),
    res: uniform(new THREE.Vector2(1, 1)).onRenderUpdate(() => uniforms.uResolution.value),
    greyMix: uniform(0.65).onRenderUpdate(() => uniforms.uGreyMix.value),
    greyOpacity: uniform(0.1).onRenderUpdate(() => uniforms.uGreyOpacity.value),
    bg: uniform(new THREE.Color()).onRenderUpdate(() => uniforms.uBg.value),
    emphScale: uniform(1.35).onRenderUpdate(() => uniforms.uEmphScale.value),
    emphBrighten: uniform(1.25).onRenderUpdate(() => uniforms.uEmphBrighten.value),
  };
  const aIndex = instancedBufferAttribute(geometry.getAttribute('aIndex'));
  const aColor = instancedBufferAttribute(geometry.getAttribute('aColor'));
  const aSize = instancedBufferAttribute(geometry.getAttribute('aSize'));
  const vColor = varyingProperty('vec3', 'vOnColor');
  const vAlpha = varyingProperty('float', 'vOnAlpha');
  const vCorner = varyingProperty('vec2', 'vOnCorner');
  const vSize = varyingProperty('float', 'vOnSize');
  const vFocal = varyingProperty('float', 'vOnFocal');

  const vertex = Fn(() => {
    const i = int(aIndex.add(0.5));
    const w = int(u.texWidth.add(0.5));
    const p = u.pos.load(ivec2(i.mod(w), i.div(w))).toVar();
    const greyed = p.w.lessThan(0.5);
    const emph = p.w.greaterThan(1.5);
    const clip = cameraProjectionMatrix.mul(cameraViewMatrix).mul(vec4(p.xyz, 1)).toVar();
    const size = aSize.mul(select(emph, u.emphScale, float(1))).toVar();
    const col = vec3(aColor).toVar();
    const alpha = float(1).toVar();
    If(greyed, () => {
      const l = dot(col, vec3(0.2126, 0.7152, 0.0722));
      col.assign(mix(vec3(l), vec3(u.bg), clamp(u.greyMix, 0, 1)));
      alpha.assign(u.greyOpacity);
      // Sprites write depth, so a near greyed one would punch a hole in the lit
      // nodes and links behind it. Squeezed into the last slice of the depth range
      // greyed sprites still sort among themselves but only ever lie behind.
      clip.z.assign(clip.w.mul(0.999).add(clip.z.mul(0.0009)));
    }).ElseIf(emph, () => {
      col.mulAssign(u.emphBrighten);
    });
    if (halo) {
      size.mulAssign(HALO_SCALE);
      alpha.assign(select(emph, float(0.6), float(0)));
      const focal = p.w.greaterThan(2.5); // LEVEL_FOCAL
      vFocal.assign(select(focal, float(1), float(0)));
      If(focal, () => {
        size.assign(max(size, float(FOCAL_RING_PX)));
        clip.z.assign(clip.w.mul(0.0005));
      });
    }
    clip.xy.addAssign(positionGeometry.xy.mul(size.mul(0.5)).div(u.res.mul(0.5)).mul(clip.w));
    vColor.assign(col);
    vAlpha.assign(alpha);
    vCorner.assign(positionGeometry.xy);
    vSize.assign(size);
    return select(alpha.greaterThan(0), clip, vec4(2, 2, 2, 1));
  })();

  const fragment = Fn(() => {
    If(vAlpha.lessThanEqual(0), () => { Discard(); });
    const r = length(vCorner);
    If(r.greaterThan(1), () => { Discard(); });
    if (halo) {
      // Premultiplied: the halo blends with `max` (below), which applies no alpha
      // weighting of its own, so the falloff has to be in the colour.
      const ha = vAlpha.mul(float(1).sub(smoothstep(0, 1, r)));
      const px = float(2).div(max(vSize, 1)); // one pixel, in units of r
      const ring = vFocal.mul(float(1).sub(smoothstep(px.mul(2.5), px.mul(3.5), float(1).sub(r)))).mul(smoothstep(0, px, float(1).sub(r)));
      return vec4(max(vColor.mul(ha), vec3(ring)), max(ha, ring));
    }
    const a = vAlpha.mul(float(1).sub(smoothstep(0.85, 1, r)));
    // A sprite of a few pixels is mostly rim, so the dark rim would hide its
    // colour: it fades in only once the disc is big enough to keep a centre.
    const rim = smoothstep(0.62, 0.78, r).mul(smoothstep(SPRITE_RIM_FROM_PX, SPRITE_RIM_FULL_PX, vSize));
    const col = mix(vColor, vColor.mul(0.45), rim);
    return vec4(col, a);
  })();

  const material = new W.MeshBasicNodeMaterial({
    transparent: true,
    depthWrite: !halo,
    depthTest: true,
    blending: halo ? THREE.CustomBlending : THREE.NormalBlending,
  });
  if (halo) {
    // Overlapping halos keep the brightest value instead of adding up. Hundreds of
    // emphasised nodes overlap at overview zoom; summed, they reached white and the
    // bloom spread that over the centre of the graph. One halo alone looks the same
    // as before. WebGPU requires both factors to be `one` with a min/max operation.
    material.blendEquation = THREE.MaxEquation;
    material.blendEquationAlpha = THREE.MaxEquation;
    material.blendSrc = THREE.OneFactor;
    material.blendDst = THREE.OneFactor;
    material.blendSrcAlpha = THREE.OneFactor;
    material.blendDstAlpha = THREE.OneFactor;
    material.premultipliedAlpha = true;
  }
  material.name = halo ? 'OverviewNodeHaloNodeMaterial' : 'OverviewNodeNodeMaterial';
  (material as unknown as { vertexNode: unknown }).vertexNode = vertex;
  (material as unknown as { colorNode: unknown }).colorNode = fragment;
  return material as unknown as THREE.Material;
}

/**
 * Sprite size in CSS px from the encoded size (ADR-2182 D1, "spriteSizePx ×
 * nodeEncoding size"). The encoder's size is computeNodeScale × nodeSize; the
 * smallest knowledge node is computeNodeScale ≈ SPRITE_SIZE_REF, so dividing
 * by nodeSize × SPRITE_SIZE_REF makes the smallest node exactly spriteSizePx
 * and larger nodes proportionally larger, clamped to [MIN, MAX] px.
 */
export const SPRITE_SIZE_REF = 2.5;
export const SPRITE_MIN_PX = 2;
export const SPRITE_MAX_PX = 24;

export function spriteSizePx(encodedSize: number, nodeSize: number, spritePx: number): number {
  const base = spritePx > 0 ? spritePx : 4;
  const gain = nodeSize > 0 ? nodeSize : 1;
  const rel = encodedSize > 0 ? encodedSize / (gain * SPRITE_SIZE_REF) : 1;
  const px = base * Math.max(1, rel);
  return px < SPRITE_MIN_PX ? SPRITE_MIN_PX : px > SPRITE_MAX_PX ? SPRITE_MAX_PX : px;
}
