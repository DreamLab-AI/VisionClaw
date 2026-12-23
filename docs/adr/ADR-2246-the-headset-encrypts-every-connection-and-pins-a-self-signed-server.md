---
id: ADR-2246
title: The headset encrypts its connections, asks once about a self-signed server, and is set up from inside
date: 2026-12-23
decision_status: proposed
implementation_status: partial
activation_status: inactive
supersedes: []
superseded_by: []
verified_commit: 0c926d02b4024650681835b513da64ac3d3ba7e3
verified_paths: [xr-client/rust/src/secure.rs, xr-client/rust/src/transport.rs, xr-client/scripts/net_trust.gd, xr-client/scripts/connection_guide.gd, xr-client/scripts/connection_panel.gd, xr-client/scripts/passthrough.gd, xr-client/scripts/stick_travel.gd]
owner: jjohare
review_trigger: the owner accepts or rejects this record; the first session on a Quest 3; the OpenXR Vendors plugin is added; a new kind of connection in the headset client
repo: visionclaw
relates: [ADR-2076, ADR-2236, ADR-2242]
---

# ADR-2246 — The headset encrypts its connections, asks once about a self-signed server, and is set up from inside

## Context
- The client had no TLS: its sockets refused `wss://`. A home server offered only over https with a self-signed certificate could not be reached by a standalone Quest at all.
- The address could be set only with adb. A refused key got a 12-second notice and a retry that began at two seconds.
- Sockets are Rust (tokio-tungstenite); every HTTP request is Godot's `HTTPRequest` (mbedTLS). Both must reach the same verdict on a server. Voice opens no connection yet.
- ADR-2242 left passthrough out, and gave hands a turn and a teleport that controllers lacked.

## Decision
1. **One place judges a server.** `secure.rs` opens every socket. `wss` is rustls with `ring`, the estate's provider. A certificate from a public authority (Mozilla's set) that names the host is accepted.
2. **Self-signed: ask once, then hold.** Only for a server whose connected address is on a local network (private, link-local, loopback, or the 100.64/10 range). The dial is refused before anything is sent; the headset shows the SHA-256 fingerprint and needs two separate presses. The pin is for that `host:port`. Any other certificate there, a public one included, is then refused, with both fingerprints shown. So is a self-signed one where a public one was seen before. Dates are checked even when pinned. The way on is to forget the old certificate and confirm the new one.
3. **No switch skips verification**, and none may be added. An unknown issuer, wrong name or expired certificate is refused and never offered for confirmation.
4. **HTTP is held to the pin.** The confirmed certificate is given to every `HTTPRequest` as its only authority. A new request node must get `NetTrust.tls_options`, directly or by being a child of the scene at start. An `XR_BACKEND_HTTP` on another `host:port` is verified, but its certificate is never asked about.
5. **Plain `ws://`** to this same device works as before. To any other host it still works, because existing set-ups use it: the Session page says "not encrypted", a notice says so once per launch, and typing such an address in the headset takes a second press.
6. **The panel.** `connection_panel.gd` over the HUD: address (https assumed), four recent servers, trust, change, approval, and a reason for each failure. A choice is kept in `user://headset.cfg` once that server answers. It outranks the environment until the app closes. An address with a user, query or fragment is refused, so none can carry a credential. It opens by itself only for a question, on a headset with no server, or to answer something done on it.
7. **No role.** The panel shows the key as People and roles does (`npub1abcde…uvwxyz`) and whole. The room is asked again once a minute. Admission (ADR-2236) is unchanged.
8. **The room behind the graph** is a switch, off by default, offered only where the runtime reports an alpha blend mode. SteamVR with a Vive reports none. On a Quest that needs the OpenXR Vendors plugin, which is not in the project. The room is dimmed, and links are drawn stronger.
9. **Thumbsticks.** Right stick sideways: a 30° turn. Forward and release: teleport. The left stick flies. Only for controllers whose main input is a thumbstick, by profile; a Vive trackpad flies as before.

## Consequences
- A server that renews its self-signed certificate must be confirmed again on every headset.
- The right stick no longer flies on Index, Touch and similar controllers.
- The confirmation is worth what the comparison is worth: the wearer needs the fingerprint from somewhere else.
- The settings file holds certificates, fingerprints and addresses, no secret. Whoever can write it can change whom the headset trusts, as with its address before.
- `ring` has no post-quantum key exchange, for which rustls marks it deprecated. The alternative needs its own C build for Android.
- **Pairing cannot carry the address.** A pairing code goes from the headset to the desktop, over a connection that must exist already. An additive change that would help: the desktop's pairing form also shows the server's address and certificate fingerprint, to compare with the headset. Not built.
- The owner must still type the whole key unless the headset was paired. A server list of keys lately refused would close that. Not built.

## Verification
`xr-client/rust/tests/secure_connections.rs` drives the real pumps against a local TLS server: valid, first use, confirmed, changed, stolen certificate without its key, public then self-signed, expired, not yet valid, wrong host, unknown issuer, plain server on a TLS address and the reverse, reconnection. `tests/unit/test_connection_guide.gd` does it through the production scene and panel, HTTP included; `test_stick_travel.gd`, `test_passthrough.gd`. Images: `tests/visual/connection_capture.gd`. The arm64 library was built. **Partial**: no headset has run this, there is no APK, and passthrough has not been seen on a Quest.
