/**
 * Source group — Motion & Forces (id `motion`). registry/placement.ts (ADR-2189) decides which section shows each field.
 * All fields migrated verbatim from the legacy Physics tab. Path strings are the
 * FROZEN backend contract — transcribed byte-identically from unifiedSettingsConfig.ts.
 * The semantic-force controls come from groups/semanticForces.ts (one shared JSON document).
 */
import type { GroupData, RegistryField } from '../types';
import { semanticFields } from './semanticForces';
import { LAYOUT_MODES, LAYOUT_MODE_LABELS, PHYSICS_PREFIX, physicsSlider } from '../physicsSettings';
import { ADAPTIVE_SPEED_PATH, LIN_LOG_PATH } from '../layoutModes';

const P = PHYSICS_PREFIX;

const HOOKE_ONLY = { path: LIN_LOG_PATH, equals: false };
const BY_DOMAIN = { ...HOOKE_ONLY, otherwise: 'No effect while LinLog Mode is on: that repulsion does not look at domains' };
const LIN_LOG_ONLY = { path: LIN_LOG_PATH, equals: true };

const fields: RegistryField[] = [
  // Core Forces
  physicsSlider({ key: 'springK', subgroup: 'Core Forces', label: 'Spring Strength', description: 'Edge spring constant. With LinLog Mode off it holds the whole layout together. With LinLog Mode on it sets how firmly neighbours follow a node you drag, and the per-population multipliers below govern the rest.', actsWhen: { ...HOOKE_ONLY, otherwise: 'LinLog Mode is on: used while dragging a node' } }),
  physicsSlider({ key: 'springKKnowledge', subgroup: 'Core Forces', label: 'Spring: Knowledge', description: 'Spring strength multiplier for knowledge-graph nodes — live in both LinLog and Hooke modes (1 = baseline).' }),
  physicsSlider({ key: 'springKOntology', subgroup: 'Core Forces', label: 'Spring: Ontology', description: 'Spring strength multiplier for ontology (OWL) nodes (1 = baseline).' }),
  physicsSlider({ key: 'springKAgent', subgroup: 'Core Forces', label: 'Spring: Agent', description: 'Spring strength multiplier for agent nodes (1 = baseline).' }),
  physicsSlider({ key: 'repelK', subgroup: 'Core Forces', label: 'Repulsion', description: 'Node repulsion with LinLog Mode off.', macro: 'density', actsWhen: { ...HOOKE_ONLY, otherwise: 'No effect while LinLog Mode is on: use FA2 Scaling Ratio' } }),
  physicsSlider({ key: 'restLength', subgroup: 'Core Forces', label: 'Node Spacing', description: 'Spring rest length with LinLog Mode off. Small = dense, large = spread.', macro: 'density', actsWhen: { ...HOOKE_ONLY, otherwise: 'No effect while LinLog Mode is on: use FA2 Scaling Ratio' } }),
  physicsSlider({ key: 'centerGravityK', subgroup: 'Core Forces', label: 'Center Gravity', description: 'Uniform pull of every node toward the world origin — higher values pack the whole graph tighter around the centre. Distinct from Community Cohesion (Constraints), which pulls toward per-community centroids.', macro: 'density' }),
  physicsSlider({ key: 'gravity', subgroup: 'Core Forces', label: 'Gravity', description: 'Center-pull force — affects how loosely-connected nodes drift.' }),
  physicsSlider({ key: 'maxForce', subgroup: 'Core Forces', label: 'Max Force', description: 'Maximum force per node.' }),
  physicsSlider({ key: 'maxVelocity', subgroup: 'Core Forces', label: 'Max Velocity', description: 'Maximum node speed.' }),
  // Simulation
  { key: 'enabled', subgroup: 'Simulation', label: 'Physics Enabled', type: 'toggle', path: `${P}enabled`, description: 'Enable physics simulation' },
  { key: 'pauseOnEquilibrium', subgroup: 'Simulation', label: 'Rest When Settled', type: 'toggle', path: `${P}autoPause.pauseOnEquilibrium`, description: 'Once the layout has settled the server stops calculating it, which saves power and heat. It starts again when a node is taken hold of, or the graph or a force changes. Off: it goes on calculating' },
  { key: 'resetLayout', subgroup: 'Simulation', label: 'Reset Layout', type: 'action-button', action: 'reset_layout', description: 'Re-randomize all positions and reset physics to safe defaults — use when the graph has exploded or become unresponsive', scope: 'shared' },
  { key: 'autoBalance', subgroup: 'Simulation', label: 'Auto Balance', type: 'toggle', path: `${P}autoBalance`, description: 'Adaptive force balancing' },
  physicsSlider({ key: 'dt', subgroup: 'Simulation', label: 'Time Step', description: 'Simulation time step.' }),
  physicsSlider({ key: 'warmupIterations', subgroup: 'Simulation', label: 'Warmup Iterations', description: 'Initial stabilization iterations.' }),
  physicsSlider({ key: 'coolingRate', subgroup: 'Simulation', label: 'Cooling Rate', description: 'Simulated annealing rate.' }),
  physicsSlider({ key: 'globalSpeed', subgroup: 'Simulation', label: 'Global Speed', description: 'FA2 base integration speed.', macro: 'motion', actsWhen: { path: ADAPTIVE_SPEED_PATH, equals: true, otherwise: 'No effect while Adaptive Speed is off: use Damping' } }),
  physicsSlider({ key: 'damping', subgroup: 'Simulation', label: 'Damping', description: 'Velocity damping — lower = more energy, higher = faster settle.', macro: 'motion', actsWhen: { path: ADAPTIVE_SPEED_PATH, equals: false, otherwise: 'Adaptive Speed is on: used only while a node is held. Use Global Speed' } }),
  // Repulsion & Spacing
  physicsSlider({ key: 'maxRepulsionDist', subgroup: 'Repulsion & Spacing', label: 'Max Repulsion Dist', description: 'Maximum repulsion range — larger affects more distant nodes.' }),
  physicsSlider({ key: 'separationRadius', subgroup: 'Repulsion & Spacing', label: 'Separation Radius', description: 'Minimum node separation — tiny for dense, large for spacing.' }),
  physicsSlider({ key: 'repulsionSameDomain', subgroup: 'Repulsion & Spacing', label: 'Repulsion: Same Domain', description: 'Times Repulsion, for two nodes of one domain. Lower: each domain draws together into a tight cluster.', actsWhen: BY_DOMAIN }),
  physicsSlider({ key: 'repulsionCrossDomain', subgroup: 'Repulsion & Spacing', label: 'Repulsion: Different Domains', description: 'Times Repulsion, for two nodes of different domains. Higher: the domains move apart.', actsWhen: BY_DOMAIN }),
  physicsSlider({ key: 'repulsionOneWithoutDomain', subgroup: 'Repulsion & Spacing', label: 'Repulsion: One Without Domain', description: 'Times Repulsion, between a node with a domain and one without. Higher: nodes without a domain are pushed out of the clusters.', actsWhen: BY_DOMAIN }),
  physicsSlider({ key: 'repulsionBothWithoutDomain', subgroup: 'Repulsion & Spacing', label: 'Repulsion: Both Without Domain', description: 'Times Repulsion, for two nodes without a domain. Higher: they spread out among themselves.', actsWhen: BY_DOMAIN }),
  physicsSlider({ key: 'gridCellSize', subgroup: 'Repulsion & Spacing', label: 'Grid Cell Size', description: 'Spatial grid cell size — larger for spread-out graphs.' }),
  physicsSlider({ key: 'repulsionSofteningEpsilon', subgroup: 'Repulsion & Spacing', label: 'Repulsion Epsilon', description: 'Softening for close nodes.' }),
  // Bounds
  { key: 'enableBounds', subgroup: 'Bounds', label: 'Enable Bounds', type: 'toggle', path: `${P}enableBounds`, description: 'Constrain nodes to a bounding box' },
  physicsSlider({ key: 'boundsSize', subgroup: 'Bounds', label: 'Bounds Size', description: 'Half-extent of the soft bounding cube per axis — the graph settles within ~this radius (400 crushes a 10k-node graph against the walls).' }),
  physicsSlider({ key: 'boundaryDamping', subgroup: 'Bounds', label: 'Boundary Damping', description: 'Velocity damping when nodes approach boundary.' }),
  // Layout Forces
  { key: 'linLogMode', subgroup: 'Layout Forces', label: 'LinLog Mode', type: 'toggle', path: `${P}linLogMode`, description: 'Logarithmic attraction (modularity-preserving) vs linear Hooke springs' },
  physicsSlider({ key: 'scalingRatio', subgroup: 'Layout Forces', label: 'FA2 Scaling Ratio', description: 'ForceAtlas2 repulsion scaling — lower pulls linked nodes into tighter communities, higher spreads degree-heavy nodes apart (10 scatters the layout).', macro: 'density', actsWhen: { ...LIN_LOG_ONLY, otherwise: 'No effect while LinLog Mode is off: use Repulsion' } }),
  { key: 'adaptiveSpeed', subgroup: 'Layout Forces', label: 'Adaptive Speed', type: 'toggle', path: `${P}adaptiveSpeed`, description: 'Per-node adaptive convergence speed (reduces oscillation)' },
  physicsSlider({ key: 'ssspAlpha', subgroup: 'Layout Forces', label: 'SSSP Alpha', description: 'Single-source shortest-path force weighting.', actsWhen: { ...HOOKE_ONLY, otherwise: 'No effect while LinLog Mode is on' } }),
  physicsSlider({ key: 'axisCompressionZ', subgroup: 'Layout Forces', label: 'Z axis compression (1 = fully 3D)', description: 'Continuous Z-axis scale (1 = fully 3D). Lower values compress the graph toward the z=0 plane for disc-style layouts; 0.05 is nearly flat. Agents stay 3D as bridges.' }),
  { key: 'enableDualDiscLayout', subgroup: 'Layout Forces', label: 'Dual-disc layout', type: 'toggle', path: `${P}enableDualDiscLayout`, description: 'Shape each graph as a disc whose face points at the centre of the triangle the knowledge graph, ontology and memory cloud always sit on, rim-clamped around its own median (default off). Combine with Z axis compression for thin discs.' },
  physicsSlider({ key: 'dagBiasK', subgroup: 'Hierarchy' }),
  physicsSlider({ key: 'dagLevelDistance', subgroup: 'Hierarchy' }),
  physicsSlider({ key: 'planeBiasK', subgroup: 'Layout Forces', label: 'Plane Bias (type strata)', description: 'Strength of the plane spring force that stratifies nodes into parallel planes by type (0 = off).' }),
  physicsSlider({ key: 'planeSpacing', subgroup: 'Layout Forces', label: 'Plane Spacing', description: 'World-space gap between successive type planes.' }),
  physicsSlider({ key: 'layerBiasK', subgroup: 'Hierarchy' }),
  physicsSlider({ key: 'layerSpacing', subgroup: 'Hierarchy' }),
  // Constraints
  physicsSlider({ key: 'constraintRampFrames', subgroup: 'Constraints', label: 'Constraint Ramp', description: 'Frames over which ontology constraints ramp up after a change.' }),
  physicsSlider({ key: 'constraintMaxForcePerNode', subgroup: 'Constraints', label: 'Constraint Max Force', description: 'Per-node cap on ontology constraint forces.' }),
  { key: 'ontologyConstraintsEnabled', subgroup: 'Constraints', label: 'Reasoner Constraints', type: 'toggle', path: `${P}ontologyConstraintsEnabled`, description: 'Apply the reasoner-derived ontology constraints (subClassOf attraction, disjointWith separation, sameAs colocation) to the layout. Off removes them from the GPU at once and leaves user and analytics constraints in place; on re-applies the set from the last sync without re-reasoning. After a server restart of the physics actors there is no set to re-apply until the next sync (default on).' },
  physicsSlider({ key: 'ontologyConstraintStrength', subgroup: 'Constraints', label: 'Reasoner Constraint Strength', description: 'Weight on the reasoner-derived constraints, 0 to 1 (1.0 tends to collapse the graph into one dense cluster). Applied live; each change restarts the constraint ramp-in.' }),
  physicsSlider({ key: 'clusterStrength', subgroup: 'Constraints', label: 'Community Cohesion', description: 'Strength of the community-cohesion force — pulls each node toward the centroid of its community. 0 is off; raise it to pull communities together. The communities are found with the method and resolution below while the layout goes on.' }),
  { key: 'clusteringAlgorithm', subgroup: 'Constraints', label: 'Community Method', type: 'select', options: ['leiden', 'louvain'], path: `${P}clusteringAlgorithm`, description: 'Detector used to partition the graph into communities for the cohesion force. Leiden (default) refines its communities and finds slightly better ones; Louvain takes about half the time. Applied live.' },
  physicsSlider({ key: 'clusteringResolution', subgroup: 'Constraints', label: 'Community Resolution', description: 'Resolution of the community detection — higher splits the graph into more, smaller communities; lower merges into fewer, larger ones. Re-runs the detector live; the cohesion force then pulls toward the new centroids.' }),
  physicsSlider({ key: 'temperature', subgroup: 'Constraints', label: 'Temperature', description: 'Simulation temperature (energy) — higher = more movement.', macro: 'motion' }),
  // Layout mode: the stored physics.layoutMode (ADR-2140), in the server's LayoutMode names
  { key: 'layoutMode', subgroup: 'Layout', label: 'Layout Mode', type: 'select', options: LAYOUT_MODES, optionLabels: LAYOUT_MODE_LABELS, path: `${P}layoutMode`, description: 'How the graph is laid out. Force directed: links pull, nodes push apart. Hierarchical: layers along the links. Hierarchical (DAG): the same with defaults of its own; it does not run from left to right. Radial: rings. Type clustering: by node type. Spectral: by the overall shape of the links. Temporal: in depth, in the order of the nodes in the graph (it reads no dates). Clustered: communities packed on a sphere. In some modes a 0 in the layer, ring, spacing, centre gravity and cluster strength fields stands for the default of the mode.' },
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
