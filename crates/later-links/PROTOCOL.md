# Which links appear next? `later-links-1`

Draft with its rehearsal. Registered only when this line says so.

## 1. Question
Given one release of Debian, which methods rank the links that appear in the **next** release above comparable links that do not?
This replaces `coanalysis-debian-1`, withdrawn before any score. That plan hid recorded links; here nothing is hidden, because the links to be found did not exist yet. It shows prediction of links people later recorded, not that a suggestion is useful.

## 2. What went wrong before, and what is done about it
| Lesson | Now |
|---|---|
| The check of the embedding model used made-up words, which it cannot read | Every check uses real descriptions |
| Checks were registered before they had been tried | The whole program, checks included, first runs on an older pair of releases. Only then is the plan registered |
| Rules from another collection did not fit: one leak check could never pass, 92 % of pairs lost no text | No hiding, so no removal of wording, leak checks or invented collections |
| The way cases were chosen could give the answer away | Exclusions use the older release only and are the same for true links and for controls |
| Two questions, eleven rules and four marks | One question, one measure, one table of labels |
| Too much text at once stopped a shared model | One request at a time, at most 32 texts, texts cut at 6,000 characters, no retries |

## 3. Data
| | Before | After | Use |
|---|---|---|---|
| Rehearsal | Debian 11 | Debian 12 | build, test, repair; results published as a rehearsal |
| **Registered run** | Debian 12 | Debian 13 | once |

`main`, amd64, from snapshot.debian.org at 20261201T000000Z, pinned by SHA-256. Page = source package; text = descriptions of its binaries; *need* = Depends or Pre-Depends, first alternative; other links = Recommends, Suggests, Enhances. Only the older release is given to the methods. Section 10 has the files and the exact reading.

## 4. Cases and controls
**Case:** package `i` needs `b` in the newer release, and in the older one: both exist; no link of any kind joins them; neither is reachable from the other through needs; neither has another version under a similar name; their names do not nest; the text of neither names the other.
**Moves are not cases:** a pair is dropped, and counted, if `i` already needed the same binary package before and only its source changed, or if the binary that `i` now needs came from another source before.
**Controls:** for each case the 20 packages `c` closest to `b` in how many packages needed them in the older release (ties drawn at random) that meet the same conditions with `i` there, are not linked to `i` in the newer release and still exist in it.
Same `i` and nearly the same popularity. What popularity still explains is measured, not assumed away (section 6). Expected: some 2,000 cases (2,583 before the last exclusions, from 1,546 packages).

## 5. Methods, all frozen
Shared neighbours (**SN**), keyword search (**KW**, BM25), text similarity (**TS**, TF-IDF cosine), embeddings (**EM**, `bge-m3` cosine) and **footing**, links only. Formulas and settings are those of the first run (`crates/coanalysis/PROTOCOL.md` section 6) and of footing's first test, on another collection; section 11 gives footing. Nothing is tuned, on the rehearsal either. Baseline: **NL**, how many packages need the candidate.

## 6. Measure and labels
**A** = the chance that the true link scores above a control of its case, ties counting half, averaged over cases. 0.5 is chance. **Gain** = A of the method − A of NL, as in the first run.
Six comparisons share 5 % (99.17 % intervals): the gains of the five methods, and A of EM − A of TS. One bootstrap of 9,999 that draws the packages `i` and the needed packages `b` independently, a case counting as often as both its ends were drawn: cases share packages at both ends.

| Label | Rule |
|---|---|
| **predicts** | lower end of the gain above 0.05 |
| **no useful gain** | upper end below 0.05 |
| **undecided** | anything else |
| EM **better / worse** than TS | interval above / below 0 |

**Two marks**, given to a method that *predicts*, at the same 99.17 % level:
- **"may rest on migrations"** if, among packages that dropped no need between the releases, the lower end of the gain is not above 0. (Moving from one library version to the next changes many links at once.)
- **"may only know the section"** if, with the 20 controls drawn from the section of `b`, the lower end of the gain is not above 0. (A Python package needs Python packages: knowing the section is no discovery.) *Added after the rehearsal, which showed that this is most of the gain. It can only weaken a claim.*

**Also reported, deciding nothing:** different maintainers; without the ten most gained packages; recommended links instead of needs; and, as a user would meet it, the share of all qualifying new needs that are in the first 10 of all packages meeting the conditions, beside "most needed".

## 7. Checks, passed on the rehearsal before registration, then repeated on the registered data before scoring
1. **Nothing to find:** the true link changes places with a random member of its set, 1,000 times. The mean A of every method is within 0.005 of 0.5.
2. **Something to find, links:** needs already present in the older release, with that link removed, against controls chosen as above. SN and footing: lower end of A above 0.55.
3. **Something to find, text:** the first half of a page against its own second half and those of 20 random pages; repeated lines removed, pages of 40 words or more. KW, TS and EM: lower end of A above 0.55.
4. **No view of the future:** for a fixed list of cases and controls the scores are the same to the last digit when the newer release is withheld. The scoring code takes only the older one.
5. **Second reader:** another program, sharing no code, finds the same cases and the same A for SN and TS. In the registered run the cases are compared before scoring and A after it; a difference in A is published and explained, not repaired in silence.

A failed check stops the run. No check is changed after registration.

## 8. Order
Build → rehearse on 11 → 12 → independent review of plan, code and rehearsal → owner approves → register by pushing plan, code and rehearsal together → checks on 12 → 13 → score once → publish whatever it says → independent review of the results → paper.

## 9. Limits and exposure
- The rehearsal was seen in full before registration (`results/rehearsal/`). Changed after it: the second mark, and nothing else. No method was changed.
- A describes these cases against these controls, not how many suggestions from a full list would be right.
- Many needs are written by build tools, and a new link can be a new feature, a split or a migration. One ecosystem.
- Controls may include links that would have been right but nobody recorded: that pushes A down.
- `bge-m3` was published before Debian 13 but may have read development versions.
- Seen before this plan: counts for both steps, and the names of the eight packages that gained most needs in each. No method has been scored on the step 12 → 13.
- Reviewed as a design by two outside models (Codex, Antigravity). Taken up: one bootstrap over both ends, closest instead of banded controls, popularity as baseline, dropping moved binaries, checks 1, 3 and 4 made able to fail, the third label's name. Not taken up: treating checks 2 and 3 as mere diagnostics, since a method that cannot find a known signal gives a result nobody can read.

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
- Checks 2 and 3 use 2,000 cases each. In check 2 popularity leaves out the removed link. In check 3 the first half is the first half of the items, the smaller if odd, and controls come from the same 2,000 pages.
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
later-links score   --old $OLD --vectors $OUT/vectors.bin --questions $OUT/questions.jsonl --out $OUT
later-links checks  --dir $OUT --step run     # checks 1 to 3; shows nothing else
later-links report  --dir $OUT --step run     # once, only if they pass
python3 -I second-reader/second_reader.py scores <old Packages> <old Translation-en> $OUT
```
`questions.jsonl` does not say which member is the true link; `key.jsonl` does, and `score` does not take it. For check 4, `score` runs in a folder that holds neither the newer release nor the key.
