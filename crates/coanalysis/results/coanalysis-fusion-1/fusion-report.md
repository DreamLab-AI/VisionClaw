# Fusion test `coanalysis-fusion-1`

**Development test. Rules written before the run; not a preregistered study. Recovery of hidden recorded links. No person judged anything, no new link was found, and nothing is promoted by it.**

Corpus at commit `152252f7cf7a84e38a52355523241d7bb9d960b2` of 2026-12-28T21:54:18+01:00. This is the same corpus as in the recovery test, with a fresh draw of hidden links that leaves out every pair the earlier run scored.

Freeze `d742b0ce9bed68947989354f31b2dba942757512aa7c8234ea43370c436766c0`, snapshot `ec968ec12e304adbfc9d1f05e62572cb6ddeb147bccb37fc8a99332e6739b315`.

9900 public pages; 101046 linked pairs, 32201 of them eligible. 0 of these were added since the recovery test, and are neither hidden nor scored. 20000 links that nobody had scored or tried were matched, 18040 hidden in 20 rounds. Hiding took no text from 7334. 15813 were in the pool, which held at least 3662325 pairs. Of the pairs seen before, 0% have a page that was not found.

## The main comparison

SN+KW at 1000 places: **worse than its best part**. Marks: none. The claim does not hold. The fused list takes no place.

Nothing is decided about lists of another length, or about SN+TS.

## Gains

Finds per 100 places, with their ends. The first two rows belong to the main comparison; the others are figures without a label. A gain is held back if it would show that fewer than 5 links were found by one list alone or by both. The ratio is the finds of the fused list divided by those of the part, with a 95% interval. The claim asks for an estimate of at least 1.2 over both parts. No label depends on the interval of the ratio: it says how large or small the gain may be.

| List | Places | Against | Gain (lower, upper) | Ratio (95%) |
|---|---|---|---|---|
| SN+KW | 1000 | SN | -1.080 (-1.623, -0.459) | 0.75 (0.65, 0.86) |
| SN+KW | 1000 | KW | 2.160 (1.745, 2.634) | 2.95 (2.45, 3.59) |
| SN+KW | 100 | SN | -1.200 (-3.210, 1.099) | 0.82 (0.58, 1.16) |
| SN+KW | 100 | KW | held back | held back |
| SN+TS | 1000 | SN | -0.680 (-1.069, -0.235) | 0.84 (0.77, 0.93) |
| SN+TS | 1000 | TS | 2.385 (1.928, 2.907) | 2.86 (2.39, 3.46) |
| SN+TS | 100 | SN | -1.750 (-3.193, -0.099) | 0.74 (0.56, 0.94) |
| SN+TS | 100 | TS | held back | held back |

## Do the words of the pairs add to it?

The same fusion with the second part exchanged at random among pairs of equal SN and of the same band of NL: the mean finds of 20 such lists, and the gain over them.

| List | Places | Finds, shuffled | Gain over them per 100 places | Ratio (95%) |
|---|---|---|---|---|
| SN+KW | 1000 | 425.6 | 1.142 (0.794, 1.541) | 1.54 (1.37, 1.72) |
| SN+KW | 100 | 89.0 | 1.000 (-0.318, 2.508) | 1.23 (0.93, 1.52) |
| SN+TS | 1000 | 585.0 | 0.745 (0.437, 1.097) | 1.25 (1.15, 1.36) |
| SN+TS | 100 | 130.4 | -1.620 (-2.709, -0.374) | 0.75 (0.58, 0.92) |

## Finds among the links whose hiding took no text

| List | Places | Fused | First part | Second part |
|---|---|---|---|---|
| SN+KW | 1000 | 129 | SN 123 | KW 93 |
| SN+KW | 100 | 14 | SN 15 | KW 9 |
| SN+TS | 1000 | 105 | SN 123 | TS 101 |
| SN+TS | 100 | 12 | SN 15 | TS 12 |

## What each list found

The last two are controls: a list that uses the other method only to order ties.

| List | In the first 100 | In the first 1000 | Shortest list |
|---|---|---|---|
| NL | 0 | 29 | 1000 |
| SN | 133 | 870 | 1000 |
| KW | 25 | 222 | 1000 |
| TS | 25 | 257 | 1000 |
| SN+KW | 109 | 654 | 1000 |
| SN+TS | 98 | 734 | 1000 |
| SN, ties by KW | 130 | 898 | 1000 |
| KW, ties by SN | 25 | 222 | 1000 |

Shared neighbours do as well on links shuffled within domain and tool: no.

## Secondary: the overall ranking

The chance that a hidden link stands above an unlinked pair, as in the recovery test, with 95% intervals. It decides nothing.

| List | Value (95%) |
|---|---|
| NL | 0.5019 (0.4927, 0.5109) |
| SN | 0.8067 (0.7968, 0.8165) |
| KW | 0.7998 (0.7905, 0.8094) |
| TS | 0.7953 (0.7852, 0.8055) |
| SN+KW | 0.8690 (0.8609, 0.8770) |
| SN+TS | 0.8437 (0.8347, 0.8528) |
| SN+KW less SN | 0.0624 (0.0560, 0.0690) |
| SN+KW less KW | 0.0692 (0.0626, 0.0756) |
| SN+TS less SN | 0.0370 (0.0304, 0.0440) |
| SN+TS less TS | 0.0484 (0.0431, 0.0538) |
