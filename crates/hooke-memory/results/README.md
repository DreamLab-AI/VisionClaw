# Results

Score files and tables for the preregistered runs. The raw per-claim outputs (`*.jsonl`, 61 MB) that
the preregistrations name were committed here and removed from the tree on 23 December 2026 to keep
checkouts small. Nothing was changed in them. To read one:

    git show 64dee47ed:crates/hooke-memory/results/p5/loo-validation.jsonl

To put them all back in a working copy:

    git checkout 64dee47ed -- crates/hooke-memory/results
