import { describe, it, expect } from 'vitest';
import * as THREE from 'three';
import {
  sceneFitBounds,
  createSettleTrigger,
  cloudFitKey,
  CLOUD_SETTLE_MS,
  unoccludedRect,
  fitPose,
  knowledgeBodyBounds,
  normaliseFitTarget,
  fitIncludesCloud,
  focusBodyPoints,
  fitPosePoints,
  neighbourhoodPoints,
  FIT_LABEL_ROOM,
  DEFAULT_FIT_TARGET,
  type CloudFitInput,
  type Rect,
} from '../sceneFitBounds';
import { robustBounds } from '../../../../utils/robustBounds';
import { separatedFrame, place, Vertex, type Vec3 } from '../../triLayout';
import { cloudPlacement } from '../../../visualisation/memoryCloud/cloudFrame';

// one graph body: 300 points, radius ~120 around a local centre
let s = 7;
const rnd = () => ((s = (s * 1103515245 + 12345) & 0x7fffffff) / 0x7fffffff) * 2 - 1;
const blob: Vec3[] = Array.from({ length: 300 }, () => [rnd() * 120, rnd() * 120, rnd() * 120] as Vec3);

function projected(): Float32Array {
  const f = separatedFrame();
  const out: number[] = [];
  for (const v of [Vertex.Knowledge, Vertex.Ontology]) for (const p of blob) out.push(...place(f, v, p));
  return new Float32Array(out);
}

const inside = (b: { centre: [number, number, number]; radius: number }, c: Vec3, r: number) =>
  Math.hypot(c[0] - b.centre[0], c[1] - b.centre[1], c[2] - b.centre[2]) + r <= b.radius + 1e-3;

const cloud = { bounds: { centre: [5, -3, 2] as [number, number, number], radius: 80 }, radiusInGraphs: 10 };

describe('sceneFitBounds', () => {
  it('frames both graphs and the ×10 cloud behind them', () => {
    const pos = projected();
    const fit = sceneFitBounds(pos, pos.length / 3, cloud)!;
    const f = separatedFrame();
    const local = robustBounds(blob.flat(), blob.length)!;
    for (const v of [Vertex.Knowledge, Vertex.Ontology]) {
      expect(inside(fit, place(f, v, local.centre), local.radius), `graph ${v}`).toBe(true);
    }
    // the cloud: where cloudFrame puts it, at its placed radius
    const p = cloudPlacement(cloud.bounds, local, cloud.radiusInGraphs);
    expect(inside(fit, p.position, p.scale * cloud.bounds.radius), 'cloud').toBe(true);
    // a graphs-only fit would leave the cloud out
    const old = robustBounds(pos, pos.length / 3)!;
    expect(inside(old, p.position, p.scale * cloud.bounds.radius)).toBe(false);
  });

  it('is tight: no bigger than the spheres need', () => {
    const pos = projected();
    const fit = sceneFitBounds(pos, pos.length / 3, cloud)!;
    const local = robustBounds(blob.flat(), blob.length)!;
    const p = cloudPlacement(cloud.bounds, local, cloud.radiusInGraphs);
    const rc = p.scale * cloud.bounds.radius;
    // the farthest graph point and the cloud's far side bound the sphere;
    // when the closer cloud encloses both graphs (ADR-2135, 2026-10-08) the
    // cloud's own sphere is the bound
    const span = Math.hypot(...p.position) + rc + separatedFrame().radius + local.radius;
    expect(fit.radius).toBeLessThanOrEqual(Math.max(span / 2, rc) + 1);
  });

  it('without the cloud frames only the two graphs', () => {
    const pos = projected();
    const withCloud = sceneFitBounds(pos, pos.length / 3, cloud)!;
    const without = sceneFitBounds(pos, pos.length / 3, null)!;
    expect(without.radius).toBeLessThan(withCloud.radius);
    expect(without.centre[2]).toBeGreaterThan(withCloud.centre[2]); // the cloud is behind (−Z)
  });

  it('no positions: null', () => {
    expect(sceneFitBounds(new Float32Array(0), 0, cloud)).toBeNull();
  });
});

// ── ADR-2180 fit scopes ──
describe('sceneFitBounds fit targets (ADR-2180)', () => {
  const f = separatedFrame();
  const local = robustBounds(blob.flat(), blob.length)!;

  it("D2: 'scene' is today's sceneFitBounds result exactly, and the default", () => {
    const pos = projected();
    const today = sceneFitBounds(pos, pos.length / 3, cloud)!;
    expect(sceneFitBounds(pos, pos.length / 3, cloud, 'scene')).toEqual(today);
    expect(sceneFitBounds(pos, pos.length / 3, null, 'scene')).toEqual(sceneFitBounds(pos, pos.length / 3, null));
  });

  it("'graphs' frames both graph bodies and never the cloud", () => {
    const pos = projected();
    expect(sceneFitBounds(pos, pos.length / 3, cloud, 'graphs')).toEqual(sceneFitBounds(pos, pos.length / 3, null));
  });

  it("'knowledge' frames the knowledge body only, at its vertex", () => {
    const pos = projected();
    const fit = sceneFitBounds(pos, pos.length / 3, cloud, 'knowledge')!;
    const kc = place(f, Vertex.Knowledge, local.centre);
    expect(Math.hypot(fit.centre[0] - kc[0], fit.centre[1] - kc[1], fit.centre[2] - kc[2])).toBeLessThan(1e-3);
    expect(fit.radius).toBeCloseTo(local.radius, 3);
    // the ontology body is outside the frame
    const oc = place(f, Vertex.Ontology, local.centre);
    expect(inside(fit, oc, 0)).toBe(false);
    // and the whole-scene frame is much larger
    expect(fit.radius).toBeLessThan(sceneFitBounds(pos, pos.length / 3, cloud)!.radius / 2);
  });

  it("D3 (pure part): 'knowledge' does not depend on the cloud or on the ontology body", () => {
    const pos = projected();
    const a = sceneFitBounds(pos, pos.length / 3, null, 'knowledge')!;
    expect(sceneFitBounds(pos, pos.length / 3, cloud, 'knowledge')).toEqual(a);
    // move the whole ontology body: the knowledge frame does not move
    const moved = pos.slice();
    for (let i = blob.length; i < blob.length * 2; i++) moved[i * 3 + 1] += 500;
    const b = sceneFitBounds(moved, moved.length / 3, null, 'knowledge')!;
    expect(b.centre[0]).toBeCloseTo(a.centre[0], 4);
    expect(b.centre[2]).toBeCloseTo(a.centre[2], 4);
    expect(b.radius).toBeCloseTo(a.radius, 4);
  });

  it("'knowledge' is outlier-trimmed: a few far knowledge rows do not shrink the body", () => {
    const pos = projected();
    const base = knowledgeBodyBounds(pos, pos.length / 3)!;
    const withOutliers = Array.from(pos);
    const kv = f.vertices[Vertex.Knowledge];
    for (let k = 0; k < 6; k++) withOutliers.push(kv[0] + 40 * k, 3000 + k, kv[2] - 20 * k); // tall spikes above the knowledge vertex
    const out = knowledgeBodyBounds(withOutliers, withOutliers.length / 3)!;
    expect(out.radius).toBeLessThan(base.radius * 1.1);
  });

  it("'knowledge' with no rows: null", () => {
    expect(sceneFitBounds(new Float32Array(0), 0, cloud, 'knowledge')).toBeNull();
  });

  it('normalises stored scopes; only the whole scene includes the cloud', () => {
    expect(DEFAULT_FIT_TARGET).toBe('knowledge');
    expect(normaliseFitTarget(undefined)).toBe('knowledge');
    expect(normaliseFitTarget('bogus')).toBe('knowledge');
    expect(normaliseFitTarget('graphs')).toBe('graphs');
    expect(normaliseFitTarget('scene')).toBe('scene');
    expect(fitIncludesCloud('scene')).toBe(true);
    expect(fitIncludesCloud('graphs')).toBe(false);
    expect(fitIncludesCloud('knowledge')).toBe(false);
  });

  it('D1 (pure part): the knowledge body fills at least half the shorter axis after the fit', () => {
    const pos = projected();
    const fit = sceneFitBounds(pos, pos.length / 3, cloud, 'knowledge')!;
    const whole = { left: 0, top: 0, right: VIEW_D1.width, bottom: VIEW_D1.height };
    const pose = fitPose(fit, { fovDeg: 75, aspect: VIEW_D1.width / VIEW_D1.height }, VIEW_D1, whole);
    const cam = new THREE.PerspectiveCamera(75, VIEW_D1.width / VIEW_D1.height, 0.1, 1e6);
    cam.position.set(...pose.position);
    cam.lookAt(new THREE.Vector3(...pose.target));
    cam.updateMatrixWorld();
    const d = cam.position.distanceTo(new THREE.Vector3(...fit.centre));
    const pxRadius = (fit.radius / (d * Math.tan((75 * Math.PI) / 360))) * (VIEW_D1.height / 2);
    expect(2 * pxRadius).toBeGreaterThanOrEqual(0.5 * Math.min(VIEW_D1.width, VIEW_D1.height));
  });
});

const VIEW_D1 = { width: 1440, height: 900 };

describe('cloudFitKey', () => {
  it('is empty while the cloud is off or unloaded, and names snapshot and scale otherwise', () => {
    expect(cloudFitKey(false, 'abc', 5)).toBe('');
    expect(cloudFitKey(true, null, 5)).toBe('');
    expect(cloudFitKey(true, 'abc', 5)).toBe('abc|5');
    expect(cloudFitKey(true, 'abc', 6)).not.toBe(cloudFitKey(true, 'abc', 5));
  });
});

describe('createSettleTrigger', () => {
  it('fires once after the value stops changing, never on every tick', () => {
    const t = createSettleTrigger(CLOUD_SETTLE_MS);
    expect(t.update(0, 0)).toBe(false); // initial value is the baseline, not a change
    let fired = 0;
    for (let i = 1; i <= 20; i++) if (t.update(i * 20, i * 50)) fired++;
    expect(fired).toBe(0);
    expect(t.update(400, 1000 + CLOUD_SETTLE_MS - 1)).toBe(false);
    expect(t.update(400, 1000 + CLOUD_SETTLE_MS)).toBe(true);
    expect(t.update(400, 5000)).toBe(false); // once per settle
    expect(t.update(0, 6000)).toBe(false);
    expect(t.update(0, 6000 + CLOUD_SETTLE_MS)).toBe(true);
  });

  it('a cloud snapshot arriving after the first fit refits once', () => {
    const t = createSettleTrigger(CLOUD_SETTLE_MS);
    expect(t.update(cloudFitKey(true, null, 5), 0)).toBe(false);
    expect(t.update(cloudFitKey(true, 'snap', 5), 100)).toBe(false);
    expect(t.update(cloudFitKey(true, 'snap', 5), 100 + CLOUD_SETTLE_MS)).toBe(true);
    expect(t.update(cloudFitKey(true, 'snap', 5), 5000)).toBe(false);
  });
});

// ── fit inside the unoccluded viewport (operator report 2026-10-08) ──
// Live numbers from the desktop at 1440×900: the explorer panel's rect, the
// control dock's, and the snapshot's robust cloud bounds (5–95% box).
const VIEW = { width: 1440, height: 900 };
const PANEL: Rect = { left: 1058, top: 14, right: 1426, bottom: 478 };
const DOCK: Rect = { left: 163, top: 750, right: 1277, bottom: 845 };
const LIVE_CLOUD = { centre: [8.75, 5.69, -0.81] as Vec3, half: [81.26, 64.25, 40.04] as Vec3 };
const liveCloud: CloudFitInput = {
  bounds: { centre: LIVE_CLOUD.centre, radius: Math.hypot(...LIVE_CLOUD.half) },
  radiusInGraphs: 10,
};

/** pixel position of a world point through a camera posed as `pose` */
function projector(pose: { position: Vec3; target: Vec3 }) {
  const cam = new THREE.PerspectiveCamera(75, VIEW.width / VIEW.height, 0.1, 1e6);
  cam.position.set(...pose.position);
  cam.lookAt(new THREE.Vector3(...pose.target));
  cam.updateMatrixWorld();
  return (p: Vec3) => {
    const v = new THREE.Vector3(...p).project(cam);
    return { x: ((v.x + 1) / 2) * VIEW.width, y: ((1 - v.y) / 2) * VIEW.height, front: v.z < 1 };
  };
}

/** the 8 corners of the cloud's robust box where cloudFrame places it, at a yaw of the outer group */
function cloudCorners(yaw: number): Vec3[] {
  const local = robustBounds(blob.flat(), blob.length)!;
  const p = cloudPlacement(liveCloud.bounds, local, liveCloud.radiusInGraphs);
  const out: Vec3[] = [];
  for (const sx of [-1, 1]) for (const sy of [-1, 1]) for (const sz of [-1, 1]) {
    const c: Vec3 = [sx * LIVE_CLOUD.half[0], sy * LIVE_CLOUD.half[1], sz * LIVE_CLOUD.half[2]];
    const cs = Math.cos(yaw), sn = Math.sin(yaw);
    const r: Vec3 = [c[0] * cs + c[2] * sn, c[1], -c[0] * sn + c[2] * cs];
    out.push([p.position[0] + p.scale * r[0], p.position[1] + p.scale * r[1], p.position[2] + p.scale * r[2]]);
  }
  return out;
}

const within = (q: { x: number; y: number; front: boolean }, r: Rect) =>
  q.front && q.x >= r.left - 0.5 && q.x <= r.right + 0.5 && q.y >= r.top - 0.5 && q.y <= r.bottom + 0.5;

describe('unoccludedRect', () => {
  it('is the whole view with nothing over it', () => {
    expect(unoccludedRect(VIEW, [])).toEqual({ left: 0, top: 0, right: 1440, bottom: 900 });
  });
  it('is the largest free rectangle beside the explorer panel and above the dock', () => {
    expect(unoccludedRect(VIEW, [PANEL, DOCK])).toEqual({ left: 0, top: 0, right: 1058, bottom: 750 });
  });
  it('ignores occluders outside the view and empty ones', () => {
    const r = unoccludedRect(VIEW, [{ left: 2000, top: 0, right: 2100, bottom: 50 }, { left: 10, top: 10, right: 10, bottom: 400 }]);
    expect(r).toEqual({ left: 0, top: 0, right: 1440, bottom: 900 });
  });
});

describe('fitPose', () => {
  it('lands both graphs and the memory cloud inside the unoccluded viewport, at every cloud yaw', () => {
    const pos = projected();
    const fit = sceneFitBounds(pos, pos.length / 3, liveCloud)!;
    const free = unoccludedRect(VIEW, [PANEL, DOCK]);
    const proj = projector(fitPose(fit, { fovDeg: 75, aspect: VIEW.width / VIEW.height }, VIEW, free));
    for (let k = 0; k < 8; k++) {
      for (const c of cloudCorners((k * Math.PI) / 4)) expect(within(proj(c), free), `cloud corner ${c}`).toBe(true);
    }
    const f = separatedFrame();
    for (const v of [Vertex.Knowledge, Vertex.Ontology]) for (const p of blob) {
      expect(within(proj(place(f, v, p)), free), `graph ${v}`).toBe(true);
    }
  });

  it('frames tightly: the cloud spans a large share of the free rectangle, not a speck', () => {
    const pos = projected();
    const fit = sceneFitBounds(pos, pos.length / 3, liveCloud)!;
    const free = unoccludedRect(VIEW, [PANEL, DOCK]);
    const proj = projector(fitPose(fit, { fovDeg: 75, aspect: VIEW.width / VIEW.height }, VIEW, free));
    const xs = cloudCorners(0).map((c) => proj(c).x);
    expect(Math.max(...xs) - Math.min(...xs)).toBeGreaterThan(0.4 * (free.right - free.left));
  });

  it('the old centred whole-view fit put the cloud under the explorer panel', () => {
    const pos = projected();
    const fit = sceneFitBounds(pos, pos.length / 3, liveCloud)!;
    const whole = { left: 0, top: 0, right: VIEW.width, bottom: VIEW.height };
    const proj = projector(fitPose(fit, { fovDeg: 75, aspect: VIEW.width / VIEW.height }, VIEW, whole));
    const free = unoccludedRect(VIEW, [PANEL, DOCK]);
    const all = [0, 1, 2, 3].flatMap((k) => cloudCorners((k * Math.PI) / 2));
    expect(all.some((c) => !within(proj(c), free))).toBe(true);
  });

  it('keeps the elevated three-quarter view: camera above and in front of the target', () => {
    const pos = projected();
    const fit = sceneFitBounds(pos, pos.length / 3, liveCloud)!;
    const pose = fitPose(fit, { fovDeg: 75, aspect: 1.6 }, VIEW, unoccludedRect(VIEW, [PANEL]));
    const d: Vec3 = [pose.position[0] - pose.target[0], pose.position[1] - pose.target[1], pose.position[2] - pose.target[2]];
    expect(d[1] / d[2]).toBeCloseTo(0.3, 5);
    expect(d[2]).toBeGreaterThan(fit.radius);
  });
});

// ── the body that holds the graph (ADR-2243) ──
describe('the focus body is the one that holds the graph', () => {
  const f = separatedFrame();
  const local = robustBounds(blob.flat(), blob.length)!;
  const rows = (v: 0 | 1, pts: Vec3[]) => pts.flatMap((p) => place(f, v, p));
  const centreNear = (c: Vec3, at: Vec3) => Math.hypot(c[0] - at[0], c[1] - at[1], c[2] - at[2]);

  it('all nodes in the ontology body: frames it where it is, not the empty knowledge vertex', () => {
    const pos = new Float32Array(rows(Vertex.Ontology, blob));
    const fit = knowledgeBodyBounds(pos, blob.length)!;
    expect(centreNear(fit.centre, place(f, Vertex.Ontology, local.centre))).toBeLessThan(1e-3);
    expect(fit.radius).toBeCloseTo(local.radius, 3);
  });

  it('a handful of knowledge rows does not win over thousands of ontology rows', () => {
    const pos = new Float32Array([...rows(Vertex.Knowledge, blob.slice(0, 3)), ...rows(Vertex.Ontology, blob)]);
    const fit = knowledgeBodyBounds(pos, pos.length / 3)!;
    expect(centreNear(fit.centre, place(f, Vertex.Ontology, local.centre))).toBeLessThan(1e-3);
    expect(focusBodyPoints(pos, pos.length / 3)!.length).toBeLessThanOrEqual(blob.length * 3);
  });

  it('points exclude non-finite rows and the far tail', () => {
    const pos = new Float32Array([...rows(Vertex.Knowledge, blob), NaN, 0, 0, ...place(f, Vertex.Knowledge, [0, 5000, 0])]);
    const pts = focusBodyPoints(pos, pos.length / 3)!;
    expect(Math.max(...pts)).toBeLessThan(1000);
    expect([...pts].every(Number.isFinite)).toBe(true);
  });
});

describe('focusBodyPoints keeps the whole body', () => {
  // A dense core with a long thin spire, like the live layout: 2% of the rows, up to 2.5 core heights up.
  const f = separatedFrame();
  const core: Vec3[] = Array.from({ length: 980 }, (_, i) => [((i * 7) % 100) - 50, ((i * 13) % 100) - 50, ((i * 29) % 100) - 50]);
  const spire: Vec3[] = Array.from({ length: 20 }, (_, i) => [0, 60 + i * 5, 0]);
  const top = (rows: Vec3[]) => {
    const pos = new Float32Array(rows.flatMap((p) => place(f, Vertex.Ontology, p)));
    const pts = focusBodyPoints(pos, rows.length)!;
    return Math.max(...Array.from({ length: pts.length / 3 }, (_, i) => pts[i * 3 + 1]));
  };

  it('a sparse spire is part of the graph, a lone stray far beyond it is not', () => {
    expect(top([...core, ...spire])).toBeCloseTo(155, 3);
    expect(top([...core, ...spire, [0, 900, 0]])).toBeCloseTo(155, 3);
  });
});

describe('neighbourhoodPoints', () => {
  const at = (n: number): Vec3[] => Array.from({ length: n }, (_, i) => [i + 1, 0, 0]);
  it('frames the node first, then every neighbour of a small node', () => {
    expect([...neighbourhoodPoints([0, 0, 0], [[500, 0, 0], [2, 0, 0], [NaN, 0, 0]])]).toEqual([0, 0, 0, 2, 0, 0, 500, 0, 0]);
    expect([...neighbourhoodPoints([1, 2, 3], [])]).toEqual([1, 2, 3]);
  });
  it('leaves out the farthest tenth of a hub', () => {
    const pts = neighbourhoodPoints([0, 0, 0], at(300));
    expect(pts.length / 3).toBe(271);
    expect(Math.max(...pts)).toBe(270);
  });
});

describe('fitPosePoints', () => {
  const view = { width: 1600, height: 1000 };
  const free: Rect = { left: 0, top: 0, right: 1200, bottom: 850 };
  // tall and narrow, like the live layout
  let k = 3;
  const r = () => ((k = (k * 1103515245 + 12345) & 0x7fffffff) / 0x7fffffff) * 2 - 1;
  const tall = new Float32Array(Array.from({ length: 500 }, () => [200 + r() * 90, r() * 300, 100 + r() * 90]).flat());
  const project = (pose: { position: Vec3; target: Vec3 }) => {
    const cam = new THREE.PerspectiveCamera(75, view.width / view.height, 0.1, 1e5);
    cam.position.set(...pose.position);
    cam.lookAt(...pose.target);
    cam.updateMatrixWorld();
    const xs: number[] = [], ys: number[] = [];
    for (let i = 0; i < tall.length; i += 3) {
      const v = new THREE.Vector3(tall[i], tall[i + 1], tall[i + 2]).project(cam);
      xs.push((v.x + 1) * view.width / 2);
      ys.push((1 - v.y) * view.height / 2);
    }
    return { left: Math.min(...xs), right: Math.max(...xs), top: Math.min(...ys), bottom: Math.max(...ys) };
  };

  it('keeps every point inside the free rectangle and fills most of its tight axis', () => {
    const box = project(fitPosePoints(tall, { fovDeg: 75, aspect: 1.6 }, view, free)!);
    expect(box.left).toBeGreaterThanOrEqual(free.left);
    expect(box.right).toBeLessThanOrEqual(free.right);
    expect(box.top).toBeGreaterThanOrEqual(free.top);
    expect(box.bottom).toBeLessThanOrEqual(free.bottom);
    // and leaves the room a label needs above the top node
    expect(box.top).toBeGreaterThanOrEqual(free.top + FIT_LABEL_ROOM.top - 1);
    expect((box.bottom - box.top) / (free.bottom - free.top)).toBeGreaterThan(0.85);
    // perspective: the near side weighs a little more than the far one
    expect(Math.abs((box.left + box.right) / 2 - (free.left + free.right) / 2)).toBeLessThan(40);
  });

  it('draws a tall body larger than the bounding-sphere fit does', () => {
    const sphere = project(fitPose(robustBounds(tall, tall.length / 3, 0, 1)!, { fovDeg: 75, aspect: 1.6 }, view, free));
    const points = project(fitPosePoints(tall, { fovDeg: 75, aspect: 1.6 }, view, free)!);
    expect(points.bottom - points.top).toBeGreaterThan(1.2 * (sphere.bottom - sphere.top));
  });

  it('keeps the view direction it is given, and its distance from a lone point', () => {
    const from: Vec3 = [0.6, 0, -0.8];
    const cam = { fovDeg: 75, aspect: 1.6 };
    const pose = fitPosePoints(tall, cam, view, free, { from })!;
    const d = pose.position.map((v, i) => v - pose.target[i]);
    const l = Math.hypot(...d);
    d.forEach((v, i) => expect(v / l).toBeCloseTo(from[i], 5));
    const box = project(pose);
    expect(box.left).toBeGreaterThanOrEqual(free.left);
    expect(box.right).toBeLessThanOrEqual(free.right);
    const lone = fitPosePoints(new Float32Array([5, 5, 5]), cam, view, free, { from, minClear: 14 })!;
    expect(Math.hypot(...lone.position.map((v, i) => v - lone.target[i]))).toBeCloseTo(14, 4);
    // straight down: a finite pose, not NaN
    expect(fitPosePoints(tall, cam, view, free, { from: [0, 1, 0] })!.position.every(Number.isFinite)).toBe(true);
  });

  it('nothing to frame: null; one point: a finite pose in front of it', () => {
    expect(fitPosePoints(new Float32Array(0), { fovDeg: 75, aspect: 1.6 }, view, free)).toBeNull();
    const pose = fitPosePoints(new Float32Array([1, 2, 3]), { fovDeg: 75, aspect: 1.6 }, view, free)!;
    expect(pose.position.every(Number.isFinite)).toBe(true);
    expect(pose.position[2]).toBeGreaterThan(3);
  });
});
