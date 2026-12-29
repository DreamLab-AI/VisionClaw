---
id: ADR-2009
title: Two request-auth realms coexist — NIP-98 signatures and login-derived session bearers
date: 2026-08-31
decision_status: accepted
implementation_status: complete
activation_status: live
supersedes: []
superseded_by: []
verified_commit: 39ae4268ddf75e5c638c3b2c89e7b8c1ab234dcd
verified_paths: [src/utils/auth.rs, src/services/nostr_service.rs, src/middleware/rbac_gate.rs, client/src/services/api/authInterceptor.ts]
owner: jjohare
review_trigger: React client migrating to per-request NIP-98 signing, or any multi-tenant deployment where session-bearer mutations are unacceptable
repo: visionclaw
domain: IDENTITY-authority-chain
lineage: "legacy ADR-011, ADR-142; corrects the aspiration that NIP-98 is the sole request-auth realm"
---

# ADR-2009 — Two request-auth realms coexist — NIP-98 signatures and login-derived session bearers

> **Current state, 2026-12-28.** The MCP relay and multi-MCP sockets are withdrawn (ADR-2238) and answer 410. The note below stands for the agent-events and client-messages sockets.
>
> **Current state, 2026-12-22.** The agent-events, client-messages, MCP relay and multi-MCP sockets take a signed event only, and a legacy session does not open them. The question the note of 2026-12-21 below leaves open is settled: those sockets moved to NIP-98 (ADR-2058, Amendment of 2026-12-22). What that note says of legacy sessions on REST still holds.

> **Earlier state, 2026-12-21 (its part on the four sockets is replaced by the note above).** **Correction to the Decision.** Legacy sessions are off by default since the amendment of 2026-10-19, so they are not "accepted on REST" unless `VISIONCLAW_LEGACY_SESSIONS` is on. NIP-98 is also not the only realm agents use: the agent-events, client-messages, MCP relay and multi-MCP sockets check only a legacy session, so by default a release build refuses every client there. Whether those sockets move to NIP-98 or are retired is open.

## Context

The original draft of this record claimed NIP-98 was the *sole* request-auth
realm. Adversarial verification refuted it: `verify_access`
(`src/utils/auth.rs`), which `RbacGate` consults for **every** `/api` route
including `WriteGraph` mutations (`rbac_gate.rs:270`), carries an unconditional
legacy fallback authenticating `X-Nostr-Pubkey` + `X-Nostr-Token` headers via
`validate_session` (`src/services/nostr_service.rs:478`). The original verification found React client dependence on this path. The current
interceptor has migrated to per-request signing; see the dated closeout review
below before relying on that historical retirement constraint.

## Decision

Both realms are accepted as live, with an explicit quality ordering. **NIP-98**
(Schnorr per-request signatures + freshness window + single-use replay cache,
ADR-2002) is the primary realm and the only one the XR client and agents use.
**Legacy session bearers** (UUID minted at Schnorr-verified login, expiring
`token_expiry` after `last_seen`, plain-equality check) remain accepted on REST
for the browser client's benefit. This forecloses pretending the estate has
signature-grade non-replayability on the REST surface: a captured session
header pair is replayable until expiry, unlike a NIP-98 token.

## Consequences

- The RBAC lattice binds to the pubkey regardless of realm, so role enforcement
  is uniform; only the *transport credential* strength differs.
- ADR-2002's replay guarantees apply to the NIP-98 realm only — documentation
  and security reviews must not claim them for the whole REST surface.
- Retiring the legacy realm requires the React client to sign per-request
  (NIP-98 or equivalent) first; that migration is the recorded exit path (see
  review_trigger).
- `docs/IDENTITY-authority-chain.md` must present both realms (it does).

## Verification

`src/utils/auth.rs` ~218-260 legacy branch confirmed unconditional and
non-cfg-gated at `e0f8cd896`; `validate_session` expiry window confirmed at
`nostr_service.rs:478-488`; client dependence confirmed across five
`client/src` files (authInterceptor, restClient, endpoints, ldpClient,
contextLoader). Original sole-realm draft deleted by the adversarial verify
pass of wf_0d0794b9-02c; this record replaces it stating the dual-realm truth.

## Closeout extension — 2026-09-04

CP-01/04/05/08. Owner remains jjohare with identity/client/release maintainers. Complete/live is retained for server coexistence. The browser migration review trigger is reached: current API interceptor, settings and LDP source sign NIP-98, and eleven mocked interceptor tests pass. The old verification remains historical; it does not describe current interceptor dependence. Legacy server acceptance remains active. Session age uses mutable last_seen, not an immutable issuance timestamp.

**Acceptance condition:** Inventory every deployed credential consumer, including sockets and external clients; choose a dated compatibility/retirement contract. Verify realm precedence, body binding, effective roles, refresh/logout/revocation, persisted-session restart and rollback through real routes. Reopen on consumer migration, session lifetime/refresh changes or deployment profile changes. See [request realm review](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/estate-review/role-authority.md#request-realms-and-deferred-delegation) and [receipt](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/estate-review/evidence/auth-realms-snapshot.json). Client mocks establish header construction only; no session or deployment was changed.

## Source closeout verification — 2026-09-07

The React graph upgrade now signs its HTTP GET URL and fails before connection if signing is unavailable or declined. The server verifies the NIP-98 carrier before upgrading and never negotiates the credential subprotocol. REST already signed requests. Opaque session issuance, validation and refresh now default off; VISIONCLAW_LEGACY_SESSIONS=1/true explicitly restores compatibility for real unexpired tokens. The dual realm is conditional, superseding earlier claims of unconditional session acceptance. Remaining MCP clients and deployed proxy/reconnect acceptance remain outstanding.

Verified implementation: `1ad881cab5ed786fc112f6e50db03fd587e23ec0`. Evidence: [VisionClaw execution report](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/estate-review/closeout/2026-09-07-execution-visionclaw.md). The embedded-pod library suite passed 1,364 tests (six ignored); a subsequent focused three-test handshake suite also passes. Source verification does not assert deployment activation. Earlier dated observations remain historical.

## Amendment — 2026-10-19

Re-verified at `b4a175412`. **The Decision's second realm is conditional, and the Decision text is amended to say so**: "Legacy session bearers ... remain accepted on REST" holds only when `VISIONCLAW_LEGACY_SESSIONS` is `1` or `true`. The default is off. The 2026-09-07 source-closeout above recorded this, but the Decision and Verification sections still described an unconditional realm; `implementation_status` stays `complete` because the conditional coexistence is what is implemented. Governing doc updated in the same change: `docs/IDENTITY-authority-chain.md` (session-token section, REST-gate paragraph, trust-chain table row, dev-bypass and line citations).

**Evidence.**
- Flag: `legacy_sessions_enabled(value)` accepts only `1`/`true` (`src/services/nostr_service.rs:115`), captured once at construction from `VISIONCLAW_LEGACY_SESSIONS` (`:174-175`). When off, login returns `session_token: None` (`:439`, `:732`), and `validate_session` (`:510-512`), `get_session` (`:611-613`) and `refresh_session` (`:527`) refuse. Test: `nostr_service.rs:839-859`.
- Realm order in `verify_access` (`src/utils/auth.rs:191`): dev full bypass (debug/`dev-auth` builds only, `:211-221`), triple-gated dev bearer (`:221-260`), NIP-98 `Authorization: Nostr` with reuse of an identity an outer layer already proved (single-use replay cache protected), then the legacy header branch (`:329-365`), which has no `cfg` gate but now fails with 401 "Invalid or expired session" unless legacy sessions are on. `RbacGate` still routes every non-public `/api` request through it (`src/middleware/rbac_gate.rs:286`); the gate now classifies `req.match_info()` (the path the router matches), not the raw URI (`:64-71`, `:262`).
- The browser client has migrated: `getAuthHeaders` signs NIP-98 per request (`client/src/services/api/authInterceptor.ts:60-77`); the only other header it can send is the dev-mode `Bearer dev-session-token` plus `X-Nostr-Pubkey` (`:63-67`). No `X-Nostr-Token` is sent from `client/src`, and the XR client holds no session-token path (grep of `xr-client`: none).
- Unchanged and still true: session age is measured from the mutable `last_seen` (`nostr_service.rs:518`, freshness helper `:634`); the check is plain string equality (`:519`); the RBAC lattice binds to the pubkey whichever realm authenticated (`effective_access_level`, `auth.rs:85`); a missing credential is 401, an insufficient level 403.

**Consequence for the record.** Where this record says the REST surface "cannot claim signature-grade non-replayability", that is now a property of a deployment that opts in, not of the default. Retiring the realm is a deletion of the legacy branch and `VISIONCLAW_LEGACY_SESSIONS`, no longer a client migration; the remaining blocker is any external or MCP consumer still presenting `X-Nostr-Token`, which no in-tree inventory covers. Not verified here: `/wss`, whose credential handling moved to ADR-2058 (signed subprotocol; `?token=` rejected in release, `http_handler.rs:151-213`) and which `IDENTITY-authority-chain.md` ("WebSocket / XR client auth") still describes in its pre-ADR-2058 form; that section needs its own pass.

## Amendment — 2026-11-20

Amendment 2026-11-20, re-verified at b188b0397 (`git diff 493148a3c..b188b0397` over `src/utils/auth.rs`, `src/services/nostr_service.rs`, `client/src/services/api/authInterceptor.ts`). **A third request signer exists, and the realm order and status-code evidence above are incomplete.** ADR-2205 (amends this record) lets a browser bind one ephemeral key per session with one real signature; REST calls and `/wss` upgrades are then signed by that key, which names the principal in a signed `session` tag. `verify_access` now calls `verify_nip98_identity` (`nostr_service.rs:797`), which resolves the principal before any user is created, so the session key is never a user in its own right. Consequences for the evidence above: (1) the realm is still NIP-98 `Authorization: Nostr`, each event single-use under the same freshness window and replay cache, but the signer may be the bound key; (2) there are two new refusals besides 401 and 403: `401 session_key_expired` (`auth.rs` `session_key_expired_response`, the client re-binds once) and `403 session_key_scope` (`session_key_denied`), which bars a session key from binding keys, API-key management, non-GET `/api/admin/rbac` and the Solid proxy; (3) on the client, `computeAuthHeaders` (`authInterceptor.ts`; the function the evidence above calls `getAuthHeaders`) still signs per request through `nostrAuth.signRequest` (`:76`), which now picks the bound session key (`nostrAuthService.ts:326-339`, `signWithSessionKey` `:490`) unless the route needs the real signer (`requiresRealSigner`, `:214`); the interceptor diff itself is the dev bearer read from `nostrAuth.getDevSessionToken()` (`:64`, value still `dev-session-token`), `onSessionKeyExpired` wired to `rebindSessionKey()` (`:136`) and an identity provider for GET coalescing (`:141`). Unchanged and re-checked in `nostr_service.rs`: the legacy realm is still default-off, `legacy_sessions_enabled` (`:158`, accepts only `1`/`true`) is captured once from `VISIONCLAW_LEGACY_SESSIONS` (`:297`), login returns `session_token` only when it is on (`:562`, `:1076`), and `validate_session` (`:633`), `refresh_session` (`:649`) and `get_session` (`:734`) refuse when it is off; the freshness rule is `session_is_fresh` (`:757`) over `last_seen`. The legacy anchors cited above (`:115`, `:174-175`, `:439`, `:732`, `:510-512`, `:518-519`, `:527`, `:611-613`, `:634`) have moved to the anchors given in this paragraph. Unchanged: the legacy realm stays off by default, the RBAC lattice binds to the principal pubkey, `has_permission` (`auth.rs:41`) is untouched, and a missing credential is 401. Line anchors after `auth.rs:150` have moved (`verify_access` now begins at `:260`; the dev bearer is accepted at `:307`). `docs/IDENTITY-authority-chain.md` already carries the session-key section ("Browser session keys (ADR-2205)", `:95`). Decision holds as amended by ADR-2205.

## Last check

**Checked clause by clause on 2026-12-26 at `2092e3cfe`.** **Holds as far as the source can show.** 9 clauses hold, 0 differ, 1 cannot be shown from the source, 1 were replaced by later amendments. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

**Not shown**

- NIP-98 is the only one of the two realms agents use

**Holds**

- NIP-98 is the primary realm: per-request Schnorr signature, freshness window, single use (`src/utils/auth.rs:332-420`, `src/services/nostr_service.rs:814`)
- The legacy realm is off by default; only 1/true turns it on; when off no token is issued and validate, refresh and lookup refuse (`nostr_service.rs:159`, `docker-compose.unified.yml:16`)
- When on, a UUID session expires token_expiry after last_seen, is compared by plain equality and is replayable until expiry (`nostr_service.rs:536`, `auth.rs:423-467`)
- NIP-98 is the only one of the two realms the XR client uses **But:** a development build may also use the development token. (`xr-client/scripts/graph_scene.gd:3563-3568`)
- Agent-events, client-messages, MCP relay and multi-MCP sockets take a signed event only (note of 2026-12-22) (`src/handlers/socket_flow_handler/ws_upgrade.rs:96-142`, `src/agent_events/ingest.rs:245`)
- The RBAC lattice binds to the pubkey whichever realm authenticated; missing credential 401, insufficient level 403 (`auth.rs:396`, `src/middleware/rbac_gate.rs:312`)
- Amendment of 2026-11-20 (ADR-2205): a bound session key signs as its principal; 401 session_key_expired and 403 session_key_scope (`nostr_service.rs:847-905`, `auth.rs:223-246`)
- The browser signs per request and sends no legacy session token (`client/src/services/api/authInterceptor.ts:51-72`)
- IDENTITY-authority-chain.md presents both realms (`docs/IDENTITY-authority-chain.md:76-90`, `nostr_service.rs`)

**Read since, on 2026-12-28 unless a line says otherwise.** Only what had changed in the cited files was read, not every clause again. What a line says of a commit holds for that commit.

- **`7e3f4b48e`, session writes in order; two sockets withdrawn (read on 2026-12-28).** `src/services/nostr_service.rs` writes and removes stored sessions one at a time (only with the `redis` feature); what a session is and when it expires did not change. `src/utils/auth.rs` changes one string in a proxy test. The MCP relay and multi-MCP sockets are withdrawn (ADR-2238) and answer 410, so the clause on signed-only sockets now concerns agent-events and client-messages, which `ws_upgrade::SOCKET_ROUTES` still lists as signed only. The clauses hold.
- **`19027a6b4`, the retired proposal route (read on 2026-12-28).** `rbac_gate.rs` gains one exception: `POST /api/ontology-agent/propose`, that method and path alone, needs no sign-in, because it only answers 410 (`26f1ba536`). Neither realm, how it is verified nor how long a session lasts changed. The clauses hold.
- **`9bb6e66ef`, the co-analysis routes (read on 2026-12-29).** `rbac_gate.rs` can now be told that `/api/candidates` is mounted. Only then, and on those paths alone, any signed caller passes the gate, reads and writes alike; the routes' own check asks for a person with a stored Editor role (`candidate_caller.rs`). How either realm is verified and how long a session lasts did not change; a legacy session opens none of these routes. The clauses hold.
- **`39ae4268d`, after the final review of co-analysis (read on 2026-12-29).** `rbac_gate.rs`: while the co-analysis routes are mounted, an answer in which they have let nobody in is replaced by the 403 that the same request gets on any other path, so a Viewer's write there is a 403 again. `nostr_service.rs` and `auth.rs`: log lines cut the address of a candidate route down (`src/utils/log_path.rs`), and the 403 is made in one function. How either realm is verified and how long a session lasts did not change. Erasing one's own verdicts takes a session key bound to the person as well as their own key. The clauses hold.

**Kept from earlier checks.** Each point is as it was written on its day; line numbers, "above" and "at HEAD" are of that commit, and a later line, an amendment or the check above may have settled it.

- **2026-09-05, `b0bc275f6`.** Session age is still measured from the mutable `last_seen` (`:505`), not an immutable issuance timestamp, exactly as the 2026-09-04 closeout recorded. The bearer remains replayable until expiry; ADR-2002's guarantees still apply to the NIP-98 realm only. **Client migration unchanged in substance:** the interceptor signs per request, but the server-side legacy acceptance is still live, so the review trigger (retiring the legacy realm) is *not* yet discharged.
- **2026-12-22, `bf02b0977`.** `src/services/nostr_service.rs`: the login that mints a legacy session takes only a fresh, single-use NIP-98 event for its own address. Sessions stay off by default, and four program sockets no longer take one (ADR-2058). A session's user is now found from its token alone (`session_user`, `get_session`): `X-Nostr-Pubkey` is read nowhere, and the informational `/api/auth/nostr` reads that accepted it without proof answer 401.

**Earlier wording.** This entry replaced 18 sections on 2026-12-26; 4 of them said that they were not checked clause by clause or against the decision. Their full text, with test counts and moved line numbers, is in `git show 82fceb5d2:docs/adr/ADR-2009-dual-request-auth-realms.md`; a pointer elsewhere in this record to a re-verification means that text.
