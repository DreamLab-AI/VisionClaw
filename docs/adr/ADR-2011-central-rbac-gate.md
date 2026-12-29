---
id: ADR-2011
title: One central RbacGate covers the whole /api scope; writes gate at WriteGraph, not mere Authenticated
date: 2026-08-31
decision_status: accepted
implementation_status: complete
activation_status: live
supersedes: []                   # legacy ADR-011/ADR-142 distilled — not in this tree; see lineage
superseded_by: []
verified_commit: 39ae4268ddf75e5c638c3b2c89e7b8c1ab234dcd
verified_paths: [src/middleware/rbac_gate.rs, src/utils/auth.rs]
owner: jjohare
review_trigger: addition of an /api sub-scope with a distinct auth requirement, or any change to the public-prefix allowlist
repo: visionclaw
domain: IDENTITY-authority-chain
lineage: Distils legacy ADR-011 (enforce at scope config not handler) + ADR-142 ('15+ endpoints missing auth' gap).
---

# ADR-2011 — One central RbacGate covers the whole /api scope; writes gate at WriteGraph, not mere Authenticated

## Context

Per-handler auth checks left an audited gap of 15+ `/api` endpoints with no enforcement (ADR-142).
Prefix matching on raw string segments risks `/api/administrator` inheriting `/api/admin`'s
policy. Gating writes at `Authenticated` alone would let a `Viewer` mutate the graph, because an
authenticated Viewer is still authenticated. ADR-011 required enforcement at scope config, not
scattered across handlers.

## Decision

A single middleware (`RbacGate`) computes `required_level` per `(method, whole-segment path)` across
the entire `/api` scope. Matching is whole-`/`-segment, so `/api/administrator` does not inherit
`/api/admin`. The admin surface requires `Admin` for every method; mutations require `WriteGraph`
— satisfied by Editor(→Authenticated)/Admin but refused to a Viewer(→ReadOnly). This forecloses
per-handler auth as the enforcement point and any write path gated only at `Authenticated`.

## Consequences

- New `/api` routes are covered by default; forgetting a per-handler guard no longer opens a hole.
- A public route must be added to the whole-segment allowlist explicitly, or it is gated.
- The gate enforces the level; the role model it maps to lives in ADR-2010 — the two must stay
  consistent (WriteGraph ⇔ Editor+).
- Whole-segment matching means near-miss paths (`/api/admin-x`) are treated as distinct scopes,
  which is the intended behaviour, not a bug.

## Verification

Re-checked at `4024ac777` (2026-10-19): `src/middleware/rbac_gate.rs:147` `required_level` uses
`has_segment_prefix` (`:78`) over `segments(path)` (`:73`); the public allowlist is whole-segment
(`PUBLIC_SEGMENT_PREFIXES`, `:55`); `has_segment_prefix(&segs, &["api","admin"])` → `Admin` at
`:168`; mutating methods → `Some(AccessLevel::WriteGraph)` at `:188`. `src/utils/auth.rs:41` `has_permission`
implements the lattice comparison that refuses WriteGraph to a ReadOnly (Viewer) level.
Governing doc: `docs/IDENTITY-authority-chain.md`.

## Amendment — 2026-10-19

Two changes since the last stamp, both inside this decision. (1) The gate classifies the path the
router matches, `routed_path` at `src/middleware/rbac_gate.rs:69` (`req.match_info().as_str()`),
not the raw URI: Actix decodes percent-escapes before routing, so classifying the raw path let
`/api/%73ettings/...` reach the settings handlers at the graph-write level and `/api/%61dmin`
skip the Admin rule (security review of 2026-10-18; tests `routed_path_is_the_full_decoded_path_inside_the_api_scope`
and `the_gate_classifies_the_path_the_router_matches`). Whole-segment matching is unchanged; an
encoded `/` stays encoded, so it cannot split a segment. (2) One named exception to "the admin
surface requires `Admin` for every method": `GET /api/admin/rbac/whoami` requires only
`Authenticated` (`:160-166`), because it reports the caller's own role and power-user flag and the
handler checks the caller itself (ER-26; test `whoami_is_open_to_any_signed_in_user_and_nothing_else_is`,
which also pins every other method and sub-path of `whoami` to `Admin`).

## Closeout extension — 2026-09-04

CP-01/04/05/08. Owner remains jjohare with identity/runtime maintainers. The central gate is installed on /api, with explicit public-prefix exceptions and a report mode that forwards denials. The complete/live declaration remains scoped to that implementation, not unconditional enforcement. Release builds can activate report mode using the current-date acknowledgement; construction captures the mode without per-request expiry. The whoami handler inherits the stricter central admin-prefix requirement.

**Acceptance condition:** Verify caller/target authority under concurrent changes, removal versus effective revocation, immutable/recoverable audit outcomes and response-loss retries. Exercise the composed route policy, public-prefix methods, whoami, missing identity services and report-mode lifecycle. Bind accepted behaviour to the release profile and effective process settings. Reopen on role fallback, transaction, prefix, middleware ordering or report-mode changes. See the [authority review](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/estate-review/role-authority.md) and [source receipt](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/estate-review/evidence/rbac-snapshot.json). This pass is source-only: no role mutation, HTTP request or race test ran.

## Acceptance progress — 2026-09-05

**Implemented.** The shared half of the ADR-2010/2011 acceptance.
`src/middleware/rbac_gate.rs` no longer carries its own copy of the report-mode
dated-acknowledgement rule: `GateMode::from_env` and `report_acknowledged` now
call `config::security_profile::{report_mode_requested, report_mode_acknowledged}`,
so the gate and the new boot-time assertion cannot drift apart. The
construction-time capture is unchanged, but reaching it in a production artefact
is now impossible: the ADR-2038 assertion rejects `RBAC_GATE_MODE=report` before
the listener binds, acknowledged or not.

The caller-authority and removal-versus-revocation work is recorded under
ADR-2010; the central gate is the surface that composes it.

**Tests.** `cargo test --lib --no-default-features rbac` — 13 passed, 0 failed
(existing gate tests, unchanged behaviour). `cargo test --lib --no-default-features
security_profile` — 29 passed, 0 failed, covering the shared acknowledgement
rule including the date rollover.

**Receipts.** `adr-2010-2011-rbac-caller-freshness.txt`,
`adr-2012-2038-security-profile.txt`.

**Remains open.** The composed route policy, public-prefix methods, whoami and
missing identity services are still not exercised through real routes.

## Amendment — 2026-11-20

Amendment 2026-11-20, re-verified at b188b0397 (`git diff 493148a3c..b188b0397 -- src/utils/auth.rs`). `RbacGate` still sends every non-public `/api` request through `verify_access`, and the level lattice (`has_permission`, `auth.rs:41`) is untouched. **The gate is no longer the only place a route is refused on who signed.** ADR-2205 adds `session_key_denied(method, routed_path)` inside `verify_access` (on both the reused-identity path and the fresh NIP-98 path): a request signed by a bound browser session key is refused `403 session_key_scope` for binding keys, API-key management and non-GET `/api/admin/rbac`, regardless of the principal's level. It is segment-aware over the router-decoded path, like the gate. Anything that reads "the gate decides every refusal" in this record should be read with that second, signer-scoped refusal in mind. Decision holds.

## Note — 2026-12-22 (`fix/socket-followups-2026-12-22`)

`api_routes::mount` now places one more layer in front of the whole route table, outside the gate: an upgrade to a route that is not a listed socket is answered 400 (`src/middleware/listed_sockets.rs`). No level changes. The decision holds.

## Note — 2026-12-29: candidate routes are checked by their handler while they are mounted

ADR-2281 (proposed) needs an exception to "mutations require `WriteGraph`". While `CO_ANALYSIS_EXPERIMENT` is on, the gate
asks only for a signed caller on `/api/candidates` and below, for writes too (`RbacGate::serving_candidates`). The gate knows
the key that signed, and a paired headset's own key has no role. `candidate_caller.rs` therefore finds the person first and asks
for their stored Editor role; loading a run and erasing another person's verdicts need Admin. So on these paths the handler, not
the gate, enforces the level, which the decision otherwise forecloses. No route there changes the graph. Where the handler lets
nobody in, the gate gives the refusal that its own rule gives on any other path, so that a Viewer's write is a 403 here too.
Unsigned callers are treated as everywhere else. With the experiment off, the default, and always in production, nothing is excepted.

## Last check

**Checked clause by clause on 2026-12-26 at `2092e3cfe`.** **Every clause in force holds in the source.** 13 clauses hold, 0 differ, 0 cannot be shown from the source, 1 were replaced by later amendments. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

**Holds**

- A single middleware computes the required level per (method, whole-segment path) for the entire /api scope (`src/api_routes.rs:32-39`, `src/main.rs:1053`)
- Whole-segment matching: /api/administrator does not inherit /api/admin (`rbac_gate.rs:78-85`)
- The gate classifies the router's decoded path, not the raw URI (2026-10-19) (`rbac_gate.rs:74-76`)
- The admin surface requires Admin for every method, except GET /api/admin/rbac/whoami, which needs Authenticated (`rbac_gate.rs:176-178`, `admin_rbac_handler.rs:105-109`)
- Mutations require WriteGraph, refused to a Viewer (`rbac_gate.rs:214`, `auth.rs:41-51`)
- POST /api/bots/settings-command needs WriteSettings (2026-12-22) (`rbac_gate.rs:210-212`)
- POST /api/graph-export needs only a signed-in caller (2026-12-23, ADR-2245) (`rbac_gate.rs:185-187`)
- A public route must be on the whole-segment allowlist, or it is gated; client-logs is no longer public (`rbac_gate.rs:61-66`)
- GET of a listed socket route is left to ws_upgrade::admit, which signs in the caller and checks the role (2026-12-22) (`rbac_gate.rs:167-171`, `ws_upgrade.rs:141-165`)
- An upgrade to a route that is not a listed socket is answered 400, outside the gate (2026-12-22) (`src/middleware/listed_sockets.rs`, `api_routes.rs:41-42`)
- Per-handler auth is foreclosed as the enforcement point; handlers may only narrow (`rbac_gate.rs:312-318`, `auth.rs:345-367`)
- A bound browser session key is refused 403 on key binding, API-key management and non-GET /api/admin/rbac, whatever its level (2026-11-20) (`auth.rs:223-229`)
- Report mode forwards denials only when acknowledged, and cannot be reached in a production artefact (2026-09-05) (`rbac_gate.rs:97-132`, `security_profile.rs:635-641`)

**Read since, on 2026-12-28 unless a line says otherwise.** Only what had changed in the cited files was read, not every clause again. What a line says of a commit holds for that commit.

- **`7e3f4b48e`, two sockets withdrawn (read on 2026-12-28).** `src/utils/auth.rs` changes one string in a proxy test, to the location nginx now lists. An upgrade to `/ws/mcp-relay` or `/api/multi-mcp/ws` now passes the listed-sockets filter and is answered 410 (ADR-2238, `src/middleware/listed_sockets.rs`); no upgrade is made, and any other unlisted route is still answered 400. The gate is unchanged. The decision holds.
- **`19027a6b4`, the retired proposal route (read on 2026-12-28).** `rbac_gate.rs` gains one exception: `POST /api/ontology-agent/propose`, that method and path alone, needs no sign-in, because it only answers 410 (`26f1ba536`). The route changes nothing, so no mutation is admitted below `WriteGraph` and no other write or admin path changed level. It is a public method and path outside the whole-segment prefix list, as the socket routes are. The decision holds.
- **`9bb6e66ef`, the co-analysis routes (read on 2026-12-29).** `rbac_gate.rs` can now be told that `/api/candidates` is mounted. Only then, and on those paths alone, any signed caller passes the gate, reads and writes alike; the routes' own check asks for a person with a stored Editor role (`candidate_caller.rs`). That is a second kind of exception to the write rule, and one where the handler decides: see the note of 2026-12-29 above. With the experiment off the gate behaves as before. The other clauses hold.
- **`39ae4268d`, after the final review of co-analysis (read on 2026-12-29).** `rbac_gate.rs`: while the co-analysis routes are mounted, an answer in which they have let nobody in is replaced by the 403 that the same request gets on any other path, so a Viewer's write there is a 403 again; in report mode nothing is replaced, as nothing is refused. The note of 2026-12-29 above says so now. `auth.rs`: the 403 is made in one function, and log lines cut the address of a candidate route down (`src/utils/log_path.rs`). With the experiment off the gate behaves as before. The other clauses hold.

**Kept from earlier checks.** Each point is as it was written on its day; line numbers, "above" and "at HEAD" are of that commit, and a later line, an amendment or the check above may have settled it.

- **2026-12-22, `bf02b0977`.** `/api/client-logs` leaves the public list and needs any signed-in user; every other level of `RbacGate` is unchanged.
- **2026-12-22, `e2d81189c`.** `POST /api/bots/settings-command` needs `WriteSettings`: it starts an agent told to write settings. A `GET` of a route in the socket table (`ws_upgrade::SOCKET_ROUTES`) is left to `ws_upgrade::admit`, which signs in every socket's caller and checks the role; the gate reads only headers, so it refused an upgrade signed in the subprotocol wherever `RBAC_PUBLIC_READS` was off.
- **2026-12-23, `753963027`.** One exception is added to the write rule: `POST /api/graph-export` needs a signed-in caller, so Viewers can export (ADR-2245). Every other write still needs `WriteGraph`; a gate test covers both.

**Earlier wording.** This entry replaced 11 sections on 2026-12-26; 2 of them said that they were not checked clause by clause or against the decision. Their full text, with test counts and moved line numbers, is in `git show 82fceb5d2:docs/adr/ADR-2011-central-rbac-gate.md`; a pointer elsewhere in this record to a re-verification means that text.
