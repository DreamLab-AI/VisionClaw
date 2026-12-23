---
id: ADR-2058
title: Accept WebSocket bearer tokens only from the Authorization header
date: 2026-09-05
decision_status: accepted
implementation_status: complete
activation_status: live
supersedes: []
superseded_by: []
verified_commit: b00c28a0d766c8cf46cd00b100dab60ef2dd74a4
verified_paths: []
owner: jjohare
review_trigger: Any new WebSocket endpoint, or any request to re-enable query-string auth for a client that cannot set headers
repo: visionclaw
---

# ADR-2058 — Accept WebSocket bearer tokens only from the Authorization header

> **Current state, 2026-12-22.** No socket reads `?token=` in any build, and the note of 2026-12-21 below no longer holds. `/wss/agent-events` takes a signed event only; a legacy session does not open it, whether or not sessions are switched on. See the Amendment of 2026-12-22.

> **Earlier state, 2026-12-21 (replaced by the note above).** **Correction: one upgrade path still reads `?token=` in a release build.** `/wss/agent-events` (`src/agent_events/ingest.rs`, `authenticate`) accepts it when there is no `Authorization` header. The token it accepts is a legacy session, and legacy sessions are off by default (`VISIONCLAW_LEGACY_SESSIONS=0`), so by default that socket refuses every token. Where legacy sessions are switched on, a session token can reach URLs and access logs. The four sites named below are header-only as stated.

## External review note, 2026-11-02

The [reconciliation](../reference/external-review-2026-11-02.md) records the remaining XR
consumer mismatch at `e78210c4d`: `transport.rs:95` supplies a URL to connect,
then authenticates after upgrade; release `http_handler.rs:124-175` requires an
Origin and an accepted upgrade credential. The later signed NIP-98 subprotocol
path is implemented server-side. This observation does not relax the release
gate or claim a deployed headset regression.

## Context

The `/wss` upgrade accepted a bearer token from either the `Authorization` header or a
`?token=` query parameter. There are **four** such extraction sites in this domain, not one:
`socket_flow_handler/http_handler.rs` (the upgrade-time check, and a second query parse later
in the same handler), `fastwebsockets_handler.rs` (the fastwebsockets `/wss` path), and
`api_handler/analytics/websocket_integration.rs` (`/analytics/ws`). The first revision of this
ADR closed only the first and claimed the endpoint was closed; vc-clients reported `/wss` still
accepting `?token=`, which was correct — the fastwebsockets path was still open. Query strings are recorded by access logs, reverse-proxy logs and
`Referer` headers, so a token in the URL leaks to every hop that sees the request line —
the token is cryptographically validated, but its confidentiality is lost before
validation happens. `docs/PROTOCOL-registry.md` recorded this as a live divergence against
legacy ADR-011 and classed it medium severity, log-hygiene. The estate posture is
fail-closed (ADR-2026). Diagram VC-13.1 carries the DIVERGENCE note on the connect path.

## Decision

In a release build the `Authorization: Bearer <token>` header is the only accepted carrier
for WebSocket authentication. The `?token=` query parameter is not read. This applies to
**every** WebSocket upgrade path in this domain — all four sites listed above — not to one
handler. A rule applied to one of four entrances is not a rule.

The query-string path survives only in development builds, behind the same
`#[cfg(any(debug_assertions, feature = "dev-auth"))]` gate that guards the other auth
relaxations, and it logs a `SECURITY:` warning naming this ADR whenever it is used. A
release build compiles the fallback out entirely, so a production deployment cannot accept
it however it is configured. A release build that receives a `token=` query parameter logs
a `SECURITY:` rejection warning so the operator learns why the client failed rather than
seeing a bare 401.

Cryptographic validation via `NostrService` is unchanged, as is the existing
`ALLOW_INSECURE_DEFAULTS` dev bypass, which remains dev-gated and out of scope here.

## Consequences

Any client that authenticated by putting the token in the URL breaks against a release
build and must move the token to the header. Browser `WebSocket` constructors cannot set
headers, so a browser client that relied on `?token=` needs a different mechanism — the
existing post-connect NIP-98 `authenticate` message (kind 27235, 60-second freshness
window, single-use replay cache, `src/utils/nip98.rs:20,169`) is that mechanism and is
already live, so the practical migration is to connect and then authenticate rather than
to authenticate in the URL.

The dev shim is a deliberate, compiled-out-of-release exception rather than a runtime flag,
so it cannot be switched on in production by configuration error. It should be removed
once no development workflow depends on it; that is the review trigger.

## Verification

`cargo check -p visionclaw-server` — **exit 0, zero errors**, with all four sites gated.

`grep -rn 'k == "token"\|parts\[0\] == "token"'` across `socket_flow_handler/`,
`fastwebsockets_handler.rs` and `api_handler/analytics/` returns four hits, and each was
confirmed to sit inside a `#[cfg(any(debug_assertions, feature = "dev-auth"))]` block by
inspecting the 16 lines above it — so a release build reads none of them.

Three further `?token=` sites exist outside this domain and are **not** covered by this ADR:
`multi_mcp_websocket_handler.rs` and `mcp_relay_handler.rs` (estate), and
`client_messages_handler.rs` (vc-core). They were reported to their owners rather than
edited.

Both `cfg` arms were written and type-check under the dev configuration used in this
container (`debug_assertions` on). The release arm is text-verified only, because a
`--release` build was out of scope per the Phase 2 code rules; it is a straight-line
binding of `header_token` with a warning branch and no other behaviour.

Verification ran on the uncommitted working tree above the recorded SHA and must be re-run
at the landing commit; `verified_paths` is empty for that reason.

## Correction — 2026-12-21 (another carrier, and a door this rule has not reached)

`implementation_status` moves from `complete` to `partial`, from reading the code at `57e2960d6`.

- **A door outside the rule.** `/wss/agent-events` reads `?token=` in every build:
  `authenticate` in `src/agent_events/ingest.rs:257-272` falls back to the query string with no
  `#[cfg(any(debug_assertions, feature = "dev-auth"))]`. The four sites listed above, and the three
  reported to other owners, are gated. The exposure is narrow, because the token must be a live
  legacy session and those are off unless `VISIONCLAW_LEGACY_SESSIONS` is set (ADR-2009), but a
  token sent that way still reaches the logs. Not fixed by this note.
- **A carrier the Decision does not name.** A release `/wss` upgrade also accepts a signed NIP-98
  event as a `Sec-WebSocket-Protocol` value (`upgrade_credential`,
  `src/handlers/socket_flow_handler/ws_auth.rs`). It is a single-use signature, not a bearer token,
  so the reason for this record (no reusable secret in a URL) holds; "the only accepted carrier for
  WebSocket authentication" does not.
- `fastwebsockets_handler.rs`, one of the four sites, was deleted in `7a0674e79`.

## Amendment — 2026-12-22: no query token on any socket, in any build

This replaces the Current state note of 2026-12-21 at the top, and closes the first point of the
Correction above. No socket reads `?token=`, in a release
or a development build; the reader is deleted. `/wss/agent-events`, which was in neither list above and
read it in every build, now takes a signed event only, as do `/ws/mcp-relay`, `/ws/client-messages` and
`/api/multi-mcp/ws`: a legacy session token no longer opens those four.

All eleven socket routes are rows of one table (`src/handlers/socket_flow_handler/ws_upgrade.rs`) and
pass one check: rate limit, Origin, credential, role. Only the result of that check can start a socket,
and a test fails if a route is registered outside the table. A program that cannot offer a subprotocol
may send the signed event as `Authorization: Nostr <base64>`.

The signed URL and the Origin are compared with the server's configured addresses
(`src/utils/public_origin.rs`), here and on every HTTP route, never with the `Host` a request carries.

`implementation_status` returns to `complete`: the door the Correction describes is closed. The signed
subprotocol of its second point stays, as a single-use signature and not a reusable secret.

## Note — 2026-12-22 (`e2d81189c`)

The identity a socket opened with is checked again while it is open, in `ws_upgrade.rs`, before each piece of data from the client and every five seconds: the browser session key or session must still be live, and the role must still meet the route's level. A caller who signed with their own key is held to the role only, since the server issued nothing it could withdraw. The `/api` sockets make the same upgrade check whether or not reads need a sign-in.

## Note — 2026-12-22 (`fix/socket-followups-2026-12-22`)

A change of role, a revoked session key and a logout now end the sockets concerned at once (`src/services/standing.rs`) rather than within five seconds. The five-second look remains for expiry. An upgrade to any route outside `SOCKET_ROUTES` is refused before its handler runs (`src/middleware/listed_sockets.rs`), and a test over real connections holds every listed route to that.
