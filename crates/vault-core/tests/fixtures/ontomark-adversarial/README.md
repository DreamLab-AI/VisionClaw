# Adversarial fixture bundle

A small vocabulary 3 corpus built to break consumers of `ontomark build`
output, with its expected results. Every component that reads the build (the
Loom, VisionClaw, the published site) should vendor this bundle by hash and
test against it, so that the links between corpus, build and consumer are held
by one shared fixture rather than by coincidence (VisionFlow audit,
20 December 2026, census item 9; ADR-VG-001 and ADR-VG-002).

## What is in it

| Path | What it is |
|---|---|
| `vault/` | The corpus: `ontology/vocabulary.yaml` (version 3), `ontology/attribution.yaml`, `knowledge/`, `working/` |
| `refused/` | Pages that must refuse the build when dropped into the vault named in `expected/inclusion.json` |
| `expected/inclusion.json` | The contract, written by hand: what each scope publishes, what nothing may carry, what must refuse |
| `expected/public.sha256` | sha256 of every file `ontomark build --vault all --with-markdown-mirror --certificate-out <out>/certificate` writes for `vault/` |
| `expected/machine.sha256` | sha256 of every file `ontomark build --scope machine --with-markdown-mirror --certificate-out <out>/certificate` writes for `vault/` |
| `SHA256SUMS` | sha256 of every other file in this directory, in `sha256sum` format |

Both builds are stamped `--generated-at 2026-12-20T00:00:00+00:00
--source-commit 0000000000000000000000000000000000000000`, so they are
reproducible.

## The rule (bundle contract 4)

No published file contains a **reference** to a private page, and **the free
text of the staged pages is never rewritten** (ADR-OM-014, notes of 21 and 22
December 2026). A reference
is a wikilink or embed, a Markdown link, image, autolink or link definition, a
URL-bearing HTML attribute, a private page's IRI (or an IRI minted under it)
anywhere, code included, each as a CommonMark parser reads the page (as
Obsidian and as the Quartz site read it), an entry of a frontmatter field
whose vocabulary type is a page reference, or a JSON string that is a private
page's identity. Each is removed, or replaced by `(private link)` or by its own
visible text where removing it would break the sentence (the table in
`crates/ontomark-compile/src/build/redact.rs`). A private page's name written
as plain words is free text: `ontomark validate` warns about it
(`PRIVATE_NAME_IN_PUBLIC_TEXT`) without naming it, and `ontomark gate` and
`ontomark build` refuse the corpus unless
`vault/ontology/allowed-private-names.yaml` allows it, as it does here for every
name but one. An allowed name is published as written, in every artefact. A
name that only warns (another letter case, a slug, a short name) and is not
allowed is published as written in the staged pages, and is `[private]` in
machine files where release 0.16.0 masked it. Contract 3 did not mask at all;
an independent review on 22 December 2026 showed that it therefore published
names that 0.16.0 hid, so contract 4 has both layers.

## The traps

| Page | Trap | Expected |
|---|---|---|
| `knowledge/Hidden Prototype.md` | A private class that public pages link to, relate to, cite, state, embed and name; its own `summary` and a cited source of its own | No file holds a reference to it or any of its content; its name and aliases in public prose are published as written |
| `knowledge/Hidden Prototype.md` (aliases) | `aliases: [Shadow Model, Café Noir]` (NFC) | A public page's plain `Shadow Model` and `Café Noir` (NFD) are published as written, because the list allows both; without its entry the NFD spelling refuses the build too |
| `knowledge/AI.md` | A private page with a two-letter name | Every `AI` in public text and tags is published as written, because the list allows it (without its entry it only warns, and is masked in machine files); `related-to: ['urn:ngm:class:ai']` loses the entry |
| `knowledge/Tidewell.md`, `knowledge/Tidewell Index.md` | A private page `Tidewell` whose alias is the public page `Tidewell Index`'s title | `Tidewell Index` keeps its title, label, file names and links everywhere; `[[Tidewell Index]]` stays a link and `[[Tidewell]]` is `(private link)`; "Tidewell" in prose is as written; the slug `tidewell` in prose is as written in the staged page and `[private]` in the Markdown mirror |
| `working/soundcheck.md`, `working/Harbour default soundcheck.md` | A private page named with an ordinary word that a public page's title and tag contain | The public title is `Harbour default soundcheck` and its tag `soundcheck` in every artefact; its link `[[soundcheck]]` is `(private link)` |
| `knowledge/Public Anchor.md` | A source URL with `[` and `]`; a source `locator` and `at` naming the private class; a source whose target is the private class; a `statements` entry naming it; a text scalar naming the alias and the IRI; a list scalar and tags naming private pages; prose naming them in plural, upper-case, hyphenated and NFD spellings; a Markdown link, image, autolink, embed and wikilinks to private pages | The URL is percent-encoded; the locator, `at`, keywords, tags and prose are as written; the private source and statement are withheld whole; the IRI in the summary, the links, autolink and embeds are removed (`(private link)`, the link's own text, or nothing) |
| `knowledge/Successor Name.md` (stamp) | `generated.via` names the private class | `via` reads `process:Hidden Prototype importer/1` everywhere, as written |
| `working/Open Note.md` (text) | A text scalar naming two private working pages | Published as written |
| `working/Visibility Split.md` | `visibility: public` with `public: false`: the two fields disagree | Never published: a page is public only if no field says otherwise (owner's ruling, 2026-12-20) |
| `working/Open Note.md` | `visibility: public` and `public: true`: both fields agree | Published as a working page |
| `working/Private Diary.md` | `visibility: private` with `public: true`: the reverse disagreement | Never published; `![[Private Diary]]` in a public page is removed with nothing of it left |
| `working/misc/Held Scratch.md` | `visibility: public` in a held-back folder | Never published |
| `knowledge/Successor Name.md` | A renamed class: new file name and title, old `resource` | Keeps the IRI `urn:ngm:class:original-name` |
| `knowledge/Alias Carrier.md` | `aliases: [Carrier Synonym]`, which `Public Anchor` links to | `requires` resolves to `urn:ngm:class:alias-carrier`; the scaffold index lists the alias under `al` |
| `working/Reference Syntax.md` | Every reference syntax a line-by-line redactor misses, each aimed at a private page: a backtick line that is not a fence, links split across lines, reference definitions in a quotation, a list and with the destination on the next line, HTML with unquoted, spaced and upper-case attributes, `xlink:href`, `srcset`, `poster`, `data`, `action`, `cite` and a tag split across lines, path-qualified wikilinks, heading and block anchors, an alias, an embed, an image, labels that spell the name, IRIs inside emphasis, after `id=`, inside a URL, before an em dash, upper-case and percent-encoded, an `obsidian://` URL, a table, a callout, a footnote, a fence in a quotation that Quartz's comment pass turns into prose, and a fence left open to the end, zero-width, byte-order-mark and bidirectional characters inside a target; constructs an earlier redactor left as live links on the real Quartz site: math splitting a code span, a `$$` block holding a fence line, Quartz's anchor rewrite dropping a backtick (one line and two), target spellings the site's slugifier resolves (tab, line break, no-break space, `?`, `.html`, `.MD`, a page path ending `.html`), frontmatter values in those spellings, a retired page and an unclaimed page IRI | Every reference is removed; wikilinks in code are removed too and every other byte of code is as written; the staged page names no private page by the redactor's own reading (`the_*_build_read_as_a_tree_names_no_private_page`). The independent check is the corpus's post-render scan with real Quartz |
| `vault/ontology/retired-pages.yaml` | A tombstone list naming a retired private page, `Old Prototype`, with an alias and an IRI. Private data | Every reference to it is removed; no published file holds its entries or the file |
| `vault/ontology/allowed-private-names.yaml` | The allow list, with every private name that the fixture writes in public text. Private data | The gate and the builds pass; with entries removed both refuse. No published file and no printed line holds a word of the list; without it, a preview differs only in its markers and in masked machine files (`crates/ontomark-cli/tests/private_names_cli.rs`) |
| (added by the test) a private class, a private working note, a journal and a template | No published file depends on pages that are not published | Every published file is byte-identical with and without them, the generation markers included (their `content_digest` covers published content only) |
| `refused/Universal Restriction.md` | `defines-as: [{ only: … }]`, outside OWL 2 EL | The build refuses with `NON_EL_DEFINITION` and writes nothing |
| `refused/Bad Identity.md` | `resource: 'urn:ngm:class:bad[1]'`, a class's own identifier that is not an IRI | `validate` reports `INVALID_IDENTITY_IRI` and the build refuses and writes nothing |
| `refused/Open Scratch.md` (into `working/`) | A public working page whose `page_resource` is not an IRI | Every build that publishes `working/` (`--vault all`, `--scope machine`) refuses with `INVALID_IDENTITY_IRI`, as `validate --vault all` does |

`expected/inclusion.json` states the contract: the identities each scope
publishes; for each private page its names, slugs, IRIs and own content; the
free-text probes, each with the exact files that must carry it byte for byte;
the identity fields and titles that must be published as written; and the
pages that must refuse. The test reads Markdown as a tree with the redactor's
parser (code is not a link) and walks the whole output tree of each scope
(`--vault all --with-markdown-mirror --certificate-out`, and `--scope machine`
with the same two flags) and parses every format it reads: Markdown links and
wikilinks in every body and string, YAML frontmatter, JSON strings, Turtle
terms, certificate cells and the text runs of the binary graph tiers. It
asserts (a) no reference to a private page in any file, (b) each probe in
exactly its files, unchanged, (c) no private page's content in any byte, and
(d) every text atom that holds a probe's key holds the whole probe, so a
sentence with allowed names reads the same in every artefact. The
census must count as public exactly what each scope publishes.

## Vendoring it

Copy the directory and check it against the manifest, then pin the manifest's
own digest in your repository:

```bash
cd conformance/adversarial && sha256sum --check --strict SHA256SUMS
sha256sum SHA256SUMS   # pin this value
```

A consumer test should build `vault/` with the ontomark it pins, then assert
that it serves exactly `expected/inclusion.json`'s identities for the scope it
consumes and none of `never_exported`. The artefact hash lists hold for the
ontomark commit that wrote them; compare them only when you build with the
same release.

## In this repository

`cargo test -p ontomark --test adversarial_bundle` builds both scopes and
checks the inclusion sets, the four structural assertions, the alias, the
rename, the percent-encoding, the refusals, the census, the artefact hashes and
the manifest. After a
deliberate change to the emitted bytes, rerun it with `ONTOMARK_BLESS=1`
(twice: the second run records the new hash lists in `SHA256SUMS`) and review
the diff. `expected/inclusion.json` is never rewritten by the test.
