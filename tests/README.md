# Server tests

Each `tests/*.rs` file is its own cargo target; subfolders hold fixtures only. Most tests
live beside the code in `src/` and `crates/`.

    cargo test                          # the root crate
    cargo test --workspace              # every workspace crate
    cargo test --test <file-stem>       # one file from this folder
    scripts/gpu-physics-gate.sh         # the GPU gate; its header lists the card settings

Tests deleted from this folder are indexed, with the commit that last held them live, in
[ADR-2238](../docs/adr/ADR-2238-retired-code-is-deleted-and-indexed-by-commit.md).
