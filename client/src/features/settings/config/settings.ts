// Type definitions for settings

export type SettingsPath = string | '';

// Node settings
export interface NodeSettings {
  baseColor: string;
  // ADR-031 D6: analytic colour modes (community/cluster/centrality/sssp) join
  // the semantic schemes. An analytic mode falls through to 'type' colouring for
  // nodes the server left without that signal, so no node goes dark.
  colorScheme?: 'type' | 'domain' | 'base' | 'community' | 'cluster' | 'centrality' | 'sssp' | 'cycles';
  metalness: number;
  opacity: number;
  roughness: number;
  /** World size of ontology and agent nodes in the smaller sets. */
  nodeSize: number;
  /** World size of the smallest ontology or agent node when they are the largest set. */
  largestSetSize?: number;
  quality: 'low' | 'medium' | 'high';
  enableInstancing: boolean;
  enableMetadataVisualisation: boolean;
  enableImportance?: boolean;
  nodeTypeVisibility?: {
    knowledge: boolean;
    ontology: boolean;
    agent: boolean;
  };
}

// Edge settings
export interface EdgeSettings {
  arrowSize: number;
  baseWidth: number;
  enableArrows: boolean;
  opacity: number;
  widthRange: [number, number];
  quality: 'low' | 'medium' | 'high';
  enableFlowEffect: boolean;
  flowSpeed: number;
  flowIntensity: number;
  glowStrength: number;
  distanceIntensity: number;
  useGradient: boolean;
  gradientColors: [string, string];
}

// Physics settings - using camelCase for client.
// These parameters are sent to the SERVER (Rust/CUDA GPU) as the single source
// of truth for layout computation. The client does NOT run force simulation;
// it only performs optimistic interpolation toward server-computed positions.
export interface PhysicsSettings {
  enabled: boolean;
  autoBalance: boolean;

  // --- Server-routed force parameters (PUT /api/settings/physics) ---
  springK: number;
  springKKnowledge: number;
  springKOntology: number;
  springKAgent: number;
  streamChunkNodes: number;
  streamMoveThreshold: number;
  streamAckTimeoutMs: number;
  repelK: number;
  attractionK: number;
  gravity: number;

  dt: number;
  maxVelocity: number;
  damping: number;
  temperature: number;

  enableBounds: boolean;
  boundsSize: number;
  boundaryDamping: number;
  separationRadius: number;
  collisionRadius?: number;

  restLength: number;
  repulsionCutoff: number;
  repulsionSofteningEpsilon: number;
  centerGravityK: number;
  gridCellSize: number;
  featureFlags: number;

  stressWeight: number;
  stressAlpha: number;
  boundaryLimit: number;
  clusterStrength: number;
  computeMode: number;
  minDistance: number;
  maxRepulsionDist: number;
  boundaryMargin: number;
  boundaryForceStrength: number;

  iterations: number;
  massScale: number;
  updateThreshold: number;

  boundaryExtremeMultiplier: number;
  boundaryExtremeForceMultiplier: number;
  boundaryVelocityDamping: number;
  maxForce: number;
  seed: number;
  iteration: number;

  warmupIterations: number;
  warmupCurve?: string;
  zeroVelocityIterations?: number;
  coolingRate: number;

  clusteringAlgorithm?: string;
  clusterCount?: number;
  clusteringResolution?: number;
  clusteringIterations?: number;

  // SSSP (Single Source Shortest Path) integration
  useSsspDistances?: boolean;
  ssspAlpha?: number;

  /** Stored layout mode, the server's `LayoutMode` serde name (ADR-2140). */
  layoutMode?: 'forceDirected' | 'hierarchical' | 'radial' | 'spectral' | 'temporal' | 'clustered' | 'dagLeftRight' | 'typeClustering';

  // ForceAtlas2 integration parameters (transparent, no hidden multipliers)
  globalSpeed?: number;
  scalingRatio?: number;
  linLogMode?: boolean;
  adaptiveSpeed?: boolean;

  // Continuous single-axis Z scale for disk-style layouts. Default 1.0 = fully 3D;
  // lower values compress toward the z=0 plane. Backend clamps to 0.05–1.0.
  axisCompressionZ?: number;
  // Arrange knowledge + ontology populations as two facing discs (default false).
  enableDualDiscLayout?: boolean;
  // DAG radial rank-bias force strength — concentric hierarchy shells (default 0).
  dagBiasK?: number;
  // Radial distance between successive DAG hierarchy levels/shells (default 60).
  dagLevelDistance?: number;
}

// Client-side interpolation/tweening settings.
// These control how the client smoothly animates toward server-computed positions.
// They are NOT sent to the server — they are purely local visual smoothing.
export interface ClientTweeningSettings {
  /** Whether optimistic tweening is enabled (disable for instant snap) */
  enabled: boolean;
  /** Interpolation base factor: 1 - Math.pow(base, deltaTime). Lower = smoother. Default 0.001 */
  responseMs: number;
  /** Distance below which positions snap instantly (no tweening). Default 5.0 */
  snapThreshold: number;
  /** Maximum allowed divergence from server before forcing snap. Default 50.0 */
  maxDivergence: number;
}

// Renderer capability report — populated at runtime by rendererFactory.
// Exposed in settings panel so users can see what rendering features are active.
export interface RendererCapabilities {
  /** 'webgpu' | 'webgl' */
  backend: 'webgpu' | 'webgl';
  /** True if TSL (Three Shading Language) node materials are active */
  tslMaterialsActive: boolean;
  /** True if node-based RenderPipeline bloom is active (vs EffectComposer) */
  nodeBasedBloom: boolean;
  /** GPU adapter name (e.g. 'NVIDIA RTX 4090') */
  gpuAdapterName: string;
  /** Maximum texture size */
  maxTextureSize: number;
  /** Device pixel ratio (capped at 2) */
  pixelRatio: number;
}

// Rendering settings
export interface RenderingSettings {
  ambientLightIntensity: number;
  backgroundColor: string;
  directionalLightIntensity: number;
  enableAmbientOcclusion: boolean;
  enableAntialiasing: boolean;
  enableShadows: boolean;
  environmentIntensity: number;
  shadowMapSize: string;
  shadowBias: number;
  context: 'desktop' | 'ar';
  /**
   * Phase 6 (ADR-04 D1): hard ceiling on dynamically-grown edge instance
   * capacity in GlassEdges. A capacity ceiling, not a per-frame draw commitment.
   * Default 65_536 (raised from 32_768 — at 25k-node scale the old default hid
   * ~83% of edges). Edges beyond the ceiling are skipped, never silently: a
   * single structured info line when this setting is configured, or a warning
   * when GlassEdges is on its hardcoded default fallback.
   */
  maxEdgesCeiling?: number;
  /**
   * Phase 6 (ADR-04 D5): behaviour when the WebGL context is detected as
   * software-rendered (SwiftShader / llvmpipe / Microsoft Basic).
   * - 'auto'       -> default: detect and use static-cube fallback
   * - 'force-on'   -> always use the software fallback (no env map)
   * - 'force-off'  -> always render <Environment> regardless of detection
   */
  softwareFallback?: 'auto' | 'force-on' | 'force-off';
  /**
   * Phase 6 (ADR-04 D6 / bug-flag): cadence (in frames) between full
   * InstancedLabels layout rebuilds. Position patching still runs every
   * still frame; only the glyph re-layout pass is throttled. Default 3.
   */
  labelLayoutEvery?: number;
  /**
   * Per-agent-type palette (camelCase wire), sourced on the server from
   * DevConfig.rendering.agent_colors (src/config/dev_config.rs). The Rust DTO
   * that typed it lived in the unmounted settings_handler module, deleted
   * 2026-11-21; no served settings route sends this field. Consumed by BotsShared
   * getVisionClawColors(); absent unless the server provides it.
   */
  agentColors?: AgentColorsSettings;
}

export interface AgentColorsSettings {
  coordinator?: string;
  coder?: string;
  architect?: string;
  analyst?: string;
  tester?: string;
  researcher?: string;
  reviewer?: string;
  optimizer?: string;
  documenter?: string;
  queen?: string;
  default?: string;
}

// Animation settings
export interface AnimationSettings {
  enableMotionBlur: boolean;
  enableNodeAnimations: boolean;
  motionBlurStrength: number;
  selectionWaveEnabled: boolean;
  pulseEnabled: boolean;
  pulseSpeed: number;
  pulseStrength: number;
  /** Selected node's wave, radians per second. */
  waveRate: number;
}

// Label settings
export interface LabelSettings {
  enableLabels: boolean;
  textColor: string;
  textResolution: number;
  textPadding: number;
  billboardMode: 'camera' | 'vertical';
  showMetadata?: boolean;
  /** Wrap width of a label, in ems. */
  maxWidthEm?: number;
}


// Glow settings - Unified visual effects with diffuse atmospheric rendering
// This is the server-preferred interface, but client supports both
export interface GlowSettings {
  
  enabled: boolean;
  intensity: number;
  radius: number;
  threshold: number;
  
  
  diffuseStrength: number;
  atmosphericDensity: number;
  volumetricIntensity: number;
  
  
  baseColor: string;
  emissionColor: string;
  opacity: number;
  
  
  pulseSpeed: number;
  flowSpeed: number;
  
  
  nodeGlowStrength: number;
  /** Emission of an edge tube at rest. */
  edgeEmission: number;
  environmentGlowStrength: number;
}

// Hologram settings - Core ring effects (geometry objects removed)
export interface HologramSettings {
  ringCount: number;
  ringColor: string;
  ringOpacity: number;
  sphereSizes: [number, number];
  globalRotationSpeed: number;
  ringRotationSpeed: number;
}

// Debug settings
export interface DebugSettings {
  enabled: boolean;
  logLevel?: 'debug' | 'info' | 'warn' | 'error'; 
  logFormat?: 'json' | 'text';
  enableDataDebug: boolean;
  enableWebsocketDebug: boolean;
  logBinaryHeaders: boolean;
  logFullJson: boolean;
  enablePhysicsDebug?: boolean;
  enableNodeDebug?: boolean;
  enableShaderDebug?: boolean;
  enableMatrixDebug?: boolean;
  enablePerformanceDebug?: boolean;
}

// SpacePilot settings
export interface SpacePilotConfig {
  enabled: boolean;
  mode: 'camera' | 'object' | 'navigation';
  sensitivity: {
    translation: number;
    rotation: number;
  };
  smoothing: number;
  deadzone: number;
  buttonFunctions?: Record<number, string>;
}

// XR settings
export interface XRSettings {
  enabled: boolean;
  enableAdaptiveQuality?: boolean;
  clientSideEnableXR?: boolean;
  mode?: 'inline' | 'immersive-vr' | 'immersive-ar';
  roomScale?: number;
  spaceType?: 'local-floor' | 'bounded-floor' | 'unbounded';
  quality?: 'low' | 'medium' | 'high';
  enableHandTracking: boolean;
  handMeshEnabled?: boolean;
  handMeshColor?: string;
  handMeshOpacity?: number;
  handPointSize?: number;
  handRayEnabled?: boolean;
  handRayColor?: string;
  handRayWidth?: number;
  gestureSmoothing?: number;
  enableHaptics: boolean;
  hapticIntensity?: number;
  dragThreshold?: number;
  pinchThreshold?: number;
  rotationThreshold?: number;
  interactionRadius?: number;
  movementSpeed?: number;
  deadZone?: number;
  movementAxes?: {
    horizontal: number;
    vertical: number;
  };
  enableLightEstimation?: boolean;
  enablePlaneDetection?: boolean;
  enableSceneUnderstanding?: boolean;
  planeColor?: string;
  planeOpacity?: number;
  planeDetectionDistance?: number;
  showPlaneOverlay?: boolean;
  snapToFloor?: boolean;
  enablePassthroughPortal?: boolean;
  passthroughOpacity?: number;
  passthroughBrightness?: number;
  passthroughContrast?: number;
  portalSize?: number;
  portalEdgeColor?: string;
  portalEdgeWidth?: number;
  controllerModel?: string;
  renderScale?: number;
  interactionDistance?: number;
  locomotionMethod?: 'teleport' | 'continuous';
  teleportRayColor?: string;
  controllerRayColor?: string;
}

// Webcam parallax, withdrawn (ADR-2247). The type stays so that a stored document still reads.
export interface HeadTrackedParallaxSettings {
  enabled: boolean;
  sensitivity: number;
  cameraMode: 'offset' | 'asymmetricFrustum';
}

// Interaction settings
export interface InteractionSettings {
  headTrackedParallax: HeadTrackedParallaxSettings;
  selectionHighlightColor?: string;
  selectionEdgeFlow?: boolean;
  selectionEdgeFlowSpeed?: number;
  selectionEdgeWidth?: number;
  selectionEdgeOpacity?: number;
}

// Visualisation settings
export interface CameraSettings {
  fov: number;
  near: number;
  far: number;
  position: { x: number; y: number; z: number };
  lookAt?: { x: number; y: number; z: number }; 
}

// Graph-specific settings namespace
export interface GraphSettings {
  nodes: NodeSettings;
  edges: EdgeSettings;
  labels: LabelSettings;
  physics: PhysicsSettings;
  /** Per-graph-type client-side tweening (overrides top-level clientTweening) */
  tweening?: ClientTweeningSettings;
}

// Multi-graph namespace structure
export interface GraphsSettings {
  knowledge: GraphSettings;
  [key: string]: GraphSettings;
}

// Graph-type-specific visual settings
export interface KnowledgeGraphVisualSettings {
  edgeColor?: string;  // default '#4FC3F7'
  metalness?: number;
  roughness?: number;
  /** Emission of a gem at rest. */
  gemGlow?: number;
  /** What the pulse adds to a gem's emission at its height. */
  gemPulse?: number;
  /** Read for ontology and agent bodies while Pulse is off. */
  innerGlowIntensity?: number;
  facetDetail?: number;
  authorityScaleFactor?: number;
  connectionInfluence?: number;
  /** World-unit size of the smallest knowledge node. */
  nodeSize?: number;
  showDomainBadge?: boolean;
  showQualityStars?: boolean;
  showRecencyIndicator?: boolean;
  showConnectionDensity?: boolean;
  /** Client-only: knowledge (and ontology) nodes heat up as agents touch them via
   *  0x23 AGENT_ACTION; the heat decays and glows through the recency emissive
   *  path (GemNodes → metadata texture w channel). No Rust field — persisted via
   *  localStorage like the other graphTypeVisuals. Default true. */
  attentionHeatEnabled?: boolean;
  /** Client-only: half-life in seconds for a node's attention heat to fade by
   *  half. Feeds attentionHeat's exponential decay. Default 20. */
  attentionHeatHalfLife?: number;
}

export interface OntologyVisualSettings {
  edgeColor?: string;  // default '#AA96DA'
  glowStrength?: number;
  orbitalRingCount?: number;
  orbitalRingSpeed?: number;
  hierarchyScaleFactor?: number;
  minScale?: number;
  instanceCountInfluence?: number;
  depthColorGradient?: boolean;
  showHierarchyBreadcrumb?: boolean;
  showInstanceCount?: boolean;
  showConstraintStatus?: boolean;
  nebulaGlowIntensity?: number;
}

export interface AgentVisualSettings {
  /** The one edge colour for agent mode (ADR-2189; was the generic knowledge edges.color). */
  edgeColor?: string;
  nucleusGlowIntensity?: number;
  breathingSpeed?: number;
  breathingAmplitude?: number;
  workloadInfluence?: number;
  tokenRateInfluence?: number;
  tokenRateCap?: number;
  showTokenRate?: boolean;
  showTaskCount?: boolean;
  bioluminescentIntensity?: number;
  /** Client-only: action-beam (0x23 AGENT_ACTION) cylinder radius in world units,
   *  read by GraphManager → TransientBeamsLayer. Default 0.35. */
  beamRadius?: number;
  /** Client-only: peak opacity of an action beam during its hold phase. Default 0.85. */
  beamOpacity?: number;
  /** Client-only: fading motion-trail ribbons behind each moving agent (AgentOverlay →
   *  AgentTrail). No Rust field — persisted via localStorage like the other
   *  graphTypeVisuals. Default true. */
  showTrails?: boolean;
  /** Client-only: number of sampled positions retained in each agent's trail ring
   *  buffer (8-48). Longer = further history at higher vertex cost. Default 24. */
  trailLength?: number;
  /** Client-only: distance+priority LOD for the per-agent HTML nameplate. When on
   *  (default), the full 3-line nameplate only renders within nameplateFullDistance
   *  (or when the agent is hovered/selected/queen); it collapses to a single name
   *  line mid-range and hides beyond ~2.25× that distance, with ±10% hysteresis and
   *  a near-field density guard so clustered swarms stay legible (AgentNameplate). No Rust
   *  field — persisted via localStorage like the other graphTypeVisuals. Default true. */
  nameplateLod?: boolean;
  /** Client-only: camera distance (world units, 10-120) under which an agent shows
   *  its full 3-line nameplate; the name-only band runs out to ~2.25× this value.
   *  Default 40. */
  nameplateFullDistance?: number;
}

export interface GraphTypeVisualsSettings {
  knowledgeGraph?: KnowledgeGraphVisualSettings;
  ontology?: OntologyVisualSettings;
  agent?: AgentVisualSettings;
}

// Scene effects settings (WASM-powered ambient visuals)
export interface SceneEffectsSettings {
  enabled?: boolean;
  // Particle field
  particleCount?: number;      // 64-512, default 256
  particleOpacity?: number;    // 0-1, default 0.3
  particleDrift?: number;      // 0-2, default 0.5
  particleColor?: string;      // CSS hex/rgb, default '#6680E6' (RGB 0.4, 0.5, 0.9)
  // Atmosphere/fog
  fogEnabled?: boolean;        // default true
  fogOpacity?: number;         // 0-0.15, default 0.03
  atmosphereResolution?: number; // 64-256, default 128
  // Energy wisps
  wispsEnabled?: boolean;      // default true
  wispCount?: number;          // 8-128, default 48
  wispOpacity?: number;        // 0-1, default 0.3
  wispDriftSpeed?: number;     // 0-3, default 1.0
  wispColor?: string;          // CSS hex/rgb, default '#668FCC' (HSL 0.6, 0.7, 0.6)
  // Ambient glow
  ambientGlowEnabled?: boolean; // default true
  ambientGlowOpacity?: number;  // 0-0.1, default 0.02
}

export interface GemMaterialSettings {
  ior: number;                // 1.0-3.0, default 2.42
  transmission: number;       // 0-1, default 0.6
  clearcoat: number;          // 0-1, default 1.0
  clearcoatRoughness: number; // 0-0.5, default 0.02
  emissiveIntensity: number;  // 0-2, default 0.3
  iridescence: number;        // 0-1, default 0.3
}

export interface ClusterHullSettings {
  enabled: boolean;
  opacity: number;      // 0-0.5, default 0.25
  padding: number;      // 0-0.5, default 0.15
  updateInterval: number; // frames between hull recalculation, default 30
  maxHulls: number;     // largest N clusters to draw, default 32
  slabThickness: number; // Z half-extrusion for near-coplanar hulls, default 35
  // ADR-031 D6: opt-in JS spatial-grid fallback when the server sends no
  // clusters. Default off — absent server clusters show an empty state, never
  // fabricated hulls.
  spatialFallback?: boolean;
  // ADR-031 D6: opt-in Louvain-community hulls when the server sends no DBSCAN
  // cluster_id. Default off — community_id is real but spatially dispersed, so
  // its hulls overlap; the clean community signal is per-node colour.
  communityFallback?: boolean;
  // ADR-2206: billboard label (terms + domain mix) at each community core centroid. Default on.
  labelsEnabled?: boolean;
  // ADR-2206: highlight community members outside their core (bridges). Default off.
  bridgesEnabled?: boolean;
}

// Embedding cloud layer settings (live RuVector memory cloud + query trajectory explorer)
export interface EmbeddingCloudSettings {
  enabled: boolean;
  pointSizeInCloud: number; // point diameter in the cloud's own units, default 1.5
  opacity: number;         // 0-1, default 0.12 (30k overlapping points: higher saturates dense clusters)
  colorBy: 'namespace' | 'sourceType' | 'age';
  rotationRate: number;    // rad/s, default 0.03 (paused while a query route is shown)
  maxPoints: number;       // cap on rendered points, default 50000
  radiusInGraphs: number;  // cloud radius in graph radii, default 10 (cloudFrame.ts)
  // Memory explorer (query trajectory over the in-browser HNSW of the sample)
  trajectoryView?: 'space' | 'canopy' | 'tree' | 'hyper'; // default 'canopy'
  routeGlow?: number;            // 0-3, route / comet / bead brightness, default 1.2
  playbackSpeed?: number;        // 0.25-4, default 1
  showRejected?: boolean;        // draw evaluated-but-rejected twigs, default true
  dimOffRoute?: number;          // 0-1, focus-pull dimming of points off the route, default 0.75
  learningEnabled?: boolean;     // query-memory hints + breadth controller, default true
  learningTargetRecall?: number; // 0.5-1, default 0.9
  learningRate?: number;         // 0.01-1, default 0.2
  cinematic?: boolean;           // show the cinematic director / beat sync / video export, default false
}

/** `explore.colorBy`: the 'scheme' sentinel or a node-table column name. */
export type ExploreColorBy = 'scheme' | (string & {});

/**
 * Graph-view overview contract (ADR-2179..2186), under `visualisation.graphView`.
 * Client-only: persisted in the server's opaque `visual` blob, no Rust type.
 */
export interface GraphViewSettings {
  /** ADR-2180 fit scope: focus body, both graphs, or the whole scene (today's ADR-2135 fit). */
  fitTarget: 'knowledge' | 'graphs' | 'scene';
  /** ADR-2181 screen-space overview edges. */
  overviewEdges: {
    enabled: boolean;
    widthPx: number;
    maxWidthPx: number;
    /** Of a line, before the density rule and the fade; default 0.6. */
    opacity: number;
    /** On-screen length (px) below which an edge is fully opaque. */
    fadeNearPx: number;
    /** On-screen length (px) at which an edge reaches minOpacity. */
    fadeFarPx: number;
    minOpacity: number;
    /** 'auto' = edge count rounded up to a power of two; a number is a GPU budget. See resolveOverviewEdgeCapacity. */
    capacity: 'auto' | number;
    /** Keep glass tubes as the close-zoom / selection LOD. */
    glassAtCloseZoom: boolean;
  };
  /** ADR-2182 sprite overview and gem LOD. */
  nodes: {
    spriteSizePx: number;
    /** Camera distance (world units) inside which a node draws as a gem. */
    gemLodDistance: number;
    bloomScope: 'emphasis' | 'scene' | 'off';
  };
  /** ADR-2183/2184 encoding and grey-out. */
  explore: {
    /** 'scheme' (today's look under nodes.colorScheme) or a node-table column name (tableSchema.ts). */
    colorBy: ExploreColorBy;
    /** Numeric column driving size, or 'none' for today's sizing. */
    sizeBy: string;
    showLegend: boolean;
    /** Remove filtered-out nodes instead of greying them out (ADR-2189 §5, useGraphFiltering). */
    hideFiltered: boolean;
    /** Alpha of a greyed-out edge. */
    greyoutOpacity: number;
    /** How far a greyed-out node's colour mixes toward the background (0..1). */
    greyoutMix: number;
  };
  /** ADR-2186 label budget. */
  labels: {
    /** Overview tier: most important nodes at overview zoom. */
    budget: number;
    /** Dynamic tier: important nodes in the current viewport. */
    dynamicBudget: number;
    /** Selection tier: the selection and its neighbourhood. */
    selectedBudget: number;
    fontPx: number;
  };
}

export interface VisualisationSettings {

  rendering: RenderingSettings;
  animations: AnimationSettings;
  glow: GlowSettings;
  hologram: HologramSettings;
  spacePilot?: SpacePilotConfig;
  camera?: CameraSettings;
  interaction?: InteractionSettings;

  // Scene ambient effects (particles, fog, glow ring)
  sceneEffects?: SceneEffectsSettings;

  // Gem node material properties
  gemMaterial?: GemMaterialSettings;

  // Cluster hull visualization
  clusterHulls?: ClusterHullSettings;

  // Embedding cloud layer (PCA-projected RuVector vector embeddings)
  embeddingCloud?: EmbeddingCloudSettings;

  // Graph-view overview contract (ADR-2179..2186)
  graphView?: GraphViewSettings;

  // ADR-2271: read by the headset only; keys and ranges from headsetFields.json
  headset?: { roomWidthM?: number };

  // Graph-type-specific visual settings
  graphTypeVisuals?: GraphTypeVisualsSettings;

  // Convenience accessors — components read these directly via DeepPartial<VisualisationSettings>
  bloom?: GlowSettings;
  nodes?: NodeSettings;
  edges?: EdgeSettings;
  labels?: LabelSettings;

  graphs: GraphsSettings;
}

// System settings
export interface SystemSettings {
  debug: DebugSettings;
  persistSettings: boolean; 
  customBackendUrl?: string; 
}

// RAGFlow settings
export interface RAGFlowSettings {
  apiKey?: string;
  agentId?: string;
  apiBaseUrl?: string;
  timeout?: number;
  maxRetries?: number;
  chatId?: string;
}

// Perplexity settings
export interface PerplexitySettings {
  apiKey?: string;
  model?: string;
  apiUrl?: string;
  maxTokens?: number;
  temperature?: number;
  topP?: number;
  presencePenalty?: number;
  frequencyPenalty?: number;
  timeout?: number;
  rateLimit?: number;
}

// OpenAI settings
export interface OpenAISettings {
  apiKey?: string;
  baseUrl?: string;
  timeout?: number;
  rateLimit?: number;
}

// PocketTts TTS settings
export interface PocketTtsSettings {
  apiUrl?: string;
  defaultVoice?: string;
  defaultFormat?: string;
  defaultSpeed?: number;
  timeout?: number;
  stream?: boolean;
  returnTimestamps?: boolean;
  sampleRate?: number;
}

// Auth settings
export interface AuthSettings {
  enabled: boolean;
  provider: 'nostr' | string; 
  required: boolean;
  nostr?: {
    connected: boolean;
    publicKey: string;
    isPowerUser?: boolean;
  };
}

// Whisper speech recognition settings
export interface WhisperSettings {
  apiUrl?: string;
  defaultModel?: string;
  defaultLanguage?: string;
  timeout?: number;
  temperature?: number;
  returnTimestamps?: boolean;
  vadFilter?: boolean;
  wordTimestamps?: boolean;
  initialPrompt?: string;
}

// Dashboard GPU status settings
export interface DashboardSettings {
  autoRefresh: boolean;
  refreshInterval: number;
  computeMode: 'Basic Force-Directed' | 'Dual Graph' | 'Constraint-Enhanced' | 'Visual Analytics';
  iterationCount: number;
  showConvergence: boolean;
  activeConstraints: number;
  clusteringActive: boolean;
}

// Analytics settings with GPU clustering
export interface AnalyticsSettings {
  enableMetrics?: boolean;
  updateInterval: number;
  showDegreeDistribution: boolean;
  showClusteringCoefficient: boolean;
  showCentrality: boolean;
  clustering: {
    algorithm: 'none' | 'kmeans' | 'spectral' | 'louvain';
    clusterCount: number;
    resolution: number;
    iterations: number;
    exportEnabled: boolean;
    importEnabled: boolean;
  };
}

// Performance settings with warmup controls
export interface PerformanceSettings {
  enableAdaptiveQuality: boolean;
  warmupDuration: number;
  convergenceThreshold: number;
  enableAdaptiveCooling: boolean;
}

// Developer GPU debug settings
export interface QualityGatesSettings {
  gpuAcceleration: boolean;
  /** @deprecated Read-only echo of `physics.layoutMode` in the legacy vocabulary; write the physics field. */
  layoutMode: 'force-directed' | 'dag-topdown' | 'dag-radial' | 'dag-leftright' | 'type-clustering' | 'spectral' | 'clustered';
  showAnomalies: boolean;
  /** Colour nodes by PageRank centrality (ADR-031 D2/D6, wire offset 48). */
  showCentrality: boolean;
  /** Colour nodes by SSSP distance from the active source (ADR-031 D6, wire offset 28). */
  showSSSP: boolean;
  ruvectorEnabled: boolean;
  minFpsThreshold: number;
  autoAdjust: boolean;
  // Sync-time ontology switches (ADR-2192), read by the server at the next sync or restart.
  // The ontology constraints themselves are the physics keys `ontologyConstraintsEnabled` /
  // `ontologyConstraintStrength`.
  ontologyReasoning?: boolean;
  materialiseDomainRoots?: boolean;
  materialiseInferredEdges?: boolean;
}

export interface DeveloperSettings {
  gpu: {
    showForceVectors: boolean;
    showConstraints: boolean;
    showBoundaryForces: boolean;
    showConvergenceGraph: boolean;
  };
  constraints: {
    active: Array<{
      id: string;
      name: string;
      enabled: boolean;
      description?: string;
      icon?: string;
    }>;
  };
}

// XR GPU optimization settings
export interface XRGPUSettings {
  enableOptimizedCompute: boolean;
  performance: {
    preset: 'Battery Saver' | 'Balanced' | 'Performance';
  };
  physics: {
    scale: number;
  };
}

// Vircadia integration settings
export interface VircadiaSettings {
  enabled: boolean;
  serverUrl: string;
  autoConnect: boolean;
}

// Node filter settings for graph visualization
export interface NodeFilterSettings {
  enabled: boolean;
  minConnections?: number;
  maxConnections?: number;
  /** Minimum OWL maturity tier for ontology nodes (real per-node quality signal:
   *  draft<developing<emerging<growing<established<mature). 'off'/undefined = no gate.
   *  Nodes without a `maturity` field (e.g. knowledge pages) are unaffected. */
  minMaturity?: string;
  nodeTypes?: string[];
  searchQuery?: string;
  qualityThreshold?: number;
  authorityThreshold?: number;
  filterByQuality?: boolean;
  filterByAuthority?: boolean;
  filterMode?: 'and' | 'or';
  includeLinkedPages?: boolean;
  /** Opt-in (default false): the server also removes non-matching nodes from
   *  this client's graph on /wss. Off, the filter only greys (ADR-2183 D2). */
  serverRemove?: boolean;
  /** With removal on, stream at most this many nodes, best quality first; 0 = no cap (ADR-2192). */
  maxNodes?: number;
}

// Provenance overlay settings (W-G phase-1, client-only, default-off). Gate the
// node-panel attribution section and the proposal-list governance-gate chips.
// The Whelk chip reads as asserted-projection classifier consistency, never
// reachability. Client-only: no server bucket.
export interface ProvenanceSettings {
  /** Show attribution (did:nostr, activity URN, generated-at, signature) on the node panel. */
  showAttribution: boolean;
  /** Show per-proposal governance gate chips (conflict / Whelk consistency / ACSP). */
  showGateChips: boolean;
  /** Mount the bottom-docked bi-temporal timeline scrubber (ADR-049 state-at overlay). */
  enableTimeline: boolean;
  /** Start the timeline scrubber in two-instant diff mode (added/retracted subjects). */
  diffMode: boolean;
}

// Main settings interface - Single source of truth matching server AppFullSettings
export interface Settings {
  visualisation: VisualisationSettings;
  system: SystemSettings;
  xr: XRSettings & { gpu?: XRGPUSettings };
  auth: AuthSettings;
  ragflow?: RAGFlowSettings;
  perplexity?: PerplexitySettings;
  openai?: OpenAISettings;
  pocketTts?: PocketTtsSettings;
  whisper?: WhisperSettings;
  dashboard?: DashboardSettings;
  analytics?: AnalyticsSettings;
  performance?: PerformanceSettings;
  developer?: DeveloperSettings;
  qualityGates?: QualityGatesSettings;
  vircadia?: VircadiaSettings;
  // Node filter settings for graph visualization
  nodeFilter?: NodeFilterSettings;
  // W-G phase-1 client-only decision-record overlays (default-off)
  // W-G phase-1 client-only provenance/attribution overlays (default-off)
  provenance?: ProvenanceSettings;
  // Client-side tweening for server-authoritative positions
  clientTweening?: ClientTweeningSettings;
  // Runtime renderer capabilities (populated by rendererFactory, read-only in UI)
  rendererCapabilities?: RendererCapabilities;
}

// Partial update types for settings mutations
export type DeepPartial<T> = T extends object ? {
  [P in keyof T]?: DeepPartial<T[P]>;
} : T;

export type SettingsUpdate = DeepPartial<Settings>;
