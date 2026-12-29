/**
 * What the server's replies about candidates are read into.
 *
 * Every reader takes the fields it knows and nothing else, so a field that does not belong in a reply
 * is dropped here and never reaches the store or the screen. A blind reply is read by a function that
 * knows none of the fields of the revealed one: whatever a wrong reply holds, nobody sees a method, a
 * score or another person's verdict before their own (ADR-2281, point 5).
 *
 * `null` means that the reply is not of a form this client knows, for example with a kind from a
 * newer server.
 */
import {
  CANDIDATE_COUNTER_WORDING,
  CANDIDATE_DISPROOF_WORDING,
  CANDIDATE_KIND_WORDING,
  CANDIDATE_MISSING_WORDING,
  CANDIDATE_NOVELTY_WORDING,
  CANDIDATE_QUESTION_WORDING,
  CANDIDATE_REFUSAL_WORDING,
  CANDIDATE_VERDICT_WORDING,
  type CandidateBlind,
  type CandidateClaim,
  type CandidateComparison,
  type CandidateFindingView,
  type CandidateList,
  type CandidateListItem,
  type CandidateMethodRef,
  type CandidatePageTitle,
  type CandidatePassageState,
  type CandidatePassageView,
  type CandidateProposalDraft,
  type CandidateQuestion,
  type CandidateRecordedLink,
  type CandidateRefusalCode,
  type CandidateRelation,
  type CandidateReply,
  type CandidateSimplestMethod,
  type CandidateVerdictView,
} from '../../types/generated/candidates';

type Fields = Record<string, unknown>;

/** Thrown inside this file only: the exported readers turn it into `null`. */
class NotKnown extends Error {}

function fields(value: unknown): Fields {
  if (typeof value !== 'object' || value === null || Array.isArray(value)) throw new NotKnown();
  return value as Fields;
}

function text(value: unknown): string {
  if (typeof value !== 'string') throw new NotKnown();
  return value;
}

function number(value: unknown): number {
  if (typeof value !== 'number' || !Number.isFinite(value)) throw new NotKnown();
  return value;
}

function flag(value: unknown): boolean {
  if (typeof value !== 'boolean') throw new NotKnown();
  return value;
}

function listOf<T>(value: unknown, read: (item: unknown) => T): T[] {
  if (!Array.isArray(value)) throw new NotKnown();
  return value.map(read);
}

/** A code that `table` has a wording for. */
function code<C extends string>(value: unknown, table: Readonly<Record<C, string>>): C {
  if (typeof value !== 'string' || !Object.prototype.hasOwnProperty.call(table, value)) throw new NotKnown();
  return value as C;
}

function orNull<T>(read: () => T): T | null {
  try {
    return read();
  } catch (error) {
    if (error instanceof NotKnown) return null;
    throw error;
  }
}

const relation = (value: unknown): CandidateRelation => {
  const v = fields(value);
  return { name: text(v.name), symmetric: flag(v.symmetric) };
};

function claim(value: unknown): CandidateClaim {
  const v = fields(value);
  if (v.form === 'relation') {
    return { form: 'relation', subject: text(v.subject), relation: relation(v.relation), object: text(v.object) };
  }
  if (v.form === 'text') return { form: 'text', digest: text(v.digest) };
  throw new NotKnown();
}

function question(value: unknown): CandidateQuestion {
  const v = fields(value);
  return {
    kind: code(v.kind, CANDIDATE_KIND_WORDING),
    pages: listOf(v.pages, text),
    ...(v.relation !== undefined && { relation: relation(v.relation) }),
    ...(v.claim !== undefined && { claim: claim(v.claim) }),
  };
}

const pageTitle = (value: unknown): CandidatePageTitle => {
  const v = fields(value);
  return { page: text(v.page), title: text(v.title) };
};

const link = (value: unknown): CandidateRecordedLink => {
  const v = fields(value);
  return { from: text(v.from), relation: text(v.relation), to: text(v.to) };
};

function passageState(value: unknown): CandidatePassageState {
  const v = fields(value);
  switch (v.status) {
    case 'shown':
      return { status: 'shown', text: text(v.text) };
    case 'page-changed':
    case 'copy-with-run':
    case 'not-checked':
      return { status: v.status };
    default:
      throw new NotKnown();
  }
}

function passage(value: unknown): CandidatePassageView {
  const v = fields(value);
  const at = fields(v.reference);
  const place = at.location === undefined ? undefined : fields(at.location);
  return {
    reference: {
      ...(at.page !== undefined && { page: text(at.page) }),
      ...(at.url !== undefined && { url: text(at.url) }),
      ...(place && { location: { start: number(place.start), end: number(place.end) } }),
      ...(at.contentDigest !== undefined && { contentDigest: text(at.contentDigest) }),
    },
    state: passageState(v.state),
  };
}

const note = <C extends string>(table: Readonly<Record<C, string>>) => (value: unknown): { code: C; pages: string[] } => {
  const v = fields(value);
  return { code: code(v.code, table), pages: listOf(v.pages, text) };
};

function blind(value: unknown): CandidateBlind {
  const v = fields(value);
  return {
    id: text(v.id),
    basis: text(v.basis),
    synthetic: flag(v.synthetic),
    question: question(v.question),
    wording: code(v.wording, CANDIDATE_QUESTION_WORDING),
    pages: listOf(v.pages, pageTitle),
    paths: listOf(v.paths, (path) => listOf(path, link)),
    passagesFor: listOf(v.passagesFor, passage),
    passagesAgainst: listOf(v.passagesAgainst, passage),
    counter: listOf(v.counter, note(CANDIDATE_COUNTER_WORDING)),
    disproof: listOf(v.disproof, note(CANDIDATE_DISPROOF_WORDING)),
    missing: listOf(v.missing, (m) => code(m, CANDIDATE_MISSING_WORDING)),
  };
}

const method = (value: unknown): CandidateMethodRef => {
  const v = fields(value);
  return { name: text(v.name), version: text(v.version) };
};

function simplest(value: unknown): CandidateSimplestMethod {
  const v = fields(value);
  switch (v.status) {
    case 'found':
      return { status: 'found', method: method(v.method) };
    case 'not-checked':
    case 'none-finds-it':
      return { status: v.status };
    default:
      throw new NotKnown();
  }
}

const comparison = (value: unknown): CandidateComparison => {
  const v = fields(value);
  return {
    against: method(v.against),
    reviewed: number(v.reviewed),
    gain: number(v.gain),
    low: number(v.low),
    high: number(v.high),
  };
};

function finding(value: unknown): CandidateFindingView {
  const v = fields(value);
  const f = fields(v.finding);
  return {
    method: method(v.method),
    generation: text(v.generation),
    finding: {
      score: number(f.score),
      simplest: simplest(f.simplest),
      comparison: f.comparison == null ? null : comparison(f.comparison),
      novelty: f.novelty == null ? null : code(f.novelty, CANDIDATE_NOVELTY_WORDING),
    },
  };
}

function verdict(value: unknown): CandidateVerdictView {
  const v = fields(value);
  return {
    author: text(v.author),
    own: flag(v.own),
    verdict: code(v.verdict, CANDIDATE_VERDICT_WORDING),
    revision: flag(v.revision),
    inRoom: flag(v.inRoom),
    stale: flag(v.stale),
    generation: text(v.generation),
    givenAt: number(v.givenAt),
  };
}

/** One candidate. It is blind unless the reply says `revealed`. */
export function readCandidate(value: unknown): CandidateReply | null {
  return orNull(() => {
    const v = fields(value);
    if (v.view === 'blind') return { view: 'blind', ...blind(v) };
    if (v.view !== 'revealed') throw new NotKnown();
    return {
      view: 'revealed',
      ...blind(v),
      findings: listOf(v.findings, finding),
      verdicts: listOf(v.verdicts, verdict),
      verdictRemoved: flag(v.verdictRemoved),
    };
  });
}

/** The candidate inside a `basis-changed` conflict, which has no `view`: it is always the blind form. */
export function readFreshBlind(value: unknown): CandidateReply | null {
  return orNull(() => ({ view: 'blind', ...blind(value) }));
}

/** An entry of the list, or only its place in it if this client does not know its form. */
export type ListEntry = { id: string; item: CandidateListItem | null };

export function readList(value: unknown): { items: ListEntry[]; more: CandidateList['more'] } | null {
  return orNull(() => {
    const v = fields(value);
    const items = listOf(v.items, (entry): ListEntry => {
      const e = fields(entry);
      const id = text(e.id);
      const item = orNull<CandidateListItem>(() => ({
        id,
        synthetic: flag(e.synthetic),
        question: question(e.question),
        wording: code(e.wording, CANDIDATE_QUESTION_WORDING),
        pages: listOf(e.pages, pageTitle),
      }));
      return { id, item };
    });
    return { items, more: flag(v.more) };
  });
}

export function readDraft(value: unknown): CandidateProposalDraft | null {
  return orNull(() => {
    const v = fields(value);
    return {
      reference: text(v.reference),
      page: text(v.page),
      level: text(v.level),
      hypothesis: text(v.hypothesis),
      change: text(v.change),
    };
  });
}

/** The code of a refusal, with the line and column of the fault if a bundle could not be read. */
export function readRefusal(value: unknown): { error: CandidateRefusalCode; at?: { line: number; column: number } } | null {
  return orNull(() => {
    const v = fields(value);
    const error = code(v.error, CANDIDATE_REFUSAL_WORDING);
    if (v.at === undefined) return { error };
    const at = fields(v.at);
    return { error, at: { line: number(at.line), column: number(at.column) } };
  });
}
