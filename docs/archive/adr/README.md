# ARCHIVED — ADR (VisionClaw)

**First cut frozen:** 2026-08-31. **Do not edit records here.** Later cuts are listed by date at the end.

The records of the first cut drifted from the code and were retired in the archive cut of
2026-08-31. They are kept read-only for history and to resolve inbound cross-references.

The living decision surface is **`docs/`**:
- Architecture baseline ........... docs/BASELINE-architecture.md
- Identity / authority chain ...... docs/IDENTITY-authority-chain.md
- Identifier taxonomy ............. docs/IDENTIFIER-taxonomy.md
- Data authority & erasure ........ docs/DATA-authority-erasure.md
- Protocol registry ............... docs/PROTOCOL-registry.md
- GPU wire ABI .................... docs/GPU-wire-abi.md
- Security profiles ............... docs/SECURITY-profiles.md
- XR client ....................... docs/XR-client.md
- New ADR ledger .................. docs/adr/

New decisions go in `docs/adr/` using `docs/adr/TEMPLATE.md`.
See `docs/MIGRATION-plan.md` for the redirect table mapping legacy numbers here.

## Second cut, 2026-12-21

Records from the `ADR-2xxx` ledger that no longer describe this system, moved here with their
final status. This cut is the coordinator's recommendation, applied under the owner's general instruction; the owner may reverse it:
move the file back to `docs/adr/`, restore its status and regenerate the index.

| Record | Title | Why it is here | Where the truth now lives |
|---|---|---|---|
| [ADR-2041](ADR-2041-graph-settings-key-knowledge.md) | The knowledge-graph settings key and graph-type value are `knowledge`; `logseq` is a read-only alias for one release | Superseded by ADR-2115, which removed the `logseq` read alias this record introduced; the key is `knowledge`. | [ADR-2115](../../adr/ADR-2115-github-sync-is-optional-and-off.md) |
| [ADR-2042](ADR-2042-vault-migrate-converter.md) | `vault-migrate` is the sole Logseq→Obsidian converter — deterministic, output-dir by default, preserve-and-report | Superseded by ADR-2113; `crates/vault-migrate` is deleted and the conversion is done. | [ADR-2113](../../adr/ADR-2113-crates-vault-is-the-single-corpus-parser-and-build.md) |
| [ADR-2084](ADR-2084-9500-load-bearing-doc-correct-plan-ws-cutover.md) | Correct the stale ":9500 deprecated" and "beam+gluon" doc drift; plan the state-snapshot WS cutover | Its WebSocket cutover needs the agent-event publisher of Agentbox, which is retired; only the documentation correction was done, and the port 9500 poll remains. | `src/services/bots_client.rs`, `src/agent_events/`; [ADR-2088](../../adr/ADR-2088-bots-client-status-resolved-values.md) for how the poll is configured |
| [ADR-2085](ADR-2085-briefing-workflow-server-route-gap.md) | The briefing workflow client calls agentbox routes that do not exist | Its briefing routes were built in Agentbox, which is retired, so nothing answers the client. | No successor in this repository; the runtime move is VisionFlow ADR-2026 and Stratum D22 |
| [ADR-2096](ADR-2096-local-file-sync-uses-the-vault-parsing-entry-point.md) | Route local file sync's inclusion gate through the vault parsing entry point | Superseded by ADR-2114, which deleted `LocalFileSyncService`. | [ADR-2114](../../adr/ADR-2114-corpus-ingest-is-a-corpussource.md) |
| [ADR-2108](ADR-2108-dev-profile-arms-visionclaw-dev-mode-by-default.md) | Dev compose profile arms VISIONCLAW_DEV_MODE by default | Superseded by ADR-2039: the development bypass is off unless the operator sets it (owner ruling, 2026-11-16). | [ADR-2039](../../adr/ADR-2039-visionclaw-dev-mode-lan-local-bypass.md) |
| [ADR-2187](ADR-2187-a-cosmos-gl-2d-overview-is-built-as-a-time-boxed-reference-spike.md) | A cosmos.gl 2D overview fed with server positions is built as a time-boxed reference spike, and the Cosmograph product library is not used | Rejected spike, never built: the desktop keeps one renderer. | [ADR-2179](../../adr/ADR-2179-the-desktop-knowledge-view-is-overview-first.md) to ADR-2186 |
