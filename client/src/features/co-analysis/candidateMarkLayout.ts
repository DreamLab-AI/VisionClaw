/**
 * What the mark of a question consists of (ADR-2282, point 5). Pure, so it can be tested without a
 * canvas.
 *
 *  - Each page has a ring.
 *  - What is not recorded is a row of separate dots with a gap in the middle and a "?" in it.
 *  - A recorded link in question keeps its own line, and gets the "?" beside it.
 *  - Of the two halves beside a proposed step, one that the evidence says is recorded gets nothing.
 *
 * All of it is drawn only between nodes that the graph shows. While the reader has the question open
 * themselves, a veil under it dims the rest of the view, so that the marked pages stand out of a
 * dense graph.
 */
import type { CandidateQuestion, CandidateRecordedLink } from '../../types/generated/candidates';

/** Dots on either side of the "?". */
export const DOTS_PER_SIDE = 8;

/** What an instance is drawn as. The numbers are read by the shader (questionMarkMaterial.ts). */
export const SHAPE_RING = 0;
export const SHAPE_DOT = 1;
export const SHAPE_ASK = 2;
/** Dims the whole view, under the other shapes. */
export const SHAPE_VEIL = 3;

/** Between two nodes, by render index. */
export interface Span {
  from: number;
  to: number;
  /** Beside the straight line between them, where a recorded link is already drawn. */
  beside: boolean;
}

export interface MarkLayout {
  /** Render indices of the pages that get a ring. */
  rings: number[];
  /** Each a row of dots with its "?". */
  rows: Span[];
  /** Each a "?" alone, beside a recorded link. */
  asks: Span[];
  notInView: Set<string>;
}

/** A question, and the recorded links that led to it, if they are known. */
export interface MarkedQuestion extends CandidateQuestion {
  paths?: readonly (readonly CandidateRecordedLink[])[];
}

/** The pages that the question is about, those of its claim included. */
export function markedPages({ pages, claim }: CandidateQuestion): string[] {
  return [...new Set(claim?.form === 'relation' ? [...pages, claim.subject, claim.object] : pages)];
}

/** Whether the evidence has the link that the question's relation would be from `from` to `to`. */
function isRecorded({ relation, paths = [] }: MarkedQuestion, from: string, to: string): boolean {
  return paths.flat().some((link) => link.relation === relation?.name
    && ((link.from === from && link.to === to) || (relation.symmetric && link.from === to && link.to === from)));
}

/** `indexOf`: the render index of a page's node, or undefined if the graph does not draw it. */
export function layoutMark(question: MarkedQuestion, indexOf: (page: string) => number | undefined): MarkLayout {
  const { kind, pages } = question;
  const layout: MarkLayout = { rings: [], rows: [], asks: [], notInView: new Set() };
  for (const page of markedPages(question)) {
    const index = indexOf(page);
    if (index === undefined) layout.notInView.add(page);
    else layout.rings.push(index);
  }
  const span = (a: string, b: string, beside: boolean): Span[] => {
    const from = indexOf(a);
    const to = indexOf(b);
    return from === undefined || to === undefined ? [] : [{ from, to, beside }];
  };
  const first = pages[0];
  const last = pages[pages.length - 1];
  switch (kind) {
    case 'missing-link':
    case 'open-chain':
      layout.rows = span(first, last, false);
      break;
    case 'missing-step': {
      const step = pages.length > 2 ? pages[1] : undefined;
      // The ends are linked, so without a page for the step its row runs beside their line.
      if (step === undefined || indexOf(step) === undefined) {
        layout.rows = span(first, last, true);
        break;
      }
      const [before, after] = [isRecorded(question, first, step), isRecorded(question, step, last)];
      // A recorded half is drawn by the graph. If that would leave no row or tell nothing, both have one.
      layout.rows = [
        ...(before && !after ? [] : span(first, step, false)),
        ...(after && !before ? [] : span(step, last, false)),
      ];
      break;
    }
    case 'unexpected-link':
      layout.asks = span(first, last, true);
      break;
    case 'conflicting-evidence':
      // It is about what the pages say. No link is missing or in question.
      break;
  }
  return layout;
}

/** `veiled`: dim the rest. There is no veil without a page to see over it. */
export function instanceCount({ rings, rows, asks }: MarkLayout, veiled: boolean): number {
  return (veiled && rings.length > 0 ? 1 : 0) + rings.length + rows.length * (2 * DOTS_PER_SIDE + 1) + asks.length;
}

/** What the shader reads for each instance. */
export interface MarkInstances {
  /** Two numbers each: the render indices it lies between. */
  ends: Float32Array;
  /** Four numbers each: shape, slot, radius of the node (for a dot, the larger one) and 1 if beside the line. */
  look: Float32Array;
}

/**
 * Write the instances and return how many there are. `radiusOf` is the radius of a node in graph
 * units. A dot's slot counts from the middle, negative towards `from`.
 */
export function writeInstances(
  layout: MarkLayout, veiled: boolean, radiusOf: (index: number) => number, out: MarkInstances,
): number {
  let n = 0;
  const add = ({ from, to, beside }: Span, shape: number, slot = 0, radius = 0): void => {
    out.ends.set([from, to], n * 2);
    out.look.set([shape, slot, radius, beside ? 1 : 0], n * 4);
    n += 1;
  };
  // The first instance, so that the others are drawn over it.
  if (veiled && layout.rings.length > 0) add({ from: 0, to: 0, beside: false }, SHAPE_VEIL);
  for (const index of layout.rings) add({ from: index, to: index, beside: false }, SHAPE_RING, 0, radiusOf(index));
  for (const row of layout.rows) {
    // The dots keep clear of the larger ring, on both sides alike.
    const widest = Math.max(radiusOf(row.from), radiusOf(row.to));
    for (let slot = 1; slot <= DOTS_PER_SIDE; slot++) {
      add(row, SHAPE_DOT, -slot, widest);
      add(row, SHAPE_DOT, slot, widest);
    }
    add(row, SHAPE_ASK);
  }
  for (const ask of layout.asks) add(ask, SHAPE_ASK);
  return n;
}
