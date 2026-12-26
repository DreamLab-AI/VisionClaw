---
id: ADR-2262
title: Hold to talk moves the wearer, and gives an agent a task only after a confirmation
date: 2026-12-24
decision_status: proposed
implementation_status: partial
activation_status: inactive
supersedes: []
superseded_by: []
verified_commit: d40acfde3d141ee112a87db48bd6075e6cb61342
verified_paths: [src/services/speech_recogniser.rs, src/services/speech_upload.rs, src/services/speech_service.rs, src/services/spoken_reply.rs, src/services/voice_task.rs, src/services/forum_task.rs, src/services/forum_result.rs, src/handlers/speech_socket_handler.rs, xr-client/rust/src/voice_command.rs, xr-client/rust/src/voice_link.rs, xr-client/scripts/voice_control.gd, xr-client/scripts/voice_mic.gd, xr-client/scripts/voice_reply.gd, xr-client/scripts/voice_tasks.gd, xr-client/scripts/hud_task.gd, xr-client/scripts/hud_results.gd]
owner: jjohare
review_trigger: the owner accepts or rejects this record; the first session on a headset; a spoken command that would write anything; a second recogniser protocol
repo: visionclaw
relates: [ADR-2075, ADR-2134, ADR-2160, ADR-2189, ADR-2246, ADR-2247]
---

# ADR-2262 — Hold to talk moves the wearer, and gives an agent a task only after a confirmation

> **Amended 2026-12-25 by the owner.** Decision 1 said that no spoken command reaches an agent. His words: "I would like to be able to task agents but that should be gated by a confirmation". Decisions 11 to 14 are that change; everything else stands. **As of today no deployment has a receiver**: a task can reach the forum, but no agent there takes it up (see Consequences).

## Context
- A name is hard to enter in a headset: there is no keyboard at hand, and pointing finds only what is in sight.
- `/ws/speech` signs its callers in (ADR-2075), but its recogniser was a file upload to a service nobody runs, one upload held up everybody's speech, and the server's own notices arrived as if the user had said them.
- What `/ws/speech` hears can command an agent. A headset must not do that by accident.
- Codescape already has push to talk, with a streaming recogniser on the operator's own machine.
- Browser voice was withdrawn (ADR-2247) and calls between people are deferred (ADR-2160). Neither returns here.

## Decision
1. **Voice navigates and views.** The commands are a fixed list (`voice_command.rs`), matched as whole sentences. None writes shared data, approves, signs or changes a role, and none reaches an agent except as decision 11 says. No language model is asked. Other speech is shown back and does nothing.
2. **Held, and off by default.** The wearer turns Voice on in each session. The microphone runs only while the control is held (right stick or trackpad click, or a HUD button that a bare hand pinches), for ten seconds at most. Release has it recognised. The time limit, focus lost, headset off, a lost controller, a change between hands and controllers, connection lost, another server or Voice off discard it. An open approval case discards it too, takes no new press and shows no card, so that nothing lies over the decision. There is no wake word and no free-air gesture.
3. **Audio takes one path:** headset, the VisionClaw server the graph comes from, the recogniser at `VISIONCLAW_ASR_URL`. That has no default. The headset sends it over `wss://`, to this same device, or unencrypted to a server on a home network, never unencrypted to an address outside one (ADR-2246, rule 5; amended 2026-12-25, allowed by the owner, before that no other machine was allowed unencrypted). `voice_link.rs` judges the address reached, before the sign-in or any sound goes out, on every connection; a redirect is not followed. `localhost` counts as this device only if the address reached is. While Voice is on over such a connection, the Voice line and every voice card say "Not encrypted: others on this network could listen." A server found to be outside turns Voice off and says why. The headset sends its audio in 200 ms pieces so that the socket stays inside its frame allowance. The second leg is encrypted only if the operator gives a `wss://` address: a recogniser elsewhere than the server's own private network needs one. The server's code neither logs nor stores audio or words. The relay and WebSocket libraries write out every message from debug down, so the server leaves those lines out of its log unless `RUST_LOG` names the library itself (`log_filter.rs`).
4. **The server recognises and returns.** It holds an utterance until release, so a cancelled one never reaches the recogniser. The words go only to the socket that sent them, never to the listeners that act on `transcription`. Limits for each user, over all their sockets: 12 s, one at a time, 20 a minute.
5. **Names are looked up in the headset,** among the labels the server sent this wearer. A hidden node is therefore not found. An exact or unique match is followed; several, or a near match, are offered (five at most).
6. **The recogniser protocol is Codescape's** (24 kHz float frames in MessagePack over a WebSocket), so one service can serve both.
7. **Every failure is a sentence** on the wearer's card, with a code on the wire; a command the scene refuses is reported as refused. The rest of the client does not depend on voice.
8. **The older upload path** runs off the speech loop, in order for each user. Its failures and the server's notices are sent as `speech_notice`.

9. **Mute covers every use of the microphone** (added 2026-12-24). The panel had a Mute button that nothing listened to. While it is on, no press opens the microphone, the wearer is told so on the card, and the beat's Mic is off and cannot be turned on. Turned on during a press or a recognition, it discards it like the other interruptions in decision 2. Unmuting opens nothing by itself. It is kept between sessions, because a wearer who muted the headset expects to find it muted. If the settings file is there but cannot be read, the headset starts muted and says so. Mute switches the beat's input device off at once. Voice stays off at every start.

10. **What came of a command is also said aloud** (added 2026-12-25), to the wearer who gave it and in plain stereo. The server has the sentence spoken by the operator's own speech service (`VISIONCLAW_TTS_URL`, `VISIONCLAW_TTS_VOICE`) and sends the sound to the one socket that asked. What was heard is not repeated. The microphone and the reply never run together: a press ends the reply first. Mute, an approval case and everything that discards a press silence it. It has its own switch, on at first, and Voice itself is off at every start. Without a speech service the card alone answers. The words go to the address the operator set and nowhere else: a redirect is not followed, a proxy named in the environment is not used, and an answer that is not raw sound is not played. It ends when the listener loses the role that speaking needs. For a client that does not read, the server keeps some four seconds of a reply and no more.

11. **A task for an agent is proposed, then confirmed** (added 2026-12-25). "Ask Mira to …", "tell Mira to …" or "ask this agent to …" for the one selected. The words after "to" are the task as the recogniser wrote them; no model reads them.
    - *Who.* Agents are looked up among those this wearer was sent. A near match is offered, an unknown name is refused, none is guessed. If the task itself names a page or an agent that is not there ("the … page", "page called …"), the card says so; it does not stop the task.
    - *The gate is the server's* (`voice_task.rs`). Asking makes a proposal, which starts nothing. It holds the agent, the exact text and the asker, for one socket, once, for 60 s. It is sent only for a confirmation signed in the headset with the wearer's key (next point). The role is read at both steps (the rule for `POST /api/bots/submit-task`).
    - *What is confirmed is what the card shows.* Send signs an ordinary Nostr event of a kind of its own (27262, in the range that relays do not store), built from the card and not from the message that filled it: the server's address, the proposal's id, the agent's name, number and key, the text, the board, the column, and the time. The server compares each with its proposal and checks key, signature and time (60 s), takes the proposal out whatever comes of it, and only then goes on. No sign-in, approval or board event is such a confirmation, and it is none of those. The person's own signer still decides what reaches the board (decision 12); this comes in addition, on encrypted connections too.
    - *Somebody in between* who passes the traffic on and so holds the wearer's socket can therefore neither send a task nor change one unnoticed. Over a network without encryption there are no tasks (amended 2026-12-26): the server does not offer them there, and both ends refuse one. To a server on this same device a task goes without encryption, by the press only: "send it" does not count.
    - *The agent's key stands under its name,* in the short form that the desktop shows, because a name can be made to look like another. The server marks a name that mixes scripts, or that looks like the name of another agent on its roster (Unicode TS 39, by `unicode-security`). The card shows the mark, and it is read out. It stops nothing.
    - *Lost on the way.* If the line drops before the server has answered a confirmation, the headset asks for the last task. If that is another one or none, the headset gives its own up. The server refuses it from then on, even if it still arrives, and only then is the wearer told that nothing was sent. If the server has it, the wearer hears that. A server that was restarted meanwhile says that it does not know.
    - *What cannot be seen cannot be confirmed.* If the card has no room for all of it, or it holds a character that is invisible, turns the direction of writing or has no sign in the font, there is no Send.
    - *The card* shows the agent and the whole text, at most 400 characters, and it is read aloud. Nothing on it can be pressed in its first half second. Send is a press on it, or holding to talk again and saying "send it" or "yes, send it". "Yes" alone does not send: the recogniser hears it too easily.
    - *Dropped, not sent:* no answer, Cancel, Mute, focus lost, headset off, connection lost, another server, another proposal, an approval case opening.
12. **A confirmed task goes to the forum, signed by the person** (added 2026-12-25). The owner: "confirmation in the headset explicitly should have the same authority as that user approving in the forum". So it is the same two events by the same key as in the forum: a card in the agent's column of the board that `VISIONCLAW_TASK_BOARD` names, and the intent (kind 38000) that dispatches it (nostr-rust-forum ADR-2035, `contracts/kanban/v1`). The person's own signer signs both over NIP-46 (ADR-2233, D5); this server adds no signature and the headset holds no key of the person's.
    - *No more and no less than the forum.* What its readers would refuse is said at the proposal, by the forum's own library (`nostr-bbs-core`): no such column, an agent that is not active, a board by somebody who is no admin, a person without a paired signer. The forum decides in the end.
    - *Both are signed before either is sent.* If a signature is missing, nothing is on the board. If the relay takes the card and not the intent, the card in the headset says so; dropping it has the signer asked once more, to take the card off the board.
    - *An unknown outcome is told as unknown.* What is signed and not accepted is kept in memory and sent again, as the same events, only from a new card with a new confirmation. The proposal's id is the card's id, so a repeat falls on the same card.
    - *"Sent"* means that the relay has accepted both. The headset adds that no agent has picked it up yet: only an event of the agent's own could show that it has.
13. **The forum's record is the one that counts** (added 2026-12-25). The owner: "and it should be recorded there as though it had been processes in the forum with a note", and of that record: "that's the governance record of most merit i think". VisionClaw stores no task. Both events carry the tag `["note", "Confirmed in the VisionClaw headset", <time>]` inside the signature. The deletion that takes a dropped task's card off the board says "Cancelled in the VisionClaw headset" instead. It informs; no rule may treat such an event as more or less than another.
14. **An agent's result is approved in the headset by presses only** (added 2026-12-25). The results on that board wait in the headset's list of cases and open on the card that other cases use, with its two presses. "Send it" does not reach them, and no command is taken while the card is open (decision 2). An approval or a rejection is the forum's own decision (kind 31403), signed by the person's signer, with the note of decision 13. The person's reasoning stays apart from the note.
    - *What is shown is what is approved.* The server asks the forum's library (`card_to_approve`) and shows the card as the board has it, never the request's words for it. Before the signature and again after it, the board is read once more; if the text or the column is another one, nothing is approved. An approval that is signed and that the forum has not taken is compared in the same way before it is sent again. A result that does not fit on the card in full can be denied here, but not approved.
    - *Only over an encrypted connection.* Without encryption a result can be read and not decided: the approval names what was shown by the server's fingerprint, which the headset cannot check. The card says that others may read it too. The headset enforces this, not the server: another client could send a decision without encryption. That decision still needs the person's own signature over what was shown, and the server compares it.
    - *Who.* Only a person who is an admin of the forum is shown results or decides on them: the server reads the board with its own key, so it must not show it to anybody else. Nobody decides on a request made with their own key.
    - *"Approved"* is said when the relay has accepted the decision. One that is signed and not accepted is kept, and the same press sends the same event again. If the forum may have it, no other one is signed. A decision made in the forum meanwhile is shown, and stands.
    - *The card is not moved.* An approval lets it move; the forum moves it.

15. **The older voice ways give no agent work** (added 2026-12-25). The owner: tasking agents "should be gated by a confirmation". A recording ("spawn …", or any sentence taken for a task), a `voice_command` to an agent, and a recording that sounds like a change of the interface, which set the settings assistant to work, each reached an agent at once. None of them has a card to confirm on, so each is answered that it needs a confirmation, in the headset or on the panel, and nothing is sent. One rule says so for all of them (`voice_authority.rs`), after the role is checked. Asking for the status or the list of agents works as before. `/api/bots/submit-task`, `/api/bots/spawn-agent-hybrid`, `/api/bots/initialize-swarm` and `/api/bots/settings-command` are pressed, not spoken, and no speech reaches them. They give work by role and signed request, without a confirmation.

## Consequences
- **Whoever can listen on the network hears what is said on an unencrypted connection,** and reads the words that come back. They cannot act as the wearer with what they saw: see the next point.
- **On such a connection the upgrade is not signed.** The headset asks the open socket for a challenge and signs that (ADR-2075, amended 2026-12-25). The answer is good for this server's address, `/ws/speech`, one minute, one use and this one connection, and is refused as an ordinary sign-in, so a copy is worth nothing, also when the original never arrived. Until then a signed upgrade that the server had not taken in (too many requests, a proxy that answered in its place, a broken connection, a restart, since used events are kept in memory) was good for the rest of its minute to whoever had seen it. A server from before this sets no challenge and is given no signature: Voice goes off and says that the server is too old.
- **Somebody who can change the traffic, and not only read it,** can take over the open socket on an unencrypted connection, or pass the server's challenge on to the headset and hold a signed-in socket themselves. No sign-in prevents that, only encryption does. So such a socket is good for held speech only (ADR-2075, amended 2026-12-25):
  - *They can* hear the wearer, have speech of their own recognised in the wearer's name and use up the wearer's 20 a minute, and change the words that come back. The headset then does what those words say, within decision 1: it moves the wearer or changes what is shown on that headset. Over such a connection it carries out only the commands named in `WITHOUT_ENCRYPTION` (`voice_control.gd`), which are today's; one added later is refused there until it is put on that list, and nothing belongs on it that approves, sets a task, changes the shared graph or a shared setting, or changes the server. Nothing on it asks the server for anything either: "show memory" is refused there, because showing it fetches the memory cloud with a signed request, whose answer they could read and which they could use again; hiding it stays. "Agents", which opens their list on the panel, is refused for the same reason: while the list is open the headset asks whether a source of agents has fallen silent. It can be opened by hand. A test says every sentence that shows, hides or opens something, one added later too, and listens for any request.
  - *Spoken replies* work over such a socket where the server has them: `speak` and `speak_stop` are on its list, and the sound goes to the socket that asked and to no other. So whoever holds the socket can have sentences of their own spoken, at the operator's cost, and can hear the replies.
  - *They cannot*, with that socket, make a recording, command an agent, change a setting or the graph, answer an approval, or receive what the wearer dictates or is told on another connection. Recognised words set nothing off on the server: they are returned to the socket and that is all.
- **The graph's socket and signed HTTP requests on the same unencrypted connection are as before**: a signature the server has not taken in can be used by a listener for that one address and method, within a minute.
- **No agent takes these tasks yet.** The intended receiver is the forum route above. Its responder is a simulation, no board has an agent's column, and the contract is proposed. With `VISIONCLAW_TASK_BOARD` unset the headset says that tasks are not set up, and offers nothing.
- Somebody between headset and server can hold back a confirmation and deliver it within its 60 s, or swallow a Cancel. What is sent then is the task the wearer confirmed, never another. "Sent" is said only on the server's word that the board has it; without an answer the card says that it is not known.
- A proposal lives in the memory of one socket, so after a restart of the server an old confirmation finds none.
- A spoken task takes two signatures, and a third if it is dropped half sent. How often the signer asks is the person's setting there.
- VisionFlow's `docs/protocol/voice-addressing.md` says that a command must not be re-addressed by a name in the transcript. "Ask Mira to …" departs from that by the owner's wish; the wearer confirms the agent on the card.
- A kept task is forgotten when the server restarts. It is then not sent, but a card already on the board stays there.
- The forum answers whether somebody is an admin from its database alone, so an admin who is only in the relay's own settings is shown no results here.
- Results are asked for every 30 s, the newest 90 requests and of those at most 40 open cards.
- A page that a task names without the word "page" is not checked.
- What was said before Mute was pressed has already gone to the server, in 200 ms pieces. Pressed while the control is held, Mute has the server throw it away and the recogniser never gets it (decision 4). Pressed after release, while the words are being recognised, it comes too late for that: the recogniser has the audio, and only its answer is thrown away. To send nothing before release, the headset would have to hold the audio, which is a change to the protocol.
- Only Editors can speak: `/ws/speech` counts as a write. A Viewer is told so. Lowering that is the owner's decision.
- The operator must run a recogniser and set the variable; compose does not pass it yet. The recogniser takes one stream at a time, so two people speaking at once wait for each other, and one may be told it is busy.
- A program that read notices from `transcription` must read `speech_notice`. No client in this repository did.
- Only node names are searched, in the VisionClaw volumes on show. Codescape is not. Commands are in English.
- Whoever sent `voice_command`, or a recording with a command for an agent, from a client of their own is told that it needs a confirmation. Such a client can use `task_propose` and `task_confirm`.

## Verification
At `1cec30460`, on 2026-12-24:

- `cargo test -p visionclaw-server`: 2,740 passed, 0 failed, 90 ignored. `speech_socket_auth` (70) covers two users at once, a flood over several sockets, a cancelled utterance, one never released, one too long, malformed frames, and a slow upload that holds nobody else up. The recogniser's own tests cover one that is slow, busy, absent, redirects, or answers rubbish.
- `cargo test` in `xr-client/rust`: 820 passed, 3 ignored (grammar, near misses, name search, the socket).
- GUT, headless, 921 tests, 3 pending. `test_voice_control.gd` (42) covers release during the permission question, every way recording stops, an approval case, refused commands, and a private node that only its owner finds. On a heavily loaded machine full runs failed one or two timing-sensitive tests, different ones each time; each passed when its file ran alone.
- The library builds for `aarch64-linux-android`.
- At `1de00147b`, before the review and not repeated since: a real recogniser, once, with synthetic speech: three commands and one sentence of 8.6 s were recognised, in 0.4 to 2.0 s; noise and silence gave "nothing heard".
- **Not tried:** a headset. Its microphone, the Android permission question, the stick click and a real voice are unproven, so this stays partial.

## Re-verified 2026-12-24 (`b1228a888`, merge of ADR-2262 with ADR-2263)

Each side was verified on its own above. In the scripts both changed, the one function touched by both is `_apply_hands_focus`: losing focus now lets go of a held node and stops a recording. The merge adds one rule: no decision counts while the voice card shows.

**Not checked clause by clause** (corrected 2026-12-26). Checked by comparing what each side changed since `df7996110`, and by the full headset suite on the merge.

## Re-verified 2026-12-24 (`ed69d89ac`, Mute and text near the wearer)

Decision 9 is new and is what changed: `voice_control.gd` refuses a press while Mute is on and discards what is under way. `test_voice_control.gd` (52) covers it; nine of its ten new tests failed before the change. Decisions 1 to 8 are untouched. Not tried on a headset.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`d7320614c`, the headset's menus)

The grammar gains sentences: go back, fit view, show or hide a population, the names of the panel's places, and "mute". Each changes only what this wearer sees or hears, so decision 1 stands; "mute" only closes the microphone, and "unmute" and "unpin all" are refused by a test. The card stands above the panel or low in the view, out of the way of what is pointed at. The microphone's state is written "☐ Mic idle", "● Mic on" or "× Muted" everywhere, and the help of Mute says where sound goes: nowhere while it is closed or open for the beat, to the graph's server while held. After the release the panel says "▲ Sending" until the server has answered that all has come (`voice_link.rs`, tested on a line that is stuck). A touch under 0.3 s sends nothing and no longer drops the sentence before it.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff; `test_voice_control.gd` and the Rust tests of the grammar pass. Not spoken to on a headset.

## Re-verified 2026-12-25 (`c149ba9b8`, both grips in a room again)

`voice_control.gd`: "fit view" says so when the view is still changing. The words that are understood, and what they may do, are unchanged.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`9f5b4b73c`, spoken replies)

Decision 10 is new. The audio paths of decisions 3 and 4 are unchanged; a sentence of the headset's own goes the other way, to the speech service, and its sound to the one socket that asked.

- `cargo test --test speech_socket_auth`: 72 passed. Three are new: the sound reaches the socket that asked and no other, another reply or a stop ends the one before, and somebody who may only read has nothing spoken. The library tests of speech and voice: 63 passed, 2 ignored.
- Rust tests of the headset pass. GUT, headless: 1,195 tests, 1,192 passed, 3 pending. The shipping scene draws at most 38 calls a frame on software rendering.
- Four faults were planted in the headset (a press, Mute or an approval case that does not silence the reply; a reply said into a press). Each failed a test.
- **Real services, synthetic speech, no headset:** the Piper voice `jarvis-high` began to sound after 0.10 to 0.75 s, once after 1.0 s. The recogniser understood its short commands but not always a name: "violet gate" came back as "vile cape". "Send it." said alone was not recognised at all; "Yes, send it." with quiet around it was.
- **Not tried:** a headset. Whether its microphone still hears the last tenth of a second of a reply is unknown.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`2f195c030`, fixes to spoken replies)

Decision 10 gained its last two sentences after a review found that a redirect took the sentence to another host, that a web page was played as sound, and that a client which does not read could make the server keep megabytes.

- `cargo test --test speech_socket_auth`: 74 passed, two of them new. Library tests of speech and voice: 68 passed, 2 ignored.
- GUT, headless: 1,203 tests, 1,200 passed, 3 pending. The headset's Rust tests pass; one new test has its real socket answer the server's pings. The shipping scene draws at most 38 calls a frame on software rendering.
- Planted and caught: redirects followed (speech, voice intent), any content type played, no bound (2.7 MB were kept), a lost connection that does not silence, and voice turned off that still believes the server speaks.
- The real speech service answers `audio/pcm`.
- **Not tried:** a headset, or a slow link. Sound needs about 510 kbit/s; below that a reply has gaps with or without the bound.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`e75449faa`, speech without a proxy)

Decision 10: a proxy named in the environment is not used, and `audio/L16` is no longer taken for the samples that were asked for.

- `cargo test --test speech_socket_auth`: 75 tests. All passed but the new one of the bound, whose own mistake was corrected; it and the one of what is not sound then passed. Library tests of speech and voice: 69 passed, 2 ignored.
- Planted and caught, one test each: the speech client and the voice loop's client through a proxy, the 4 MB bound taken out (6 MB came), the older way playing a web page, `audio/L16` played.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## A microphone that loses sound (added 2026-12-25)

The card names it. The microphone of a Vive Pro stated 48,000 frames a second and gave about 27,400 while its tracking ran on the same USB line, and 48,200 without: the words came back wrong and nothing said why. The frames of a press are counted against a real clock. Below 85 % over at least a second the cards of that press say so and name the USB connection, whatever the recogniser made of it. Once a card has said what came of the press, or voice has gone off, the count is over: later cards are about something else. The first piece only starts the clock, and time in which the device's buffer may have gone round is not counted, so neither a slow start nor a slow picture raises it. The sound is not mended by assuming another rate, because what is missing is gone.

## Re-verified 2026-12-25 (`99e4ee3e0`, voice on a local network)

Decision 3 as amended above, with its consequences. What voice may do is untouched. The server lets a socket signed in by the answer to a challenge do held speech only, and without encryption the headset carries out listed commands only, none of which asks the server for anything. `localhost` that leads to another machine is given up.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`090caae48`, the headset's pieces together)

The card names a microphone that loses sound, as described under its own heading above. Since the list of agents asks the server for something, opening it by voice needs encryption; the test named under Consequences found that when the two changes met. When the microphone runs and what is sent are untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Checked 2026-12-26 at `2092e3cfe`, clause by clause

**The code differs from this record in the points below.** 20 clauses hold, 1 differ, 0 cannot be shown from the source. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

9 earlier sections above said that the decision holds without recording a check of each clause; they say so now, and what they tell of diffs and test runs stands.

Where an earlier section says, in any wording, that the decision holds or is unaffected, only the cited change was read. This section replaces it.

**Differs**

- Not every failure has a code or comes to the card: a role withdrawn in mid-session has no code, and a server without voice is told on the panel. (VC-RECORDS-WORDING)

The decision is not changed by this note. The ids are rows of the open-work register.

**Holds**

- 1. Fixed command list matched as whole sentences; none writes shared data, approves, signs, changes a role or reaches an agent; no language model; other speech is shown back and does nothing (`xr-client/rust/src/voice_command.rs`, `xr-client/scripts/voice_control.gd`)
- 2. Held only, off at every start, ten seconds at most, no wake word (`voice_control.gd`, `voice_mic.gd`)
- 2. Focus lost, headset off, lost controller, hands/controller change, connection lost, another server or Voice off discards; an approval case discards, takes no new press and shows no card (`voice_control.gd`, `graph_scene.gd:2924`)
- 3. Audio goes headset, graph's server, recogniser at VISIONCLAW_ASR_URL, which has no default (`voice_control.gd`, `src/services/integration_config.rs:98-99`)
- 3. Sent over wss, to this device, or unencrypted to a home network only; the address reached is judged before sign-in on every connection; localhost counts only if the address is loopback; no … (`xr-client/rust/src/voice_link.rs:267`, `xr-client/rust/src/secure.rs`)
- 3. 'Not encrypted' warning on the Voice line and every voice card; an outside server turns Voice off and says why; audio in 200 ms pieces (`voice_control.gd`, `voice_link.rs`)
- 3. The server's code neither logs nor stores audio or words **But:** not tested with the most detailed log level. (`speech_recogniser.rs`, `speech_socket_handler.rs`)
- 4. Held until release, so a cancelled utterance never reaches the recogniser; words go only to the sending socket; 12 s, one at a time, 20 a minute per user over all sockets (`src/handlers/speech_socket_handler.rs`, `speech_recogniser.rs`)
- 5. Names are looked up in the headset among labels sent; exact or unique is followed, several or near are offered, five at most (`voice_control.gd`, `voice_command.rs`)
- 6. Recogniser protocol is Codescape's: 24 kHz float frames in MessagePack over a WebSocket (`speech_recogniser.rs`, `crates/codescape-server/src/voice/asr.rs:33-101`)
- 7. A command the scene refuses is reported as refused; the rest of the client does not depend on voice (`voice_control.gd`, `graph_scene.gd`)
- 8. The older upload path runs off the speech loop, in order for each user; its failures and the server's notices are sent as speech_notice (`src/services/speech_service.rs`, `speech_socket_handler.rs:1331`)
- 9. Mute: no press opens the microphone and the card says so; the beat's Mic goes off and cannot be turned on; a press or recognition under way is discarded; kept between sessions; starts muted if … (`voice_control.gd`, `beat_pulse.gd`)
- 10. Outcome spoken in plain stereo to the one socket that asked; what was heard is not repeated; never together with the microphone; silenced by Mute, a case and whatever discards a press; own … (`voice_control.gd`, `voice_reply.gd`)
- 10. No redirect, no environment proxy, only raw sound played, about four seconds kept for a client that does not read (`speech_service.rs`, `spoken_reply.rs`)
- Consequence: unencrypted, the upgrade is unsigned and a challenge is answered; an older server is refused; such a socket does held speech and spoken replies only (`voice_link.rs`, `speech_socket_handler.rs`)
- Consequence: over such a connection only WITHOUT_ENCRYPTION commands run, a later one is refused until listed, 'show memory' and 'agents' are refused, and nothing on the list asks the server for … (`voice_control.gd`, `test_voice_control.gd:306-330`)
- Consequence: only Editors can speak; compose does not pass the variable (`speech_socket_handler.rs`, `docker-compose.unified.yml:514-515`)
- A microphone that loses sound is named: below 85 % over at least a second, with the USB hint (`xr-client/scripts/mic_tally.gd`, `voice_control.gd`)
- A touch under 0.3 s sends nothing and does not drop the sentence before it (`voice_control.gd`)

## Re-verified 2026-12-25 (`61caeab54`, one second press)

`voice_control.gd`: the warning of a microphone that loses sound ends with the card that says what came of its press, as its own heading now says. A server test holds that a socket signed in by a challenge is spoken to, and no other. When the microphone runs and what is sent are untouched.

**Not checked clause by clause.** Checked by reading the diff.

## Re-verified 2026-12-25 (`6d39237a8`, tasks and results by headset)

Decisions 11 to 14 are new, and decision 10 ends a reply when its listener loses the role.

- `cargo test --test speech_socket_auth`: 82 passed. Library tests of speech, tasks, results and signing: 327 passed, 2 ignored. The signer and the relay are in-process stand-ins.
- The headset's Rust tests pass. GUT, headless: 1,226 tests, 1,223 passed, 3 pending. The shipping scene draws at most 38 calls a frame on software rendering.
- Pictures of the cards were looked at, the longest task with the longest notice included.
- Planted and caught at the server: a confirmation whose signature, key, kind, time, server or tags are not checked, or that is not looked at; a kept task that goes without one; the faults of a result's approval (another column, shown to anybody, not read again after signing, two presses, one's own request, forged events, strangers). In the headset: "send it" without encryption, no warning of it, signs that cannot be seen, a text without room, the message signed instead of the card, a resend without a card, silence or a lost connection not told, a result decided without encryption.
- **Not tried:** a headset, the real forum and its relay, a person's real signer, an agent that takes the task.

**The decision holds.**

## Re-verified 2026-12-25 (`912707256`, spoken work needs a confirmation)

Decision 15 is new.

- `cargo test --test speech_socket_auth`: 82 passed; after that the settings test gained a control (the same request from the panel does start a run) and passed again with the two beside it. Library tests of speech and voice: 75 passed, 2 ignored.
- Planted and caught: the old code of each way with the rule off, one failing test each. With the rule on, the old code of recordings and of settings gave no agent work either.
- No client in this repository sends a `voice_command`, a `set_ptt` or a recording; the browser's were withdrawn on 2026-12-23 (ADR-2247). Clients outside it are not known.

**The decision holds.**

## Re-verified 2026-12-25 (`26c2dd004`, what became of a spoken task)

Decisions 3, 11, 13 and 14 are more exact, after a review.

- `cargo test --test speech_socket_auth`: 83 passed. Library tests of speech, voice, forum, headset and log: 193 passed, 2 ignored. Clippy names nothing in the changed files.
- The headset's Rust tests pass, clippy and format are clean. GUT, headless: 1,230 tests, 1,227 passed, 3 pending. The card was looked at in pictures.
- Planted and caught at the server: a given-up confirmation is sent after all; too late for what never came; "nothing sent" claimed after a restart; a kept approval sent unchecked; no check after the signature; an approval that cannot go blocks a rejection; a cancel noted as confirmed; the two libraries not quieted; other names or scripts not looked at; the mark not sent.
- Planted and caught in the headset: another task's answer ignored; arrival not said; a forgotten task told as not sent; no key on the card; Send for an agent without one; the mark not shown; the mark not read out.
- **Not tried:** a headset, a live relay.

**The decision holds.**

## Re-verified 2026-12-25 (`e735fb4ac`, unused voice modules deleted)

The corrections of decisions 3, 11, 13 and 14 are merged in, and the modules that decision 15 left without a caller are deleted (ADR-2238).

- `cargo test --test speech_socket_auth`: 83 passed. Its server runs with the variables of the deleted modules still set, and nobody is called.
- The library tests of voice, speech, the forum, headset signing, configuration and canaries: 295 passed, 2 ignored.
- `cargo test -p visionclaw-domain`: one fails, the list of process spawns, for a test of spoken replies. The branch that lists it is not merged here yet.

**The decision holds.**

## Re-verified, 2026-12-26 at `d40acfde3`

A spoken task is sent only after a confirmation signed by the person (`voice_task.rs`), and without encryption both ends refuse one (`WITHOUT_ENCRYPTION` in `voice_control.gd:57`, `BY_ANSWER` in `speech_socket_handler.rs:65`). Between the merge and `b3c7a4f9d` a server with a task board offered tasks on such a connection too, the headset asked about its last one, and the refusal turned Voice off; they are no longer offered or asked for there. Decision 11 now says so. That the server refuses every `task_*` frame there is tested at the socket. The clauses hold.
