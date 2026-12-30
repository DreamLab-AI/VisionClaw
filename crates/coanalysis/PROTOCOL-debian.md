# Protocol: the same questions on a public collection (run `coanalysis-debian-1`)

**Registered** by the commit that adds this file, pushed before any score exists on this collection. Later changes go only in
Deviations (section 9). Base: `PROTOCOL.md` with its corrections D1 to D4 ("P1"). What this file does not change holds as
written there. Approved by the owner on 30 December 2026, pass marks included. Governing record: ADR-2276.

## 1. Questions
- **Q1, hidden links.** Do shared neighbours (SN), keyword search (KW), text similarity (TS) and embeddings (EM) recover hidden
  recorded links better than number of links (NL), once what gives the answer away is removed? Does EM do better than TS?
- **Q2, unnamed prerequisites.** Does the links-only method *footing*, its settings frozen on another collection, recover a
  needed package that the text never names better than the best of three simple methods?

Two questions, two results: neither rescues the other and there is no joint verdict. Both measure **recovery of recorded
links**. Neither shows that a new suggestion is true, or useful to anyone.

## 2. Collection
Debian 12.15 "bookworm", `main`, amd64, from `snapshot.debian.org/archive/debian/20261201T000000Z/dists/bookworm/main/`:
- `binary-amd64/Packages.xz`, SHA-256 `9e0b5aabb2465b3d2e7a7fe27f9913846277833f7a2826e7767acccff5b588c5`
- `i18n/Translation-en.xz`, SHA-256 `a3d4a0bfd8e9242810b0885eda7c1a6e05dac15b333ddbaab03ba56f2dfa4bf0`

`debian_vault` (`src/debian.rs`) turns them into a folder of pages with input digest
`862f4ce03b9a7eb9f8f7fac64c2ea0f5fe78cdb09dcb0407f9f7b5e606c986e1`. A second reader in another language, sharing no code,
found the same pages and links.

- **Page:** a source package that builds at least one binary package in the list. The binary-to-source map is the `Source`
  field, else the package's own name. Build dependencies are not in these files and are not used.
- **Text:** the English descriptions of its binaries in name order. Wrapped lines are joined; list lines stand alone; a unit whose
  folded tokens were already seen on the page is dropped.
- **Links,** directed, between sources: `Depends` and `Pre-Depends` become `requires` (a **need**); `Recommends`, `Suggests` and
  `Enhances` become `related-to`. Versions are ignored. Of alternatives only the first counts. A name that is no package counts if
  binaries of exactly one source provide it. Links inside a source are dropped.
- **Domain:** the section most of its binaries are in, the first by name if tied. **Tool:** the `Maintainer` of its first binary, as written. **Matching
  group:** the maintainer if it has 100 or more sources, else `small`.
- **Names:** the source, its binaries (as aliases), and **loose names**: these with usual beginnings, endings and version numbers taken
  off, repeatedly (lists in `src/debian.rs`). Loose names count for removal, for the search of 7.3 and for nested names (4.3 (3)),
  not for equivalence, nor for the query of KW. Names that are ordinary words still count: that removes too much rather than too
  little, for both kinds of pair alike.
- **Equivalents** (4.2): source names equal but for version numbers; the same set of short descriptions; and P1's own rules.

## 3. Counted before registration; no score, no draw with a registered seed

| | |
|---|---|
| Pages; linked pairs | 34,169; 185,100 |
| Links per page: median, 90th percentile, largest | 5; 18; 13,786 |
| Pages with an equivalent | 1,238 |
| First reason for exclusion: equivalent / nested names / over half the text / derivable | 22,763 / 19,803 / 3,809 / 85,948 |
| **Eligible pairs** | **52,777** |
| of these, ends that lose text: none / one / both | 48,369 / 4,290 / 118 |
| Matched with a test seed | 10,000 of 11,022 tried |
| Needs that point to the 10 / 100 / 1,000 most needed | 26 % / 46 % / 74 % |
| Pages with an unnamed, not derivable need and three or more other links, roughly | 13,460 |

These set exclusions, matching keys and sizes. The pass marks did not come from them.

## 4. Q1: hidden links
P1 sections 3 to 11, with these changes only.
1. **Derivable** (4.3 (5)): a path of needs from one end to the other, the hidden pair absent. This vocabulary has no `is-a`, `has-part`,
   `depends-on` or domain roots, so those rules are empty, and the wide flag equals the rule.
2. **Constants.** `N` = 34,169. **Section 5** matches domain and *matching group* instead of tool. Everything else in the signature is unchanged. S3 uses the maintainer as written.
3. **EM.** `BAAI/bge-m3`, revision `73a15ad29ab604f3bdc31601849a9defe86d563f`, dense vectors of 1,024 numbers, on a local service. Input: the units left in the
   edited body, in order, one a line, as written; no instruction. TS reads the folded tokens of the same units. Score: cosine, computed here from the
   returned vectors and rounded to 6 decimals; 0 if either text is empty. Service: Xinference 4.3.1.dev0 with sentence-transformers, unquantised, batches of 32 texts of like
   length. Another service or batch can move the last decimals, so a SHA-256 of the vectors used is published. Texts beyond the model's 8,192 tokens are cut by the service. Not trained or
   tuned. Texts are embedded after editing, each distinct text once.
4. **Family of five, intervals at 99 %** (`1 − 0.05/5`, two-sided, k = 50 of 9,999): the gains of SN, KW, TS and EM over NL with P1's labels and
   δ = 0.05, and the paired difference `A_EM − A_TS`:

   | Label | Rule |
   |---|---|
   | usefully better | lower end above 0.02 |
   | better | lower end above 0 |
   | worse | upper end below 0 |
   | no clear difference | anything else |

5. **Marks.** P1's *leftover wording* applies to EM too. New: **may rest on templates**, given to KW, TS or EM that recovers, unless its gain
   (99 %) also has a lower end above 0 when units found on 20 or more pages (same folded tokens) are left out of both texts. Those pages are counted once, on the
   unedited bodies of all pages; `df`, `avgdl` and `M` stay as in the main scores. SN reads no text and cannot get it. All of P1's marks have the same effect: with one, a
   method does not count as recovering. Both intervals of each label and both text marks use 99 %; S1 to S3 (8.3) stay at 98.33 %.
6. **Held-out tools** (11): the ten largest maintainers.
7. **Stop rule.** None: no review by people is planned here.
8. **Planted leaks** (7.4). *Place* and *words* need 20 % of linked items to have a gap. Here only 8.4 % of eligible pairs lose text, so P1's rule would fail whatever the
   data. Both are certified on the synthetic vault. On the real sample they go to at most all items with a gap, and what is caught is reported and decides nothing. 7.1, 7.2, 7.3 and
   the other plants still decide. A leak that sits only in the gaps of 8.4 % of linked items can move an AUC by about 0.04 at most, less than δ.

**Also reported, deciding nothing** (95 %): TS and EM with every match of a page's own names removed from its text, since the model may know a package by
name; EM − TS under that and without templates; P1's subsets (no text lost, same and different section, by relation); different maintainers.

## 5. Q2: unnamed prerequisites
Graph: *near(p)* = pages linked to `p` in any way; *needs(p)* = pages it requires. For a case `(i, j)` every link between `i` and `j`, both ways and of any
kind, is gone from every set and count below.

**Cases.** Pairs where `i` needs `j`; the text of `i` has no removal block for `j`; neither end is derivable from the other with the pair absent;
neither has an equivalent; no nested names; and `i` has three or more other neighbours. Pages in order, one `j` is drawn uniformly for each such `i`; then **5,000** `i` are
drawn uniformly, all from `q2/cases`. Fewer than 2,000 and Q2 is not scored.
**Candidates:** every page but `i`, *near(i)* and pages with an equivalent, which are never hidden but still give evidence and count in every sum.
Rank of `j` = candidates scoring higher, plus half of the others
that tie, so the best rank is 0. **Hit** = rank below 3, the first three places.

**Methods.** `n(b)` = pages that need `b`. `z(x)` = `x` divided by the mean of its ten largest values over all pages plus 1e-9.
- **Shared neighbours:** `s(b) = Σ 1/ln(2 + |near(a)|)` over `a` in *near(i)* with `b` in *near(a)*.
- **Most needed:** `n(b)`. **Most needed in the section:** the same, counting only pages in the section of `i`.
- **Footing:** `sim(a) = s(a)/√(1 + |near(a)|)`, 0 for `i`. The 20 pages with the largest `sim` (lower page first if tied) each give `sim(a)/max sim` to
  all they need; each `a` in *near(i)* gives 0.3 to all it needs. `v(b)` = sum of these `/ √(5 + n(b))`. Score `z(v) + z(s) + 0.3·z(ln(1 + n))`.
  20, 0.3 and the rest were fixed on another collection; nothing is chosen here.

**Difference** `D` = share of hits of footing minus the largest share among the three simple methods, that method chosen afresh in every replicate. Two bootstraps
of 9,999 replicates at 95 %: resampling cases, and resampling hidden packages with all their cases (popular packages recur). **The interval used is from the lower of
the two lower ends to the higher of the two upper ends,** on purpose wider than either.

**Controls,** each with its own `D`:
1. pages of the maintainer of `i` give no evidence: they are taken out of *near(i)* as witnesses and out of the 20;
2. the same for pages that have half or more of the other needs of `i` among theirs, and for pages that need `i`; if `i` has no other need, only for the latter;
3. both;
4. no restriction, but without cases whose `j` is among the 100 most needed.

Pages are taken out first. `s` and `sim` are then computed from what is left, and the 20 are the best that remain with `sim > 0`; with none, that part is 0. Pages taken out
stay candidates and still count in `n` and in *near*. Shared neighbours is restricted in the same way as footing; the two counts of need are not, which can only
favour them.

| Label | Rule |
|---|---|
| **holds** | footing hits 20 % or more, the lower end of `D` is above 5 points, and the lower end of all four controls is above 0 |
| **does not hold** | the upper end of `D` is below 5 points, or footing hits under 20 % |
| **undecided** | anything else |

Also reported: first one and first ten; each simple method; the number of distinct hidden packages; and the main comparison without
the candidates that are derivable (P1 4.3, the hidden pair absent) or have names nested with those of `i`. Those are never hidden either, and may take first places from the
simple methods. But leaving them out gives the answer away in part, since what remains was chosen for not being derivable: so that comparison decides nothing.

## 6. Tests that must pass before the freeze
- P1's synthetic tests (its section 14) at their size, 9,900 pages, with EM held to the rows of TS. So that 80 vaults can be run, EM there reads a stand-in for the
  model: a fixed random projection of the token counts. The real model then runs on one vault each of *no signal*, *planted signal* and *wording only* and must get the labels
  TS must get there.
- The model on Debian text, no links used: for 1,000 pages with four or more units, the first half of a page is closer to its own second half than to that of another random
  page in at least 90 %.
- Q2 on invented graphs: with needs drawn by popularity alone it must not hold; with planted groups that share needs it must hold; and leaving the hidden link in must raise
  footing's hits. Its scores must equal those of a second implementation to 1e-9.

P1's leak checks (section 7, as changed in 4 (8)) run on the real sample before the `scoring` line. If they fail nothing is scored, Q2 included.

## 7. Running once, and what is published
P1 section 12, with question `coanalysis-debian-1`, master seed 20261230, branch `coanalysis/debian-1`, results in `results/coanalysis-debian-1`, the same log. New purposes: `q2/cases`,
`q2/bootstrap/cases`, `q2/bootstrap/packages`. Q2 is scored in the same run, after Q1, before anything is read. Texts go only to the local model.
Published whatever they say: aggregates, every label and mark, and the scores of each item by package name. The descriptions are not published: they belong to their packages under those packages'
licences. The program rebuilds them from Debian's archive.

## 8. Limits and exposure
- Software packages, not general knowledge. Many needs are filled in by build tools, so they are reliable but partly mechanical. SN and footing may find the habits of a team or a
  language; S3, matching by group and Q2's controls look at that but cannot exclude it.
- 92 % of eligible pairs lose no text, so this run tests the removal of wording much less than the first one did.
- S3 may be weak here: there are 2,236 maintainers, many with a few packages, whose links it can hardly move. Then SN looks the same on shuffled links and gets the mark
  *a trace of how the corpus was made*. The share of pairs that stay is published, and the mark may mean no more than small maintainers.
- The version rule joins a few names that are not versions of one thing (`bzip2` and `bzip3`, `libx11` and `libx86`). Their pages are left out of both questions.
- Two thirds of linked pairs are left out, most as derivable. First alternatives and whole sources simplify Debian's own rules.
- `bge-m3` may have read these descriptions, and pages about these packages, in training. The check with own names removed limits that only in part.
- **Exposure.** None of these methods has been scored on Debian by us. On the first collection SN, KW and TS recovered with gains near 0.30, and footing had 29.5 % against 18.5 %.
- **Earlier work,** from abstracts and summaries only: recommending libraries by collaborative filtering is established (LibRec, WCRE 2013; LibSeek, TSE 2020, which also treats popularity
  bias); Zhong, Sun and Xu (arXiv:1809.02270) classify Debian packages from descriptions and dependencies; degree bias in link prediction, arXiv:2405.14985. **No claim of a new kind of method is made.**
- Before registration the plan was reviewed by two models of other families than its author's (a language model), and by a fresh model of the same family that also reran the counts. Taken up: the rule
  for planted leaks, control 2 without other needs, one level for labels and marks, the candidates of Q2, the section-wise count, the overlap rule and the reverse needs in control 2, the templates mark, the second
  bootstrap, exact definitions. Not taken up: dropping the removal of the following sentence and matching without maintainers (both would leave more to leak), a cap on pairs per page (the
  bootstrap already allows for it).

## 9. Deviations
**D1, 30 December 2026, before any score.** Section 4 (3) said that texts go in batches of 32 and are cut by the service at 8,192 tokens. On synthetic texts such batches filled the memory of
the shared graphics card and stopped the model for its other users. Now one request runs at a time; it holds at most 32 texts, and the number of texts times the square of the longest in characters
is at most 6,000². Texts are cut after 6,000 characters: 92 of 34,169 pages are longer unedited. This concerns EM only; TS still reads the whole text.

Each entry gives date, commit, what changed, why, and whether any score had been seen.
