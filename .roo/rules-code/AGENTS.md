# Project Coding Rules (Non-Obvious Only)

- **Type Synchronization**: Run `cargo run --bin generate_types` after modifying Rust structs exposed to frontend.
- **Local Deps**: `whelk` dependency is a local path (`./whelk-rs`), do not change to crates.io version without verifying.
- **GPU Features**: `gpu` and `ontology` features are default in `Cargo.toml`; respect `cfg(feature = "gpu")` guards.
- **Frontend Architecture**: `client/src/features/` architecture (Feature-Sliced Design inspired).
- **Workspaces** use [Stratum member access](../../README.md#attach-to-a-stratum-workspace). Prepare worker releases separately from the application stack.
