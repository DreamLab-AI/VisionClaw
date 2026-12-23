/**
 * Source group — Motion & Forces (id `motion`). registry/placement.ts (ADR-2189) decides which section shows each field.
 * All fields migrated verbatim from the legacy Physics tab. Path strings are the
 * FROZEN backend contract — transcribed byte-identically from unifiedSettingsConfig.ts.
 * The semantic-force controls come from groups/semanticForces.ts (one shared JSON document).
 */
import type { GroupData, RegistryField } from '../types';
import { semanticFields } from './semanticForces';
import { ADAPTIVE_SPEED_PATH, LIN_LOG_PATH } from '../layoutModes';

const P = 'visualisation.graphs.knowledge.physics.';

const HOOKE_ONLY = { path: LIN_LOG_PATH, equals: false };
const LIN_LOG_ONLY = { path: LIN_LOG_PATH, equals: true };

const fields: RegistryField[] = [
  // Core Forces
  { key: 'springK', subgroup: 'Core Forces', label: 'Spring Strength', type: 'slider', min: 0, max: 100, step: 0.5, path: `${P}springK`, description: 'Edge spring constant (default 12). With LinLog Mode off it holds the whole layout together. With LinLog Mode on it sets how firmly neighbours follow a node you drag, and the per-population multipliers below govern the rest.', actsWhen: { ...HOOKE_ONLY, otherwise: 'LinLog Mode is on: used while dragging a node' } },
  { key: 'springKKnowledge', subgroup: 'Core Forces', label: 'Spring: Knowledge', type: 'slider', min: 0, max: 10, step: 0.1, path: `${P}springKKnowledge`, description: 'Spring strength multiplier for knowledge-graph nodes — live in both LinLog and Hooke modes (default 1.0 = baseline).' },
  { key: 'springKOntology', subgroup: 'Core Forces', label: 'Spring: Ontology', type: 'slider', min: 0, max: 10, step: 0.1, path: `${P}springKOntology`, description: 'Spring strength multiplier for ontology (OWL) nodes (default 1.0 = baseline).' },
  { key: 'springKAgent', subgroup: 'Core Forces', label: 'Spring: Agent', type: 'slider', min: 0, max: 10, step: 0.1, path: `${P}springKAgent`, description: 'Spring strength multiplier for agent nodes (default 1.0 = baseline).' },
  { key: 'repelK', subgroup: 'Core Forces', label: 'Repulsion', type: 'slider', min: 0, max: 500, step: 10, path: `${P}repelK`, description: 'Node repulsion with LinLog Mode off (default 120, backend caps at 500)', macro: 'density', actsWhen: { ...HOOKE_ONLY, otherwise: 'No effect while LinLog Mode is on: use FA2 Scaling Ratio' } },
  { key: 'restLength', subgroup: 'Core Forces', label: 'Node Spacing', type: 'slider', min: 1, max: 200, step: 1, path: `${P}restLength`, description: 'Spring rest length with LinLog Mode off. Small = dense, large = spread (default 50)', macro: 'density', actsWhen: { ...HOOKE_ONLY, otherwise: 'No effect while LinLog Mode is on: use FA2 Scaling Ratio' } },
  { key: 'centerGravityK', subgroup: 'Core Forces', label: 'Center Gravity', type: 'slider', min: 0, max: 1.0, step: 0.01, path: `${P}centerGravityK`, description: 'Uniform pull of every node toward the world origin — higher values pack the whole graph tighter around the centre (default 0.2). Distinct from Community Cohesion (Constraints), which pulls toward per-community centroids.', macro: 'density' },
  { key: 'gravity', subgroup: 'Core Forces', label: 'Gravity', type: 'slider', min: 0, max: 0.01, step: 0.0001, path: `${P}gravity`, description: 'Center-pull force — affects how loosely-connected nodes drift (default 0.002)' },
  { key: 'maxForce', subgroup: 'Core Forces', label: 'Max Force', type: 'slider', min: 1, max: 2000, step: 5, path: `${P}maxForce`, description: 'Maximum force per node (default 150)' },
  { key: 'maxVelocity', subgroup: 'Core Forces', label: 'Max Velocity', type: 'slider', min: 1, max: 500, step: 1, path: `${P}maxVelocity`, description: 'Maximum node speed (default 100)' },
  // Simulation
  { key: 'enabled', subgroup: 'Simulation', label: 'Physics Enabled', type: 'toggle', path: `${P}enabled`, description: 'Enable physics simulation' },
  { key: 'resetLayout', subgroup: 'Simulation', label: 'Reset Layout', type: 'action-button', action: 'reset_layout', description: 'Re-randomize all positions and reset physics to safe defaults — use when the graph has exploded or become unresponsive', scope: 'shared' },
  { key: 'autoBalance', subgroup: 'Simulation', label: 'Auto Balance', type: 'toggle', path: `${P}autoBalance`, description: 'Adaptive force balancing' },
  { key: 'dt', subgroup: 'Simulation', label: 'Time Step', type: 'slider', min: 0.001, max: 0.1, step: 0.001, path: `${P}dt`, description: 'Simulation time step (default 0.016)' },
  { key: 'iterations', subgroup: 'Simulation', label: 'Iterations', type: 'slider', min: 0, max: 2000, step: 10, path: `${P}iterations`, description: 'Solver iterations per frame — more = finer resolution (default 50)' },
  { key: 'warmupIterations', subgroup: 'Simulation', label: 'Warmup Iterations', type: 'slider', min: 0, max: 500, step: 10, path: `${P}warmupIterations`, description: 'Initial stabilization iterations (default 100)' },
  { key: 'coolingRate', subgroup: 'Simulation', label: 'Cooling Rate', type: 'slider', min: 0, max: 0.01, step: 0.0005, path: `${P}coolingRate`, description: 'Simulated annealing rate (default 0.001)' },
  { key: 'globalSpeed', subgroup: 'Simulation', label: 'Global Speed', type: 'slider', min: 0, max: 5, step: 0.01, path: `${P}globalSpeed`, description: 'FA2 base integration speed (default 0.4)', macro: 'motion', actsWhen: { path: ADAPTIVE_SPEED_PATH, equals: true, otherwise: 'No effect while Adaptive Speed is off: use Damping' } },
  { key: 'damping', subgroup: 'Simulation', label: 'Damping', type: 'slider', min: 0.01, max: 1.0, step: 0.01, path: `${P}damping`, description: 'Velocity damping — lower = more energy, higher = faster settle (default 0.9)', macro: 'motion', actsWhen: { path: ADAPTIVE_SPEED_PATH, equals: false, otherwise: 'Adaptive Speed is on: used only while a node is held. Use Global Speed' } },
  // Repulsion & Spacing
  { key: 'maxRepulsionDist', subgroup: 'Repulsion & Spacing', label: 'Max Repulsion Dist', type: 'slider', min: 10, max: 800, step: 10, path: `${P}maxRepulsionDist`, description: 'Maximum repulsion range — larger affects more distant nodes (default 400, sized to the ~400-unit graph envelope)' },
  { key: 'separationRadius', subgroup: 'Repulsion & Spacing', label: 'Separation Radius', type: 'slider', min: 0, max: 50, step: 0.1, path: `${P}separationRadius`, description: 'Minimum node separation — tiny for dense, large for spacing (default ~2.12)' },
  { key: 'gridCellSize', subgroup: 'Repulsion & Spacing', label: 'Grid Cell Size', type: 'slider', min: 1, max: 200, step: 1, path: `${P}gridCellSize`, description: 'Spatial grid cell size — larger for spread-out graphs (default 50)' },
  { key: 'repulsionSofteningEpsilon', subgroup: 'Repulsion & Spacing', label: 'Repulsion Epsilon', type: 'slider', min: 0, max: 0.01, step: 0.0001, path: `${P}repulsionSofteningEpsilon`, description: 'Softening for close nodes (default 0.0001)' },
  // Bounds
  { key: 'enableBounds', subgroup: 'Bounds', label: 'Enable Bounds', type: 'toggle', path: `${P}enableBounds`, description: 'Constrain nodes to a bounding box' },
  // max matches the server's physics_bounds::BOUNDS_SIZE (100..2000): a larger value is refused on PUT.
  { key: 'boundsSize', subgroup: 'Bounds', label: 'Bounds Size', type: 'slider', min: 100, max: 2000, step: 50, path: `${P}boundsSize`, description: 'Half-extent of the soft bounding cube per axis — the graph settles within ~this radius (default 1600; 400 crushes a 10k-node graph against the walls)' },
  { key: 'boundaryDamping', subgroup: 'Bounds', label: 'Boundary Damping', type: 'slider', min: 0, max: 1.0, step: 0.01, path: `${P}boundaryDamping`, description: 'Velocity damping when nodes approach boundary (default 0.95)' },
  // Layout Forces
  { key: 'linLogMode', subgroup: 'Layout Forces', label: 'LinLog Mode', type: 'toggle', path: `${P}linLogMode`, description: 'Logarithmic attraction (modularity-preserving) vs linear Hooke springs' },
  { key: 'scalingRatio', subgroup: 'Layout Forces', label: 'FA2 Scaling Ratio', type: 'slider', min: 0.01, max: 100, step: 0.01, path: `${P}scalingRatio`, description: 'ForceAtlas2 repulsion scaling — lower pulls linked nodes into tighter communities, higher spreads degree-heavy nodes apart (default 0.1; 10 scatters the layout)', macro: 'density', actsWhen: { ...LIN_LOG_ONLY, otherwise: 'No effect while LinLog Mode is off: use Repulsion' } },
  { key: 'adaptiveSpeed', subgroup: 'Layout Forces', label: 'Adaptive Speed', type: 'toggle', path: `${P}adaptiveSpeed`, description: 'Per-node adaptive convergence speed (reduces oscillation)' },
  { key: 'ssspAlpha', subgroup: 'Layout Forces', label: 'SSSP Alpha', type: 'slider', min: 0, max: 5, step: 0.1, path: `${P}ssspAlpha`, description: 'Single-source shortest-path force weighting (default 1.5)', actsWhen: { ...HOOKE_ONLY, otherwise: 'No effect while LinLog Mode is on' } },
  { key: 'axisCompressionZ', subgroup: 'Layout Forces', label: 'Z axis compression (1 = fully 3D)', type: 'slider', min: 0.05, max: 1.0, step: 0.05, path: `${P}axisCompressionZ`, description: 'Continuous Z-axis scale (default 1.0 = fully 3D). Lower values compress the graph toward the z=0 plane for disc-style layouts; 0.05 is nearly flat. Agents stay 3D as bridges.' },
  { key: 'enableDualDiscLayout', subgroup: 'Layout Forces', label: 'Dual-disc layout', type: 'toggle', path: `${P}enableDualDiscLayout`, description: 'Shape each graph as a disc whose face points at the centre of the triangle the knowledge graph, ontology and memory cloud always sit on, rim-clamped around its own median (default off). Combine with Z axis compression for thin discs.' },
  { key: 'dagBiasK', subgroup: 'Layout Forces', label: 'Hierarchy shell force', type: 'slider', min: 0, max: 2, step: 0.05, path: `${P}dagBiasK`, description: 'Strength of the DAG radial rank-bias force that arranges hierarchy levels into concentric shells (default 0 = off).' },
  { key: 'dagLevelDistance', subgroup: 'Layout Forces', label: 'Hierarchy shell spacing', type: 'slider', min: 10, max: 200, step: 10, path: `${P}dagLevelDistance`, description: 'Radial distance between successive DAG hierarchy levels/shells (default 60).' },
  { key: 'planeBiasK', subgroup: 'Layout Forces', label: 'Plane Bias (type strata)', type: 'slider', min: 0, max: 2, step: 0.05, path: `${P}planeBiasK`, description: 'Strength of the plane spring force that stratifies nodes into parallel planes by type (default 0 = off).' },
  { key: 'planeSpacing', subgroup: 'Layout Forces', label: 'Plane Spacing', type: 'slider', min: 10, max: 200, step: 10, path: `${P}planeSpacing`, description: 'World-space gap between successive type planes (default 60).' },
  { key: 'layerBiasK', subgroup: 'Layout Forces', label: 'Sugiyama layer force', type: 'slider', min: 0, max: 2, step: 0.05, path: `${P}layerBiasK`, description: 'Strength of the Sugiyama Y-by-rank layer spring — pulls each hierarchy rank to its own horizontal layer for a top-down layered layout (default 0 = off; also auto-primed by the Hierarchical layout mode).' },
  { key: 'layerSpacing', subgroup: 'Layout Forces', label: 'Sugiyama layer spacing', type: 'slider', min: 10, max: 200, step: 10, path: `${P}layerSpacing`, description: 'Vertical gap between successive Sugiyama hierarchy layers (default 60).' },
  // Constraints
  { key: 'constraintRampFrames', subgroup: 'Constraints', label: 'Constraint Ramp', type: 'slider', min: 0, max: 300, step: 5, path: `${P}constraintRampFrames`, description: 'Frames over which ontology constraints ramp up after a change (default 60)' },
  { key: 'constraintMaxForcePerNode', subgroup: 'Constraints', label: 'Constraint Max Force', type: 'slider', min: 1, max: 2000, step: 5, path: `${P}constraintMaxForcePerNode`, description: 'Per-node cap on ontology constraint forces (default 50)' },
  { key: 'ontologyConstraintsEnabled', subgroup: 'Constraints', label: 'Reasoner Constraints', type: 'toggle', path: `${P}ontologyConstraintsEnabled`, description: 'Apply the reasoner-derived ontology constraints (subClassOf attraction, disjointWith separation, sameAs colocation) to the layout. Off removes them from the GPU at once and leaves user and analytics constraints in place; on re-applies the set from the last sync without re-reasoning. After a server restart of the physics actors there is no set to re-apply until the next sync (default on).' },
  { key: 'ontologyConstraintStrength', subgroup: 'Constraints', label: 'Reasoner Constraint Strength', type: 'slider', min: 0, max: 1, step: 0.05, path: `${P}ontologyConstraintStrength`, description: 'Weight on the reasoner-derived constraints, 0 to 1 (default 0.6; 1.0 tends to collapse the graph into one dense cluster). Applied live; each change restarts the constraint ramp-in.' },
  { key: 'clusterStrength', subgroup: 'Constraints', label: 'Community Cohesion', type: 'slider', min: 0, max: 0.02, step: 0.0005, path: `${P}clusterStrength`, description: 'Strength of the community-cohesion force — pulls each node toward the centroid of its GPU-detected community. defaults to 0 (off) — raise it to pull communities together; the backend gates on >0.0001 and clamps at 0.02. The partition itself is recomputed on the GPU using the method + resolution below.' },
  { key: 'clusteringAlgorithm', subgroup: 'Constraints', label: 'Community Method', type: 'select', options: ['leiden', 'louvain'], path: `${P}clusteringAlgorithm`, description: 'Detector used to partition the graph into communities for the cohesion force. Leiden (default) yields well-connected communities; Louvain is faster but can produce disconnected ones. Applied live on the GPU.' },
  { key: 'clusteringResolution', subgroup: 'Constraints', label: 'Community Resolution', type: 'slider', min: 0.1, max: 5.0, step: 0.1, path: `${P}clusteringResolution`, description: 'Resolution of the GPU community detection — higher splits the graph into more, smaller communities; lower merges into fewer, larger ones (default 1.0). Re-runs the detector live; the cohesion force then pulls toward the new centroids.' },
  { key: 'temperature', subgroup: 'Constraints', label: 'Temperature', type: 'slider', min: 0, max: 1, step: 0.05, path: `${P}temperature`, description: 'Simulation temperature (energy) — higher = more movement (default 0, backend caps at 1.0)', macro: 'motion' },
  // Layout mode: the stored physics.layoutMode (ADR-2140), in the server's LayoutMode names
  { key: 'layoutMode', subgroup: 'Layout', label: 'Layout Mode', type: 'select', options: ['forceDirected', 'hierarchical', 'radial', 'dagLeftRight', 'typeClustering', 'spectral', 'clustered'], path: `${P}layoutMode`, description: 'Graph layout, stored as physics.layoutMode and validated server-side — forceDirected uses spring/repulsion; hierarchical and dagLeftRight apply Sugiyama layering (cycles share a layer; dagLeftRight has no separate orientation); radial arranges rings; typeClustering groups by node type (cluster strength defaults to 0.01 when none is stored); spectral places nodes on Laplacian eigenvectors; clustered packs communities on a Fibonacci sphere. A stored 0 in a mode bias, spacing, centre-gravity, SSSP-strength or cluster-strength field means that mode default.' },
  // The semantic forces (DAG, clustering, collision, springs, ...) are the physics `semantic` group.
  ...semanticFields,
  // Smooth Movement (client-side tweening)
  { key: 'tweeningEnabled', subgroup: 'Smooth Movement', label: 'Smooth Node Movement', type: 'toggle', path: 'visualisation.graphs.knowledge.tweening.enabled', description: 'Smoothly animate nodes toward server positions instead of snapping instantly' },
  { key: 'tweeningResponseMs', subgroup: 'Smooth Movement', label: 'Node Chase Time (ms)', type: 'slider', min: 10, max: 500, step: 5, path: 'visualisation.graphs.knowledge.tweening.responseMs', description: 'How long a node takes to cover 63% of the way to its target position (lower = faster, higher = smoother). Default 120 ms (measured: half the jerk of 60 ms for ~0.26 units of lag); the headset uses the same value' },
  { key: 'tweeningMaxDivergence', subgroup: 'Smooth Movement', label: 'Maximum Node Jump', type: 'slider', min: 1, max: 100, step: 1, path: 'visualisation.graphs.knowledge.tweening.maxDivergence', description: 'Distance threshold above which nodes snap instantly instead of animating' },
  { key: 'tweeningSnapThreshold', subgroup: 'Smooth Movement', label: 'Snap Distance', type: 'slider', min: 0.01, max: 1.0, step: 0.01, path: 'visualisation.graphs.knowledge.tweening.snapThreshold', description: 'Distance below which nodes snap to their target (sub-pixel precision)' },
];

export const motion: GroupData = {
  id: 'motion',
  label: 'Motion & Forces',
  description: 'Force-directed layout: springs, repulsion, gravity, bounds, and semantic layout modes.',
  loadPaths: ['visualisation.graphs.knowledge.physics', 'qualityGates', 'visualisation.graphs.knowledge.tweening'],
  fields,
};
