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
| `expected/public.sha256` | sha256 of every file `ontomark build --vault all` writes for `vault/` |
| `expected/machine.sha256` | sha256 of every file `ontomark build --scope machine` writes for `vault/` |
| `SHA256SUMS` | sha256 of every other file in this directory, in `sha256sum` format |

Both builds are stamped `--generated-at 2026-12-20T00:00:00+00:00
--source-commit 0000000000000000000000000000000000000000`, so they are
reproducible.

## The traps

| Page | Trap | Expected |
|---|---|---|
| `knowledge/Hidden Prototype.md` | A private class that public pages link to, relate to and cite | No artefact carries its IRI or slug; no machine artefact carries its title |
| `working/Visibility Split.md` | `visibility: public` with `public: false`: the two fields disagree | Never published: a page is public only if no field says otherwise (owner's ruling, 2026-12-20; before it, the page was published under vocabulary 3) |
| `working/Open Note.md` | `visibility: public` and `public: true`: both fields agree | Published as a working page |
| `working/Private Diary.md` | `visibility: private` with `public: true`: the reverse disagreement | Never published |
| `working/misc/Held Scratch.md` | `visibility: public` in a held-back folder | Never published. Before this bundle, the hold wrote only `public: false`, which a version 3 working page does not read, so the machine bundle published it |
| `knowledge/Public Anchor.md` | A source URL with `[` and `]`; a source `locator` naming the private class; a source whose target is the private class; prose naming it as a link and as plain text | The URL is percent-encoded into a valid IRI; the locator reads `[private]`; the private source is withheld; the prose is masked. Before this bundle, the locator was published as written in `ontology.ttl` and the v3 page API |
| `knowledge/Successor Name.md` | A renamed class: new file name and title, old `resource` | Keeps the IRI `urn:ngm:class:original-name` |
| `knowledge/Alias Carrier.md` | `aliases: [Carrier Synonym]`, which `Public Anchor` links to | `requires` resolves to `urn:ngm:class:alias-carrier`; the scaffold index lists the alias under `al` |
| `refused/Universal Restriction.md` | `defines-as: [{ only: … }]`, outside OWL 2 EL | The build refuses with `NON_EL_DEFINITION` and writes nothing, rather than dropping the axiom or reading it as an existential |

`expected/inclusion.json` exempts `publish/` from the check on names only: the
staged Markdown is the author's prose, published with links to private pages
redacted but plain text as written. Identities are checked everywhere.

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
checks the inclusion sets, the never-exported list, the alias, the rename, the
percent-encoding, the refusal, the artefact hashes and the manifest. After a
deliberate change to the emitted bytes, rerun it with `ONTOMARK_BLESS=1`
(twice: the second run records the new hash lists in `SHA256SUMS`) and review
the diff. `expected/inclusion.json` is never rewritten by the test.
