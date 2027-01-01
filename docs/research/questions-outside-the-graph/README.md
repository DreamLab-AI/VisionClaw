# Questions Outside the Graph

**Epistemic Containment, Leak-Controlled Recovery, and the Serving Gap in Knowledge-Graph Link Suggestion**

**Author:** Dr John O'Hare — DreamLab AI Consulting Ltd
**Date:** 1 January 2027

## Files

- `questions-outside-the-graph.pdf` — compiled 15-page preprint
- `questions-outside-the-graph.tex` — LaTeX source (builds cleanly with `pdflatex`)
- `figures/` — four synthetic VisionClaw WebGPU desktop and Godot client screenshots (zero private corpus pages)
- `receipts/` — aggregate-only JSON receipts for many of the tables (public Debian 12→13, public English Wikipedia 6-domain replication, `coanalysis-1`, `coanalysis-fusion-1`, `coanalysis-fusion-public-1`, and live-graph blast-radius counts). They cover Table 3 (blast radius; its random baselines and Footing's strongest suggestions are in `check_blast_baseline.json`, which replaces the random `requires` row of `exp4ab_blast_radius_and_rag.json`; that file's random `is-a` row is not like for like either and is not used), Table 6 (Wikipedia), Table 7 (served-list fusion on both corpora: `coanalysis-fusion-1-report.json` and `coanalysis-fusion-public-1-report.json`; the ratio of TS to SN in Section 6.3 was computed afterwards from the published finds and is in `check_public_lists.json`), part B of Table 8 (local language-model audit on Debian), and, in part, Table 4 (the matched AUCs of `coanalysis-1`) and Table 5 (Debian top-10 recall and the exploratory fusions). They do not cover Table 2 (frame timing), part A of Table 8 (the model screen), the Debian gain intervals in Table 5, or the recovery figures for Footing

The implementation of the `visionGraph` tests, their protocols and their counts-only results, including the full `coanalysis-1` report and the model screen, are under [`crates/coanalysis`](../../../crates/coanalysis) in this repository. The public rerun of the fusion test, on 11,823 English Wikipedia articles, can be repeated by anyone: rules, corpus manifest, scripts and steps are in [`crates/coanalysis/results/coanalysis-fusion-public-1`](../../../crates/coanalysis/results/coanalysis-fusion-public-1). It is a development test (rules written before the run, not a preregistered study), and its result is undecided. The Debian protocol, freeze record and full report are not public.

## Build

Run `pdflatex` twice from this directory so cross-references settle:

```sh
pdflatex -interaction=nonstopmode -halt-on-error questions-outside-the-graph.tex
pdflatex -interaction=nonstopmode -halt-on-error questions-outside-the-graph.tex
```

## Privacy and Scope

The `visionGraph` Markdown pages (the public-tagged subset of the owner's notes) and per-pair text records are intentionally withheld from this repository. All figures use synthetic test data, and all included receipts are aggregate counts or public-corpus results (Debian 12→13 and CC BY-SA 4.0 English Wikipedia).
