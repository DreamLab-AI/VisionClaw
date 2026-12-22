// The human's signed kind-31403 decision, built against the forum's governance
// contract (nostr-rust-forum `contracts/governance/v1`, vendored verbatim in
// `../__fixtures__/governance-v1/`). Real nostr-tools throughout: no crypto
// mocks.

import { readFileSync, writeFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { describe, it, expect, vi } from 'vitest';

// jsdom hands noble a Node-realm `TextEncoder` result that fails its
// `instanceof Uint8Array` guard, and nostr-tools captures the encoder at
// import, so wrap it before the imports run (as `sessionKey.test.ts` does).
vi.hoisted(() => {
  const NodeEncoder = globalThis.TextEncoder;
  (globalThis as { TextEncoder: unknown }).TextEncoder = class {
    encoding = 'utf-8';
    encode(input?: string) {
      return new Uint8Array(new NodeEncoder().encode(input));
    }
  };
});

import { finalizeEvent, getEventHash, getPublicKey, verifyEvent } from 'nostr-tools/pure';
import { hexToBytes } from '@noble/hashes/utils';
import {
  DECISION_KIND,
  DecisionRefused,
  buildDecisionTemplate,
  canonicalJson,
  signDecision,
  type DecisionSigner,
} from '../signedDecision';
import { MIN_RATIONALE_CHARS } from '../brokerCaseQueue';

const FIXTURES = resolve(__dirname, '../__fixtures__');
const readJson = (path: string) => JSON.parse(readFileSync(path, 'utf8'));
const golden = readJson(resolve(FIXTURES, 'governance-v1/31403-action-response.json'));
const goldenRequest = readJson(resolve(FIXTURES, 'governance-v1/31402-action-request.json'));
const manifest = readJson(resolve(FIXTURES, 'governance-v1/manifest.json'));
const contract31403 = manifest.kinds.find((k: { kind: number }) => k.kind === 31403);

// Test-only keys, the same pair the forum contract's fixtures use
// (`manifest.json` `fixture_keys`: human 466d7f…, agent 4f355b…).
const HUMAN_SECRET = hexToBytes('2'.repeat(64));
const AGENT_SECRET = hexToBytes('1'.repeat(64));

/** A signer standing in for the human's own key (NIP-07 or passkey-derived). */
const humanSigner: DecisionSigner = async (template) => finalizeEvent(template, HUMAN_SECRET);

const tagNames = (tags: string[][]) => tags.map((t) => t[0]);
const contentKeys = (content: string) => Object.keys(JSON.parse(content));

describe('the client builds the contract kind-31403', () => {
  it('reproduces the golden event id from the golden inputs', () => {
    const goldenContent = JSON.parse(golden.content);
    const template = buildDecisionTemplate({
      caseId: golden.tags[0][1],
      requestEventId: golden.tags[1][1],
      action: goldenContent.action,
      reasoning: goldenContent.reasoning,
      iri: goldenContent.iri,
      tier: 'high',
      createdAt: golden.created_at,
    });
    expect(template.kind).toBe(golden.kind);
    expect(template.tags).toEqual(golden.tags);
    // Same bytes, so the same NIP-01 id: the content is canonical JSON.
    expect(template.content).toBe(golden.content);
    expect(getEventHash({ ...template, pubkey: golden.pubkey })).toBe(golden.id);
    // The library the client signs with verifies the forum's own signature.
    expect(verifyEvent(golden)).toBe(true);
  });

  it('signs a fixture case with the same kind, tags and content keys as the golden file, and it verifies', async () => {
    const event = await signDecision(
      {
        caseId: 'vc-elev-fixture',
        requestEventId: goldenRequest.id,
        action: 'promote',
        reasoning: 'The definition matches the cited sources and stays in scope.',
        iri: 'urn:ngm:class:fixture',
        tier: 'high',
      },
      humanSigner,
    );
    expect(event.kind).toBe(golden.kind);
    expect(tagNames(event.tags)).toEqual(tagNames(golden.tags));
    expect(event.tags).toEqual([
      ['d', 'vc-elev-fixture'],
      ['e', goldenRequest.id],
    ]);
    expect(contentKeys(event.content)).toEqual(contentKeys(golden.content));
    expect(event.pubkey).toBe(getPublicKey(HUMAN_SECRET));
    expect(event.pubkey).toBe(manifest.fixture_keys.human_pubkey);
    expect(verifyEvent(event)).toBe(true);
  });

  it('carries every required tag and content field and nothing outside the contract', async () => {
    const event = await signDecision(
      { caseId: 'case-1', requestEventId: 'ab'.repeat(32), action: 'reject', reasoning: '' },
      humanSigner,
    );
    for (const tag of contract31403.required_tags) expect(tagNames(event.tags)).toContain(tag);
    const allowed = [...contract31403.content_required, ...contract31403.content_optional];
    for (const key of contract31403.content_required) expect(contentKeys(event.content)).toContain(key);
    for (const key of contentKeys(event.content)) expect(allowed).toContain(key);
  });

  it('writes content as canonical JSON: compact, keys sorted by UTF-16 code unit', () => {
    expect(canonicalJson({ b: 1, a: { d: [3, { z: 1, y: 2 }], c: 'x' } })).toBe(
      '{"a":{"c":"x","d":[3,{"y":2,"z":1}]},"b":1}',
    );
    // Integer-like keys sort as text, not in JavaScript's numeric-first order.
    expect(canonicalJson({ 9: 'a', 10: 'b', x: 'c' })).toBe('{"10":"b","9":"a","x":"c"}');
  });

  it('uses the contract minimum for the rationale', () => {
    expect(MIN_RATIONALE_CHARS).toBe(manifest.rules.min_human_rationale_chars);
    expect(manifest.rules.rationale_required_tiers).toEqual(['high', 'critical']);
  });
});

describe('the client refuses what the contract refuses', () => {
  const base = { caseId: 'case-1', requestEventId: 'ab'.repeat(32), action: 'approve' };

  it('refuses a too-short rationale on a high or critical case, counted in Unicode scalars', () => {
    for (const tier of manifest.rules.rationale_required_tiers) {
      expect(() => buildDecisionTemplate({ ...base, tier, reasoning: '  too short  ' })).toThrow(
        DecisionRefused,
      );
      // Ten astral characters are twenty UTF-16 units but ten characters.
      expect(() => buildDecisionTemplate({ ...base, tier, reasoning: '\u{1D11E}'.repeat(10) })).toThrow(
        /at least 20 characters/,
      );
      expect(() =>
        buildDecisionTemplate({ ...base, tier, reasoning: '\u{1D11E}'.repeat(MIN_RATIONALE_CHARS) }),
      ).not.toThrow();
    }
  });

  it('accepts an empty rationale on a lower tier, and a precedent on any tier', () => {
    expect(() => buildDecisionTemplate({ ...base, tier: 'low', reasoning: '' })).not.toThrow();
    expect(() => buildDecisionTemplate({ ...base, reasoning: '' })).not.toThrow();
    expect(() =>
      buildDecisionTemplate({ ...base, action: 'precedent', tier: 'critical', reasoning: '' }),
    ).not.toThrow();
  });

  it('refuses an action outside the contract, a missing case and a malformed request id', () => {
    expect(() => buildDecisionTemplate({ ...base, action: 'accept', reasoning: '' })).toThrow(DecisionRefused);
    expect(() => buildDecisionTemplate({ ...base, caseId: ' ', reasoning: '' })).toThrow(DecisionRefused);
    expect(() => buildDecisionTemplate({ ...base, requestEventId: 'xyz', reasoning: '' })).toThrow(
      DecisionRefused,
    );
  });

  it('refuses a signer that returns a different event than it was asked to sign', async () => {
    const tampering: DecisionSigner = async (template) =>
      finalizeEvent({ ...template, content: '{"action":"approve"}' }, HUMAN_SECRET);
    await expect(
      signDecision({ ...base, reasoning: 'a reason that is long enough' }, tampering),
    ).rejects.toThrow(DecisionRefused);
  });
});

// ---------------------------------------------------------------------------
// The body the client posts, shared with the server's integration test
// (`src/handlers/enrichment_proposals_handler.rs`, `client_signed_decision_*`).
// Regenerate with UPDATE_DECISION_FIXTURE=1; otherwise the committed file is
// checked against this code path, so the server test exercises exactly what
// the client sends.
// ---------------------------------------------------------------------------

const SHARED_FIXTURE = resolve(FIXTURES, 'client-signed-decision.json');

describe('the shared client-to-server fixture', () => {
  it('is what the client code path produces and posts', async () => {
    const caseId = 'vc-elev-client-fixture';
    const createdAt = 1_797_800_000;
    const request = finalizeEvent(
      {
        kind: 31402,
        created_at: createdAt - 60,
        tags: [
          ['d', caseId],
          ['risk-tier', 'high'],
        ],
        content: canonicalJson({ fields: { label: 'Fixture class' } }),
      },
      AGENT_SECRET,
    );
    const input = {
      caseId,
      requestEventId: request.id,
      action: 'approve',
      reasoning: 'The proposed definition matches its cited source.',
      tier: 'high',
      createdAt,
    };

    if (process.env.UPDATE_DECISION_FIXTURE === '1') {
      const decision = await signDecision(input, humanSigner);
      const body = { outcome: input.action, reasoning: input.reasoning, signed_decision: decision };
      writeFileSync(
        SHARED_FIXTURE,
        `${JSON.stringify({ human_pubkey: getPublicKey(HUMAN_SECRET), request, body }, null, 2)}\n`,
      );
    }

    const fixture = readJson(SHARED_FIXTURE);
    expect(fixture.request.id).toBe(request.id);
    expect(verifyEvent(fixture.request)).toBe(true);
    const decision = fixture.body.signed_decision;
    expect(verifyEvent(decision)).toBe(true);
    expect(decision.pubkey).toBe(getPublicKey(HUMAN_SECRET));
    expect(fixture.human_pubkey).toBe(decision.pubkey);
    const template = buildDecisionTemplate(input);
    expect({ kind: decision.kind, created_at: decision.created_at, tags: decision.tags, content: decision.content })
      .toEqual(template);
    expect(fixture.body).toEqual({ outcome: input.action, reasoning: input.reasoning, signed_decision: decision });
    expect(DECISION_KIND).toBe(31403);
  });
});
