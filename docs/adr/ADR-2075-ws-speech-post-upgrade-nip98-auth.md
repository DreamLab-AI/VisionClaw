---
id: ADR-2075
title: Authenticate /ws/speech with a post-upgrade NIP-98 frame and drop query-token auth
date: 2026-09-05
decision_status: accepted
implementation_status: complete
activation_status: live
supersedes: []
superseded_by: []
verified_commit: b00c28a0d766c8cf46cd00b100dab60ef2dd74a4
verified_paths: []
owner: jjohare
review_trigger: a browser gaining the ability to set WebSocket upgrade headers, or a decision to move voice onto the multiplexed graph socket
repo: visionclaw
domain: XR-client
lineage: applies the graph socket's authenticate-frame contract (socket_flow_handler/filter_auth.rs) to the voice socket; consumes ADR-2002's NIP-98 replay cache and ADR-2039's dev-mode gating
---

# ADR-2075 — Authenticate `/ws/speech` with a post-upgrade NIP-98 frame and drop query-token auth

> **Current state, 2026-12-22.** The socket is closed to callers who have not signed in, and the note of 2026-12-21 below no longer holds. The upgrade takes the credentials `/wss` takes and refuses one that does not verify. A client that signs in afterwards has 10 seconds, and until then nothing but its `authenticate` frame is accepted and nothing is sent to it. Speech needs the Editor role, read for every frame. See the Amendment of 2026-12-22.

> **Earlier state, 2026-12-21 (replaced by the note above).** **Do not rely on the statement below that an unauthenticated client "can do nothing else".** It is false in the code at `57e2960d6`. The socket is under review and its fix is recorded elsewhere; until then treat it as open to anyone who can reach it.

## Context

`/ws/speech` gated its upgrade on a credential it never verified: it accepted any non-empty
`Authorization: Bearer` value **or** any non-empty `?token=` query parameter, checking only
that the string was not empty. Browsers cannot set headers on a `WebSocket` constructor, and
`VoiceWebSocketService` sent neither a header nor a query token — so the browser voice client
was rejected outright at upgrade while an arbitrary attacker-chosen string was accepted. The
socket carries command-bearing frames (`voice_command`, `tts`, `stt`, `set_ptt`) that spawn
agents and speak, so it is a write surface. The estate already has a contract for this: the
graph socket authenticates **after** the upgrade with
`{"type":"authenticate","event":"<base64 NIP-98>"}` (`socket_flow_handler/filter_auth.rs:10`).
Exposed by diagram VC-35.4.

## Decision

`/ws/speech` performs no credential check at upgrade time and accepts no `?token=` query
parameter. The socket opens unauthenticated and holds a `pubkey: Option<String>` that is
`None` until an `authenticate` frame is accepted.

- `{"type":"authenticate","event":"<base64>"}` is verified with
  `NostrService::verify_nip98_auth(header, connection_url, "GET", None)`, where
  `connection_url` is the HTTP-equivalent of this socket's own upgrade URL — the same `u`-tag
  derivation the graph socket uses. Success sets `pubkey` and replies `authenticate_success`;
  failure replies `authenticate_error` and leaves the socket unauthenticated.
- `authenticate` is the **only** frame accepted while `pubkey` is `None`. Every other typed
  frame is refused with an `error` telling the client to authenticate first. Ping/pong remain
  free so heartbeats work pre-auth.
- A socket that has not authenticated within `AUTH_DEADLINE` (30s) is closed, so an
  unauthenticated peer cannot hold an audio/transcription broadcast subscription open.
- Dev relaxations mirror the graph socket exactly and are compiled out of release builds
  (`#[cfg(any(debug_assertions, feature = "dev-auth"))]`): the LAN-local full bypass when
  `dev_full_bypass_active()` (ADR-2039), and the literal `dev-session-token` only when the
  handshake marked the connection dev-bypass-eligible (`DEV_AUTH_LOOPBACK=1` **and** a
  loopback peer). Neither is ever accepted ungated.
- `VoiceWebSocketService` sends the `authenticate` frame on `onopen`, signing the HTTP
  equivalent of its own socket URL, and handles `authenticate_success` / `authenticate_error`.

## Consequences

- Voice works in the browser for the first time on this path: previously every browser
  connection was 401'd at upgrade.
- Unverified bearer strings and `?token=` query auth are gone from this surface, so voice
  credentials no longer appear in URLs, proxy logs or referrers.
- An unauthenticated client can still open the socket and receive the `connected` greeting;
  it can do nothing else and is closed after 30s. This is deliberate — it lets the client
  distinguish "server unreachable" from "not authorised".
- `VoiceMessage.type` gains `authenticate_success` and `authenticate_error`.
- Follow-on: `/ws/speech` still uses its own socket rather than the multiplexed graph socket.
  Consolidating them is a separate decision.

## Verification

Verification ran on the uncommitted working tree above `b00c28a0d766c8cf46cd00b100dab60ef2dd74a4`
and must be re-run at the landing commit.

- `cargo check -p visionclaw-server` → **`Finished dev profile`, exit 0**, whole crate clean.
  (Earlier in the session the crate carried 10 pre-existing errors in other domains' files —
  `src/services/owl_extractor_service.rs` and the `quic_transport_handler` re-exports in
  `src/handlers/mod.rs`. Those were fixed by their owners at 18:58 and the crate now compiles,
  so this change is verified against a fully type-checked crate rather than a partial one.)
- `cargo test -p visionclaw-server --lib speech` → `ok. 2 passed; 0 failed` (the voice actor
  tests: `elevation_voice::harvest_finds_multiword_concepts_in_speech`,
  `voice_interface_actor::ordinary_speech_does_not_trigger`).
- `cargo test -p visionclaw-server --lib auth` → `ok. 40 passed; 0 failed`.
- `cargo test -p visionclaw-server --lib nip98` → `ok. 39 passed; 0 failed`. The NIP-98 validator
  and the auth realm this handler now delegates to are unchanged and still pass.
- No test exercises the new socket state machine end to end: `SpeechSocket` is an actix
  `StreamHandler` and the crate has no WS harness for it. The auth deadline, the
  refuse-until-authenticated gate and the `authenticate` verify path are verified by inspection
  and by their structural identity with `socket_flow_handler/filter_auth.rs`, not by a test.
  That gap is real and is the first thing to close if this handler changes again.
- `cd client && ./node_modules/.bin/tsc --noEmit` → exit 0, no output.
- `cd client && npm test` (`vitest run`) → `Test Files 69 passed (69)`, `Tests 773 passed (773)`.
- `grep -n "form_urlencoded" src/handlers/speech_socket_handler.rs` → no output (the query-string
  parser is gone). `grep -n "?token=" …` returns exactly one hit, line 986, inside the comment
  that records why the old path was removed — no code reads a query token.
- `grep -rn "dev_full_bypass_active\|dev_bypass_permitted" src/handlers/speech_socket_handler.rs`
  → both sites present and both inside `#[cfg(any(debug_assertions, feature = "dev-auth"))]`.

## Amendment — 2026-12-22: the upgrade is signed, and speech belongs to its speaker

The decision above stands: `/ws/speech` verifies a real identity, by the graph socket's
mechanism, and reads no query token. This section replaces its terms where they differ. It also closes the
Current state note of 2026-12-21 at the top.

- **Sign-in.** The upgrade takes the credentials `/wss` takes, through the same code
  (`socket_flow_handler/ws_auth.rs`), and refuses one that does not verify. The web client signs
  its upgrade. The `authenticate` frame remains for a client that cannot. The deadline is 10 seconds,
  not 30, and the close carries code 1008 and a reason.
- **Before sign-in** nothing but `authenticate` is accepted, audio included; nothing is kept for
  later; and no transcript or speech is sent. The refusal covers every frame, not only commands.
- **Role.** Speech needs the Editor role, read again for every frame: it uses the transcription and
  synthesis services and passes tasks to agents, which over HTTP is a write. A key without that role is
  refused.
- **Origin** is checked on the upgrade by the check every socket passes (`socket_flow_handler/ws_upgrade.rs`).
- **Scope.** Each transcript and each chunk of speech names its user, and a socket forwards only its
  own user's. The unit is the user, not the connection: two tabs of one user both hear a reply. No
  shared speech session exists on this path (`audio_router.rs` planes 1 and 2 are private to a user;
  shared voice is LiveKit).
- **Authority.** A voice command needs what the equivalent HTTP request needs, read from the central
  gate's policy when the command is spoken (`src/services/voice_authority.rs`). Opening or ranking an
  elevation case has no such route, so voice may do neither. Changing settings by voice needs the
  settings-write level.
- **Limits.** 1 MiB a frame; 200 frames or 4 MiB in 10 seconds.

The gap recorded under Verification, that no test drives the socket end to end, is closed by
`tests/speech_socket_auth.rs`.

Not covered: the agent runtime is told who asked only on the addressed-agent path (`requested_by`).
Its other tools take no user, so this server's check is the only one.

## Amendment, 2026-12-25: a client may ask for a challenge

Without encryption anybody on the network sees the signed event. One the server has not taken in, because it turned the request away first, a proxy answered, the connection broke or the server restarted, could be used by them for the rest of its minute. Hold to talk is now allowed without encryption on a home network (ADR-2262), so this had to go first.

- `{"type":"challenge"}`, allowed before the sign-in, is answered with `{"type":"challenge","challenge":"<64 hex>"}`, 32 random bytes for this connection. A new request replaces the last.
- The next `authenticate` event must then carry that value in a `challenge` tag, as for a room (ADR-2264). It has one try.
- An event with a `challenge` tag is refused wherever that challenge was not set: at an upgrade, on another socket, for an HTTP request (`validate_nip98_token_at`). A refused one is not used up.
- Nothing changes for a client that does not ask: the web client and encrypted headsets sign as before. The server sends nothing unasked.
- It does not help against somebody who can change the traffic: they can take over the open socket, or pass the challenge on to the headset and sign their own socket in with its answer.
- **So a socket signed in by such an answer may do held speech only.** It may send `utterance_status`, `utterance_start`, `utterance_end`, `utterance_cancel` and the sound of an utterance, and `speak` and `speak_stop` once spoken replies are there, which go to the asking socket alone. That is a list of what is allowed (`BY_ANSWER` in `speech_socket_handler.rs`), so a kind added later is refused until somebody puts it there; nothing that acts for the user belongs on it. Everything else is answered with an `error`, sound outside an utterance is dropped, and nothing from the user's other sockets is sent there. An ordinary sign-in on the same socket lifts the limit, since it needs the user's own signature for it. Test: `an_answer_to_a_challenge_is_good_for_held_speech_only`.

## Amendment, 2026-12-28: who may give a voice command

The owner ruled that voice commands need the role that may edit the graph, which is the Editor role and those above it. The socket already asked for it at sign-in and on every frame. The same level is now also the first thing `voice_authority::authorise` asks (`VOICE_LEVEL`, which the socket's `SPEECH_LEVEL` is defined by), so a command that reaches it by any path is refused to a Viewer or to a key with no role, including the reading commands whose HTTP route a Viewer may call. Tests: `no_voice_command_is_taken_from_a_role_that_may_not_edit_the_graph`, and over a real socket `speech_needs_a_role_that_may_write`.
