import type { GraphVisualMode } from '../hooks/useGraphVisualState';
import type { Node as GraphNode } from '../managers/graphDataManager';
import type { GraphTypeVisualsSettings, NodeSettings } from '../../settings/config/settings';
import { spritePopulation } from '../overview/gemLod';
import { DEFAULT_GRAPH_TYPE_VISUALS, DEFAULT_NODES_SETTINGS } from '../../../api/settings/defaults';

// The shipped defaults, for when settings are not loaded yet or a field is missing.
const KG_DEFAULTS = DEFAULT_GRAPH_TYPE_VISUALS.knowledgeGraph;
// Ontology coefficients. The ontology branch is now feature-driven (no global
// multiplier): scale is composed from real, available signals.
//   - connectionInfluence  → weight on sqrt(degree); degree is universal (works
//                            for owl_class which carries no file_size).
//   - sizeInfluence        → weight on log(file_size+1) volume term (page /
//                            ontology_node only; absent for owl_class).
//   - hierarchyScaleFactor → optional depth refinement (only applied when depth>0).
//   - instanceCountInfluence → optional refinement (only applied when ic>0).
//   - minScale             → floor on the depth refinement factor.
const ONTO_DEFAULTS = {
  hierarchyScaleFactor: 0.15,
  minScale: DEFAULT_GRAPH_TYPE_VISUALS.ontology.minScale,
  instanceCountInfluence: 0.1,
  connectionInfluence: 0.8,
  sizeInfluence: 0.9,
};
const AGENT_DEFAULTS = { workloadInfluence: 0.3, tokenRateInfluence: 100, tokenRateCap: 0.5 };

/**
 * Compute visual scale for a graph node based on its metadata and the active graph mode.
 *
 * Single source of truth for node scaling — both GemNodes (instanced mesh)
 * and GraphManager (edge offset computation) must call this function to stay in sync.
 *
 * Scaling parameters are read from `graphTypeVisuals` settings with hardcoded
 * fallback defaults that preserve the original visual behavior.
 */
export const computeNodeScale = (
  node: GraphNode,
  connectionCountMap: Map<string, number>,
  graphMode: GraphVisualMode,
  hierarchyMap?: Map<string, any>,
  visuals?: GraphTypeVisualsSettings,
): number => {
  const base = node.metadata?.size || 1.0;
  const id = String(node.id);

  if (graphMode === 'ontology') {
    // Feature-driven ontology scale — no global multiplier. Size is composed
    // from real signals present in this dataset, in priority order:
    //   base(1)
    //   + sqrt(degree)   * connInfluence   (universal — every node has a degree)
    //   + log(fileSize+1)* sizeInfluence   (page / ontology_node carry file_size)
    // then optionally refined (multiplicatively) by depth and instanceCount when
    // those signals are actually present (>0).
    const cfg = visuals?.ontology;
    const connInfl = (cfg as { connectionInfluence?: number } | undefined)?.connectionInfluence
      ?? ONTO_DEFAULTS.connectionInfluence;
    const sizeInfl = (cfg as { sizeInfluence?: number } | undefined)?.sizeInfluence
      ?? ONTO_DEFAULTS.sizeInfluence;
    const hsFactor = cfg?.hierarchyScaleFactor ?? ONTO_DEFAULTS.hierarchyScaleFactor;
    const minS = cfg?.minScale ?? ONTO_DEFAULTS.minScale;
    const icInfluence = cfg?.instanceCountInfluence ?? ONTO_DEFAULTS.instanceCountInfluence;

    // (b) connection degree — always available, universal.
    const degree = connectionCountMap.get(id) || 0;
    // (a) file_size — backend emits a byte-count string for page / ontology_node.
    const fileSizeRaw = node.metadata?.file_size;
    const fileSize = fileSizeRaw != null ? parseInt(String(fileSizeRaw), 10) : 0;
    const fileSizeTerm = fileSize > 0 ? Math.log(fileSize + 1) * sizeInfl : 0;

    // Core feature-driven size: base + degree term + volume term.
    let scale = base + Math.sqrt(degree) * connInfl + fileSizeTerm;

    // (c) optional refinements — only when the signal is actually present.
    const depth = hierarchyMap?.get(id)?.depth ?? (node.metadata?.depth ?? 0);
    if (depth > 0) scale *= Math.max(minS, 1.0 - depth * hsFactor);
    const ic = parseInt(node.metadata?.instanceCount || '0', 10);
    if (ic > 0) scale *= (1 + Math.log(ic + 1) * icInfluence);

    return scale;
  }

  if (graphMode === 'agent') {
    const cfg = visuals?.agent;
    const w = node.metadata?.workload ?? 0;
    const t = node.metadata?.tokenRate ?? 0;
    const wInfluence = cfg?.workloadInfluence ?? AGENT_DEFAULTS.workloadInfluence;
    const tDivisor = cfg?.tokenRateInfluence ?? AGENT_DEFAULTS.tokenRateInfluence;
    const tCap = cfg?.tokenRateCap ?? AGENT_DEFAULTS.tokenRateCap;
    return base * (1 + w * wInfluence + Math.min(t / tDivisor, tCap));
  }

  // Knowledge graph (default)
  // Scaling uses sqrt for stronger size distinction between hubs and leaves:
  //   degree 1 → 1.4, degree 10 → 2.3, degree 50 → 3.8, degree 149 → 5.9
  const cfg = visuals?.knowledgeGraph;
  const auth = node.metadata?.authority ?? node.metadata?.authorityScore ?? 0;
  const cc = connectionCountMap.get(id) || 0;
  const connInfl = cfg?.connectionInfluence ?? KG_DEFAULTS.connectionInfluence;
  const authFactor = cfg?.authorityScaleFactor ?? KG_DEFAULTS.authorityScaleFactor;
  return base * (1 + Math.sqrt(cc) * connInfl) * (1 + auth * authFactor);
};

/**
 * The stored sizes of ontology and agent nodes. Both are the world size of the smallest one; which
 * of them acts depends on the graph, because the largest set is sized by its links, as knowledge
 * nodes are, and the others by links and content.
 */
export interface NodeSizes {
  /** `nodes.nodeSize`: for a population that is not the largest set. */
  shared: number;
  /** `nodes.largestSetSize`: for the one that is. */
  largestSet: number;
  /** The largest set of the whole graph (`largestSetOf`), or null. */
  largestMode: GraphVisualMode | null;
}

export const nodeSizesOf = (
  nodes: Pick<Partial<NodeSettings>, 'nodeSize' | 'largestSetSize'> | undefined,
  largestMode: GraphVisualMode | null,
): NodeSizes => ({
  shared: nodes?.nodeSize ?? DEFAULT_NODES_SETTINGS.nodeSize,
  largestSet: nodes?.largestSetSize ?? DEFAULT_NODES_SETTINGS.largestSetSize,
  largestMode,
});

/**
 * The largest set of the whole graph, by the rule that picks the set drawn as dots. Taken from
 * every node delivered, not from those shown, so that a filter never resizes what stays.
 */
export const largestSetOf = (modes: ReadonlyMap<string, GraphVisualMode>): GraphVisualMode | null => {
  const counts = { knowledge_graph: 0, ontology: 0, agent: 0 };
  for (const mode of modes.values()) counts[mode]++;
  return spritePopulation([
    { mode: 'knowledge_graph', count: counts.knowledge_graph },
    { mode: 'ontology', count: counts.ontology },
    { mode: 'agent', count: counts.agent },
  ]);
};

/** The stored size that acts for a population. */
export const nodeSizeOf = (
  mode: GraphVisualMode, visuals: GraphTypeVisualsSettings | undefined, sizes: NodeSizes,
): number => {
  if (mode === 'knowledge_graph') return visuals?.knowledgeGraph?.nodeSize ?? KG_DEFAULTS.nodeSize;
  return mode === sizes.largestMode ? sizes.largestSet : sizes.shared;
};

/**
 * World-unit scale of a node, for its gem, its dot, the ends of its edges and its label alike:
 * `computeNodeScale` times the stored size that acts.
 */
export const nodeWorldScale = (
  node: GraphNode,
  connectionCountMap: Map<string, number>,
  graphMode: GraphVisualMode,
  hierarchyMap: Map<string, any> | undefined,
  visuals: GraphTypeVisualsSettings | undefined,
  sizes: NodeSizes,
): number => {
  const formula = graphMode === sizes.largestMode ? 'knowledge_graph' : graphMode;
  return computeNodeScale(node, connectionCountMap, formula, hierarchyMap, visuals) * nodeSizeOf(graphMode, visuals, sizes);
};
