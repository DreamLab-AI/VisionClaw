---
id: ADR-2246
title: The headset encrypts its connections, asks once about a self-signed server, and is set up from inside
date: 2026-12-23
decision_status: proposed
implementation_status: partial
activation_status: inactive
supersedes: []
superseded_by: []
verified_commit: 7e3f4b48eb2754f1f1d01fb30622f603f84175a9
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
2. **Self-signed: ask once, then hold.** Only for a server whose connected address is on a local network (private, link-local, loopback, or the 100.64/10 range) **and** whose name is local: a number, a single word, or a name under `.local`, `.lan`, `.home`, `.home.arpa`, `.internal` or `.ts.net`. The address alone is not enough, since DNS on the home network can put any public name on a local address. The dial is refused before anything is sent; the headset shows the SHA-256 fingerprint and needs two separate presses, neither taken in the first 0.8 s of a screen. The certificate's names are not compared with the host, and only those that are valid names are shown. The pin is for that `host:port`. Any other certificate there, a public one included, is then refused, with both fingerprints shown. So is a self-signed one where a public one was seen before. Dates are checked even when pinned.
3. **A changed certificate never removes the old pin by itself.** The new one is offered in its place only if it would pass as a first use, or a public authority vouches for it, and the old pin holds until the wearer confirms. **No switch skips verification**, and none may be added. A certificate that is not self-signed and has an unknown issuer or the wrong name is refused and never offered; an expired one is never offered.
4. **HTTP is held to the pin.** The confirmed certificate is given to every `HTTPRequest` as its only authority (all but `DocHttp`, which fetches documents from a public site), and none of those follows a redirect. A new request node must go through `NetTrust.secure_request`, directly or by being a child of the scene at start. An `XR_BACKEND_HTTP` on another `host:port` is verified, but its certificate is never asked about.
5. **Plain `ws://`** to this same device works as before. To any other host it still works, because existing set-ups use it: Settings › Server says "Not encrypted: others on the network could listen, and somebody who alters the traffic could act as you." (for a plain `XR_BACKEND_HTTP` as well), a notice says so once per launch and again after each server chosen on the panel, and typing such an address in the headset takes a second press.
   *Amended 2026-12-25 (allowed by the owner, with a warning to the wearer):* held speech may use it too, but only when the address the connection has reached is on a home network: private, link-local or loopback (`is_home_network`). The name does not count, and every connection is judged anew, before a byte is written. This is rule 2's list without 100.64/10. Tailscale uses that range and encrypts by itself, but so do providers that put many customers behind one address, and the number does not tell which. Rule 2 only asks a question there; sound that has gone out cannot be taken back. Somebody who passes the traffic on, and does not only listen, gets a socket that is good for held speech and nothing else: no recording, agent command, setting or change to the graph in the wearer's name (ADR-2262, Consequences). For the graph's own socket and signed requests without encryption nothing has changed.
6. **The panel.** `connection_panel.gd` over the HUD: address (https assumed), four recent servers, trust, change, approval, and a reason for each failure. A choice is kept in the recent list once that server answers, and in `user://headset.cfg` as the start-up server unless the app was started with one. It outranks the environment until the app closes. An address with a user, query or fragment is refused when typed and not copied when configured. It opens by itself for a question, on a headset with no server, once for a new kind of failure on a standalone headset, or to answer something done on it; never over an address being typed. The settings file is replaced by rename; if it cannot all be read, a copy is kept and the first-use screen says that a confirmation may have been lost.
7. **No role.** The panel shows the key as the desktop's People and roles screen does (`npub1abcde…uvwxyz`; that screen is on a branch not yet merged) and whole. A refused room is asked again once a minute. Admission (ADR-2236) is unchanged.
8. **The room behind the graph** is a switch, off by default, offered only where the runtime reports an alpha blend mode. SteamVR with a Vive is expected to report none (not measured). On a Quest that needs the OpenXR Vendors plugin, which is not in the project. The room is dimmed, and links are drawn stronger.
9. **Thumbsticks.** Right stick sideways: a 30° turn. Forward and release: teleport. The left stick flies. Neither turn nor teleport while pointing at the panel or menu, or holding something. Only for controllers whose main input is a thumbstick, by profile; a Vive trackpad flies as before.

## Consequences
- A server that renews its self-signed certificate must be confirmed again on every headset.
- The right stick no longer flies on Index, Touch and similar controllers: with that controller alone one can turn and teleport but not fly or go back.
- A home server with a self-signed certificate under a public-looking name is refused; reach it by its number or a local name.
- With no pin, Godot's requests trust the system's store (on Android, including authorities the user or a device manager installed), while the sockets trust Mozilla's set. With a pin, mbedTLS would also accept a certificate signed by the pinned one's key.
- **Presence sign-in can be relayed** (older than this record): the room signs only the server's nonce and time, so a server the headset is pointed at can pass on another server's challenge and join that room as the wearer. Graph and HTTP signatures name their server and are not affected. Closing it changes the wire protocol. *Closed by ADR-2264 (proposed), 2026-12-24.*
- The confirmation is worth what the comparison is worth: the wearer needs the fingerprint from somewhere else.
- The settings file holds certificates, fingerprints and addresses, no secret. Whoever can write it can change whom the headset trusts, as with its address before.
- `ring` has no post-quantum key exchange, for which rustls marks it deprecated. The alternative needs its own C build for Android.
- **Pairing cannot carry the address.** A pairing code goes from the headset to the desktop, over a connection that must exist already. An additive change that would help: the desktop's pairing form also shows the server's address and certificate fingerprint, to compare with the headset. Not built.
- The owner must still type the whole key unless the headset was paired. A server list of keys lately refused would close that. Not built.

## Verification
`xr-client/rust/tests/secure_connections.rs` drives the real pumps against a local TLS server: valid, first use, confirmed, changed, stolen certificate without its key, public then self-signed, expired, not yet valid, wrong host, unknown issuer, plain server on a TLS address and the reverse, reconnection. `tests/unit/test_connection_guide.gd` does it through the production scene and panel, HTTP included; `test_stick_travel.gd`, `test_passthrough.gd`. Reviewed by separate agents and by mutation on 2026-12-23. Images: `tests/visual/connection_capture.gd`. The arm64 library was built. **Partial**: no headset has run this, there is no APK, and passthrough has not been seen on a Quest.

## Last check

**Checked clause by clause on 2026-12-26 at `2092e3cfe`.** **Holds as far as the source can show.** 20 clauses hold, 0 differ, 1 cannot be shown from the source. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

**Not shown**

- 8: passthrough works on a Quest once the OpenXR Vendors plugin is added, and SteamVR with a Vive offers none

**Holds**

- 1: secure.rs opens every headset socket, with wss on rustls and ring (`secure.rs:761`, `transport.rs:132`)
- 1: a certificate from a Mozilla-set authority naming the host is accepted, unless another certificate is pinned there (`xr-client/rust/src/secure.rs:727`)
- 2: a self-signed certificate is offered only at a local-network address and under a local name (`xr-client/rust/src/secure.rs:202-248`)
- 2: trust needs two separate presses, none counted in the first 0.8 s of a screen (`xr-client/scripts/connection_panel.gd:26`)
- 2: the pin is per host:port; any other certificate there is refused with both fingerprints shown (`xr-client/rust/src/secure.rs`)
- 2: certificate dates are checked even when pinned (`xr-client/rust/src/secure.rs`)
- 3: a replacement is offered only if it passes as a first use or is publicly valid; the old pin holds until confirmed (`xr-client/rust/src/secure.rs:549-556`)
- 3: no switch skips certificate verification (`secure.rs`)
- 4: every scene HTTPRequest except DocHttp is held to the pin and follows no redirect (`xr-client/scripts/net_trust.gd:107-109`, `connection_guide.gd:143-150`)
- 5: plain ws to this device works; to another host it works with a warning and a second press when typed in the headset (`xr-client/scripts/net_trust.gd:112`, `connection_guide.gd:175-177`)
- 5 amended: unencrypted held speech goes only to a private, link-local or loopback peer, judged before any byte is written (`xr-client/rust/src/voice_link.rs`, `secure.rs:214`)
- 5 amended: a voice socket signed in by a challenge answer may send held-speech frames only (`src/handlers/speech_socket_handler.rs:60-67`)
- 6: four recent servers, and an address with a user, query or fragment is refused (`xr-client/scripts/net_trust.gd:15`, `xr-client/rust/src/secure.rs:71-88`)
- 6: a server is kept once it answers, and as start-up server only if chosen here with no XR_BACKEND_WS set (`xr-client/scripts/connection_guide.gd:367-373`)
- 6: settings are replaced by rename; an unreadable file is copied and the first-use screen says so (`xr-client/scripts/net_trust.gd:30-35`, `connection_panel.gd:140-141`)
- 7: the panel shows the key short, in the desktop's format, and whole (`xr-client/rust/src/secure.rs:844-847`, `client/src/features/people-and-roles/roleModel.ts:110-114`)
- 7: a room that refused the key is asked again once a minute (`xr-client/scripts/graph_scene.gd:56`)
- 8: the room view is a switch, off by default, offered only with an alpha blend mode; room dimmed, links stronger (`xr-client/scripts/passthrough.gd:12`, `graph_scene.gd:3940`)
- 9: on thumbstick controllers the right stick turns 30 degrees and teleports and the left flies; trackpads fly as before (`xr-client/scripts/graph_scene.gd:102`, `stick_travel.gd`)
- 9: no turn or teleport while pointing at the panel or menu, or holding something (`xr-client/scripts/graph_scene.gd:4095-4103`)

**Read since, on 2026-12-26 unless a line says otherwise.** Only what had changed in the cited files was read, not every clause again. What a line says of a commit holds for that commit.

- **`d40acfde3`.** `connection_panel.gd` takes the shared second press and keeps its 0.8 s, and `transport.rs` gives the address to sign; encryption and pinning are untouched. Between the merge and `b3c7a4f9d` rule 5 failed on a server with a task board: over an unencrypted home network the headset asked about its last task, the server refused, and Voice went off. Tasks are no longer offered or asked for there. The clauses hold.
- **`7e3f4b48e`, keyless sockets and notices (read 2026-12-28).** `transport.rs`: a key that cannot be read makes an unsigned upgrade instead of a failed dial, and the room session ends without one; no throwaway key signs. `connection_guide.gd` and `connection_panel.gd` add next steps to failures, say when there is no key and when a press came too soon. TLS, pinning, the two presses, the 0.8 s settle and the plain `ws` rules are unchanged. The clauses hold.

**Kept from earlier checks.** Each point is as it was written on its day; line numbers, "above" and "at HEAD" are of that commit, and a later line, an amendment or the check above may have settled it.

- **2026-12-24, `07010ff1c`.** `secure.rs` gains tests and one stand-in for the peer address that exists only in test builds; the line that reads the address is split in two and decides as before. All 14 faults planted in `transport.rs`, and 67 of the 69 outstanding ones, are now caught. The other two fail closed: another check still rejects the address, or a padded fingerprint is refused.
- **2026-12-24, `1de00147b`.** The review trigger applies: hold to talk is a new kind of connection. It opens `/ws/speech` through `secure.rs` and the same `connect_ws` as the graph socket, so a server is judged and pinned alike, and it signs its upgrade with the same key and no prompt. It is stricter in one way: voice is refused on an unencrypted connection to another machine.
- **2026-12-24, `dfe091728`.** The weakness recorded above is closed: the room sign-in names the address dialled. `transport.rs` builds that address, for the graph socket as well, from the host and port it connects to. `secure.rs` gains two kinds of problem, a server that is too old and a refused sign-in; `connection_guide.gd` has words for them and `net_trust.gd` retries them once a minute. How a server's certificate is judged is untouched.
- **2026-12-24, `5f78b4651`.** `transport.rs`: a server that is busy or saw the answer too late is retried like a lost connection; other refusals are still retried once a minute. The signed upgrade is shared with the voice socket, from main. `connection_guide.gd`: the room's refusal stays on the notice line when the graph connects. How a certificate is judged is untouched.
- **2026-12-24, `d7320614c`.** `connection_guide.gd` changes a comment. The connection panel is opened from Settings › Server. While a certificate waits for the wearer's word, or the connection is down, `graph_parity.gd` no longer asks the server for physics, settlement or the demonstration.
- **2026-12-25, `d65fb03f0`.** `connection_guide.gd`: choosing the server already in use, however it is written, no longer goes through `use_server()`: nothing is forgotten, and only what is down is dialled. The comparison takes in the HTTP and Codescape addresses. Certificates, pins and the questions about them are untouched.
- **2026-12-25, `54dd290d3`.** Rule 5 as amended above: `secure.rs` refuses an unencrypted connection for voice unless the address reached is on a home network (`is_home_network`); `is_local_network` for rule 2 is the same list as before. Certificates and pins are untouched. For voice `localhost` must have reached this device. The server page, the notice and the address screen say one sentence of an unencrypted server.
- **2026-12-25, `6d39237a8`.** `transport.rs` gives the address of a socket to whoever signs for it. Encryption and pinning are untouched; without them a result is not decided on, and over a network no task is taken (ADR-2262).

**Earlier wording.** This entry replaced 18 sections on 2026-12-26; 13 of them said that they were not checked clause by clause or against the decision. Their full text, with test counts and moved line numbers, is in `git show 82fceb5d2:docs/adr/ADR-2246-the-headset-encrypts-every-connection-and-pins-a-self-signed-server.md`; a pointer elsewhere in this record to a re-verification means that text.
