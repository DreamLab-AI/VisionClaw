---
id: ADR-2264
title: A sign-in to a presence room names its server and its room
date: 2026-12-24
decision_status: proposed
implementation_status: partial
activation_status: inactive
supersedes: []
superseded_by: []
verified_commit: a0cebbd7d54d8ffbdb24b1f9bfc5103b4c40512c
verified_paths: [src/services/nostr_identity_verifier.rs, src/handlers/presence_handler.rs, src/utils/public_origin.rs, crates/visionclaw-xr-presence/src/ports/mod.rs, xr-client/rust/src/presence.rs, xr-client/rust/src/signer.rs, xr-client/rust/src/transport.rs, tests/presence_relay.rs, tests/presence_sign_in.rs]
owner: jjohare
review_trigger: the owner accepts or rejects this record; the first session of a headset with a deployed server; a remote signer (ADR-2233) signing in to rooms; a change to how the server knows its own addresses
repo: visionclaw
domain: PROTOCOL-registry
relates: [ADR-2002, ADR-2022, ADR-2074, ADR-2157, ADR-2205, ADR-2233, ADR-2236, ADR-2246, ADR-2260]
---

# ADR-2264 — A sign-in to a presence room names its server and its room

## Context
- To enter a room a headset signed `SHA256(nonce || ts)`: nothing about whom it was for. A dishonest server could fetch an honest server's challenge, show it to a headset, and enter the honest server's room as the wearer. A test does this against the code before this record, for the headset's own client.
- `/wss`, `/ws/speech` and signed HTTP requests use NIP-98 events, which name the URL. The signer, the validator with its replay cache (ADR-2002) and the rule for the server's own addresses all exist.
- The owner approved changing this message on 2026-12-24. This record is an engineer's proposal of how.

## Decision
1. **The answer to a challenge is a NIP-98 event** (kind 27235, `GET`) whose `u` is the socket's URL, with one `challenge` and one `room` tag more. NIP-98 allows a server further checks, and signed events here already carry a `nonce` and a `session` tag. NIP-42 was the other candidate: it names a relay and a challenge but no room either, is meant for relays, and signers often approve it unseen; a room event of that kind would also need a second validator.
2. **The headset fills in address and room from what it dialled and asked for**, never from what the server sends. Only the challenge is the server's.
3. **The server compares with its own address**, found as for every other signed request (`OwnOrigins`): a `Host` or forwarded header chooses among configured addresses and never adds one. Case and a default port do not matter; a trailing dot does. Once `VISIONCLAW_PUBLIC_ORIGINS` lists the server's addresses, only those count for a room: a page in `CORS_ALLOWED_ORIGINS` (the shipped defaults name public domains) or the name containers use may belong to somebody else, who could pass a sign-in on. With none listed they count as before, so that a LAN server set up by `CORS_ALLOWED_ORIGINS` alone still works.
4. **A loopback address is good only from the machine itself**, by the connection and every forwarded hop, and at a port that is the server's own. Every server answers to `localhost`, so elsewhere such a signature says nothing.
5. **Room, challenge, time and use are checked**: there is one `u`, `method`, `room` and `challenge` tag each, the signed room is the room asked for, the challenge is this connection's and is answered once, within ten seconds, the event is within 60 s of the server's clock, and its id is used once. A browser session key does not enter rooms.
6. **The member is the key that signed.** `did` and `signature` are gone from `auth`.
7. **No way back.** `challenge` says `"sign_in": "nip98"`. A headset signs nothing for a server that does not, and a server refuses the old answer. There is no setting for either.

## Consequences
- Server and headsets must be updated together. An old headset gets the reason in its log only, and keeps retrying. A new one tells its wearer that a server is too old, or why it was refused.
- A headset's refusal says which is wrong: an address the server does not list, `localhost` from another machine, or a `localhost` port the server does not know. A server that is busy or saw the answer too late is simply tried again.
- With `VISIONCLAW_PUBLIC_ORIGINS` unset, a page listed in `CORS_ALLOWED_ORIGINS` still counts as the server's address. Set it.
- The address headsets dial must be listed in `VISIONCLAW_PUBLIC_ORIGINS`, as `/wss` already needs. A headset client that dials `localhost` for a server in a container is refused, since the server sees the container network's gateway.
- A raw TCP tunnel that ends on the server's machine hides where its callers are, so they count as local under rule 4. Do not offer a server that way to people you do not trust.
- The headset's clock must be right to a minute, as for `/wss`.
- One signature per sign-in, as before, by the key on the device, so nobody is asked anything. If a remote signer ever does this, what it shows names the address and the room.
- An address on a private network is unique only there: a dishonest server on another network, at the same number and port as an honest one, could still pass a sign-in on. Give a server a name of its own and https. Without TLS, somebody on the path can take over a connection after any sign-in.
- Other signed requests still take any loopback address from anybody (`docs/SECURITY-profiles.md`). Holding them to rule 4 would break a browser on the host of a containerised server, so it is not done here.

## Verification
Run on 2026-12-24 at the `verified_commit`.

- **The attack**: `tests/presence_relay.rs`, with a dishonest server between a headset and an honest server, telling the truth about its address or lying in `Host` or `X-Forwarded-Host`. Against `db00436f9` it entered the room every time, both with the tests' client and with the headset's own code in a process of its own (`live_handshake`). It is refused every time here.
- `tests/presence_sign_in.rs` (9), over real sockets: another room; another connection's challenge, a repeated answer, a late one, clocks two minutes off; another person's key; the old form; each way to reach the server by its own address (LAN, https at a tunnel, nginx dropping the port, default port, capitals, IPv6, the machine itself), and fifteen that are not its own; no key and no signed event in the log. The verifier's unit tests cover each missing, doubled or wrong tag.
- `xr-client/rust/tests/room_sign_in.rs`: a server that offers other addresses and rooms to sign; one that is too old and is sent nothing; a refusal that reaches the wearer.
- The headset built from `db00436f9` against this server is closed with 4401 and the reason; this headset against that server signs nothing and reports `OldServer`. Run by the author; the review did not repeat it.
- Review: faults planted in the checks of server, headset and scripts are each caught by a test, but for one: removing the handler's own check that a challenge is answered once, which the one-use event already covers. The real headset's voice upgrade and room sign-in were both accepted by one server.
- On the merge with main, with no GPU visible: server library 2,324 passed (52 ignored), `presence_sign_in` 9, `presence_relay` 1 and the real headset's variant 1, `xr_room_admission` 14, `desk_presence` 18, `speech_socket_auth` 69, presence crate 94, headset Rust 828 passed (3 ignored), GUT headless 979 of 982 (3 pending, needing GL), and the headset's library builds for `aarch64-linux-android`.

**Partial**: no headset, deployed server or real proxy has run this. The proxies are represented by the headers that `nginx.dev.conf` and `nginx.production.conf` set.

## Last check

**Checked clause by clause on 2026-12-26 at `2092e3cfe`.** **Every clause in force holds in the source.** 8 clauses hold, 0 differ, 0 cannot be shown from the source. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

**Holds**

- 1. A headset signs in with a NIP-98 event (kind 27235, GET, u) with one challenge tag and one room tag (`src/services/nostr_identity_verifier.rs:28-70`, `src/utils/nip98.rs:464`)
- 2. The headset signs the address it dialled and the room it asked for (`xr-client/rust/src/presence.rs:204-246`, `xr-client/rust/src/transport.rs`)
- 3. The server compares with its own configured addresses; only listed ones count when VISIONCLAW_PUBLIC_ORIGINS is set; case and default port do not matter (`src/utils/public_origin.rs:25`, `src/utils/nip98.rs:730`)
- 4. A loopback address counts only from the machine itself, judged by the connection and every forwarded hop, at the server's own port **But:** the `Forwarded` header of RFC 7239 is not read. (`src/utils/public_origin.rs:194`)
- 5. Exactly one of each tag; room and this connection's challenge must match, within 10 s; event within 60 s; id used once; no session key (`src/handlers/presence_handler.rs:39`, `src/utils/nip98.rs:188`)
- 6. The member is the key that signed; did and signature fields no longer authenticate (`src/handlers/presence_handler.rs:154-169`)
- 7. No way back: the server announces sign_in nip98, refuses the old answer, and the headset signs nothing for a server that does not announce it; no setting (`src/handlers/presence_handler.rs:82`, `xr-client/rust/src/presence.rs:229-237`)
- A dishonest server cannot relay a visitor into another server's room (`tests/presence_relay.rs`)

**Read since, on 2026-12-26 unless a line says otherwise.** Only what had changed in the cited files was read, not every clause again. What a line says of a commit holds for that commit.

- **`9ec74c381`, the owner's answers.** `tests/presence_sign_in.rs` gained one test, `nginx_never_drops_the_dialled_port`: every route of both nginx files that leads to the server passes the host as it was dialled, the pod routes and the sockets included; only the health checks and the certificate challenge, which nobody signs, are left out (ADR-2274). The tests of this record's clauses are unchanged and pass. They hold.
- **`c72761509`, after the review.** `tests/presence_sign_in.rs`: the test of the proxy files now reads every route that leads to the server, and found one that did not pass the dialled host, `/ws/mcp-relay` in the development file. It does now (ADR-2274). The tests of this record's clauses are unchanged and pass. They hold.
- **`d40acfde3`.** `signer.rs` builds the sign-in event and the new confirmation of a task (kind 27262) with one function; the sign-in's tags are unchanged. The server checks the kind, so neither passes for the other. The clauses hold.
- **`7e3f4b48e`, the event is built by the `nostr` crate (read 2026-12-28).** `signer.rs` takes the event id, its serialisation and base64 from libraries, with a test that fixes the bytes; the sign-in's kind and tags are unchanged. `transport.rs` and `presence.rs`: without a readable key there is no room session and no made-up identity, which agrees with item 6. The clauses hold.
- **`22ba0b208`, the signer lent to one more class (read on 2026-12-29).** `signer.rs` lets other classes of the headset's crate use its signer. The co-analysis client signs its HTTP requests with it, by the function for signed requests that was there. The sign-in to a room, its kind and its tags did not change. The clauses hold.
- **`a0cebbd7d`, an open question in a shared room (read on 2026-12-29).** `presence_handler.rs`: one more field in the state, handed to each new room. `presence.rs`: the question that a user shows is part of what is said after joining. The two test files set the new field to none. The sign-in, its kind and its tags did not change. The clauses hold.

**Kept from earlier checks.** Each point is as it was written on its day; line numbers, "above" and "at HEAD" are of that commit, and a later line, an amendment or the check above may have settled it.

- **2026-12-24, `813de9964`.** Only the test changes. `cargo test --test presence_relay -- --ignored` now builds the headset's `live_handshake` itself and gives it a key made in the test. The room knows the wearer by that key, and somebody already in the room hears of nobody through the dishonest server. Both tests pass; with the key not handed on, the second fails. Without TLS, on one machine; no CI job runs it.
- **2026-12-25, `8defe02e4`.** An event may answer a challenge; `validate_nip98_token_at` then compares it, and refuses an event with a `challenge` tag wherever none was set. That is looked at before the id is claimed, which stays the last step. The room verifier uses this check in place of its own and still insists on one tag each. A refusal for another challenge no longer uses the event up; an answer that was taken and is sent again on a new connection is now refused as one for another challenge, no longer as used.
- **2026-12-25, `6d39237a8`.** `signer.rs` signs one more kind of event, the confirmation of a spoken task (27262). It is no sign-in, and a sign-in is none; the sign-in is made by the same code as before, from the same parts.

**Earlier wording.** This entry replaced 10 sections on 2026-12-26; 5 of them said that they were not checked clause by clause or against the decision. Their full text, with test counts and moved line numbers, is in `git show 82fceb5d2:docs/adr/ADR-2264-a-room-sign-in-names-its-server-and-room.md`; a pointer elsewhere in this record to a re-verification means that text.
