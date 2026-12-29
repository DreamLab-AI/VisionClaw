---
id: ADR-2012
title: Development token and RBAC report mode have distinct activation gates
date: 2026-08-31
decision_status: accepted
implementation_status: partial
activation_status: live
supersedes: []                   # legacy ADR-011 dev-bypass clause distilled — not in this tree; see lineage
superseded_by: []
verified_commit: 39ae4268ddf75e5c638c3b2c89e7b8c1ab234dcd
verified_paths: [src/utils/auth.rs, src/middleware/rbac_gate.rs]
owner: jjohare
review_trigger: any change to the dev-auth feature gate, DEV_AUTH_LOOPBACK handling, or the report-mode ack check
repo: visionclaw
domain: IDENTITY-authority-chain
lineage: Distils legacy ADR-011's dev-bypass exception clause; a Codex HIGH finding fenced the literal token behind three compiled-out gates.
---

# ADR-2012 — Development token and RBAC report mode have distinct activation gates

## Context

Local development needs an auth shortcut, but ADR-011's dev-bypass clause was dangerous: a Codex
HIGH finding showed `Bearer dev-session-token` with an arbitrary `X-Nostr-Pubkey` previously
satisfied the whole lattice — including Admin — on any request. Separately, a stray
`RBAC_GATE_MODE=report` env var could silently downgrade all auth denials to logs in production.
Both are foot-guns that must be structurally unreachable in a release build.

## Decision

The `Bearer dev-session-token` bypass (with arbitrary `X-Nostr-Pubkey`) fires only under **all
three** of: a debug or dev-auth build, runtime `DEV_AUTH_LOOPBACK=1`, and a loopback peer
address. RBAC report-mode refuses to disable enforcement unless it is acknowledged — a debug
build, or `RBAC_REPORT_MODE_ACK` equal to today's UTC date — otherwise it logs the refusal and
stays in `Enforce`. The token is absent only when neither debug assertions nor dev-auth is enabled;
report mode can be deliberately activated in a non-debug build with its dated ack.

## Consequences

- Developers must set `DEV_AUTH_LOOPBACK=1` and hit the server from loopback for the shortcut;
  a remote peer or unset flag is rejected with a warning.
- Report-mode checks acknowledgement at construction; it does not automatically
  expire in an already-running middleware instance at UTC midnight.
- The bypass code still ships in release binaries but is fenced (feature + runtime + peer), so it
  is dead unless all gates are opened — complementary to the SECURITY release-env boot-abort (ADR-2026).
- Absorbs the SECURITY-profiles report-mode dated-ack facet — cross-ref SECURITY ADR-2027.

## Verification

Re-checked at `4024ac777` (2026-10-19): `src/utils/auth.rs:139` `dev_bypass_permitted_for_addr`
requires `DEV_AUTH_LOOPBACK=1` (`:140`) and a loopback peer; the acceptance site (`:227` onward) gates on
it and rejects with a warning otherwise. `src/middleware/rbac_gate.rs:92` `GateMode::from_env` returns
`Report` only when the acknowledgement holds (debug build or `RBAC_REPORT_MODE_ACK` = today's UTC
date), else logs the refusal (`:106`) and returns `Enforce` (`:95`, `:110`). The 2026-10-18 routed-path
change in this file (ADR-2011 amendment) does not touch the bypass or the mode gate.
Governing doc: `docs/IDENTITY-authority-chain.md`.

## Closeout extension — 2026-09-04

CP-01/04/08. Owner remains jjohare with authentication/release maintainers. Implementation is partial against the original release-unreachability and midnight-expiry claims. The literal token is gated by debug-or-dev-auth compilation, explicit runtime opt-in and the observed peer being loopback. Report mode is different: a non-debug build may enable it with a current-date acknowledgement and retain it for that middleware instance. The full dev-mode bypass in ADR-2039 is also separate and peer-agnostic.

**Acceptance condition:** Define the effective profile across feature set, all bypass/report controls, role fallbacks, peer/proxy handling and public route exceptions. Test missing versus zero-valued variables, report-mode construction/date rollover/restart, ownerless/error paths and production artefact promotion. Bind configuration and binary identity to the same pre-listener acceptance receipt. Reopen on any security-relevant setting, build feature, route exception or fallback. See the [profile review](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/estate-review/role-authority.md#profile-claims-and-effective-policy) and [source receipt](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/estate-review/evidence/security-profile-snapshot.json). The prior nine helper cases retain matching source hashes; no new live profile or network test ran.

## Acceptance progress — 2026-09-05

**Implemented.** New module `src/config/security_profile.rs`, called from
`src/main.rs` immediately before `HttpServer::new`/`bind`.

The reproduced gap — the literal dev token is triple-gated, but **report mode is
not**: a non-debug build can disable RBAC enforcement with a current-date
acknowledgement and retain it for that middleware instance — is closed at boot.
`evaluate_effective_profile(env, build, today)` is a pure function over an
injected environment snapshot, the build identity and the UTC date, so the whole
acceptance matrix runs as unit tests with no global state.

Findings, each fatal in a production artefact (no `debug_assertions`, no
`dev-auth`) and reported-only in a development build:
`ForbiddenDevVariable` (presence, not truthiness — `SETTINGS_AUTH_BYPASS=0` is a
rejection, and `DEV_AUTH_LOOPBACK` is now in the set, which ADR-2026's
`SUSPECT_ENVS` did not cover), `DevelopmentNodeEnvInContainer`,
`AllowSkipAuthArgv`, `DevAuthFeatureInArtefact`, `ReportModeRequested`
(acknowledged or not) and `ProfileDrift` / `UnknownDeclaredProfile`.

**Tests.** `cargo test --lib --no-default-features security_profile` — 29
passed, 0 failed. The missing-versus-zero-valued matrix is explicit: `VAR=0`,
`VAR=""` and `VAR=1` all reject, a missing variable does not. Report mode is
covered at construction, across the date rollover (yesterday's acknowledgement
no longer acknowledges; a future date does not pre-authorise), and on restart
(the same environment evaluated on two dates gives two answers).

**Receipts.** `docs/estate-closeout/2026-09-05/adr-2012-2038-security-profile.txt`.

**Remains open.** Binary identity is asserted from `cfg!` flags, not from an
image digest — binding configuration and artefact identity to one pre-listener
receipt still needs a build-side step. Peer/proxy handling and the full REST +
WebSocket paths are unexercised. No live profile or network test ran.

## Accepted residual risk — 2026-11-06 (security review of the ADR-2184 REST visibility gate)

The security review of the REST visibility gate (ADR-2184 precondition, branch `feat/gv-server`) found that the loopback gate's third condition is weaker than its name suggests. The check is `peer_addr().is_loopback()` (`src/settings/auth_extractor.rs:36-56`, `:200-220`; corrected 2026-11-06 — an earlier revision of this note cited a non-existent `src/middleware/auth_extractor.rs`), the TCP peer, not the original client. Behind a reverse proxy on the same host every client arrives from loopback, so with `DEV_AUTH_LOOPBACK=1` set, any client can present `Bearer dev-session-token` with an `X-Nostr-Pubkey` of its choosing and be treated as that pubkey: it reads that owner's private nodes on REST and `/wss` alike.

Operator decision (2026-11-06): accepted as is for dev. Release builds compile the path out (ADR-2037, ADR-2086), so production is unaffected. The dev host must not be published through a same-host reverse proxy while `DEV_AUTH_LOOPBACK=1` is set. Revisit if a dev or staging host is ever exposed beyond the operator's LAN; the fix would be to gate on the forwarded client address from a trusted proxy, or to refuse the dev token whenever a `Forwarded` / `X-Forwarded-For` header is present.

## Amendment — 2026-11-20

Amendment 2026-11-20, re-verified at b188b0397 (`git diff 493148a3c..b188b0397 -- src/utils/auth.rs`; the proxy change is `0df0fce98`, 2026-11-19). **The 2026-11-06 accepted residual risk is now partly closed, and the `dev_bypass_permitted` description above is incomplete.** `dev_bypass_permitted(req)` (`auth.rs:164`) no longer wraps the peer check alone: after `dev_bypass_permitted_for_addr(req.peer_addr())` (`:139`) it requires every address in `X-Real-IP` and `X-Forwarded-For` to parse and be loopback, checking every hop (a client can prepend `127.0.0.1`) and refusing an unparsable entry. A same-host reverse proxy (the dev nginx on :3001 to 127.0.0.1:4000) therefore no longer carries a remote or container-network client through the bypass when it forwards the client address. Every acceptance site now uses the request-level gate: `verify_access` (`auth.rs:307`), the settings extractor (`src/settings/auth_extractor.rs:39`, `:201`) and the `/wss` handshake (`http_handler.rs:423`, was peer-only). **What stays open:** `Forwarded` (RFC 7239) is not read, and a proxy that forwards neither `X-Real-IP` nor `X-Forwarded-For` is still indistinguishable from a local client, so the note's rule that the dev host must not sit behind a same-host proxy that strips these headers stands. `nginx` header forwarding was not observed on a running proxy. The triple gate itself (build feature, `DEV_AUTH_LOOPBACK=1`, loopback) is unchanged. Governing doc updated in the same change: `docs/IDENTITY-authority-chain.md` ("Dev-auth triple gate"). Decision holds.

## Amendment (2026-12-28): the sockets sign the development token in as `dev-user`

The position and speech sockets no longer take the key the frame names: a development
token proves no key, so both sign it in as `dev-user` (`DEV_TOKEN_USER`), as REST does
(`src/handlers/socket_flow_handler/filter_auth.rs`,
`src/handlers/speech_socket_handler.rs`; test
`the_development_sign_in_is_the_same_user_on_both_sockets`). The three gates are
unchanged. This answers the difference recorded in the check below.

## Last check

**Checked clause by clause on 2026-12-26 at `2092e3cfe`.** **The code differs from this record in the points below.** 9 clauses hold, 1 differ, 0 cannot be shown from the source, 3 were replaced by later amendments. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

**Differs**

- "The development token always signs in as `dev-user`" is true for REST only. In a development build both sockets take the name the client gives (`filter_auth.rs:173`, `speech_socket_handler.rs:971`). (VC-DEV-SOCKET-IDENTITY) **Settled at `64270c44c`.**

The decision is not changed by this note. The ids are rows of the open-work register.

**Holds**

- Gate 1: the dev-session-token code exists only in a debug or dev-auth build (`src/utils/auth.rs:309`, `src/handlers/socket_flow_handler/filter_auth.rs:164`)
- Gate 2: runtime DEV_AUTH_LOOPBACK=1 **But:** `true` counts as well. (`src/utils/auth.rs:171-176`)
- Gate 3: a loopback peer address (`src/utils/auth.rs:177-181`, `auth.rs:527`)
- Amendment 2026-11-20: every address in X-Real-IP and X-Forwarded-For must be loopback, and an unparsable entry is refused (`src/utils/auth.rs:195-213`)
- Amendment 2026-11-20: every acceptance site uses the request-level gate (`src/utils/auth.rs:317`, `src/settings/auth_extractor.rs:42`)
- A refused token is rejected with a warning (`src/utils/auth.rs:322-327`, `src/settings/auth_extractor.rs:43-47`)
- RBAC report mode stays in Enforce unless acknowledged by a debug build or RBAC_REPORT_MODE_ACK equal to today's UTC date, and logs the refusal (`src/middleware/rbac_gate.rs:97-132`, `src/config/security_profile.rs:569-590`)
- The acknowledgement is checked at construction and does not expire in a running middleware instance (`src/middleware/rbac_gate.rs:227-242`)
- Acceptance work: presence of any forbidden dev variable, a dev-auth artefact, --allow-skip-auth or profile drift is fatal in a non-debug artefact before the listener binds (`src/config/security_profile.rs:60-65`, `src/main.rs`)

**Read since, on 2026-12-28 unless a line says otherwise.** Only what had changed in the cited files was read, not every clause again. What a line says of a commit holds for that commit.

- **`7e3f4b48e`, one name for the development token (read on 2026-12-28).** The difference of 2026-12-26 is settled at `64270c44c`: `/wss` (`filter_auth.rs:193`) and `/ws/speech` (`speech_socket_handler.rs:1220`) sign the development token in as `DEV_TOKEN_USER`, whatever key the frame names. The three gates on both sockets are unchanged. `src/utils/auth.rs` changes one string in a proxy test. The other clauses hold.
- **`19027a6b4`, the retired proposal route (read on 2026-12-28).** `rbac_gate.rs` gains one exception: `POST /api/ontology-agent/propose`, that method and path alone, needs no sign-in, because it only answers 410 (`26f1ba536`). The route reads no identity, and none of the three conditions of the bypass or of report mode changed. The clauses hold.
- **`9bb6e66ef`, the co-analysis routes (read on 2026-12-29).** `rbac_gate.rs` can now be told that `/api/candidates` is mounted. Only then, and on those paths alone, any signed caller passes the gate, reads and writes alike; the routes' own check asks for a person with a stored Editor role (`candidate_caller.rs`). Neither the three conditions of the bypass nor report mode changed, and a development identity does not open these routes. The clauses hold.
- **`39ae4268d`, after the final review of co-analysis (read on 2026-12-29).** `rbac_gate.rs`: while the co-analysis routes are mounted, an answer in which they have let nobody in is replaced by the 403 that the same request gets on any other path, so a Viewer's write there is a 403 again. Report mode still refuses nothing. The three conditions of the bypass did not change, and a development identity still opens none of these routes. `auth.rs`: the 403 is made in one function, and log lines cut the address of a candidate route down (`src/utils/log_path.rs`). The clauses hold.

**Kept from earlier checks.** Each point is as it was written on its day; line numbers, "above" and "at HEAD" are of that commit, and a later line, an amendment or the check above may have settled it.

- **2026-09-05, `b0bc275f6`.** **Status stays `partial`:** binary identity is still asserted from `cfg!` flags rather than an image digest, and no live profile or network test has run.
- **2026-12-22, `bf02b0977`.** `src/utils/auth.rs`: `nip98_request_url` now builds the signed address from the server's configured origins (`src/utils/public_origin.rs`) instead of the request's `Host`; its proxy tests sign the address a client dials. The three conditions of the bypass are unchanged. The development token now always signs in as `dev-user`; it no longer takes the key a header names.
- **2026-12-22, `e2d81189c`.** `rbac_gate.rs` changes only as recorded in ADR-2011. One effect here: where `RBAC_PUBLIC_READS` is off, the gate no longer signs a development caller in on the five `/api` sockets; those open to such a caller only under `ALLOW_INSECURE_DEFAULTS`, as every other socket does. No gate of the bypass is widened. The decision holds.

**Earlier wording.** This entry replaced 11 sections on 2026-12-26; 2 of them said that they were not checked clause by clause or against the decision. Their full text, with test counts and moved line numbers, is in `git show 82fceb5d2:docs/adr/ADR-2012-dev-bypass-triple-gated.md`; a pointer elsewhere in this record to a re-verification means that text.
