# ontomark's publication table, vendored for VisionClaw

`cases.json` is `conformance/visibility/cases.json` of DreamLab-AI/ontomark,
byte for byte. It holds 38 cases that "every implementation of the estate's
publication rule is held to". Its page names are synthetic.

Taken on 2026-12-22 from ontomark's public `main` at
`4ef433f5ad519db463c4a1979bfde99b90a84724`, where the last commit to change the
file is `87613882d9499eca21aca0c192a20c1e7c32dcce`. The copy taken on 2026-12-21
had the same 38 cases and answers; three explanations and one invented page's
folder were reworded since.

`generated.json` is unchanged. It was made on 2026-12-21 with ontomark at the
change "One publication rule in fact: ontomark_parse::visibility, called by the
compiler, the model and the WASM engine" (author date 2026-12-21T11:53:34Z).
ontomark's published history does not list that change separately.

`UPSTREAM.sha256` holds the digest, and the tests that read the table fail if
the file is edited. To update, copy the file again and change the digest, the
commit above and the count in `tests/ontomark_visibility.rs`.
