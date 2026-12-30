# `vault` — the single door onto the sovereign corpus

The CLI validates, proposes against and builds the Obsidian ontology corpus.
Agents reach the corpus through this CLI and `ontomark`; humans use Obsidian.

See [ADR-2113](../../docs/adr/ADR-2113-crates-vault-is-the-single-corpus-parser-and-build.md)
for the decision and [PRD-sovereign-corpus](../../../VisionFlow/docs/PRD-sovereign-corpus.md)
for why.

**Moved to `ontomark`.** `find`, `retrieve`, `tree`, `edit`, `create` and the
ungoverned `apply <proposal.json>` were ported to the `ontomark` CLI (ADR-OM-005;
ontomark `docs/DEPRECATION.md` §2.1, rows VC-29/VC-30) and removed from this
binary. `vault apply <case>` here is a different command: it applies only a case
decided on the forum.

**Do not run `vault apply` on a real vault yet** ([ADR-2234](../../docs/adr/ADR-2234-vault-apply-writes-the-page-only-after-a-confirmed-decision.md)).
It waits for an independent review of the latest pass, the forum operator's prefix
and agent registration, and a live run.

## Layout

The vaults are flat (owner decision 2026-10-16): pages sit at the vault root —
`knowledge/<Title>.md`, `working/<Title>.md`, `working/field-notes/<x>.md`
— and a page's **id** is its path under that root without `.md`. The folders
beside the pages are Obsidian furniture, never pages: `templates/`, `bases/`,
`assets/`, `journals/` (`vault_core::page::FURNITURE_DIRS`) and every
dot-folder. The walk skips a markdown file under one of them and reports the
skip with its reason (`furniture` / `hidden_directory`); `journals/` is
read as its own tree. The Logseq-era `pages/` folder is gone.

## Install

```bash
cargo build --release -p vault     # target/release/vault
```

`vault` finds its repository by walking up from the working directory until it
sees `ontology/vocabulary.yaml`. Pass `--repo <dir>` to be explicit.

## Commands

Every subcommand accepts `--json`. Exit codes are contractual: **0** success,
**1** a failed check or execution error, **2** a refused operation or invalid argument.

### `vault validate`

OKF v0.2 conformance, `vocabulary.yaml` agreement, link integrity, the `public`
gate, and the three migration-residue checks (no `json-ld` fence, no Logseq
`key:: value` line, no `{{embed}}`).

```bash
vault validate                       # knowledge/
vault validate --vault all --strict  # both vaults; warnings fail too
vault validate --json | jq '.knowledge.by_code'
```

An **error** blocks `vault build`; a **warning** does not. `MULTI_PARENT` is
`info`, not a warning — 957 classes carry more than one parent by design.

`SECRET_DETECTED` is an **error**. The corpus is published to the open web, and
a key that reaches a commit is compromised whether or not the page is served.
The finding names the file, the line and the credential **type** and never the
value — a validation report is itself a published artefact:

```
2026 links.md:1854 carries what looks like a openai_key credential;
the value is deliberately not reported
```

`$ENV_VAR` never matches. `api_key=$OPENAI_API_KEY` is the documented way to
write a credential in a page, and a check that flagged it would be ignored.

Both vaults' `journals/` trees are validated too — `total_journals` in the
report — and every markdown file the walk declined to load is listed in
`skipped` with its reason. A count of zero now means there are none, not that
nobody looked.

### What is enumerated, and what is published

These are two different questions and `vault` now keeps them apart.

**Enumerated** — loaded by the vault, and therefore reachable by `validate`
and `build` — is every `.md` file under the vault root and `journals/` except
those in a dot-directory or a furniture folder. Each skip is reported with a
reason, so an absent page can never be confused with a page that does not exist:

```bash
vault validate --vault all --json | jq '.knowledge.skipped'
# [{"path": "templates/Class.md", "reason": "furniture"},
#  {"path": ".trash/Old Draft.md", "reason": "hidden_directory"}, …]
```

**Published** is narrower: it excludes `_misc/` (`UNPUBLISHED_DIRS`) and every
page without `public: true`. `_misc` used to be applied during *enumeration*,
which quietly turned a publication decision into an existence decision — a
`_misc` page could not be validated or built. It now lives only in the
projection's publish scope.

A `.deleted/` or `.trash/` page is a **tombstone**, not a held page, and its
identity is not reserved. Treating it as held meant the live
`Recurrent Neural Network.md` could not publish because its own tombstone
slugified to the same thing, and the build refused the whole bundle. Deletion is
not a publication hold.

### `vault propose`

Builds a contract-C4 `PatchProposal`, runs Whelk and the conflict detector as
**blockers**, and posts a forum 31402 `ActionRequest`.

```bash
# Propose a content change: --diff takes the proposed page in full.
vault propose "Knowledge Graph" --level content \
  --hypothesis "quality is understated" --diff /tmp/proposed.md --dry-run

# A demotion needs no diff file.
vault propose urn:ngm:class:knowledge-graph --level demotion \
  --hypothesis "superseded by Knowledge Base" \
  --secret "$VAULT_NOSTR_SECRET" --relay ws://localhost:7777
```

**A grouped proposal.** Point `--diff` at a *directory* and every `*.md` in it
is a proposed page, named by page id; the result is one `PatchProposal` whose
`diff` is a multi-file unified diff and whose `pages` names the set:

```bash
# Fold `domain: ai` into `artificial-intelligence` across 513 pages — ONE case.
vault propose "Artificial Intelligence" --level schema \
  --hypothesis "ai and artificial-intelligence are the same domain" \
  --diff proposals/ai-merge/ --dry-run
#   grouped proposal: 513 pages, subject `Artificial Intelligence`
```

Contract C4 gains `pages: [...]`. A single-page proposal holds exactly its
subject and its digest is unchanged from before grouping existed, so no case id
moved; a grouped one folds the page set into the digest, because two different
decisions must not share a case. The 31402 carries a `pages` tag with the count —
a reviewer scanning a relay sees tags before content, and "this changes 513
pages" is the fact that decides whether to open it.

Blockers are evaluated for **every** page in the group, and one blocked page
blocks the whole proposal: it is one decision, and signing 512 good changes to
carry one bad one through is what the gate exists to prevent. A manifest entry
identical to the corpus is dropped as a no-op; one naming a page the vault does
not hold refuses the proposal rather than being skipped, because a typo in one of
513 entries would otherwise be invisible.

**A creation.** An elevation — a `working/` note promoted to a new knowledge
Class — is a page that does not exist yet. When the subject names no page by id
or title and the `--diff` file declares a `title` no page has, the proposal is
`kind: "create"` (every other proposal is `kind: "amend"`): its diff is against
`/dev/null`, its `iri` is the staged page's `resource`, it is landed with
`ontomark create` once promoted, and it is blocked by

* validation errors on the staged page (it is assessed inside the real corpus,
  so a dangling relation target is judged against the pages that exist),
* `IRI_COLLISION` — the `resource` is an existing page's,
* `SLUG_COLLISION` — the publish slug is taken, or adding the page would make
  the build re-key an existing page's slug,
* `FILENAME_COLLISION` / `FILENAME_INVALID` — the title differs only in case
  from an existing page, or cannot be a flat filename,
* any conflict or unsatisfiable class the page introduces (a delta, as ever).

The level is `content` unless the page declares a schema-level key (one the
vocabulary does not declare, or a provisional relation), which makes it
`schema`. An amendment's digest is unchanged by `kind`; a creation's folds
`kind:create` in, so the two never share a case. In a manifest, a file naming
an absent page is a creation only when it declares `title: <its id>`.

```bash
vault propose urn:ngm:class:agentic-workshop --diff staged/agentic-workshop.md \
  --hypothesis "elevated from working/Agentic Workshop" --dry-run
```

`--dry-run` prints the signed event without publishing. A proposal with a
non-empty `blockers` list is emitted (so the refusal is auditable) and exits 1
**without** being posted. A `--level schema` proposal declares
`Stakes::Critical`, which floors the panel's risk tier at High.

Each single-page proposal is filed as case `vault-<digest>` and commits, in its
`base` field and so in its digest, to the whole page it was made against
(`sha256:<hex>` of its bytes, or `absent` for a creation). The forum's operator
must assign the case prefix `vault-` to the key `vault propose` signs with (and
`vc-` to VisionClaw's panel key) before the forum's `GOVERNANCE_CASE_NAMESPACE`
is set to `enforce`.

The ungoverned verbs (`edit`, `create`, and `apply <proposal.json>`) are
`ontomark`'s. The governed `vault apply <case>` below applies a case only once a
human has decided it on the forum.

### `vault apply` and `vault verify` (VisionClaw ADR-2234, proposed)

```bash
# Apply a decided case, with the key that proposed it (it alone may post the
# forum's receipt).
VAULT_NOSTR_SECRET=… VISIONCLAW_DECISION_APPROVERS=<hex>,<hex>:custodial \
  vault apply vault-<digest> --data-dir ~/.vault-apply \
  --forum-api https://forum-api.example --relay wss://relay.example

# Check every page stamped as reviewed: offline (VERIFIED is impossible
# offline; a consistent stamp is UNVERIFIABLE OFFLINE), or against the forum,
# or against a directory of signed events.
vault verify
vault verify --forum-api https://forum-api.example --relay wss://relay.example
vault verify --events ./saved-events "Knowledge Graph"
```

**Exit codes.** Each code means one thing, and the same thing in both commands.

| Code | `vault apply` | `vault verify` |
|---|---|---|
| 0 | the case is applied (now or by an earlier run) | at least one page was checked and every one is `VERIFIED` |
| 1 | the run could not be made (no key, store, lock, roster …) | the same |
| 2 | refused: the case, or the command line | refused: the command line, or a page that is not in the vault |
| 3 | held with **nothing written**: the forum could not be asked, or its API is behind its relay; run it again later | `NOT CHECKED`, for the same reasons |
| 4 | applied, but a person must look: another written case was overturned, a save was kept, or the forum's receipt is in a state running again does not change | – |
| 5 | **the page is written** and only the forum's receipt is outstanding; run it again later | – |
| 10 | – | `INVALID` |
| 11 | – | `SUPERSEDED`: git history holds a signed change to the page that still stands and is not on it: the page was put back to an earlier version (its unreviewed draft included), or a stamp was taken away |
| 12 | – | `CONTENT UNPROVEN`: git history does not hold the page the change was made to |
| 13 | – | `CONTENT UNPROVEN` in a shallow clone: run `git fetch --unshallow` first |
| 14 | – | `UNVERIFIABLE OFFLINE`: the signed events were not asked for |
| 15 | – | a page is stable (`status`, in any letter case) and nobody's review of it is recorded, on it or in git history |
| 16 | – | nothing to check |
| 17 | – | `SIGNER UNKNOWN`: a signer is not on the corpus roster or the list of approvers (somebody who has left), or the roster is missing. An edit is still `INVALID` |
| 18 | – | `EVENTS MISSING`: the forum, or the `--events` directory, was read and does not hold the signed events a stamp cites |
| 19 | – | `NOT REVIEWED`: a page you named that nobody has reviewed |
| 20 | – | `HISTORY NOT READ`: git could not read the page's history, or not to its beginning (no checkout, a shallow clone, a lost object, a graft, a version over 8 MiB). A page put back to an earlier version could not be told from an honest one, so nothing is claimed |

When several hold, `vault verify` gives the first of 10, 11, 18, 17, 12, 13, 20,
3, 14, 19, 15, 16. A script should act on 0 alone as "verified"; a `Held` case
whose reason is the configuration stays at 3 or 5 until that is corrected.

**First trial on a real vault.**

1. Work in a full clone without `core.autocrlf`. Before proposing, commit the
   page and run `vault verify` on it, against the forum. If the page was ever
   reviewed, go on only on the word `VERIFIED`. 15 or 16 for the whole vault,
   or 19 for the page, on a page you know was reviewed means that its stamp was
   removed and no commit here holds it. 20 means that git could not be read.
2. Compare the page with the signed diff before and after: only that diff,
   `status` and `verified` may change.
3. Afterwards accept only the word `VERIFIED` for that page, not exit 0 alone,
   and **commit the page again**, before anything else touches it: a review
   that no commit holds can be taken away without a trace in the history.
4. If a run is killed, run the same case again before anything else.
5. One page, one case, one operator, and nobody editing the vault during the
   run.

**What is written is what was signed.** The signed diff is of the page's own
bytes, and `vault apply` writes the text that diff gives, with the `status`
value and the end of the `verified` list edited in place; the header is never
rendered again. A header that cannot be edited so (YAML anchors, aliases, tags
or duplicate keys, a `status` or `verified` in an unusual form) is blocked by
`vault propose` (`HEADER_NOT_EDITABLE`), before anybody is asked to sign. A tab
after a key's colon is read and kept. A space after the opening `---` is
refused: every reader of the vault takes such a page to have no header.

**A page edited by hand after its last reviewed change** is blocked
(`EDITED_AFTER_REVIEW`), by `vault propose` and again by `vault apply`: the
signed diff would not show that edit, and the new stamp would cover it. Put the
page back as it was reviewed, then propose the edit. The digests in a stamp use
no key, so an editor can make them match again; `vault apply` therefore also
makes the whole of `vault verify`'s check before it writes, and refuses
(`PAGE_NOT_VERIFIED`) any page that is neither `VERIFIED` nor a page nobody has
reviewed. A page counts as never reviewed only when neither git history nor
this data directory's record of what it wrote holds a review of it that stands;
when that history cannot be read, the change is refused (`HISTORY_UNREADABLE`).
The page as it was last applied must be **committed** before the next change to
it, and `vault apply` refuses one that no commit holds (`PAGE_NOT_COMMITTED`):
written over, that version could never be found again, and the page never
verified. A diff may not add a review stamp, nor take away one that cites a
decision (`REVIEW_STAMP_CHANGED`).

**A page that cannot be verified** (its history or events are lost, or an edit
is to be kept) is changed with `vault propose --whole-page`: the signed diff
holds every line of the page, and the page is `VERIFIED` again from that change
on. Its signer is sent every line, which is not the same as having seen what is
wrong with one of them. So the proposal also carries `page_check`: the verdict
of `vault verify` on the page, every decision git history holds that is not on
it, and every line changed since the last version that signed changes made. Give
`--forum-api` or `--events` for it. `vault apply` makes the check again and
refuses a proposal whose verdict, decisions or changed lines are not what it
finds (`NOT_TOLD`), and one that would keep a change a person has rejected (`OVERTURNED_BENEATH`). A shallow or
unreadable history is no reason for `--whole-page`; repair the checkout. The
forum's relay takes 65,536 bytes, so a page of about 60 kB cannot be changed in
this way.

**Characters nobody sees** (zero-width, direction-changing, tag and control
characters) are named in the proposal, with how many and the first line; one that
does not name them is refused (`HIDDEN_CHARACTERS`). An HTML comment, trailing
blanks, very long lines, and wide or no-break spaces (which look like a space)
are not named.

**Which verb applies what.** `approve` applies what the case proposes.
`promote` ("raise to stable") applies a content or schema proposal and not a
demotion; `demote` ("lower to deprecated") applies a proposal made with
`--level demotion` and nothing else. `promote` and `demote` must name the
proposal's subject (`iri`), byte for byte; a decision that gives the key twice
is refused.

**`vault verify`** says `VERIFIED` only when the signed change, made again to
the page it was made to, gives the present page byte for byte; when the same
holds of that earlier page, and so back to the page before its first signed
change, its creation, or a change whose diff showed the whole page; and when
every signed change git history holds of the page, on any branch, is on it or
was overturned. It takes the earlier pages from the checkout's git history, so
**commit a page before proposing a change to it, and again after applying it**;
when the history does not hold one, the verdict is `CONTENT UNPROVEN`. A page no
commit holds has no history: a copy of one with its stamps taken off reads
`NOT REVIEWED`. Digests are over the exact bytes, so a checkout that rewrites
line ends (`core.autocrlf=true`) makes honest pages fail; turn it off. A run
over the whole vault reads every version of every page once: on a vault of about
10,000 pages with 170,000 versions that took about half a minute. Naming pages
reads only theirs.

**What this proves, and what it does not.** Two things cannot be forged by
somebody who can only write files and commit: the signed proposals and
decisions, which are read from the forum (or from the directory you name) and
checked against the approvers in the operator's own environment
(`VISIONCLAW_DECISION_APPROVERS`). `VERIFIED` rests on those: every signed change
in the page's line of descent is there exactly as it was signed, back to the
first or to one whose signer was sent the whole page, and nothing was added
between or after them. Everything else is in the attacker's reach,
and against somebody who can write the files *and* commit, the tool does
**not** prove:

- **that a page was never reviewed.** A review is known from the page, from a
  commit, and from the data directory that applied it. An attacker who rewrites
  the history or deletes the branches that hold it (or acts before the reviewed
  page is committed), and is not seen by that data directory, can present the
  page as a draft. (A history that is cut short or damaged is noticed; one that
  was rewritten whole is not.) Likewise, the same page under a new file name, without its stamps, is
  a new page. Keep the history on a host that refuses forced pushes, and
  compare `vault verify` with the forum's list of approved cases;
- **who wrote what was there before the first signed change.** That signer was
  shown a diff, not the page: what the diff did not show is attested by nobody,
  though the page reads `VERIFIED`: the word means "from its first signed change
  on". The same goes for a page with only an old review stamp that cites no
  decision. `--whole-page` puts every line before a signer;
- **that the corpus roster is right.** `ontology/attribution.yaml` is in the
  same tree. Changing it can make an honest page `SIGNER UNKNOWN` or `INVALID`,
  but cannot make an unsigned page `VERIFIED`;
- **that the vault will not be blocked.** A made-up stamp that was committed can
  hold a page at `EVENTS MISSING`, `SIGNER UNKNOWN` or `INVALID` until a person
  looks or signs a `--whole-page` change. Refusing is the safe side of that;
- **anything, if the operator's environment, this program, the applier's data
  directory, or an approver's key is the attacker's.** From `--events` it also
  cannot see a later decision that the directory does not hold.

One run at a time writes a vault: `vault apply` locks the directory that holds
`knowledge/`. A page whose decision is overturned after it was written is
reported (`NEEDS A PERSON`) until the change is taken out: on every run while
its receipt is outstanding, and once receipted when its case is run again. No
other case is written over it (`OVERTURNED_BENEATH`): every case this data
directory wrote, or was killed while writing, is asked about, and so is every
decision the page or its history cites. If a run is killed while it exchanges a page, an
editor's save it had taken out is kept beside the page in a hidden file ending
`.kept`, and the next run says so.

`vault apply` refuses any decision whose signer in force is not a human
roster key. `--allow-no-human-signer` (a flag, never an environment variable)
admits a custodial key's approval on a development vault only: it is refused
when a production profile is declared, warns loudly, and the page's stamp and
the case's record say "no human signer". Warnings and errors from the
library go to stderr (`RUST_LOG` to change the level, default `warn`).

**Building it.** `vault apply` and `vault verify --forum-api/--events` need
`cargo build -p vault --features apply`, which links the whole VisionClaw
server library. The server depends unconditionally on its GPU crates
(`visionclaw-gpu`, `cust`, `cudarc`), so the build needs what the server's
build needs: the CUDA toolkit headers and libraries (`CUDA_PATH`, with the
stub `libcuda` enough to link), `nvcc` or the prebuilt PTX files, OpenSSL and
libclang. A cargo feature that drops the GPU parts for this tool is not small
(the dependencies are not optional anywhere in the server), so it is not
offered. At **run** time the binary needs no CUDA library: its dynamic
dependencies are `libstdc++`, `libssl`, `libcrypto`, `libgcc_s` and glibc
(`readelf -d` on a debug build, 2026-12-21; no `libcuda` or `libcudart`
entry). The default build (`vault verify` offline, and everything else here)
needs none of this.

### `vault gaps`

```bash
vault gaps                     # knowledge/; --vault working or all for the rest
vault gaps --limit 100 --json
```

Three lists of where the corpus is thin: pages others link to that name no source (most linked
first), pages nothing links to, and pages past `stale_after` (longest overdue first). A fourth
counts review dates that cannot be read. Links are counted within one vault. It reads only and
always exits 0. Public pages are named; private pages are counted, and named only with
`--show-private`.

### `vault gate` / `vault conflicts`

```bash
vault gate --tier quick    # validate only, in-process
vault gate --tier full     # + conflicts + Whelk consistency
vault conflicts --severity high --json
```

The gate's verdict always restates the caveat: *a passed gate proves graph
consistency only, not enrichment correctness*. A skipped check is reported as
`skip`, never silently treated as a pass.

Conflict kinds: `DUPLICATE_CONCEPT` and `SUBCLASS_CYCLE` (high),
`RELATION_CONTRADICTION` and `TYPE_CONFLICT` (medium).

### `vault build`

```bash
vault build --out www --stats
vault build --out www --with-rvdb        # also embeds the corpus
```

Emits the contract-C3 bundle:

```
<out>/data/ontology.ttl                      asserted OWL 2 EL
<out>/data/ontology-inferred.ttl             Whelk EL++ closure
<out>/data/scaffold-index.json               v1 — byte-parity with the retired pipeline
<out>/data/prose-index.json                  v1 — byte-parity
<out>/data/ontology.json                     WebVOWL graph — byte-parity
<out>/data/graph/overview.json               NGG1 T0: 6 domains + 34 categories
<out>/data/graph/full.bin                    NGG1 uncapped whole graph (CSR)
<out>/data/graph/domain-<slug>.bin ×6        NGG1 T1, relations capped top-8
<out>/data/graph/stats.json, bridges.json
<out>/data/ontology-corpus.records.jsonl     --with-rvdb only: portable records, vectors inline.
                                             Loom's `promote_vault_build` turns them into its serving
                                             `ontology-corpus.rvdb` (a ruvector-core database) and sidecar.
<out>/api/search-index.json
<out>/api/pages/<slug>.json, _domain-index.json
<out>/api/census.json, validation-report.json
<out>/api/markdown/                          --with-markdown-mirror only
<out>/context/v1.jsonld, <out>/api/schema/context.jsonld
                                             (the same document; the property
                                             IRIs inside cite ns/v1#). The
                                             versioned /ns/v2, /context/v3 and
                                             /ns/v3 contexts are not written:
                                             `ontomark build` is their single
                                             producer
<out>/okf/index.md, concepts/<slug>.md
<out>/publish/pages/<title>.md               public knowledge pages (Quartz slug `pages/<title>`)
<out>/publish/working/<subdir>/<title>.md    public working pages, subdirectories kept
<out>/publish/index.md                       the site's home page: OKF §8 extent
<out>/.generation.json                       visionGraph@<sha> + content digest
```

The `publish/` tree (or the `--publish-out` directory, which replaces it) is laid
out as the **published site's URL contract**, so Quartz builds from it with no
re-staging: `pages/**` keeps every knowledge URL the site has always had,
`working/**` keeps the working vault's subdirectories (the two vaults stay in
separate namespaces — hundreds of filenames collide between them), and
`index.md` at the root is the home page. A page under `_misc/` or `misc/` at
any depth is held back whatever its flag says: that is the owner's scratch-tray
decision, the site's `**/misc/**` ignore pattern enforces it too, and staging a
page Quartz then ignores would fail the site's staged-equals-built completeness
check.

`publish/` is the only artefact that spans **both** vaults. Every other one is a
projection of `knowledge/`'s ontology types: OWL, the scaffold and prose
indexes, the search index and the graph tiers. Publication is a per-page
decision an author makes with the `public` flag, so a curator who marks a
`working/` note public gets it published; OWL membership is not a per-page
decision, so that note never reaches `ontology.ttl`. `--vault all` widens the
staging; `--vault working` builds the working vault's own bundle.

```bash
vault build --out www --vault all --stats
#   visionGraph@<sha> -> www
#     published knowledge: 1496 of 1500 page(s)
#     published working: 55 of 150 page(s)

# Promote the markdown separately from the C3 bundle. The credential gate
# applies either way.
vault build --out www --vault all --publish-out published
```

`journals/` is never published: a daily note is working material and nothing in
the estate consumes it. It is still validated and still scanned for credentials.

**The credential gate is the last thing before bytes leave the machine.** One
match on any page selected for publication and the build exits **2**, writes
nothing and leaves the previous bundle intact. A credential on a *private* page
is reported by `vault validate` and does not refuse the build: refusing would
make the corpus unbuildable over a page nobody can read.

The `data/graph/*.bin` tiers are the **frozen NGG1 wire format** the explorer's
physics worker memory-maps straight off the published site (`FORMAT-NGG1.md`):
24-byte node stride, CSR adjacency, a string table pairing label and IRI per
node. The golden test asserts them byte for byte.

`--with-markdown-mirror` is off by default: the title-form markdown mirror has
no consumer, weighs 124 MB, and the Pages budget is 1 GB (decided 2026-09-22).

The whole tree is staged and promoted atomically: a failed build leaves the
previous bundle intact, a successful one leaves no obsolete page export behind.

The full corpus builds in **11 s** (8,432 classes, 331,045 asserted triples,
83,160 inferred, 25,528 artefacts). `whelk::reason` is 570 ms of that.

It was not: the existential restrictions the graph carries (`∃requires.C`,
`∃hasPart.C`) were being handed to the reasoner, which saturated over them at 42×
the cost and derived **nothing** from them — `reasoner::assert` 5,181 ms against
122 ms for a byte-identical closure at 5,215 classes. They can only appear in the
*superclass* position, and an EL++ axiom of that form cannot produce a named
subsumption unless some axiom puts a restriction in the *subclass* position or
asserts an equivalence; this crate emits neither. So `whelk::reason` withholds
them (`Restrictions::Skip`), and `restrictions_change_no_named_subsumption`
reasons a restriction-carrying fixture both ways to prove the closure is
unchanged. They remain in `data/ontology.ttl`, which is asserted OWL that
contract C3 publishes.

`VAULT_WHELK_TRACE=1` prints the per-phase breakdown. `tests/whelk_scaling.rs`
holds a CI guard (2,000 classes under 5 s; currently 151 ms over a fixture that
entails 23,300 pairs, so it cannot pass vacuously) and three `#[ignore]`d
diagnostics. See ADR-2113 § Verification.
A validation **error** refuses the build and writes nothing.

`--with-rvdb` embeds via Xinference (`bge-small-en-v1.5`, 384 dimensions), by
default at `http://localhost:9997/v1/embeddings`; `--embed-endpoint` or
`VAULT_EMBED_ENDPOINT` names another. The embedder is locked: a vector
of the wrong width is an error, not a quietly wrong answer. Loom's
`build-concept-records` / `stage_corpus` remain the canonical Postgres write
path; the `.rvdb` file is the portable form.

### `vault repair fences`

457 `knowledge/` pages and 46 `working/` ones carry a triple-backtick opener
that is never closed, and the journals carry more. `vault_core::code`
deliberately reads the region after such an opener as **prose** — treating it as
code would swallow the 1,713 real `key:: value` lines that fall after one — which
keeps the migration lossless without making the page correct. An unclosed fence
still renders the rest of the page as a code block everywhere downstream.

```bash
vault repair fences --vault all --dry-run --report repair.json
vault repair fences --vault all
#   10458 page(s) examined, 462 repaired: 461 spurious opener(s) removed,
#   1 closing fence(s) inserted
#   52 page(s) NOT repaired — the unmatched marker closes the code above it …
```

`vault_core::code` pairs markers **sequentially**, so the leftover on an
odd-count file is always the *last* one. That is where the imbalance surfaces,
not necessarily where it is: a file whose first marker is the real orphan pairs
2-3 and 4-5 happily and still reports marker 5. So the rule reads both sides.

| what surrounds the marker | disposition |
|---|---|
| code **below** it | a genuine unclosed opener → a **closing fence** is inserted at the next paragraph boundary |
| nothing to enclose below, and unambiguous (the file's only marker, or prose both sides) | a stray marker → **removed** |
| nothing below, code **above**, other markers in the file | **ambiguous: reported, nothing changed** |

The third row is load-bearing. Such a marker *closes* the block above it and the
missing one is earlier in the file, so removing it would unclose a legitimate
block — on one page, a mermaid diagram. 52 pages are in this state; they are
listed in `ambiguous` and still fail `UNTERMINATED_FENCE`, deliberately, because
the defect is real and only a human can place the missing marker.

A closing fence is therefore only ever inserted around at least one code-looking
line, which makes "never emit an empty ``` ``` pair" structural rather than a
check. An earlier rule tested the *whole remainder* for code and then inserted
the closer at the first blank line, which on an orphaned closer is the very next
line: that put an empty code block on 34 knowledge pages — validating clean while
leaving a fresh defect in the source the repair exists to remove.

"Code-looking" is a **content** test, never indentation: an indented Markdown
list is still prose. What actually follows a
real stray opener here is OWL functional syntax, Turtle and the occasional
SPARQL query.

Every change is listed in `--report`, and the command is idempotent — a repaired
page has no unmatched marker, so a second run reports `0 repaired` (an ambiguous
page is reported on every run until it is resolved). This check remains necessary when somebody pastes functional syntax into a page.

### `vault repair bodies`

Imported content can contain outliner residue: headings as bullets (`- ### Overview`), paragraphs as indented
bullets, images sized with `{:height 841, :width 800}`, and the blocks inlined
in place of `{{embed}}` with their first child written twice. This rewrites
the body as Obsidian markdown and carries the frontmatter through byte for byte.

```bash
vault repair bodies --vault all --dry-run --report bodies.json
vault repair bodies --vault all
#   10458 page(s) examined, 10446 converted
vault repair bodies --vault all --check   # the residue gate: exit 1 if any page would change
```

| outline block | becomes |
|---|---|
| `- ## Heading` | a flush heading; it closes the list, so its children start a new one |
| `- ---` | a thematic break |
| a fence, table, quote, HTML or image-only bullet | its own markdown block, indented under its list item when it has one |
| a bare `-` | dropped; its children move up |
| `- TODO …` / `- DONE …` | `- [ ] …` / `- [x] …` |
| anything else | `- ` at two spaces per level, the level counting list items since the last heading |

A fence opened in a bullet and never closed anywhere below is closed where its
block ends, which is where Logseq ended it; a closed fence is never touched,
even when its code is less indented than its bullet. Everything else outside
code is carried as written.

It is idempotent — a second run over the converted corpus reports `0 need
converting` — and was verified on the full corpus against the build: every
artefact but the markdown mirror and `prose-index.json` is identical, and the
prose index only gains. `extract_current_landscape` reads a Current Landscape
heading in either form and ends the section at the next heading of its level
or higher; against the pre-conversion build, 903 pages gain a landscape and
none loses one.

## Golden parity

`tests/golden/` holds 50 canonical Obsidian pages and frozen reference output.
`tests/golden_parity.rs` builds a copy and asserts byte-identity on `scaffold-index.json`, identity
on `prose-index.json` but for its documented landscape superset,
triple-identity on `ontology.ttl`, and clean validation with zero residue.

```bash
cargo test -p vault --test golden_parity
```

A diff there means the build changed what Loom loads. Never regenerate the
reference to make it pass.

Two divergences are deliberate and asserted rather than hidden:
`search-index.json`'s `labels` is a superset (every alias, not just
`preferred-term`), and `ontology-inferred.ttl` is Whelk's EL++ closure where the
Python emitted a plain transitive BFS — contract C3 asks for the reasoner.

## Layers

| crate | owns |
|---|---|
| [`vault-core`](../vault-core) | frontmatter, page identity and the vault walk (furniture excluded), vocabulary, OKF v0.2, the link graph, the promotion state machine, `PatchProposal`, credential detection |
| `vault` | the projections (`model`, `projection`, `closure`, `whelk`) and the command surface: `validate`, `propose`, `panel`, `gate`, `conflicts`, `build`, `repair` |

`vault-core` is linked by VisionClaw's ingest too, so the corpus is parsed by
exactly one implementation.

## Licence

AGPL-3.0-only.
