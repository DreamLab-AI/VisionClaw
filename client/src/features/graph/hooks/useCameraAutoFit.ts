import { DEFAULT_RADIUS_IN_GRAPHS } from '../../visualisation/memoryCloud/cloudFrame';
import { heldCamera } from '../state/heldView';
import { LAYOUT_PLACED_EVENT } from '../managers/dataManager/layoutFollow';
import { useRef, useEffect, useCallback } from 'react';
import { useThree } from '@react-three/fiber';
import * as THREE from 'three';
import { createLogger } from '../../../utils/loggerConfig';
import { robustBounds } from '../../../utils/robustBounds';
import { useSettingsStore } from '../../../store/settingsStore';
import { useMemoryCloudStore } from '../../visualisation/memoryCloud/memoryCloudInstance';
import {
  sceneFitBounds,
  createSettleTrigger,
  cloudFitKey,
  CLOUD_SETTLE_MS,
  unoccludedRect,
  fitPose,
  fitPosePoints,
  focusBodyPoints,
  fitIncludesCloud,
  normaliseFitTarget,
  type CloudFitInput,
  matchPoints,
  type FitRequestTarget,
  type FitTarget,
  type FitPose,
} from '../utils/sceneFitBounds';
import { occluderKey, occluderRects } from '../utils/sceneOccluders';
import { exploreStore } from '../explore/exploreStore';

const logger = createLogger('CameraAutoFit');

/**
 * Custom event name dispatched/listened for camera fit-to-view requests.
 * UI components outside the R3F Canvas (e.g. "Reset View" button) dispatch
 * this event; the hook inside the Canvas listens and performs the fit.
 */
export const CAMERA_FIT_EVENT = 'visionclaw:camera-fit';

/** `detail` of a CAMERA_FIT_EVENT. No detail (or no target) = the stored `graphView.fitTarget`. */
export interface CameraFitRequest {
  target?: FitRequestTarget;
}

const requested = (target: unknown): FitRequestTarget => (target === 'matches' ? target : normaliseFitTarget(target));

/**
 * Ask the desktop camera to refit (ADR-2180), from anywhere: a dock Fit button,
 * a keyboard shortcut, a menu. `target` is a one-shot override of the stored
 * `visualisation.graphView.fitTarget`; it does not change the setting (the
 * menus own persisting a chosen scope). Safe outside the Canvas and in SSR.
 */
export function requestFit(target?: FitRequestTarget): void {
  if (typeof window === 'undefined') return;
  const detail: CameraFitRequest = target ? { target: requested(target) } : {};
  window.dispatchEvent(new CustomEvent<CameraFitRequest>(CAMERA_FIT_EVENT, { detail }));
}

/** The stored fit scope (ADR-2180 D2), defaulting to the knowledge body. */
export function storedFitTarget(): FitTarget {
  return normaliseFitTarget(useSettingsStore.getState().get<string>('visualisation.graphView.fitTarget'));
}

type Controls = { target: THREE.Vector3; update: () => void } | null;

/**
 * The pose that frames `target` (from `sceneFitBounds`: the focus body, both
 * graphs, or the graphs and the memory cloud) inside the part of the canvas
 * that no overlay covers (`unoccludedRect`), and how far the scene reaches.
 */
function fitFor(
  target: FitRequestTarget, positions: Float32Array, count: number, camera: THREE.PerspectiveCamera, canvas: HTMLElement,
): { pose: FitPose; reach: number } | null {
  const view = { width: canvas.clientWidth || 1, height: canvas.clientHeight || 1 };
  const free = unoccludedRect(view, occluderRects(canvas));
  const lens = { fovDeg: camera.fov, aspect: camera.aspect > 0 ? camera.aspect : view.width / view.height };
  const points = target === 'knowledge' ? focusBodyPoints(positions, count)
    : target === 'matches' ? matchPoints(positions, count, exploreStore.litRows()) : null;
  const outline = points && fitPosePoints(points, lens, view, free);
  if (points && outline) {
    const [x, y, z] = outline.position;
    let far = 0;
    for (let i = 0; i < points.length; i += 3) far = Math.max(far, (points[i] - x) ** 2 + (points[i + 1] - y) ** 2 + (points[i + 2] - z) ** 2);
    return { pose: outline, reach: 2 * Math.sqrt(far) };
  }
  if (target === 'matches') return null;
  const bounds = sceneFitBounds(positions, count, fitIncludesCloud(target) ? cloudFitInput() : null, target);
  if (!bounds) return null;
  const pose = fitPose(bounds, lens, view, free);
  const c = bounds.centre, p = pose.position;
  return { pose, reach: Math.hypot(p[0] - c[0], p[1] - c[1], p[2] - c[2]) + 2 * bounds.radius };
}

/** A few dozen rows as one value: unchanged means the graph has neither moved nor grown. */
function graphMark(positions: Float32Array | null, count: number): number {
  let sum = count;
  const step = Math.max(1, Math.floor(count / 64)) * 3;
  if (positions) for (let i = 0; i < count * 3 && i + 2 < positions.length; i += step) sum += positions[i] + 2 * positions[i + 1] + 3 * positions[i + 2];
  return sum;
}

/** Put the camera at the fitted pose. The far plane grows when the scene would cross it. */
function applyFit(camera: THREE.PerspectiveCamera, controls: Controls, { pose, reach }: { pose: FitPose; reach: number }): void {
  const target = new THREE.Vector3(...pose.target);
  camera.position.set(...pose.position);
  camera.lookAt(target);
  if (camera.far < reach) camera.far = reach;
  camera.updateProjectionMatrix();
  if (controls) {
    controls.target.copy(target);
    controls.update();
  }
}

/** How long after a fit an untouched camera keeps following the panels and the growing graph. */
const REFIT_WINDOW_MS = 20_000;
const REFIT_POLL_MS = 250;
/** Quiet time after the overlays change before reframing (a panel may still be growing). */
const PANEL_SETTLE_MS = 600;
/** How often the graph itself is measured again: a pass over its rows, so not on every poll. */
const REFIT_MEASURE_MS = 1000;
/** Smallest change of the fitted pose, as a share of its distance, worth moving the camera for. */
const REFIT_MIN_SHIFT = 0.05;

/** The memory cloud's fit input when it is on and loaded, else null. */
export function cloudFitInput(): CloudFitInput | null {
  const settings = useSettingsStore.getState();
  if (!settings.get<boolean>('visualisation.embeddingCloud.enabled')) return null;
  const snapshot = useMemoryCloudStore.getState().snapshot;
  if (!snapshot) return null;
  const bounds = robustBounds(snapshot.positions, snapshot.count);
  if (!bounds) return null;
  return { bounds, radiusInGraphs: settings.get<number>('visualisation.embeddingCloud.radiusInGraphs') ?? DEFAULT_RADIUS_IN_GRAPHS };
}

/**
 * Hook that auto-fits the camera to the scope `graphView.fitTarget` names
 * (ADR-2180; default: the knowledge body):
 * - Once on the first batch of non-zero position data (initial load)
 * - On explicit request via the CAMERA_FIT_EVENT custom event (`requestFit`),
 *   optionally with a one-shot target override
 * - Once when the stored fit scope changes
 * - Under the 'scene' scope only: once the memory cloud's framing input
 *   settles (it turns on, a snapshot loads, radiusInGraphs changes). Under the
 *   other scopes toggling the cloud leaves the camera alone (ADR-2180 D3).
 *
 * Returns `tickFit`, called once per frame from GraphManager's useFrame, and
 * `holdCamera`, which ends the follow-up of the last fit (another flight starts).
 */
export function useCameraAutoFit(
  nodePositionsRef: React.RefObject<Float32Array | null>,
  nodeCount: number,
): { tickFit: () => void; holdCamera: () => void } {
  const { camera, controls, gl } = useThree();
  // A canvas rebuilt with a held camera (heldView.ts) is already framed.
  const hasAutoFittedRef = useRef(heldCamera() !== null);
  const pendingFitRef = useRef(false);
  // One-shot target from a CAMERA_FIT_EVENT detail; null = the stored scope.
  const pendingTargetRef = useRef<FitRequestTarget | null>(null);
  const fitTarget = normaliseFitTarget(useSettingsStore((s) => s.get<string>('visualisation.graphView.fitTarget')));
  const fitTargetRef = useRef<FitTarget>(fitTarget);
  fitTargetRef.current = fitTarget;
  const prevFitTargetRef = useRef<FitTarget>(fitTarget);
  const cloudEnabled = useSettingsStore((s) => s.get<boolean>('visualisation.embeddingCloud.enabled')) === true;
  const radiusInGraphs = useSettingsStore((s) => s.get<number>('visualisation.embeddingCloud.radiusInGraphs')) ?? DEFAULT_RADIUS_IN_GRAPHS;
  const snapshotId = useMemoryCloudStore((s) => s.snapshot?.snapshotId);
  const cloudKeyRef = useRef('');
  cloudKeyRef.current = cloudFitKey(cloudEnabled, snapshotId, radiusInGraphs);
  const settleRef = useRef(createSettleTrigger(CLOUD_SETTLE_MS));

  // The first fit runs before the drawer and legend are on screen, and often
  // before the layout has spread out. For a while after a fit the camera follows
  // both, until the user touches the canvas or anything else moves the camera.
  const watchRef = useRef<(() => void) | null>(null);
  const holdCamera = useCallback(() => { watchRef.current?.(); }, []);
  useEffect(() => holdCamera, [holdCamera]);
  const nodeCountRef = useRef(nodeCount);
  nodeCountRef.current = nodeCount;
  // Where the last fit left the camera, while the user has not pressed or scrolled since.
  const fittedRef = useRef<{ target: FitRequestTarget; at: THREE.Vector3; facing: THREE.Quaternion; lit: number } | null>(null);
  const untouched = useCallback(() => {
    const fitted = fittedRef.current;
    // Other matches are another question: the camera waits until Fit is pressed again.
    if (fitted?.target === 'matches' && fitted.lit !== exploreStore.litVersion) return false;
    return fitted !== null && camera.position.distanceTo(fitted.at) < 0.5
      && camera.quaternion.angleTo(fitted.facing) < 0.005;
  }, [camera]);
  useEffect(() => {
    const canvas = gl.domElement;
    const touch = () => { fittedRef.current = null; };
    canvas.addEventListener('pointerdown', touch);
    canvas.addEventListener('wheel', touch, { passive: true });
    return () => {
      canvas.removeEventListener('pointerdown', touch);
      canvas.removeEventListener('wheel', touch);
    };
  }, [gl]);

  const performFit = useCallback((target: FitRequestTarget) => {
    holdCamera();
    if (!(camera instanceof THREE.PerspectiveCamera)) return;
    const canvas = gl.domElement;
    const compute = () => {
      const positions = nodePositionsRef.current;
      const count = positions ? Math.min(nodeCountRef.current, Math.floor(positions.length / 3)) : 0;
      return positions && count > 0 ? fitFor(target, positions, count, camera, canvas) : null;
    };
    const at = new THREE.Vector3();
    const facing = new THREE.Quaternion();
    const fitted = { target, at, facing, lit: exploreStore.litVersion };
    const apply = (fit: { pose: FitPose; reach: number }) => {
      applyFit(camera, controls as Controls, fit);
      at.copy(camera.position);
      facing.copy(camera.quaternion);
      fittedRef.current = fitted;
      logger.info(`Camera auto-fit (${target}): distance=${camera.position.distanceTo(new THREE.Vector3(...fit.pose.target)).toFixed(1)}, nodes=${nodeCountRef.current}`);
    };
    const first = compute();
    if (!first) return;
    apply(first);

    const until = performance.now() + REFIT_WINDOW_MS;
    let measureAt = performance.now() + REFIT_MEASURE_MS;
    let mark = graphMark(nodePositionsRef.current, nodeCountRef.current);
    const overlays = createSettleTrigger(PANEL_SETTLE_MS);
    overlays.update(occluderKey(canvas), performance.now());
    const timer = setInterval(() => {
      const now = performance.now();
      if (!untouched() || now > until) return stop();
      const panels = overlays.update(occluderKey(canvas), now);
      if (!panels && now < measureAt) return;
      measureAt = now + REFIT_MEASURE_MS;
      const markNow = graphMark(nodePositionsRef.current, nodeCountRef.current);
      if (!panels && markNow === mark) return;
      mark = markNow;
      const next = compute();
      if (!next) return;
      const p = next.pose.position, t = next.pose.target;
      const shift = Math.hypot(p[0] - at.x, p[1] - at.y, p[2] - at.z);
      if (panels || shift > REFIT_MIN_SHIFT * Math.hypot(p[0] - t[0], p[1] - t[1], p[2] - t[2])) apply(next);
    }, REFIT_POLL_MS);
    // Pressing a node or holding the mouse still moves no camera, but the user is at work.
    const stop = () => {
      clearInterval(timer);
      canvas.removeEventListener('pointerdown', stop);
      canvas.removeEventListener('wheel', stop);
      if (watchRef.current === stop) watchRef.current = null;
    };
    canvas.addEventListener('pointerdown', stop);
    canvas.addEventListener('wheel', stop, { passive: true });
    watchRef.current = stop;
  }, [camera, controls, gl, nodePositionsRef, holdCamera, untouched]);

  // Listen for explicit fit requests from outside the Canvas
  useEffect(() => {
    const handler = (e: Event) => {
      // Reset the auto-fit flag so the next position update triggers a fit,
      // or fit immediately if positions are already available
      const detail = (e as CustomEvent<CameraFitRequest | undefined>).detail;
      pendingTargetRef.current = detail?.target ? requested(detail.target) : null;
      hasAutoFittedRef.current = false;
      pendingFitRef.current = true;
    };

    window.addEventListener(CAMERA_FIT_EVENT, handler);
    return () => window.removeEventListener(CAMERA_FIT_EVENT, handler);
  }, []);

  // ADR-2251: nodes placed from a later snapshot can outgrow the frame after the follow-up of
  // the first fit has ended. A camera still where that fit left it follows them.
  useEffect(() => {
    const handler = () => {
      if (!untouched()) return;
      pendingTargetRef.current = fittedRef.current!.target;
      pendingFitRef.current = true;
    };
    window.addEventListener(LAYOUT_PLACED_EVENT, handler);
    return () => window.removeEventListener(LAYOUT_PLACED_EVENT, handler);
  }, [untouched]);

  // Called from useFrame in GraphManager — checks if a fit is needed
  const tickFit = useCallback(() => {
    // The settle trigger always sees the key (so its baseline stays current),
    // but only the whole-scene scope refits on it (ADR-2180 D3).
    const settled = settleRef.current.update(cloudKeyRef.current, performance.now());
    if (settled && fitIncludesCloud(fitTargetRef.current)) pendingFitRef.current = true;

    // The user picked another scope: frame it once.
    if (prevFitTargetRef.current !== fitTargetRef.current) {
      prevFitTargetRef.current = fitTargetRef.current;
      pendingFitRef.current = true;
    }

    // Auto-fit on first real position data
    if (!hasAutoFittedRef.current && nodePositionsRef.current && nodeCount > 0) {
      hasAutoFittedRef.current = true;
      pendingFitRef.current = false;
      const target = pendingTargetRef.current ?? fitTargetRef.current;
      pendingTargetRef.current = null;
      performFit(target);
      return;
    }

    // Explicit fit request (from event or button)
    if (pendingFitRef.current && nodePositionsRef.current && nodeCount > 0) {
      pendingFitRef.current = false;
      hasAutoFittedRef.current = true;
      const target = pendingTargetRef.current ?? fitTargetRef.current;
      pendingTargetRef.current = null;
      performFit(target);
    }
  }, [performFit, nodePositionsRef, nodeCount]);

  return { tickFit, holdCamera };
}
