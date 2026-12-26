---
title: VisionClaw Security Model
description: How VisionClaw secures identity, authorisation, data sovereignty, transport, secrets and the XR APK — Nostr NIP-98 HTTP auth, NIP-07 browser signing, BIP-340 presence auth, Solid Web Access Control, SOPS-encrypted secrets, and a STRIDE threat model for the Godot/OpenXR Quest 3 client.
category: explanation
tags: [security, authentication, nostr, nip-98, nip-07, bip-340, solid, wac, sops, stride, xr]
---

# VisionClaw Security Model

> [VisionClaw Docs](../README.md) · [Explanation](README.md)

VisionClaw has no central credential store, no password database, and no
server-held private keys. Identity is a Nostr keypair the user controls;
personal data lives in the user's own Solid pod; authorisation is enforced at
the handler boundary inside the backend. This document explains the model, the
threats it defends against, and the constraints it deliberately accepts.

---

## 1. Security philosophy

Three principles shape every decision below.

**Decentralised identity.** Identity is rooted in a secp256k1 Nostr keypair.
The public key (`npub` / hex) is the user's stable, self-certifying identifier
across the entire system. There is no authentication server holding secrets to
steal — a user's identity *is* their private key.

**Data sovereignty.** Saved graph views, and whatever a user puts there, live in
the user's Solid pod, not in the shared graph store. Agents' memory does not: it is in RuVector. The
pod's own access rules (WAC) decide who may read it, and the owner sets them.

**Semantic governance.** The OWL ontology layer expresses coarse-grained access
patterns at query time. Node types (knowledge, ontology, agent) carry class
flags in their IDs; handlers inspect those flags before mutating. Access rules
are ontology constraints, not ad-hoc checks scattered through the codebase.

### Trust boundary

```mermaid
flowchart TB
    subgraph user["User's Domain"]
        Key["Nostr keypair (secp256k1 / BIP-340)"]
        Ext["NIP-07 signer (browser ext or remote)"]
        Pod["Solid pod (user-owned)"]
    end
    subgraph net["Public Internet"]
        TLS["TLS 1.3 (wss and https)"]
    end
    subgraph server["VisionClaw Server"]
        Auth["AuthMiddleware (NIP-98 verify)"]
        Handlers["hexser handlers (directive / query)"]
        Store["Oxigraph + SQLite (in-process)"]
    end
    Key --> Ext
    Ext -->|"NIP-98 signed event"| TLS
    TLS --> Auth
    Auth -->|"validated pubkey"| Handlers
    Handlers --> Store
    Pod -.->|"WAC grant"| Handlers
```

The dashed edge is access the pod owner grants. The server never
holds the user's private key.

---

## 2. Authentication

### Nostr keypairs and BIP-340

Keys use secp256k1 — the curve Bitcoin uses. The private key is a 32-byte
scalar; the public key is its compressed point. All Nostr signatures are
**BIP-340 Schnorr** signatures over that curve. The same signature primitive
underlies every authentication path in VisionClaw: NIP-98 HTTP auth, the XR
and presence handshake. VisionClaw never generates a key on
the user's behalf.

### NIP-07 browser signing

In the browser the private key never enters VisionClaw's JavaScript. A NIP-07
extension (Alby, nos2x) — or a remote signer — holds the key and exposes
`window.nostr.signEvent()`. The client constructs the event to sign and hands it
to the extension; only the signed result returns. This keeps the key off the
page origin and out of `localStorage`, so an XSS payload cannot exfiltrate it.

### NIP-98 HTTP authentication

NIP-98 is a Nostr-native HTTP scheme. The client builds a kind-27235 event,
signs it (BIP-340), base64-encodes it, and sends it as an `Authorization`
header. No password or shared secret is involved.

| Tag | Meaning | Required |
|-----|---------|----------|
| `u` | Full request URL including query string | Always |
| `method` | HTTP method, uppercase (`GET`, `POST`, …) | Always |
| `payload` | SHA-256 hex digest of the request body | POST / PUT only |

Server-side validity gates:

- `created_at` within 60 seconds of server clock (replay window).
- Schnorr signature over the event ID verifies against the embedded `pubkey`.
- Single-use: a short-lived replay cache keyed on event ID rejects re-sends.

```typescript
import { finishEvent } from 'nostr-tools';

const authEvent = finishEvent({
  kind: 27235,
  created_at: Math.floor(Date.now() / 1000),
  tags: [
    ['u', 'https://api.example.com/api/settings/bulk'],
    ['method', 'POST'],
    ['payload', sha256HexOfBody],
  ],
  content: '',
}, privateKey);

const authHeader = `Nostr ${btoa(JSON.stringify(authEvent))}`;
```

```mermaid
sequenceDiagram
    participant C as Client
    participant S as VisionClaw API
    participant V as NIP-98 Verifier
    C->>C: Sign kind-27235 event (BIP-340)
    C->>S: HTTP request, Authorization Nostr base64-event
    S->>V: Verify signature, u, method, payload, freshness
    V-->>S: pubkey valid, single-use
    S->>S: Issue session bearer token
    S-->>C: 200 + bearer token
    C->>S: Later requests with the bearer token
```

### Session bearer tokens

A full NIP-98 signature on every request is wasteful for high-frequency calls.
After the first successful validation the server issues a session bearer token:

- Bound to the validated `pubkey`: the server looks up the token's owner. No
  header names the caller; `X-Nostr-Pubkey` is not read (since 2026-12-22).
- Lifetime from `AUTH_TOKEN_EXPIRY` (default 3600 s); no auto-refresh.
- Stored client-side; the client re-authenticates via NIP-98 after expiry.

```http
Authorization: Bearer <session_token>
```

### DID resolution

The Nostr `pubkey` is treated as a lightweight, self-certifying DID
(`did:nostr:<hex>`). There is no external resolver call. The user's pod profile
at `…/profile/card` links the Nostr identity to a WebID via a `foaf:Person`
record, making the identity resolvable in Linked Data contexts.

### Why not JWT

The legacy email/password JWT login was removed: it needed a credential store
(an attack surface), JWTs had no revocation, and the shared signing secret was
routinely left at its insecure default. NIP-98 bootstraps sessions with **zero
server-side secrets** and built-in replay protection. The old JWT secret env
var is a dead relic — remove it from any compose file.

---

## 3. Authorisation

### Handler-boundary enforcement (no CQRS bus)

VisionClaw uses hexser command/query handlers — **19 `DirectiveHandler`**
(writes) and **25 `QueryHandler`** (reads). There is no central message bus
(ADR-089): each handler is invoked directly, and authorisation is enforced at
that boundary before the domain model is touched.

- **Directives** (POST/PUT/DELETE) require an authenticated session; the
  validated `pubkey` is injected and becomes the `author` of any state change.
- **Queries** (GET): graph and ontology reads are public-or-optional; settings
  and user-specific analytics require authentication.

`RequireAuth` middleware is applied at the route-scope level, not per handler
(ADR-011): WebSocket upgrades and mutating REST endpoints fail **closed** — no
"log and allow", and query-string token auth is disabled in production.

### Optional auth and visibility tiers

A binary authenticated/unauthenticated split cannot serve both a public
showcase graph and per-user private nodes. Read routes therefore take an
optional identity, and `RBAC_PUBLIC_READS` sets whether anonymous reads pass:

| Caller | `/api/graph/data` sees |
|--------|------------------------|
| No `Authorization` header | `visibility = public` nodes only |
| Valid NIP-98 header | public nodes + own private nodes |
| Cross-user private nodes | opacified stubs (existence acknowledged, content redacted) |

An **invalid** header still returns 401 — optional means "may be absent", not
"may be wrong". The graph-store query filters on `visibility` and
`owner_pubkey`; cross-user private nodes are never silently dropped and never
leaked in full.

### Roles

Roles are **Owner > Admin > Editor > Viewer** (`src/models/rbac.rs`), held in a SQLite role store (`src/services/role_store.rs`) and bound to the verified pubkey.

| Role | Capabilities |
|------|--------------|
| Viewer | Read |
| Editor | + create, update and delete graph content |
| Admin | + settings, administration and power-user routes |
| Owner | + ownership of the role store |

An unassigned pubkey is Admin if it is listed in `POWER_USER_PUBKEYS`, otherwise the value of `RBAC_DEFAULT_ROLE` (Viewer when unset). Whether anonymous reads pass is set by `RBAC_PUBLIC_READS`. A failed role lookup gives Viewer.

### Auth-service consolidation (ADR-088)

Six auth modules (≈2,349 lines) grew independently. ADR-088 consolidates them
behind a single `AuthService` trait yielding an `AuthIdentity`
(`Nostr { pubkey, delegation }` / `Enterprise` / `Anonymous`), a
`CompositeAuthService` chain (Nostr → Enterprise → Anonymous), and one Actix
`AuthMiddleware`. Critically it **removes `SETTINGS_AUTH_BYPASS`**: dev mode
returns `AuthIdentity::Anonymous` for localhost origins under
`APP_ENV=development`, and no bypass path exists in production.

### Public vs protected operations

| Operation | Auth |
|-----------|------|
| `GET /api/graph/data` | Optional (anonymous → public tier) |
| `GET /api/ontology/hierarchy` | No |
| `GET /api/health/*` | No |
| `GET/PUT /api/settings/*` | Yes (own settings only) |
| `POST/DELETE /api/graph/*` | Yes, power user |
| `POST /api/bots/*` | Yes |
| Solid pod (`/solid/pods/{npub}/*`) | Yes, NIP-98 as the pod's own user, subject to WAC |
| WebSocket upgrade (`/wss`, `/ws/presence`) | Token / challenge at upgrade |

Node IDs encode type in their upper flag bits; handlers check the flag before
mutating (ontology nodes immutable to standard users; agent nodes mutable by
the owning pubkey only). Settings are keyed by `pubkey`, so there is no
cross-user settings leakage.

---

## 4. Data sovereignty (Solid pods)

### What lives where

| Data | Location | Why |
|------|----------|-----|
| Knowledge / ontology nodes | Shared in-process Oxigraph + SQLite | Public or organisation-wide |
| Physics / UI preferences | Settings, keyed by pubkey | Per-user preference |
| Agent episodic / semantic memory | RuVector (`ruvector-postgres`), through the MCP tools | Shared by the agents; not in the pod (ADR-2238) |
| Saved graph views, images an agent makes for a user, WebID profile | User's Solid pod | Personal / self-sovereign |

### Web Access Control

Each pod (`/<npub>/`) is made with a `.acl` resource of its own, following WAC (Web
Access Control) semantics. It grants:

- **Owner** (the pod's `npub`): read, write, append and control, in the whole pod.
- **Public**: reading the listing of the pod's top folder, and nothing in it. A caller
  who has not signed in is refused even that unless `SOLID_ALLOW_ANONYMOUS` is on.

The pod is embedded (`solid-pod-rs`, served at `/api/solid`) and applies the WAC
rule on every request. Three rules are the server's own:

- Making a pod writes nothing outside it. There is no access rule at the root of the
  store, so what has no rule above it is closed. Earlier releases wrote one there:
  [`root-access-rule`](../reference/cli.md#commands-of-the-server-binary) finds it.
- Reading or writing an access document (`.acl`) or metadata document (`.meta`) takes
  Control of what it describes, by any method and however its name is spelt. An access
  document that holds no rule is refused (422).
- Adding to a folder needs Append. Replacing what is there needs Write: a `Slug` that is
  taken is otherwise given another name.

### NIP-26 delegation

NIP-26 delegation is **not implemented**: no request can be attributed to a user through an agent. See [identity and authority](../IDENTITY-authority-chain.md).

### GDPR posture

Personal data lives in the user's pod, so VisionClaw need not service deletion
requests for pod content — the user deletes it. The shared store holds only
public knowledge nodes. Server-side settings are keyed by a pseudonymous
`pubkey`; there is no route that purges them (see [DATA-authority-erasure](../DATA-authority-erasure.md)). The server **must not**
log pod payloads or setting values (§8).

---

## 5. Transport security

### TLS

All production traffic uses TLS 1.2+ (1.3 preferred), Mozilla Intermediate
cipher profile, with a trusted CA — no self-signed certificates in production.
HTTP redirects 80 → 443; WebSocket is `wss://` only (`ws://` permitted for
`localhost` in development); the pod server is served over HTTPS.

### WebSocket upgrade

Every socket route is one row of a table, and one function checks each upgrade
before the connection is accepted (`src/handlers/socket_flow_handler/ws_upgrade.rs`):
the rate limit, the Origin, the caller's signature and the caller's role. The
signature is a single-use NIP-98 event for this server's own address, carried in a
header, so nothing secret is in the URL. What counts as this server's address is
configured (`VISIONCLAW_PUBLIC_ORIGINS`), never read from the request. The table, and
the exceptions for speech and presence, are in the
[WebSocket protocol](../reference/websocket-protocol.md#authentication).

### BIP-340 presence auth

The XR presence channel (`/ws/presence`) does not trust a claimed DID. Before
anybody enters a room the server issues a 32-byte random nonce; the client signs a
NIP-98 event that names the address it dialled, the room and that nonce; the server
verifies the **BIP-340 Schnorr** signature and compares all three with its own
(ADR-2264). The event is good once, for 60 seconds, so a captured handshake cannot be
replayed, and a dishonest server cannot pass on another server's nonce and enter
there as its visitor. This closes DID forgery (T-WS-1, §7) and fails closed per
ADR-011.

A proved key says who somebody is, not that they may come in. A room admits only keys with a role on
this server, or for a private room those on its list, and refuses everyone when it cannot tell
([ADR-2236](../adr/ADR-2236-presence-rooms-admit-only-keys-with-a-role.md)). That matters because everyone in a
room is sent the position of everyone else's head and hands.

### Binary protocol

The position-update protocol carries only numeric node IDs and `f32`
position/velocity components — no pubkeys, no tokens, no identifying fields. An
eavesdropper learns only that nodes moved. The current default is the **V4
delta** format; the fixed **V3** layout uses a 52-byte node record
(`BINARY_NODE_SIZE_V3`), V2 used 36 bytes. The version byte is validated on
every frame; unknown versions are rejected, not truncated, and payload length
must match the declared node count exactly. Adding any per-frame field requires
an ADR superseding the protocol unification decision — enforced by a schema
snapshot test, so PII cannot accrete silently into the wire format.

### Input validation boundaries

Defensive validation at every untrusted edge:

| Boundary | Validation |
|----------|------------|
| WebSocket messages | `JSON.parse` in try/catch; malformed messages logged and discarded |
| Binary frames | Header size, declared-vs-actual length, version check, per-record multiple, truncation skip |
| Query responses | Request-ID matching, per-query timeout |
| Remote avatar data | Position/rotation parsed with null checks |
| Hand-tracking joints | Joint-array bounds check before mesh update |

### CSP and rate limiting

The client `index.html` ships a Content-Security-Policy restricting script,
style and connection sources — mitigating XSS and exfiltration in the WebXR
client. Rate limiting is per-IP at the gateway:

| Parameter | Default | Env var |
|-----------|---------|---------|
| Window | 60 s | `RATE_LIMIT_WINDOW_MS` |
| Max requests | 100 / window | `RATE_LIMIT_MAX_REQUESTS` |
| WebSocket connections | 100 concurrent | `WS_MAX_CONNECTIONS` |

Exceeding the limit returns `429`; clients are expected to back off
exponentially.

---

## 6. Secret management (SOPS + age)

Secrets are encrypted at rest with **Mozilla SOPS v3 + age** (ADR-109), not
left as plaintext on disk. The 15 live secrets — LLM API keys, a GitHub PAT,
database passwords and `SERVER_NOSTR_PRIVKEY` — are split:

- `secrets.enc.yaml` — SOPS-encrypted (AES-256-GCM per value), **committed to
  git**. Git history becomes the audit trail.
- `.env.example` — non-secret vars and placeholders for documentation.

Each operator holds one age keypair (`~/.config/sops/age/keys.txt`); the public
key is listed in `.sops.yaml`. `scripts/sops-env.sh` decrypts and exports at
runtime via `sops exec-env`. Rotation re-encrypts with a new public key and
commits — zero new infrastructure, both tools being single static binaries.

These secrets must hold non-default values before production:

| Variable | Purpose |
|----------|---------|
| `SESSION_SECRET` | Session token signing key (required) |
| `WS_AUTH_TOKEN` | WebSocket pre-auth token (required) |
| `SERVER_NOSTR_PRIVKEY` | Server's own Nostr identity |
| `POSTGRES_PASSWORD` | RuVector / PostgreSQL password |
| `POWER_USER_PUBKEYS` | Comma-separated admin pubkeys |

Nostr private keys belong to users (and the operator) and are never rotated by
the request path; rotating `SESSION_SECRET` invalidates all live tokens and
forces re-authentication.

### Production hardening (`APP_ENV=production`)

- **Release env hygiene**: a release build hard-exits (code 2) on any dev escape
  hatch — `SETTINGS_AUTH_BYPASS`, `VISIONCLAW_DEV_MODE`,
  `ALLOW_INSECURE_DEFAULTS`, `--allow-skip-auth`. `SETTINGS_AUTH_BYPASS` is
  removed entirely under ADR-088; no bypass path exists in production.
- Secret types implement masking `Debug`, so credentials cannot leak into logs.
- The Docker socket (`/var/run/docker.sock`) is not mounted into any container,
  removing a container-escape vector.

---

## 7. XR APK threat model (STRIDE)

The Godot 4 native Quest 3 client (`godot-rust`/gdext APK), the Rust presence
service (`/ws/presence` + presence broadcast actor), the avatar pose stream and
LiveKit voice add an untrusted-device threat surface that the browser client
does not. This section folds the STRIDE/DREAD analysis into the security model;
the device is untrusted from the server's perspective.

### Assets, ranked by impact-if-compromised

| Asset | Sensitivity | Class |
|-------|-------------|-------|
| APK release signing key | Critical | Operational secret |
| User Nostr private key (Keystore or remote signer) | Critical | Identity secret |
| Eye-gaze vectors (Pro path only) | Critical | Biometric, GDPR Art. 9 |
| Scene mesh / spatial anchors | Critical | Physical-location PII (Art. 9) |
| Hand kinematics (joint angles) | High | Behavioural biometric (Art. 9 if persisted) |
| Voice / audio stream (LiveKit) | High | Voice biometric |
| Avatar pose stream (90 Hz) | Medium | Pseudonymous behavioural pattern |
| Room metadata (ids, member DIDs, join/leave) | Medium | Pseudonymous PII |

### Trust boundary

```mermaid
flowchart TB
    subgraph dev["User's Domain (Quest 3)"]
        XKey["Nostr key (Keystore or remote signer)"]
        APK["Godot 4 APK + godot-rust hot path"]
        Mesh["Scene mesh / eye gaze (never leaves device)"]
    end
    subgraph wire["Public Internet"]
        XTLS["wss and DTLS-SRTP"]
    end
    subgraph srv["VisionClaw Server"]
        Pres["/ws/presence (NIP-98 event)"]
        PAct["presence actor (pose broadcast)"]
        Aud["Audit ledger (room join / leave)"]
    end
    subgraph lk["LiveKit"]
        SFU["SFU (opaque encrypted RTP)"]
    end
    XKey -->|"sign address, room and nonce"| APK
    APK -->|"pose 90Hz, gestures"| XTLS
    XTLS --> Pres
    Pres -->|"validated DID"| PAct
    PAct --> Aud
    APK -.->|"encrypted RTP"| SFU
    Mesh -.->|"DEFAULT DENY"| XTLS
```

### STRIDE summary and top threats

- **Spoofing** — the highest threat is a forged DID at the presence handshake,
  closed by the signed event (§5). Avatar impersonation is blocked by
  minting avatar IDs server-side at join; voice spoofing by deriving the LiveKit
  `participant_identity` from a server-issued, DID-gated token.
- **Tampering / DoS** — malformed frames are bounded (per-frame node cap, exact
  length validation, `catch_unwind` per-room isolation, fuzz harness); floods
  are per-session rate-limited (excess dropped); impossible pose and
  non-anatomical hand kinematics are rejected by `validate_pose()`.
- **Information disclosure (PII)** — the defining XR risk. **Scene mesh is
  default-deny** (no serialiser; adding it to any wire format needs an ADR),
  **eye gaze is opt-in** and on-device only, **pose and hand kinematics are
  in-flight only** (sent to the
  room's members; the server keeps only the newest, in memory, until its owner leaves), and passthrough texture is
  non-readable in user space.
- **Repudiation** — only a minimal membership ledger `(room_id, pubkey,
  join_ts, leave_ts)` is kept for moderation; pose and voice are not logged.

| Threat | STRIDE | Priority | Primary mitigation |
|--------|--------|----------|--------------------|
| Forged DID at handshake | S | Critical | BIP-340 single-use challenge |
| Malformed frame → OOM/panic | T/D | Critical | Bounds + fuzz + per-room isolation |
| Pose-frame flood | D | Critical | Per-session rate limit, drop excess |
| Avatar impersonation in room | S | High | Server-minted avatar IDs |
| Sybil DIDs flood public room | D | High | Invite-list ACL; IP-rate-limit joins |
| Pose injection (velocity/OOB) | T | High | `validate_pose()` gate |
| Scene-mesh exfiltration | I | High | Default-deny, no serialiser |
| Room enumeration | I | High | UUIDv4 ids, opaque error |
| Eye-tracking leak | I | High | Opt-in consent, on-device only |
| APK reverse-engineering for keys | I | Medium | Android Keystore / remote signer |

### Compliance

Lawful basis for pose/voice is contract performance (the user joined the room).
Eye gaze, scene mesh, persisted hand kinematics and voice-for-identification are
GDPR Art. 9 special-category data: **none are persisted or transmitted
server-side by default**, and enabling any requires explicit consent and a
documented DPIA. Data minimisation holds — the server stores only the
pseudonymous membership ledger; right-to-erasure inherits the §4 posture and
needs the same purge, which does not exist yet, to cover the ledger.

---

## 8. Audit trail

These events are written to structured JSON logs (stdout) at `INFO`+:

| Event | Fields |
|-------|--------|
| NIP-98 auth attempt | `pubkey`, `method`, `url`, `result`, `ip`, `ts` |
| Session token issued / rejected | `pubkey`, `expiry` / `reason`, `ip` |
| Directive received / rejected | `pubkey`, `command_type`, `entity_id` / `reason` |
| WebSocket opened / closed | `ip`, `pubkey`, `duration_s`, `reason` |
| Presence room join / leave | `pubkey`, `room_id`, `ts` |
| Settings mutation | `pubkey`, `setting_key` (value **not** logged) |
| Rate limit exceeded | `ip`, `endpoint` |

The backend emits OpenTelemetry spans mirroring these fields
(`OTEL_EXPORTER_OTLP_ENDPOINT`). **What must never be logged**: pod payloads,
setting values, full mutation request bodies, NIP-98 event `content`, and
persisted IP addresses.

---

## 9. Known constraints

These are recorded trade-offs, not oversights.

- **No mTLS between internal services.** Backend ↔ pod server ↔ RuVector ↔
  PostgreSQL use plain TCP inside the Docker network (the graph store is
  in-process, so it has no network hop). Multi-host deployments should add a
  service mesh.
- **No automated secret rotation.** `AUTH_TOKEN_EXPIRY` bounds token lifetime,
  but rotating `SESSION_SECRET` is a manual SOPS re-encrypt + restart.
- **Token in WebSocket URL.** Unavoidable (no custom headers at upgrade);
  mitigated with short-lived tokens and enforced WSS.
- **Nostr DIDs are Sybil-prone.** Mitigation sits at the room-membership layer
  (invite-list ACLs, per-IP join limits), not the identity layer.

---

## See also

- [XR Architecture](xr-architecture.md) — presence channel and avatar pipeline
- [Solid Sidecar Architecture](solid-sidecar-architecture.md) — pod server, WAC, NIP-98 handler
- [User-Agent Pod Design](user-agent-pod-design.md) — per-user provisioning (its delegation design is not implemented)
- [Backend Architecture](backend-architecture.md) — hexser directive/query handlers
- [DDD Bounded Contexts](ddd-bounded-contexts.md) — context boundaries and ownership
- [Technology Choices](technology-choices.md) — Oxigraph, Nostr, Solid rationale
- [Binary Protocol](../reference/binary-protocol.md) · [WebSocket Protocol](../reference/websocket-protocol.md) · [REST API](../reference/rest-api.md) · [URN ↔ Solid mapping](../reference/urn-solid-mapping.md)
- [Nostr Auth How-To](../how-to/features/nostr-auth.md) · [Security Operations](../how-to/operations/security.md) · [Server Nostr Identity](../how-to/operations/server-nostr-identity.md)
- Governing ADRs: [ADR-011 Auth Enforcement](../archive/adr/ADR-011-auth-enforcement.md) · [ADR-028-ext Optional Auth](../archive/adr/ADR-028-ext-optional-auth.md) · [ADR-088 Auth Service Extraction](../archive/adr/ADR-088-auth-service-extraction.md) · [ADR-109 SOPS Secrets Management](../archive/adr/ADR-109-sops-secrets-management.md)
