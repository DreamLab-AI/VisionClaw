# ontomark adversarial bundle, vendored for VisionClaw

Upstream: `conformance/adversarial/` of DreamLab-AI/ontomark, release tag
`v0.17.2`, commit `fc466f9894d293e226663f8ba352abec42c39cba` (bundle contract 4).

The 26 files of the bundle plus its `SHA256SUMS` are vendored byte-for-byte.
`UPSTREAM.sha256` lists all 27 (the 26 entries of `SHA256SUMS`, then
`SHA256SUMS` itself); `tests/ontomark_adversarial.rs` fails if one is edited.
The digest of `SHA256SUMS` itself is pinned in that test:

    d48640a97f9eb732ca6d4194834e08a4d176147a76debc39f09f14331a0a9e56

To update, replace the whole tree from a newer ontomark release, then update
the commit and the digest here and in the test. The bundle's own `README.md`
describes the traps; `expected/inclusion.json` is ontomark's contract.
The test requires the pages `visibility::is_public` reads as public to equal
that contract exactly, under vocabulary 3 and with no vocabulary; there are no
named differences. It checks the publication rule only: redaction of
references to private pages is ontomark's job and is not exercised here.
