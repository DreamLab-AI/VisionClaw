/**
 * Overview node sprites (ADR-2182 D1) and the emphasis halo (D4).
 *
 * One screen-sized sprite per knowledge node, mirroring the knowledge gem
 * mesh instance for instance (GemNodesHandle.getOverviewSource): the same
 * render index and the same final colour (the encoding plus GemNodes'
 * overlays — cycles, SSSP, timeline, heat). Size is spriteSizePx × the
 * encoded size (nodeEncoding.sizes). Centres come from the node position
 * texture on the GPU; the attributes are rewritten only when the colours, the
 * encoding or the sprite size change. The gem LOD (GemNodes) draws gems over
 * the sprites at close zoom.
 *
 * The halo is a second, small batch holding only the emphasised nodes and the
 * ring round the selected and hovered one, whatever its population, drawn
 * additively and put on the bloom layer, so selective bloom (bloomScope
 * 'emphasis') blooms exactly the emphasised set.
 */
import React, { useEffect, useMemo, useRef, useState } from 'react';
import { useFrame, useThree } from '@react-three/fiber';
import * as THREE from 'three';
import {
  createOverviewNodeGeometry,
  createOverviewNodeUniforms,
  createTslOverviewNodeMaterial,
  spriteSizePx,
  type OverviewNodeUniforms,
} from '../../../rendering/materials/OverviewNodeMaterial';
import { enableBloom } from '../../../rendering/bloomLayer';
import { nodeEncoding } from '../state/nodeEncoding';
import { highlightMask } from '../state/highlightMask';
import { EMPHASIS_SCALE, backgroundFromSetting } from './highlightVisual';
import { planHalo } from './haloPlan';
import { useOverviewMaterial } from './useOverviewMaterial';
import { buildFault, isOverviewFaulted, overviewPositionsReady, setOverviewLive } from './overviewLive';
import { useRenderFaultWatch } from './useRenderFaultWatch';
import type { NodePositionTexture } from './nodePositionTexture';
import type { GemNodesHandle, GemOverviewSource } from '../components/GemNodes';

export interface OverviewNodeStyle {
  spriteSizePx: number;
  nodeSize: number;
  greyoutOpacity: number;
  background: string;
  /** Glow round the emphasised nodes (false under bloomScope 'off'). The ring stays. */
  halo: boolean;
}

interface Props {
  positions: NodePositionTexture;
  sourceRef: React.RefObject<GemNodesHandle | null>;
  /** The populations drawn as gems only: their selected and hovered node gets the ring too. */
  otherSourceRefs?: readonly React.RefObject<GemNodesHandle | null>[];
  style: OverviewNodeStyle;
}

/**
 * The source colours already carry the grey-out mix and the emphasis
 * brightening (GemNodes applies highlightVisualFor in its colour pass), so the
 * sprite shader must not apply them again: grey mix 0 keeps a greyed colour
 * as it is (it is already grey, so the shader's luma step is a no-op) and
 * brighten 1 leaves emphasised colours alone. The shader still owns what only
 * it can do: the greyed alpha and the emphasised size.
 */
function writeUniforms(u: OverviewNodeUniforms, w: number, h: number, style: OverviewNodeStyle): void {
  u.uResolution.value.set(w || 1, h || 1);
  u.uGreyMix.value = 0;
  u.uGreyOpacity.value = style.greyoutOpacity;
  u.uBg.value.setRGB(_bg.r, _bg.g, _bg.b);
  u.uEmphScale.value = EMPHASIS_SCALE;
  u.uEmphBrighten.value = 1;
}

const nextPow2 = (n: number) => 2 ** Math.ceil(Math.log2(Math.max(1, n)));

/**
 * The sprite capacity to mount for `count` nodes given the geometry actually
 * mounted (`mounted` = its aIndex attribute count), or null when it already
 * fits. Decided from the mounted geometry, never from React state: useFrame
 * fires every frame while setState is batched, so a decision on the stale
 * closure value re-queues the same grow and never reaches the fill loop.
 */
export function spriteCapacityToMount(count: number, mounted: number): number | null {
  return count > mounted ? nextPow2(count) : null;
}
const _bg = { r: 0, g: 0, b: 0 };
const _others: GemOverviewSource[] = [];
const NO_SOURCES: readonly React.RefObject<GemNodesHandle | null>[] = [];

function useSpriteMesh(
  positions: NodePositionTexture, capacity: number, halo: boolean, renderOrder: number,
): { mesh: THREE.Mesh | null; geometry: THREE.InstancedBufferGeometry; uniforms: OverviewNodeUniforms } {
  const geometry = useMemo(() => createOverviewNodeGeometry(capacity), [capacity]);
  useEffect(() => () => geometry.dispose(), [geometry]);
  const uniforms = useMemo(() => createOverviewNodeUniforms(positions.texture, positions.width, halo), [positions, halo]);
  useEffect(() => positions.onReallocate(() => { uniforms.uPos.value = positions.texture; }), [positions, uniforms]);
  const material = useOverviewMaterial(geometry, uniforms, createTslOverviewNodeMaterial, buildFault('nodes'));
  const mesh = useMemo(() => {
    if (!material) return null;
    const m = new THREE.Mesh(geometry, material);
    m.name = halo ? 'overview-node-halo' : 'overview-nodes';
    m.frustumCulled = false;
    m.renderOrder = renderOrder;
    m.raycast = () => {}; // picking stays on the gem mesh (GemNodes' full-population raycast)
    if (halo) enableBloom(m);
    return m;
  }, [geometry, material, halo, renderOrder]);
  return { mesh, geometry, uniforms };
}

export const OverviewNodes: React.FC<Props> = ({ positions, sourceRef, otherSourceRefs = NO_SOURCES, style }) => {
  const { size } = useThree();
  const [capacity, setCapacity] = useState(4096);
  const [haloCapacity, setHaloCapacity] = useState(64);
  const sprites = useSpriteMesh(positions, capacity, false, 2);
  const halo = useSpriteMesh(positions, haloCapacity, true, 3);
  // Gems hide beyond the LOD distance only while these sprites really draw.
  const spritesLive = sprites.mesh !== null;
  useRenderFaultWatch(sprites.mesh, 'nodes');
  useRenderFaultWatch(halo.mesh, 'nodes');
  useEffect(() => {
    setOverviewLive('nodes', spritesLive);
    return () => setOverviewLive('nodes', false);
  }, [spritesLive]);
  const last = useRef({ colorVersion: -1, encVersion: -1, count: -1, spritePx: -1, nodeSize: -1, geo: null as unknown, maskVersion: -1, haloGeo: null as unknown, glow: true, others: [] as number[] });

  useFrame(() => {
    // Nothing to draw at the origin before the texture has real positions; a
    // faulted layer stays hidden (useRenderFaultWatch).
    const ready = overviewPositionsReady() && !isOverviewFaulted('nodes');
    if (sprites.mesh) sprites.mesh.visible = ready;
    if (halo.mesh) halo.mesh.visible = ready;
    const src = sourceRef.current?.getOverviewSource() ?? null;
    const count = src ? src.count : 0;
    const l = last.current;
    const geo = sprites.geometry;
    // Grow from the geometry actually mounted, not the closure's `capacity`.
    // useFrame runs every frame while React batches setCapacity until the next
    // render, so bailing on the stale closure value re-queued the same grow and
    // returned forever: the mesh reached the right size but the fill loop below
    // never ran and instanceCount stayed 0 (9,595 gems drawn over 0 sprites).
    const grow = spriteCapacityToMount(count, geo.getAttribute('aIndex')?.count ?? 0);
    if (grow !== null) { setCapacity(grow); return; }
    if (src && (src.colorVersion !== l.colorVersion || nodeEncoding.version !== l.encVersion || count !== l.count ||
      style.spriteSizePx !== l.spritePx || style.nodeSize !== l.nodeSize || geo !== l.geo)) {
      l.colorVersion = src.colorVersion; l.encVersion = nodeEncoding.version; l.count = count;
      l.spritePx = style.spriteSizePx; l.nodeSize = style.nodeSize; l.geo = geo;
      const aIndex = (geo.getAttribute('aIndex') as THREE.InstancedBufferAttribute);
      const aColor = (geo.getAttribute('aColor') as THREE.InstancedBufferAttribute);
      const aSize = (geo.getAttribute('aSize') as THREE.InstancedBufferAttribute);
      const ia = aIndex.array as Float32Array, ca = aColor.array as Float32Array, sa = aSize.array as Float32Array;
      const sizes = nodeEncoding.sizes;
      for (let i = 0; i < count; i++) {
        const ri = src.renderIndex[i];
        ia[i] = ri;
        ca[i * 3] = src.colors[i * 3]; ca[i * 3 + 1] = src.colors[i * 3 + 1]; ca[i * 3 + 2] = src.colors[i * 3 + 2];
        sa[i] = spriteSizePx(ri < sizes.length ? sizes[ri] : 0, style.nodeSize, style.spriteSizePx);
      }
      aIndex.needsUpdate = true; aColor.needsUpdate = true; aSize.needsUpdate = true;
      geo.instanceCount = count;
      l.maskVersion = -1; // halo follows the colours
    }
    if (!src) geo.instanceCount = 0;

    // Halo: the emphasised subset and the focal ring, rebuilt when the mask, the
    // colours or what the populations draw changes.
    const hgeo = halo.geometry;
    let othersChanged = l.others.length !== otherSourceRefs.length * 2;
    _others.length = 0;
    for (let i = 0; i < otherSourceRefs.length; i++) {
      const o = otherSourceRefs[i].current?.getOverviewSource() ?? null;
      const drawn = o ? o.count : -1, members = o ? o.memberVersion : -1;
      if (o) _others.push(o);
      if (l.others[i * 2] !== drawn || l.others[i * 2 + 1] !== members) {
        l.others[i * 2] = drawn; l.others[i * 2 + 1] = members;
        othersChanged = true;
      }
    }
    if (othersChanged) { l.others.length = otherSourceRefs.length * 2; l.maskVersion = -1; }
    if (highlightMask.version !== l.maskVersion || hgeo !== l.haloGeo || style.halo !== l.glow) {
      const plan = planHalo(src, _others, highlightMask.getMask(), highlightMask.presentFlags, style.halo);
      if (plan.length > haloCapacity) { setHaloCapacity(nextPow2(plan.length)); return; }
      l.maskVersion = highlightMask.version; l.haloGeo = hgeo; l.glow = style.halo;
      const sa = geo.getAttribute('aSize').array as Float32Array;
      const ca = geo.getAttribute('aColor').array as Float32Array;
      const hi = hgeo.getAttribute('aIndex').array as Float32Array;
      const hc = hgeo.getAttribute('aColor').array as Float32Array;
      const hs = hgeo.getAttribute('aSize').array as Float32Array;
      for (let k = 0; k < plan.length; k++) {
        const { index, sprite } = plan[k];
        hi[k] = index;
        // Black adds nothing under the halo's max blending: the ring alone.
        hs[k] = sprite < 0 ? 0 : sa[sprite];
        for (let c = 0; c < 3; c++) hc[k * 3 + c] = sprite < 0 ? 0 : ca[sprite * 3 + c];
      }
      hgeo.getAttribute('aIndex').needsUpdate = true;
      hgeo.getAttribute('aColor').needsUpdate = true;
      hgeo.getAttribute('aSize').needsUpdate = true;
      hgeo.instanceCount = plan.length;
    }

    backgroundFromSetting(style.background, _bg);
    writeUniforms(sprites.uniforms, size.width, size.height, style);
    writeUniforms(halo.uniforms, size.width, size.height, style);
  }, -0.3);

  return (
    <>
      {sprites.mesh && <primitive object={sprites.mesh} />}
      {halo.mesh && <primitive object={halo.mesh} />}
    </>
  );
};
