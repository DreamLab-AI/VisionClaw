/**
 * Where the others in the room are pointing: a ring and a name on each node they hold or have
 * selected, and a small visor where a headset user's head is (ADR-2260).
 *
 * The marks keep their size on screen, so they can be read over ten thousand nodes from any
 * distance, and a ring grows with its node when the camera is close. There is one per person and
 * node, and a room is small, so the graph's size costs nothing here. They do not pulse. Only the
 * visor and the camera glide, and with Reduce motion they jump instead.
 */
import React, { useEffect, useMemo, useRef } from 'react';
import { useFrame, useThree } from '@react-three/fiber';
import * as THREE from 'three';
import { flyPose, frameRoutePose, type CameraPoseLike, type PoseVec } from '../visualisation/cameraFocus';
import { useReducedMotion } from '../visualisation/memoryCloud/useReducedMotion';
import { graphDataManager } from '../graph/managers/graphDataManager';
import { nodeEncoding } from '../graph/state/nodeEncoding';
import { nostrAuth } from '../../services/nostrAuthService';
import { DARK, inkOn, PALE, personMark } from './personLook';
import { headMarks, nodeMarks, offViewNodes, ringSize } from './roomMarkLayout';
import { ROOM_FOCUS_EVENT, type RoomFocus } from './roomFocus';
import { useRoomStore } from './roomStore';

interface Props {
  nodeIdToIndexMap: ReadonlyMap<string, number>;
  nodePositionsRef: React.RefObject<Float32Array | null>;
  /** The nodes the graph draws now. A node left out of it has a position but nothing there to mark. */
  renderedNodeIds: ReadonlySet<string>;
}

const RING_STEP_PX = 9;
/** Radius of a node whose size is not known yet, in graph units: a little more than a common one. */
const NODE_RADIUS = 1.3;
/** The node meshes have this radius before they are scaled by their size. */
const UNIT_RADIUS = 0.5;
/** Half the helmet's drawing, so that each band is two pixels high with one between on a plain screen. */
const HEAD_PX = 32;
const LABEL_PX = 18;
const LABEL_GAP_PX = 3;
const TEXTURE_SCALE = 3;
const FLY_SECONDS = 0.7;
/** What the camera frames around the place it is sent to, in graph units. */
const FOCUS_RADIUS = 12;
/** Share of the canvas the control dock covers. */
const DOCK_INSET = 0.1;
/** Share of the way a visor still has to go after a second. */
const HEAD_LAG = 0.002;

function texture(width: number, height: number, draw: (c: CanvasRenderingContext2D) => void): THREE.CanvasTexture {
  const canvas = document.createElement('canvas');
  canvas.width = width * TEXTURE_SCALE;
  canvas.height = height * TEXTURE_SCALE;
  const c = canvas.getContext('2d');
  if (c) {
    c.scale(TEXTURE_SCALE, TEXTURE_SCALE);
    draw(c);
  }
  const t = new THREE.CanvasTexture(canvas);
  t.colorSpace = THREE.SRGBColorSpace;
  return t;
}

/** The person's colour between two pale lines: some of the eight are nearly as dark as the scene. */
function ringTexture(colour: string, held: boolean, fine: boolean): THREE.CanvasTexture {
  return texture(64, 64, (c) => {
    const line = fine ? 0.3 : 1;
    const width = (held ? 9 : 4.5) * line;
    for (const [w, style] of [[width + 3 * line, PALE], [width, colour]] as const) {
      c.beginPath();
      c.arc(32, 32, 25, 0, Math.PI * 2);
      c.lineWidth = w;
      c.strokeStyle = style;
      c.stroke();
    }
  });
}

/** A compact helmet and collar. The bands on the collar are thick enough to count at HEAD_PX. */
function visorTexture(colour: string, mark: number): THREE.CanvasTexture {
  return texture(64, 64, (c) => {
    const plate = (x: number, y: number, w: number, h: number, radius: number, fill: string) => {
      c.beginPath();
      c.roundRect(x, y, w, h, radius);
      c.fillStyle = fill;
      c.fill();
    };
    plate(11, 3, 42, 47, 17, mark >= 4 ? PALE : colour);
    plate(11, 10, 42, 40, 12, colour);
    plate(5, 15, 54, 26, 10, PALE);
    plate(9, 19, 46, 18, 7, DARK);
    plate(15, 21, 34, 4, 2, '#5088ae');
    plate(14, 44, 36, 19, 7, DARK);
    for (let i = 0; i < mark % 4; i++) {
      plate(21, 46 + i * 6, 22, 4, 1, PALE);
    }
  });
}

const FONT = '600 12px Inter, system-ui, sans-serif';
let measuring: CanvasRenderingContext2D | null = null;

function labelTexture(name: string, colour: string): { map: THREE.CanvasTexture; aspect: number } {
  measuring ??= document.createElement('canvas').getContext('2d');
  if (measuring) measuring.font = FONT;
  const width = Math.ceil((measuring?.measureText(name).width ?? name.length * 7) + 14);
  const map = texture(width, 20, (c) => {
    c.beginPath();
    c.roundRect(0.5, 0.5, width - 1, 19, 6);
    c.fillStyle = colour;
    c.fill();
    c.lineWidth = 1;
    c.strokeStyle = PALE;
    c.stroke();
    c.font = FONT;
    c.fillStyle = inkOn(colour);
    c.textAlign = 'center';
    c.textBaseline = 'middle';
    c.fillText(name, width / 2, 10.5);
  });
  return { map, aspect: width / 20 };
}

const ignoreRays = (): void => {};

/** A flat picture facing the camera, over everything, that no click can hit. */
function picture(map: THREE.Texture, order: number): THREE.Sprite {
  const material = new THREE.SpriteMaterial({ map, transparent: true, depthTest: false, depthWrite: false, toneMapped: false });
  const sprite = new THREE.Sprite(material);
  sprite.renderOrder = order;
  sprite.raycast = ignoreRays;
  sprite.visible = false;
  return sprite;
}

interface Drawn {
  sprite: THREE.Sprite;
  label: THREE.Sprite;
  aspect: number;
  /** The ring in its usual and its thin line. A visor has one picture. */
  lines: { usual: THREE.Texture; fine?: THREE.Texture };
}

function drawn(map: THREE.CanvasTexture, name: string, colour: string, fine?: THREE.CanvasTexture): Drawn {
  const { map: labelMap, aspect } = labelTexture(name, colour);
  return { sprite: picture(map, 30), label: picture(labelMap, 31), aspect, lines: { usual: map, fine } };
}

function discard(d: Drawn): void {
  d.lines.usual.dispose();
  d.lines.fine?.dispose();
  d.sprite.material.dispose();
  d.label.material.map?.dispose();
  d.label.material.dispose();
}

/** The pictures for `marks`, remade only when what one of them shows has changed. */
function useDrawn<M>(marks: readonly M[], look: (m: M) => string, make: (m: M) => Drawn): Map<string, Drawn> {
  const kept = useRef(new Map<string, Drawn>());
  const now = useMemo(() => {
    const next = new Map<string, Drawn>();
    for (const m of marks) next.set(look(m), kept.current.get(look(m)) ?? make(m));
    return next;
  }, [marks]);
  useEffect(() => {
    for (const [key, d] of kept.current) if (now.get(key) !== d) discard(d);
    kept.current = now;
  }, [now]);
  useEffect(() => () => {
    for (const d of kept.current.values()) discard(d);
    kept.current = new Map();
  }, []);
  return now;
}

const at = new THREE.Vector3();
const up = new THREE.Vector3();

export const RoomMarks: React.FC<Props> = ({ nodeIdToIndexMap, nodePositionsRef, renderedNodeIds }) => {
  const participants = useRoomStore((s) => s.participants);
  const heads = useRoomStore((s) => s.heads);
  const camera = useThree((s) => s.camera);
  const controls = useThree((s) => s.controls) as unknown as {
    target: THREE.Vector3;
    update(): void;
    dispatchEvent(event: { type: string }): void;
    addEventListener(type: string, listener: () => void): void;
    removeEventListener(type: string, listener: () => void): void;
  } | null;
  const reducedMotion = useReducedMotion();

  const self = nostrAuth.getCurrentUser()?.pubkey;
  const marks = useMemo(() => nodeMarks(participants), [participants]);
  const visors = useMemo(
    () => headMarks(participants, heads, self ? `did:nostr:${self}` : null),
    [participants, heads, self],
  );
  const markLook = (m: (typeof marks)[number]) => `${m.key}|${m.held}|${m.name}`;
  const visorLook = (v: (typeof visors)[number]) => `${v.key}|${v.name}`;
  const rings = useDrawn(marks, markLook, (m) => drawn(ringTexture(m.colour, m.held, false), m.name, m.colour, ringTexture(m.colour, m.held, true)));
  const visorsDrawn = useDrawn(visors, visorLook, (v) => drawn(visorTexture(v.colour, personMark(v.key)), v.name, v.colour));

  const keyOf = (node: number): string => graphDataManager.reverseNodeIds.get(node) ?? String(node);
  const indexOf = (node: number): number | undefined => nodeIdToIndexMap.get(keyOf(node));
  const offView = useMemo(
    () => offViewNodes(participants, (node) => !nodeIdToIndexMap.has(keyOf(node)) || renderedNodeIds.has(keyOf(node))),
    [participants, renderedNodeIds, nodeIdToIndexMap],
  );
  useEffect(() => {
    useRoomStore.setState({ offView });
  }, [offView]);
  useEffect(() => () => useRoomStore.setState({ offView: new Set() }), []);
  const radiusOf = (node: number): number => {
    const size = nodeEncoding.sizes[indexOf(node) ?? -1];
    return size > 0 ? size * UNIT_RADIUS : NODE_RADIUS;
  };
  const placeOf = (node: number, out: THREE.Vector3): boolean => {
    const i = indexOf(node);
    const positions = nodePositionsRef.current;
    if (i === undefined || offView.has(node) || !positions || i * 3 + 2 >= positions.length) return false;
    out.set(positions[i * 3], positions[i * 3 + 1], positions[i * 3 + 2]);
    return true;
  };

  const flight = useRef<{ from: CameraPoseLike; to: CameraPoseLike; t0: number } | null>(null);
  const applyPose = (pose: CameraPoseLike): void => {
    camera.position.set(...pose.position);
    controls?.target.set(...pose.target);
    controls?.update();
  };
  const focus = useRef<(f: RoomFocus) => void>(() => {});
  focus.current = (f) => {
    const p = new THREE.Vector3();
    let radius = FOCUS_RADIUS;
    if ('node' in f) {
      if (!placeOf(f.node, p)) return;
      radius = Math.max(radius, 3 * radiusOf(f.node));
    } else p.set(...f.position);
    if (!controls || !(camera instanceof THREE.PerspectiveCamera)) return;
    // To the other camera flights this is the user moving the camera: they let go of it.
    controls.dispatchEvent({ type: 'start' });
    controls.dispatchEvent({ type: 'end' });
    const from: CameraPoseLike = {
      position: camera.position.toArray() as PoseVec,
      target: controls.target.toArray() as PoseVec,
    };
    const to = frameRoutePose(from, [p.toArray() as PoseVec], camera.fov, camera.aspect, radius, { bottom: DOCK_INSET });
    if (reducedMotion) applyPose(to);
    else flight.current = { from, to, t0: performance.now() };
  };
  useEffect(() => {
    const onFocus = (e: Event) => focus.current((e as CustomEvent<RoomFocus>).detail);
    const letGo = () => { flight.current = null; };
    window.addEventListener(ROOM_FOCUS_EVENT, onFocus);
    controls?.addEventListener('start', letGo);
    return () => {
      window.removeEventListener(ROOM_FOCUS_EVENT, onFocus);
      controls?.removeEventListener('start', letGo);
    };
  }, [controls]);

  useFrame(({ size }, delta) => {
    const f = flight.current;
    if (f) {
      const u = Math.min(1, (performance.now() - f.t0) / 1000 / FLY_SECONDS);
      applyPose(flyPose(f.from, f.to, u));
      if (u >= 1) flight.current = null;
    }
    if (rings.size === 0 && visorsDrawn.size === 0) return;

    const tan = camera instanceof THREE.PerspectiveCamera ? Math.tan((camera.fov * Math.PI) / 360) : 1;
    up.set(0, 1, 0).applyQuaternion(camera.quaternion);
    // Graph units that one pixel covers at `p`.
    const pixel = (p: THREE.Vector3) => (2 * tan * camera.position.distanceTo(p)) / Math.max(1, size.height);
    const label = (d: Drawn, p: THREE.Vector3, px: number, below: number, slot: number) => {
      const lift = below + (LABEL_GAP_PX + LABEL_PX / 2 + slot * (LABEL_PX + LABEL_GAP_PX)) * px;
      d.label.position.copy(p).addScaledVector(up, lift);
      d.label.scale.set(LABEL_PX * d.aspect * px, LABEL_PX * px, 1);
    };

    const crowd = new Map<number, number>();
    for (const m of marks) crowd.set(m.node, Math.max(crowd.get(m.node) ?? 0, m.slot));
    for (const m of marks) {
      const d = rings.get(markLook(m));
      if (!d) continue;
      const seen = placeOf(m.node, at);
      d.sprite.visible = d.label.visible = seen;
      if (!seen) continue;
      const px = pixel(at);
      const { across: base, fine } = ringSize(radiusOf(m.node), px);
      const line = (fine && d.lines.fine) || d.lines.usual;
      if (d.sprite.material.map !== line) d.sprite.material.map = line;
      const across = base + 2 * m.slot * RING_STEP_PX * px;
      d.sprite.position.copy(at);
      d.sprite.scale.setScalar(across);
      const widest = base + 2 * (crowd.get(m.node) ?? 0) * RING_STEP_PX * px;
      label(d, at, px, widest / 2, m.slot);
    }
    for (const v of visors) {
      const d = visorsDrawn.get(visorLook(v));
      if (!d) continue;
      at.set(...v.position);
      if (!d.sprite.visible || reducedMotion) d.sprite.position.copy(at);
      else d.sprite.position.lerp(at, 1 - Math.pow(HEAD_LAG, delta));
      d.sprite.visible = d.label.visible = true;
      const px = pixel(d.sprite.position);
      d.sprite.scale.setScalar(HEAD_PX * px);
      // From the helmet's middle to the picture's top edge, so the name clears the crown.
      label(d, d.sprite.position, px, (HEAD_PX / 2) * px, 0);
    }
  });

  return (
    <group name="room-marks">
      {[...rings, ...visorsDrawn].map(([key, d]) => (
        <React.Fragment key={key}>
          <primitive object={d.sprite} />
          <primitive object={d.label} />
        </React.Fragment>
      ))}
    </group>
  );
};
