// ADR-2204 S2 (E1): the desktop edge colour table is generated from
// crates/visionclaw-domain/data/relations.yaml (relations.generated.json). This pins the colours the
// table held when it was hand-written, so generating it changes nothing.
import { describe, it, expect } from 'vitest'
import {
  EDGE_TYPE_COLORS,
  DEFAULT_EDGE_COLOR,
  getEdgeTypeColor,
} from '../useGraphNodeColors'
import projection from '../../relations.generated.json'

const LEGACY: Record<string, string> = {
  hierarchical: 'ffd700', subclass: 'ffd700',
  structural: '4fc3f7', has_part: '4fc3f7', is_part_of: '4fc3f7',
  dependency: '81c784', requires: '81c784', depends_on: '81c784', enables: 'e0f070',
  associative: 'ce93d8', relates_to: 'ce93d8',
  bridge: 'ff7043', bridges_to: 'ff7043', bridges_from: 'ff7043',
  provenance: 'ffb300', utilisation: '26c6da', co_citation: '5c6bc0',
  standardisation: '7e8ce0', implements: 'ec407a',
  explicit_link: '5a6470', namespace: '78909c', inferred: 'b0bec5',
  domain_member: 'a1887f', chain_payment: 'e040fb',
}

// Machado et al. 2009, severity 1: none, protan, deutan, tritan. Applied to linear RGB.
const VISION = [
  [[1, 0, 0], [0, 1, 0], [0, 0, 1]],
  [[0.152286, 1.052583, -0.204868], [0.114503, 0.786281, 0.099216], [-0.003882, -0.048116, 1.051998]],
  [[0.367322, 0.860646, -0.227968], [0.280085, 0.672501, 0.047413], [-0.01182, 0.04294, 0.968881]],
  [[1.255528, -0.076749, -0.178779], [-0.078411, 0.930809, 0.147602], [0.004733, 0.691367, 0.3039]],
]

/** CIELAB (D65) of a hex colour as an eye with `m` sees it. */
function seen(hex: string, m: number[][]): number[] {
  const c = [0, 2, 4].map(i => { const v = parseInt(hex.slice(i, i + 2), 16) / 255; return v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4 })
  const [r, g, b] = m.map(row => Math.min(1, Math.max(0, row[0] * c[0] + row[1] * c[1] + row[2] * c[2])))
  const f = (t: number) => (t > 0.008856 ? Math.cbrt(t) : 7.787 * t + 16 / 116)
  const x = f((0.4124 * r + 0.3576 * g + 0.1805 * b) / 0.9505), y = f(0.2126 * r + 0.7152 * g + 0.0722 * b), z = f((0.0193 * r + 0.1192 * g + 0.9505 * b) / 1.089)
  return [116 * y - 16, 500 * (x - y), 200 * (y - z)]
}

/** Sharma, Wu and Dalal 2005. */
function ciede2000([L1, a1, b1]: number[], [L2, a2, b2]: number[]): number {
  const rad = Math.PI / 180, p7 = (c: number) => Math.sqrt(c ** 7 / (c ** 7 + 25 ** 7))
  const G = 0.5 * (1 - p7((Math.hypot(a1, b1) + Math.hypot(a2, b2)) / 2))
  const A1 = a1 * (1 + G), A2 = a2 * (1 + G)
  const C1 = Math.hypot(A1, b1), C2 = Math.hypot(A2, b2), C = (C1 + C2) / 2
  const hue = (b: number, a: number) => (a === 0 && b === 0 ? 0 : (Math.atan2(b, a) / rad + 360) % 360)
  const h1 = hue(b1, A1), h2 = hue(b2, A2), grey = C1 * C2 === 0
  const dh = grey ? 0 : ((h2 - h1 + 540) % 360) - 180
  const h = grey ? h1 + h2 : Math.abs(h1 - h2) <= 180 ? (h1 + h2) / 2 : (h1 + h2 + (h1 + h2 < 360 ? 360 : -360)) / 2
  const T = 1 - 0.17 * Math.cos((h - 30) * rad) + 0.24 * Math.cos(2 * h * rad) + 0.32 * Math.cos((3 * h + 6) * rad) - 0.2 * Math.cos((4 * h - 63) * rad)
  const l50 = ((L1 + L2) / 2 - 50) ** 2
  const l = (L2 - L1) / (1 + (0.015 * l50) / Math.sqrt(20 + l50))
  const c = (C2 - C1) / (1 + 0.045 * C)
  const H = (2 * Math.sqrt(C1 * C2) * Math.sin((dh / 2) * rad)) / (1 + 0.015 * C * T)
  const RT = -2 * p7(C) * Math.sin(60 * Math.exp(-(((h - 275) / 25) ** 2)) * rad)
  return Math.sqrt(l * l + c * c + H * H + RT * c * H)
}

describe('edge type colours', () => {
  it('measures colour distance as the published test pairs do', () => {
    expect(ciede2000([50, 2.6772, -79.7751], [50, 0, -82.7485])).toBeCloseTo(2.0425, 4)
    expect(ciede2000([50, 2.5, 0], [73, 25, -18])).toBeCloseTo(27.1492, 4)
    expect(ciede2000([2.0776, 0.0795, -1.135], [0.9033, -0.0636, -0.5514])).toBeCloseTo(0.9082, 4)
  })

  it('keeps every hand-written colour', () => {
    for (const [key, hex] of Object.entries(LEGACY)) {
      expect(getEdgeTypeColor(key).getHexString(), key).toBe(hex)
    }
  })

  // CIEDE2000 distances. Colour alone does not tell enables from the gold of hierarchical and subclass with
  // red-green blindness; there the legend's names, and its rows that dim one relation's edges, carry it.
  it('tells enables from requires in every kind of colour vision, and from gold only without red-green blindness', () => {
    const enables = getEdgeTypeColor('enables').getHexString()
    const from = (key: string) => VISION.map(m => ciede2000(seen(enables, m), seen(getEdgeTypeColor(key).getHexString(), m)))
    for (const d of from('requires')) expect(d).toBeGreaterThan(14)
    for (const key of ['hierarchical', 'subclass']) {
      const [normal, protan, deutan] = from(key)
      expect(normal, key).toBeGreaterThan(15)
      expect(Math.min(protan, deutan), key).toBeLessThan(10)
    }
  })

  it('has exactly the legacy key set (nothing added or lost)', () => {
    expect(Object.keys(EDGE_TYPE_COLORS).sort()).toEqual(Object.keys(LEGACY).sort())
  })

  it('keeps the lowercase fallback and the default colour', () => {
    expect(getEdgeTypeColor('HIERARCHICAL').getHexString()).toBe('ffd700')
    expect(getEdgeTypeColor('no-such-edge').getHexString()).toBe('aaaaaa')
    expect(getEdgeTypeColor(undefined)).toBe(DEFAULT_EDGE_COLOR)
  })

  it('is built from the generated projection', () => {
    expect(Object.keys(projection.colours).sort()).toEqual(Object.keys(LEGACY).sort())
    expect(projection.defaultColour.toLowerCase()).toBe('#aaaaaa')
  })
})
