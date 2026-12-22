# ontomark's publication table, vendored for VisionClaw

`cases.json` is `conformance/visibility/cases.json` of DreamLab-AI/ontomark,
byte for byte. It holds 38 cases that "every implementation of the estate's
publication rule is held to". Its page names are synthetic.

The commit that last changed the file upstream:

- subject: "One publication rule in fact: ontomark_parse::visibility, called by
  the compiler, the model and the WASM engine"
- author date: 2026-12-21T11:53:34Z
- id when vendored: `0ba67fe9da13bb21b8a9e49c90f09429dd40b79f`

Taken on 2026-12-21 from the local ref `archive/pre-redaction-5ffbb1b` (tip "docs(adr):
review 14 notes on ADR-OM-014 and ADR-OM-012; re-verify OM-005, OM-011, OM-012,
OM-014", 2026-12-21T18:20:34Z). ontomark's history is being rewritten, so find
the commit by its subject and date; the id may no longer exist. The rewrite
already prepared locally carries the same change as
`ef4f40645ede6e1b2f29a49567500ec0f70476cc`, with the same bytes in this file.

`UPSTREAM.sha256` holds the digest, and the tests that read the table fail if
the file is edited. To update, copy the file again and change the digest, the
commit above and the count in `tests/ontomark_visibility.rs`.
