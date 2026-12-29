/**
 * A stand-in for the candidate routes behind `fetch`, with made-up pages only. It answers as
 * `src/handlers/candidate_handler.rs` does, and adds what a test asks it to add.
 */
import type {
  CandidateBlind,
  CandidateRevealed,
  CandidateVerdict,
  CandidateVerdictRequest,
  CandidateVerdictView,
} from '../../../types/generated/candidates';

export const ADA = 'a1'.repeat(32);
export const BEN = 'b2'.repeat(32);
/** In everything that must stay hidden before a verdict, and nowhere else. */
export const CANARY = 'planted-canary';
export const SCORE = 0.8125;

export const idOf = (n: number): string => `urn:visionclaw:candidate:sha256-12-${n.toString(16).padStart(12, '0')}`;

/** A missing link between two made-up pages. */
export function blind(n: number, over: Partial<CandidateBlind> = {}): CandidateBlind {
  return {
    id: idOf(n),
    basis: `basis-of-${n}`,
    synthetic: false,
    question: { kind: 'missing-link', pages: [`kettle-${n}`, `teapot-${n}`], relation: { name: 'heats', symmetric: false } },
    wording: 'link-named',
    pages: [
      { page: `kettle-${n}`, title: `Kettle ${n}` },
      { page: `teapot-${n}`, title: `Teapot ${n}` },
    ],
    paths: [[{ from: `kettle-${n}`, relation: 'part-of', to: `teapot-${n}` }]],
    passagesFor: [{
      reference: { page: `kettle-${n}`, location: { start: 0, end: 9 }, contentDigest: 'd1' },
      state: { status: 'shown', text: 'The kettle fills the teapot.' },
    }],
    passagesAgainst: [{
      reference: { page: `teapot-${n}`, location: { start: 4, end: 9 }, contentDigest: 'd2' },
      state: { status: 'page-changed' },
    }],
    counter: [{ code: 'one-source', pages: [`kettle-${n}`, `teapot-${n}`] }],
    disproof: [{ code: 'source-denies', pages: [`kettle-${n}`] }],
    missing: ['no-outside-source'],
    ...over,
  };
}

const given = (author: string, verdict: CandidateVerdict, over: Partial<CandidateVerdictView> = {}): CandidateVerdictView => ({
  author, own: author === ADA, verdict, revision: false, inRoom: false, stale: false, generation: 'made-up-1', givenAt: 1_800_000_000, ...over,
});

export interface Call {
  method: string;
  path: string;
  body: unknown;
  signed: string | null;
}

export class FakeServer {
  /** 404 to everything, as when the feature is off or the caller is no Editor. */
  off = false;
  /** 503 to everything. */
  notYet = false;
  role = 'editor';
  /** What every candidate route answers instead, as the gate or the rate limiter would. */
  instead: (() => Response) | null = null;
  pageSize = 20;
  questions: CandidateBlind[] = [blind(1), blind(2)];
  verdicts = new Map<string, CandidateVerdictView[]>();
  others = new Map<string, CandidateVerdictView[]>();
  removed = false;
  /** Fields that do not belong in a blind reply. */
  leak: Record<string, unknown> = {};
  /** The next requests wait until `release` is called. */
  private gate: Promise<void> | null = null;
  release: () => void = () => {};
  calls: Call[] = [];

  hold(): void {
    this.gate = new Promise((resolve) => {
      this.release = () => { this.gate = null; resolve(); };
    });
  }

  /** The calls to the candidate routes. */
  asked(method?: string): string[] {
    return this.calls
      .filter((c) => c.path.startsWith('/api/candidates') && (!method || c.method === method))
      .map((c) => `${c.method} ${decodeURIComponent(c.path)}`);
  }

  fetch = async (input: RequestInfo | URL, init: RequestInit = {}): Promise<Response> => {
    const url = new URL(String(input), window.location.origin);
    const headers = new Headers(init.headers);
    this.calls.push({
      method: init.method ?? 'GET',
      path: url.pathname + url.search,
      body: typeof init.body === 'string' ? init.body : null,
      signed: headers.get('Authorization'),
    });
    if (this.gate) await this.gate;
    return this.answer(init.method ?? 'GET', url, typeof init.body === 'string' ? init.body : '');
  };

  private answer(method: string, url: URL, body: string): Response {
    const json = (status: number, value: unknown) => Response.json(value, { status });
    const notFound = () => new Response(null, { status: 404 });
    if (url.pathname === '/api/admin/rbac/whoami') return json(200, { pubkey: ADA, role: this.role });
    if (this.off) return notFound();
    if (this.instead) return this.instead();
    if (this.notYet) return json(503, { error: 'unavailable' });

    const path = url.pathname.replace('/api/candidates', '').split('/').filter(Boolean).map(decodeURIComponent);
    if (path.length === 0) {
      const after = url.searchParams.get('after');
      const from = after ? this.questions.findIndex((q) => q.id === after) + 1 : 0;
      const items = this.questions.slice(from, from + this.pageSize)
        .map(({ id, synthetic, question, wording, pages }) => ({ id, synthetic, question, wording, pages, ...this.leak }));
      return json(200, { items, more: from + this.pageSize < this.questions.length });
    }
    if (path[0] === 'runs') return new Response(null, { status: 204 });
    if (path[0] === 'verdicts') {
      this.verdicts.clear();
      return new Response(null, { status: 204 });
    }
    const question = this.questions.find((q) => q.id === path[0]);
    if (!question) return notFound();
    const own = this.verdicts.get(question.id) ?? [];
    if (method === 'GET' && path[1] === 'proposal') {
      return own[own.length - 1]?.verdict === 'worth-pursuing'
        ? json(200, {
          reference: '0123456789abcdef0123456789abcdef', page: question.question.pages[0], level: 'content',
          hypothesis: 'Follows from co-analysis question 0123456789abcdef0123456789abcdef.', change: '',
        })
        : json(409, { error: 'not-worth-pursuing' });
    }
    if (method === 'POST') {
      const request = JSON.parse(body) as CandidateVerdictRequest;
      if (!request.revision && own.length > 0) return json(409, { error: 'already-given' });
      if (request.revision && own.length === 0) return json(409, { error: 'nothing-to-revise' });
      if (request.basis !== question.basis) return json(409, { error: 'basis-changed', candidate: { ...question, ...this.leak } });
      own.push(given(ADA, request.verdict, {
        revision: request.revision ?? false, inRoom: request.room !== undefined, givenAt: 1_800_000_000 + own.length,
      }));
      this.verdicts.set(question.id, own);
    }
    return json(200, own.length === 0 ? { view: 'blind', ...question, ...this.leak } : this.revealed(question, own));
  }

  revealed(question: CandidateBlind, own: CandidateVerdictView[]): { view: 'revealed' } & CandidateRevealed {
    const method = { name: `${CANARY}-method`, version: '1' };
    return {
      view: 'revealed',
      ...question,
      findings: [{
        method,
        generation: `${CANARY}-generation`,
        finding: {
          score: SCORE,
          simplest: { status: 'none-finds-it' },
          comparison: { against: { name: `${CANARY}-baseline`, version: '2' }, reviewed: 50, gain: 0.25, low: 0.125, high: 0.375 },
          novelty: 'D4',
        },
      }],
      verdicts: [...(this.others.get(question.id) ?? []), ...own],
      verdictRemoved: this.removed,
    };
  }
}

export const verdictOf = given;
