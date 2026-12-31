# Which links appear next? `later-links-1`

**Registered on 31 December 2026** by the push of the commit that wrote this line, together with the program and its rehearsal. The registered run, Debian 12 → 13, had not been made.

## 1. Question
Given one release of Debian, which methods rank the links that appear in the **next** release above links that do not, among packages of the same section that are equally popular?
This replaces `coanalysis-debian-1`, withdrawn before any score. That plan hid recorded links; here nothing is hidden, because the links to be found did not exist yet. It shows prediction of links people later recorded, not that a suggestion is useful.

## 2. What went wrong before, and what is done about it
| Lesson | Now |
|---|---|
| The check of the embedding model used made-up words, which it cannot read | Every check uses real descriptions |
| Checks were registered before they had been tried | The whole program, checks included, first runs on an older pair of releases. Only then is the plan registered |
| Rules from another collection did not fit: one leak check could never pass, 92 % of pairs lost no text | No hiding, so no removal of wording, leak checks or invented collections |
| The way cases were chosen could give the answer away | The exclusions of section 4 use the older release only and are the same for true links and for controls. Two rules use the newer one: moves (true links only), and controls that are gone or got linked |
| Two questions, eleven rules and four marks | One question, one measure, one table of labels, one mark |
| Too much text at once stopped a shared model | One request at a time, at most 32 texts, texts cut at 6,000 characters, no retries |

## 3. Data
| | Before | After | Use |
|---|---|---|---|
| Rehearsal | Debian 11 | Debian 12 | build, test, repair; results published as a rehearsal |
| **Registered run** | Debian 12 | Debian 13 | once |

`main`, amd64, from snapshot.debian.org at 20261201T000000Z, pinned by SHA-256. Page = source package; text = descriptions of its binaries; *need* = Depends or Pre-Depends, first alternative; other links = Recommends, Suggests, Enhances. Only the older release is given to the methods. Section 10 has the files and the exact reading.

## 4. Cases and controls
**Case:** package `i` needs `b` in the newer release, and in the older one: both exist; no link of any kind joins them; neither is reachable from the other through needs; neither has another version under a similar name; neither is already an alternative that is not the first in a field of the other; their names do not nest; the text of neither names the other.
**Moves are not cases:** a pair is dropped, and counted, if `i` already needed the same binary package before and only its source changed, or if the binary that `i` now needs came from another source before.
**Controls:** up to 20 packages `c` **of the same section as `b`** whose number of needing packages in the older release is **within a tenth** of that of `b`, the closest first, ties drawn at random. They meet the same conditions with `i`, are not linked to `i` in the newer release and still exist in it. A case with fewer than 5 is dropped and counted.
So neither popularity nor the habit of a section to need another can tell the true link from its controls. Dropped cases are mostly the most popular packages: the result does not speak for them.

## 5. Methods, all frozen
Shared neighbours (**SN**), keyword search (**KW**, BM25), text similarity (**TS**, TF-IDF cosine), embeddings (**EM**, `bge-m3` cosine) and **footing**, links only. Formulas and settings are those of the first run (`crates/coanalysis/PROTOCOL.md` section 6) and of footing's first test, on another collection; section 11 gives footing. Nothing is tuned, on the rehearsal either. Baseline: **NL**, how many packages need the candidate (in the first run NL was the product of both numbers of links).
Second baseline, reported only: **sections**, how many needs lead from the section of `i` to that of the candidate, for each package of the latter. By design it is exactly 0.5 in the main comparison.
Third baseline, reported with the difference of every method from it: **maintainers**, the same count between the maintainers of `i` and of the candidate. The main comparison does not rule this habit out.

## 6. Measure and labels
**A** = the chance that the true link scores above a control of its case, ties counting half, averaged over cases. 0.5 is chance. **Gain** = A of the method − A of NL, as in the first run (there over its own NL).
Six comparisons share 5 % (99.17 % intervals): the gains of the five methods, and A of EM − A of TS. One bootstrap of 9,999 that draws the packages `i` and the needed packages `b` independently, a case counting as often as both its ends were drawn: cases share packages at both ends.

| Label | Rule |
|---|---|
| **predicts** | lower end of the gain above 0.05 |
| **no useful gain** | upper end below 0.05 |
| **undecided** | anything else |
| EM **better / worse** than TS | interval above / below 0 |

**"Predicts" means: better than popularity among packages of one section. It does not mean better than every simple habit.** If the interval of a method less *maintainers* (99.17 %) is not above 0, the paper says so in the same sentence as the label.

**One mark**, given to a method that *predicts*, at the same 99.17 % level: **"may rest on migrations"** if, among packages that dropped no need between the releases, the lower end of the gain is not above 0. (Moving from one library version to the next changes many links at once.)

**Also reported, deciding nothing:** the 20 controls of the whole archive closest in popularity, beside *sections*; different maintainers; without the ten most gained packages; recommended links instead of needs; and, as a user would meet it, the share of all qualifying new needs that are in the first 10 of all packages meeting the conditions, beside "most needed"; ties in these lists go by name.

## 7. Checks, passed on the rehearsal before registration, then repeated on the registered data before any result is shown
1. **Something to find, links:** needs already present in the older release, with that link removed, against controls chosen as in section 4. SN and footing: lower end of A above 0.55 (95 %).
2. **Something to find, text:** the first half of a page against its own second half and those of 20 random pages; repeated lines removed, pages of 40 words or more. KW, TS and EM: lower end of A above 0.55 (95 %).
3. **No view of the future:** scores are made in a folder with neither the newer release nor the key; the scoring program has no way to be given either.
4. **Second reader:** another program, sharing no code, finds the same cases, valid and closest controls, and the same score of every method for every member of every question. It says only whether they agree.

A failed check stops the run. No check is changed after registration.

## 8. Order
Build → rehearse on 11 → 12 → independent review of plan, code and rehearsal → owner approves → register by pushing plan, code and rehearsal together → on 12 → 13: cases → check 4 on them → scores of checks 1 and 2 → those checks → scores of the new links, once → check 4 on them → report → publish whatever it says → independent review of the results → paper.

## 9. Limits and exposure
- **What the rehearsals changed.** The first (`results/rehearsal-1/`) used the controls of the whole archive as the main comparison, as first planned. All five methods passed. An independent review then found that *sections* alone did as well as any method there (A 0.865 against 0.840 for the best), so passing meant little. That review also gave the gains among equally popular packages of one section, so the new comparison was chosen with nearly its result on the rehearsal known; it is stricter for every method. A mark for sections, added after the first rehearsal and still in its report, went with it. The main comparison is now the harder one of section 4, with the same labels and the same 0.05. The old one is still reported. Also after it: later alternatives are no cases; a check that no fault could fail was dropped (a random member of a set scores 0.5 on average whatever the scores are); the second reader covers every method and comparison.
- A second review found the habit of maintainers (A 0.617 on the rehearsal, against 0.654 for the best method). It was added as a reported baseline; no rule changed.
- The final rehearsal (`results/rehearsal/`) was seen in full before registration. No method was changed at any time.
- A describes these cases against these controls, not how many suggestions from a full list would be right.
- The interval holds the controls fixed and treats packages as the only source of dependence; maintainers and shared controls add some.
- Sections are coarse. A tie in the section of a source goes to the first in the alphabet, which files many libraries under `doc`, among other languages than their own: such cases are easier. With controls also of the same family of names, the reviewer found gains some 0.02 smaller on the rehearsal.
- Many needs are written by build tools, and a new link can be a new feature, a split or a migration. One ecosystem.
- Controls may include links that would have been right but nobody recorded: that pushes A down.
- `bge-m3` was published before Debian 13 but may have read development versions.
- Seen before this plan: counts for both steps, and the names of the eight packages that gained most needs in each. No method has been scored on the step 12 → 13.
- Reviewed as a design by two outside models (Codex, Antigravity). Taken up: one bootstrap over both ends, closest instead of banded controls, popularity as baseline, dropping moved binaries, the third label's name; after the first rehearsal, the harder main comparison. Not taken up: treating checks 1 and 2 as mere diagnostics, since a method that cannot find a known signal gives a result nobody can read.

## 10. Files and reading
From `snapshot.debian.org/archive/debian/20261201T000000Z/dists/<release>/main/`, `binary-amd64/Packages.xz` and `i18n/Translation-en.xz` (Debian 11: `.bz2`), SHA-256:

| File | SHA-256 |
|---|---|
| Debian 12, Packages | `9e0b5aabb2465b3d2e7a7fe27f9913846277833f7a2826e7767acccff5b588c5` |
| Debian 12, Translation-en | `a3d4a0bfd8e9242810b0885eda7c1a6e05dac15b333ddbaab03ba56f2dfa4bf0` |
| Debian 11, Packages | `1c3405444297ead864711c18e64bce4810db63b48340a2f9d81182d9f235ad71` |
| Debian 11, Translation-en | `431adfc6521fbd0a02c8d9b35fd67786c5930a5a46be28204dcdf0b73ec88d60` |
| Debian 13, Packages | `be3d7d96a040eda0505c1808cccc67f183bbc05dff0842c50f88e6c396557412` |
| Debian 13, Translation-en | `7a04715253cc2eb0165da58a5339722ccf8be41bc08b1a41f1e6b2704a66cb7a` |

- A package name leads to its source; a virtual name to its provider's source if exactly one source provides it; any other name to nothing. Versions and architectures in a field are ignored, and so are links within a source.
- *Another version*: another source has the same name once digits and dots, then hyphens at the ends, are taken out.
- *Names nest*: the folded words of one source name stand one after another in the other's, each also without usual beginnings, endings and version numbers (`USUAL` in `src/release.rs`).
- *Names the other*: a unit of the text holds, one after another, the folded words of the name of the other source or one of its binaries, two characters or more.
- *Moves*: `i` keeps a case if at least one binary name it now needs from `b` was neither asked for by `i` before nor led to another source before.
- Text: the long English description of each binary in name order, paragraphs joined, split into sentences and list items; an item with the same folded words as an earlier one of the page is left out. Folding is that of `crates/coanalysis`.
- *Dropped a need*: a source that `i` needed in the older release is not needed in the newer one, for whatever reason.
- Section: the commonest of the binaries, first in the alphabet if tied. Maintainer: that of the first binary.
- Checks 1 and 2 use up to 2,000 cases each. In check 1 popularity leaves out the removed link. In check 2 the first half is the first half of the items, the smaller if odd, and controls come from the same 2,000 pages.
- `bge-m3`, revision `73a15ad29ab604f3bdc31601849a9defe86d563f`, 1,024 numbers; the cosine is rounded to 6 decimals.
- Random draws: ChaCha20, seeded with SHA-256 of `later-links-1|20261231|<step>|<purpose>`; step `rehearsal` or `run`.

## 11. Footing
`near(x)`: packages linked to `x` in any way. `s(b)` = sum over `a` in `near(i)` with `b` in `near(a)` of 1 / ln(2 + |near(a)|). `sim(a)` = `s(a)` / √(1 + |near(a)|). The 20 packages with the largest `sim` above 0 (first by name if tied) each give `sim` / (largest `sim`) to all they need; each `a` in `near(i)` gives 0.3 to all it needs; `v(b)` = that sum / √(5 + `n(b)`), `n(b)` = how many packages need `b`. Score = z(v) + z(s) + 0.3 · z(ln(1 + n)), z = divided by (mean of the ten largest values of all packages + 1e-9).

## 12. Commands
```sh
OLD=<Packages>,<Translation-en>   NEW=<Packages>,<Translation-en>   OUT=<folder>
later-links cases   --old $OLD --new $NEW --step run --out $OUT
python3 -I second-reader/second_reader.py cases <old Packages> <old Translation-en> <new Packages> $OUT
later-links vectors --old $OLD --questions $OUT/questions.jsonl --file $OUT/vectors.bin --model <address>
later-links score   --old $OLD --vectors $OUT/vectors.bin --questions $OUT/questions.jsonl --part checks --out $OUT
later-links checks  --dir $OUT --step run     # checks 1 and 2; shows nothing else
later-links score   --old $OLD --vectors $OUT/vectors.bin --questions $OUT/questions.jsonl --part main --out $OUT
python3 -I second-reader/second_reader.py scores <old Packages> <old Translation-en> $OUT checks|main
later-links report  --dir $OUT --step run     # once, only if all agree
```
`questions.jsonl` does not say which member is the true link; `key.jsonl` does, and `score` does not take it. For check 3, `score` runs in a folder that holds neither the newer release nor the key.
