import { describe, expect, it } from 'vitest';
import { DEFAULT_DOMAIN_COLOR, DOMAIN_COLORS, getDomainColor } from '../domainColors';
import { TRITAN, VISION, apply, contrast, deltaE2000, lab, linear } from '../../state/__tests__/colourScience';

const legacyDomains = [
  ['artificial-intelligence', 'AI', '#4FC3F7'],
  ['blockchain', 'BC', '#81C784'],
  ['robotics', 'RB', '#FFB74D'],
  ['spatial-computing', 'MV', '#CE93D8'],
  ['distributed-collaboration', 'NGM', '#4DB6AC'],
  ['infrastructure', 'TC', '#FFD54F'],
] as const;

describe('corpus domain colours', () => {
  it.each(legacyDomains)('preserves %s and its %s alias', (canonical, alias, colour) => {
    for (const domain of [canonical, canonical.toUpperCase(), alias, alias.toLowerCase()]) {
      expect(getDomainColor(domain)).toBe(colour);
    }
  });
  it('gives both new domains distinct colours matching the corpus export', () => {
    expect(getDomainColor('space-science-and-systems')).toBe('#646b9f');
    expect(getDomainColor('earth-observation-and-geospatial-sensing')).toBe('#438273');
    const colours = [...legacyDomains.map(([domain]) => getDomainColor(domain)),
      getDomainColor('space-science-and-systems'),
      getDomainColor('earth-observation-and-geospatial-sensing'),
      getDomainColor('supply-chains-and-logistics')];
    expect(new Set(colours).size).toBe(9);
    expect(colours).not.toContain(DEFAULT_DOMAIN_COLOR);
  });
  it('gives the supply-chains domain its own colour', () => {
    expect(getDomainColor('supply-chains-and-logistics')).toBe('#C0793A');
    expect(getDomainColor('SUPPLY-CHAINS-AND-LOGISTICS')).toBe('#C0793A');
  });
  it.each([['DT', '#EF5350'], ['SEC', '#FF7043'], ['INFRA', '#78909C']])(
    'preserves the legacy %s colour', (domain, colour) => {
      expect(getDomainColor(domain)).toBe(colour);
    },
  );
  it.each([undefined, '', ' ', 'unrecognised', 'toString', '__proto__', 'constructor'])(
    'uses the fallback for %s', domain => {
      expect(getDomainColor(domain)).toBe(DEFAULT_DOMAIN_COLOR);
    },
  );
  it('accepts surrounding whitespace without mutating the shared palette', () => {
    expect(getDomainColor(' ai ')).toBe('#4FC3F7');
    expect(Object.isFrozen(DOMAIN_COLORS)).toBe(true);
  });
});

// The domains of the live corpus (2026-12). `supply-chain` is a spelling of supply chains and shares its colour.
const CORPUS = [
  'artificial-intelligence', 'blockchain', 'infrastructure', 'spatial-computing', 'robotics', 'governance',
  'space-science-and-systems', 'machine-learning', 'security', 'earth-observation-and-geospatial-sensing',
  'supply-chains-and-logistics', 'finance', 'data', 'standards', 'distributed-collaboration', 'metaverse',
  'economics', 'digital-fabrication-and-physical-computing', 'distributed-systems',
];
/** The nine that shipped before; their mutual separation is theirs to keep. */
const SHIPPED = new Set(['artificial-intelligence', 'blockchain', 'infrastructure', 'spatial-computing', 'robotics',
  'space-science-and-systems', 'earth-observation-and-geospatial-sensing', 'supply-chains-and-logistics', 'distributed-collaboration']);

describe('corpus domain colours', () => {
  it('gives every corpus domain its own colour, none of them the fallback grey', () => {
    const colours = CORPUS.map(getDomainColor);
    expect(colours).not.toContain(DEFAULT_DOMAIN_COLOR);
    expect(new Set(colours).size).toBe(CORPUS.length);
    expect(getDomainColor('supply-chain')).toBe(getDomainColor('supply-chains-and-logistics'));
  });

  it('added colours read as text on both backdrops', () => {
    for (const d of CORPUS.filter((d) => !SHIPPED.has(d))) {
      for (const backdrop of ['#000033', '#000000']) expect(contrast(getDomainColor(d), backdrop), d).toBeGreaterThanOrEqual(4.5);
    }
  });

  it('no two corpus colours merge in tritan vision', () => {
    const all = CORPUS.map((d) => [d, lab(apply(TRITAN, linear(getDomainColor(d))))] as const);
    for (const [a, p] of all) for (const [b, q] of all) if (a < b) expect(deltaE2000(p, q), `${a} / ${b}`).toBeGreaterThanOrEqual(5);
  });

  it.each(Object.keys(VISION))('every added colour stays apart from all others and the grey in %s vision', (vision) => {
    const all = [...CORPUS, 'unknown'].map((d) => [d, lab(apply(VISION[vision], linear(getDomainColor(d))))] as const);
    for (const [a, p] of all) for (const [b, q] of all) {
      if (a >= b || (SHIPPED.has(a) && SHIPPED.has(b)) || (SHIPPED.has(a) && b === 'unknown') || (SHIPPED.has(b) && a === 'unknown')) continue;
      expect(deltaE2000(p, q), `${a} / ${b}`).toBeGreaterThanOrEqual(7.5);
    }
  });
});
