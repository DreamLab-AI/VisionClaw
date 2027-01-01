# Questions Outside the Graph

**Epistemic Containment, Leak-Controlled Recovery, and the Serving Gap in Human--AI Knowledge-Graph Exploration**

**Author:** Dr John O'Hare — DreamLab AI Consulting Ltd
**Date:** 1 January 2027

## Files

- `questions-outside-the-graph.pdf` — compiled 15-page preprint
- `questions-outside-the-graph.tex` — LaTeX source (builds cleanly with `pdflatex`)
- `figures/` — four synthetic VisionClaw WebGPU desktop and Godot client screenshots (zero private corpus pages)
- `receipts/` — aggregate-only JSON receipts for the quantitative tables and figures (public Debian 12→13, public English Wikipedia 6-domain replication, `coanalysis-1`, `coanalysis-fusion-1`, and live-graph blast-radius counts)

## Build

Run `pdflatex` twice from this directory so cross-references settle:

```sh
pdflatex -interaction=nonstopmode -halt-on-error questions-outside-the-graph.tex
pdflatex -interaction=nonstopmode -halt-on-error questions-outside-the-graph.tex
```

## Privacy and Scope

Private `visionGraph` Markdown pages and per-pair text records are intentionally withheld from this repository. All figures use synthetic test data, and all included receipts are aggregate counts or public-corpus results (Debian 12→13 and CC BY-SA 4.0 English Wikipedia).
