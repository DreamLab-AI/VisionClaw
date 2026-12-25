import React, { useRef, useState, useEffect, useCallback, useMemo, lazy, Suspense } from 'react';
import { Canvas, useThree } from '@react-three/fiber';
import { OrbitControls, Stats } from '@react-three/drei';
import { StudioEnvironment } from '../../../rendering/StudioEnvironment';
import * as THREE from 'three';
import { createGemRenderer, releaseRenderer } from '../../../rendering/rendererFactory';
import { createLogger } from '../../../utils/loggerConfig';

const logger = createLogger('GraphCanvas');

// GraphManager for rendering the actual graph
import GraphManager from './GraphManager';
import { KeepView } from './KeepView';
// Render-loop diagnostics — DEV-only, lazily loaded so the module (and its
// __perf window side effects) is tree-shaken out of production builds.
// Arm via __perf.on() / ?perf=1 on the Vite dev server.
const PerfProbe = import.meta.env.DEV ? lazy(() => import('./PerfProbe')) : null;
// Post-processing effects - unified gem post-processing (WebGPU + WebGL bloom)
import { GemPostProcessing } from '../../../rendering/GemPostProcessing';
// Bots visualization for agent graph
import { AgentOverlay } from '../../bots/components';
// Agent action connections visualization
// SpacePilot Integration - using simpler version that works with useFrame
import SpacePilotSimpleIntegration from '../../visualisation/components/SpacePilotSimpleIntegration';
// XR Support - causes graph to disappear
// import XRController from '../../xr/components/XRController';
// import XRVisualisationConnector from '../../xr/components/XRVisualisationConnector';

// Scene ambient effects (particles, fog, glow ring)
import WasmSceneEffects from '../../visualisation/components/WasmSceneEffects';
// Embedding cloud layer (live RuVector memory cloud + query trajectory)
import EmbeddingCloudLayer from '../../visualisation/components/EmbeddingCloudLayer';
// (The Memory explorer is not mounted here: it is a tab of the control
// centre's right-hand drawer, RightDrawer.tsx, ADR-2189 §3.)
// Echo Pulse — commit-time expanding ring wash (control-center signature flourish)
import EchoPulseLayer from '../../control-center/echo/EchoPulseLayer';

// Bi-temporal provenance timeline scrubber (ADR-049) — bottom-docked HTML
// overlay, gated on the client-only provenance.enableTimeline flag (default off).
import TimelineScrubber from './TimelineScrubber';
import { OverviewEdgeNotice } from '../../control-center/integrationSlots';

// Gaussian splat scenes (ADR-2170): a scene-level layer plus its info panel.
import { SplatScene, SplatInfoPanel } from '../../splats';

// Store and utils
import { reducedEffects, useEffectsReduction } from '../state/effectsReduction';
import { DEFAULT_LIGHTS } from '../../../api/settings/defaults';
import { useSettingsStore } from '../../../store/settingsStore';
import { graphDataManager, type GraphData } from '../managers/graphDataManager';


// ============================================================================
// Camera aspect sync — keeps the perspective projection square to the canvas
// ============================================================================
//
// On the WebGPU renderer path R3F does not propagate the canvas aspect to the
// camera: its `setSize` leaves `camera.aspect` untouched, and the initial
// measure can be 0×0 because the async `createGemRenderer` init resolves after
// R3F's first layout pass. A stale `aspect` of 0 makes `updateProjectionMatrix`
// set the X scale (`projectionMatrix.elements[0]`) to Infinity, so every
// screen-space X projection becomes NaN — HTML-overlay labels collapse to the
// left edge and the view frustum degenerates (frustum culling lets thousands of
// off-screen labels through). This effect re-derives the aspect whenever the
// measured size changes, which is the WebGL path's behaviour too — harmless
// there since R3F already keeps it in sync.
const CameraAspectSync: React.FC = () => {
  const camera = useThree(s => s.camera);
  const width = useThree(s => s.size.width);
  const height = useThree(s => s.size.height);
  const invalidate = useThree(s => s.invalidate);
  const scene = useThree(s => s.scene);
  const gl = useThree(s => s.gl);
  const controls = useThree(s => s.controls);

  useEffect(() => {
    const w = window as any;
    const handles = { __camera: camera, __scene: scene, __gl: gl, __controls: controls, __invalidate: invalidate };
    Object.assign(w, handles);
    // Left in place they would keep a scene that is gone, and its renderer.
    return () => Object.entries(handles).forEach(([name, held]) => { if (w[name] === held) delete w[name]; });
  }, [camera, scene, gl, controls, invalidate]);

  useEffect(() => {
    // R3F tags cameras it manages with a `manual` flag that THREE's type omits.
    const cam = camera as THREE.PerspectiveCamera & { manual?: boolean };
    if (!cam.isPerspectiveCamera || cam.manual || width <= 0 || height <= 0) return;
    const aspect = width / height;
    if (Math.abs(cam.aspect - aspect) > 1e-6) {
      cam.aspect = aspect;
      cam.updateProjectionMatrix();
      invalidate();
    }
  }, [camera, width, height, invalidate]);

  return null;
};

// ============================================================================
// Event-system connection guard
// ============================================================================
//
// With an async `gl` factory (createGemRenderer resolves the WebGPU renderer
// after R3F's first commit) plus StrictMode's mount→unmount→remount, R3F can
// finish mounting with its pointer-event manager never attached to the canvas
// (`events.connected === false`). Every node interaction — click, drag,
// double-click — then dies silently: DOM events reach the canvas but R3F never
// raycasts them. Re-connect explicitly whenever we detect the disconnected
// state. `connect` tears down any previous target first, so this is idempotent.
const EnsureEventsConnected: React.FC = () => {
  const events = useThree(s => s.events);
  const gl = useThree(s => s.gl);
  useEffect(() => {
    const target = gl?.domElement;
    // `connected` can read false while a previous listener set is STILL
    // attached (R3F re-configures events with fresh handler identities and
    // resets the flag). Connecting again in that state stacks a second
    // listener set — every pointer event then delivers twice (double
    // page-opens on double-click). disconnect() first is not enough: it
    // consults the same stale flag and skips removal. So: only connect when
    // the event system has never attached anything (no prior connect call),
    // tracked via a marker on the canvas element itself.
    const el = target as (Element & { __r3fEventsAttached?: boolean }) | undefined;
    if (el && events.connect && !events.connected && !el.__r3fEventsAttached) {
      el.__r3fEventsAttached = true;
      events.connect(el);
      logger.info('[GraphCanvas] R3F event system was disconnected — connected to canvas');
    } else if (el && events.connected) {
      // R3F connected on its own — record it so we never double-attach.
      el.__r3fEventsAttached = true;
    }
  }, [events, gl]);
  return null;
};

// ============================================================================
// Phase 6 (ADR-04 D5 / T3) — Software-WebGL detection + Environment fallback
// ============================================================================
//
// The environment map (StudioEnvironment, prefiltered by PMREM in the node materials) which
// renders 6 cube faces through the WebGL pipeline. On hardware GL that's
// GPU-side and fast. On software GL (SwiftShader, llvmpipe, etc.) each draw
// is CPU-rasterised, holding the JS thread for 2–4s on mount and producing
// the headless-mode freeze.
//
// Detection uses WEBGL_debug_renderer_info / UNMASKED_RENDERER_WEBGL. If the
// extension is absent (some browsers / privacy modes block it), we default
// to the hardware path — failing graceful.
//
// Policy (settings.rendering.softwareFallback):
//   - 'auto'       (default) — detect renderer; use fallback only on software
//   - 'force-on'   — always use fallback (no environment map)
//   - 'force-off'  — always build the environment map, ignore detection
// ============================================================================

const SOFTWARE_RENDERER_PATTERNS = [
  'swiftshader',
  'llvmpipe',
  'software',
  'microsoft basic render driver',
];

function detectSoftwareRenderer(ctx: WebGL2RenderingContext): { isSoftware: boolean; rendererString: string | null } {
  try {
    const ext = ctx.getExtension('WEBGL_debug_renderer_info');
    if (!ext) {
      // Extension blocked / unavailable — default to hardware
      return { isSoftware: false, rendererString: null };
    }
    const renderer = ctx.getParameter(ext.UNMASKED_RENDERER_WEBGL) as string;
    if (typeof renderer !== 'string') return { isSoftware: false, rendererString: null };
    const lower = renderer.toLowerCase();
    const isSoftware = SOFTWARE_RENDERER_PATTERNS.some(p => lower.includes(p));
    return { isSoftware, rendererString: renderer };
  } catch {
    return { isSoftware: false, rendererString: null };
  }
}

const RELEASE_DELAY_MS = 600;

// Main GraphCanvas component
const GraphCanvas: React.FC = () => {

    const containerRef = useRef<HTMLDivElement>(null);
    const orbitControlsRef = useRef<any>(null);
    // Phase 6 (ADR-04 D5): software-renderer detection result.
    // null = not yet detected; true = software; false = hardware/unknown.
    const [isSoftwareRenderer, setIsSoftwareRenderer] = useState<boolean | null>(null);
    const softwareDetectedLoggedRef = useRef<boolean>(false);
    const softwareFallbackPolicy = useSettingsStore(
      s => s.settings?.visualisation?.rendering?.softwareFallback as ('auto' | 'force-on' | 'force-off' | undefined)
    ) ?? 'auto';
    // Narrow selectors — prevent full Canvas tree re-render on unrelated settings changes.
    // Each selector returns a primitive or stable nested ref so Zustand's Object.is comparison
    // only triggers re-renders when that specific value actually changes.
    const showStats = useSettingsStore(s => s.settings?.system?.debug?.enablePerformanceDebug ?? false);
    const enableGlow = useSettingsStore(s => s.settings?.visualisation?.glow?.enabled !== false);
    const ambientLightIntensity = useSettingsStore(s => s.settings?.visualisation?.rendering?.ambientLightIntensity ?? DEFAULT_LIGHTS.ambientLightIntensity);
    const directionalLightIntensity = useSettingsStore(s => s.settings?.visualisation?.rendering?.directionalLightIntensity ?? DEFAULT_LIGHTS.directionalLightIntensity);
    const storedEffects = useSettingsStore(s => s.settings?.visualisation?.sceneEffects);
    const effectsReduction = useEffectsReduction();
    const sceneEffects = useMemo(() => reducedEffects(storedEffects, effectsReduction), [storedEffects, effectsReduction]);
    const embeddingCloudEnabled = useSettingsStore(s => s.settings?.visualisation?.embeddingCloud?.enabled ?? false);
    const enableTimeline = useSettingsStore(s => s.settings?.provenance?.enableTimeline ?? false);
    
    // Lightweight subscription: only track counts to avoid storing full graph data in two places
    const [nodeCount, setNodeCount] = useState(0);
    const [edgeCount, setEdgeCount] = useState(0);
    const [canvasReady, setCanvasReady] = useState(false);

    useEffect(() => {
        const canvas = containerRef.current?.querySelector('canvas');
        // After React Three Fiber's own clean-up, which it puts off by 500 ms and which still uses the renderer.
        return () => { if (canvas) setTimeout(() => void releaseRenderer(canvas), RELEASE_DELAY_MS); };
    }, []);

    useEffect(() => {
        let mounted = true;

        const handleGraphData = (data: GraphData) => {
            if (mounted) {
                setNodeCount(data.nodes.length);
                setEdgeCount(data.edges.length);
            }
        };

        const unsubscribe = graphDataManager.onGraphDataChange(handleGraphData);

        graphDataManager.getGraphData().then((data) => {
            if (mounted) {
                setNodeCount(data.nodes.length);
                setEdgeCount(data.edges.length);
            }
        }).catch((error) => {
            logger.error('Failed to load initial graph data:', error);
        });

        return () => {
            mounted = false;
            unsubscribe();
        };
    }, []);

    return (
        <div
            ref={containerRef}
            style={{
                position: 'fixed',
                top: 0,
                left: 0,
                width: '100vw',
                height: '100vh',
                backgroundColor: '#000033',
                zIndex: 0
            }}
        >
            <span className="sr-only">3D graph with {nodeCount} nodes and {edgeCount} edges</span>
            {}
            {showStats && (
                <div style={{
                    position: 'absolute',
                    top: '10px',
                    left: '10px',
                    color: 'white',
                    backgroundColor: 'rgba(0, 0, 0, 0.6)',
                    padding: '5px 10px',
                    zIndex: 1000,
                    fontSize: '12px'
                }}>
                    Nodes: {nodeCount} | Edges: {edgeCount} | Ready: {canvasReady ? 'Yes' : 'No'}
                </div>
            )}

            {/* role="img" hides everything inside it from assistive technology, so it
                wraps the canvas alone: the notices, timeline and splat controls below
                stay reachable. */}
            <div role="img" aria-label="Interactive 3D graph visualization" style={{ width: '100%', height: '100%' }}>
            <Canvas
                gl={createGemRenderer}
                // R3F's default (shadows = false) still sets PCFSoftShadowMap,
                // which WebGPURenderer has removed and warns about every frame.
                shadows={{ enabled: false, type: THREE.PCFShadowMap }}
                dpr={[1, 2]}
                camera={{
                    fov: 75,
                    near: 0.1,
                    far: 5000,
                    position: [80, 60, 80]
                }}
                onCreated={({ gl, camera, scene, invalidate }) => {
                    gl.setClearColor(0x000033, 1);

                    // Phase 6 (ADR-04 D5): one-shot software-renderer detection,
                    // on WebGPURenderer's WebGL2 backend (the WebGPU backend has
                    // no GL context to ask).
                    const glContext = (gl as unknown as { backend?: { isWebGLBackend?: boolean; gl?: WebGL2RenderingContext } }).backend;
                    if (glContext?.isWebGLBackend && glContext.gl) {
                        const { isSoftware, rendererString } = detectSoftwareRenderer(glContext.gl);
                        setIsSoftwareRenderer(isSoftware);
                        if (!softwareDetectedLoggedRef.current) {
                            softwareDetectedLoggedRef.current = true;
                            const fallbackDecision = softwareFallbackPolicy === 'force-off'
                                ? 'forced-environment'
                                : (softwareFallbackPolicy === 'force-on' || isSoftware)
                                    ? 'software-fallback'
                                    : 'environment';
                            logger.info(
                                `[GraphCanvas] WebGL renderer: ${rendererString === null ? 'unknown (extension blocked)' : `"${rendererString}"`} ` +
                                `→ software detected: ${isSoftware}, policy: ${softwareFallbackPolicy}, decision: ${fallbackDecision}`
                            );
                        }
                    }

                    setCanvasReady(true);
                    invalidate();
                }}
            >
                {/* Keep the camera projection square to the canvas — critical on
                    the WebGPU path where R3F leaves camera.aspect at 0. */}
                <CameraAspectSync />

                {/* Camera kept across a rebuild after a lost graphics device. */}
                <KeepView />

                {/* Re-attach R3F pointer events if the async-renderer +
                    StrictMode mount left them disconnected (see component). */}
                <EnsureEventsConnected />

                {/* DEV-only render-loop diagnostics (no-op until __perf.on()).
                    Tree-shaken to zero in production builds. */}
                {import.meta.env.DEV && PerfProbe && (
                    <Suspense fallback={null}>
                        <PerfProbe />
                    </Suspense>
                )}

                {/* Lighting tuned for gem refraction -- driven by settings */}
                <ambientLight intensity={ambientLightIntensity} />
                <directionalLight position={[10, 10, 10]} intensity={directionalLightIntensity} />
                <directionalLight position={[-5, -5, -10]} intensity={0.2} />

                {/* Environment map for PBR glass material reflections
                    (rendering/StudioEnvironment: a generated Lightformer studio,
                    no CDN-hosted HDR, so Docker/LAN/offline work).

                    Phase 6 (ADR-04 D5): on software-rendered WebGL contexts the
                    PMREM generation freezes the JS thread for 2-4s. Detection
                    happens in `onCreated`; below we skip the environment map on
                    software, or honour the explicit policy override. The result
                    is graceful: hardware retains the full PBR look; software
                    gets a flat-but-fast scene. */}
                {(softwareFallbackPolicy === 'force-off' ||
                  (softwareFallbackPolicy === 'auto' && isSoftwareRenderer !== true)) && (
                  <StudioEnvironment resolution={256} />
                )}

                {/* Scene ambient effects (WASM particles, wisps, atmosphere) */}
                <WasmSceneEffects
                    enabled={sceneEffects?.enabled !== false}
                    particleCount={sceneEffects?.particleCount ?? 256}
                    intensity={sceneEffects?.particleOpacity ?? 0.6}
                    particleDrift={sceneEffects?.particleDrift ?? 0.5}
                    particleColor={sceneEffects?.particleColor}
                    wispsEnabled={sceneEffects?.wispsEnabled !== false}
                    wispCount={sceneEffects?.wispCount ?? 48}
                    wispDriftSpeed={sceneEffects?.wispDriftSpeed ?? 1.0}
                    wispColor={sceneEffects?.wispColor}
                    wispOpacity={sceneEffects?.wispOpacity ?? 0.4}
                    fogOpacity={sceneEffects?.fogOpacity ?? 0.05}
                    atmosphereEnabled={sceneEffects?.fogEnabled !== false}
                    atmosphereResolution={sceneEffects?.atmosphereResolution ?? 128}
                />

                {/* Echo Pulse — expanding ring wash on setting commit; self-gates on the
                    control-center feature flag + prefers-reduced-motion, zero cost when idle */}
                <EchoPulseLayer />

                {/* Splat scene — scene-level, world-locked, outside the graph root; empty until an asset is opened */}
                <SplatScene />

                {/* Embedding cloud — live memory sample behind graph nodes; draws query routes */}
                <EmbeddingCloudLayer enabled={embeddingCloudEnabled} />

                {/* onDragStateChange restores the node-drag ↔ camera arbitration
                    lost when GraphViewport was retired: while a node is being
                    dragged, OrbitControls must be disabled or every drag also
                    orbits the camera and the node never tracks the pointer.
                    Imperative ref toggle — no Canvas re-render per drag. */}
                {canvasReady && nodeCount > 0 && (
                    <GraphManager onDragStateChange={(isDragging) => {
                        if (orbitControlsRef.current) orbitControlsRef.current.enabled = !isDragging;
                    }} />
                )}
                
                {}
                
                {}
                <AgentOverlay />

                {/* Agent action beams are rendered by TransientBeamsLayer (mounted
                    inside GraphManager) — the sole action renderer since 2026-07-15. */}
                {}
                <OrbitControls
                    ref={(c: any) => { orbitControlsRef.current = c; (window as any).__orbit = c; }}
                    makeDefault
                    enablePan={true}
                    enableZoom={true}
                    enableRotate={true}
                    zoomSpeed={0.8}
                    panSpeed={0.8}
                    rotateSpeed={0.8}
                />
                {}
                <SpacePilotSimpleIntegration orbitControlsRef={orbitControlsRef} />

                {}
                {}
                {}
                
                {}
                <GemPostProcessing enabled={enableGlow} />
                
                {}
                {showStats && <Stats />}
            </Canvas>
            </div>

            {/* ADR-2189 §4: Fit lives in the dock and the layout mode in the Status
                flyout; the canvas no longer floats either over the chrome. */}

            {/* ADR-2181: edge and node-buffer truncation notice (render lane), outside
                the Canvas at the top centre: the warnings region (ADR-2189 §4), clear of
                the dock, the timeline and the corner chips. */}
            <OverviewEdgeNotice
              style={{
                left: '50%',
                transform: 'translateX(-50%)',
                top: 'var(--cc-edge, 1rem)',
                bottom: 'auto',
                zIndex: 40,
                whiteSpace: 'nowrap',
              }}
            />

            {/* Bi-temporal provenance timeline (ADR-049) — bottom-docked overlay,
                mounted only when the client-only provenance.enableTimeline flag is on. */}
            {enableTimeline && <TimelineScrubber />}

            {/* Splat scene attribution, licence and enter/leave/close */}
            <SplatInfoPanel />

            {/* The Memory explorer is a tab of the control centre's right-hand
                drawer (ADR-2189 §3), shown while the embedding cloud is on. */}
        </div>
    );
};

export default GraphCanvas;