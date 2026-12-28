# External review reconciliation, 2026-12-28

Source check of the sixteen sub-claims of an external estate review that concern this
repository, read at VisionClaw `80f8448776284d391d24b69d99e2ac8f68ec0d43` (main, 2026-12-28).
Every verdict comes from reading the code at that commit. Nothing was built, run or deployed, and
no test was executed for this record. These notes qualify the external summary. They change no
adopted decision and no activation status.

The review appears to describe a tree from before 22 December 2026: each claim marked stale
below was repaired between 22 and 28 December, and the fixing commit is named.

The review cites identifiers of the form `VC-xx.yy`. Most of them do not exist in this
repository. Five do: `VC-26.4` (ADR-2070), `VC-36.3` (ADR-2076), `VC-22.1` (ADR-2104), `VC-06.4` (ADR-2047) and `VC-08.11` (ADR-2049). The numbering below is the review's
own (item and letter).

Verdicts: **confirmed** (the code does what is claimed), **partly** (the part that holds is
named), **stale** (was true, since repaired). No claim was found wrong outright and none was
unverifiable.

| Claim | Verdict | Evidence at `80f844877` | Where it is recorded now |
| --- | --- | --- | --- |
| 1a. A signed request to `/api/solid/*` is verified twice, so the second verification refuses it as a replay in a release build | Stale: repaired by `460ee8548` (2026-12-22), after `c16b25774` for stacked gates | The pod handlers take the signer the gate verified from the request extensions (`src/handlers/solid_proxy_handler.rs:117-131`, `:226-230`, `:1592-1596`) and verify the header themselves only where the gate did not look. `verify_access` does the same for a nested gate (`src/utils/auth.rs:328-357`). | This record only |
| 1b. The body of a pod write is not bound to the signature | Partly. A body that differs from the hash its token claims is refused (`src/middleware/signed_body.rs:43-46`, `da6a77f1e`). A token without a `payload` tag still passes with any body (`signed_body.rs:11-12`, `src/utils/nip98.rs:643`); the gate and the pod handler verify with no body (`src/utils/auth.rs:373`, `solid_proxy_handler.rs:235`). | as cited | Already in ADR-2002 ("Still open, for the owner"); no new note |
| 1c. A caller that presents only `X-Agent-Key` is refused before the handler on `/api/broker/inbox` and `POST /api/canary/*` | Confirmed, and wider than claimed: `POST /api/enrichment-proposals/{id}/decide` and `POST /api/image-gen/agent-submit` are behind the same gate | `/api` is wrapped in `RbacGate` (`src/api_routes.rs:38`); `required_level` has no rule for the key and asks `WriteGraph` of these writes (`src/middleware/rbac_gate.rs:152`, `:220`); `verify_access` knows a signature, a legacy session and the development paths, and otherwise answers 401 (`src/utils/auth.rs:270`, `:422-428`). `/broker` adds `RequireAuth::power_user()` (`src/handlers/broker_inbox_handler.rs:375`). The key checks sit in the handlers (`liveness_harness_handler.rs:40`, `enrichment_proposals_handler.rs:238`, `image_gen_handler.rs:50`). The test `no_unlisted_write_is_open_to_an_unsigned_caller` holds the gate to this (`src/api_routes.rs:436-452`). | [IDENTITY-authority-chain](../IDENTITY-authority-chain.md) (open items); ADR-2093 |
| 2a. The headset client has no TLS and refuses `wss://` | Stale: repaired by `46b18145f` (2026-12-23) | `connect_ws` opens an encrypted stream for `wss` (`xr-client/rust/src/transport.rs:135-149`; `rustls`, `tokio-rustls` and `webpki-roots` at `xr-client/rust/Cargo.toml:50-52`). `ws://` is still accepted. | This record only |
| 2c. The `codescape` submodule pin is behind the standalone repository (gitlink only) | Stale: the pin has moved three times since, from `e3b76f6` to `631d2aa` (`fcded15e1`, 2026-12-24), to `0b68195` (`3a0653c62`, 2026-12-24) and to `9c48810` (`45593c02e`, 2026-12-28) | The gitlink is `9c4881087cc5d1cedc519ce9b43c02235f9fce94`, and the commit the review names as current is an ancestor of it. | This record only. The note of 2026-11-21 in the [2 November record](external-review-2026-11-02.md) names the pin of its own date and is left as written. |
| 3a. The backup takes `shares.sqlite3` but not the share files, so a restored share answers 500 | Confirmed | `scripts/backup-sqlite.sh:81` lists `shares.sqlite3` as required and copies nothing from `data/shared/`; `open_share` answers 500 when the file cannot be read (`src/handlers/graph_export_handler.rs:473-475`). | [DATA-authority-erasure](../DATA-authority-erasure.md) (the gap was recorded; the 500 is added) |
| 3b. A share keeps private nodes, no erasure of a user reaches shares, and an expired share stays on disk until the next start | Partly. The first two hold and were already recorded as accepted and as open. The third is stale: expired shares are removed at start and every hour (`5bd148098`, `src/main.rs:895-899`, `src/services/share_contents.rs:113-146`). A share made without an expiry stays until its maker deletes it. | as cited | [DATA-authority-erasure](../DATA-authority-erasure.md) (the retention sentence is corrected) |
| 3c. No restore that is consistent across stores, no ratified recovery targets, an append-only provenance graph without redaction, credentials in a plain `.env` | Confirmed, and already recorded. The review does not mention that one tool dumps Oxigraph and the SQLite snapshots under one manifest (`crates/visionclaw-backup`, since 2026-11-16), or the measured, unratified recovery figures of 2026-12-22. | [DATA-authority-erasure](../DATA-authority-erasure.md) "Known divergences" and "Oxigraph recovery"; ADR-2102, ADR-2103 and ADR-2104 are `proposed` | Already recorded; no new note |
| 4a (this repository's half). An explicit typed-decision endpoint skips the local-only check | Stale: repaired by `19e0c7337` (2026-12-28) | Both branches of `resolve` pass through one check: declared local, and not the vendor's host (`crates/visionclaw-jev/src/config.rs:252-262`, `:305-309`, `:324`, `:342`). "Local" is the operator's declaration; the address is not otherwise examined. | This record only |
| 4c. Default launches aim typed decisions at a retired service and fall back silently | Partly. The compose default for the endpoint is empty since `bd7b63eb2` (`docker-compose.unified.yml:7`), so nothing retired is contacted. `scripts/launch.sh` still defaults `STRATUM_DECISIONS` to `external` (`:108`, `:448`, `:862`); with `VISIONCLAW_JEV` defaulting to 1 and no backend declared local, every item resolves to no endpoint and takes its fallback. The launcher prints nothing; the server logs `jev fallback … reason=no-endpoint` at info (`crates/visionclaw-jev/src/lib.rs:102-111`) and the routes answer `used: false, reason: no-endpoint` (`src/handlers/jev_handler.rs:22-24`). Comments in `docker-compose.unified.yml:2-4`, `env.example:170-171` and `env.development.template:372-373` still describe the retired proxy. | as cited | This record only. The references to the retired service belong to its retirement task and are untouched here. |
| 5a (this repository's half). The replay cache is in memory only; `urls_match` accepts an address without a host and strips `/api` | Partly. The cache is one process-wide map (`src/utils/nip98.rs:240-243`), so a restart forgets spent tokens inside the 120 s it keeps them. A second replica on the same data is not a running case: the server refuses to start unless it is the only one on its data directory and pod store (`src/main.rs:269-281`, recorded in ADR-2002). The `urls_match` part is stale: it compares origin, path and query exactly and an address without a host matches nothing (`nip98.rs:730-743`, `da6a77f1e`). | as cited | Already in ADR-2002 (process-local state, restart and replica policy); no new note |
| 5c. A graph service actor that stops is never restarted; `/readyz` stays 503 while `/healthz` answers 200 | Confirmed, and deliberate (ADR-2045 amendment of 2026-12-23) | `src/actors/graph_service_supervisor.rs:11-13`, `:547-566`; `src/handlers/consolidated_health_handler.rs:180-193`. Found beside it: the development service's healthcheck asks `/api/health`, which always answers 200 (`docker-compose.unified.yml:243`, `src/handlers/api_handler/mod.rs:30-37`); the production service asks `/readyz` (`:335`), and the file names nothing that restarts a container found unhealthy. | [BASELINE-architecture](../BASELINE-architecture.md) (actor system); ADR-2045 |
| 6b. `filter_update` rebuilds the graph view under the write lock of the client manager | Stale: repaired by `3a5a80cf9` (2026-12-23) | The view is computed on a blocking thread from a copy of the inputs; the write lock is taken only to store the result (`src/actors/client_coordinator_actor.rs:1189-1232`, `:1257`). | This record only |
| 9a. `GET /pay/{resource}` debits and forwards nothing; `POST /pay/.deposit` is 501 | Confirmed. Both answer 403 unless `PAY_ENABLED` is set to `true` or `1`; it defaults to false (`src/handlers/pay_handler.rs:99-101`). | `pay_handler.rs:509-522` (501), `:532-562` (debit, then a receipt) | [BASELINE-architecture](../BASELINE-architecture.md) (open items); ADR-2111 |
| 10a. Seven statements about physics controls and endpoints that report more than they do | Partly: two hold, one is arithmetic that holds and is the documented law, three are stale, and the seventh holds for three of the six endpoints it names. See the list below. | see below | [GPU-wire-abi](../GPU-wire-abi.md) and [PROTOCOL-registry](../PROTOCOL-registry.md) (open items) |
| 10d. The production image pipes the build through `tail` without `pipefail`, hiding a failed build | Stale: repaired by `fcd6fa059` (2026-12-28) | `Dockerfile.production:87`, `:124-125`: no pipe; the steps are joined with `&&`. | This record only |

## Claim 10a, part by part

- **Gravity is never applied in the default mode: stale.** Both force kernels are one function
  body, which applies `gravity` (`crates/visionclaw-gpu/src/cuda_sources/visionclaw_unified.cu:752-757`,
  `:1851-1856`; `89a8c02b5`, 2026-12-23).
- **No kernel reads `SimParams.layout_mode`: holds.** The field is declared at
  `visionclaw_unified.cu:93` and named nowhere else in the kernel sources; the host says so itself
  (`crates/visionclaw-domain/src/types/layout.rs:84-85`). A mode acts through the numbers the host
  resolves for it (`crates/visionclaw-domain/src/models/simulation_params.rs:569-597`) and the
  buffers it uploads.
- **The relationship spring divides by distance twice: the arithmetic holds and is the documented
  law.** `strength * (1 - rest / dist)` levels off at the stored strength (ADR-2256,
  `crates/visionclaw-gpu/src/cuda_sources/semantic_forces.cu:509-514`, `d65045a6e`).
- **The attribute spring's rest length can go negative: stale.** The weight is clamped to 0..1
  before it shortens the rest length (`semantic_forces.cu:365-368`, `d65045a6e`).
- **A layout reset leaves the settings actor on the old values: stale.** Repaired by `f62555040`
  (2026-12-23), which made a reset update the settings actor's copy; since `562e32295`
  (2026-12-28) store, settings actor and engine take the defaults together
  (`src/settings/api/settings_routes.rs:1759-1790`).
- **One user's physics change reaches every viewer: holds, and is recorded as the design.** There
  is one simulation and one physics document; a change is announced to everyone
  (`settings_routes.rs:309-321`) and needs the settings-write level. BASELINE-architecture already
  says the physics document is shared by every viewer.
- **Endpoints that answer success and do nothing: three of six hold.** `POST /api/analytics/params`
  and `POST /api/analytics/focus` send a message whose only handler logs and returns
  (`src/actors/gpu/force_compute_actor.rs:4114-4125`); `POST /api/layout/zones` counts what it was
  sent and `GET` returns an empty list (`src/handlers/layout_handler.rs:311-326`).
  `/api/constraints/apply` and `/remove` now answer 410 (`cb1c345ca`), and the GPU metrics that
  nobody measures are reported as null, not zero (`69ff58e4d`).

## Found beside the claims

- **An unassigned signer cannot write to its own pod.** Every unsafe method under `/api/solid` needs
  `WriteGraph` at the gate (`src/middleware/rbac_gate.rs:199`, `:220`), and a key without a stored
  role is a Viewer unless `RBAC_DEFAULT_ROLE=editor` (a legacy power user is Admin;
  `src/services/role_store.rs:294-309`, `:511-520`), so
  it is refused with 403 before the pod's own rules are read, `POST /api/solid/pods/init-nip98`
  included. Whether that is intended is a question for the owner; it is recorded in
  IDENTITY-authority-chain.
- **Three writes under `/api/layout` name no caller of their own.** `set_zones`,
  `set_radial_layout` and `reset_layout` take no authenticated-user extractor
  (`src/handlers/layout_handler.rs:311`, `:196`, `:328`) and are held to `WriteGraph` by the gate
  alone. None is open today; the first changes nothing, the other two do act. Recorded in
  PROTOCOL-registry.

- **A comment in the development proxy is out of date, and one setting publishes two services.**
  `nginx.dev.conf:63-65` says "`:3001` is already LAN-published in dev" (the comment records an
  owner decision of 2026-10-18; its premise changed with `c1a407a42` on 2026-11-15). It is not by default:
  `docker-compose.unified.yml:232` publishes `:3001` on `${VISIONCLAW_BIND:-127.0.0.1}` and `:649`
  publishes Codescape's `:4100` on `${CODESCAPE_PUBLISH_ADDR:-127.0.0.1}`. The same proxy forwards
  `/codescape/` to `codescape:4100` over the compose network (`nginx.dev.conf:74-77`), so setting
  `VISIONCLAW_BIND=0.0.0.0` for the headset also publishes Codescape through `:3001` when the `codescape` service is up, whatever
  `CODESCAPE_PUBLISH_ADDR` says. The compose file calls that service's authentication "open"
  until its verifier lands (`:646-648`); Codescape's own code was not read for this record.
  `nginx.production.conf` has no Codescape location. Recorded in BASELINE-architecture; the
  comment itself is configuration and is not edited here.

## The review's proposed remedies

These are the reviewer's suggestions with a reading of each. None is adopted by this record.

| Suggestion | Reading |
| --- | --- |
| The pod handler takes the verified identity from the request extensions (1a) | Sound, and it is what `460ee8548` did. |
| Require a bound body on pod writes (1b) | Sound in aim. The gate verifies before the body is read, so the working form is for the body middleware to refuse a non-empty body without a `payload` tag on chosen prefixes. It shuts out clients that mint no tag, which ADR-2002 already leaves to the owner. |
| List the agent-key routes in the gate, or move service callers to signed requests (1c) | Listing is sound only if exact methods and paths are listed and the handler's check stays the one guard. Signed requests are the cleaner course: a shared static key has no replay protection. A design choice, not made here. |
| A TLS connector in the headset client; move the submodule pin (2a, 2c) | Both done before the review reached this repository. |
| Persist or share the replay cache (5a) | Sound for more than one replica. ADR-2002 already records that the cache is process-local by design and that one process per data directory is a condition of starting, so the replica case is closed by rule and the restart case remains; refusing sign-ins for one cache lifetime after a start would also close the restart case, at the cost of 120 s. |
| Restart or re-wire a lost child actor (5c) | Re-wiring needs every holder of the address to be told, which is why ADR-2045 chose to report. Leaving the process when a child is lost, so that the restart policy acts, is the smaller change; it is the owner's choice. |

The external priorities are a proposed order of remedy, not adopted design changes. Source
reading and runtime behaviour remain distinct: no claim above was reproduced against a running
server.
