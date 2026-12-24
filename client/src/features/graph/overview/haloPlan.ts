/**
 * What the halo batch draws (ADR-2182 D4, ADR-2243 D2).
 *
 * Two things share the batch: the glow of the emphasised nodes, and the ring
 * round the selected and hovered node. The ring is how a person finds the node
 * they chose, so it does not depend on the glow setting, nor on which
 * population the node belongs to: a population drawn as gems (ontology, agents)
 * has no sprite to carry it.
 */
import { highlightLevel, HIGHLIGHT_HOVERED, HIGHLIGHT_LEVEL_EMPHASISED, HIGHLIGHT_SELECTED } from '../state/highlightMask';
import { glows } from './highlightVisual';

const RINGED = HIGHLIGHT_SELECTED | HIGHLIGHT_HOVERED;

/** The drawn nodes of one population. */
export interface HaloPopulation {
  renderIndex: ArrayLike<number>;
  count: number;
}

export interface HaloEntry {
  /** Render index of the node. */
  index: number;
  /** Its place in the sprite population, whose colour and size its glow takes; -1 for a ring alone. */
  sprite: number;
}

/** `sprites` is the population drawn as sprites, `others` the ones drawn as gems only. */
export function planHalo(
  sprites: HaloPopulation | null, others: readonly HaloPopulation[], mask: Uint8Array, presentFlags: number, glow: boolean,
): HaloEntry[] {
  const out: HaloEntry[] = [];
  if (presentFlags === 0) return out;
  const bitsAt = (index: number) => (index < mask.length ? mask[index] : 0);
  if (sprites) {
    let emphasised = 0;
    for (let i = 0; i < sprites.count; i++) {
      if (highlightLevel(bitsAt(sprites.renderIndex[i])) === HIGHLIGHT_LEVEL_EMPHASISED) emphasised++;
    }
    const selection = (presentFlags & HIGHLIGHT_SELECTED) !== 0;
    for (let i = 0; emphasised > 0 && i < sprites.count; i++) {
      const index = sprites.renderIndex[i];
      const bits = bitsAt(index);
      if (glow && glows(bits, emphasised, selection)) out.push({ index, sprite: i });
      else if (bits & RINGED) out.push({ index, sprite: -1 });
    }
  }
  if (presentFlags & RINGED) {
    for (const p of others) {
      for (let i = 0; i < p.count; i++) {
        if (bitsAt(p.renderIndex[i]) & RINGED) out.push({ index: p.renderIndex[i], sprite: -1 });
      }
    }
  }
  return out;
}
