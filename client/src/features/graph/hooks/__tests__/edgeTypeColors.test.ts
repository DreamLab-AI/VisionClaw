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

describe('edge type colours', () => {
  it('keeps every hand-written colour', () => {
    for (const [key, hex] of Object.entries(LEGACY)) {
      expect(getEdgeTypeColor(key).getHexString(), key).toBe(hex)
    }
  })

  it('tells enables from requires, and from every other relation, also with a colour-vision deficiency', () => {
    const lin = (hex: string) => [0, 2, 4].map(i => { const c = parseInt(hex.slice(i, i + 2), 16) / 255; return c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4 })
    // Machado et al. 2009, severity 1: none, protan, deutan, tritan.
    const views = [
      [[1, 0, 0], [0, 1, 0], [0, 0, 1]],
      [[0.152286, 1.052583, -0.204868], [0.114503, 0.786281, 0.099216], [-0.003882, -0.048116, 1.051998]],
      [[0.367322, 0.860646, -0.227968], [0.280085, 0.672501, 0.047413], [-0.01182, 0.04294, 0.968881]],
      [[1.255528, -0.076749, -0.178779], [-0.078411, 0.930809, 0.147602], [0.004733, 0.691367, 0.3039]],
    ]
    const lab = (rgb: number[]) => {
      const f = (t: number) => (t > 0.008856 ? Math.cbrt(t) : 7.787 * t + 16 / 116)
      const [r, g, b] = rgb
      const x = f((0.4124 * r + 0.3576 * g + 0.1805 * b) / 0.9505), y = f(0.2126 * r + 0.7152 * g + 0.0722 * b), z = f((0.0193 * r + 0.1192 * g + 0.9505 * b) / 1.089)
      return [116 * y - 16, 500 * (x - y), 200 * (y - z)]
    }
    const apart = (a: string, b: string) => Math.min(...views.map(m => {
      const see = (hex: string) => { const c = lin(hex); return lab(m.map(row => Math.min(1, Math.max(0, row[0] * c[0] + row[1] * c[1] + row[2] * c[2])))) }
      const p = see(a), q = see(b)
      return Math.hypot(p[0] - q[0], p[1] - q[1], p[2] - q[2])
    }))
    const enables = getEdgeTypeColor('enables').getHexString()
    expect(apart(enables, getEdgeTypeColor('requires').getHexString())).toBeGreaterThan(30)
    for (const key of Object.keys(LEGACY)) {
      if (key !== 'enables') expect(apart(enables, getEdgeTypeColor(key).getHexString()), key).toBeGreaterThan(18)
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
