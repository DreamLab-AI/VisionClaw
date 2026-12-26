import React, { useRef, useMemo, useEffect, useState, useSyncExternalStore } from 'react';
import { useFrame, useThree } from '@react-three/fiber';
import * as THREE from 'three';
import { ConvexGeometry } from 'three/examples/jsm/geometries/ConvexGeometry.js';
import { nodeAnalyticsStore } from '../../analytics/store/nodeAnalyticsStore';
import { ANALYTICS_STRIDE, ANALYTICS_CLUSTER_OFFSET, ANALYTICS_COMMUNITY_OFFSET } from '../../analytics/analyticsLayout';
import { clusterColours, communityColours, GROUP_OTHER } from '../state/groupColours';
import { writeEmphasis } from '../explore/filterRegistry';
import { HIGHLIGHT_LEVEL_GREYED, HIGHLIGHT_SEARCH_HIT, highlightLevel, highlightMask } from '../state/highlightMask';
import { DEFAULT_CLUSTER_HULLS } from '../../../api/settings/defaults';
import {
  leadDomainLine, legendShowsCommunities, localCommunityCounts,
  partitionSignature, planCommunityLayers,
} from '../utils/communityLabels';
import { useCommunityLabels } from '../utils/useCommunityLabels';
import { hullCentre, keepHullPoints, type Point3 } from '../utils/hullOutliers';
import { hullEdges, type HullEdges } from '../utils/hullOutline';
import { createHullOutlineGeometry, createHullOutlineUniforms, createTslHullOutlineMaterial, OUTLINE_ATTRIBUTES } from '../../../rendering/materials/HullOutlineMaterial';
import { areaName, groupNames, type GroupName } from '../overview/groupNames';
import { useOverviewMaterial } from '../overview/useOverviewMaterial';

// ============================================================================
// Types
// ============================================================================

interface ClusterHullsProps {
  nodes: Array<{
    id: string;
    label?: string;
    metadata?: any;
    position?: { x: number; y: number; z: number };
  }>;
  nodePositionsRef: React.RefObject<Float32Array | null>;
  nodeIdToIndexMap: Map<string, number>;
  settings: any;
}

// ============================================================================
// Constants
// ============================================================================

const MIN_CLUSTER_SIZE = 4;
const TICK_INTERVAL = 30;
const BRIDGE_SOURCE = 'emph:community-bridges';

// Spatial-clustering target bucket count when no server cluster_id exists.
// Over-provisioned vs maxHulls so the N largest occupied cells are dense and
// well-separated; the long tail of sparse cells is dropped by MIN_CLUSTER_SIZE.
const SPATIAL_TARGET_CELLS = 96;

// ============================================================================
// Helpers
// ============================================================================

// ADR-031 D6: the label/domain cluster-key fabrication heuristic was removed.
// Hulls now group strictly by server-provided cluster_id; unclustered nodes
// get no hull. Colours come from the shared group rule (state/groupColours.ts).

/** Colours of the opt-in spatial-grid regions, by rank. */
const SPATIAL_COLORS = [
  '#4FC3F7', '#81C784', '#FFB74D', '#CE93D8', '#FFD54F',
  '#EF5350', '#4DB6AC', '#FF7043', '#78909C', '#AED581',
  '#F48FB1', '#80DEEA', '#FFCC80', '#B39DDB', '#A5D6A7',
  '#90CAF9', '#FFAB91', '#80CBC4', '#FFF176', '#E6EE9C',
];

interface HullGroup { kind: 'cluster' | 'community'; id: number }

/**
 * Hull colour of a cluster or community. Both groupings draw on one palette, so
 * a hull stays grey while the nodes are coloured by the other grouping: a blue
 * cluster around nodes of the blue community would claim they are the same.
 */
function hullColour({ kind, id }: HullGroup, colorScheme: string): string {
  if (colorScheme === (kind === 'cluster' ? 'community' : 'cluster')) return GROUP_OTHER;
  return (kind === 'cluster' ? clusterColours : communityColours).css(id);
}

/** Tests whether every node of a list is greyed out by the current filters. */
function allGreyedIn(nodeIdToIndexMap: ReadonlyMap<string, number>): (ids: readonly string[]) => boolean {
  const mask = highlightMask.getMask();
  return (ids) => ids.length > 0 && ids.every((id) => {
    const i = nodeIdToIndexMap.get(id);
    return i === undefined || i >= mask.length || highlightLevel(mask[i]) === HIGHLIGHT_LEVEL_GREYED;
  });
}

/** A greyed-out group keeps this much of its fill and no outline. */
const GREYED_FILL = 0.3;

interface ClusterPoint {
  id: string;
  x: number;
  y: number;
  z: number;
}

/**
 * Spatial grid clustering over the live node positions.
 *
 * When no server-side cluster_id is available, semantic-domain grouping is
 * useless for hulls: a domain (e.g. "AI") is a global tag whose members are
 * scattered across the entire disc, so its convex hull blankets the whole
 * population. The force-directed layout, however, already places densely
 * connected nodes near each other — spatial proximity IS the community
 * structure the user sees. Bucketing positions into a grid yields disjoint,
 * tight, non-overlapping clusters by construction.
 *
 * Grid resolution per axis is proportional to that axis's extent so an
 * anisotropic population (the disc spans z far wider than x/y) is subdivided
 * evenly in world space rather than by index, targeting ~targetCells buckets.
 */
function buildSpatialClusters(
  pts: ClusterPoint[],
  targetCells: number,
): Map<string, string[]> {
  const map = new Map<string, string[]>();
  if (pts.length === 0) return map;

  let minX = Infinity, minY = Infinity, minZ = Infinity;
  let maxX = -Infinity, maxY = -Infinity, maxZ = -Infinity;
  for (const p of pts) {
    if (p.x < minX) minX = p.x; if (p.x > maxX) maxX = p.x;
    if (p.y < minY) minY = p.y; if (p.y > maxY) maxY = p.y;
    if (p.z < minZ) minZ = p.z; if (p.z > maxZ) maxZ = p.z;
  }
  const ex = Math.max(maxX - minX, 1e-3);
  const ey = Math.max(maxY - minY, 1e-3);
  const ez = Math.max(maxZ - minZ, 1e-3);

  // Choose k so nx*ny*nz ≈ targetCells, with each nAxis ∝ axis extent.
  const k = Math.cbrt(targetCells / (ex * ey * ez));
  const nx = Math.max(1, Math.round(k * ex));
  const ny = Math.max(1, Math.round(k * ey));
  const nz = Math.max(1, Math.round(k * ez));
  const cellX = ex / nx;
  const cellY = ey / ny;
  const cellZ = ez / nz;

  for (const p of pts) {
    const ix = Math.min(nx - 1, Math.floor((p.x - minX) / cellX));
    const iy = Math.min(ny - 1, Math.floor((p.y - minY) / cellY));
    const iz = Math.min(nz - 1, Math.floor((p.z - minZ) / cellZ));
    const key = `sp-${ix}-${iy}-${iz}`;
    let arr = map.get(key);
    if (!arr) { arr = []; map.set(key, arr); }
    arr.push(p.id);
  }
  return map;
}

/**
 * Given a set of 3D points, compute padded points offset from centroid,
 * then return a ConvexGeometry. Returns null if fewer than MIN_CLUSTER_SIZE
 * valid points or the set stays degenerate.
 */
function buildHullGeometry(
  points: THREE.Vector3[],
  padding: number,
  slabThickness: number,
): ConvexGeometry | null {
  if (points.length < MIN_CLUSTER_SIZE) return null;

  // Centroid + radial padding (push points out so the hull breathes past nodes).
  const centroid = new THREE.Vector3();
  for (const p of points) centroid.add(p);
  centroid.divideScalar(points.length);

  const padded: THREE.Vector3[] = [];
  let minX = Infinity, minY = Infinity, minZ = Infinity;
  let maxX = -Infinity, maxY = -Infinity, maxZ = -Infinity;
  for (const p of points) {
    const q = new THREE.Vector3()
      .subVectors(p, centroid)
      .multiplyScalar(1 + padding)
      .add(centroid);
    padded.push(q);
    if (q.x < minX) minX = q.x; if (q.x > maxX) maxX = q.x;
    if (q.y < minY) minY = q.y; if (q.y > maxY) maxY = q.y;
    if (q.z < minZ) minZ = q.z; if (q.z > maxZ) maxZ = q.z;
  }

  // ConvexHull of a near-coplanar / near-collinear set is degenerate (throws or
  // yields a zero-volume sliver). Detect the THINNEST axis and, only if it's
  // flat relative to the other two, extrude along it by slabThickness. This
  // generalises the old z-only slab — the co-planar disc projection can leave
  // any axis as the degenerate one depending on view, not just z.
  const exts: Array<['x' | 'y' | 'z', number]> = [
    ['x', maxX - minX],
    ['y', maxY - minY],
    ['z', maxZ - minZ],
  ];
  exts.sort((a, b) => a[1] - b[1]);
  const [thinAxis, thinExt] = exts[0];
  const fatExt = exts[2][1];

  let hullPts = padded;
  if (thinExt < 0.05 * fatExt) {
    hullPts = [];
    for (const q of padded) {
      const a = q.clone();
      const b = q.clone();
      a[thinAxis] += slabThickness;
      b[thinAxis] -= slabThickness;
      hullPts.push(a, b);
    }
  }

  try {
    return new ConvexGeometry(hullPts);
  } catch {
    return null;
  }
}

// ============================================================================
// Component
// ============================================================================

/** Fill and outline each have a stored strength of their own. */
export const hullOpacities = (stored: { opacity?: number; outlineOpacity?: number } | undefined) => ({
  fill: stored?.opacity ?? DEFAULT_CLUSTER_HULLS.opacity,
  outline: stored?.outlineOpacity ?? DEFAULT_CLUSTER_HULLS.outlineOpacity,
});

export const ClusterHulls: React.FC<ClusterHullsProps> = ({
  nodes,
  nodePositionsRef,
  nodeIdToIndexMap,
  settings,
}) => {
  const groupRef = useRef<THREE.Group>(null);
  const frameCounter = useRef(0);
  const [tick, setTick] = useState(0);
  const analyticsRef = useRef<Float32Array | null>(null);
  const labelsEnabled = settings?.visualisation?.clusterHulls?.labelsEnabled ?? true;
  const bridgesEnabled = settings?.visualisation?.clusterHulls?.bridgesEnabled ?? false;

  // ---- Early exit if feature is disabled ----
  // ADR-2189 merge A: hulls follow visualisation.clusterHulls.enabled only
  // (Show Clusters is retired; colour by cluster is the colour scheme).
  const colorScheme = String(settings?.visualisation?.graphs?.knowledge?.nodes?.colorScheme ?? 'type');
  const clusterHullsEnabled = settings?.visualisation?.clusterHulls?.enabled;
  const enabled = clusterHullsEnabled;
  const { fill: opacity, outline: outlineOpacity } = hullOpacities(settings?.visualisation?.clusterHulls);
  const padding = settings?.visualisation?.clusterHulls?.padding ?? DEFAULT_CLUSTER_HULLS.padding;
  const maxHulls = settings?.visualisation?.clusterHulls?.maxHulls ?? DEFAULT_CLUSTER_HULLS.maxHulls;
  // Z half-thickness of each hull slab. After the disc projection flattens z to
  // ~3%, a cluster's points are near-coplanar; a 3D ConvexGeometry of coplanar
  // points is degenerate. Extruding ±slabThickness gives the hull real volume.
  const slabThickness = settings?.visualisation?.clusterHulls?.slabThickness ?? DEFAULT_CLUSTER_HULLS.slabThickness;

  // ---- Increment tick every TICK_INTERVAL frames and refresh analytics ----
  // Pull the per-node analytics buffer (cluster_id at stride 0) from the
  // main-thread analytics store (ADR-03 D7 "Phase 5"). The store is fed from
  // the V3 binary protocol: POST /api/analytics/clustering/run populates
  // server-side node_analytics, whose cluster_id rides every position frame at
  // wire offset 36. With no clustering run the store returns null and
  // getClusterKey falls back to domain heuristics.
  useFrame(() => {
    frameCounter.current += 1;
    // The first buffer is taken at once, as the node encoding does; then on the tick.
    const first = analyticsRef.current ? null : nodeAnalyticsStore.getIndexedBuffer(nodeIdToIndexMap);
    if (first || frameCounter.current >= TICK_INTERVAL) {
      frameCounter.current = 0;
      const buf = first ?? nodeAnalyticsStore.getIndexedBuffer(nodeIdToIndexMap);
      if (buf) analyticsRef.current = buf;
      setTick((t) => t + 1);
    }
  });

  // ---- ADR-2206: community counts the client holds, and the label fetch ----
  const localCounts = useMemo(() => {
    const a = analyticsRef.current;
    if (!a) return new Map<number, number>();
    return localCommunityCounts(nodes.length, (i) => {
      const idx = nodeIdToIndexMap.get(nodes[i].id);
      return idx === undefined ? 0 : a[idx * ANALYTICS_STRIDE + ANALYTICS_COMMUNITY_OFFSET];
    });
    // tick drives periodic recomputation (analyticsRef is a ref)
  }, [nodes, nodeIdToIndexMap, tick]);

  const signature = useMemo(() => partitionSignature(localCounts), [localCounts]);
  const labels = useCommunityLabels(!!enabled, signature);

  const layers = useMemo(() => {
    const a = analyticsRef.current;
    const byId = new Map<number, number>();
    if (a) {
      for (const n of nodes) {
        const idx = nodeIdToIndexMap.get(n.id);
        if (idx !== undefined) byId.set(Number(n.id), a[idx * ANALYTICS_STRIDE + ANALYTICS_COMMUNITY_OFFSET]);
      }
    }
    return planCommunityLayers(labels, { communityOf: (id) => byId.get(id), counts: localCounts });
  }, [labels, localCounts, nodes, nodeIdToIndexMap]);

  // ---- Group nodes into clusters ----
  // ADR-031 D6: the hull layer renders ONLY server-provided clusters by default.
  //   1. Server cluster_id (Louvain) — drawn for nodes with a real (>0) cluster_id.
  //      Nodes the server left unclustered are NOT fabricated into label/spatial
  //      hulls — that masking is exactly what D6 removes.
  //   2. Spatial-grid fallback — opt-in only (clusterHulls.spatialFallback,
  //      default off). When the server sends no clusters and the fallback is off,
  //      the layer renders nothing (explicit empty state), never fabricated hulls.
  const clusterMap = useMemo(() => {
    const analytics = analyticsRef.current;
    const positions = nodePositionsRef.current;

    // Detect which server signals are present (stride ANALYTICS_STRIDE).
    // cluster_id (DBSCAN/k-means) is the preferred grouping; community_id
    // (Louvain) is the fallback when no DBSCAN run has populated cluster_id.
    let hasClusterId = false;
    let hasCommunityId = false;
    if (analytics) {
      for (const idx of nodeIdToIndexMap.values()) {
        const a = idx * ANALYTICS_STRIDE;
        if (analytics[a + ANALYTICS_CLUSTER_OFFSET] > 0) hasClusterId = true;
        if (analytics[a + ANALYTICS_COMMUNITY_OFFSET] > 0) hasCommunityId = true;
        if (hasClusterId) break; // cluster_id wins outright; stop early
      }
    }

    const map = new Map<string, string[]>();
    const groupByKey = new Map<string, HullGroup>();

    if (hasClusterId) {
      // Group ONLY nodes the server actually clustered (cluster_id > 0). The
      // domain/label heuristics in getClusterKey are not used to fabricate hulls
      // for the unclustered remainder.
      for (let ni = 0; ni < nodes.length; ni++) {
        const node = nodes[ni];
        const nodeIndex = nodeIdToIndexMap.get(node.id);
        if (nodeIndex === undefined) continue;
        const clusterId = analytics![nodeIndex * ANALYTICS_STRIDE + ANALYTICS_CLUSTER_OFFSET];
        if (!(clusterId > 0)) continue;
        const key = `cluster-${clusterId}`;
        let arr = map.get(key);
        if (!arr) { arr = []; map.set(key, arr); groupByKey.set(key, { kind: 'cluster', id: clusterId }); }
        arr.push(node.id);
      }
      return { map, groupByKey };
    }

    // ADR-2206: community hulls draw CORE members only (the server's `coreIds`),
    // coloured by the run-independent stableId. Server cluster_id still wins above;
    // the all-member community hull below stays an opt-in legacy tier.
    if (layers.hulls.length > 0) {
      for (const e of layers.hulls) {
        const key = `community-core-${e.communityId}`;
        map.set(key, e.coreIds.map(String));
        groupByKey.set(key, { kind: 'community', id: e.communityId });
      }
      return { map, groupByKey };
    }

    // ADR-031 D6: no DBSCAN cluster_id, but the live graph carries Louvain
    // community_id. Community_id is real server structure, but Louvain optimises
    // graph modularity, not spatial locality — a community's members scatter
    // across the disc, so its convex hull blankets the whole graph and the
    // hulls overlap into an uninspectable blob. So community hulls are an opt-in
    // tier (default off), same as the fabricated spatial fallback; the honest
    // default community signal is per-node colour (colorScheme: 'community').
    // Cluster hulls (DBSCAN, spatially compact) remain default-on above.
    const communityFallback = settings?.visualisation?.clusterHulls?.communityFallback === true;
    if (hasCommunityId && communityFallback) {
      for (let ni = 0; ni < nodes.length; ni++) {
        const node = nodes[ni];
        const nodeIndex = nodeIdToIndexMap.get(node.id);
        if (nodeIndex === undefined) continue;
        const communityId = analytics![nodeIndex * ANALYTICS_STRIDE + ANALYTICS_COMMUNITY_OFFSET];
        if (!(communityId > 0)) continue;
        const key = `community-${communityId}`;
        let arr = map.get(key);
        if (!arr) { arr = []; map.set(key, arr); groupByKey.set(key, { kind: 'community', id: communityId }); }
        arr.push(node.id);
      }
      return { map, groupByKey };
    }

    // No server clusters. The JS spatial-grid heuristic fabricates clusters and
    // masks missing server data, so it is opt-in (default off). When off, return
    // an empty map → the layer shows nothing.
    const spatialFallback = settings?.visualisation?.clusterHulls?.spatialFallback === true;
    if (!spatialFallback || !positions) return { map, groupByKey };

    const pts: ClusterPoint[] = [];
    for (let ni = 0; ni < nodes.length; ni++) {
      const node = nodes[ni];
      const idx = nodeIdToIndexMap.get(node.id);
      if (idx === undefined) continue;
      const base = idx * 3;
      if (base + 2 >= positions.length) continue;
      const x = positions[base], y = positions[base + 1], z = positions[base + 2];
      if (Number.isNaN(x) || Number.isNaN(y) || Number.isNaN(z)) continue;
      pts.push({ id: node.id, x, y, z });
    }
    // Spatial clusters carry no semantic key; hullEntries colours them by rank.
    return { map: buildSpatialClusters(pts, SPATIAL_TARGET_CELLS), groupByKey };
    // Deps intentionally narrowed; react-hooks/exhaustive-deps is not enforced in this config.
  }, [nodes, nodeIdToIndexMap, nodePositionsRef, tick, settings?.visualisation?.clusterHulls?.spatialFallback, settings?.visualisation?.clusterHulls?.communityFallback, layers]);

  // ---- Build hull geometries from current positions ----
  const hullEntries = useMemo(() => {
    if (!enabled) return [];

    const positions = nodePositionsRef.current;
    if (!positions) return [];

    const { map, groupByKey } = clusterMap;
    const allGreyed = allGreyedIn(nodeIdToIndexMap);
    const entries: Array<{
      key: string;
      /** The server group, or null for a spatial region coloured by `rank`. */
      group: HullGroup | null;
      rank: number;
      /** Every member is greyed out by a filter: the hull steps back with them. */
      greyed: boolean;
      geometry: ConvexGeometry;
      edges: HullEdges;
    }> = [];

    // Rank clusters by node count and keep only the N largest, so the dense
    // tail of tiny communities doesn't bury the graph in overlapping hulls.
    const ranked = Array.from(map.entries())
      .filter(([, nodeIds]) => nodeIds.length >= MIN_CLUSTER_SIZE)
      .sort((a, b) => b[1].length - a[1].length)
      .slice(0, maxHulls);

    let rank = 0;
    for (const [key, nodeIds] of ranked) {
      const raw: Point3[] = [];

      for (const id of nodeIds) {
        const idx = nodeIdToIndexMap.get(id);
        if (idx === undefined) continue;

        const base = idx * 3;
        if (base + 2 >= positions.length) continue;

        raw.push([positions[base], positions[base + 1], positions[base + 2]]);
      }

      // A few members in another body of the display must not stretch the hull
      // across the scene: keep the members within the community's own spread.
      const points = keepHullPoints(raw).map(([x, y, z]) => new THREE.Vector3(x, y, z));

      const geometry = buildHullGeometry(points, padding, slabThickness);
      if (geometry) {
        entries.push({ key, group: groupByKey.get(key) ?? null, rank, greyed: allGreyed(nodeIds), geometry, edges: hullEdges(geometry) });
      }
      rank++;
    }

    return entries;
    // tick drives periodic recomputation
    // Deps intentionally narrowed; react-hooks/exhaustive-deps is not enforced in this config.
  }, [enabled, clusterMap, nodeIdToIndexMap, nodePositionsRef, padding, maxHulls, slabThickness, tick]);

  // ---- Cleanup previous geometries when entries change ----
  const prevGeometries = useRef<THREE.BufferGeometry[]>([]);
  useEffect(() => {
    prevGeometries.current = hullEntries.map((e) => e.geometry);
    return () => {
      for (const geo of prevGeometries.current) {
        geo.dispose();
      }
    };
  }, [hullEntries]);

  // ---- ADR-2206: label anchors (core centroid for hulls, member centroid for chips) ----
  const labelAnchors = useMemo(() => {
    if (!enabled || !labelsEnabled) return [] as Array<{ id: number; text: string; domain: string; size: number; at: Point3 }>;
    const positions = nodePositionsRef.current;
    if (!positions || layers.stale > 0 && layers.hulls.length + layers.chips.length === 0) return [];
    const members = new Map<number, string[]>();
    const chipIds = new Set(layers.chips.map((c) => c.communityId));
    const a = analyticsRef.current;
    if (a && chipIds.size > 0) {
      for (const n of nodes) {
        const idx = nodeIdToIndexMap.get(n.id);
        if (idx === undefined) continue;
        const c = a[idx * ANALYTICS_STRIDE + ANALYTICS_COMMUNITY_OFFSET];
        if (chipIds.has(c)) { const arr = members.get(c); if (arr) arr.push(n.id); else members.set(c, [n.id]); }
      }
    }
    const allGreyed = allGreyedIn(nodeIdToIndexMap);
    const out: Array<{ id: number; text: string; domain: string; size: number; at: Point3 }> = [];
    for (const e of [...layers.hulls, ...layers.chips]) {
      if (!e.label) continue;
      const ids = e.hasHull && e.coreIds.length > 0 ? e.coreIds.map(String) : (members.get(e.communityId) ?? []);
      if (allGreyed(ids)) continue;
      const pts: Point3[] = [];
      for (const id of ids) {
        const idx = nodeIdToIndexMap.get(id);
        if (idx === undefined) continue;
        const b = idx * 3;
        if (b + 2 < positions.length) pts.push([positions[b], positions[b + 1], positions[b + 2]]);
      }
      const at = hullCentre(pts);
      if (at) out.push({ id: e.communityId, text: e.label, domain: leadDomainLine(e), size: e.size, at });
    }
    return out.sort((p, q) => q.size - p.size);
    // tick drives periodic recomputation
  }, [enabled, labelsEnabled, layers, nodes, nodeIdToIndexMap, nodePositionsRef, tick]);

  // ---- ADR-2206: bridges = wire members of a hulled community outside its core ----
  // Keyed on the id set itself so an unchanged set is a no-op write, and cleared
  // only on disable or unmount, never between ticks.
  const bridgeIds = useMemo(() => {
    const a = analyticsRef.current;
    if (!enabled || !bridgesEnabled || !a) return [] as string[];
    const core = new Map<number, Set<string>>();
    for (const e of layers.hulls) core.set(e.communityId, new Set(e.coreIds.map(String)));
    const ids: string[] = [];
    for (const n of nodes) {
      const idx = nodeIdToIndexMap.get(n.id);
      if (idx === undefined) continue;
      const set = core.get(a[idx * ANALYTICS_STRIDE + ANALYTICS_COMMUNITY_OFFSET]);
      if (set && !set.has(String(n.id))) ids.push(String(n.id));
    }
    return ids;
    // tick drives periodic recomputation
  }, [enabled, bridgesEnabled, layers, nodes, nodeIdToIndexMap, tick]);
  const bridgeKey = bridgeIds.join(',');
  useEffect(() => {
    writeEmphasis(BRIDGE_SOURCE, HIGHLIGHT_SEARCH_HIT, bridgeIds.length ? bridgeIds : null);
  }, [bridgeKey]); // eslint-disable-line react-hooks/exhaustive-deps
  useEffect(() => () => { writeEmphasis(BRIDGE_SOURCE, HIGHLIGHT_SEARCH_HIT, null); }, []);

  // Colours are read at render, so a hull never keeps one that the rule has moved on from.
  const colourVersion = useSyncExternalStore(subscribeGroupColours, groupColourVersion);
  const hulls = useMemo(() => hullEntries.map((h) => ({
    ...h, color: h.group ? hullColour(h.group, colorScheme) : SPATIAL_COLORS[h.rank % SPATIAL_COLORS.length],
  })), [hullEntries, colorScheme, colourVersion]); // eslint-disable-line react-hooks/exhaustive-deps

  // Names are drawn by the label pass, inside its collision grid.
  const domainsInLegend = legendShowsCommunities(settings?.visualisation);
  useEffect(() => {
    groupNames.set(labelAnchors.map(({ id, text, domain, at }): GroupName => ({
      id, text: areaName(text), detail: domainsInLegend ? undefined : domain || undefined, color: communityColours.nameCss(id), x: at[0], y: at[1], z: at[2],
    })));
  }, [labelAnchors, domainsInLegend, colourVersion]);
  useEffect(() => () => { groupNames.set([]); }, []);

  if (!enabled) return null;

  // No renderOrder on the group: three sorts by the group's order first, which
  // put the hulls over every label.
  return (
    <group ref={groupRef}>
      {hulls.map(({ key, color, geometry, greyed }) => (
        <mesh key={`hull-${key}`} geometry={geometry} renderOrder={1}>
          {/* One layer of fill: the far side of the hull would double it. */}
          <meshBasicMaterial
            color={color}
            transparent={true}
            opacity={greyed ? opacity * GREYED_FILL : opacity}
            side={THREE.FrontSide}
            depthWrite={false}
          />
        </mesh>
      ))}
      <HullOutlines hulls={hulls} opacity={outlineOpacity} />
    </group>
  );
};

const subscribeGroupColours = (fn: () => void): (() => void) => {
  const offs = [communityColours.subscribe(fn), clusterColours.subscribe(fn)];
  return () => offs.forEach((off) => off());
};
const groupColourVersion = (): number => communityColours.version + clusterColours.version;

const _outlineColour = new THREE.Color();

/** The silhouettes of all hulls, one draw. */
const HullOutlines: React.FC<{ hulls: ReadonlyArray<{ edges: HullEdges; color: string; greyed: boolean }>; opacity: number }> = ({ hulls, opacity }) => {
  const { size, camera } = useThree();
  const needed = hulls.reduce((n, h) => n + (h.greyed ? 0 : h.edges.count), 0);
  // Grow in powers of two: the material binds to the geometry, so a new geometry means a new shader.
  const grown = useRef(1024);
  while (grown.current < needed) grown.current *= 2;
  const capacity = grown.current;
  const geometry = useMemo(() => createHullOutlineGeometry(capacity), [capacity]);
  useEffect(() => () => geometry.dispose(), [geometry]);
  const uniforms = useMemo(createHullOutlineUniforms, []);
  // A failed build is only logged: the fill still shows where each community is.
  const material = useOverviewMaterial(geometry, uniforms, createTslHullOutlineMaterial);

  const mesh = useMemo(() => {
    if (!material) return null;
    const m = new THREE.Mesh(geometry, material);
    m.name = 'hull-outlines';
    m.frustumCulled = false; // the vertices live in instance attributes
    m.renderOrder = 2;
    m.raycast = () => {};
    return m;
  }, [geometry, material]);

  useEffect(() => {
    const [a, b, n1, n2, colour] = OUTLINE_ATTRIBUTES.map((n) => geometry.getAttribute(n) as THREE.InstancedBufferAttribute);
    let k = 0;
    for (const h of hulls) {
      if (h.greyed) continue;
      (a.array as Float32Array).set(h.edges.a, k * 3);
      (b.array as Float32Array).set(h.edges.b, k * 3);
      (n1.array as Float32Array).set(h.edges.n1, k * 3);
      (n2.array as Float32Array).set(h.edges.n2, k * 3);
      _outlineColour.set(h.color);
      for (let i = 0; i < h.edges.count; i++) _outlineColour.toArray(colour.array as Float32Array, (k + i) * 3);
      k += h.edges.count;
    }
    for (const attr of [a, b, n1, n2, colour]) attr.needsUpdate = true;
    geometry.instanceCount = k;
  }, [geometry, hulls]);

  useFrame(() => {
    uniforms.uResolution.value.set(size.width, size.height);
    uniforms.uNear.value = (camera as THREE.PerspectiveCamera).near ?? 0.1;
    uniforms.uOpacity.value = opacity;
  });

  return mesh ? <primitive object={mesh} /> : null;
};
