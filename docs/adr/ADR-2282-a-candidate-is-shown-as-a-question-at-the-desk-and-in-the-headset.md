---
id: ADR-2282
title: A candidate is shown as a question, at the desk and in the headset
date: 2026-12-28
decision_status: proposed
implementation_status: partial
activation_status: inactive
supersedes: []
superseded_by: []
verified_commit: bbd6e22df154441eb784403a52cfb1784438d1f1
verified_paths: [client/src/features/co-analysis, xr-client/rust/src/candidates, xr-client/scripts/hud_candidates.gd, xr-client/scripts/candidate_mark.gd]
relates: [ADR-2110, ADR-2127, ADR-2242, ADR-2260, ADR-2263, ADR-2270, ADR-2275, ADR-2277, ADR-2279, ADR-2281]
owner: jjohare
review_trigger: "Anyone mistakes a candidate for a recorded link, or a headset session shows that the page or the mark cannot be read."
repo: visionclaw
domain: XR-client
evidence_class: source+test
acceptance_boundary: "Tests and an acceptance run at verified_commit, over made-up data. The frame timing in a headset was taken unworn. Worn only in two informal tries by the owner, on 1 and 2 January 2027, with no measurement reported and no checklist followed: reading comfort, the mark in stereo and real presses are not confirmed by a structured check. The room was tried with two signed desks and a server, not with a headset and not by two people."
---

# ADR-2282 — A candidate is shown as a question, at the desk and in the headset

## Context
Both clients already have the pattern: a list, a card, a decision (`AcspCaseQueue.tsx`; `hud_decisions.gd`). Both also draw
many kinds of line. At the desk, amber dashes mean inferred links. In the headset one MultiMesh draws annotations,
bridges and data-space links. A candidate drawn as one more line would soon be read as one more link.

## Decision
1. **Same words in both.** The feature is called "Questions". Each is worded as a question, with "not recorded" for a
   missing link and never "false" (ADR-2127). Every code is worded by one table in the shared crate
   (`crates/visionclaw-candidate/src/codes.rs`), which the desktop reads as generated constants. Both show the label of
   ADR-2279, and "Synthetic data: made-up test data" where it applies.
2. **Desktop.** `client/src/features/co-analysis/`: a chip and a `CornerPanel`, mounted in `MainLayout.tsx` as the
   approvals are. It lists questions, opens one, shows the passages for and against side by side, and has the four verdicts.
   After a verdict it shows what was hidden. In a shared room a verdict is sent with the room, and the panel says so. An
   Editor can add a revision, erase their own verdicts and copy the draft
   proposal; an Admin can load a run.
3. **Types come from Rust.** `src/bin/generate_types.rs` writes `client/src/types/generated/candidates.ts` from the
   shared crate `crates/visionclaw-candidate`. The headset links the same crate. The server uses it for its replies.
   This generated file is committed, unlike the others, because the client imports tables from it and not only types, and
   its tests and the production image are built without Rust. A test of the generator fails if it is out of date.
4. **Headset.** A page **Find > Questions**. Requests, parsing, state, wording and the geometry of the mark are in the
   gdext crate (`xr-client/rust/src/candidates.rs`, with `client.rs`, `state.rs`, `wording.rs` and `mark.rs` under
   `candidates/`). Its class `CandidateClient` signs and sends the requests itself through Godot's `HTTPRequest`, so no
   script sees a reply; `hud_candidates.gd` lays out the page and passes presses on. The list is asked for once at each
   connection. The page is there only if the answer is a list or the server's own "not now" (503). The headset can read,
   judge and revise. It drafts no proposal, erases nothing and loads no run: those stay at the desk, and the server takes
   the last two only from the person's own key (ADR-2281, point 2).
5. **The mark.** It is drawn only for the question that is open, and only between nodes that are shown.
   - Each page has a ring broken in four places. The room's marks are whole.
   - A missing link, step or chain end is a row of separate dots with a wide gap in the middle and a "?" in it, in a colour
     used for no link (a green, `#1dffa2`, in both clients). Shape alone must tell it from a link, for people who do not
     see the colour. Conflicting evidence has rings only. Beside a proposed step, only the link that is not recorded has a row.
   - A recorded link that is in question keeps its own line, and gets the "?" beside it.
   - It has no arrow, cannot be picked, and is not in the edge data, so filters, paths, counts, layout and exports never
     meet it.
   - It must be found among 2,000 nodes and their labels. The rings, dots and the "?" have a dark rim and are drawn over nodes
     and labels, and the "?" stands on a dark disc.
   - **At the desk**, while one's own question is open, everything but the mark is darkened to rather less than half. This is
     one still rectangle in the mark's own draw. A question that somebody else shows darkens nothing. The headset does not do
     this: a layer over the whole view of both eyes costs fill in every frame, and nobody has measured it on one. A switch in
     the panel, "Dim the rest of the graph", turns it off. It is remembered for each person in that browser, and begins as on,
     except where the system asks for less transparency, more contrast or forced colours.
   - Nothing in the mark moves or fades, so there is nothing to change for people who want less motion.
   - **At the desk** (`CandidateMark.tsx`) it is one draw, and nothing is worked out per frame, because the graphics card reads
     where the nodes are. **That holds at the desk only.** In the headset (`candidate_mark.gd`, `candidates/mark.rs`) it is one
     draw and one small pass per physics step for as long as a question is marked, the wearer's own or one that somebody
     else shows the room; the glyphs are placed anew only if a marked node moved. While nothing is marked there is no pass.
6. **Giving a verdict in the headset.** The buttons take the same ray press from a controller and a bare hand (ADR-2242).
   ADR-2263 asks for a second press where a change is for everybody and cannot be undone. A verdict changes no graph, but
   the first cannot be taken back and opens what was hidden, so it takes two presses (`second_press.gd`) and has the
   0.8 s wait of the decisions card. A revision takes one, after the same wait. The desktop asks once more before the
   first one too, and has no wait.
7. **In a shared room.** A person may show the room that a question is open, as their selection is shown (ADR-2260), but only by
   pressing "Show in the room".
   - **What travels:** one optional field of the room message, the candidate's id. The server passes it only to receivers with
     a stored Editor role who may see the candidate, and otherwise drops it without saying so. Everybody else gets the same
     bytes in the same rounds of the room as if no question were open. Never relayed, before or after a verdict: verdicts, the fact that one was given,
     method, scores, and an unsent choice.
   - **Taken back** by a press, by closing the question or opening another, by leaving the room and by a lost connection. A
     verdict does not take it back, nor does a failed one: the room could tell by that. Coming back to a room shows nothing
     until it is pressed again.
   - **What it costs the room.** Who may be told is looked up about once a second, only while something is shown, and off the
     thread that sends everybody's poses; there is at most one look at a time in a room, and its answer goes out with a later
     ordinary round. What somebody without the role shows, or an identifier that is no question here, is refused after a
     lookup by key. Who has the role, what the graph has as public and whether the question is still there are asked at the end of a
     look, after all that may take long. No line of the log tells that a question is shown: neither the listing of the corpus that this
     and the candidate routes make is logged, nor the fetching of its files, which a corpus on GitHub names; those of the sync are, as before.
     The one exception is a warning that the corpus could not be listed. It has the same words after a request to the routes as after a look,
     so it tells that somebody reads a question or shows one, and neither which nor who. After such a failure a room has the corpus listed
     again only when 30 s are over (`LISTING_FAILED_KEPT`, `src/services/candidate_passages.rs`), or goes by the listing that a request got meanwhile. With the server's own rule over 24,000 made-up
     pages, the longest piece of work of the room's thread in the usual second was 0.3 ms without a question, 0.3 to 0.5 ms with one, and
     0.3 ms with a Viewer's identifier of nothing, and the usual second's longest wait for a pose at a Viewer's socket was the same to 0.3 ms.
     In some runs the thread was at work for 5 to 16 ms once: 7 of 24 when this was built, and 4 of 26 in an independent review, there always
     while a question was shown. **The question is not the cause.** The kernel is: with `kernel.numa_balancing` on, on a machine with more than
     one memory node, it goes through a process's memory now and then, on whichever thread has used enough processor time. The room's thread
     reaches that at about 0.5 s and again at about 1.0 s of its own work. In the test the first falls where a question is shown and the second after it
     was taken back. With a question it came in 4 of 32 runs, and with none shown at all in 5 of 32, eight of the nine at 502 to 505 ms of work. In 32
     runs of the test as it is now it came 5 times with a question, twice with a Viewer's identifier of nothing, and 9 times after both were taken
     back. In an independent review, 32 runs with a question had it 2 times in the question's part and 21 times after; 32 with none ever shown had it 3,
     2 and 17 times in the same parts. So few runs cannot rule out a small difference. A server with enough memory in use on such a machine can have
     this pause too, at moments that go by how much the thread has worked. **What is left of a tell:** a question adds to that work, about 1 ms a
     second in a test build, which was up to 5% in the medians measured and about 8% when the test's own measuring was made rarer. So the pause can
     come slightly sooner while one is shown, and probably more so in a quiet room; a quiet room was not measured.
     `tests/candidate_routes.rs` (`a_question_does_not_hold_up_the_room`) allows 4 ms more work in the usual second, 30 ms once, and 6 ms more
     wait, so work of 4 to 30 ms in fewer than half of the seconds would pass. It judges waits only if the machine was quiet before and after.
     It is a test build on one computer: no release build, network, slow disk, corpus on GitHub or worn headset.
     While a question stays shown and the corpus cannot be reached, the one warning comes again about every 30 s, a rhythm that hints at a room;
     looks and requests to the routes share that limit of 30 s, so a failure of the one within 30 s of the other's is not logged.
     Answers of the candidate routes to the people who are told are work on the same threads, as every request is.
   - **How often.** A seat can begin to show a question once in 2 s (`SHOWN_SPACING`, `src/actors/room_roster.rs`); one shown sooner
     waits, only the newest counts, and nobody is told. Taking back is never held up.
   - **Whoever is told** fetches the question with their own key, so the page check and the blind rule are theirs alone. The
     clients say who has a question open, mark its pages, and offer to open it. They wait a moment first, so that somebody
     who leafs through questions does not use up the others' requests. All sharers of a room together make a client fetch at
     most 20 questions a minute (`ROOM_FETCHES`, in both clients), of the 120 requests a minute that a person has. An answer is kept for a minute
     after the question was taken back. A question for which nothing is left is named as "shown in the room; open it yourself to
     read it", and read when the minute is over if it is still shown. What a person does themself is neither counted nor held up. If the server does not give a question, nothing is said.
   - **A verdict given there** names the room, from both clients (ADR-2281, point 7).
8. **No claims.** No text says that the feature, the graph view or the headset improves discovery (ADR-2277).
9. **Questions about the selected page.** While a page is selected in the graph, the list offers "About this page" with a number, beside "All
   questions". It leaves out the questions that do not name that page, by the same rule as the mark; opening, judging and showing one are as before.
   - **Both clients pick them out of the list they have read already.** Each entry of `GET /api/candidates` has the question with the
     pages it names, so there is no new route and no new parameter.
   - **What is sent.** Selecting a page, counting its questions and narrowing the list send nothing for this, from either client. Opening a question and reading on send
     what they always sent, when the person presses for it. **What the server can still see** is which questions a person opens: somebody who opens only those
     about one page sends the same requests as anybody who opens these, and the server could notice that they share a page. Reading on is seen as a request for the next 20, as it always was.
   - **In a narrowed list "Next" ends at the last question about the page** in the headset. Going on from there would ask for the next 20 where the whole list only steps on. So reading
     on is a press of its own, "More questions", as at the desk, and opens nothing by itself.
   - **Nothing new is shown.** The order is that of the list. The number counts questions the person has listed, and says "so far"
     while the server has more. The rest is not fetched for it: the server could tell by such requests.
   - **Who may not list questions** has no such button, no number and no text, whatever is selected.
   - **The room** gets no word because of the choice or the number. What is open stays open and shown when the choice or the selected page changes. The selection itself goes to
     the room as it did (ADR-2260), and so does a question that the person shows it.
   - It is kept in memory only: not after signing in as somebody else, nor after a new connection of the headset. Letting go of the page gives all questions back.
   - "No questions about this page." is an ordinary answer. In the headset the choice is a row of two buttons, or three with "More questions", for the usual ray press, with no new binding.
   - **Who loses the role meanwhile** keeps no list, number or choice. The server gives them the same 404 for a question as for an erased one, so after such an answer both clients ask for
     the list once more, which tells. A 403 for a question or a verdict tells the headset at once.

## Consequences
- One wire definition for three programs, and one set of fixtures that all of them read.
- The headset gains a page under Find. It must fit the 532 px, or `test_hud_ia.gd` fails.
- "In a shared room" on a verdict means that the person was in that room. Its absence does not show that a verdict was given
  alone: that is what the client said.
- Whoever sees that a question is open knows that its holder is looking at it, and not whether they have judged it.
- Older clients will ignore the new room field. Older servers will not send it.
- Reading comfort, the mark in stereo, and both kinds of press on a real device can only be judged in a headset. Until
  then these points are built and not confirmed.
- `XR-client.md` changes in the same pull request as the headset page.

## Verification
Read at `2cd120590` on 29 December 2026: `client/src/features/co-analysis/`, `xr-client/rust/src/candidates*`,
`xr-client/scripts/hud_candidates.gd`, `candidate_mark.gd` and `hud_ia.gd`. The tests are in
`client/src/features/co-analysis/__tests__/`, `xr-client/rust/src/candidates/tests.rs`,
`xr-client/tests/unit/test_hud_candidates.gd` and `test_candidate_mark.gd`; one file of replies, `tests/candidate-replies.json`,
is read by all three programs. `scripts/co-analysis-acceptance.sh` drives the desktop's own code against a real server,
not the headset. None of these was run for this note. Points 1 to 7 were brought into line with the code on that day; rows
T29 and T30 of the plan's test matrix wait for point 7.

Read again at `39ae4268d` on 29 December 2026, after the final review: both clients take a 401 or 403 of the gate on the
first list as no such feature, and say in words when they have asked too often. Points 3 and 4 were changed with the
code. The client's tests and those of the headset crate were run, not a headset.

Read again at `a0cebbd7d` on 29 December 2026, with rooms built (point 7) and the mark made easier to find (point 5). T29 is in
`tests/desk_presence.rs` (who is told; the same bytes for everybody else; the same times, on a clock that stands still) and
`tests/candidate_routes.rs` (the rule itself, and no trace of a verdict). T30 is `tests/room-candidate-parity.json`, read by the
presence crate and by both clients. They were run, with the tests of both clients and `scripts/co-analysis-acceptance.sh`. The
larger mark was looked at in software rendering: at the desk over 2,000 made-up nodes with their labels, and the headset's own
shader over 2,000 dots and 45 names in a scene made for that, not in a headset; each beside a picture of the one before. Three
things were decided while building: a verdict does not take a shown question back, only one's own question darkens the view,
and the headset does not darken it.

Read again at `d43fa6001` on 29 December 2026, after the offline command learned all five kinds (ADR-2275): only
`candidateReplies.test.ts` and the shared `tests/candidate-replies.json` changed. The file now has every kind and every
wording, and the client's co-analysis tests and the headset crate's candidate tests, which were run, read them all. The
Godot tests, which read the first list, were not run. The mark is as point 5 says. For a missing step the
rule of ADR-2275 asks only where one of the two links beside the proposed page is recorded already. The mark has a row only on
the side that is not recorded, which it tells by the recorded links of the evidence; where these name neither or both, it has
a row on both sides.

Read again at `d7b69df46` on 29 December 2026, the merge of the two changes above: rooms changed the clients and the server, the five kinds
changed only `candidateReplies.test.ts` and the shared replies file among the listed files. Read together; neither undoes the other. The
Godot tests were run on this merged tree before the pull request; their result is given there.

Read again at `50a4601c8` on 29 December 2026: for a missing step, both clients now leave the half that is recorded to the graph, and the
note at `d43fa6001` and point 5 were corrected with the code. Which half is recorded is told by a link of the evidence with the question's
relation, in its direction. The client's co-analysis tests and the headset crate's candidate tests have the three cases and were run;
the mark was not looked at again.

Read again at `ccbe56b3d` on 29 December 2026, after an independent review of rooms. The review found that a question that was shown held up
everybody's poses about once a second, for 14 to 70 ms, and that two questions that took turns made each recipient's client fetch 98 times
a minute. The statement that everybody else hears "at the same times" was not true then. Point 7 now says what is measured. The tests are
`a_question_does_not_hold_up_the_room` and `the_log_does_not_tell_that_a_question_is_shown` in `tests/candidate_routes.rs`,
`an_answer_that_takes_long_counts_when_it_comes` in `tests/desk_presence.rs`, that of `src/actors/room_roster.rs`, and those of the
fetches in `CandidatePanel.test.tsx` and `candidates/tests.rs`. Point 5 has the switch for the dark layer, and no longer says for both
clients what holds at the desk only. The tests of the server, both clients and the headset crate were run, not a headset.

Read again at `7ed7f877a` on 29 December 2026, after a second look at rooms, which found five small faults. A room was told of a question that a newer run had
replaced during a slow look. The desktop kept for ever an answer that came after the question was taken back; the headset did not, and has
the same test now. With a corpus on GitHub, each look logged the names of the question's pages at debug level. A listing that failed was made
again every second, and nothing said so. The timing test did not notice the walk through the graph alone on the room's thread: with 24,000
pages it does (13 ms in every second; the listing 127 to 142 ms once). It judges the usual second and the longest piece of all apart now. Point 7 was changed with the code. The tests are `a_look_that_takes_long_goes_by_what_is_so_at_its_end` and
`the_log_does_not_tell_that_a_question_is_shown` in `tests/candidate_routes.rs`, `a_listing_that_failed_is_not_made_again_at_every_look` in
`candidate_passages.rs`, and those of late answers in `CandidatePanel.test.tsx` and `candidates/tests.rs`. The log was tried with this server's
own client for GitHub and a stand-in that refuses every connection: an answer of GitHub, its listing, and what the HTTP library logs itself were not tried.

Read again at `c55b2a868` on 30 December 2026, after the cause of the single pause of the room's thread was looked for (point 7). A trace of the thread's system calls
had the pause outside any call. In runs without a question the kernel's own count for the whole machine, `numa_pte_updates`, rose by 20,000 to 59,000 in the turn with the
pause, and by 5,000 and 17,000 in two with one shown. A small program with 250 MB and none of this code has the same pause at the same kind of amount of work.
Balancing could not be switched off for a counter-test, which needs rights that were not there. A review had a counter-test without those rights: a small program
with 250 MB of writable memory paused in 12 of 12 runs, and with 250 MB of a read-only file, which balancing leaves out, in none of 12. Ruled out in runs of two minutes: the listing, which was let
go on the blocking pool each of six times, renewals included; the last hold of a graph, which the room's thread never had; and the size of the vault, where
6,000 and 48,000 pages gave the same 5 ms. A second pause of 2 to 4 ms, at 70 s, was there without a question too, and fits the test's own list of turns
growing; the list has its room from the start now. Only the test and a comment in `candidate_passages.rs` changed. The clients did not, and their tests were not run.

**Owner decision of 31 December 2026.** This record stays proposed until people have reviewed candidates. The only review of
candidates so far is a screen by language models: "Directional screen by language models. No person judged anything."

**On the owner's workstation, 31 December 2026, at `fbc163b54`** (an RTX 6000 Ada, made-up data, no headset on; as reported by the session
that ran it). This replaces the statement of the same day that the GPU gate had not run.
- **The four co-analysis test programs** (`candidate_erasure`, `candidate_routes`, `co_analysis_flag`, `desk_presence`): 68 passed, 0 failed.
- **The GPU gate, `scripts/gpu-physics-gate.sh`: it EXITED 1, so it did not pass.** Its tests: 4,732 passed, 0 failed, 126 ignored; the
  compute sanitizer found 0 errors. It stopped at its lint limit, with 127 clippy warnings against a limit of 33. The commit just before
  co-analysis was first merged (`2f93d49b7`) gives 127 too, so the count did not rise with co-analysis. The limit and the count are a matter for
  the repository as a whole and are not settled here. The check of the ADR index, which the gate did not reach, was run by itself and passed.
- **`scripts/co-analysis-acceptance.sh`: 146 of 148 in each of two runs.** The same two failed both times: "when the page is back, so are the
  question and its verdicts", and, for a deleted page, "the list has all the others and no gap". Both have one cause, a fault in the server:
  it went for 30 s by a listing of the corpus made while a folder was locked (ADR-2280, Verification). That was reproduced here on fast
  storage, with the same two failures; it is inferred for the workstation, whose sync times were not reported.
  The script had a part in the second: it took the empty list for the one to compare with. Both are changed in `ea6608948` and `e9aebd783`.
  **The fix has NOT been run on the workstation.**
- **Not measured:** the time of a frame or of a layout step with and without a question shown.

Any real headset: **NOT RUN**. The owner decided that the sprint closes without it; it can be run later. Nothing in this record says that it passed.

**Order at entry, 31 December 2026 (point 7).** Everybody at a desk gets `roomJoined` before the first `roomParticipants`, with a question
open or without. This is a guarantee since `03de36ab7`; before, the two could change places when a round of the room fell between its answer to the join and the
moment the seat read it. That was a possible small tell for somebody who enters while a question is shown: the look for who may be told
gives the room's thread a little more work, which can move that moment. No difference was seen: with joins aimed at the rounds of a real
server, the order was wrong in 6 of 4,961 with a question and in 8 of 4,919 without, which is too few to rule out a small one. With the fix it was wrong in none of 9,962. On a clock that
stands still, it was wrong at the same 2 of 401 moments of entry in both cases. The test is
`a_desk_hears_that_it_is_in_before_it_hears_who_is` in `tests/desk_presence.rs`.

Read again at `408248731` on 31 December 2026, with the questions about the selected page built (point 9). **Tested with automated tests and simulated clients only: no
person and no real headset.** `tests/questions-about-page.json` has the words, which questions name which page, and walks through the list; both clients read it.
The desktop's tests are in `aboutPage.test.tsx`, the headset's in `candidates/tests.rs` and `test_hud_candidates.gd`, and
`scripts/co-analysis-acceptance.sh` has a part of its own, "questions about the selected page". The six rules it was built to, and what holds them:
1. *Nothing new is revealed.* Order: `stay in the order of the server, whatever else a wrong reply says of them`,
   `the_questions_about_a_page_are_those_of_the_shared_fixture`. Number: `are counted as far as the list was read, and reading on asks what it always asks`,
   `a_list_narrowed_to_a_page_says_how_far_it_was_read`. Blind until the verdict: `are opened, marked and judged as from the whole list, blind until the verdict`,
   `a_verdict_is_sent_and_reveals_the_same_from_a_narrowed_list`. Who may not list: `sees and causes the same whether or not the selected page has questions`,
   `who_may_not_list_questions_is_shown_and_sends_the_same_whatever_is_selected`, `test_without_the_feature_a_selected_page_changes_nothing`,
   `test_the_number_goes_with_the_feature`. In the acceptance run a Viewer gets the same bytes, from the routes and in the room, on a page with questions and on one without, and while an
   Editor narrows the list or not. Times were not measured: a client without the list does no work that goes by the questions, and the server has no new path.
2. *Nothing new leaves the client:* `send nothing by being chosen, counted or shown`, `nothing_is_sent_because_a_page_is_selected_or_the_list_narrowed`, and in the acceptance run
   the same requests in the same order with the whole list and the narrowed one.
3. *The room is told what it was told:* `nobody is told that the list is narrowed, and a question of it is shown as any other`,
   `what_is_open_stays_open_and_shown_to_the_room_whatever_the_list_has`, `test_one_of_them_is_opened_and_left_like_any_other`.
4. *Outside the graph:* the server, the bundles and the graph's data were not changed. A deleted page: `lose those of a page that is deleted, as the whole list does`,
   `the_questions_of_an_erased_page_leave_the_narrowed_list`.
5. *None is ordinary:* `are said to be none in so many words, and that is no fault`, `test_the_questions_about_the_selected_page_are_one_press_away`.
6. *Reach and legibility:* two labelled buttons in a named group at the desk, with the chosen one marked as pressed; in the headset
   `test_the_choice_of_questions_fits_the_page`, with the usual press of a ray.

Read again at `bbd6e22df` on 31 December 2026, after an independent review of point 9, which found that rules 2 and 3 above did not hold in the headset. Point 9 was changed with the code.
- *A selection alone.* A page that was selected while the next questions were on their way made the headset forget the press of "Next", so a request was not sent and a question
  stayed shown to the room. With the list not narrowed a selection now changes nothing but the button: `a_selection_alone_changes_no_request_and_no_word_to_the_room` tries every row of four
  acts from three beginnings, with selections before every act and before a single one.
- *Reading on.* "Next" in a narrowed list asked for the next 20 sooner than the whole list does, and then opened the first new question about the page. Now
  `nothing_is_sent_because_a_page_is_selected_or_the_list_narrowed` has a list in which the two ways differ, and `test_reading_on_is_a_press_of_its_own_and_opens_nothing` presses the button.
- *Who has lost the role:* `who_has_lost_the_role_keeps_no_list_no_number_and_no_choice`, `test_who_lost_the_role_keeps_no_list_and_no_number`. The review named a 403 for a question. The real server
  gives a 404 there, as the acceptance run now checks, so the headset asks for the list once more after one, as the desktop did already.
- *The desktop* did not change. Its test `send nothing by being chosen, counted or shown` counted before a request of another part of the panel had gone out, and failed in some runs.
- *The acceptance run* now compares what follows each press, so that a request that came sooner would be seen, also with a narrowed list shorter than what the server gives at a time. **It drives the
  desktop's own code only. What the headset sends is pinned by the Rust tests above, not by that script.**

Tested with automated tests and simulated clients only: no person and no real headset.

**On the owner's workstation, 1 January 2027, at `424ca4c36`** (made-up data, no headset on; as reported by the session that ran it). The fix
of the note of 31 December has now been run there.
- **`scripts/co-analysis-acceptance.sh`: 171 of 171 in each of two runs.** It had 148 checks at the commit run before and grew with pull request
  #255 (point 9). The two checks that failed on 31 December pass. The sync after the lock took 19.7 s and 20.2 s, under 30 s, so both runs
  exercise the fix.
- **Three of the candidate test programs** (`an_incomplete_listing_removes_nothing`, `candidate_erasure`, `candidate_routes`): 56 of 56 passed.
- **The cause is now confirmed by timing on the workstation, not inferred.** In an extra run of the version before the fix (`fbc163b54`), with
  the script changed only to ask every 2 s, the question came back 9 to 11 s after the sync answered, 29 to 31 s after the listing made while
  the folder was locked; 30 s is how long a listing was kept. With that wait all 148 checks passed.
- **Not run again:** the full GPU gate (on 31 December it stopped at its lint limit, 127 warnings against 33). **Still not run:** the time of a frame or of a layout step with and
  without a question shown, and any real headset.

**On the owner's workstation, 1 January 2027, at `4000f3fc6`** (an RTX 6000 Ada, made-up data, headset not worn; as reported by the session
that ran it; a development measurement, not a benchmark study: one machine, one session, three or four rounds of 30 s per condition, with
the workstation's other development services sharing the card). This adds to the note at `424ca4c36`: the time of a frame and of a layout
step has now been measured in this limited sense, and the scene has been run on a real headset, unworn and mostly in standby. Intervals are
rough 95 % intervals over rounds.
- **Layout step on the server** (the time the server already records, without readback). At 2,000 nodes the median was 1.091 ms without a
  question and 1.088 ms with one shown to the room; at 9,900 nodes 4.098 ms and 4.089 ms. The differences are within noise: the mean differences
  were +0.03 ms [-0.08, +0.14] and -0.13 ms [-0.43, +0.17]. The layout was still moving.
- **Desktop page** (headless Chromium on the card, not a headed browser on a monitor), camera still. At 2,000 nodes the median time of a
  frame was 1.410 ms without a question, 1.420 ms with a question and its mark, and 1.420 ms narrowed to the selected page; at 9,900 nodes
  1.695, 1.695 and 1.700 ms. The mean cost was about 1 % with a question and about 1 to 2 % narrowed, which also opens the page's own panel.
  With the camera still, the interval excludes zero only for the narrowed case: +0.015 ms [+0.005, +0.025] at 2,000 nodes and +0.047 ms
  [+0.036, +0.059] at 9,900. With a question and not narrowed they were +0.007 ms [-0.004, +0.019] and +0.029 ms [-0.016, +0.075]. In a slow
  orbit at 2,000 nodes both did: +0.011 ms [+0.003, +0.018] with a question and +0.018 ms [+0.006, +0.029] narrowed. So a small cost, about
  1 %, is probably real with a question too. No correction was made for the number of comparisons. Capped at 60 Hz the three were alike
  (2,000 nodes).
- **Real headset at 90 Hz** (SteamVR's own frame timing). The app's GPU time per frame had a median of 2.280 ms without a question, 2.325 ms
  with one and 2.284 ms narrowed, of 11.1 ms. The mean difference with a question was +0.003 ms [-0.022, +0.028], and narrowed +0.048 ms
  [-0.076, +0.173]. There were 90 frames a second in every block and none was reprojected. The mark adds one draw call and about 320 triangles.
- **The headset lay still and, by SteamVR's log, was mostly in standby. It was NOT worn.** The scene was made-up content filled in directly,
  with no server connection. No head movement, controllers or comfort was judged.
- **Missed client frames** (over 16.7 ms) were 0.9 % without a question, 1.7 % with one and 0.3 % narrowed with one open. With a question it
  was higher than without in all three rounds, but narrowed, also with a question open, had the fewest, and blocks of one condition differed
  widely. So this is not evidence that a question causes them, and three rounds cannot rule out a small effect. SteamVR did not count them
  as reprojected, and that disagreement is unexplained.
- **Still not done:** a headset being worn and moved and connected to a server; the desktop page in a headed browser on a monitor; a settled
  layout; any judgement by a person.

**Worn twice by the owner, informally, 1 and 2 January 2027.** This adds to the frame timing above, which was taken with the headset unworn and stays as it is.
- **1 January:** one try in a worn headset, on made-up pages and questions from a throwaway server. The owner reported that it worked as designed.
- **2 January:** the owner judged some questions made from the real corpus in a headset, connected to a development server (ADR-2275, "Owner's trial on the real
  corpus"). The results are not recorded here.
- **No measurement from either is reported here**, and the structured headset checklist was not followed. So neither confirms reading comfort, the mark in stereo or
  the presses. The shared room has still not been used by two people.
