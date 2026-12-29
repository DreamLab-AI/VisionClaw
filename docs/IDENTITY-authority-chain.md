---
title: Identity & Authority Chain
doc_id: VC-IDENTITY
version: 0.1.20
status: draft-for-ratification
verified_commit: 
changelog:
  - "0.1.20 (2026-12-29): Agentbox is no longer cited as a live counterpart; the proposed peer node key has no holder today (ADR-2161, current-state note). No rule or invariant changed."
  - "0.1.19 (2026-12-29): the candidate routes after their final review (ADR-2281, points 2, 3 and 9): a refused caller gets exactly the answer of an unknown path, a headset's key reads and judges only, and erasing one's own verdicts asks for no role. No invariant changed."
  - "0.1.18 (2026-12-29): what a refused caller of the candidate routes is told, with the known tell (ADR-2281, point 9). No rule changed."
  - "0.1.17 (2026-12-28): who may judge a co-analysis candidate, and what a verdict is not (ADR-2281, proposed; off by default). `RbacGate` lets any signed caller through to `/api/candidates` while it is mounted; the routes ask for the role themselves."
  - "0.1.16 (2026-12-28): two open items from the external review of 2026-12-28: the agent key alone does not pass the `/api` gate, and a signer without a role cannot write to its own pod. No rule changed."
  - "0.1.15 (2026-12-28): the sockets `/ws/mcp-relay` and `/api/multi-mcp/ws` are withdrawn (ADR-2238)."
  - "0.1.14 (2026-12-28): the development token section says that the two sockets take the key the message names; only REST signs in as `dev-user`. No rule changed."
  - "0.1.13 (2026-12-25): PROPOSED sentence: the forum's record of a decision is the one that counts (ADR-2262, decision 13). Invariants untouched."
  - "0.1.12 (2026-12-26): the questions that wait for the owner are listed, with their register ids. No rule changed."
  - "0.1.11 (2026-12-24): the presence handshake is a NIP-98 event naming server, room and challenge (ADR-2264, proposed)."
  - "0.1.10 (2026-12-24): a desk enters a presence room with the key its graph socket proved, through the same admission (ADR-2260, proposed)."
  - "0.1.9 (2026-12-23): a presence room that is not private admits only keys with a role in the role store (ADR-2236); it admitted any key."
  - "0.1.8 (2026-12-23): line citations refreshed on the merged tree; no rule changed."
  - "0.1.7 (2026-12-23): handlers take power-user standing from the stored role; one table lists every path that changes a shared fact and the authority it checks."
  - "0.1.6 (2026-12-22): no header names the caller: `X-Nostr-Pubkey` is not read; `/api/client-logs` needs a signed-in user."
  - "0.1.4 (2026-12-21): WebSocket token items brought to the code (ADR-2044, ADR-2058); Agentbox items closed."
  - "0.1.5 (2026-12-21): room admission, first step (ADR-2157 decisions 8 and 9): the RoomAdmission port exists, private rooms admit only listed keys, every room has a member cap. The NIP-29 source of membership remains proposed."
  - "0.1.3 (2026-10-30): PROPOSED only, nothing implemented. ADR-2157, ADR-2160 and ADR-2161 add a Proposed section: the RoomAdmission port, key pinning, the single credential path and revocation of a LiveKit token (per-SFU key custody, a reconciler), and the single node federation key held by agentbox (audit round 2). Current State and Invariants untouched; ADR-2013 reading recorded. Drafted against e74bcddc7."
  - "0.1.2 (2026-09-06): Remediation — 2026-09-05 section: Wave 3 ADRs (2094–2101, 2061, 2071, 2085; proposed 2102–2105) and the ledger/diagram re-verification landed in 2cf222406 — re-verified at "
  - "0.1.1 — corrected three off-by-a-few-lines citations (auth.rs dev-bypass, rbac_gate.rs Viewer-write test, http_handler.rs token block/query-param)"
sources:
  - src/utils/nip98.rs
  - src/utils/auth.rs
  - src/middleware/rbac_gate.rs
  - src/services/role_store.rs
  - src/services/nostr_service.rs
  - src/services/nostr_bridge.rs
  - src/handlers/socket_flow_handler/http_handler.rs
  - src/main.rs
date: 2026-08-31
---

# Identity & Authority Chain

## Purpose

Defines who a caller *is* (Nostr pubkey via NIP-98) and what they may *do* (the
RBAC lattice enforced at the `/api` scope). This is the single ground-truth map
of every path a request can gain authority, and every gap in that map.

## Current State

### Identity: did:nostr

Every identity is a Nostr public key (secp256k1 Schnorr, 64-char hex). There is
no username/password realm and no server-minted identity — the DID *is* the
pubkey. Roles are keyed on the lowercase-hex canonical form
(`role_store.rs:68` `canonicalise_pubkey`), applied on every read and write path
so mixed-case input always resolves one row.

### Request signing: NIP-98 (kind 27235)

`src/utils/nip98.rs` is the sole verifier. `validate_nip98_token`
(`nip98.rs:330`) enforces, in order: base64/UTF-8/JSON decode → kind ==
`HTTP_AUTH_KIND` 27235 (const `:20`, checked `:348`) → **symmetric ±60 s
freshness window** (`TOKEN_MAX_AGE_SECONDS`, `:169`; past-side `:362`,
future-side `:367`) → `u`/`method` tag extraction and match (`:376`–`:389`,
host-checked `urls_match` at `:524`) → optional payload SHA-256
(`compute_payload_hash`, `:132`, applied `:413`) → Schnorr signature verify
(`:426`) → **single-use replay claim** (`:435`).

The replay cache is new as of this rebuild and closes the gap the ±60 s window
left open. `claim_event_id` (`nip98.rs:234`) records a spent event id under a
`Mutex<HashMap>` (`REPLAY_CACHE`, `:215`, initialised via `replay_cache()` at
`:217`); a second presentation of the same id within `REPLAY_CACHE_TTL`
(= `2 * TOKEN_MAX_AGE_SECONDS`, `:178`, compared at `:255`) returns
`Nip98ValidationError::TokenReplayed`. Check-insert-prune runs under one lock, so
two concurrent validations of the same token cannot both win (no TOCTOU). The
claim happens *after* every other check passes, so a forged token cannot burn a
legitimate id. Covered by `test_replay_same_token_rejected` (`:797`).

`verify_nip98_auth` (`nostr_service.rs:648`) wraps the verifier, reconstructing
the signed URL from `X-Forwarded-Proto`/`X-Forwarded-Host` behind the TLS proxy,
then materialises/updates the `NostrUser` and its `is_power_user` flag.

### Session tokens (NostrService)

**Legacy opaque sessions are off by default (ADR-2009 amendment, 2026-10-19).** A login mints
a session token only when `VISIONCLAW_LEGACY_SESSIONS` is `1` or `true`, read once at service
construction (`legacy_sessions_enabled`, `nostr_service.rs:115`, field `:125`, captured `:174`);
otherwise the login response carries `session_token: None` (`:439`, `:732`), `validate_session`
(`:510`), `get_session` (`:611`) and `refresh_session` (`:527`) all refuse, and the REST
legacy-header branch below answers 401 "Invalid or expired session". The paragraph that follows
describes the behaviour with the flag on.

With the flag on, after a NIP-98 login `NostrService` issues an opaque random session token
(`Uuid::new_v4`, `nostr_service.rs:428`) with TTL from `AUTH_TOKEN_EXPIRY`
(default 3600, `:140`). `get_session` (`:611`) resolves a token back to its
`NostrUser` and `validate_session` (`:510`) checks a token against a known
pubkey. Both reject an empty token before any lookup and both enforce expiry
through one shared rule, `session_is_fresh(last_seen, now, token_expiry)`
(`:634`), so the WebSocket and REST realms cannot drift apart; a `last_seen` in
the future (a clock stepped backwards) is treated as stale rather than as an
unbounded lease. Session tokens are the WebSocket credential (below); the REST
`/api` scope re-verifies NIP-98 on each call rather than trusting the session
token.

Until ADR-2044 (2026-09-05) `get_session` enforced **no** expiry at all while
`validate_session` did, so the same credential was bounded on REST and valid
until logout on a socket. Every WebSocket upgrade now resolves its token through
the session realm and fails closed — an unknown token, an expired token, an
absent token and an absent `NostrService` all produce 401, because presence of a
token is not authentication.

### Browser session keys (ADR-2205)

A browser does not ask its signer once per request. After sign-in it binds an
ephemeral in-memory secp256k1 key with one real NIP-98 signature
(`POST /api/auth/nostr/session-key`, body `{sessionPubkey, expiresIn, proof}`, `payload`
tag required so the token is bound to that body; `proof` is an event signed by the
session key naming the principal, URL and lifetime, so only a key holder can be
bound; account keys are refused; 8 keys and 10 binds/min per principal), and signs later requests with
it, each carrying a signed `["session", <principal>]` tag. The bind table is in
memory, absolute-lifetime (`min(requested, SESSION_KEY_MAX_TTL_SECS, 3600)`) and
never renewed.

`NostrService::verify_nip98_identity` (`nostr_service.rs`) resolves identity in
one place, so `verify_nip98_auth` and therefore every caller (RBAC in
`verify_access`, the settings extractor, memory cloud, WebSocket upgrades)
receives the **principal's** user, power-user flag and RBAC level included. A
marked token with no live binding answers `401 {"code":"session_key_expired"}`
and the client re-binds once. A session key never binds another key, manages API
keys, or administers RBAC (`session_key_denied`, `utils/auth.rs`); the Solid
proxy refuses it. This is not a revival of bearer sessions: every request is
still a fresh single-use NIP-98 signature. Accepted risk: page script can use
the in-memory key until it expires.

### Authorization: the RBAC lattice (legacy ADR-142)

Roles, highest-first: **Owner > Admin > Editor > Viewer**
(`role_store.rs`, `CHECK` constraint `:42`). They map onto the `AccessLevel`
permission lattice in `src/utils/auth.rs:31` (`has_permission`, `:41`): a
required `WriteGraph` is satisfied by Editor→Authenticated/Admin but **not** by
a Viewer→ReadOnly — this is what actually denies Viewer writes
(`rbac_gate.rs:372`–`:373` test assertions in
`writes_are_gated_at_write_graph_not_mere_authenticated`, `:359`).

`effective_role` (`role_store.rs:512`) resolves precedence: explicit row →
`Admin` for a legacy power user (`POWER_USER_PUBKEYS`, `nostr_service.rs:134`) →
else the configured default, `UserRole::default_authenticated()` = **Viewer**
when `RBAC_DEFAULT_ROLE` is unset or empty (it was Editor until 2026-12-20). It **fails closed to
Viewer** on any lookup/parse error (`:204`). Role writes go through
`assign_checked`/`revoke_checked` (`:243`, `:310`), which enforce the `can_assign`
lattice and the last-Owner invariant atomically inside one transaction.

Handlers that need a power user ask the same question: the `AuthenticatedUser`
extractor (`src/settings/auth_extractor.rs`) and RAGFlow take it from
`effective_access_level`, so a stored role decides and `POWER_USER_PUBKEYS`
counts only for a key without one. Pinning a node needs the Editor role, as
moving one does; no list is consulted (ADR-2245). A signed-in Viewer may export
what they can already read (`POST /api/graph-export`), but not share or publish.

### Who may change a shared fact

The rule is that a shared fact changes only when the change cites a human-signed
decision. The paths that exist, and what each one checks:

| Path | Authority checked | Signed decision |
|---|---|---|
| `POST /api/enrichment-proposals/{id}/decide`, `POST /api/broker/cases/{id}/decide`, headset signer decisions (ADR-2233) | Agent key or power user to call; without a valid signed decision nothing is written back | Verified |
| Knowledge-elevation pull requests (`case_application.rs`), `vault apply` | A signed decision bound to the proposal | Verified |
| `POST /api/ingest/writeback`, `POST /api/decisions/record` | Off (403 `unsigned_write_disabled`) unless `VISIONCLAW_ALLOW_UNSIGNED_DECISION_WRITES=1`; then Admin or Owner, and Editor or above | None |
| `/api/ontology`: `POST /graph`; `POST`, `PUT`, `DELETE` on classes; `POST`, `PUT` on properties; `POST`, `DELETE` on axioms; `POST /inference` | Off (403 `unsigned_write_disabled`) unless the same variable is `1` (ADR-2245); then Admin or Owner | None |
| `POST /api/ontology/derived`, `POST /api/ontology/derived/regenerate` | Off in the same way (ADR-2245); then Admin or Owner; `:summary` and `:observed` only (ADR-2015) | None for the first; the second replays stored decisions |
| Corpus sync: at boot, `POST /api/admin/sync`, `/api/files/process`, `/api/files/update_graph`, `/api/graph/update` | Admin or Owner for the routes | Not enforced here: the store takes what the corpus says, and the sync reports what each page's decision stamp claims (ADR-2267) |

Every write in the rows without a verified decision, and every corpus sync asked
for through a route, leaves a record that power users read at
`GET /api/broker/decisions/unsigned-writes`
(`src/middleware/unsigned_write_audit.rs`). No socket message and no voice
command changes a stored fact.

**Verdicts on candidates (ADR-2281, proposed; off by default).** The person is the principal of the request; a paired
device key counts as the human it is paired with, before the role and the blind rule are looked at. Only a role
**stored** for that person counts, Editor or above. The default role, the power-user list, `PRESENCE_ADMIT_ANY_KEY`, a
place on a room's list and development identities do not. This server's own key, and a key that the corpus roster has as
an organisation or an instrument, are refused whatever their role; an agent's key that the roster does not know and
that was given an Editor role cannot be told from a person's, so do not give it one. Whoever is refused gets the answer of an
unknown path: 404 for a read, and for a write what the gate below says on any path. The device key reads and judges as its
human and does nothing else: erasing verdicts and the routes of administrators need the person's own key or a session key
bound to it (ADR-2233). Whoever has given verdicts may erase them with the key they were given under, whatever their role is
now. A verdict is not a signed decision and has no authority over shared facts.

### The gate: RbacGate middleware

`src/middleware/rbac_gate.rs` applies `required_level` (`:133`) centrally across
the whole `/api` scope — closing the "15+ endpoints missing auth" gap in one
place. Matching is **whole-segment** (`segments`/`has_segment_prefix`, `:61`),
so `/api/administrator` does not inherit `/api/admin`. Policy:

- Public (no auth): `/api/auth/*`, `/api/health[z]`, `/api/readyz`
  (`PUBLIC_SEGMENT_PREFIXES`).
- `POST /api/client-logs` → any signed-in user (`Authenticated`).
- `/api/admin/*` → `Admin` for every method (`:147`).
- Safe methods (GET/HEAD/OPTIONS) → public when `RBAC_PUBLIC_READS` on, else
  `ReadOnly` (`:151`).
- Mutations → `WriteSettings` under `/api/settings`, else `WriteGraph` (`:164`).
- `/api/candidates`, only while it is mounted → any signed caller, because a paired device key has no role of its own.
  `src/handlers/candidate_caller.rs` asks for the person's stored role. An answer in which it has let nobody in is
  replaced by the refusal of the rule above it, where there is one.

On a gated route the middleware pulls `NostrService` from app data and calls
`verify_access` (`rbac_gate.rs:286` → `auth.rs:191`), then injects the
authenticated pubkey into request extensions for downstream handlers. `verify_access` accepts
two request realms in order: NIP-98 (`Authorization: Nostr …`, primary) and, only while legacy
sessions are enabled, a session token in `X-Nostr-Token`, whose owner the server looks up
(`session_user`); a request with neither gets 401, an identified caller below the level 403
(ADR-2009).

### Shipped posture: open by default

The live compose sets `RBAC_PUBLIC_READS=1` and `RBAC_ALLOW_OWNERLESS=1`.
Consequences, by code:

- **Anonymous reads pass.** `public_reads_enabled` (`rbac_gate.rs:121`) *fails
  closed* structurally (absent flag ⇒ auth required) but the deployment sets it
  explicitly ⇒ every `/api` GET is public; startup logs a `warn!` (`:188`).
- **Any authenticated pubkey is an Editor only where the deployment opts in**
  with `RBAC_DEFAULT_ROLE=editor`. The development compose service stopped doing
  so on 2026-12-23 (ADR-2245). Since 2026-12-20 the code default for an unset or empty `RBAC_DEFAULT_ROLE` is
  Viewer (`UserRole::default_authenticated()`, `src/models/rbac.rs`), so a
  deployment that does not set it, such as the production service, admits
  unknown signers read-only.
- **Ownerless boot is allowed.** `RBAC_ALLOW_OWNERLESS=1` downgrades the
  no-Owner condition from a fail-closed startup error to a warning
  (`main.rs:746`–`768`).

These are deliberate single-operator compatibility trade-offs, not bugs, but
they need a named security profile before multi-tenant use.

### Dev-auth triple gate

The development token `dev-session-token` is accepted **only**
when all three hold (REST acceptance site `auth.rs:316`, `dev_bypass_permitted_for_addr`
`:170`, request-level gate `dev_bypass_permitted` `:195`): compile-time
`debug_assertions`/`dev-auth` feature, runtime `DEV_AUTH_LOOPBACK=1`, **and** a
loopback peer address. Since `0df0fce98` (2026-11-19) the third condition is also
checked against the forwarded client: when `X-Real-IP` or `X-Forwarded-For` is
present, every address in it must be loopback (every hop, not only the first; an
unparsable entry refuses), so a same-host reverse proxy such as the dev nginx on
:3001 no longer lends its loopback peer address to a remote client. The `/wss`
handshake uses the same gate (`http_handler.rs:423`). RFC 7239 `Forwarded` is not
read, and a proxy that sets neither header is still indistinguishable from a local
client. A remote attacker on a debug build cannot reach it. It is compiled out of
release entirely.

Whom the token signs in depends on the transport. A REST request signs in as `dev-user`,
never as a key the request names (`DEV_TOKEN_USER`, `auth.rs`). The graph socket and the
speech socket take the key that the `authenticate` message names
(`socket_flow_handler/filter_auth.rs`, `speech_socket_handler.rs`).

`RBAC_GATE_MODE=report` (log-only, no enforcement) similarly refuses to activate
in release unless `RBAC_REPORT_MODE_ACK` equals today's UTC date, and logs at
`error` on every request it waves through (`rbac_gate.rs:80`).

### WebSocket / XR client auth

The `/wss` upgrade (`src/handlers/socket_flow_handler/http_handler.rs`) applies
three gates in order (ADR-2058):

1. **Origin.** A missing or disallowed `Origin` is refused (`:118-141`); a
   missing one is permitted only in a dev/`dev-auth` build with
   `ALLOW_INSECURE_DEFAULTS` (`:123-135`).
2. **Signed subprotocol.** The browser and the XR client carry a NIP-98 event in
   the `Sec-WebSocket-Protocol` header (`:146-170`). It is verified by
   `NostrService::verify_nip98_auth` against the upgrade URL with method `GET`
   and the same single-use replay check as REST; a malformed or replayed one is
   a 401.
3. **Legacy session.** An `Authorization: Bearer …` session token is validated
   via `NostrService::get_session`, and only while legacy sessions are enabled
   (`VISIONCLAW_LEGACY_SESSIONS`, ADR-2009). The `?token=` query-string
   fallback exists only in a dev/`dev-auth` build, where it logs a `SECURITY:`
   warning; a release build rejects it with a `SECURITY:` log naming ADR-2058
   (`:172-210`).

The XR/Godot client holds a per-client secret (`XR_NOSTR_SECRET`, client-side; no
server reference) and signs the subprotocol event itself. On validation failure
the socket is rejected in release; the insecure-allow branch is
`#[cfg(debug_assertions/dev-auth)]` only.

### Trust-chain taxonomy (reviewer request)

| Class | Meaning | Exists today? |
|-------|---------|---------------|
| **User-signed** | Request Schnorr-signed by the acting user's own key (NIP-98) | **Yes** — the primary path (`auth.rs`, `nip98.rs`). |
| **Server-attested** | Server issues a bearer/session token after a prior signed login | **Conditional** — `NostrService` session tokens for `/wss` and legacy REST header validation exist but are issued and accepted only when `VISIONCLAW_LEGACY_SESSIONS=1/true` (default off; `auth.rs:329-365`, `nostr_service.rs:115`, `:510`). |
| **Service-signed** | A service/bot signs under its *own* key, not the user's | **Yes** — `nostr_bridge.rs:169` re-signs forum events under the bridge key. |
| **Delegated-agent-signed** | Agent signs *on behalf of* a user with a verifiable delegation (NIP-26) | **No — NOT IMPLEMENTED.** |

## Known divergences & open items

- **NIP-26 delegation is NOT wired.** `nostr_bridge.rs` re-signs under the
  bridge key (service-signed), which is *not* delegation — the original user
  authority is not carried. Fail-closed NIP-26 is deferred to the unbuilt Phase
  5. Key custody/rotation (legacy ADR-081) and delegated admin (legacy ADR-094)
  are frozen (2026-07-03). Until this lands, no request can be attributed to a user *through*
  an agent.
- **`?token=` on WebSocket upgrades.** `/wss`
  and `/ws/client-messages` read it only in debug or `dev-auth` builds
  (ADR-2058); a release build ignores it. **One path still reads it in a release
  build:** `/wss/agent-events`, for a legacy session token. Legacy sessions are off
  by default (`VISIONCLAW_LEGACY_SESSIONS=0`), so by default it refuses every token.
- **WebSocket upgrades that accept any non-empty token: resolved** (ADR-2044).
  `client_messages_handler`
  resolves the bearer token to a live session (the relay and multi-MCP sockets this once
  named were withdrawn on 2026-12-28, ADR-2238). `speech_socket_handler` verifies
  NIP-98.
- **Open-by-default posture** (RBAC_PUBLIC_READS and RBAC_ALLOW_OWNERLESS) is intentional but unnamed. Needs a ratified security profile
  distinguishing single-operator from multi-tenant.
- **OIDC parked.** Legacy ADR-040 (OIDC) is superseded-in-part by ADR-142; the
  public-key identity foundation supports both signed requests and legacy session credentials (ADR-2009). Enterprise federation remains deferred for VisionClaw (ADR-2013).
- **Agentbox** was retired on 19 December 2026; its open items are closed with it.
- **The agent key alone does not reach its routes in a release build** (source reading at
  `80f844877`, [external review of 2026-12-28](reference/external-review-2026-12-28.md)). Four
  routes check `X-Agent-Key` in the handler (ADR-2093): `POST /api/canary/register` and
  `/observe/{id}` (`liveness_harness_handler.rs:40`), `POST /api/enrichment-proposals/{id}/decide`
  (`enrichment_proposals_handler.rs:238`) and `POST /api/image-gen/agent-submit`
  (`image_gen_handler.rs:50`). All four are under `/api`, where `RbacGate` runs first
  (`api_routes.rs:38`). `required_level` has no rule for the key and asks `WriteGraph` of these
  writes (`rbac_gate.rs:220`), and `verify_access` knows a signature, a legacy session and the
  development paths only (`auth.rs:270`, `:422-428`). A request that carries the key and no
  signature is therefore answered 401 before the handler; one that carries the key and an
  Editor's signature passes both. `/api/broker/*` asks a power user's signature
  (`broker_inbox_handler.rs:375`) and never reads the key; lines 29 to 34 of that file's header
  still say the key is accepted there. Which is meant, a listed exception in the gate or signed
  requests from services, is undecided. Whether any caller still sends the key alone was not
  traced.
- **A signer without a role cannot write to its own pod.** Every unsafe method under `/api/solid`,
  `POST /api/solid/pods/init-nip98` included, falls under the gate's `WriteGraph` rule
  (`rbac_gate.rs:199`, `:220`). A key with no stored role is a Viewer unless
  `RBAC_DEFAULT_ROLE=editor` (a legacy power user is Admin; `role_store.rs:294-309`, `:511-520`), so it gets 403 before the pod's own access rules are
  read (the handler applies those after the gate, `solid_proxy_handler.rs:339-356`).
  **Open question for the owner:** is a pod write meant to need the Editor role, or is `/api/solid`
  meant to be judged by the pod's rules alone once the signature is verified? Read at `80f844877`;
  not tried against a running server.
- **PUBKEY_VISIBILITY_FILTER** default flipped ON this rebuild (privacy encoder
  existed but was inert). Landing 2026-08-31.

## XR room admission (first step of ADR-2157)

The presence handshake proves a key with a NIP-98 event that names this server's address, the room and the
server's challenge (ADR-2264, proposed), so what one server is given is of no use at another. Then `handle_auth` (`src/handlers/presence_handler.rs`) asks
the `RoomAdmission` port (`crates/visionclaw-xr-presence/src/ports/mod.rs`) whether that key may
enter, before the room is created. The implementation today is configuration
(`src/services/room_admission.rs`):

- A room the operator names private admits only the keys in the operator's list, and refuses
  everyone if the list cannot be read.
- Every other room, the headset's default included, admits only a key that has a role of its own in the
  role store (ADR-2236). Any role will do. `RBAC_DEFAULT_ROLE` and `POWER_USER_PUBKEYS` do not count: the
  first is what a key gets when nobody knows it. No role store, or one that cannot be read, admits nobody.
- `PRESENCE_ADMIT_ANY_KEY=1` opens those other rooms to any key, for a demonstration. It never opens a
  private one.

A desk enters a room over `/wss`, with the key that socket proved at its upgrade (ADR-2260, proposed;
`socket_flow_handler/desk_seat.rs`). It asks the same port, before the room is touched and again every second. An identity that was
only asserted, as under the development bypass, is no key and enters no room.

A member who loses the role, or the place on the list, is put out. Each room also has a member cap, enforced inside the join. Settings and close codes:
[`reference/websocket-protocol.md`](reference/websocket-protocol.md).

## Proposed (ADR-2157, ADR-2160, ADR-2161; proposed, not implemented): room membership from the home relay

Of what follows, only the port and the member cap exist in code (section above). The signed member list, re-checks of live sessions, voice and bound rooms do not.

- **`RoomAdmission` port.** A second check after the existing identity check, not a replacement. The handshake proves the DID (a NIP-98 event since ADR-2264, `IdentityVerifier`, `crates/visionclaw-xr-presence/src/ports/mod.rs`); `RoomAdmission` then decides whether that DID may enter a space-bound room, from the home relay's signed NIP-29 39002 member list. It **fails closed**: unknown group, unreachable relay, an unregistered `nip29-` URN, or a 39002 stale beyond L + S (lease L = 60 s, skew S = 10 s) or future-dated beyond S all deny, and a stale snapshot also closes already-joined sessions. Live sessions are re-checked every C = 10 s, and admission is re-checked after registration to close the join-versus-removal race. The end-to-end revocation guarantee for presence and dataspace streams is D = 90 s from removal at the home (voice excepted, below). Snapshots are ordered by the home's `["rev"]` for state changes; `created_at` orders only identical-content equal-`rev` heartbeats (snapshot replacement), never different revisions. The home stops re-signing when a cohort projection lags. Membership authority has two layers: zone cohorts author membership for zone-backed groups, and a standalone group uses the home's own admitted NIP-29 event stream; the home signs the projection VisionClaw consumes. It is an authorisation input, not a new principal.
- **Credentials and pinning.** Membership authority is the home relay's signed 39002. The operator pins the home key out of band; NIP-11 `self` is discovery only. The bridge's NIP-42 AUTH proves only the bridge key and carries no user authority. Its read access to `private` or `hidden` groups is a scoped read grant, separate from membership: never write, never in 39002, issued and revoked by the forum.
- **A single route to voice.** A LiveKit token is minted only after the handshake and `RoomAdmission` pass; there is no second credential path (ADR-2160). Tokens are never minted for unbound or unregistered rooms, carry room-scoped grants only and live at most L. LiveKit does not enforce `aud`, so the SFU binding is custody of the per-SFU API key (the token's `iss`) and its secret. A removal calls LiveKit `RemoveParticipant`; a reconciler lists each bound room every C and removes anyone not admitted, because LiveKit does not eject on token expiry; mint and revoke share a per-room lock; a removed member gets no refresh; the 25 s grace is for voluntary leaves only. Because an issued token cannot be revoked, the voice bound is the weaker D_voice = 2L + 2S + C = 150 s (rejoins removed within C until then); presence and dataspace streams keep D = 90 s. If the LiveKit API is unreachable beyond D, minting stops and an alarm fires; the unenforced window is an accepted residual risk needing operator sign-off.
- **ADR-2013.** ADR-2013 defers enterprise identity federation and NIP-26 delegation; it does not address relay federation. This proposal stays inside it because the principal remains the user's own key, 39002 is an authorisation input, and the bridge proves only itself. If a room ever accepts a delegated key or the bridge signs as a user, ADR-2013's review trigger fires.
- **Unbound rooms** (`sha256-12`, including the XR default room) are still allowed (ADR-2157 decision 7, operator-confirmed 2026-10-30; since narrowed by ADR-2236 to keys with a role): presence only, never voice, an authenticated DID, and the member cap. `presence.bound_only` defaults to false and becomes true when P2 activates.
- **Invariant 3 applies**: no error path in admission may widen access.

### The record that counts (ADR-2262, proposed)

Where a person's decision or task is signed for the forum, the forum's record of it is the one that counts, and
VisionClaw's own row only refers to it. The owner, 2026-12-25: "that's the governance record of most merit i
think". It holds today for tasks confirmed, and agents' results decided, in a headset. Whether it should hold for every decision is his to decide:
unsigned decisions and the git-bridge write-back never reach the forum.

### Peer node key (ADR-2161, proposed)

> **Current state, 2026-12-29.** Do not build this section as written. The mesh service it names was Agentbox's, and Agentbox was retired on 19 December 2026. No service signs these envelopes for VisionClaw; who holds the key is the owner's decision (ADR-2161). The text below is the proposal as it was made.

- Each node has **exactly one** node federation key (agentbox ADR-2162 D4), held by the agentbox mesh service. **VisionClaw holds no federation key**; it signs the three envelope types `dataspace_announce`, `link_notice` and `retraction` (and the kind-30078 catalogue) through the mesh service's local, uid-gated signing socket, which signs only those payload types. The key names data spaces, signs catalogues, authenticates envelopes and is the `pubkey` in peer entries. It is **not** `VISIONCLAW_NOSTR_PRIVKEY` and shares no material with it. Neither key may stand in for the other, and no user authority derives from either.
- **Rotation is a new node identity.** The old key signs a retraction for every URN it named before retirement; links are not migrated in v1.
- **Retraction authority.** A retraction of `urn:visionclaw:dataspace:<K>:…` is accepted only from an envelope authenticated by `K`. The envelope types are exactly `dataspace_announce`, `link_notice` and `retraction`; the catalogue is a separately signed kind-30078 event. A link notice's asserting node must equal the authenticated sender, the link's subject must be under the sender's key, and its object under the receiver's key. Each sender carries a persisted sequence; replays are rejected.
- Peers are pinned by the operator out of band, never learned on first use. A peer read is admitted by pinned peer key in this sense: it is possible only against a pinned peer (catalogue signed by a pinned key; its endpoint exactly equal to the configured one). An Origin is browser policy only, never node provenance. That is necessary, not sufficient. The read itself is decided by the viewer's own NIP-98 identity and the space's `acl`; a pinned peer key, or a node-issued token, never reads on a viewer's behalf.
- Cross-operator federation is out of scope; it un-parks agentbox ADR-2025 and ADR-2101. ADR-2013's reading is unchanged: no delegation, no identity federation.

## Questions for the owner — 2026-12-26

Open when work stopped on 26 December. Nothing below has been changed on an assumption. The register in VisionFlow (`docs/open-work/register.jsonl`; this repository's rows in [TODO-unified.md](TODO-unified.md)) keeps their state under the id given.

| Question | Today, and what is recommended | Id |
|---|---|---|
| How is a headset's own key tied to the person who wears it? | Today the key is given a role by hand, and the wearer has two identities. No design has been chosen. | VC-HEADSET-KEY-PERSON |
| Who is owner or power user in development? | To be set by the owner. Without either, a key with no granted role can only read and export (ADR-2245). | VC-DEV-OWNER-KEY-SETTING |

## Invariants (must not silently change)

1. NIP-98 verification order is fixed: freshness → tag match (host-checked) →
   signature → **replay claim last**. The claim must never precede signature
   verification, or a forged token can burn a legitimate id.
2. The replay cache TTL must stay ≥ 2× the freshness window, else a token still
   inside its window becomes replayable after its cache entry prunes.
3. `effective_role` and `verify_access` fail **closed** (to Viewer / 401). No
   error path may widen access.
4. `RBAC_PUBLIC_READS` absence means auth-required (`unwrap_or(false)`); the flag
   may only *widen* reads when explicitly set.
5. The dev bypass and `RBAC_GATE_MODE=report` must remain unreachable in a
   release build without an explicit, dated, loopback-scoped acknowledgement.
6. Role escalation must be impossible through any settings-write endpoint: the
   `user_roles` table is isolated from the user-writable settings layer.
7. Last-Owner invariant: the sole Owner cannot be demoted or revoked.

## Change process

This is a living document. Amendments require: (1) the code change landed with
file:line evidence, (2) `verified_commit` bumped to the new HEAD, (3) any
invariant change called out explicitly in review. Legacy ADRs (011, 040, 081,
094, 142) are cited as evidence only — where they contradict
the code above, the code wins and the divergence is recorded here.

## RBAC closeout qualification — 2026-09-04

ADR-2010 is partial against broad atomic-authority claims: target checks transact, caller role is passed from an earlier resolution. Explicit-role removal restores fallback authority and is not necessarily access revocation. ADR-2011's central gate includes public-prefix and report-mode branches; its dated acknowledgement is checked at construction, not continuously. [Source evidence and acceptance](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/estate-review/role-authority.md) require concurrency, composed-route, audit and lifecycle receipts before complete-system claims.

## Request-credential review — 2026-09-04

ADR-2009's browser migration trigger is reached in current source: the ordinary API interceptor signs NIP-98. Server legacy header acceptance remains in code but is conditional on `VISIONCLAW_LEGACY_SESSIONS` and off by default (ADR-2009 amendment, 2026-10-19); no in-tree client sends `X-Nostr-Token`. Eleven mocked interceptor tests cover header construction, not full-route authentication. Session age is relative to mutable last_seen. ADR-2013's enterprise/delegation deferral does not imply a single request-credential realm or govern other repositories' verifiers. See the [estate review](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/estate-review/role-authority.md#request-realms-and-deferred-delegation) for consumer retirement, session recovery and delegated-authority acceptance.

## Remediation — 2026-09-05

- **ADR-2044** — session credentials fail closed and expire identically on every
  transport. `get_session` and `validate_session` now share one freshness rule
  (`session_is_fresh`, `nostr_service.rs:634`) enforcing `AUTH_TOKEN_EXPIRY`;
  `get_session` previously enforced no expiry at all, so a WS token outlived its
  REST equivalent indefinitely. `/ws/client-messages` now resolves its token
  through the session realm instead of checking non-emptiness. The `?token=`
  query path is deprecated for one release rather than removed. Partial:
  `mcp_relay_handler` and `multi_mcp_websocket_handler` are routed to the estate
  lead. Diagrams VC-03.2, VC-03.5, VC-05.3.
- **ADR-2070** (vc-knowledge) — the NIP-98 citations in "Request signing" had
  drifted by roughly 60 lines. Every `file:line` in that section was re-verified
  and corrected: `validate_nip98_token` `:270`→`:330`, kind check `:288`→`:348`,
  freshness window `:168`→`:169` with past/future arms `:302`/`:307`→`:362`/`:367`,
  tag match `:328`-`:349`→`:376`-`:389`, `urls_match` `:463`→`:524`, payload hash
  →`:132`/`:413`, signature verify `:365`→`:426`, replay claim `:374`→`:435`,
  `claim_event_id` `:199`→`:234`, `REPLAY_CACHE` `:187`→`:215`, and the constant
  named `REPLAY_CACHE_TTL_SECONDS` `:177` corrected to the real `REPLAY_CACHE_TTL`
  at `:178`.
- **ADR-2094** — `MANAGEMENT_API_KEY` has one validator again. `AgentMonitorActor::new` (`src/actors/agent_monitor_actor.rs`) read the variable itself and fell back to an empty key behind a `warn!` while `AppState` boot failed closed on the same variable through `validate_security_env_vars` (`src/app_state.rs:125`); the actor now calls that validator, and a missing, insecure-default or under-16-character key is a boot error. The only relaxation is the existing compile-gated `ALLOW_INSECURE_DEFAULTS` (debug/`dev-auth` builds), which *disables* the Management API client loudly rather than weakening the credential — no path yields an empty-string bearer token.
