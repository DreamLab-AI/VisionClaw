---
title: WebSocket Protocol — Framing and Lifecycle
description: WebSocket endpoints, handshake, authentication, heartbeat, subprotocols, and reconnection for VisionClaw
---

# WebSocket Protocol — Framing and Lifecycle

> [VisionClaw Docs](../README.md) · [Reference](README.md)

This page is the framing-and-lifecycle reference for VisionClaw's WebSocket
surfaces: which endpoints exist, how a connection is established and
authenticated, how heartbeats and reconnection work, and which subprotocol each
socket negotiates. It deliberately does **not** describe the binary byte layout
of the position stream — that single-source spec lives in
[The Binary Protocol](./binary-protocol.md). Read the two together: this page
covers the envelope and the connection state machine, the binary doc covers the
52-byte node record carried inside binary frames.

## Endpoint catalogue

All WebSocket routes are registered in `src/main.rs`. The server speaks plain
`ws://` in development and `wss://` behind the nginx/cloudflared edge in
production (frontend `:3001`, API `:4000`).

| Path | Handler | Direction | Frames | Subprotocol |
|------|---------|-----------|--------|-------------|
| `/wss` | `socket_flow_handler` | bidirectional | JSON control + binary position stream | `permessage-deflate` (echoed) |
| `/wss/agent-events` | `agent_events_ws` | inbound (server-to-server) | JSON only | `vc-agent-events.v1` |
| `/ws/presence` | `ws_presence` | bidirectional | JSON handshake + binary pose | none |
| `/ws/speech` | `speech_socket_handler` | bidirectional | JSON control + binary audio | none |
| `/ws/client-messages` | `client_messages_handler` | bidirectional | JSON client-to-client | none |

This page details the three load-bearing surfaces: the **position stream**
(`/wss`), the **agent-events ingest** (`/wss/agent-events`), and the **XR
presence** socket (`/ws/presence`). The remaining sockets follow the same
upgrade-and-authenticate pattern described under [Authentication](#authentication).

---

## Position stream — `/wss`

`/wss` is a hybrid socket. JSON text frames carry the connection lifecycle
(handshake, subscription control, heartbeat, drag interactions); binary frames
carry the high-frequency GPU position stream. A single connection multiplexes
both — the client branches on `event.data instanceof ArrayBuffer`.

### Upgrade and handshake

Every socket route is one row of a table in
`src/handlers/socket_flow_handler/ws_upgrade.rs`, and `admit` there applies the
same checks to each before the socket opens, in order:

1. **Rate limit**, per client address (`WEBSOCKET_RATE_LIMITER`): `429`. The address
   is the TCP peer's, unless the peer is this server's proxy (loopback, or in
   `VISIONCLAW_TRUSTED_PROXIES`); then it is the last entry of `X-Forwarded-For`
   that is not such a proxy.
2. **Origin**: `403` for a page that is not ours, `400` for none where one is required.
3. **Sign-in**: `401`. See [Authentication](#authentication).
4. **Role**: `403` below the level the route needs.

On success the server upgrades, then the `SocketFlowServer` actor's `started()`
sends an opening sequence over JSON text frames:

```json
{ "type": "connection_established",
  "timestamp": 1748500000000,
  "is_reconnection": false,
  "state_sync_sent": true,
  "protocol": { "supported": [3, 5], "preferred": 3 } }
```

`protocol.supported` advertises the binary wire versions the server can emit;
`preferred` is the V3 per-tick frame (the current default — see
[binary-protocol.md](./binary-protocol.md)). A full state sync and a
`{"type":"loading"}` notice follow immediately.

### Position stream (ADR-2141)

There is nothing to subscribe to. Every registered `/wss` client is streamed its positions by the
`ClientCoordinatorActor`, in **chunks**: for each client the server remembers the position and
analytics it last *acknowledged* for every node, and sends the entitled nodes that are new, have
moved more than `streamMoveThreshold` from the acknowledged position, or whose analytics changed,
most-displaced first, at most `streamChunkNodes` per chunk. A new or reconnecting client has
acknowledged nothing, so its initial sync is simply every node, in chunks. When a client holds the
latest positions the server sends it nothing.

Each chunk is a V5 frame (`[0x05][u64 sequence][52-byte records]`) with absolute positions, built
fresh under a new increasing sequence. One chunk is in flight per client; the next is built when
the client acknowledges the sequence, or after `streamAckTimeoutMs` without an acknowledgement.
The three settings live in the physics settings (`PUT /api/settings/physics`) and apply live.

### Position acknowledgement

After a client has **applied** a chunk it sends

```
[0x34][u64 sequence_LE][u32 nodes_received_LE][u64 timestamp_ms_LE]      (21 bytes)
```

with the sequence of the chunk it applied. There is no generic message header on this frame. A
chunk that was not applied (stale, duplicate, worker failure) is not acknowledged; the server
rebuilds it after the timeout instead of marking its nodes as held. The bytes are pinned by the
shared fixture `crates/visionclaw-protocol/src/wire_fixtures.rs` (`broadcast_ack_frame`), which the
server decodes and both clients assert against a golden frame.

### Inbound control frames

`message_routing.rs` dispatches JSON text frames by `type`:

| `type` | Effect |
|--------|--------|
| `ping` (plain `"ping"` or JSON) | refresh activity clock, reply `pong` |
| `requestInitialData` | send the sparse initial graph load |
| `filter_update` | adjust server-side node filtering |
| `authenticate` | upgrade an unauthenticated session in place |
| `nodeDragStart` / `nodeDragUpdate` / `nodeDragEnd` | hold / move / release a node; the released node rejoins the simulation (ADR-2169) |
| `nodePin` / `nodeUnpin` | explicit lasting pin / clear it (ADR-2169) |
| `roomJoin` / `roomState` / `roomLeave` | take a seat in a presence room, say what this user has selected and holds, give the seat up ([ADR-2260](../adr/ADR-2260-people-at-a-desk-and-in-headsets-share-a-room.md), proposed) |

A drag, pin or unpin message may name the page in `metadataId` beside `nodeId`, the number. A
number can go to another page when the graph is loaded again, so the page decides, and the number
is not used when the page is missing. Answers repeat the `nodeId` of the message.
After the server has ended a drag, its `nodeId` means nothing until `nodeDragEnd` or a new
`nodeDragStart`. `nodeUnpin` also works for a page the caller pinned and no longer sees.

Unknown types are logged and ignored; malformed JSON returns a
`{"type":"error"}` frame.

#### Refused layout writes — `layoutWriteRefused` (server → client)

A drag, a pin and an unpin each need the Editor role (ADR-2010, ADR-2245). The role is read for each message, so a role change
applies to a socket that is already open, and a hold ends when its owner may no
longer drag. A refused message is answered with:

```json
{"type":"layoutWriteRefused",
 "data":{"action":"nodeDragStart","nodeId":42,"role":"viewer","requires":"editor",
         "message":"Your role is Viewer. Moving nodes needs the Editor role. An administrator can grant it."},
 "timestamp":1797899129000}
```

`role` is `none` (not signed in), `viewer`, `editor` or `admin`; `requires` is
`editor`, or `writable_server` on a read-only public demo (`PUBLIC_DEMO`), where no
role is enough, or `page_in_graph` when the page or number is not in the
graph or not visible to the caller, which are not told apart, or cannot be looked up just now, or
`free_node` when somebody else already holds the node (ADR-2169 item 15). Every refused
`nodeDragStart`, `nodePin` and `nodeUnpin` is answered; the updates and the end of
a drag already refused are not, for each hand by itself. Clients show `message`.

### Live linkage — `graphUpdated` (server → client)

When the reasoned graph changes shape at runtime, `GraphServiceSupervisor`
broadcasts a debounced JSON text frame to every connected client over the
`ClientCoordinatorActor` fan-out:

```json
{"type":"graphUpdated","revision":42,"reason":"database_reload"}
```

- `revision` — monotonic mutation counter (bumps on every topology mutation;
  one frame per ~500 ms settle window coalesces bursts).
- `reason` — `database_reload` (GitHub sync / admin reload), `nodes_added`
  (bulk metadata ingest), `edge_added` (runtime edge insert),
  `graph_data_replaced` (full topology replacement),
  `ontology_axiom_added` / `ontology_axiom_removed` (REST axiom writes), or
  `inference_results_stored` (fresh Whelk inferences landed).

The client (`graphReload.ts`) responds with a trailing-debounced
(750 ms) refetch of REST `GET /api/graph/data` plus a refresh of the
inferred-axioms overlay (`/ontology/inferred`). The topology hash in
`graphDataManager` collapses no-change deliveries to a no-op, so
over-signalling is cheap. A sampling self-heal in
`graphDataManager.updateNodePositions` backstops missed signals: if the binary
position stream references node ids the client has never learned, it refetches
topology (30 s cooldown).

Signals sent while a client is away are lost, so the desktop also doubts its graph
whenever the socket opens. If the `topologyRevision` in the answer to its
`filter_update` names the graph it holds, it loads nothing. In every other case
(another graph, a smaller one that it left out, no name within 10 s) it loads the
graph once over REST, after a random 0.5 to 3 s. A load that fails is tried again
with growing pauses, up to 30 s, and a notice says that the graph may be out of
date. Until the graph is in, agent actions are held back: they name pages by number.
If no name has come after 10 s, the client sends a `ping`: while a large graph is still
arriving the `pong` waits behind it, and so does the REST load. No reload that the client
starts by itself is sent while the signing extension would open its window: a notice with a
button says that the graph may be out of date. A person who declines a signature keeps the graph.

When the person changes (sign-out, also in another tab, or another identity) or the server
refuses the graph with a 401 or 403, the desktop closes the socket and forgets everything the
server gave it. What a person who left had waiting is not sent. A busy tab hears late of a
sign-out in another tab, so it looks before each message that writes. It connects again as the
person present; after a refusal, only once somebody signs in. A 401 with the code
`session_key_expired`, or to a request without a signature, is not a refusal.

```mermaid
sequenceDiagram
    participant C as Client
    participant H as "Upgrade Handler"
    participant S as SocketFlowServer
    participant CC as ClientCoordinator
    C->>H: "GET /wss (Upgrade, token, Origin)"
    H->>H: "rate-limit, origin, token gates"
    H-->>C: "101 Switching Protocols"
    S-->>C: "connection_established (JSON)"
    S-->>C: "state_sync + loading (JSON)"
    C->>S: "subscribe_position_updates (JSON)"
    S-->>C: "subscription_confirmed (JSON)"
    loop "Every interval (~60ms)"
        CC-->>C: "binary frame (V3 records + seq)"
        C->>S: "ClientBroadcastAck (optional)"
    end
    loop "Every 5s"
        S-->>C: "Ping"
        C-->>S: "Pong"
    end
    C->>S: "Close"
```

---

## Agent-events ingest — `/wss/agent-events`

`/wss/agent-events` is a **server-to-server** ingest socket (ADR-059 Phase 2):
an external agent runtime pushes `notifications/agent_action` JSON-RPC frames into VisionClaw,
which validates them against the canonical `AgentActionNotification` mirror and
publishes them to the process-global agent-events hub. The GPU beam render actor
(`AgentBeamActor`) subscribes to that hub and broadcasts `0x23` frames; the gluon
attractive force is deferred (needs a transient-edge GPU buffer, see the ADR-059
addendum).

The production sender was Agentbox, retired on 19 December 2026. No Stratum service sends these
frames, so the socket has no producer unless you run one; the
[dev driver](../how-to/operations/agent-beams-dev-driver.md) is one for development.

- **Subprotocol** — the upgrade negotiates `vc-agent-events.v1`. Clients should
  offer it in `Sec-WebSocket-Protocol`.
- **JSON only** — binary frames are rejected; this is the inbound complement to
  the server-to-browser `0x23` beam frame, never a position channel.
- **Frame contract** — each text frame must parse as an `AgentActionNotification`
  and pass `is_canonical()` (`method == "notifications/agent_action"`, envelope
  `version >= 3`). Non-canonical frames get `{"error":"non_canonical_envelope"}`;
  unparseable frames get `{"error":"malformed_json"}`. Neither closes the socket.
- **Provenance** — a per-frame provenance status (signed / anonymous) is
  recorded and any `urn:agentbox:*` source/target URN (a legacy scheme name) is translated
  through the BC20 namespace bridge. Frames publish regardless of attribution so
  the render path never drops on missing identity.
- **Heartbeat** — the actor answers `Ping` with `Pong` and honours `Close`;
  there is no server-initiated keepalive timer. The pushing client owns liveness.

Because this is not a browser socket, `Origin` is not enforced: non-browser
clients do not send it, and a cross-site script cannot forge the bearer token
cross-origin, so CSWSH is already mitigated by the token gate.

---

## XR presence — `/ws/presence`

`/ws/presence` (PRD-008) runs a JSON challenge/response handshake, then switches
to binary pose frames (opcode `0x43`) forwarded to a per-room `PresenceActor`.
It does not negotiate a subprotocol.

### Challenge handshake

On connect the server immediately sends a challenge. The client answers with a
signed NIP-98 event (ADR-2264, proposed):

```json
// server → client
{ "type": "challenge", "nonce": "<hex32>", "ts": 1748500000000000, "sign_in": "nip98" }
// client → server
{ "type": "auth", "event": "<base64 of the event>",
  "room_id": "<room>", "metadata": { "display_name": "...", "model_uri": null } }
```

The event has kind 27235, no content, and these tags, `challenge` and `room` once each:

| Tag | Value | Filled in from |
|-----|-------|----------------|
| `u` | the `http(s)` URL of this socket, `https://kg.example/ws/presence` | the address the client dialled |
| `method` | `GET` | |
| `room` | the room's URN, the same as `room_id` | the room the client wants |
| `challenge` | the `nonce` | the server's challenge |

The server takes it if the signature verifies, it is at most 60 seconds from the
server's clock, has not been used, and names this room, this connection's challenge and
an address of this server ([the server's own addresses](#authentication)). Who the
member is, is the key that signed.

A room is stricter than other routes about loopback, because every machine is
`localhost`: such an address counts only from the machine itself (every address in
`X-Real-IP` and `X-Forwarded-For` too), and only at the port the server listens on or
one that is configured. A server in a container sees a client on its host as another
machine, so dial the machine's own address there and list it in `VISIONCLAW_PUBLIC_ORIGINS`.

A client must sign nothing for a challenge without `"sign_in": "nip98"`. Such a server
is from before ADR-2264 and wants `nonce` and `ts` signed alone, which another server
could use. A server closes on that old answer with 4401 and "this headset is too old for
this server: update the headset app". `ts` is still sent only so that such a headset gets that far.

On success the server
replies `{"type":"joined", ...}` with the current room roster, transitions the
session to the `Joined` phase, and begins forwarding pose frames. After the
handshake, **binary** frames are pose updates and **JSON** frames are room
events (join/leave). The one text a joined client may send is `participant_state`; any other closes the session with 4400.

### Limits and close codes

| Constant | Value | Meaning |
|----------|-------|---------|
| `HANDSHAKE_TIMEOUT` | 10 s | close if `auth` not received in time |
| `HEARTBEAT_INTERVAL` | 15 s | server `Ping` cadence |
| `FAN_OUT_HZ` | 30 | how often a room sends out poses |
| `MAX_UNANSWERED_POSE_FRAMES` | 6 | pose frames sent to a client and not yet answered, after which it is sent no more until it answers |
| heartbeat deadline | 2× interval (30 s) | close if no client liveness |
| `RATE_LIMIT_FRAMES_PER_SEC` | 120 | per-session pose-frame ceiling |

| Close code | Symbol | Cause |
|------------|--------|-------|
| 4400 | `CLOSE_CODE_VALIDATION` | malformed/out-of-phase frame, bad `room_id`, binary before auth |
| 4401 | `CLOSE_CODE_AUTH_FAIL` | the sign-in was refused (the reason says why: another address, room or challenge, the clocks, used already, a bad signature, a headset that is too old), or handshake timeout. A headset puts the reason to its wearer and waits a minute, except for `handshake timeout` and a busy server, which it simply tries again |
| 4403 | `CLOSE_CODE_NOT_ADMITTED` | this key has no role on the server, or the room is private and the key is not on its list, or the roles or the list could not be read (the server log says which) |
| 4409 | `CLOSE_CODE_ROOM_FULL` | the room already holds its maximum number of members |
| 4410 | `CLOSE_CODE_REPLACED` | the same key has joined again from another connection. Do not reconnect without asking the user, or the two will put each other out in turn |
| 4429 | `CLOSE_CODE_RATE_LIMIT` | pose frame rate exceeded |

```mermaid
stateDiagram-v2
    [*] --> Challenged: "connect → server sends challenge"
    Challenged --> Joined: "valid signed auth"
    Challenged --> Closed: "timeout 4401 / bad sig 4401 / not admitted 4403 / full 4409"
    Joined --> Joined: "binary pose frame (rate-limited 120/s)"
    Joined --> Closed: "rate limit 4429 / validation 4400 / not admitted 4403 / replaced 4410 / disconnect"
    Closed --> [*]
```

---

### What a member is sent

`joined` lists everyone in the room, the new member included, each with the `local_id` their poses carry.
`avatar_joined` and `avatar_left` follow as people come and go, and are never dropped. Poses go out 30 times a
second in one `0x43` frame that holds the newest pose of each *other* member who has moved since the last
frame this client was sent, and nothing if none has. The first frame holds everyone's.

Each pose frame is followed by a `Ping` that carries its `broadcast_seq` as eight little-endian bytes.
Answer pings as the WebSocket standard says, and nothing more is needed; every library does. A client that has
fallen behind is passed over until it answers, and then gets the newest poses, not the ones it missed.

`participants` lists everybody else, at desks and in headsets, with the node each holds or has selected if this
member may see it (ADR-2260, proposed). A client that understands it answers with `participant_state` and is then
sent each change; one that does not gets this single frame and should ignore it.

Positions are metres in the room frame described in
[`XR-client.md`](../XR-client.md#people-in-the-same-room-adr-2237).

### Who may enter a room

A room holds at most `PRESENCE_MAX_MEMBERS_PER_ROOM` people, at desks and in headsets together (default 32; a value that is not a
positive number means the default). A key has one place, however its DID is capitalised: joining again
takes it over from the older session, which is closed with 4410, also when the room is full.

A room admits a key that has a role on this server (`user_roles` in the role store; any role, Viewer
included), and refuses every other with 4403, whatever `RBAC_DEFAULT_ROLE` says. To let someone in, give them a
role; to put them out, remove it. The change needs no restart and reaches a member inside within about a second.
Without a role store nobody enters. For a demonstration, `PRESENCE_ADMIT_ANY_KEY=1` (or `true`; any other value
leaves the rooms shut) admits any key that completes the handshake (ADR-2236).

That setting does not open a private room. A room named in
`PRESENCE_PRIVATE_ROOMS` (comma-separated room URNs) admits only the keys listed for it in the JSON
file `PRESENCE_ROOM_MEMBERS_FILE` names:

```json
{ "urn:visionclaw:room:sha256-12-0123456789ab": ["did:nostr:<64 hex>"] }
```

The file is read at each entry to a private room and once a second for each member in one, so a
change needs no restart, and whoever is taken off the list is put out within about a second (close
code 4403). If it is unset, unreadable or malformed, private rooms refuse every new entry at once,
and those inside are put out if five looks in a row, a second apart, all fail; one look that succeeds
starts the count again. A key taken off the list at the same moment therefore stays up to about five
seconds longer. Other rooms are unaffected. Replace the file in one step (write a new one beside it
and rename it). If
`PRESENCE_PRIVATE_ROOMS` has an entry that is not a room URN, every room refuses until it is
corrected, because the server cannot tell which room was meant.

One limit: with `PRESENCE_ADMIT_ANY_KEY` on, the cap bounds load but does not stop one person filling a
room, because keys cost nothing to make.

---

## Pod notifications — `/api/solid/.notifications`

Tells a client which resources of the embedded pod changed, in the text protocol
`solid-0.1` (the Solid WebSockets API), one line to a frame:

| From | Line | Meaning |
|---|---|---|
| server | `protocol solid-0.1` | sent first |
| client | `sub <uri>` | answered `ack <uri>` or `err <uri> forbidden` |
| client | `unsub <uri>` | not answered |
| server | `pub <uri>` | the resource was written or deleted |

A `<uri>` is an address of this server's pods, absolute or from the root (`/api/solid/…`, or
`/solid/…` behind the proxy), and the server repeats it as the client wrote it. A change to
anything inside a container is also announced to the container's subscribers, under the
container's address. A connection may watch 100 addresses.

The pod's own access rules decide, as for a `GET`: at `sub`, and again at each change, when a
change the caller may not read is passed over in silence. Pods act for an account's own signer,
so a caller who signed in with a browser session key or a session is anonymous here.
Changes made to the files by anything but the server are not announced.
A connection that falls more than 256 changes behind misses the oldest of them without being told
(the server logs it), so a client that must not miss one reads the resource again now and then.

This is the predecessor of the Solid Notifications Protocol, whose `WebSocketChannel2023` is
not offered: it needs a subscription endpoint and a discovery document as well.

---

## Authentication

Every socket signs its caller in with a Nostr identity. A token in the address
(`?token=`) is read by no socket in any build.

| Route | Origin | Signs in with | Least role |
|---|---|---|---|
| `/wss` | required | signed upgrade, or a session | Viewer |
| `/ws/speech` | required | the same, or an `authenticate` frame within 10 s | Editor |
| `/api/analytics/ws`, `/api/ontology/ws`, `/api/visualization/agents/ws` | required | signed upgrade, or a session | Viewer |
| `/api/solid/.notifications` | ours, if sent | signed upgrade, or a session | Viewer |
| `/wss/agent-events`, `/ws/client-messages` | ours, if sent | signed upgrade | Editor |
| `/ws/presence` | ours, if sent | a signed event that names server, room and challenge | any key |

**Signed upgrade.** A single-use NIP-98 event (kind 27235, `method` `GET`, at most
60 seconds old) whose `u` is the socket's `http(s)` URL. A browser sends it as the
subprotocol `nostr.<base64url>` beside `visionclaw`; a program may send
`Authorization: Nostr <base64>`.

**Session.** `Authorization: Bearer <token>`, a token from the login. Sessions are
off unless `VISIONCLAW_LEGACY_SESSIONS=1`.

**The server's own addresses.** The signed URL, and the Origin, must be one the
server is configured to have: `VISIONCLAW_PUBLIC_ORIGINS`, `CORS_ALLOWED_ORIGINS`,
`VISIONCLAW_INTERNAL_URL`, or loopback. The comparison is exact: scheme, host and
port. The `Host` and `X-Forwarded-Host` of a request never add an address. A program
sends no Origin, so the routes programs use refuse only a foreign one.

**Any other route.** An upgrade to a route that is not in this table is answered 400
`{"error":"not_a_socket_route"}` before its handler runs.

**While a socket is open.** The server looks again at what the caller signed in with,
and at their role, before each piece of data the client sends, as soon as a role, a
browser session key or a session is changed, revoked or logged out, and every five
seconds. The last is for what ends without an event: expiry, and a role table edited
by something other than the server. This does not wait for the client to read: once the
caller has lost their standing the server takes nothing more from the route's handler to
send, and cuts a connection it cannot write to at once (a tenth of a second), dropping what
the client had left unread.
The connection ends, without a close frame, when the browser session key is revoked
or expired, when the session is logged out or expired, when the role falls below the
route's level, and when a caller who signed in with power-user rights loses them. The
client reconnects with a new signature if it may. A caller who signed with their own
key keeps the socket while the role holds: the server issued them nothing it could
withdraw. `/ws/presence` is watched for the list of a private room only: its challenge
proves the key, and no role is asked for. An Editor who becomes a Viewer keeps `/wss`,
and each layout write is answered `layoutWriteRefused` with the role.

**Speech (`/ws/speech`).** Without a credential the socket opens, but accepts nothing
except `authenticate` and `challenge`, is sent nothing but the greeting and their answers, and is closed with code
1008 after 10 seconds. The server confirms with `authenticate_success`. The role is
read again for every frame. A connection receives only its own user's transcripts
and speech. Limits: 1 MiB a frame (close code 1009); 200 frames or 4 MiB in 10
seconds (1008).

`{"type":"challenge"}` asks for a value (`challenge`, 64 hex) that the next `authenticate`
event must repeat in a `challenge` tag. Such an event is good on that connection alone. A
client without encryption should sign in this way ([ADR-2075](../adr/ADR-2075-ws-speech-post-upgrade-nip98-auth.md)).
A connection signed in like that is good for held speech only: every other message is answered with an
`error`, and it is sent no transcripts or speech from the user's other connections.

A headset sends *held speech* here: `utterance_start`, binary 24 kHz mono 16-bit PCM,
`utterance_end`, and is answered with `utterance` frames. At most 12 seconds, one at a
time, 20 a minute for each user. Frames: [protocol registry](../PROTOCOL-registry.md).

**Signed-challenge gate (`/ws/presence`).** Rather than a pre-issued token, the
presence socket issues a fresh nonce per connection and verifies a `did:nostr`
signature over it (see [XR presence](#xr-presence--wspresence)). This binds the
socket to a key without a separate login round-trip.

**Insecure-defaults override.** A connection without a credential is
accepted only when `ALLOW_INSECURE_DEFAULTS` is set, and that branch is
**compile-gated** to `debug_assertions` / `--features dev-auth` builds (ADR-06).
Release binaries cannot reach it — the function is a `const false` stub. Never
rely on it outside local development.

NIP-98 itself (the HTTP authentication event kind) is documented as a
cross-cutting scheme in the [Security model](../explanation/security-model.md);
the token issuance flow is owned by `NostrService`.

---

## Heartbeat and keepalive

Each socket runs its own keepalive cadence. All of them treat any inbound frame
(including `Pong`) as a liveness signal by refreshing an activity clock.

| Socket | Server ping | Idle close | Notes |
|--------|-------------|------------|-------|
| `/wss` | every `system.websocket.heartbeatInterval` (default 10 s) | after `heartbeatTimeout` (default 60 s) with no inbound frame, close code 1001 | values from `settings.yaml`, read per connection; interval raised to ≥ 1 s, timeout to ≥ 2 intervals. Sending a ping never counts as liveness. Also accepts plain `"ping"` text and JSON `{"type":"ping"}`, replies `pong` |
| `/ws/presence` | every 15 s | 30 s (2× interval) | plus 10 s handshake deadline |
| `/wss/agent-events` | none | transport-driven | answers client `Ping` with `Pong` |

`/wss` timings live in `handlers/socket_flow_handler/heartbeat.rs`. Browsers
answer pings from the network stack, so a busy tab stays alive; a peer that has
gone away is closed and unregistered from the broadcast registry.

A peer that stays connected but **never reads** cannot be closed by the
heartbeat: once its socket buffers fill, actix's dispatcher blocks on the write
and stops running the session actor, so neither its timer nor any message
(`do_send` included) is handled. The `ClientCoordinatorActor` therefore tracks
how long each client's mailbox has been full; after `heartbeatTimeout` of
continuous congestion (checked on every broadcast and by a 1 s sweep) it
unregisters the client, queues a `CloseClientSession` (close code 1008) and
shuts the TCP socket down through a dup of its fd taken in
`HttpServer::on_connect` (`socket_flow_handler/transport.rs`). A client that
drains again before the timeout is kept.

The shared `WebSocketHeartbeat` trait (`src/utils/websocket_heartbeat.rs`) also
piggybacks server-to-client **directives** on pong frames (ADR-031):
`reload_config`, `force_full_sync`, and `update_available { version }`. Clients
should apply and clear any directives carried in a pong.

---

## Subprotocols

Subprotocol negotiation is per-endpoint and intentional:

- **`/wss` echoes `permessage-deflate`.** This is technically a compression
  *extension*, not a subprotocol, but echoing it in `Sec-WebSocket-Protocol`
  keeps the cloudflared/nginx proxy chain happy — proxies in that chain expect
  the server to reflect the header, and dropping it broke connections. Offer it
  from the client.
- **`/wss/agent-events` negotiates `vc-agent-events.v1`.** This is a real,
  versioned application subprotocol; bumping the suffix is how the agent-events
  wire contract is versioned.
- **`/ws/presence` and the other `/ws/*` sockets negotiate nothing.** Their
  framing is fixed by the handshake, not by a subprotocol token.

---

## Reconnection

WebSocket reconnection is a client responsibility; the server cooperates rather
than resuming sessions transparently — there is no server-side session resume,
each reconnect is a fresh socket and a fresh state sync.

**Signalling a reconnect.** A client that sets the `X-Client-Session` header on
the upgrade is flagged `is_reconnection`; the server reflects this in
`connection_established` (`is_reconnection: true`) and sends a "Restoring
state..." loading notice instead of the cold-start "Calculating initial
layout...". The graph and positions are re-synced either way.

**Backoff.** Use exponential backoff with a cap (for example 1 s doubling to a
30 s ceiling) and reset on a clean `open`. The `/wss` server actively defends
against reconnect/subscribe loops via the 2 s subscribe debounce and the
broadcast-generation collapse described above, but a well-behaved client should
not depend on those.

**Re-subscription.** After reconnect, re-send `subscribe_position_updates`. If
the binary `broadcast_sequence` shows a gap on resume, send
`request_full_snapshot` rather than accumulating against a stale base. The
desktop client decomposes this reconnect/resubscribe state machine into the
WebSocket store described in
[ADR-012](../archive/adr/ADR-012-websocket-store-decomposition.md).

---

## See also

- [The Binary Protocol](./binary-protocol.md) — byte layout of binary position
  frames (the complement to this page).
- [Reference index](README.md) · [Configuration](configuration.md) ·
  [Error codes](error-codes.md)
- [Security model](../explanation/security-model.md) — NIP-98 / Nostr auth,
  CSWSH defence, insecure-defaults gating.
- [Actor hierarchy](../explanation/actor-hierarchy.md) — where
  `SocketFlowServer`, `ClientCoordinatorActor`, and `PresenceActor` sit.
- [XR architecture](../explanation/xr-architecture.md) — the presence and pose
  pipeline behind `/ws/presence`.
- [Agent control surface](../explanation/agent-control-surface.md) — the
  agent-events channel in context.
- Governing records:
  [ADR-059](../archive/adr/ADR-059-bidirectional-agent-channel-server.md) (bidirectional
  agent channel),
  [ADR-060](../archive/adr/ADR-060-pubkey-filtered-binary-encoder.md) (pubkey-filtered
  broadcasts),
  [ADR-031](../archive/adr/ADR-031-gpu-analytics-correctness-and-wiring.md) (heartbeat
  directives).
