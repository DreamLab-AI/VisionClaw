# Protocol: hidden-link recovery by the simple methods (run `coanalysis-1`)
**Registered** by the commit that adds this file as `PROTOCOL.md`, pushed before any score exists. After that commit,
changes go only in Deviations (section 19). Governing record: ADR-2276.
Candidate kind: (c), the missing link. Corpus: public pages of visionGraph `2ca362545`, input digest `ec968ec1…39b315`
(`results/census.json`). Counts only appear here; no page is named.

## 1. What this run settles
The run hides recorded links and asks whether four simple methods can find them again. It measures **recovery, not
discovery**. It scores no new discovery method, so nothing can "pass" ADR-2276 in it.

| ADR-2276 point | This run | Still open |
|---|---|---|
| 1 census | Uses it | – |
| 2 simple methods | Defines all five; compares four | One page naming the other: blind review only |
| 3 passing | Nothing. Uses its bootstrap and correction | Valid candidates, gain at `K`, the pass itself |
| 4 shuffles | Settled for the two link-based methods | Any later method |
| 5 false finds | Nothing | Blind review |
| 6 hidden links | Settled, with both leak checks | – |
| 7 similarity by part | Text and shared neighbours, apart | Other parts, combined scores |
| 8 novelty, reviewers | Nothing | All of it |
| 9 rules first | Settled for this question | Agreement thresholds |

## 2. Question, measure, decision
- **Question.** With both ends' links and removals balanced, does each of shared neighbours (SN), keyword search (KW) and
  text similarity (TS) recover hidden recorded links better than number of links (NL)?
- **Estimand.** For a uniformly drawn eligible linked pair and an unlinked pair built for it (section 5), `A_m` is the
  probability that method `m` scores a random linked pair above a random unlinked one, ties counting one half.
- **Primary measure.** The gain `g_m = A_m − A_NL`, for `m` in {SN, KW, TS}. Family of 3; intervals at `1 − 0.05/3`,
  written 98.33% (section 9).
- **Smallest useful gain: δ = 0.05.** The same size as the AUC gates of `relational-field`, fixed there before any result.

**Labels.** Each method has two intervals at 98.33%: one for `g_m`, one for `A_m − 0.5`. The second stops a gain that
comes only from NL falling below 0.5. Ends are not rounded before they are compared.

| Label | Rule |
|---|---|
| recovers | The lower ends of both intervals are above δ |
| fails | The upper end of either interval is below δ |
| undecided | Anything else |

**Marks.** They are added to a label and do not replace it.
- **May rest on leftover wording.** Given to KW or TS that **recovers**, unless its gain on the pairs that lost no text
  at either end also has a lower end above 0 (98.33%). Those are the linked pairs with no removal block at either end,
  with their matched unlinked pairs. With that mark it does not count as recovering for any later decision.
- **Trace of how the corpus was made.** Given to SN, whatever its label, if either of its two comparisons with S3 is
  labelled "vanishes" (8.3). With that mark it does not count as recovering for the stop rule.

The mark *tool-dependent* (section 11) is descriptive and changes no decision.

**Stopping.**
- A leak check that fails stops the run before any score.
- If none of SN, KW and TS is left as **recovers** or **undecided** after the marks of sections 2 and 8.3, work on
  missing links stops before blind review. A method that carries either of the two marks above is not left.
- Otherwise work may go on to blind review, under its own registration.

**Does failing here stop a method before review?** Committed now, for kind (c) only:
- A later *discovery* method tested under these rules on a fresh draw does not go to review if it **fails**. If it is
  **undecided** it may go, marked so. Reviewers' time is the scarce resource. Its own registration says how the marks
  apply to it.
- A *simple* method always supplies its list to the review, even if it fails, because point 3 needs the best simple
  method on the same draw. Naming the other page is never stopped by this run, which cannot judge it.
- For kinds that cross domains, such as (e), internal failure is only a flag.

**Departures from ADR-2276.**
- Shuffles run after the hidden-link scores, in the same process and before anything is read. The ADR puts them first.
  They act on the stop rule through the trace mark.
- `same-as` is left out of the graph.
- Equivalents are handled by leaving pairs out (4.2), not by hiding them.
- Tools on fewer than 100 pages are never held out (section 11).

**Secondary, no decision rests on them:** each `A_m`; gains between SN, KW and TS; `g_KW` and `g_TS` on the pairs that
lost no text, beside the main ones whatever the label; SN against S1, S2 and S4, and NL against all shuffles (8); SN and
NL with unbalanced links (8.4); leak-control levels (7.5); top-K (10); held-out tools (11); the subset not derivable
under wider rules (4.3); results by relation and by same or different domain. All use 95% intervals, except S1 to S3 in
8.3, which use 98.33%.

## 3. Definitions
- **Page:** a public knowledge page, as loaded by `coanalysis::corpus`. `N` = 9,900.
- **Pair:** an unordered `{a, b}`, `a ≠ b`, with every typed relation between them in either direction, inverses merged
  (`corpus::Pair`). The graph `Γ` has one edge per pair. Relation `same-as` is left out of `Γ`.
- **Linked:** an edge of `Γ`. **Unlinked:** no edge in `Γ`, and no wikilink of any kind (typed, curated `links`, body)
  between the pages in either direction. A curated or typed target that matches a page only as a spelling variant
  (`corpus::Cause::Variant`) counts as a wikilink here, but adds no edge. Pairs with a wikilink and no edge are neither
  linked nor unlinked, and are not used.
- **Tool:** the whole `generated.via` value; pages without one form the class `none`. **Domain:** the `domain` value as
  written. No public page lacks one.
- **Folded token:** NFKD, drop combining marks, lowercase, take `[a-z0-9]+` runs, then apply the spelling and plural
  folds of `coanalysis::names` to **every** token. This is a new public function. It differs from `names::norm`, which
  makes only the last word singular and does not decompose characters.
- **Names of `b`:** title, file stem, aliases, `slug` value, `resource` tail; and abbreviations. An abbreviation is
  - (i) the initials of a title of three or more words, a word being a run of letters and digits: over all words, and
    again without the words of, the, and, for, in, to; each both in the title's own case ("IoT") and in capitals
    ("IOT"); or
  - (ii) a string of 2 to 8 characters with at least two capitals, in brackets straight after a name of `b` in any
    public body.

  The label of a wikilink to `b` counts as a name of `b` only in that link. Elsewhere the same words count only if they
  are already a name of `b`.
- **Name match:** a run of whole tokens whose folded forms, joined without spaces, equal the joined folded name.
  Abbreviations, and names of four characters or fewer written all in capitals, match with case: the unfolded runs of
  letters and digits, joined, equal those of the name exactly, with an optional final `s`. Names whose joined form is
  shorter than two characters are ignored. Text is matched as written, except that a wikilink is read as its label, or
  its target if it has none.
- **Unit:** the piece of body in which names are looked for. Fenced code is one unit. Otherwise each non-empty line is
  split after `.`, `!` or `?` followed by white space and a capital, digit, quote or `[`; not after a lone letter, a
  number, or `e.g`, `i.e`, `etc`, `vs`, `cf`, `al`, `Fig`, `No`, `Dr`. Headings, bullets and table rows are lines.
- **Unit names `b`:** it has a name match for `b`, or a body wikilink that resolves to `b`.
- **Removal block for `b`:** a unit that names `b`, with the following unit. That is the next unit of the same line or,
  if the naming unit ends its line, the first unit of the next non-empty line, when that line is neither a heading, a
  bullet nor a table row. If there is no such unit, the block is the naming unit alone. Hiding removes whole blocks, for
  linked and unlinked pairs alike.
- **Counting removals.** *Blocks* are counted by their naming units, one block each. Blocks may overlap. *Units* are the
  distinct units removed: a unit in two blocks is removed, and counted, once.

## 4. Which pairs can be tested
### 4.1 Hiding
A pair is hidden whole: every relation in both directions, its inverses, the curated `links` entries between the two
pages, and every removal block of either body for the other page. One item is hidden at a time, from an otherwise
complete corpus, so items do not disturb each other and the result refers to one missing link.

### 4.2 Equivalents
Two pages are equivalent if joined by a resolved `same-as`, by a shared folded name, or by a likely-synonym rule of the
census (`names/*`). A shared folded name means titles, stems, aliases and slugs only, compared by `names::norm`;
abbreviations do not count. A link from an equivalent page would restate the hidden one. Pairs touching a page that has
an equivalent are left out, which costs little.

### 4.3 Exclusions
Applied to linked and unlinked pairs alike, in this order; each pair is counted under its first reason.
1. Either page has an equivalent (4.2).
2. Either page is one of the ten domain roots in the vocabulary: `domain` already states that link.
3. A title, stem, alias or slug of one page contains one of the other as a run of folded tokens. The name could not be
   removed.
4. Hiding would remove more than half the units of either body, counting every unit of the removed blocks. A body with
   no units passes. A body of one unit that names the other page does not.
5. **Derivable from what remains**, in either direction. With `T` the `is-a` edges as authored, and the hidden pair
   absent, `b` is derivable from `a` if one of these paths exists:
   - `T+` (one or more `is-a` steps);
   - `T* requires (T | requires)*` (`requires` is transitive);
   - `T* has-part T*`.

   These are the relations the vocabulary marks `restriction: true`, with its `transitive` flags: what the reasoner can
   conclude. Computed by breadth-first search over (page, state), one search per end per item, on uncapped paths; not by
   `vault`'s closure, which caps inherited relations. For an unlinked pair the search runs with `{u, w}` and `{v, x}`
   (section 5) absent, the graph its item is scored on.

A flag, not an exclusion: derivable when `depends-on` is added as transitive and joined with `requires`, and `part-of`
is read as reversed `has-part`. Primary results are repeated without flagged pairs.

### 4.4 Sample
All eligible pairs are listed in (lower, higher) page order and shuffled once with seed `sample`. Take them in order and
match each (section 5) until **n = 10,000** are matched. If the list ends first, use all that matched; below 5,000 the
run stops unscored. Feasibility scripts found about 34,000 eligible pairs, and matched 94.4% of 3,000 tried with the
domain, tool, degree band and number of naming units of section 5. They did not count the following units, so the run's
share may be lower.

Unused eligible pairs are **reserved**. They lend halves to section 5, but none is scored as a linked pair on `Γ`, here
or in section 8. A later method may use them, as a new question with its own registration.

## 5. The unlinked pair for each linked pair
A **half** is an ordered `(p, q)` from an eligible linked pair, seen from page `p`. Its **signature** is:
- the set of frontmatter keys on `p` that point to `q` (curated `links` included; two entries under one key count once);
- the number of removal blocks on `p` for `q`, and the number of units they remove;
- the domain of `p` and the tool of `p`;
- the degree band `floor(log2 d(p))`, with `d` counted in the unedited `Γ`.

Every eligible pair gives two halves. The pool of a signature is sorted by (page, partner). Matching runs on one thread,
in sample order.

For linked pair `(a, b)`:
1. **Pages.** Draw a half uniformly from the pool with the signature of `(a, b)` and take its page as `u`. Draw one from
   the pool with the signature of `(b, a)` and take its page as `v`. Reject unless `u ≠ v`, `{u, v} ≠ {a, b}`, `u, v` are
   unlinked, `{u, v}` is not already the unlinked pair of an earlier item, and they pass 4.3 (1) to (3).
2. **Partners.** `w` is drawn uniformly from the partners in `u`'s halves of that signature that are not neighbours of
   `v` and are not `v`; likewise `x` from `v`'s halves, not `u` and not a neighbour of `u`. This step rejects only if no
   such partner exists or `w = x`.
3. **Derivability.** Reject if `{u, v}` is derivable under 4.3 (5), with `{u, w}` and `{v, x}` absent.
4. **Text.** From `u`, remove every block for `v`. If they are fewer than the signature's number of blocks, also remove
   blocks for `w` whose naming unit does not name `v`, chosen uniformly, up to that number. A unit that names both counts
   once, as naming `v`. The same for `v`, with `x`. Reject if either page has too many blocks for the other, or too few in
   all; if the units removed differ from the signature's number; or if 4.3 (4) is broken by what was removed.
5. On a rejection start again from 1, up to 1,000 draws. Then the linked pair is **unmatched**: left out and counted by
   relation, domain, blocks and degree.

Either of `u` and `v` may be `a` or `b`, and a page may be in any number of items. The bootstrap allows for that; the
largest number of items on one page is reported.

Pairs `{u, w}` and `{v, x}` are taken out of `Γ` for this item. The blocks for `w` and `x` are the "mentions of unrelated
pages" of point 6: *unrelated* means not linked to the other page of the pair.

Both kinds of pair therefore lose the same set of frontmatter keys, the same number of blocks, the same number of units
and one neighbour per end. Exact equality, no tolerance. Shared neighbours of `u, v` are untouched, as for `a, b`.

**Degree** is matched in bands of a factor of two. `A_NL` is therefore expected within 0.01 of 0.5, and is reported.
`g_m` asks for signal beyond degree. The strength of degree without balance is measured in 8.4. The standardised
difference in `log(1 + degree)` is reported. No method under test is used to choose any pair.

## 6. The methods
All read an edited view `V` of one item: `Γ` without the hidden pairs, the edited bodies, and each page's own title and
aliases. Apart from the word counts below, they cannot reach the unedited corpus (enforced by type). `d(p)` is degree and
`Nb(p)` the neighbours in `V`. **Text of `p`:** folded tokens of two or more characters from the edited body; URLs
dropped; a wikilink read as its label, or its target if it has none; headings kept; frontmatter never read. Nothing is
trained or tuned.

| Method | Score of `{p, q}` |
|---|---|
| **NL** number of links | `d(p) · d(q)` |
| **SN** shared neighbours | size of `Nb(p) ∩ Nb(q)`, unweighted |
| **NM** one page naming the other | 1 if a unit of either body names the other page, else 0 |
| **KW** keyword search | `½ (S(p→q) + S(q→p))` |
| **TS** text similarity | cosine of the two TF-IDF vectors |

- **KW.** `Q` = the distinct folded tokens, of two or more characters, of the title and aliases of `p`; `D` = the text of
  `q`; `f` = count of `t` in `D`.
  `S(p→q) = Σ_{t∈Q} idf(t) · f·2.2 / (f + 1.2·(0.25 + 0.75·|D|/avgdl)) / Σ_{t∈Q} idf(t)`, `idf(t) = ln(1 + (M − df(t) +
  0.5)/(df(t) + 0.5))`. Dividing by the sum stops long titles from scoring higher.
- **TS.** Weight `(1 + ln f) · (ln((M + 1)/(df(t) + 1)) + 1)`, vectors scaled to length 1.
- `df`, `avgdl` and `M = N − 2` come from the unedited public bodies **without** the two pages scored, so removed text
  never enters a weight. Empty text, or a zero sum, scores 0.
- Scores are `f64`, summed in sorted token order. Ties are exact equality after rounding to 12 significant digits.

NM is 0 for every item after hiding. The run asserts this and gives it no recovery result: point 6 leaves it to the
blind review. Its count before hiding is a covariate.

## 7. Leak checks (before any score)
### 7.1 Exact balance
Assert for every item, end by end (`a` with `u`, `b` with `v`): the sets of frontmatter keys, the numbers of blocks, the
numbers of units and the numbers of neighbours removed are equal. One mismatch fails.

### 7.2 Gap classifier
- **Item input:** only the gaps. A gap is a maximal run of removed units.
- **Numeric features:** `ln(1 + units removed)`; any removed (0/1); `ln(1 + tokens removed)`; `|difference|` in units
  removed between the ends. Standardised on the training part.
- **Place:** shares of gaps by relative position in the body (10 equal bins); of removed units by type (heading, bullet,
  table row, code, prose); of gaps that hold the first unit and that hold the last. All 0 if there is no gap. The
  position `x` of a gap is the index of its first unit, from 0, divided by the number of units in the unedited body; its
  bin is `min(9, floor(10·x))`.
- **Nearby words:** distinct folded tokens among the 10 before and 10 after each gap, both pages together, set to 0/1
  and hashed (first 8 bytes of SHA-256, mod 4,096). The ten are cut at the edge of the body, and removed text is skipped.
  Every name match of any public page is first replaced by `PAGENAME`, one token.
- **Model:** logistic regression, penalty `(λ/2)‖β‖²` with `λ = 10` on the summed loss, intercept free; Newton steps to
  a gradient norm below 1e-6, at most 100. Not converging fails the check.
- **Folds:** pages are split at random into 5 groups (seed `folds`). For each of the 15 unordered group pairs `{g, h}`,
  `g = h` included, test on items whose pages lie in `g` and `h`, and train on items with no page in either. No page is
  ever in both.
- **AUC:** within each group pair, then averaged with weight (weighted linked × weighted unlinked) of the group pair. One
  with no linked or no unlinked item has weight 0. The interval is the bootstrap of section 9 on the fixed predictions,
  95%.
- **Pass:** the upper end is **below 0.55**. The limit is δ above chance. Passing shows that this classifier
  finds no gap leak as large as δ; it does not bound what a stronger one could find, or leaks that depend on the other
  page (section 17).

### 7.3 Search for remaining names
A second implementation, sharing no code with the remover beyond the table of names and the corpus's link resolver,
searches each remaining unit, read as in section 3.
- (i) Names that section 3 matches without case: join the folded tokens and search for the joined folded name.
- (ii) Names that section 3 matches with case (abbreviations, and names of four characters or fewer all in capitals):
  search the unfolded alphanumeric tokens, joined, for the exact string, with an optional final `s`.
- (iii) Any remaining body wikilink that resolves to the other page, whatever its label, is a hit.

Hits in (i) and (ii) must start and end on token boundaries. Lower-case or mixed-case forms of a name in (ii) are counted
and reported, and do not fail the check. The search (Aho–Corasick) covers every name of the other page in both bodies of
every item. **Pass:** zero hits in all items (20,000 at n = 10,000).

### 7.4 Planted leaks
Planted in copies of the real edited items, except the last row; 20 seeds each. The unplanted data must pass and the
plants must be caught.

| Check | Plant | Strengths | Must be caught |
|---|---|---|---|
| 7.1 | *Balance:* one more unit removed from one page of a linked pair | 1, 10, 100 items | every one |
| 7.2 | *Place:* all gaps moved to the first unit | 5, 10, 20, 40% of linked items | upper end ≥ 0.55 in ≥ 19 of 20 seeds at 20% and 40% |
| 7.2 | *Words:* one of 20 made-up tokens beside a gap | same | same |
| 7.2 | *Number:* one more unit removed | same | reported (7.1 decides) |
| 7.3 | *Name:* put back as title, alias, slug, wikilink with another label, abbreviation, hyphenated, plural, UK/US spelling | 1, 10, 100 items each | every one |
| 7.3 | *Blind:* one-letter misspelling; paraphrase from a fixed list of 20 patterns | 100 items each | reported: a known blind spot |
| 7.3 | *Content:* three content words of the other page placed in the unit after a gap, no name | 5, 10, 20, 40% of linked items with a gap | reported with the change in `A_KW` and `A_TS`, **on the synthetic vault only**: a known blind spot of both checks |

Place and words go only to items that have a gap; if those are fewer than the strength asks, all are used and the real
share is printed. If 20% cannot be reached, the check is not certified and fails. About 61% of eligible pairs have a gap,
so 40% should be within reach.

**On failure of 7.1 to 7.4** the run stops with nothing scored, and the failure is published. The remover, searcher or
builder may be mended; the limit, features, plants and sample seed may not change. Each repair is a deviation, and needs
a new freeze and the synthetic tests again before the next attempt. After two failed repairs the owner decides. A failed
check does not use up the scored run, because no score was made.

### 7.5 Levels of leak control
Descriptive: they show what each control is worth. Only **L3** decides anything. Same pairs at every level.

| Level | Linked pair | Unlinked pair |
|---|---|---|
| L0 | Nothing removed | Nothing removed |
| L1 | Pair out of `Γ`; body wikilinks between the pages become plain labels | Unchanged |
| L2 | L1, and the removal blocks for the other page removed | The removal blocks for the other page removed |
| **L3** | L2 | Section 5 in full |

All five methods are reported at L0 to L2 (AUC, 95% interval). KW and TS are equal at L0 and L1 by definition.

## 8. Shuffles
Only SN and NL take links as evidence, so only they are tested against shuffles. Text does not move with a shuffled
link; for KW and TS the traces of domain and tool are balanced by matching (5). Held-out tools (11) show dependence on
one tool.

### 8.1 The chain
State: `Γ`, each edge carrying its whole record (all relations and directions). Give each page a class. Every edge can be
read from either end, so there are `2·|E|` oriented edges. One step:
1. Draw an oriented edge `(a, b)` uniformly; draw a second `(c, d)` uniformly from all oriented edges with
   `class(c) = class(a)` and `class(d) = class(b)`, the first one included. Within one class both orientations of an edge
   are in the draw.
2. Propose `{a, d}` and `{c, b}`. The first record moves to `{a, d}`, `d` taking the part of `b`; the second to `{c,
   b}`, `b` taking the part of `d`.
3. Reject if it is the same edge, in either orientation; if `a = d` or `c = b`; if the two proposals are the same; or if
   either exists. **A rejected step keeps the graph and counts.** Two different edges cannot give the same two proposals:
   that test is redundant, and is made and counted all the same.

| Shuffle | Class | Kept exactly, besides whole records |
|---|---|---|
| S1 | One class | Each page's number of neighbours |
| S2 | Domain | Each page's number of neighbours **in each domain** |
| S3 | Tool | Each page's number of neighbours **stamped by each tool** |
| S4 | Domain and tool | Both jointly; descriptive |

S2 to S4 keep more than the *pair* totals the ADR asks for. That is deliberate: swaps that keep only the totals per pair
of classes need not reach every graph (arXiv:2402.09568). With per-page counts, each pair of classes is a separate
fixed-degree problem that such swaps connect. This was argued, and checked by listing all graphs on 6 pages with one and
two classes. Not kept: each page's count per relation. Every report prints this table.

### 8.2 Length and mixing
**R = 200** independent chains per shuffle, each from `Γ` with its own seed, **50·|E| steps** each; only the last state
is used, so no spacing is needed. At 10, 25 and 50·|E| record: share of original pairs present, degree assortativity,
triangles, share of pairs with one tool, steps accepted. **Mixed** if, for the first three, the mean over chains at 25
and at 50·|E| differs by less than a quarter of the standard deviation over chains at 50·|E| (divisor `R − 1`; a zero
deviation passes only if the means are equal). Assortativity is undefined when all edge ends have equal degree; then it
counts as constant. If not mixed, all chains of that shuffle go on to 200·|E|, recording at 100 and 200 and comparing
those two. If still not, it is reported as not mixed and gets no label.

A fully mixed chain fails one statistic about 1.2% of the time by chance, so an extension is sometimes needless. It is
harmless.

### 8.3 What is compared
A shuffled graph has other linked pairs, so the real sample cannot be scored on it. The **same procedure** runs on `Γ`
and on every shuffled graph `H`, using links only. Written for `H`:
- draw 10,000 different edges `(a, b)` of `H` uniformly, leaving out pages under 4.3 (1) and (2);
- for each draw `u` and its partner `w`, `v` and its partner `x`, from the ends of `H`'s edges with `domain(u) =
  domain(a)` and `domain(v) = domain(b)`. Section 5's rules that concern links hold: distinct pages, `{u, v}` unlinked
  and not used before, the partner rule, the limit of 1,000 draws. Unlinked here means no edge in `H`, and 4.3 (1) and
  (2) apply to `u` and `v` too. Tool and degree band are not matched, on `Γ` and `H` alike;
- take `{a, b}`, or `{u, w}` and `{v, x}`, out of `H`; score SN and NL; compute `A(H)`.

Text, removal blocks and derivability play no part: shuffled relations make derivations meaningless. This applies to `Γ`
too.

`A_SN(Γ)` is computed twice:
- **all links:** on edges drawn from all of `Γ`. Whenever an eligible edge is drawn it is replaced by a uniform draw from
  this run's linked pairs not yet taken; other edges are used as drawn. Reserved pairs (4.4) are thus never scored;
- **eligible links:** on eligible edges only. By the same replacement these are this run's linked pairs, all of them,
  with unlinked pairs drawn as above.

Each version is compared with the same shuffled mean: `Δ_s = A_SN(Γ) − mean_r A_SN(H_r)`. Its interval is the bootstrap
interval of `A_SN(Γ)` minus that mean, at 98.33% for S1 to S3. S4 uses 95%, descriptive. The three intervals of a version
are a family of their own, apart from the one in section 2: the 5% is per family. Also reported: mean, standard deviation
(divisor `R − 1`) and range over chains, and the rank `(1 + #{A_SN(H_r) ≥ A_SN(Γ)})/201`. `A_NL` is reported in the same
way, without a label.

| Label for SN, per version | Lower end | Upper end |
|---|---|---|
| exceeds what the shuffle keeps | above 0 | δ or more |
| exceeds, but by less than useful | above 0 | below δ |
| **vanishes** | 0 or less | below δ |
| not shown | 0 or less | δ or more |

Labels are given for both versions. SN is marked **a trace of how the corpus was made** if **either** vanishes under S3,
whatever its label in section 2. If S3 does not mix there is no label, so no mark, and SN's result is printed with that
warning.

### 8.4 Unbalanced links
On `Γ`, the linked pairs drawn for *all links* in 8.3, with the same replacement of eligible edges, against 10,000
different unlinked pairs drawn uniformly from all page pairs without an edge in `Γ`, leaving out the same pages. Hide the
linked pair and nothing else. Report `A_NL`, `A_SN` and their difference. This shows what degree alone buys in the usual
test.

## 9. Intervals
Paired page-cluster bootstrap, **B = 9,999**, seed `bootstrap`. In each replicate draw `N` pages with replacement; `c_p`
is how often `p` came up. A pair weighs

`ω(p, q) = c_p · c_q` for `p ≠ q`, and 0 for `p = q`:

two copies of one page make no pair. With linked pairs `i`, unlinked pairs `j` and method scores `s`,

`A*_m = Σ_i Σ_j ω_i ω_j [1(s_i > s_j) + ½·1(s_i = s_j)] / (Σ_i ω_i · Σ_j ω_j)`, and `g*_m = A*_m − A*_NL`.

All methods share each replicate. Items, features and fitted models are not rebuilt. For level `1 − α`, take the sorted
replicates numbered `k = floor((B + 1)·α/2)` and `B + 1 − k`. For the primary family `α = 0.05/3` exactly, so
k = 83; for 95%, k = 250. A replicate with a zero denominator is redrawn and counted.

**This interval is wide.** When pairs vary more than pages do, the product weights overstate the variance. In synthetic
trials (section 13) nominal 95% covered 99 to 100%. ADR-2276 fixes this bootstrap, so it stays; the sample size pays for
it. Errors go towards "undecided". Two things it leaves out: `u, v` share the partners `w, x` with other items, and
matching fixes one draw. Uncertainty over shuffles is reported apart.

## 10. Top K
**K = 100**: two reviewers can judge several such lists. All `2n` items (20,000 at n = 10,000) are ranked per method;
report the share of linked pairs in the top K, `P_m(K)`, and `P_m − P_NL`, 95% interval. In a replicate the list is cut
where the running weight reaches `K · Σω / 2n`, the item on the boundary counting in part. A tied group at the cut counts
by its share of linked pairs. The points at K = 50, 200 and 500 are given without intervals. Half the pool is linked, so
**0.5 is chance** and these are not discovery rates. The interval at K = 100 is 0.41 to 0.47 wide in synthetic trials
(section 13): too wide to decide on, so no label, mark or stop rule uses it.

## 11. Whole tools held out
For each tool on at least 100 pages (7 in the feasibility count; the census governs), remove its pages from the corpus
altogether, rebuild `Γ`, `df` and `avgdl`, and rescore the matches none of whose four pages `a, b, u, v` carry that tool.
The matches keep the same edits; nothing is matched again. `N` in sections 6 and 9 is then the number of pages left.
Report the number of matches, `g_m` and a 95% interval. A method that **recovers** is also marked **tool-dependent** if
any held-out interval has a lower end of 0 or less. The mark is descriptive. Fewer than 500 matches: figures only, and no
part in the mark. Nothing is trained, so this shows dependence on a tool, not transfer to a new one.

## 12. Running it once
- **Seeds.** Master 20261228. Each purpose seeds a ChaCha20 generator with SHA-256 of `coanalysis-1|20261228|<purpose>`.
  Results must not depend on the number of threads.
  - Purposes: `sample`, `match`, `folds`, `bootstrap`, `plant/<type>/<k>`, `shuffle/<s>/<r>`, `graph/<s>/<r>`,
    `graph/all`, `graph/eligible`, `open`. Tests use purposes that begin with `test/`.
  - `s` is S1 to S4; `r` runs from 0 to 199. `shuffle` drives a chain and `graph` the draws of 8.3 on its last state.
    `graph/all` and `graph/eligible` are the two versions on `Γ`, and `open` the unlinked pairs of 8.4. `type` is the
    plant's name in 7.4, in lower case, and `k` runs from 0 to 19.
  - Bootstrap: replicate `r`, from 0, uses ChaCha stream number `r` under the purpose's key; redraws continue that stream.
    Every bootstrap of the run uses the purpose `bootstrap`.
  - Integers are drawn with `gen_range` of `rand` 0.8 on 32-bit values.
- **Freeze.** The runner computes: SHA-256 over sorted (path, file SHA-256) of the crate's sources, `Cargo.lock`, the
  sources of `vault-core` and `vault`, and `PROTOCOL.md`; the toolchain; the snapshot digest. It refuses to score unless
  they equal the committed `results/coanalysis-1/FREEZE.json`. It then records the commit in `results/RUNS.jsonl`, and
  requires a clean tree apart from `RUNS.jsonl`. The per-file manifest stays in the private folder; only its SHA-256 is
  published. No file name, title or per-page hash is published.
- **Order.** Commit and push this file → build the code → synthetic tests (section 14) → commit code and freeze → draw
  and edit → leak checks → push the `scoring` line → scores → shuffles → report.
- **One run.** The remote is the public repository's branch that holds this file. The runner refuses unless the commit is
  on it. It appends `scoring` to `RUNS.jsonl`, commits and pushes that line, checks the push, and only then scores. It
  refuses any snapshot digest for which the remote log holds `complete`, or a `scoring` line not followed by `crashed`,
  whatever the question text. `question` is the fixed string `coanalysis-1`. A later question (4.4) has its own
  registration and its own log.
- **Log.** `RUNS.jsonl` is append-only. Each line holds question, snapshot digest, freeze digest, commit, state
  (`prepared`, `checks-failed`, `scoring`, `complete`, `crashed`) and time.
- **Output.** All output goes to one temporary directory in the private folder, renamed once at the end. Nothing in it is
  readable as a score before then, and progress lines give stage names only. After the rename the public part is copied
  to `results/coanalysis-1`, and `complete` is appended and pushed.
- **Crash.** The process ended after `scoring` was pushed and without that rename. A `crashed` line
  gives the exit status and the last stage, and is pushed before a rerun. Everything is rerun from the start with the same
  seeds, both attempts logged. At most one rerun with the same freeze. A rerun with changed code after `scoring` began needs the owner's decision; it is a deviation with
  its diff and a new freeze, and is reported beside the main result, if there is one, as such.
- **Not** a crash: a surprising result, a missing output found later, a bug found after the results were read. That last
  is published with the results; the corrected analysis is labelled exploratory.
- **Before the run** nobody computes a method score, a comparison of scores or a shuffle comparison on the real corpus.
  Rehearsals use the synthetic vault.

## 13. Precision, from synthetic data only
**Model.** Pages 9,900; popularity log-normal (median 11, spread 1.15 on the log scale, cut at 900). For a pair `{a, b}`
with `y` = 1 if linked, `s_m = μ_m·y + τ(g_a + g_b) + h·y(k_a + k_b) + e`: all terms standard normal, `g` and `k` drawn
per page and method, `e` correlated 0.3 between methods, `μ_NL = 0`. Settings (μ, τ, h): (0, 0, 0), (0.4, 0.3, 0),
(0.4, 0.3, 0.3), (0.42, 0.5, 0.3).

**From one-off Python scripts, kept privately.** 480 trials each.

| n | Width of the 98.33% interval for a gain | Chance of a lower end above δ at a true gain of about 0.10 | Coverage, nominal 98.33% |
|---|---|---|---|
| 2,000 | 0.09 to 0.10 | 0.36 to 0.78 | 1.00 |
| 5,000 | 0.06 | 0.93 to 1.00 | 1.00 |
| **10,000** | 0.040 to 0.045 | 1.00 | 0.998 to 1.00 |

These trials used 400 replicates, not 9,999; one method against NL; only the gain's interval, not the second condition of
section 2; and independent draws that skip the construction of section 5.

A true gain of 0.085 or more is labelled **recovers**, and one of 0.015 or less **fails**, in at least 95% of synthetic
runs. Between about 0.03 and 0.07 the usual label is **undecided**. These figures were worked out from the widths and
spreads of the trials at n = 10,000, under the same limits.

The top-K interval at K = 100 was 0.41 to 0.44 wide. The gap classifier, on made-up gaps (20 trials each; 512 hash
buckets, not 4,096): no leak gave AUC 0.500, upper end 0.514, never flagged; 10% planted, flagged in 85 to 95%; 20%
planted, always. The *number* plant at 20% was flagged in 25%, which is why 7.1 exists.

**From the crate's own test** (`tests/coverage.rs`): the interval rule of section 9, n = 10,000, 1,000 trials in each of
the four settings, B = 999.

| Interval | Coverage |
|---|---|
| Each `A_m`, 95% | 0.996 to 1.000 |
| Gain, 95% | 0.998 to 1.000 |
| Gain, 98.33% | 1.000 |
| Top-K gain, K = 100, 95% | 0.999 to 1.000; mean width 0.42 to 0.47 |

With the registered rule the 98.33% width at n = 10,000 is 0.041 to 0.047. These trials too have one method against NL and
skip section 5.

## 14. Synthetic tests that must pass first
A generator writes a vault of Markdown pages with known truth, read by the real loader. A "full" vault has 9,900 pages and
n = 10,000. A row that gives no number uses one full vault. All must pass on the frozen code.

| Test | Passes if |
|---|---|
| **No signal:** links drawn by degree and domain, text unrelated; 20 full vaults | Mean `A_NL` within 0.01 of 0.5; mean `A_m` within 0.015 of 0.5 for SN, KW and TS; "recovers" never |
| **Planted signal:** communities and shared topics set for gains of about 0.15; 20 full vaults | SN, KW, TS "recover" in all 20 |
| **Below δ:** gains of about 0.01; 20 full vaults | "recovers" never; "fails" at least 18 times per method |
| **Wording only:** the sole signal is pages naming each other; 20 full vaults | Mean `A_NM` and `A_KW` above 0.55 at L0; mean `A_KW` and `A_TS` within 0.01 of 0.5 at L3 |
| **Wording with follow-on:** the same, with the *content* plant of 7.4 | No pass mark: the change in `A_KW` and `A_TS` is reported |
| **Leaks:** every plant of 7.4 | As in 7.4, and the unplanted vault passes |
| **Ordinary-word abbreviation:** unplanted; a page's abbreviation is also an ordinary lower-case word in other bodies | 7.3 passes, and the lower-case forms are counted |
| **Tool trace, links:** links drawn by tool only | SN exceeds S1 and vanishes under S3 |
| **Tool trace, text:** one template per tool, links drawn by tool only | TS "fails" at L3 |
| **Coverage:** 1,000 trials at n = 10,000, B = 999, in the four settings of section 13 | At least 0.94 for 95% and 0.975 for 98.33%. Coverage near 1 is expected and printed |
| **Top-K coverage:** same, K = 100; the truth is the mean of 2,000 separate samples per setting | At least 0.94, or the top-K interval is not shown |
| **Shuffles:** all graphs on 6 pages, classes of 6, 3+3, 2+4 | Every graph reached; uniform by chi-squared, p > 0.001; kept counts exact |
| **Exact values:** AUC with ties, BM25, cosine, derivability, bootstrap weights on hand-worked cases | Equal to 1e-12 |
| **Determinism:** 1 and 40 threads | Identical output bytes |

## 15. What is recorded
**Private**, in a private folder, never in the repository:
- per item: id, linked or not, matched partner, draw number; each method's score and rank at L0 to L3;
- per item: degrees, domains, tools, relations, keys removed, blocks removed, units removed, tokens removed, units naming
  the other page, wide-rule flag;
- every pair not used, with its exclusion reason, and every unmatched pair; classifier predictions and fold; chain
  traces; the per-file manifest of the snapshot.

**Public**, in `results/coanalysis-1`: aggregates, every label and mark, exclusion and unmatched counts, balance table,
the largest number of items on one page, both leak checks with detection at each strength, the lower-case and mixed-case
forms counted in 7.3, what each shuffle kept and its acceptance rate, freeze, SHA-256 of each private file. The run log is
`results/RUNS.jsonl`. Counts below 5 are printed as "<5". Failures are published in the same place.

## 16. Prior exposure
**This corpus's links have been scored before, so the run is not blind to the likely direction.** Methods close to SN
and TS did well in one of these. The draft of this protocol, its review and their one-off scripts computed no method
score, comparison or shuffle on real data.
1. `relational-field` H1 (10 November, visionGraph `d8277151a`): link AUC 0.830 to 0.918 with random and 0.631 to 0.745
   with same-domain unlinked pairs for the main arms; 78% of a gain survived a degree-preserving shuffle.
2. `relational-field` D3 pilot and sweep (7 November, older snapshots): AUC about 0.56 to 0.60.
3. **Reported, not verified:** an unrecorded internal check of 19 November, in two parts. One withheld 10% of relations
   and gave precision among 2,000 proposals of 22.8% for Adamic–Adar (a weighted SN), 21.2% for similarity of
   definitions, 2.9% for layout and 0.02% for random pairs. The other judged displaced pages by hand. ADR-2204's layout
   comparison may have used the same withheld links.
4. ADR-2275 to 2278: 9,900 pages; 37% of linked pairs share a tool, 30% shuffled, 35% with domains kept; 37% of
   `bridges-to` repeated in a body; 29% against 3% naming the other once links are removed; about 4.5 million unlinked
   pairs with a shared neighbour; 33 shared names.
5. The census (`results/census.json`): 101,051 linked pairs; degree median 11, largest 737; 53.5% within one domain;
   37.9% share a tool; 40.9% name the other page in text; 19 resolved `same-as`; 3,879,001 unlinked pairs with a shared
   neighbour; 45.5% of typed links repeated in a body; 3,872 curated and 173 typed targets that match only as a spelling
   variant.
6. Counted for the draft with one-off scripts:
   - 101,041 linked pairs without `same-as`; 10 root pages; tools on 3,904, 1,696, 1,340, 953, 934, 528 and 288 pages, and
     five smaller groups.
   - First reason for exclusion: `same-as` 1,227; root 2,341; nested names 2,686; over half the units 150; derivable
     60,570; **34,067 eligible**, on 8,704 pages, at most 257 per page.
   - In a sample, 64% of linked pairs are derivable under 4.3 (5), 76% under the wide rule, and 22% of random unlinked
     pairs under 4.3 (5).
   - 62% of halves have no unit naming the other page. Matching on keys, naming units and domain worked for 99.6% of
     3,000, with at most 8 draws.
   - Median body: 17 units, 242 tokens.
7. Counted for the review with one-off scripts:
   - Formats: heading types and relation-style bullets, wrapped lines, fenced code.
   - Of 3,439 title initials and short capital titles, 107 fold to a lower-case word found on at least 50 pages, 9 of them
     on at least 1,000. 497 initials have a lower-case letter. When initials count as names, 504 names are shared, on
     1,259 pages.
   - Eligible pairs that lose text at 0, 1 or 2 ends: 39.3%, 47.1%, 13.6%.
   - Match rates on 3,000 eligible pairs, and reasons for rejection, for four signatures: 99.6% as in item 6; 97.1% with
     the degree band; 99.0% with the tool; 94.4% with both. A partner that was a neighbour caused 169 rejections in about
     4,300 draws.
   - Degree quantiles, the census, and the output of the scripts of item 6.

These counts set n, the exclusions, the matching keys, the case rule of 7.3 and the tool cut-off. δ, the 0.55 limit, K, R
and B did not come from them. The scripts of items 6 and 7 used `same-as` alone for equivalents, lacked wikilink labels
and bracketed abbreviations, and counted naming units, not blocks. The run's counts will therefore differ.

## 17. Limits
- "Recovers" means finding links of the kind already recorded, not true links nobody recorded.
- About two thirds of linked pairs are left out, most as derivable; both mixes of relations are printed.
- Pages may be told apart by subject, which is what KW and TS measure and is no leak.
- Neither the gap classifier nor the name search can detect leftover wording that describes the other page without naming it. Removing the following unit
  makes it rarer, and the mark of section 2 limits what may be claimed.
- Hiding takes from KW the units richest in the other page's title words. A **fails** for KW means no recovery from the
  remaining text, not that keyword search is useless. `g_KW` on the pairs that lost no text is reported beside it.
- TS and KW read links indirectly. Bodies repeat 45.5% of typed links, and some have sections that list related pages, so
  text similarity is partly shared neighbours.
- The gap classifier gives only a lower bound on what gaps reveal.

## 18. Choices made without waiting for the owner
On 28 December 2026 the owner chose that the rules be committed without waiting for his approval, and approved pushing the
branch. The choices he may still overrule before scoring are δ = 0.05, K = 100, the stop rules (section 2) and the
derivability rule (4.3 (5)). An overrule before scoring is recorded in Deviations.

## 19. Deviations
Each entry gives date, commit, what changed, why, and whether any score had been seen. Wording that proves ambiguous or
impossible while the code is built is corrected here before any score exists, each with its date and commit.

**D1 (28 December 2026, after commit `5e428b490` and the merge of the methods; no score seen, no real pair drawn or
matched).** Wording made exact while the code was built. Nothing here changes a threshold, a sample size, a seed or a
stop rule. The code follows each point.

*Names and units (section 3).*
1. A `slug` or `resource` tail that folds to the same form as a case-matched title, stem or alias of the same page is
   that name, and matches with case. Read literally, the lower-case slug of a short capital title would have matched
   every ordinary use of that word and made the case rule void.
2. A unit never ends inside a wikilink.
3. The word before a full stop, `!` or `?` runs back to white space, without leading punctuation, and is compared with
   case. Headings, bullets and table rows are split like other lines. Bullets are `-`, `*`, `+`; numbered items are
   not bullets. Table rows start with `|`. Fenced code can be a following unit.
4. "Straight after a name" (abbreviation rule ii): only white space, emphasis marks or closing quotes may lie between
   name and bracket. A bracket after a wikilink counts for the page it resolves to. The search repeats until nothing is
   added.
5. A URL is `scheme://` or `www.` up to white space, `<`, `>`, `"`, `|`, `]` or an unopened `)`. Names inside URLs
   still count as naming, as registered.
6. Known limit of the loader: a wikilink written with an escaped bar, as in some table rows, does not resolve as a
   link. Its words are still searched as names.

*Pairs (sections 4 and 5).*
7. "Slug" in 4.2 and 4.3 (3) is the publish slug as loaded (the slugged title if none is written), not the `resource`
   tail. Containment compares joined folded tokens, as a name match does.
8. A frontmatter key points to `q` only if its target resolves to `q`; spelling variants do not count.
9. The sample shuffle is Fisher–Yates from the last place down. Matching uses one stream, in this order: `u`, `v`, `w`,
   `x`, extra blocks of `u`, extra blocks of `v`; extra blocks by partial Fisher–Yates in body order; a rejection makes
   no later draw.
10. Four tests of section 5 can never reject, given the others: `w = x`, too few blocks, over half the units, and
    exclusions 1 and 2 for `{u, v}`. They are made and counted all the same.
11. Unmatched pairs are counted per pair by relation, and per end by domain, blocks and degree.

*Gap classifier (7.2).*
12. Folds: pages `0..N` are shuffled by Fisher–Yates under `folds` (from `N − 1` down to 1); the page at position `k`
    is in group `k mod 5`. An item is tested in the group pair made of its two pages' groups.
13. Numeric features are standardised with mean and standard deviation (divisor `n`) of the training part; a feature
    constant in training is 0 in both parts. Place and word features are not standardised.
14. The hash is the first 8 bytes of SHA-256 of the token's UTF-8, read big-endian, mod 4,096. Nearby words are all
    folded tokens, one-character ones included.
15. Newton starts at zero and takes full steps; the norm is Euclidean over all parameters, intercept included. Linear
    systems may be solved iteratively to a relative residual of 1e-10. Predictions are probabilities rounded to 12
    significant digits.
16. A bootstrap replicate of 7.2 is redrawn only if no group pair has both linked and unlinked weight.
17. The *number* plant adds one prose unit of 3 to 24 tokens to the first gap of a linked item that has one.

*Kept as registered, though questioned:* a bracketed abbreviation becomes a name of every page whose name ends at the
bracket, not only of the longest such name.

**D2 (28 December 2026, after commit `b908e030d`; no score seen, no real pair drawn or matched).** One rule corrected
and eight choices made exact, all found while the synthetic tests of section 14 were made to pass on invented vaults.

*Rule corrected: the trace mark (sections 2 and 8.3).*
1. The mark "a trace of how the corpus was made" is decided by the **all-links** version under S3 only. The
   eligible-links version is still computed and reported with its difference, interval and label, and gives no mark.
   Reason: 4.3 (5) removes pairs with many shared neighbours from the eligible links but not from the shuffled graphs,
   so that comparison is biased downwards. On synthetic vaults with no signal it stood at about −0.09, and in three of
   three vaults with planted communities and no tool effect SN was marked a trace although its all-links version
   exceeded S3. As registered, the rule would have reported a trace where there was none. This change is more lenient
   towards SN. Its cost is the one the review named: the all-links version includes derivable links, so a trace
   confined to eligible links could go unmarked. Both versions are printed so that a reader can see it.

*Choices made exact.*
2. 7.2: overlapping name matches become one `PAGENAME`, and the labels of links to public pages are masked. Token
   counts use names as written.
3. 7.4, gap plants: *place* moves gaps and keeps their neighbouring words; *words* adds one made-up token after the
   first gap; *number* lengthens the body by one unit. Each strength restarts its seed stream.
4. 7.4, *name*: a form is planted only where section 3 counts it as a name. A form that no page has is reported as
   untested, not as failed. Titles whose plural the folds do not undo are counted as a blind spot that remover and
   search share. Invented words take no spelling fold, so the UK/US form is tested on a small vault of its own.
5. 7.4, *content*: the three words have at least 4 characters, occur on at most 10% of pages and are not in the title,
   so KW cannot react to this plant.
6. 8.3: if this run's linked pairs run out when an eligible edge must be replaced, the edge is dropped and counted. A
   graph with fewer than 10,000 allowed edges uses all of them.
7. Small numbers: fewer than 5,000 matches is logged as `checks-failed`. A subset with fewer than 5 matches gets no
   figures. Counts of 1 to 4 are printed as "<5", and 0 as 0.
8. Run log (section 12): the local head must equal the remote tip. One rerun is allowed per freeze. The run is refused
   on a `scoring` line under another freeze, on a second `checks-failed` under the same freeze, or on three
   `checks-failed` lines in all. `prepared` is pushed together with the next line.
9. Freeze (section 12): it also covers the crate's tests and `build.rs`.

*Generator, not the test:* the below-δ synthetic vault was retuned against the registered scoring code, because its
SN gain had come out at 0.0035 where the row asks for about 0.01.

**D3 (28 December 2026; no score seen).** An addition to the prior exposure of section 16, found while the write-up
was drafted. Reported, not verified: on 19 November one language model judged 12 proposed pairs per method on an
earlier snapshot, and all 12 proposals of a text-similarity method were duplicate or alias pages. It is part of the
unrecorded internal check of item 3. It bears on TS and on the exclusion of equivalents (4.2), and changed nothing
in this protocol.

**D4 (29 December 2026, after commit `6375f4c22`; no score seen, no real pair drawn or matched).** Changes after an
independent review of the code before the freeze. The review found that some names escaped both the remover and the
search of 7.3, so that their words stayed in the text for KW and TS while the pair still counted as having lost no
text. On one synthetic wording-only vault wrapped at 80 columns the KW gain moved from −0.004 to +0.010 with 7.2 and
7.3 both passing.

*Rule changed: names across units (sections 3, 7.2, 7.3).*
1. A *paragraph* is a run of consecutive non-empty lines of prose. A blank line ends it. A heading, bullet, table row
   or block of fenced code is a paragraph of its own, and the line after it begins a new one. Numbered items are prose.
2. Names are matched in the text of a whole paragraph: its units as read, joined by one space. A match may cross a
   line break or a cut between sentences. Every unit it touches names the page and has its own removal block. In 7.2
   each such unit shows one `PAGENAME`.
3. A bracketed abbreviation may follow its name across a line break. A wikilink broken across a line is no link to the
   loader; its words are read as written.
4. The search of 7.3 has the same reach by its own code. It joins kept units that stood side by side in a paragraph,
   and not units that a removed one parted. It shares only the name table and link resolver with the remover.
5. Known limit: a name that runs from a bullet into the prose line below it is not found.

*Rule changed: bracketed names (section 3).*
6. For a title, alias or file stem of the form "X (Y)", the bracket closing at its end, X and Y are names of the page
   too, and the rule applies again to each. Y matches with case if it has 2 to 8 characters and at least two capitals;
   otherwise it is an ordinary name, also when it is a common word. That widens removal for at most 10 titles and is
   kept because it errs towards removing. Slugs are not split and initials of X are not added. Sections 4.2 and
   4.3 (3) still compare whole names.
7. Abbreviation rule (ii) also holds after a name that ends in a sign, as in "X (Y) (Z)", if the sign stands there as
   the name has it.

*Plant added (7.4, Name).*
8. The title broken across a line, at one of its spaces drawn at random, where section 3 still counts it as a name.

*Small counts (section 15).*
9. A mean, share or planted share that stands for 1 to 4, or a share that leaves 1 to 4, is held back. Where a total
   is known, the next smallest parts are held back with a "<5" until it stays open; if that cannot be done, all parts
   but 0 and the total are held back. A subset or tool that leaves out 1 to 4 pairs gets no figures. Ends with eight or
   more blocks share a row. Figures in `report.json` have six decimals. A top-K share that leaves out 1 to 4 of K is
   still printed.

*Runner (section 12).*
10. The run log is on branch `coanalysis/census-and-tests` only. A push is tried before any work. A line counts as
    pushed only when the remote log, read back, holds it. The runner refuses to log if the branch, commit, index or
    results folder is not as it left it. The run is made from a clone that nothing else uses.
11. The freeze also covers build profile, target, optimisation, compiler flags and results of the system's maths
    library. Freeze and run are refused unless the committed table of section 14 is of the same code and every row
    passed.
12. After a crash the output is deleted before the crash is logged.

*Correction.*
13. D1, item 6: for `[[Name\|label]]` only the label is searched, not the target.

*Exposure.* Counted on the snapshot with the loader, splitter and name table alone, no pair looked at: 2,933 bodies
with a paragraph of two or more prose lines; 30 bodies (30 names) that name another page only across a line break;
166 (194) only across a cut within a line; 1 (1) only between a bullet and the line below; no title that the splitter
cuts; 31 titles "X (Y)", of which 29 lack X, 30 lack Y and 28 lack both among the page's other names; in 10, Y is no
abbreviation, and in 7 of these it is one word.

**Note after the run (29 December 2026; not a deviation, the run and its report stand as published).** A fault was
found in the code that holds back small counts (`src/run/count.rs`, D4 item 9): one sum could overflow. In the release
build that made the run, an overflow wraps to a small number. Where the old and the new sum differ, the old one held
back every part that is not 0, and the total; an overflow did not always change the result, and never was less held
back. So the published report may say "held back" where a figure could have been printed, and gives no small count away.
A debug build stopped with an error at the same place. The sum now saturates.
The code digest of the freeze is of the code as it ran; this file and that source file have changed since.
