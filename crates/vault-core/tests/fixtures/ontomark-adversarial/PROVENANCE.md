# ontomark adversarial bundle, vendored for VisionClaw

Upstream: `conformance/adversarial/` of DreamLab-AI/ontomark, branch
`fix/estate-audit-2026-12-20`, commit `6757701cf35a9969c174bc54be531cde1a7f8667`.

The 16 files of the bundle plus its `SHA256SUMS` are vendored byte-for-byte.
`UPSTREAM.sha256` lists all 17 (the 16 entries of `SHA256SUMS`, then
`SHA256SUMS` itself); `tests/ontomark_adversarial.rs` fails if one is edited.
The digest of `SHA256SUMS` itself is pinned in that test:

    b2b15f3c795d6c68743198f35af784aabc66d747ece1e8f0071c4570ca8297a1

That commit is not on ontomark's `main`. Its work was squashed into `a259334f`,
which holds a later version of the bundle with more pages; the files here are the
earlier version.

To update, replace the whole tree from a newer ontomark commit, then update
the commit and the digest here and in the test. The bundle's own `README.md`
describes the traps; `expected/inclusion.json` is ontomark's contract.
The test requires the pages `visibility::is_public` reads as public to equal
that contract exactly, under vocabulary 3, vocabulary 2 and no vocabulary;
since 2026-12-20 there are no named differences.
