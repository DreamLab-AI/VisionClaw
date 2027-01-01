# Fusion test `coanalysis-fusion-public-1`

**Development test. Rules written before the run; not a preregistered study. Recovery of hidden recorded links. No person judged anything, no new link was found, and nothing is promoted by it.**

Freeze `86c3b5ee0b9f704232266f0eb40ef3c5419f4b457765c5ca398dc4aacaf2327d`, snapshot `baf8205272de9338fdad137b7208f56fecae8b1cf8ed4863f809c34ae8509202`.

11823 public pages; 91968 linked pairs, 82364 of them eligible. 0 of these were added since the recovery test, and are neither hidden nor scored. 20000 links that nobody had scored or tried were matched, 16286 hidden in 20 rounds. Hiding took no text from 0. 14837 were in the pool, which held at least 3726300 pairs. Of the pairs seen before, 0% have a page that was not found.

## The main comparison

SN+KW at 1000 places: **no gain shown**. Marks: none. Nothing is changed. This says nothing for or against fusion, and it is no reason for another run.

Nothing is decided about lists of another length, or about SN+TS.

## Gains

Finds per 100 places, with their ends. The first two rows belong to the main comparison; the others are figures without a label. A gain is held back if it would show that fewer than 5 links were found by one list alone or by both. The ratio is the finds of the fused list divided by those of the part, with a 95% interval. The claim asks for an estimate of at least 1.2 over both parts. No label depends on the interval of the ratio: it says how large or small the gain may be.

| List | Places | Against | Gain (lower, upper) | Ratio (95%) |
|---|---|---|---|---|
| SN+KW | 1000 | SN | -0.235 (-0.616, 0.201) | 0.91 (0.77, 1.07) |
| SN+KW | 1000 | KW | 1.135 (0.819, 1.497) | 2.03 (1.71, 2.42) |
| SN+KW | 100 | SN | 1.900 (0.576, 3.414) | 1.86 (1.22, 3.03) |
| SN+KW | 100 | KW | held back | held back |
| SN+TS | 1000 | SN | 0.300 (0.006, 0.636) | 1.12 (1.00, 1.26) |
| SN+TS | 1000 | TS | 0.575 (0.232, 0.967) | 1.26 (1.10, 1.44) |
| SN+TS | 100 | SN | 2.150 (0.783, 3.713) | 1.98 (1.32, 3.14) |
| SN+TS | 100 | TS | held back | held back |

## Do the words of the pairs add to it?

The same fusion with the second part exchanged at random among pairs of equal SN and of the same band of NL: the mean finds of 20 such lists, and the gain over them.

| List | Places | Finds, shuffled | Gain over them per 100 places | Ratio (95%) |
|---|---|---|---|---|
| SN+KW | 1000 | 248.7 | 0.992 (0.736, 1.285) | 1.80 (1.59, 2.02) |
| SN+KW | 100 | 65.4 | 0.830 (0.006, 1.772) | 1.25 (1.00, 1.51) |
| SN+TS | 1000 | 334.3 | 1.099 (0.848, 1.385) | 1.66 (1.51, 1.82) |
| SN+TS | 100 | 68.4 | 0.930 (0.117, 1.860) | 1.27 (1.04, 1.51) |

## Finds among the links whose hiding took no text

| List | Places | Fused | First part | Second part |
|---|---|---|---|---|
| SN+KW | 1000 | 0 | SN 0 | KW 0 |
| SN+KW | 100 | 0 | SN 0 | KW 0 |
| SN+TS | 1000 | 0 | SN 0 | TS 0 |
| SN+TS | 100 | 0 | SN 0 | TS 0 |

## What each list found

The last two are controls: a list that uses the other method only to order ties.

| List | In the first 100 | In the first 1000 | Shortest list |
|---|---|---|---|
| NL | <5 | 27 | 1000 |
| SN | 44 | 494 | 1000 |
| KW | 17 | 220 | 1000 |
| TS | 26 | 439 | 1000 |
| SN+KW | 82 | 447 | 1000 |
| SN+TS | 87 | 554 | 1000 |
| SN, ties by KW | 43 | 501 | 1000 |
| KW, ties by SN | 17 | 220 | 1000 |

Shared neighbours do as well on links shuffled within domain and tool: no.

## Secondary: the overall ranking

The chance that a hidden link stands above an unlinked pair, as in the recovery test, with 95% intervals. It decides nothing.

| List | Value (95%) |
|---|---|
| NL | 0.5010 (0.4902, 0.5118) |
| SN | 0.7173 (0.7063, 0.7282) |
| KW | 0.6820 (0.6704, 0.6935) |
| TS | 0.7401 (0.7297, 0.7507) |
| SN+KW | 0.7456 (0.7348, 0.7562) |
| SN+TS | 0.7535 (0.7430, 0.7642) |
| SN+KW less SN | 0.0283 (0.0216, 0.0347) |
| SN+KW less KW | 0.0636 (0.0555, 0.0719) |
| SN+TS less SN | 0.0362 (0.0310, 0.0415) |
| SN+TS less TS | 0.0133 (0.0082, 0.0185) |
