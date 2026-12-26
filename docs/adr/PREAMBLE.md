**How to work against this pack** (engineering/build-with-quality agents start here):

The ADR pack for any domain is **its living governing document in `docs/` plus the
ledger records below that amend it**. The living docs are normative — their
*Invariants* sections are the compliance surface and their *Change process*
sections say how to amend them:

| Domain | Governing document |
|---|---|
| Stores, processes, actors, trust boundaries | [`../BASELINE-architecture.md`](../BASELINE-architecture.md) |
| Identity, NIP-98, RBAC, delegation | [`../IDENTITY-authority-chain.md`](../IDENTITY-authority-chain.md) |
| Data ownership, dual-writes, erasure, backup | [`../DATA-authority-erasure.md`](../DATA-authority-erasure.md) |
| Wire frames, endpoints, versioning | [`../PROTOCOL-registry.md`](../PROTOCOL-registry.md) |
| IRIs, URNs, node ids, DID documents | [`../IDENTIFIER-taxonomy.md`](../IDENTIFIER-taxonomy.md) |
| Security flags, named profiles, illegal combos | [`../SECURITY-profiles.md`](../SECURITY-profiles.md) |
| SimParams ABI, force channels, kernels | [`../GPU-wire-abi.md`](../GPU-wire-abi.md) |
| Godot XR client, HUD, deploy | [`../XR-client.md`](../XR-client.md) |
| Authored corpus: vault layout, frontmatter, inclusion gate, converter | [`../VAULT-corpus-format.md`](../VAULT-corpus-format.md) |
| Codescape: live code-graph visualisation, separate workspace and ports, isolation (ADR-2143) | [`../BASELINE-architecture.md`](../BASELINE-architecture.md) §Codescape + [`../PROTOCOL-registry.md`](../PROTOCOL-registry.md) §Second producer |

**Lookup order:** governing doc → its `file:line` citations into code → the ledger
records below → `docs/archive/` **only for rationale and history — never as
authority** (most of the archive is the pre-2026-08-31 corpus, frozen precisely because it
drifted from the code; see [`../MIGRATION-plan.md`](../MIGRATION-plan.md) for the
legacy-number redirect table). Records of this ledger archived later, ADR-2041,
2042, 2084, 2085, 2096, 2108 and 2187 so far, are listed with a reason each in
[`../archive/adr/README.md`](../archive/adr/README.md).

**Making a decision:** copy [`TEMPLATE.md`](TEMPLATE.md) to `ADR-NNNN-slug.md`
(next free number), fill the three-axis status honestly, update the affected
governing document **in the same change**, and regenerate this index
(`node scripts/adr-index-gen.js docs/adr` — CI-enforced via
`.github/workflows/docs-ci.yml`: invalid frontmatter, asymmetric supersession
edges, and stale `verified_commit`+`verified_paths` claims all fail the
build).

**Checking a record again:** replace the record's one `## Last check` entry; do not
append a section. The entry says when and at which commit the record was last checked
clause by clause, what has only been read since, and which clauses differ or could not
be shown. Carry over every finding that still holds. A reading of a diff is not a check
of the clauses, so never word it as one. What changes the decision goes in an
`## Amendment` section. `--check` refuses a second entry and any appended
re-verification section. Until 2026-12-26 checks were appended; that text is in git at
`82fceb5d2`, and each entry names the command that shows it.

The [historical closeout routing note](../adr-history-closeout.md) points each frozen archive record at the estate section-level review and the complete VisionClaw historical map; a lineage mention there does not supersede every section of a predecessor.

The [estate status/evidence contract](../../../VisionFlow/docs/architecture/adr-status-contract.md) defines the independent decision, implementation and activation axes and distinguishes lineage from supersession (2026-09-07).

**Looking for a feature that is gone?** [ADR-2238](ADR-2238-retired-code-is-deleted-and-indexed-by-commit.md)
lists retired code by feature, for every domain, with what replaced it and the commit to mine.
