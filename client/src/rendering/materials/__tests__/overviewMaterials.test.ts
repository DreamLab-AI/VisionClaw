/**
 * The overview materials build (ADR-2181/2182). Each is a TSL node material,
 * built for real from three/webgpu + three/tsl, which catches a wrong TSL
 * export or method at test time. Nothing runs on a GPU here.
 */
import { describe, it, expect } from 'vitest';
import * as THREE from 'three';
import {
  createOverviewEdgeGeometry, createOverviewEdgeUniforms, createTslOverviewEdgeMaterial,
} from '../OverviewEdgeMaterial';
import {
  createOverviewNodeGeometry, createOverviewNodeUniforms, createTslOverviewNodeMaterial,
  spriteSizePx, SPRITE_MIN_PX, SPRITE_MAX_PX,
} from '../OverviewNodeMaterial';

const tex = new THREE.DataTexture(new Float32Array(16), 4, 1, THREE.RGBAFormat, THREE.FloatType);
const edgeUniforms = () => createOverviewEdgeUniforms({
  posTex: tex, texWidth: 4, resolution: new THREE.Vector2(800, 600), dpr: 1, fadeNearPx: 50, fadeFarPx: 150,
  minOpacity: 0.25, opacity: 0.6, greyoutOpacity: 0.1, dashed: 0, dashPx: 6, gapPx: 4, useTint: 0,
  tint: new THREE.Color(1, 1, 1), near: 0.1,
});

describe('overview edge material', () => {
  it('geometry: one 4-vertex quad, instance attributes at capacity, nothing drawn yet', () => {
    const g = createOverviewEdgeGeometry(8);
    expect(g.getAttribute('position').count).toBe(4);
    expect(g.getAttribute('aEdge').count).toBe(8);
    expect(g.getAttribute('aColor').itemSize).toBe(3);
    expect(g.instanceCount).toBe(0);
  });
  it('builds an unlit blended node material with a clip-space vertexNode and a colorNode, no depth write', async () => {
    const g = createOverviewEdgeGeometry(8);
    const m = await createTslOverviewEdgeMaterial(edgeUniforms(), g) as THREE.Material & { isNodeMaterial?: boolean; vertexNode?: unknown; colorNode?: unknown };
    expect(m.isNodeMaterial).toBe(true);
    expect(m.vertexNode).toBeTruthy();
    expect(m.colorNode).toBeTruthy();
    expect(m.transparent).toBe(true);
    expect(m.depthWrite).toBe(false);
    expect(m.type).not.toMatch(/Line|Points/);
  });
});

describe('overview node material', () => {
  it('sprite and halo materials build: the sprite writes depth, the halo does not', async () => {
    for (const halo of [false, true]) {
      const g = createOverviewNodeGeometry(4);
      const m = await createTslOverviewNodeMaterial(createOverviewNodeUniforms(tex, 4, halo), g) as THREE.Material & { vertexNode?: unknown };
      expect(m.vertexNode).toBeDefined();
      expect(m.depthWrite).toBe(!halo);
      if (!halo) expect(m.blending).toBe(THREE.NormalBlending);
    }
  });

  // Hundreds of emphasised nodes sit on top of each other at overview zoom (217 for
  // "where are the gaps?"). Added together, their halos reached white and the bloom
  // spread that over the centre of the graph. Overlapping halos keep the brightest
  // value instead, so a crowd of halos is never brighter than one.
  it('overlapping halos keep the brightest value instead of adding up', async () => {
    const g = createOverviewNodeGeometry(4);
    const m = await createTslOverviewNodeMaterial(createOverviewNodeUniforms(tex, 4, true), g);
    expect(m.blending).toBe(THREE.CustomBlending);
    expect(m.blendEquation).toBe(THREE.MaxEquation);
    expect(m.blendEquationAlpha).toBe(THREE.MaxEquation);
    // WebGPU requires both factors to be `one` with a min/max operation.
    expect([m.blendSrc, m.blendDst, m.blendSrcAlpha, m.blendDstAlpha]).toEqual(
      [THREE.OneFactor, THREE.OneFactor, THREE.OneFactor, THREE.OneFactor]);
    // With max there is no alpha weighting by the blend stage, so the colour carries it.
    expect(m.premultipliedAlpha).toBe(true);
  });

  it('sprite size: spriteSizePx for the smallest node, larger nodes larger, clamped', () => {
    expect(spriteSizePx(1.0, 1.0, 4)).toBe(4);
    expect(spriteSizePx(2.0, 1.0, 4)).toBe(8);
    expect(spriteSizePx(1e6, 1, 4)).toBe(SPRITE_MAX_PX);
    expect(spriteSizePx(0, 1, 1)).toBe(SPRITE_MIN_PX);
  });
});

describe('overview edge breathe (desktop parity with xr-client edge_flow_common.gdshaderinc)', () => {
  // The old GLSL glass-edge shader carried the breathe; the TSL port declared
  // `time` but never read it, so the effect was silently lost on desktop when
  // the GLSL twins were deleted. These pin that the overview material now has it.
  it('ships the XR defaults: 60 s period, 0.8 depth, on by default', () => {
    const u = edgeUniforms();
    expect(u.uBreathePeriod.value).toBe(60);
    expect(u.uBreatheDepth.value).toBe(0.8);
    expect(u.uTime.value).toBe(0);
  });

  it('still builds a TSL material once the breathe term is in the alpha path', async () => {
    const g = createOverviewEdgeGeometry(8);
    const u = edgeUniforms();
    u.uTime.value = u.uBreathePeriod.value / 4;
    const m = await createTslOverviewEdgeMaterial(u, g) as THREE.Material & { colorNode?: unknown };
    expect(m.colorNode).toBeTruthy();
    expect(m.transparent).toBe(true);
  });
});
