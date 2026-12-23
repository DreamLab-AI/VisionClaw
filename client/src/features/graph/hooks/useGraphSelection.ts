/**
 * useGraphSelection — selection state, camera fly-to, and search/deselect event wiring.
 *
 * Extracted from GraphManager.tsx (Phase B1 modularisation).
 */
import { useState, useEffect, useMemo, useRef, useCallback } from 'react'
import * as THREE from 'three'
import type { GraphData, Node as GraphNode } from '../managers/graphDataManager'
import {
  highlightMask as sharedMask, type HighlightMask,
  HIGHLIGHT_SELECTED, HIGHLIGHT_FOCUS_NEIGHBOUR, HIGHLIGHT_SEARCH_HIT, HIGHLIGHT_FILTERED_OUT,
} from '../state/highlightMask'
import { SOURCE, showPathNodes, writeEmphasis } from '../explore/filterRegistry'
import { heldSelection, releaseView, trackSelection } from '../state/heldView'
import { exploreStore as sharedExploreStore, type ExploreStore } from '../explore/exploreStore'
import { useNodePaths } from '../paths/useNodePaths'
import { pathNodeIds, type NodePath } from '../paths/pathStore'
import { buildEdgesByNode, buildNodeById, connectionsOf, neighbourIds, type GraphIndex } from '../utils/graphIndex'
import { createSettleTrigger, fitPosePoints, FOCUS_LABEL_ROOM, neighbourhoodPoints, unoccludedRect } from '../utils/sceneFitBounds'
import { occluderKey, occluderRects } from '../utils/sceneOccluders'

/** How long after a selection its framing still answers to panels that open, close or grow. */
const FOCUS_FOLLOW_MS = 4000
const FOCUS_POLL_MS = 100
const FOCUS_SETTLE_MS = 250

export interface GraphSelectionOptions {
  graphData: GraphData
  nodeIdToIndexMap: Map<string, number>
  nodePositionsRef: React.MutableRefObject<Float32Array | null>
  connectionCountMap: Map<string, number>
  camera: THREE.Camera
  /** The canvas element: the selection is framed in the part of it no panel covers. */
  canvas?: HTMLElement
  /** The highlight mask to emphasise on (tests inject their own). */
  mask?: HighlightMask
  /** The explore store whose widgets reflect the selection (ADR-2185 D3). */
  explore?: ExploreStore
}

/**
 * Every node whose label matches a search query, by the same three tiers the
 * fly-to target is chosen with (prefix, substring, all words). Tiers are unioned,
 * so the emphasis shows every hit, not only the one the camera flies to.
 */
export function searchHitIds(nodes: readonly GraphNode[], query: string): string[] {
  const lq = query.trim().toLowerCase()
  if (!lq) return []
  const words = lq.includes(' ') ? lq.split(/\s+/).filter(w => w.length > 1) : []
  const hits: string[] = []
  for (const n of nodes) {
    const label = (n.label || '').toLowerCase()
    if (label.includes(lq) || (words.length > 0 && words.every(w => label.includes(w)))) hits.push(String(n.id))
  }
  return hits
}

export interface GraphSelectionReturn {
  selectedNodeId: string | null
  setSelectedNodeId: React.Dispatch<React.SetStateAction<string | null>>
  /** Camera destination for the eased fly-to: the selection and its neighbours in the free part of the canvas. */
  flyToTargetRef: React.MutableRefObject<THREE.Vector3 | null>
  /** The point the camera + controls should look at during the fly-to. */
  flyToLookAtRef: React.MutableRefObject<THREE.Vector3 | null>
  flyToProgressRef: React.MutableRefObject<number>
  /** The path being shown to the selected node, if any. */
  path: NodePath | null
  /** Call every frame: frames the selection again when the panels around it have changed. */
  tickFocus: (nowMs: number) => void
  /** The user or a fit took the camera: leave the selection's framing alone. */
  endFocus: () => void
}

/**
 * Camera standoff distance scaled by a node's apparent visual size. Bigger nodes
 * (more connections / larger metadata.size) get a proportionally larger standoff
 * so the framing is consistent regardless of node scale. Bounded to a sane
 * world-unit range. Mirrors the KG scaling shape (base + sqrt(degree)) without
 * pulling the full computeNodeScale dependency graph into the selection hook.
 */
function computeStandoff(node: GraphNode, degree: number): number {
  const sizeHint = Number(node.metadata?.size) || 1
  const scale = Math.max(1, sizeHint + Math.sqrt(Math.max(0, degree)) * 0.8)
  return Math.min(120, Math.max(14, scale * 6))
}

/**
 * Extract ADR-049 assertion-version attribution from node metadata, tolerating
 * both camelCase and the backend snake_case. Returns undefined unless the core
 * identity fields (agent did + activity URN) are present, so provenance-less
 * nodes dispatch no attribution. The agent identity is the authenticated
 * principal recorded server-side; the client never synthesises it.
 */
function extractAttribution(
  metadata: Record<string, any> | undefined
): { didNostr: string; activityUrn: string; generatedAtTime: string; signatureValid: boolean } | undefined {
  if (!metadata) return undefined
  const didNostr = metadata.didNostr ?? metadata.did_nostr ?? metadata.agentDid ?? metadata.agent_did
  const activityUrn = metadata.activityUrn ?? metadata.activity_urn
  if (typeof didNostr !== 'string' || typeof activityUrn !== 'string') return undefined
  const generatedAtTime =
    metadata.generatedAtTime ?? metadata.generated_at_time ?? metadata.generatedAt ?? ''
  const signatureValid =
    metadata.signatureValid ?? metadata.signature_valid ?? false
  return {
    didNostr,
    activityUrn,
    generatedAtTime: String(generatedAtTime),
    signatureValid: Boolean(signatureValid),
  }
}

/** The page's vault identity; both spellings are on the wire (restClient.ts). */
function pageIdFrom(node: GraphNode): string | undefined {
  const n = node as { metadataId?: string; metadata_id?: string }
  return n.metadataId ?? n.metadata_id
}

export function useGraphSelection(opts: GraphSelectionOptions): GraphSelectionReturn {
  const { graphData, nodeIdToIndexMap, nodePositionsRef, connectionCountMap, camera, canvas } = opts
  const mask = opts.mask ?? sharedMask
  const explore = opts.explore ?? sharedExploreStore

  const [selectedNodeId, setSelectedNodeId] = useState<string | null>(heldSelection)
  const flyToTargetRef  = useRef<THREE.Vector3 | null>(null)
  const flyToLookAtRef  = useRef<THREE.Vector3 | null>(null)
  const flyToProgressRef = useRef(0)
  // Guards the click-to-focus effect so it fires once per selection CHANGE, not
  // on every graphData tick (the position stream churns graphData constantly).
  // A selection carried over a canvas rebuild keeps the held camera: it does not fly.
  const lastFocusedIdRef = useRef<string | null>(heldSelection())

  useEffect(() => { trackSelection(selectedNodeId) }, [selectedNodeId])
  // KeepView, useCameraAutoFit and the state above read the held view while mounting. It is
  // spent now: a graph that empties and returns later must not bring an old selection back.
  useEffect(releaseView, [])

  /** Resolve a node's current world position: live SAB first, static fallback. */
  const resolveNodePos = (node: GraphNode): THREE.Vector3 | null => {
    const idx = nodeIdToIndexMap.get(String(node.id))
    const positions = nodePositionsRef.current
    if (idx !== undefined && positions && idx * 3 + 2 < positions.length) {
      return new THREE.Vector3(positions[idx * 3], positions[idx * 3 + 1], positions[idx * 3 + 2])
    }
    if (node.position) return new THREE.Vector3(node.position.x, node.position.y, node.position.z)
    return null
  }

  // One id map and one adjacency index per graph load.
  const nodeById = useMemo(() => buildNodeById(graphData.nodes), [graphData.nodes])
  const edgesByNode = useMemo(() => buildEdgesByNode(graphData.edges), [graphData.edges])
  const index = useMemo<GraphIndex>(() => ({ nodeById, edgesByNode }), [nodeById, edgesByNode])

  const path = useNodePaths(index, selectedNodeId)
  // The framing that still follows the panels: selecting opens the node's panel and moves the legend.
  const followRef = useRef<{ id: string; until: number; pollAt: number; panels: ReturnType<typeof createSettleTrigger> } | null>(null)

  /**
   * Start an eased fly-to that shows `node` and its neighbours in the part of
   * the canvas no panel covers, along the current view direction. Neighbours
   * the filters have greyed out do not count.
   */
  const focusCameraOnNode = (node: GraphNode): boolean => {
    const at = resolveNodePos(node)
    if (!at) return false
    const id = String(node.id)
    const around: [number, number, number][] = []
    for (const other of neighbourIds(index, id)) {
      if (mask.bitsFor(other) & HIGHLIGHT_FILTERED_OUT) continue
      const n = nodeById.get(other)
      const p = n && resolveNodePos(n)
      if (p) around.push([p.x, p.y, p.z])
    }
    const view = { width: canvas?.clientWidth || 1, height: canvas?.clientHeight || 1 }
    const lens = camera as THREE.PerspectiveCamera
    const from = camera.getWorldDirection(new THREE.Vector3()).negate()
    const pose = fitPosePoints(
      neighbourhoodPoints([at.x, at.y, at.z], around),
      { fovDeg: lens.fov ?? 75, aspect: lens.aspect || view.width / view.height },
      view, unoccludedRect(view, canvas ? occluderRects(canvas) : []),
      { from: [from.x, from.y, from.z], minClear: computeStandoff(node, connectionCountMap.get(id) || 0), room: FOCUS_LABEL_ROOM },
    )
    if (!pose) return false
    flyToLookAtRef.current = new THREE.Vector3(...pose.target)
    flyToTargetRef.current = new THREE.Vector3(...pose.position)
    flyToProgressRef.current = 0
    return true
  }

  /** A selection by the user: fly there and follow the panels for a moment. */
  const focusNode = (node: GraphNode): void => {
    if (!focusCameraOnNode(node) || !canvas) return
    const now = performance.now()
    const panels = createSettleTrigger(FOCUS_SETTLE_MS)
    panels.update(occluderKey(canvas), now)
    followRef.current = { id: String(node.id), until: now + FOCUS_FOLLOW_MS, pollAt: now, panels }
  }
  const refocusRef = useRef<(id: string) => void>(() => {})
  refocusRef.current = (id) => { const n = nodeById.get(id); if (n) focusCameraOnNode(n) }
  const endFocus = useCallback(() => { followRef.current = null }, [])
  const tickFocus = useCallback((now: number) => {
    const f = followRef.current
    if (!f || !canvas || now < f.pollAt) return
    if (now > f.until) { followRef.current = null; return }
    f.pollAt = now + FOCUS_POLL_MS
    if (f.panels.update(occluderKey(canvas), now)) refocusRef.current(f.id)
  }, [canvas])

  // visionclaw:node-selected means "the user chose this node" and opens the Node
  // tab. visionclaw:node-updated carries fresh detail for the node already chosen (a
  // refetch, a filter reply, an expansion) and must never open anything.
  // undefined = nothing announced yet, so the first run still reports "no selection".
  const announcedIdRef = useRef<string | null | undefined>(undefined)
  const announce = (type: 'visionclaw:node-selected' | 'visionclaw:node-updated', id: string): void => {
    const node = index.nodeById.get(id)
    if (!node) return
    const connections = connectionsOf(index, id)
    window.dispatchEvent(new CustomEvent(type, {
      detail: {
        nodeId: id,
        label: node.label,
        // Stands in for the page slug when metadata carries none (pageLinks.ts).
        metadataId: pageIdFrom(node),
        metadata: node.metadata || {},
        connectionCount: connectionCountMap.get(id) || connections.length,
        connections,
        // ADR-049 attribution, when the node carries assertion-version provenance
        // metadata. Undefined otherwise — the panel renders the section only when
        // present AND the provenance.showAttribution flag is on.
        attribution: extractAttribution(node.metadata),
      },
    }))
  }
  useEffect(() => {
    if (!selectedNodeId) {
      if (announcedIdRef.current === null) return
      announcedIdRef.current = null
      window.dispatchEvent(new CustomEvent('visionclaw:node-selected', { detail: null }))
      return
    }
    if (!index.nodeById.has(selectedNodeId)) return
    const type = announcedIdRef.current === selectedNodeId ? 'visionclaw:node-updated' : 'visionclaw:node-selected'
    announcedIdRef.current = selectedNodeId
    announce(type, selectedNodeId)
  }, [selectedNodeId, index, connectionCountMap])

  // Choosing the node that is already selected changes no state, so the effect above
  // stays silent. The user still expects to see it: the drawer may be on another tab,
  // or showing an agent marker. Announced here instead. The ref keeps `choose` stable.
  const reannounceRef = useRef<(id: string) => boolean>(() => false)
  reannounceRef.current = (id) => {
    if (id !== selectedNodeId || announcedIdRef.current !== id) return false
    announce('visionclaw:node-selected', id)
    return true
  }
  const choose = useCallback<React.Dispatch<React.SetStateAction<string | null>>>((next) => {
    if (typeof next === 'string' && reannounceRef.current(next)) return
    setSelectedNodeId(next)
  }, [])

  // ADR-2183: selection and its neighbourhood emphasise through the highlight mask.
  // writeEmphasis skips unchanged sets, so graphData churn costs no recomposition.
  useEffect(() => {
    if (!selectedNodeId) {
      writeEmphasis(SOURCE.SELECTION, HIGHLIGHT_SELECTED, null, mask)
      writeEmphasis(SOURCE.NEIGHBOURS, HIGHLIGHT_FOCUS_NEIGHBOUR, null, mask)
      explore.setGraphSelection(null)
      return
    }
    const neighbours = neighbourIds(index, selectedNodeId)
    writeEmphasis(SOURCE.SELECTION, HIGHLIGHT_SELECTED, [selectedNodeId], mask)
    // Beside a path the neighbours would bury it: a hub has over a thousand.
    writeEmphasis(SOURCE.NEIGHBOURS, HIGHLIGHT_FOCUS_NEIGHBOUR, path?.links ? null : neighbours, mask)
    // ADR-2185 D3: the widgets narrow to the selection and its neighbourhood.
    explore.setGraphSelection([selectedNodeId, ...neighbours])
  }, [selectedNodeId, index, mask, explore, path])

  useEffect(() => { showPathNodes(path && pathNodeIds(path), mask) }, [path, mask])

  // Click-to-focus: when the selection changes (node click, neighbour click, or
  // search), ease the camera to look at + approach the node. Guarded by
  // lastFocusedIdRef so the constant graphData churn from the position stream
  // does not re-trigger a fly every frame.
  useEffect(() => {
    if (!selectedNodeId) { lastFocusedIdRef.current = null; endFocus(); return }
    if (selectedNodeId === lastFocusedIdRef.current) return
    lastFocusedIdRef.current = selectedNodeId
    const node = nodeById.get(selectedNodeId)
    if (node) focusNode(node)
  }, [selectedNodeId, nodeById, nodeIdToIndexMap, connectionCountMap, camera])

  // Search and deselect event listeners
  useEffect(() => {
    const handleSearch = (event: Event) => {
      const { query, nodeId } = (event as CustomEvent).detail || {}
      let targetNode: GraphNode | undefined

      // Search hits → SEARCH_HIT emphasis: every label match for a text query, or
      // the one requested node.
      const hits = query ? searchHitIds(graphData.nodes, String(query)) : nodeId ? [String(nodeId)] : []
      writeEmphasis(SOURCE.SEARCH, HIGHLIGHT_SEARCH_HIT, hits, mask)

      if (nodeId) {
        targetNode = nodeById.get(String(nodeId))
      }
      if (!targetNode && query) {
        const lq = query.toLowerCase()
        targetNode = graphData.nodes.find(n => n.label.toLowerCase().startsWith(lq))
        if (!targetNode) targetNode = graphData.nodes.find(n => n.label.toLowerCase().includes(lq))
        if (!targetNode && lq.includes(' ')) {
          const words = lq.split(/\s+/).filter((w: string) => w.length > 1)
          targetNode = graphData.nodes.find(n => {
            const label = n.label.toLowerCase()
            return words.every((w: string) => label.includes(w))
          })
        }
      }
      if (!targetNode) return

      // Selecting the node triggers the click-to-focus effect above, which
      // performs the eased fly-to. If the same node is re-searched
      // (selection unchanged), fly explicitly since the effect would no-op.
      if (String(targetNode.id) === selectedNodeId) focusNode(targetNode)
      choose(String(targetNode.id))
    }

    const handleDeselect = () => {
      setSelectedNodeId(null)
      writeEmphasis(SOURCE.SEARCH, HIGHLIGHT_SEARCH_HIT, null, mask)
    }

    window.addEventListener('visionclaw:search', handleSearch)
    window.addEventListener('visionclaw:node-deselect', handleDeselect)
    return () => {
      window.removeEventListener('visionclaw:search', handleSearch)
      window.removeEventListener('visionclaw:node-deselect', handleDeselect)
    }
  }, [graphData.nodes, nodeById, nodeIdToIndexMap, connectionCountMap, camera, nodePositionsRef, selectedNodeId, mask, choose])

  return { selectedNodeId, setSelectedNodeId: choose, flyToTargetRef, flyToLookAtRef, flyToProgressRef, tickFocus, endFocus, path }
}
