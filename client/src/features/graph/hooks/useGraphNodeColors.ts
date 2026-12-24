/**
 * useGraphNodeColors — colour tables and node/edge colour resolution helpers.
 *
 * Extracted from GraphManager.tsx (Phase B1 modularisation).
 * All objects are module-level singletons to guarantee zero per-frame allocation.
 */
import * as THREE from 'three'
import type { Node as GraphNode } from '../managers/graphDataManager'
import relationsProjection from '../relations.generated.json'

export { DOMAIN_COLORS, DEFAULT_DOMAIN_COLOR, getDomainColor } from '../utils/domainColors'

// === Edge-type colours ===
// The palette (and which relation owns which hue) is defined in
// crates/visionclaw-domain/data/relations.yaml: a hue wheel of well-separated,
// saturated hues, with the dominant `explicit_link` wikilinks deliberately
// desaturated to a dim blue-grey so they recede.
// Generated from crates/visionclaw-domain/data/relations.yaml (ADR-2204 D1, E1): edit the schema, then
// `cargo test -p visionclaw-domain --test relations_schema -- --ignored regenerate`.
// A producer/consumer test pins the JSON to the YAML.
//
// `enables` is the one exception: the schema gives it the green of `requires`, its opposite in meaning. This
// lime stays apart from that green in every kind of colour vision (CIEDE2000 14 or more). From the gold of
// `hierarchical` and `subclass` it does not with red-green blindness (6 to 7, against 15 without): there the
// difference is carried by words, the legend naming each relation and dimming its edges on a click
// (edgeTypeColors.test.ts). Drop it when the schema has a colour of its own for it.
const DESKTOP_COLOURS: Record<string, string> = { ...relationsProjection.colours, enables: '#E0F070' }
export const EDGE_TYPE_COLORS: Record<string, THREE.Color> = Object.fromEntries(
  Object.entries(DESKTOP_COLOURS).map(([key, hex]) => [key, new THREE.Color(hex)]),
)
export const DEFAULT_EDGE_COLOR = new THREE.Color(relationsProjection.defaultColour)

/** O(1) edge-type → pre-allocated THREE.Color. */
export function getEdgeTypeColor(edgeType?: string): THREE.Color {
  if (!edgeType) return DEFAULT_EDGE_COLOR
  return EDGE_TYPE_COLORS[edgeType] ?? EDGE_TYPE_COLORS[edgeType.toLowerCase()] ?? DEFAULT_EDGE_COLOR
}

// === Ontology depth spectrum ===
export const ONTOLOGY_DEPTH_COLORS: THREE.Color[] = [
  new THREE.Color('#FF6B6B'),
  new THREE.Color('#FFD93D'),
  new THREE.Color('#4ECDC4'),
  new THREE.Color('#AA96DA'),
  new THREE.Color('#95E1D3'),
]
export const ONTOLOGY_PROPERTY_COLOR = new THREE.Color('#F38181')
export const ONTOLOGY_INSTANCE_COLOR  = new THREE.Color('#B8D4E3')

// === Agent status/type colours ===
export const AGENT_STATUS_COLORS: Record<string, THREE.Color> = {
  'active':  new THREE.Color('#2ECC71'),
  'busy':    new THREE.Color('#F39C12'),
  'idle':    new THREE.Color('#95A5A6'),
  'error':   new THREE.Color('#E74C3C'),
  'default': new THREE.Color('#2ECC71'),
}
export const AGENT_TYPE_COLORS: Record<string, THREE.Color> = {
  'queen':       new THREE.Color('#FFD700'),
  'coordinator': new THREE.Color('#E67E22'),
}

// === Node type colours ===
// Knowledge-graph / ontology dataset types (the values actually present in
// metadata.type for this corpus). These four categories split the dual graph
// into ontology schema vs ontology instances vs linked pages vs plain pages.
export const TYPE_THREE_COLORS: Record<string, THREE.Color> = {
  'owl_class':     new THREE.Color('#F2C14E'),  // ontology class/schema — amber
  'ontology_node': new THREE.Color('#B084F5'),  // ontology individual — violet
  'linked_page':   new THREE.Color('#4FC3F7'),  // KG page bridged to ontology — blue
  'page':          new THREE.Color('#66BB6A'),  // plain KG page — green
  // Source-code graph types (other datasets)
  'folder':   new THREE.Color('#FFD700'),
  'file':     new THREE.Color('#00CED1'),
  'function': new THREE.Color('#FF6B6B'),
  'class':    new THREE.Color('#4ECDC4'),
  'variable': new THREE.Color('#95E1D3'),
  'import':   new THREE.Color('#F38181'),
  'export':   new THREE.Color('#AA96DA'),
  // Unmatched type → neutral grey (signals "no recognised type", not a category)
  'default':  new THREE.Color('#9E9E9E'),
}

/** O(1) node-type → pre-allocated THREE.Color (read-only; copy before mutating). */
export function getTypeColor(nodeType?: string): THREE.Color {
  if (!nodeType) return TYPE_THREE_COLORS['default']
  return TYPE_THREE_COLORS[nodeType.toLowerCase()] ?? TYPE_THREE_COLORS['default']
}

// === Initial position generation (Fibonacci sphere) ===
export function getPositionForNode(
  node: GraphNode,
  index: number,
  totalNodes: number,
): [number, number, number] {
  if (!node.position || (node.position.x === 0 && node.position.y === 0 && node.position.z === 0)) {
    const goldenAngle = Math.PI * (3 - Math.sqrt(5))
    const theta = index * goldenAngle
    const y = 1 - (index / totalNodes) * 2
    const radius = Math.sqrt(1 - y * y)
    const sf = 15
    const x = Math.cos(theta) * radius * sf
    const z = Math.sin(theta) * radius * sf
    const yScaled = y * sf
    if (node.position) { node.position.x = x; node.position.y = yScaled; node.position.z = z }
    else                { node.position = { x, y: yScaled, z } }
    return [x, yScaled, z]
  }
  return [node.position.x, node.position.y, node.position.z]
}
