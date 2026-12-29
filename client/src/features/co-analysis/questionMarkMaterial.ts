/**
 * How the mark of the open question is drawn: one small batch of flat quads that face the screen.
 *
 * The vertex shader reads the ends of each quad from the overview's node position texture
 * (features/graph/overview/nodePositionTexture.ts), as the overview edges do. So the mark follows its
 * nodes and the camera without any work on the processor: the instance data changes only with the
 * question or the set of nodes drawn.
 *
 * Shapes, all told by form and not by colour alone: a ring broken in four places (the rings of the
 * room are whole), round dots, and a "?" on a dark disc. Each has a dark edge, so that it can be read
 * over a light node or a label as well as over the scene. Under them a veil can dim the whole view:
 * it is one more quad of the same draw, does not move or fade, and so asks nothing of reduced motion.
 */
import * as THREE from 'three';
import { DARK } from '../room-presence/personLook';
import { DOTS_PER_SIDE, SHAPE_ASK, SHAPE_RING, SHAPE_VEIL } from './candidateMarkLayout';

/** A green that no link, path, selection or person is drawn in. */
export const QUESTION_COLOUR = '#1dffa2';

/**
 * Sizes in CSS pixels. Over 2,000 nodes with their labels a ring of 17 with a line of 3 was lost: a
 * label is 12 high, and many nodes are as wide as such a ring.
 */
const RING_MIN_RADIUS = 26;
const RING_WIDTH = 5;
/** Width of each of the ring's four breaks. */
const RING_BREAK = 14;
const DOT_RADIUS = 5;
/** Below this a dot cannot be seen, and is left out. */
const DOT_MIN_RADIUS = 1;
const ASK_HEIGHT = 32;
/** The dark disc under the "?", and the line round it. */
const DISC_RADIUS = 24;
const DISC_LINE = 2;
/** From the middle of the "?" to the first dot. */
const ASK_CLEAR = 36;
/** How far beside a recorded link its "?" stands: the disc keeps clear of the line. */
const BESIDE = 34;
/** Width of the dark edge. */
const EDGE = 3;
/** How much of what is under the veil it covers: labels stay readable, and the mark is brighter than all of them. */
const VEIL_OPACITY = 0.55;

/** Room between a node's outline and its ring, as a share of the node's radius. */
const RING_CLEAR = 1.5;
/** Share of the distance between two dots that one of them fills at most, so that they stay separate. */
const DOT_FILL = 0.3;

/** The "?" in units of its height, from its middle: a hook, a stem and a point. */
const HOOK = { y: 0.2, radius: 0.22 };
const STEM = { top: -0.02, bottom: -0.16 };
const POINT_Y = -0.4;
const STROKE = 0.075;

/** Over everything else in the scene, but under the marks of the people in the room. */
export const MARK_RENDER_ORDER = 29;

export interface QuestionMarkUniforms {
  uPos: { value: THREE.Texture };
  uTexWidth: { value: number };
  /** The canvas in CSS pixels. */
  uResolution: { value: THREE.Vector2 };
}

/** The quad, with room for `capacity` instances and none in use. */
export function createQuestionMarkGeometry(capacity: number): THREE.InstancedBufferGeometry {
  const geometry = new THREE.InstancedBufferGeometry();
  geometry.setAttribute('position', new THREE.BufferAttribute(new Float32Array([
    -1, -1, 0, 1, -1, 0, 1, 1, 0, -1, 1, 0,
  ]), 3));
  geometry.setIndex([0, 1, 2, 0, 2, 3]);
  geometry.setAttribute('aEnds', new THREE.InstancedBufferAttribute(new Float32Array(capacity * 2), 2));
  geometry.setAttribute('aLook', new THREE.InstancedBufferAttribute(new Float32Array(capacity * 4), 4));
  geometry.instanceCount = 0;
  return geometry;
}

/** Build the material for `geometry`: it reads that geometry's own instance attributes. */
export async function createQuestionMarkMaterial(
  uniforms: QuestionMarkUniforms,
  geometry: THREE.InstancedBufferGeometry,
): Promise<THREE.Material> {
  const W = await import('three/webgpu');
  // eslint-disable-next-line @typescript-eslint/no-explicit-any -- TSL node builder types have no stable public typing
  const T = (await import('three/tsl')) as any;
  const {
    Fn, If, Discard, float, int, vec2, vec4, ivec2, uniform, instancedBufferAttribute, positionGeometry, cameraNear,
    cameraViewMatrix, cameraProjectionMatrix, varyingProperty, select, abs, sign, clamp, max, min, length, mix, smoothstep,
  } = T;

  const position = T.texture(uniforms.uPos.value).onRenderUpdate(() => uniforms.uPos.value);
  const texWidth = uniform(uniforms.uTexWidth.value);
  const resolution = uniform(uniforms.uResolution.value);
  const ink = uniform(new THREE.Color(QUESTION_COLOUR));
  const edge = uniform(new THREE.Color(DARK));

  const ends = instancedBufferAttribute(geometry.getAttribute('aEnds'));
  const look = instancedBufferAttribute(geometry.getAttribute('aLook'));
  const isRing = look.x.lessThan(SHAPE_RING + 0.5);
  const isVeil = look.x.greaterThan(SHAPE_VEIL - 0.5);
  const isAsk = look.x.greaterThan(SHAPE_ASK - 0.5).and(isVeil.not());

  const nodeAt = (index: unknown) => {
    const i = int(float(index).add(0.5));
    const w = int(texWidth.add(0.5));
    return position.load(ivec2(i.mod(w), i.div(w))).xyz;
  };

  // From the middle of the quad, in CSS pixels; y points up.
  const vAt = varyingProperty('vec2', 'vQmAt');
  const vShape = varyingProperty('float', 'vQmShape');
  const vRadius = varyingProperty('float', 'vQmRadius');

  const vertex = Fn(() => {
    const out = vec4(2, 2, 2, 1).toVar();
    vAt.assign(vec2(0));
    vShape.assign(look.x);
    vRadius.assign(0);
    const a = cameraViewMatrix.mul(vec4(nodeAt(ends.x), 1)).toVar();
    const b = cameraViewMatrix.mul(vec4(nodeAt(ends.y), 1)).toVar();
    const near = cameraNear.negate().mul(1.0001);
    const aBehind = a.z.greaterThan(near);
    const bBehind = b.z.greaterThan(near);
    If(aBehind.and(bBehind).not(), () => {
      If(aBehind, () => { a.xyz.assign(mix(a.xyz, b.xyz, near.sub(a.z).div(b.z.sub(a.z)))); });
      If(bBehind, () => { b.xyz.assign(mix(b.xyz, a.xyz, near.sub(b.z).div(a.z.sub(b.z)))); });
      const ca = cameraProjectionMatrix.mul(a).toVar();
      const cb = cameraProjectionMatrix.mul(b).toVar();
      const half = resolution.mul(0.5);
      const sa = ca.xy.div(ca.w).mul(half).toVar();
      const sb = cb.xy.div(cb.w).mul(half).toVar();
      const along = sb.sub(sa).toVar();
      const span = length(along).toVar();
      const dir = select(span.greaterThan(1e-4), along.div(max(span, 1e-4)), vec2(1, 0)).toVar();
      const across = vec2(dir.y.negate(), dir.x);

      // A ring goes round its node, and never gets too small to see.
      const nodeRadius = look.z.mul(cameraProjectionMatrix.element(1).y).div(min(ca.w, cb.w)).mul(half.y);
      const ring = max(float(RING_MIN_RADIUS), nodeRadius.mul(RING_CLEAR)).toVar();
      // Dots share out what is left between the gap in the middle and the rings at the ends.
      const reach = span.mul(0.5).sub(ring).sub(RING_WIDTH);
      const step = reach.sub(ASK_CLEAR).div(DOTS_PER_SIDE).toVar();
      const dot = min(float(DOT_RADIUS), step.mul(DOT_FILL));
      const radius = select(isRing, ring, select(isAsk, float(DISC_RADIUS), dot)).toVar();

      const slot = look.y;
      const offset = select(abs(slot).greaterThan(0.5), sign(slot).mul(step.mul(abs(slot).sub(0.5)).add(ASK_CLEAR)), float(0));
      const centre = select(isRing, sa, mix(sa, sb, 0.5).add(dir.mul(offset)).add(across.mul(look.w.mul(BESIDE))));
      If(radius.greaterThanEqual(DOT_MIN_RADIUS), () => {
        const at = positionGeometry.xy.mul(radius.add(RING_WIDTH + EDGE + 1));
        vAt.assign(at);
        vRadius.assign(radius);
        out.assign(vec4(centre.add(at).div(half), 0, 1));
      });
    });
    If(isVeil, () => { out.assign(vec4(positionGeometry.xy, 0, 1)); });
    return out;
  })();

  /** Distance to the outline of a shape, in CSS pixels; negative inside. */
  const ringDistance = () => {
    const line = abs(length(vAt).sub(vRadius)).sub(RING_WIDTH / 2);
    const fromDiagonal = abs(abs(vAt.x).sub(abs(vAt.y))).mul(Math.SQRT1_2);
    return max(line, float(RING_BREAK / 2).sub(fromDiagonal));
  };
  const askDistance = () => {
    const p = vAt.div(ASK_HEIGHT);
    const h = p.sub(vec2(0, HOOK.y));
    // The hook is a circle without its lower left quarter.
    const open = h.x.lessThan(0).and(h.y.lessThan(0));
    const tips = min(length(h.add(vec2(HOOK.radius, 0))), length(h.add(vec2(0, HOOK.radius))));
    const hook = select(open, tips, abs(length(h).sub(HOOK.radius)));
    const stem = length(vec2(p.x, p.y.sub(clamp(p.y, STEM.bottom, STEM.top))));
    const point = length(p.sub(vec2(0, POINT_Y)));
    return min(min(hook, stem), point).sub(STROKE).mul(ASK_HEIGHT);
  };

  const fragment = Fn(() => {
    const isAskHere = vShape.greaterThan(SHAPE_ASK - 0.5);
    const isVeilHere = vShape.greaterThan(SHAPE_VEIL - 0.5);
    // Of the "?" the disc is the shape; the sign and the line round the disc are the ink on it.
    const fromMiddle = length(vAt).toVar();
    const line = abs(fromMiddle.sub(DISC_RADIUS - DISC_LINE / 2)).sub(DISC_LINE / 2);
    const distance = select(vShape.lessThan(SHAPE_RING + 0.5), ringDistance(),
      select(isAskHere, min(askDistance(), line), fromMiddle.sub(vRadius))).toVar();
    const outline = select(isAskHere, fromMiddle.sub(DISC_RADIUS), distance);
    const alpha = select(isVeilHere, float(VEIL_OPACITY), float(1).sub(smoothstep(-0.5, 0.5, outline.sub(EDGE)))).toVar();
    If(alpha.lessThanEqual(0), () => { Discard(); });
    return vec4(mix(ink, edge, select(isVeilHere, float(1), smoothstep(-0.5, 0.5, distance))), alpha);
  })();

  const material = new W.MeshBasicNodeMaterial({
    transparent: true, depthTest: false, depthWrite: false, toneMapped: false, fog: false, side: THREE.DoubleSide,
  });
  material.name = 'QuestionMarkNodeMaterial';
  Object.assign(material, { vertexNode: vertex, colorNode: fragment });
  return material;
}
