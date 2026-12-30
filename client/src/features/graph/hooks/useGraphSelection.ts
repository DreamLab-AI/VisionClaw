/**
 * useGraphSelection — selection state, camera fly-to, and search/deselect event wiring.
 *
 * Extracted from GraphManager.tsx (Phase B1 modularisation).
 */
import { useState, useEffect, useMemo, useRef, useCallback } from 'react'
import * as THREE from 'three'
import { graphDataManager, type GraphData, type Node as GraphNode } from '../managers/graphDataManager'
import { isLinkedPageStub } from '../managers/dataManager/nodeUtils'
import { useGraphDoubt } from '../../../store/websocket/graphDoubt'
import { maybeHidden } from '../utils/hiddenPages'
import {
  highlightMask as sharedMask, type HighlightMask,
  HIGHLIGHT_SELECTED, HIGHLIGHT_FOCUS_NEIGHBOUR, HIGHLIGHT_SEARCH_HIT, HIGHLIGHT_FILTERED_OUT,
} from '../state/highlightMask'
import { SOURCE, showPathNodes, writeEmphasis } from '../explore/filterRegistry'
import { heldSelection, releaseView, trackSelection } from '../state/heldView'
import { exploreStore as sharedExploreStore, type ExploreStore } from '../explore/exploreStore'
import { useNodePaths } from '../paths/useNodePaths'
import { useFooting } from '../footing/useFooting'
import { pathNodeIds, type NodePath } from '../paths/pathStore'
import { buildEdgesByNode, buildNodeById, connectionsOf, idOfPage, neighbourIds, pageIdFrom, type GraphIndex } from '../utils/graphIndex'
import { createSettleTrigger, fitPosePoints, FOCUS_LABEL_ROOM, neighbourhoodPoints, unoccludedRect } from '../utils/sceneFitBounds'
import { occluderKey, occluderRects } from '../utils/sceneOccluders'

/** How long after a selection its framing still answers to panels that open, close or grow. */
const FOCUS_FOLLOW_MS = 4000
const FOCUS_POLL_MS = 100
const FOCUS_SETTLE_MS = 250

/** Stands for the name of a selected page that is missing: it may no longer be ours to read. */
export const NOT_SHOWN = 'Not in the graph shown'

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

export function useGraphSelection(opts: GraphSelectionOptions): GraphSelectionReturn {
  const { graphData, nodeIdToIndexMap, nodePositionsRef, connectionCountMap, camera, canvas } = opts
  const mask = opts.mask ?? sharedMask
  const explore = opts.explore ?? sharedExploreStore

  // One id map per graph load.
  const nodeById = useMemo(() => buildNodeById(graphData.nodes), [graphData.nodes])
  // The page chosen, by the number it had then. A new graph can give it another.
  const [chosen, setChosen] = useState<{ id: string; page?: string } | null>(() => {
    const id = heldSelection()
    return id === null ? null : { id }
  })
  // A selection carried over a canvas rebuild, or made before the graph came, learns its page here.
  useEffect(() => {
    if (!chosen || chosen.page !== undefined) return
    const page = pageIdFrom(nodeById.get(chosen.id))
    if (page !== undefined) setChosen({ id: chosen.id, page })
  }, [chosen, nodeById])
  const selectedNodeId = useMemo(() => chosen && idOfPage(nodeById, chosen.id, chosen.page), [chosen, nodeById])
  useEffect(() => {
    if (chosen && chosen.id !== selectedNodeId) setChosen(selectedNodeId === null ? null : { ...chosen, id: selectedNodeId })
  }, [chosen, selectedNodeId])
  // A page the server no longer gives is let go. One that a choice of the user may hide stays chosen,
  // without its name (see the announcement below), and is found again when it is back.
  const inDoubt = useGraphDoubt((s) => s.inDoubt)
  const stubRef = useRef(false)
  useEffect(() => {
    if (!chosen || selectedNodeId === null) return
    const node = nodeById.get(selectedNodeId)
    if (node) { stubRef.current = isLinkedPageStub(node); return }
    if (nodeById.size === 0 || inDoubt || maybeHidden(stubRef.current)) return
    // The doubt can be settled before the graph that settled it is drawn.
    const latest = graphDataManager.getLastGraphData()?.nodes ?? []
    if (latest.some((n) => (chosen.page === undefined ? String(n.id) === chosen.id : pageIdFrom(n) === chosen.page))) return
    setChosen(null)
  }, [chosen, selectedNodeId, nodeById, inDoubt])
  const latestRef = useRef({ nodeById, selectedNodeId })
  latestRef.current = { nodeById, selectedNodeId }
  const flyToTargetRef  = useRef<THREE.Vector3 | null>(null)
  const flyToLookAtRef  = useRef<THREE.Vector3 | null>(null)
  const flyToProgressRef = useRef(0)
  // Guards the click-to-focus effect so it fires once per selection CHANGE, not
  // on every graphData tick (the position stream churns graphData constantly).
  // A selection carried over a canvas rebuild keeps the held camera: it does not fly.
  // Nor does one whose page has only got another number.
  const lastFocusedRef = useRef<{ id: string; page?: string } | null>(chosen)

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

  // One adjacency index per graph load.
  const edgesByNode = useMemo(() => buildEdgesByNode(graphData.edges), [graphData.edges])
  const index = useMemo<GraphIndex>(() => ({ nodeById, edgesByNode }), [nodeById, edgesByNode])

  const path = useNodePaths(index, selectedNodeId)
  useFooting(index, selectedNodeId)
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
  const announcedPageRef = useRef<string | undefined>(undefined)
  const announce = (type: 'visionclaw:node-selected' | 'visionclaw:node-updated', id: string, previousNodeId?: string): void => {
    const node = index.nodeById.get(id)
    if (!node) return
    const connections = connectionsOf(index, id)
    window.dispatchEvent(new CustomEvent(type, {
      detail: {
        nodeId: id,
        // The number the same page had until now.
        ...(previousNodeId !== undefined && { previousNodeId }),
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
    const before = announcedIdRef.current
    if (!index.nodeById.has(selectedNodeId)) {
      if (before !== selectedNodeId || inDoubt) return
      window.dispatchEvent(new CustomEvent('visionclaw:node-updated', {
        detail: { nodeId: selectedNodeId, label: NOT_SHOWN, notShown: true, metadata: {}, connectionCount: 0, connections: [] },
      }))
      return
    }
    const page = pageIdFrom(index.nodeById.get(selectedNodeId))
    const renumbered = typeof before === 'string' && before !== selectedNodeId && page !== undefined && announcedPageRef.current === page
    const type = before === selectedNodeId || renumbered ? 'visionclaw:node-updated' : 'visionclaw:node-selected'
    announcedIdRef.current = selectedNodeId
    announcedPageRef.current = page
    announce(type, selectedNodeId, renumbered ? before : undefined)
  }, [selectedNodeId, index, connectionCountMap, inDoubt])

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
    const { nodeById: held, selectedNodeId: current } = latestRef.current
    const id = typeof next === 'function' ? next(current) : next
    if (id !== null && reannounceRef.current(id)) return
    if (id === current) return
    setChosen(id === null ? null : { id, page: pageIdFrom(held.get(id)) })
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
  // lastFocusedRef so the constant graphData churn from the position stream
  // does not re-trigger a fly every frame.
  useEffect(() => {
    if (!selectedNodeId) { lastFocusedRef.current = null; endFocus(); return }
    const last = lastFocusedRef.current
    const page = chosen?.page
    lastFocusedRef.current = { id: selectedNodeId, page }
    if (last && (last.id === selectedNodeId ? (last.page ?? page) === page : last.page !== undefined && last.page === page)) return
    const node = nodeById.get(selectedNodeId)
    if (node) focusNode(node)
  }, [selectedNodeId, nodeById, nodeIdToIndexMap, connectionCountMap, camera])

  // What was last searched for: its hits are found again in every new graph, where their numbers may
  // stand for other pages.
  const searchRef = useRef<{ query: string } | { id: string; page?: string } | null>(null)
  const markHits = useCallback(() => {
    const search = searchRef.current
    let hits: string[] = []
    if (search && 'query' in search) hits = searchHitIds(graphData.nodes, search.query)
    else if (search) {
      const id = idOfPage(nodeById, search.id, search.page)
      if (id !== null) hits = [id]
    }
    writeEmphasis(SOURCE.SEARCH, HIGHLIGHT_SEARCH_HIT, hits.filter((id) => nodeById.has(id)), mask)
  }, [graphData.nodes, nodeById, mask])
  useEffect(() => { if (searchRef.current) markHits() }, [markHits])

  // Search and deselect event listeners
  useEffect(() => {
    const handleSearch = (event: Event) => {
      const { query, nodeId } = (event as CustomEvent).detail || {}
      let targetNode: GraphNode | undefined

      // Search hits → SEARCH_HIT emphasis: every label match for a text query, or
      // the one requested node.
      searchRef.current = query ? { query: String(query) }
        : nodeId ? { id: String(nodeId), page: pageIdFrom(nodeById.get(String(nodeId))) } : null
      markHits()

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
      choose(null)
      searchRef.current = null
      writeEmphasis(SOURCE.SEARCH, HIGHLIGHT_SEARCH_HIT, null, mask)
    }

    window.addEventListener('visionclaw:search', handleSearch)
    window.addEventListener('visionclaw:node-deselect', handleDeselect)
    return () => {
      window.removeEventListener('visionclaw:search', handleSearch)
      window.removeEventListener('visionclaw:node-deselect', handleDeselect)
    }
  }, [graphData.nodes, nodeById, nodeIdToIndexMap, connectionCountMap, camera, nodePositionsRef, selectedNodeId, mask, choose, markHits])

  return { selectedNodeId, setSelectedNodeId: choose, flyToTargetRef, flyToLookAtRef, flyToProgressRef, tickFocus, endFocus, path }
}
