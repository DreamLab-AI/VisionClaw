# Changelog

All notable changes to VisionClaw will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### 2027-01-02: people in the room, small fixes to the desktop helmet

- **The name no longer touches the helmet,** and the helmet is drawn at 32 px with thicker bands, so the number of bands can be read on a plain
  screen. A comment in the headset's shader about the zip is corrected. From the review of #246; ADR-2260 and ADR-2239 are read again.

### 2027-01-02: co-analysis, the owner's informal trial took place

- **The owner has tried questions about the real corpus himself,** in a headset, on a development server with `CO_ANALYSIS_EXPERIMENT=1` and
  `CO_ANALYSIS_OWNER_TRIAL=1`, never in production. 60 missing-link questions were loaded, the 20 highest-scoring unlinked public pairs of each of three
  simple methods, by rules written before loading. He judged some of them, blind to method and score until each first verdict. The day before he had
  tried the feature once in a worn headset on made-up data, and reported that it worked as designed; nothing was measured.
- **The results are not recorded** here or in the decision records; they are left for later work.
- **Still not a review by people, not a study, and it promotes nothing:** one rater, who is the owner, on his own notes. No method has passed its test, and
  ADR-2275, ADR-2279, ADR-2280 and ADR-2282 stay proposed. The shared room has not been used by two people, the structured headset checklist has not been
  followed, and the erasure of a real question was not exercised.
- **Records only, no code:** the same change corrects what these records say was run, and small points in ADR-2239 and ADR-2268.

### 2027-01-01: co-analysis, a switch for the owner's trial on the real corpus

- **`CO_ANALYSIS_OWNER_TRIAL=1` lets an administrator load questions about the real corpus,** for an informal trial by its owner on his own
  pages. It works only beside `CO_ANALYSIS_EXPERIMENT=1`, is off by default and never on in production: a production server ignores both and logs
  it. Without it nothing changes, and only made-up test data can be loaded.
- **Every other rule holds for real questions too:** public pages only, checked at every read; blind until one's own first verdict; erased by the
  sync when a page is withdrawn. Everybody with a stored role of Editor or above on that server can read them, and both clients show them
  without the label of made-up data and with "Experiment. No method has passed its test yet."
- The switch governs loading only: questions loaded with it stay readable without it, until they are erased or the experiment is off.
- **Not a blind review, not a study, and it promotes nothing.** Verdicts given in it are the owner's notes and no evidence that a method finds
  links worth having (ADR-2275, proposed). No question from the real corpus has been loaded or shown yet.

### 2027-01-01: co-analysis, the test of fused lists again on a public corpus

- **The result: undecided.** The test of fused lists was run once more on a corpus that anyone can rebuild, 11,823 English Wikipedia articles with 91,968
  linked pairs. As on the private corpus, the list fused from shared neighbours and keyword search ranked balanced pairs better than
  its better part (0.746 against 0.717) and found fewer hidden links in 20 rounds of 1,000 places (447 against 494, of 16,286). But here the loss is not clear of
  chance: 0.91 times the better part, 95% interval 0.77 to 1.07, where the private corpus gave 0.75 (0.65 to 0.86). The label is
  "no gain shown". So the clear loss was not reproduced, and a smaller one is not ruled out.
- **Without a label:** in the first 100 places the fused list found more than shared neighbours (82 against 44), the other way round from the private corpus,
  where the difference was not clear (109 against 133); and the list fused
  with text similarity had both the best ranking (0.753) and the most finds at 1,000 (554).
- **Anyone can rerun it:** rules, selection rule, revision ids, scripts and every hidden link with the lists that found it are in
  `crates/coanalysis/results/coanalysis-fusion-public-1/` (`crates/coanalysis/PROTOCOL-FUSION-PUBLIC.md`). The article text is not in the
  repository. The kit's code and its digest are unchanged; the steps are run by an example, `fusion_public`.
- **Limits:** a development test, not a preregistered study. Every hidden link lost text here, so the split by lost text says nothing on this corpus.

### 2027-01-01: co-analysis, frame and layout-step time with a question shown

- **Showing a question made no clear difference to the layout step or to the app's GPU time in a headset, and a small one, about 1 % on the
  mean, to the desktop frame** on the owner's workstation at `4000f3fc6` (a development measurement, not a benchmark study; figures as
  reported by the session that ran it). Median without and with a question: layout step on the server 1.091 and 1.088 ms at 2,000 nodes,
  4.098 and 4.089 ms at 9,900; desktop frame 1.410 and 1.420 ms at 2,000 nodes, 1.695 and 1.695 ms at 9,900; GPU time of the app in a real
  headset at 90 Hz 2.280 and 2.325 ms of 11.1. On the desktop the mean cost was about 1 % with a question and about 1 to 2 % narrowed to the
  selected page. With the camera still, the interval excludes zero only for the narrowed case; in a slow orbit at 2,000 nodes it does for
  both (+0.011 ms [+0.003, +0.018] with a question, +0.018 ms [+0.006, +0.029] narrowed). No correction was made for the number of
  comparisons.
- **Limits:** the headset was not worn (it lay still, mostly in standby), its scene was made-up content with no server connection, and the
  desktop page ran in headless Chromium, not a headed browser on a monitor. More client frames were missed with a question open (1.7 %
  against 0.9 %), higher in all three rounds, but fewest when narrowed, also with a question open (0.3 %). This is not evidence that a
  question causes them, and a small effect is not ruled out; SteamVR did not count them as reprojected, and that disagreement is unexplained
  (ADR-2275, ADR-2282, Verification).

### 2027-01-01: co-analysis, a development test of fused lists

- **The result: no. The fused list was worse than shared neighbours alone.** In 20 rounds of 1,000 places the list fused from shared
  neighbours and keyword search found 654 of 18,040 hidden links; shared neighbours found 870 and keyword search 222. That is 0.75 times
  the better part (95% interval 0.65 to 0.86). The claim does not hold and nothing is changed: shared neighbours stay the simple method
  to beat. Over all matched pairs the fused ranking is still the better one (0.869 against 0.807), but not at the top of a list, which is
  what people read. It was the same corpus as in the recovery test, with links that test had not scored.
  This holds under this test's way of hiding, which also takes out the text that names the other page: on the 7,334 links that lost no text the two lists were level (129 against 123), and why the loss sits among the others was not tested.
  (`crates/coanalysis/results/coanalysis-fusion-1/fusion-report.md`).
- **A development test: does one list of 1,000 pairs fused from shared neighbours and keyword search find at least a fifth more hidden
  links than the better of the two?** (`crates/coanalysis/PROTOCOL-FUSION.md`, `coanalysis fusion`). Rules written before the run; not a
  preregistered study. Recorded links are hidden in rounds, lists are made without them, and the hidden links that each list finds
  are counted. It is recovery, not discovery: no person judges anything, and nothing is promoted by it.
- **The claim rests on the estimated gain**, by decision of the owner: better than both parts beyond chance (one-sided 97.5%), and by a fifth as estimated.
  When the true gain is a little below a fifth it can hold by chance; the rules say how often.
- **The fused list is also held against itself with the keyword scores exchanged among like pairs**, because keyword search falls as
  pages have more links, and that alone can look like a gain. A gain that does not beat that is marked and does not count.
- **Nothing is decided about lists of 100 pairs**: the corpus is too small for that.
- **The kit's code digest changes again.** A table of synthetic tests made by earlier code no longer matches, so another screen
  would need its own. What the screen and the recovery test compute is unchanged; the log and the scores of a bundle are now
  shared with the new test.

### 2027-01-01: co-analysis, the fix confirmed on the workstation

- **The fix for questions that stayed hidden has now been run on the owner's workstation**, at `424ca4c36`, with made-up data and no headset on (figures as reported from there, not rerun for this entry).
  `scripts/co-analysis-acceptance.sh` passed 171 of 171 checks in each of two runs (it had 148 at the commit run before, and grew with #255). The
  sync after the lock took 19.7 s and 20.2 s, under 30 s, so both runs exercise the fix. The two checks that failed on 31 December pass, and three
  candidate test programs passed 56 of 56.
- **The cause is now confirmed by timing there, not inferred.** In an extra run of the version before the fix, asking every 2 s, the question came
  back 9 to 11 s after the sync answered, 29 to 31 s after the listing made while the folder was locked; 30 s is how long a listing was kept.
  With that wait all 148 checks passed.
- **Not run again:** the full GPU gate (on 31 December it stopped at its lint limit, 127 warnings against 33). **Still not run:** the time of a frame or of a layout step with and
  without a question shown, and any real headset.

### 2026-12-31: co-analysis, a question is back soon after its page is

- **A question no longer stays hidden for up to 30 s after a locked folder is open again.** While a folder of the vault cannot be read, the
  server cannot list the corpus whole. It kept such a listing for 30 s like any other, so a question whose page was back answered 404, and the
  list was empty, also after a sync had seen everything. A request now goes by such a
  listing for 1 s, or for ten times as long as it took to make if that is longer. **The limit is still 30 s**: one that took 3 s or more, as may
  happen with a corpus on GitHub, can hide a question for that long. A complete listing is kept as before, and an incomplete one still
  removes nothing: an independent review found no way in which it could. ADR-2280 has the details.
- **Found on the owner's workstation**, where `scripts/co-analysis-acceptance.sh` passed 146 of 148 checks in each of two runs at `fbc163b54`. The
  cause of the two that failed was reproduced here on fast storage; it is inferred for the workstation, whose sync times were not reported.
  Here the script had passed only because a sync took nearly 30 s. The fix has not been run on the workstation yet.
- **The acceptance script** now waits until the list has the question that a part is about before it compares the list with a later one, and
  says how long it waited if that was more than a second.
- **The GPU gate ran there too, and exited 1**: 4,732 tests passed, 0 failed, 126 ignored and 0 sanitizer errors, but 127 lint warnings against a
  limit of 33, as many as before co-analysis was merged. ADR-2275 and ADR-2282 have all results. No real headset was used, and the time of a frame
  with and without a question was not measured.

### 2026-12-31: co-analysis, the questions about the selected page

- **With a page selected in the graph, the list of questions can be narrowed to those that name it,** at the desk and in the headset
  (Find > Questions): "About this page", with their number, beside "All questions". The order is that of the list, and a question opens, is
  marked, judged and shown to a room as before (ADR-2282, point 9, proposed).
- **Selecting a page, counting its questions and narrowing the list send nothing for this,** to the server or a room: each client picks them out of the list it has
  read already. Opening a question and reading on send what they always sent. So the server still sees which questions a person opens, and could notice
  that they share a page. Somebody who may not list questions sees no button and no number. The number says "so far" until the list is read to its end.
- **In the headset, "Next" ends at the last question about the page.** "More questions" asks for the next 20, as at the desk, and opens nothing by itself.
- **A headset whose wearer loses the role** no longer keeps the list it had read: when a question is not found, it asks for the list once more.
- Part of the experiment behind `CO_ANALYSIS_EXPERIMENT`, which is off by default. **Automated tests and simulated clients only: no person
  and no real headset.**

### 2026-12-31: A server that stops gives its data directory back at once

- **The next start is no longer refused because of a program the last server was just starting.** The server, `vault apply` and the
  commands that correct stored data each hold a lock while they work, and gave it back by closing the lock file. A program that was
  being started at that moment, such as `git`, kept a copy of the open file for an instant, and the lock with it. The lock is now
  given back itself. A process that is killed cannot do that, so its lock can still last for that instant.

### 2026-12-31: co-analysis, every automated test run and recorded

**Simulated clients and automated tests only; no GPU gate, no real headset, no production image.** Run on main `3e542e2fb` on a
machine with no GPU (the server built with its default features against a CUDA toolkit, with no card visible). The headset client
ran in Godot 4.8-beta2 with software GL, and the browser part in headless Chromium.

| Run | Exit | Passed | Failed | Ignored or skipped |
|---|---|---|---|---|
| `cargo test --locked -p visionclaw-candidate` | 0 | 56 | 0 | 0 |
| The same with `-p visionclaw-xr-presence -p visionclaw-domain -p visionclaw-backup` | 0 | 628 | 0 | 23 (a) |
| `-p visionclaw-integration-tests`, `backup_posture`, `layer_direction`, `prod_ingress`, `dev_build_inputs` | 0 | 67 | 0 | 0 |
| `-p vault --test candidate_draft` | 0 | 1 | 0 | 0 |
| `-p visionclaw-server`, the six integration targets for co-analysis, presence and erasure | 0 | 79 | 0 | 0 |
| `-p visionclaw-server --lib`, filtered `candidate co_analysis room_roster log_path uri::` (2735 left out) | 0 | 97 | 0 | 0 |
| `-p visionclaw-server --bin generate_types`, filtered `candidate` (5 left out) | 0 | 3 | 0 | 0 |
| Desktop Vitest, `features/co-analysis`, `roomStore.test.ts`, `cornerMarks.test.ts` | 0 | 92 | 0 | 8 (b) |
| Desktop `npm run test`, the whole suite | 0 | 3343 | 0 | 8 (b) |
| `cargo test --locked -p visionclaw-xr-gdext` in `xr-client/rust` | 0 | 927 | 0 | 3 (c) |
| Godot GUT suite, all 93 scripts (`gut_guard.sh` passed) | 0 | 1403 | 0 | 0 |
| `xr-client/tests/tools/test_export.sh` | 0 | 10 | 0 | 0 |
| `crates/coanalysis`, `cargo test --release` | 0 | 273 | 0 | 11 (d) |
| `scripts/co-analysis-acceptance.sh`, first run | 1 | 147 | 1 | 0 |
| The same, second and third runs, nothing changed | 0 | 148 each | 0 | 0 |

(a) Committed-file generators, timing measurements, tests that need a corpus on disk, and documentation examples marked `ignore`;
none is a co-analysis test. (b) `live.test.ts` needs a running server; the acceptance script runs it. (c) They need captured
frames or a splat file, or are a timing probe. (d) Two ask outside services; the others need a private corpus snapshot or take
minutes of processor time.

**The one failure was in the server, and is fixed.** "and gets the same bytes with the question as without it" failed in the first run
because one visit to the room got `roomParticipants` before `roomJoined`. The room answers a join and sends its lists in rounds of 200 ms.
If a round fell between its answer and the moment the seat read that answer, the seat passed the list on first. Now the seat
(`desk_seat.rs`, `enter`) takes nothing else until it has read the answer, as a headset's session already did, so `roomJoined` always comes
first. No message changed. The room does no more work than before, and neither it nor the socket waits. In the check the question is shown only
after everybody has entered, so it did not cause that failure; whether the order could have told of a question is in ADR-2282, point 7. A new
test in `tests/desk_presence.rs` lets a desk in at each of 401 moments, with and without a question: before the fix the order was wrong at the
two that meet a round. If this check fails again, it prints both lists whole.

Added afterwards: a test that `same-as` with `contrasts-with` is reported as a conflict (seen to fail with the rule disabled).
With it `crates/coanalysis` ran 274 passed, 0 failed, 11 ignored. It changes the kit's code digest, so a new screen needs its
own table.

### 2026-12-30: `vault` and the server's log no longer show the full addresses of the relay and the forum

- **`vault`: help, errors, success messages and the log name the setting instead** (`--relay` or `VAULT_RELAY_URL`, `--forum-api` or
  `FORUM_API_URL`), because an address can carry a password or a key. The reason stays, and an address in the words of a relay is
  taken out of them.
- **New proposals do not hold the forum's address either.** One made with `--whole-page` and `--forum-api` is signed and published
  with the result of the check against the forum, and when the forum's answer could not be used, the reason repeated the address.
  It names the setting now. Words that the forum itself sends can still stand in it.
  **Proposals already published are not changed.** If your forum address held a password or a key, look at your proposals since
  26 December 2026 whose page check says `INVALID`. If it stands there, change that password or key.
- **The server's log shows the scheme, host and port of `FORUM_RELAY_URL` and `FORUM_API_URL` and no more**, also where a library's
  error repeats the address. The canary tap logs `CANARY_TAP_RELAY_URL` in the same way. An address that cannot be read is not
  shown. Logs already written are not changed.
- **The reasons of cases and the state of the forum check show no more than that either.** When the forum cannot confirm a case, the
  reason that the server and `vault apply` keep in their databases names the scheme, host and port of the forum or its relay. So do
  `GET /api/broker/cases/lifecycle`, also under `forum_confirmation`, `GET /api/broker/cases/{id}/history` and the answers about a
  paired signer. A redirect is named by the origin it leads to. When a case is tried again, and what its state is, did not change.
  When the words of the forum or its relay repeat the path, user, password or key of their own address, they are left out. The status
  stays, and so does the relay's prefix, such as `blocked:`. The forum's answer to a receipt, which `vault apply` prints, is cut in
  the same way. **Not recognised** in such words: a user name or path of fewer than 8 characters, a password or key of fewer than 4,
  one part of a longer path, and what is written in another way, such as in another letter case, with HTML or `\u` escapes, or
  escaped more than once.
  **Reasons already stored are not changed**, and neither are backups of them: they can hold the full address. The two routes show
  them without it, by the same rules, and `vault apply` quotes them so. Where words are left out of a stored reason, what stands
  before them stays. If a path, user name, password or key in those addresses is an ordinary word, such as `decision`, harmless text
  with that word is left out too; the stored reason still has it. **Only the addresses in `FORUM_RELAY_URL` and `FORUM_API_URL` now
  are recognised**, and any address with an `@`. One that you have changed since is still shown to Power users. If your forum or
  relay address held a password or a key, change it.
- **The field `relay` is gone from the output of `vault --json propose` and `vault --json panel publish`.** Nothing in this
  repository reads it. A script of yours that does must take the relay from the setting it gave.

### 2026-12-30: `vault build --with-rvdb` looks for the embedder on this machine

- **The default endpoint is now `http://localhost:9997/v1/embeddings`.** It was an address on a private network. If you relied on it,
  name your embedder with `--embed-endpoint` or `VAULT_EMBED_ENDPOINT`. Both work as before, and the error names them if the
  request fails. That error and `vault build --help` no longer repeat the address, which can carry a password or a key.
- The development nginx no longer serves `/browser/` and `/browser-test`, which led to a file browser that is not part of this
  repository. `scripts/benchmark_stt_streaming.py` now defaults to `http://localhost:8080`.

### 2026-12-30: the backup tool names unfinished folders

- **`visionclaw-backup backup` names each `.<stamp>.partial` folder in the destination** in a `WARNING` line, in the same list as the
  runs it passes over: "unfinished: left by a run that was stopped, or still being written". It neither removes nor counts them, and
  the exit status stays the same. Look at such a folder first, and delete it only when no backup is running: it can hold a copy
  of every store.

### 2026-12-30: the launcher finds the Stratum extensions where you keep them

- **`STRATUM_EXTENSIONS_DIR` names the checkout of the Stratum extensions** for `scripts/launch.sh`: local decisions and speech, the
  sidecars Blender, QGIS and ComfyUI, and `workspace-stage` and `workspace-build`. Without it the launcher uses `stratum/` in this
  repository, as before. See [the launcher reference](docs/reference/cli.md).

### 2026-12-30: the backup tool no longer waits for a pipe

- **`visionclaw-backup` could hang for ever on a named pipe in the place of one of its files.** With a pipe as `manifest.json` in an
  old run, `backup` published the new run and then neither ended nor printed anything, since the version that names the runs
  it passes over. `verify` and `restore` hung on a pipe among the files of a run, and `backup` and the server's checkpoint task on
  one as a checkpoint's `checkpoint.json`.
- Only regular files, and links to them, are read there now. `backup` names a run whose manifest is something else, or is larger
  than 16 MiB, and neither counts nor removes it. `verify` and `restore` refuse such a run and give the reason. A checkpoint with
  such a `checkpoint.json` is passed over, like one whose `checkpoint.json` cannot be read.
- A pipe or folder named `manifest.json` in the destination itself now makes `verify --run <destination>` stop with the reason. It
  was passed over before.

### 2026-12-30: `scripts/backup-sqlite.sh` removes only its own runs

- **The rotation counts and removes only folders with the script's own `MANIFEST.txt`.** Before, it removed the oldest folders whose
  names begin with `20`, whatever they held. The others are named in the log and stay, among them unfinished folders of earlier
  failed runs. Look at each, and delete only what you know to be of no use: it can be a run of `visionclaw-backup`.
- **`KEEP` must be a whole number from 1 to 999999999, without a leading zero;** anything else ends the run before it writes.
  `KEEP=0` removed every run, also the one just made.
- A run dated later than the new one, after a wrong clock, does not count and is not removed. Before, such runs pushed out the new
  one.
- A run that fails removes the folder it made. A second run in the same second stops, and no longer writes into the first one's
  folder. The rotation now also works where `BACKUP_ROOT` is a link. The script needs bash 4.4 or later.

### 2026-12-30: the backup tool tells of a damaged optional database and of a sharp drop

- **`visionclaw-backup backup` exits with 10 if an optional database (`liveness`, `candidates`) is there and cannot be copied.** It
  was 0. The run is published and old runs are removed as before; the last line names the database and the run. **A systemd unit
  that passed is now marked failed** until the database is put right, or `SuccessExitStatus=10` is set.
- **A warning if a run holds fewer than half of the statements of the run before it,** with both numbers. The exit status does not
  change. Runs of fewer than 1,000 statements are not compared with.
- If old runs cannot be removed, the output of the new run and its warnings are printed before the error.

### 2026-12-30: the backup tool names the runs it passes over

- `visionclaw-backup backup` prints a warning for each folder of a run that it neither counts nor removes, with the reason: no
  manifest, one that cannot be read, a missing or cut-off file, or a date later than the new run. The exit status does not change.
  Look at each before you delete it: it can be a good backup, made at the same time or by `scripts/backup-sqlite.sh`.
- **Never give `visionclaw-backup` and `scripts/backup-sqlite.sh` the same destination.** The script's rotation deletes the oldest
  folders whose names begin with `20`, whatever they hold, and so the runs of the tool. Both guides now say so.
- A run whose manifest names a file outside its own folder no longer counts as one to keep, and is not removed.

### 2026-12-29: the backup tool refuses an empty store and mixed sources

- **An Oxigraph store or checkpoint without statements is refused** by `visionclaw-backup backup`: exit 1, nothing published, no
  old run removed. `--allow-empty` takes one that is meant to be empty. Before, such a run passed, and enough of them removed every
  good one.
- **`--keep` counts only runs that hold statements.** A run whose manifest cannot be read is no longer removed.
  Runs dated later than the new one, after a wrong clock, and runs with a missing or cut-off file neither count nor are removed;
  before, enough of them removed good runs, and later-dated ones even the run just made.
- **`--data-dir` beside an Oxigraph source that only a variable names is refused.** Jobs that set their sources by variable, such as
  the example systemd unit, work as before.
- The output and the manifest say where each part was read from, and every command prints the number of statements. The manifest
  format stays 1, and older versions of the tool read the new runs.

### 2026-12-29: co-analysis, an experiment that is off by default

- **What it adds:** questions about what the graph may be missing, for people with a stored role of Editor or above. An offline
  command (`crates/coanalysis`) makes them from public pages, an administrator loads them, and they are kept outside the graph.
  Each person gives a first verdict before they see how a question was found or what others said. The desktop has a **Questions**
  panel, the headset a page **Find > Questions**, and both mark the pages of the open question. A verdict changes nothing in the
  graph; `vault propose` and a signed decision stay the only way in (ADR-2275, ADR-2279 to ADR-2282, all proposed).
- **Five kinds of question:** missing links and open chains come from a simple method; conflicting evidence, missing steps and
  unexpected recorded links from an exact rule each. A conflict is two recorded links that cannot both hold, such as a parent that
  is also marked as contrasting; disagreement in the words of two pages is not looked for. A missing step always proposes a page.
  The rules have been tried on made-up vaults only (ADR-2275).
- **Off by default, never on in production.** Only `CO_ANALYSIS_EXPERIMENT=1` (or `true`) switches it on, and a production server
  ignores that and logs it. While it is off there are no routes and nothing to see in either client. Only made-up test data can be loaded.
- **What erasure deletes:** when a page is made private, withdrawn or deleted, the next sync deletes every question that names it,
  with its verdicts, passages and proposal reference. A person can erase their own verdicts, also after losing the role, and an
  administrator can do it for them; a note that a verdict was removed stays and names nobody. Requests about questions are kept out
  of the server's and the development proxy's logs. Backups keep old rows until they are rotated out.
- **What a paired headset may do:** read questions, and give and revise verdicts as its person. Erasing verdicts and loading runs
  need the person's own key.
- **Backup:** `candidates.sqlite3` is copied where it exists. If you switch the experiment on, add it to `REQUIRED_DBS`.
- **Result of the registered run `coanalysis-1`:** three simple methods (shared neighbours, keyword search, text similarity) found
  recorded links again that had been hidden from them, which is recovery and not discovery.
- **In a shared room:** whoever has a question open can show that to the room, and take it back. Only the question's identifier goes
  out, and only to Editors who may see it; everybody else gets the same messages as if none were open, and a question does not hold up
  anybody's poses. A person can begin to show one every two seconds, and a room can make a client fetch at most 20 a minute, so
  nobody can use up the requests of others. Verdicts never go to the room.
  Who is told is decided at the end of a look, so nobody is told of a question that was replaced meanwhile. The log does not tell that
  a question is shown, also with a corpus on GitHub. If the corpus cannot be listed, the server logs a warning, and a room tries again
  after 30 seconds and not every second.
  A verdict from either client says that it was given in a room, and the server checks that its author is there.
- **The mark can be found in a dense graph:** larger rings with a dark rim, a "?" on a dark disc, all drawn over the labels, and at the desk
  everything else is darkened while your question is open, unless you switch off "Dim the rest of the graph". At the desk the mark costs
  one draw and nothing per frame; the headset also does one small pass per physics step while a question is marked.
- **Loading a run** replaces only what a run of the same method name found. `coanalysis bundle` prints that name and says that
  candidates under another one stay.
- **Rules and kit of a screen by language models:** `crates/coanalysis/PROTOCOL-MODEL-SCREEN.md` fixes how two models judge the first
  missing links of each simple method against random pairs, and `coanalysis screen` with `model-caller` lists, asks, collects and
  scores. It gives a direction only and is not the blind review. It ran once on the corpus, on 30 December 2026 (`crates/coanalysis/results/coanalysis-model-screen-1/model-screen-report.md`). No person judged anything, and nothing is promoted by it.
- **Kit of that screen, changed since its run:** the folder in which the model program runs and the folder of the calls must belong to the
  user alone, and a row of the repeats table with a held-back number of pairs no longer prints yes counts that narrow it. The finished
  screen, its report and its table of synthetic tests stay as they are; a new screen would need a table of its own, made with the new code.
- **Rules of the blind review by people:** `crates/coanalysis/PROTOCOL-BLIND-REVIEW.md` is a draft and not registered. Nothing may be
  prepared under it.
- **Not done:** blind review by people, and any measurement or trial in a headset.
- **Owner decisions of 31 December 2026:** the four symmetric relations and the `same-as` with `contrasts-with` conflict are confirmed as built; ADR-2279 to ADR-2282 stay proposed until people have reviewed candidates; the GPU gate on the owner's workstation and any real headset are NOT RUN.

### 2026-12-28: after the closing sprint

- **A settled layout rests:** the server stops calculating a layout that has settled and starts again when somebody takes a
  node, or the graph or a force changes. "Rest when settled" in the desktop's and the headset's Layout page turns it off for
  everyone. New installations have it on; a server with stored settings keeps what it has until you turn it on (ADR-2169).
- **Headset frame rate:** the box that puts the layers of a graph in order is taken from the drawing pass instead of looking up
  every node again in each frame. With 14,600 nodes the look-up had cost about a quarter of the frame rate.
- **Quieter server log:** five messages that repeat for as long as the layout runs are now at `debug`. One of them, the check of
  a kernel launch, was nine lines in ten.

### 2026-12-28: closing sprint

**Before you upgrade**

- Production: a declared security profile now needs `APP_ENV=production`, and `launch.sh up prod` refuses to start without a
  known `VISIONCLAW_SECURITY_PROFILE`. `env.production.template` carries both; fill in the owner's public key (ADR-2038).
- Compose and the templates name no agent host or decision service any more. If you use one, set `MCP_HOST`,
  `MANAGEMENT_API_HOST` (and `MANAGEMENT_API_PORT` if it is not 9090) or `AGENTBOX_SYSTEM_ONE_ENDPOINT` yourself. Unset or
  empty means there is none. The server does not read `MANAGEMENT_API_URL` or `BOTS_ORCHESTRATOR_URL`.
- `ontomark apply` must be 0.17.3 or later: older versions refuse a proposal without an expiry. Update `vault` and the server together.
- A GPU build needs `nvcc`. There is no fallback to old kernels.

**People and the graph**

- The first person to take a node keeps it until they let go, and a second person is told so (ADR-2169).
- Trees of classes settle wider.
- Motion follows one rule on the desktop and in the headset. No stored value changed.
- Colours can be put back to "not set". A phone signer can be linked by QR code. Painting of the fog is spread over time.
- Removed from the desktop: the ontology proposal list, Show Gate Chips and the Pocket TTS controls (ADR-2238 says how to get each back).

**Headset**

- Taking the headset off lets go of everything it held. A second press that comes too early says so.
- Without a readable key nothing is signed, and the headset says what to do. The development sign-in is gone.
- A graph is drawn in order as a whole, so two graphs no longer show through one another, and a scanned scene does not stay dark.
- Agents can be picked across a large room. Finished agents take the colour of their status, idle ones are slate, and one of the
  colours for people moved slightly to stay apart from them.

**Proposals and approvals**

- For now, new proposals carry no expiry and no approval case closes for its age. A proposal already sent with one keeps it.
  Unanswered cases keep their place, so a full queue proposes nothing new.
- An approved draft is not written over a page that is already on the base branch; the case ends with that reason.
- An approval is kept and tried again when the corpus repository cannot be reached or refuses for a passing reason. It was marked
  failed before.
- Voice commands are only for people who may edit the graph.
- The review card shows scores below the buttons, and none that the server did not give.
- `POST` to the retired proposal route answers 410; use `vault propose`.

**Server**

- `/ws/mcp-relay` and the multi-MCP routes are withdrawn and answer 410. `RUV_SWARM_*`, `DAA_*`, `ORCHESTRATOR_WS_URL` and
  `MCP_RELAY_FALLBACK_TO_MOCK` are ignored.
- Typed decisions run only against a backend declared local. `VISIONCLAW_JEV_ALLOW_CLOUD` is ignored (ADR-2148).
- Pod writes answer 409 for a conflict, 400 for a bad name, 403 for a reserved one and 500 only for a fault of the store.
- Saved API keys are checked for size and characters, and a refused request that holds a secret is not quoted.
- Expired shares are removed every hour, and a deleted share stops being served at once.
- Physics settings are written one at a time, and saving the rendering settings no longer undoes a physics change made at the same moment. A refused change is rolled back, and the answer says so if it could not be.
- `/api/constraints/apply` and `/remove` answer 410: they never changed anything.
- DBSCAN refuses a neighbour list larger than its bound.

**Ontology**

- `vault validate` warns of old Logseq markers and missing required keys. `/read` and `/validate` say how far their answer reaches.
- Callers who are not signed in are not told the generation of the ontology.
- Parents that everybody may see come first, inferred links settle instead of piling up, and the sync log names no pages.
- `ontology-publish` and the local release script build with ontomark. CI re-checks a proof certificate with an independent checker.

**Operations**

- Backups refuse to finish without every required database, the secrets backup copes with a slash in a branch name, and a restore
  compares the provenance graph. A bring-up guide for a clean machine is in `docs/how-to/operations/clean-machine-bring-up.md`;
  its steps have not been tried.

### 2026-12-28 — Retrying an approved elevation

- When the consistency check blocks an approved elevation, the case shows
  `failed`. The original human approval and the gate's refusal remain separate.
  Resolve the conflict before retrying. If the approval still stands, an
  operator can use `POST /api/broker/cases/{id}/retry`. A successful retry
  request returns the case to `approved`. The next application checks the
  gate again before opening a pull request.
- The 8 MiB response budget for `POST /api/ontology/query` now includes the
  JSON wrapper and row separators. Check `truncated` before treating a result
  as complete and use smaller pages when it is true.

### 2026-12-26: the case view and the log do not tell the names of hidden pages

- The lifecycle view gives one general reason for a request that is not sent again, not that its class "is not known to be for
  everybody" (ADR-2233).
- In the log an elevation case is `vc-elev-#` or `vc-decelev-#` and a reference, not the name of its class. The reference changes at every start, so
  look a case up by its id in the lifecycle view, not in an older log. The words of a decision's reasoning are no longer logged.

### 2026-12-26: spoken tasks for agents, and only with a signed confirmation

- A spoken task for an agent is shown on a card in the headset first. It goes only when the wearer sends it, and their key signs
  what the card showed. The server compares the signature with its own proposal and takes it once.
- No recording, `voice_command` or other spoken words give an agent work without that confirmation. They used to, at once.
- Agents' results wait under Agents in the headset and are approved there by two presses, never by voice.
- Without encryption no task is taken, from either end; hold-to-talk for moving stays as it was.
- The three older voice modules (`voice_intent_client`, `voice_clarification`, `jev_voice`) are deleted. ADR-2238 says how to get
  each back. Their variables, `VISIONCLAW_JEV_VOICE_INTENT` among them, are ignored.
- Whole relay and WebSocket messages stay out of the log at debug and trace, unless `RUST_LOG` names the library.

### 2026-12-26: repulsion by domain is four stored settings

- `repulsionSameDomain` (0.1), `repulsionCrossDomain` (3), `repulsionOneWithoutDomain` (0.72) and `repulsionBothWithoutDomain` (1.44),
  under Layout > Forces > Advanced, replace numbers that were fixed in the code. The defaults are those numbers, so a stored layout
  keeps its shape (ADR-2272).

### 2026-12-26: elevations name only what everybody may see

- A concept is proposed for the public corpus only if a public page refers to it. Its references, their number and its domain come
  from public pages alone. A waiting case is judged again before it is sent and before it is applied.
- What was signed is applied exactly, or not at all. A draft that can no longer be published ends its case, and a new case names
  the old one.

### 2026-12-26: the headset's second press, teleport and refusals

- A second press counts only once its question has been on the picture for a while. A frozen picture no longer lets one through.
- A teleport reaches across the room and stays in it.
- A refused write says whether a key, a signature or a role is missing.

### 2026-12-26: the name of a page nobody may see

- Whether an address is shown is decided by the link on record for it. Without a record, a hidden name counts at the beginning
  of a slug and behind a folder's path, not behind any words.

### 2026-12-26: constraint settings no longer claim to reach the layout

- Saving `/api/settings/constraints` sent the values to an actor that always refused them, and the log said they had been
  passed on. The values are kept and read back as before; nothing uses them, and nothing claims to.
- That actor (`ConstraintActor`) is gone. No other message reached it. `ForceComputeActor` is now the only one that writes
  constraints to the card; the other routes for constraints are unchanged.
- The physics part of the GPU counts the actors that exist. It said five, and ran three.

### 2026-12-26: elevations ask for a reason

- Every request to elevate a concept or a decision into the public corpus now declares the highest risk tier, in the signed request
  and on its case. Whoever decides must write down why, here and at the forum. Cases opened before this declare none, as before.
- The page drafted for a concept names the server's own key as the one answerable, and the program as the means. It named the program only,
  which the corpus's check refuses.

### 2026-12-26: the estate's own libraries are current

- `nostr-bbs-core` 1.0.0-beta.23 to beta.27, `solid-pod-rs` 0.5.0-alpha.26 to alpha.30.
- A signed event whose key or signature is written in upper-case letters is refused, as the protocol says. It used to verify,
  so a decision or proposal stored like that no longer does when it is read again.
- A relay for headset signing is refused at more addresses that only look public: private ones written inside an IPv6
  address (NAT64 and the translated form) and further reserved ranges.

### 2026-12-26: `vault apply` checks the whole page, and `vault verify` says when it cannot know

- `vault apply` makes the whole of `vault verify`'s check before it writes, back through every signed change, and writes over
  a page only when a commit holds it. A signed diff may not write or remove a review.
- A page put back to an earlier version does not keep that version's verdict. Where git's history is cut short, damaged or
  missing, `vault verify` answers `HISTORY NOT READ` (exit code 20) instead of `VERIFIED` or `NOT REVIEWED`, and
  `vault apply` writes nothing.
- `vault propose --whole-page` is for a page that cannot be verified. The proposal tells its signer what is wrong with the
  page, which signed corrections are missing and which lines nobody signed; `vault apply` refuses it without that, or if it
  would keep a rejected change. New options for it: `--forum-api` and `--events`.
- Characters that are not shown are named in every proposal.
- The history is read with git commands that the settings of the reader or the repository do not change (`log.follow`, `log.showSignature`),
  and output that is not understood is `HISTORY NOT READ`, never passed over.
- `vault apply` works out the lines nobody signed again, and refuses a proposal whose list is not the same (`NOT_TOLD`).
  Nor does it take a page signed by somebody the corpus no longer lists if its next signer was told that it is `VERIFIED`.
- New exit codes. `vault verify`: 17 to 20. `vault apply`: 5, the page is written and only the receipt is outstanding.

### 2026-12-26: small repairs

- A node that two people hold stays held until both have let go. The first to let go used to end it for the pause of the
  layout. A connection that ends leaves no hold behind, also when it closes right after letting go.
- The provenance of a page's version and of its closing says that its author is an agent, as the standard asks. `temporal-refit`
  adds the same to a store of the old form.
- The server builds again without its own pods.
- `vault apply`: six refusals that had no test have one.
- Gone: pins in the desktop's graph worker and a type of user settings, neither of which anything used. A log line no longer
  says that a stored filter was applied at sign-in.

### 2026-12-26: decisions and backups

- "Promote" and "demote" at a high or critical risk need a written reason, like every other decision and as the forum asks.
- The trail of a page (`GET /api/trace`) says who decided: a human, an agent's key or an unsigned
  administrative write. It marks an approval by an agent's key of a proposal no human signed.
- HITL Precision reads the decision that closed a case, not a later recommendation nobody signed.
- A process in the roster is never taken for a human, filed under nobody included. No page of the corpus changes.
- A backup names every `*.sqlite3` file of the data directory that it does not copy. The store of paired headsets is one of them, on purpose: it holds keys.

### 2026-12-26: one route for shortest paths

- `POST /api/analytics/sssp/compute` is withdrawn and answers 410. It ran over the whole graph, held up the graph's own actor
  for that time and threw the result away. `POST /api/analytics/pathfinding/sssp` answers with the distances.

### 2026-12-26: the layout keeps what it was given

- Validating the ontology no longer takes the reasoner's constraints off the layout until the next sync.
- When the part of the server that holds the ontology's constraints restarts, the user's own constraints stay.
- A layout that has just come to rest for the first time is saved at once, not up to 30 seconds later.
- A community run chosen through `/api/analytics/community/detect` is repeated when a graph is loaded, like one chosen in the
  panel.
- About 1,500 lines that only the removed path used are gone (ADR-2238).

### 2026-12-26: the owner's answers

- Decisions recorded through the API must be signed unless `ONTOLOGY_REQUIRE_SIGNED_ENVELOPE` says no. Unset used to mean
  optional. The route is off by default, so only an installation that switched it on notices (ADR-2274).
- Signed pod requests work on an address with a port: the proxy passes it on for `/solid/` and `/pods/` too.
- Stopping the production container stops the server properly, so that it saves the layout. It was killed before.
- "Delete pod" and "Delete" in the pod browser are gone. Neither ever deleted anything.
- `env.example` no longer reads the whole corpus again at every start.

### 2026-12-26: credentials in a page's header

- `vault validate` and `vault build` look for credentials in the header of a page too, and there also for a word under a
  key that names a password or an API key. An escape, block text or a list does not hide it. Only the body was searched, while the header is published with it. No page of the corpus has a match.

### 2026-12-26: decision records checked, questions listed

- 99 decision records said "The decision holds" in some 2,200 places, most of them written by scripts, that record no check of
  the decision itself. 1,906 of them now say so, and a new section in each record replaces the rest. Each of the 99 was then read against the code, clause by clause: 24 hold, 13
  hold as far as the source can show, and 62 differ from it in 154 points, listed in each record. The open-work register has
  rows for them. No decision and no code changed.
- The questions that wait for the owner stand in five governing documents, and `docs/TODO-unified.md` is up to date.

### 2026-12-26: the fog nobody saw

- The background fog is computed only while it is switched on, and then ten times a second. It was computed in full for every
  frame also while off, as it is by default, and twice while on. The desktop's own work for a frame of a 10,000-node graph
  falls from 9.4 to 2.5 ms on the bench. Switched on, the fog drifts at half its former speed: the speed it was given.

### 2026-12-26: colours in the settings

- The colour of a kind of agent shows the colour that kind is drawn in, not white, while nobody has set one. "Default / Other"
  says "not set", and once set it now colours every kind without a colour set for it; before, it did nothing. Demo agents, and
  agents whose kind is not known, keep colours of their own.
- Four colours went from the panels because they changed nothing: the edge colour of each of the three graph modes (edges have
  the colour of their relationship type) and the agents' "Node Color". ADR-2238 lists them.

### 2026-12-26: fewer hitches in large graphs

- The desktop colours all nodes again only when their analysis values change, no longer twice a second, and measures the
  whole scene only while there are agents.
- Coloured by cycles, the nodes take the colours of a new report also when it names just as many others.

### 2026-12-26: older databases opened by two at once

- When two programs open a decisions or KPI database from an earlier version at the same moment, both start. They could both
  try to add the same missing column, and the later one failed with "duplicate column name". If a step fails halfway, none
  of its columns stay.
- A KPI database from the first version (of 8 July 2026) opens again: an index was made on a column before the column.

### 2026-12-26: settings nobody read

- The desktop no longer carries defaults for visual settings that nothing drew, nor types for services it does not talk to.
  Nothing looks different, no setting in a panel went, and stored values stay as they are. ADR-2238 lists them.
- The Control Center guide describes the seven sections, the dials and the shortcuts there are.

### 2026-12-26: whose sign-in it is

- Whoever signed in with their own key signs in again after a reload, also with a signing extension in the browser. The page
  used to go on showing the key's person while the extension signed the requests, perhaps as somebody else.
- When the signing extension has been switched to another account, nothing it signs is sent in the name of the person shown:
  their sign-in ends and the card says why. Only role changes and the like were refused before.
- A graph view goes to the pod of the person who saved it, or nowhere: it could reach the next one's sign-in while the pod was
  being asked for.
- Listing the saved views asked for an address that does not exist, and on localhost so did saving and loading.
- Opened by an IP address with a port, the page looked for the pod at the address without the port, and found nothing.
- When the server does not delete a pod, the dialog says so, and it stays open while the server is asked.
- Following a link in a node's details opens the next node at its top, and the keyboard goes on from its name instead of from
  the start of the page. So it does from the results after "Back to results".
- A saved view with `%` in its name no longer hides the whole list.
- A view named with `?` or `#` was reported as saved but never listed, and `a#b` replaced `a#c`. Each now has a file of its own,
  and the pod browser opens the file one picks. Views already saved stay where they are and still load.
- Keys that older versions left in the tab's storage are wiped at the start. They used to be read back.

### 2026-12-26: the graph in levels

- With "Levels" on (Layout, called "DAG Layering" before the ninth bundle) every class lies at the height of its
  level (ADR-2256). The links used to draw the levels together and out of order. "Levels: pull" now says how quickly
  a node goes to its level; its default is 1.0. A server that has the former 0.03 stored keeps it, and then needs
  tens of thousands of steps: set it to 1.0 in the panel. With "Levels" off nothing changes.

### 2026-12-26: the panels in the corners

- KPIs, Status, Governance and Headset signer open above the dock, as Room and Agents do (ADR-2189). They used to lie on
  its controls and move the other chips. One is open per side, and the legend steps aside for every one at the right.
- When the KPIs cannot be loaded, their panel says so. It was empty.
- "Edge memory budget" shows the 65,536 that act while nothing is stored. It showed 0.
- The sign-in card offers what works: the signing extension or one's own key. "Sign in with Passkey" could only end in an
  error, because its server was removed in May, and "Get Started" led to the same place. The card has the colours of the
  app, scrolls in a low window and carries no advertising.
- Escape closes the corner panel one is in, and only that. Only Room did.
- "Layout Mode" names its choices in words ("Force directed", not "ForceDirected").
- "Label Layout Cadence" is gone: nothing had read it since labels follow a budget (ADR-2186).

### 2026-12-25: group names look like group names

- While a filter is on, Fit reads "Fit matches" and brings what was found into view (ADR-2180).
- The name of a community is set in capitals and in the community's colour (ADR-2206). It was almost white and could not be
  told from a page's title.
- A second line stands closer under the first in every label, so under a large name it no longer lies on its neighbours.
- In a low window, as on a laptop, the five dials fold into the "Dials" menu, and the graph gets the height.
  The folded dials can be reached by keyboard, which they could not in a narrow window either.

### 2026-12-25: nodes in their own colour

- **Close up, page and ontology nodes glow in their own colour** (ADR-2273). They glowed in blue and violet,
  which hid the colour scale and the communities, most of all on ontology nodes.
- **Gem Glow and Gem Pulse act**, on pages and ontology nodes alike. They moved nothing, so a value stored earlier shows now for the first time. The
  defaults are 0.375 and 0.1.
- A node is no longer dimmed for its quality, age or authority; nothing had said that it was. The filters by quality and
  authority are as before.
- Gem Transmission, Clearcoat, Clearcoat Rough and Iridescence left the panel, because they moved nothing. So did the
  agents' Bioluminescent Intensity, Nucleus Glow, Breathing Speed and Breathing Amplitude, and Pulse Strength. Gem IOR acts
  on close-up edges only, and is now called Edge Reflection.
- A node an agent touches brightens in every colour.
- Pulse Speed acts, and is the same for every page and ontology node.

### 2026-12-25: a wide room, voice at home without encryption, and one stored number per setting

**Update server and headsets together.** A headset of this release needs this server for voice on an
unencrypted connection, and learns the size of its room from it.

- **A room one enters is 60 m wide** (ADR-2271); it was 6 m. The size is a stored setting, `headset.roomWidthM`, 6 to
  66 m: for everybody at the desk under Look, Headset, and for oneself in the headset under Show, In view.
- **Voice works without encryption on a home network** (ADR-2075, ADR-2262). While it is on, the headset says
  that others on the network could listen. Such a voice connection carries held speech and the spoken reply,
  nothing else, and by voice the headset then refuses what would ask the server for something private, such as
  "show memory" or "agents". By hand both still open.
- The headset signs each write together with its body, so another body under that signature is refused.
- The voice card says when the microphone is losing sound. The headset also says why the layout stands still,
  and when a source of agents has fallen silent.
- Starting or stopping an agent says what became of the order, also when the answer never came, and an order
  outlives the panel it was given in.
- A page's name is the same name however a link spells it, and exported DOT files quote their titles.
- The server's five SQLite stores wait up to ten seconds for another writer. Four waited five seconds, and none
  waited while a new file was being opened: that failed at once with "database is locked".
- **Each setting is one stored number, applied as shown** (ADR-2272). For most servers there is nothing to do; a
  stored picture carries over. Reload open browser tabs: what an old tab writes to a replaced key is not kept.
  - Visual settings whose unit changed (label width, overview edge and hull outline opacity, memory cloud, node
    size, gem glow and others) get a new key, filled once from the old one, which is then no longer written.
  - Going back to an older server: what was changed here in a setting with a new key does not show there, and what
    is then changed there is ignored after the next update.
  - If the stored physics held a number the simulation cannot run, such as a rest length of 0, the server was
    already running on its defaults. The store now says so. The row as it was is kept under
    `physics.archive.adr-2272`, and the old numbers are in the log. To have those settings back, enter them again
    with a usable number.
  - Sliders have new ranges, and the number beside one can be typed past its end. Spread moves the stored numbers by a
    ratio, and the opposite press restores them.
  - Where ontology or agents are the largest set, at 1,000 nodes or more, their edges and labels follow the drawn
    node size.
  - **A stored cluster strength between 0 and 0.0001 now acts**; it was ignored. Set it to 0 if you do not want it.
  - Iterations, gem emissive intensity and maturity vertical spacing left the panels, because they moved nothing.

### 2026-12-25: levels that follow the graph, an engine that recovers, and spoken replies

**Going back to an older server:** not while an emptied graph store is still being refilled. The older server
leaves it partly filled until a full sync. Let the refill finish, or go back together with a copy of the store.

- "DAG Layering" and "Maturity Layering" act on what the graph really stores (ADR-2256): a class lies below all
  its parents. **DAG Layering stored as on is turned off once**, at the first start, because until now it did
  nothing; the old row is kept in `settings_archive`. Switched on again it acts, but on a large live graph the
  levels do not form properly yet.
- A server with "Maturity Layering" on gets a new layout, because the force now reaches more pages.
- `nodeLevels` of `GET /api/semantic-forces/hierarchy-levels` is keyed by node id for everybody.
- A layout that ran away starts again from its last good places, and a start without a graphics driver does no
  harm.
- A sync that finds none of the published pages in the graph store reads them all again. It used to skip them as
  unchanged and leave the graph empty.
- The server can answer a spoken command aloud.

### 2026-12-24: a headset's sign-in to a room is good for one server only

**Update server and headsets together.** An old headset cannot enter a room on a new server, nor a new
headset one on an old server. The graph itself still works in both cases.

- A headset now signs the address it dialled, the room and the server's challenge, as a NIP-98 event (ADR-2264).
  Before this, a dishonest server could pass on another server's challenge and enter that room as the
  wearer. There is no setting that brings the old sign-in back.
- **List the address headsets dial** in `VISIONCLAW_PUBLIC_ORIGINS`, with scheme and port, for example
  `http://desk.lan:3001` (`http` or `https`, not `ws`). The graph socket already needed this. Once it lists
  anything, a headset enters a room only at what it lists: list every address headsets use.
- `localhost` enters a room only from the server's own machine. If the server runs in Docker, a client on the
  same computer does not count as that: dial the computer's own address and list it.
- The clocks of headset and server must agree to within a minute.
- A new headset says when a server is too old or refuses its sign-in, and why. An old headset only writes the reason to
  its log, and keeps trying.

### 2026-12-23: people in headsets see each other

- **Presence rooms admit only keys with a role on this server** (ADR-2236). They admitted any key. Give each
  person a role before they next put a headset on; one without a role is refused with close code 4403. A headset with no
  `XR_NOSTR_SECRET` has a new key at each start and is refused too. For a demonstration, set
  `PRESENCE_ADMIT_ANY_KEY=1` in the server's environment file.
- Headsets send the position of head and hands to the others in the room, about 18 times a second. Before this
  release nobody's position left their headset.
- Someone who joins late sees who is there already, and nobody stays on show after they have gone.
- A headset that lost its connection gets back in at once. Its older session is closed (4410).
- Other people are life size, and fade when they are very close.
- A person's badge says "key checked by server"; it was marked as unchecked.

Update server and headsets together: an old headset neither sends its position nor learns why it was refused.

### 2026-12-22: pods, sockets that end with a role, and two commands for old data

Rebuild and restart the server to get this. **Before the first start, check every pod store** as described
under "Existing pod stores".

#### Existing pod stores

Earlier releases wrote an access rule at the root of the pod store (`$SOLID_DATA_ROOT/.acl`) when a pod was
made. It holds for everything that has no nearer rule. This release writes none, but it does not
remove one that is there: it logs an error at each start. `root-access-rule` shows the rule and
every other rule that gives Control to somebody outside their own pod, and with `--apply` removes the root rule.
`fold-respelt-keys` does the same service for settings, profiles and pod rules stored under a key in capitals.
Both only print unless told to apply. **Run them from the new image in a one-off container, never with
`docker exec` in the running one**: an earlier release ignores the word and starts a second server. Rules
that let an outsider only write are not listed and have to be searched for. **A rule file the server cannot
open (wrong owner or mode) now shuts the pod's owner out as well**, with `403`, and only the operator can
repair it: look for such files before the first start. The Docker commands given have not been run. Steps, the search, backup, undo
and the way back for a locked-out owner:
[`docs/reference/cli.md`](docs/reference/cli.md#running-them-on-a-deployment).

#### Pods

- Signed writes to a pod, and creating a pod with a signed request, work. They used to answer `401`.
- Making a pod writes only inside that pod.
- Reading or writing an access document (`.acl`) needs Control. One that holds no rule is refused with
  `422`, because nobody could read or repair what it governs.
- Adding to a folder never replaces what is there unless the caller may write to it; the new resource gets another name.
- A folder's own rule holds with and without the trailing `/` in the address. `POST` to a file answers `405`.
- A rule that is there and cannot be read lets nobody in; the one above it does not take its place.
- `PUT` over a document the server cannot open answers `500` and leaves it; it used to replace it. Its owner
  can `DELETE` it and store it again.
- `PATCH` changes N-Triples only. Any other stored document, the server's own `.acl` and `profile/card`
  included, answers `409` and stays as it is; it used to be replaced by what the patch added.
- The notification socket announces changes, to those who may read what changed.

#### Sockets and rooms

- A socket ends at once when its caller loses the role it needs, logs out, or has the session key revoked,
  even if the client has stopped reading.
- Only a listed route can be upgraded to a socket.
- A person taken off a private room's list leaves the room. If the list cannot be read, nobody new is admitted,
  and those inside stay for about five seconds (five failed reads, one second apart).
- The browser reads analytics progress from the socket the server has.

#### Starting the server

- The server also locks `.visionclaw-pods.lock` in `SOLID_DATA_ROOT`, so two servers with different data
  directories cannot share one pod store. Never delete a lock file.
- A first argument that is neither a known command nor a flag is refused with exit code 2.

### 2026-12-22: sign-in, sockets and shared-knowledge decisions — read before you upgrade

**Rebuild and restart the server at the same time as you merge this.** Several texts in this change
describe weaknesses in the server as it ran before, and a server that is not rebuilt still has them.

#### 1. List every address people use, or they cannot sign in

The server now accepts a signature only for an address it is configured with. It used to believe the
host name in the request. Anyone who opens VisionClaw by a LAN name or address that is not listed gets
`401` on sign-in and `403` on sockets. Add each address, exactly as the browser shows it (scheme, host
and port), to `VISIONCLAW_PUBLIC_ORIGINS`:

```bash
VISIONCLAW_PUBLIC_ORIGINS=https://kg.example,http://desk.example:3001,http://192.0.2.10:3001
```

Entries of `CORS_ALLOWED_ORIGINS` and `VISIONCLAW_INTERNAL_URL` count as well, and loopback always does.

#### 2. Settings

Put these in the environment file the launcher selects (`.env.dev`, `.env.prod`, or `.env` in
development when there is no `.env.dev`). Both server services load that file, so no compose change is
needed.

| Setting | Default | What it does, and what happens if you leave it |
|---|---|---|
| `VISIONCLAW_PUBLIC_ORIGINS` (new) | empty | See above. |
| `VISIONCLAW_TRUSTED_PROXIES` (new) | empty | Proxies whose `X-Forwarded-For` is believed. Behind a tunnel, name the tunnel's own address, or all its visitors share one rate limit. |
| `VISIONCLAW_DECISION_APPROVERS` (new) | empty | Keys that may approve a change to shared knowledge: `<key>` or `<key>:custodial`. Empty: nobody can approve by signature. A malformed entry stops the start (exit 2). |
| `FORUM_API_URL` (new) | empty | The forum's `https` API, asked before an approved case is applied. Empty: decisions are recorded and no approved case is applied. Deploy the forum's migration `0021`, and an auth worker that serves `signed_event`, first. |
| `VISIONCLAW_ALLOW_AGENT_ONLY_SIGNOFF` (new) | on in development, off in production | Lets a key held by an agent approve an agent's proposal with no human. |
| `VISIONCLAW_ACKNOWLEDGE_AGENT_ONLY_SIGNOFF_IN_PRODUCTION` (new) | off | Needed as well to turn the setting above on in production; without it the start is refused (exit 2). |
| `VISIONCLAW_ALLOW_UNSIGNED_DECISION_WRITES` (new) | off | `1` enables `POST /api/ingest/writeback`, `POST /api/decisions/record` and the ontology routes that change facts (ADR-2245). Otherwise they answer `403`. |
| `VISIONCLAW_HEADSET_SIGNER_TIMEOUT_SECS` (new) | `120` | How long to wait for a person's remote signer. |
| `PRESENCE_MAX_MEMBERS_PER_ROOM` (new) | `32` | Members in one presence room. |
| `PRESENCE_PRIVATE_ROOMS`, `PRESENCE_ROOM_MEMBERS_FILE` (new) | empty | Rooms that admit only listed keys, and the file that lists them. Empty: no room is private. |
| `PRESENCE_ADMIT_ANY_KEY` (new) | off | `1` opens the rooms that are not private to any key. Otherwise they admit only keys with a role. |
| `RBAC_DEFAULT_ROLE` (changed) | `viewer` in code | Role of a signed-in key with no assigned role; it was Editor. The development compose file now passes `viewer` too (ADR-2245), so give yourself a role with `RBAC_OWNER_PUBKEY`. |
| `LOOM_BIND` (new) | `127.0.0.1` | The Loom's port is no longer reachable from the LAN unless you change this. |
| `STRATUM_DECISIONS`, `STRATUM_SPEECH` | `external` | The launcher starts no local decision or speech service unless asked. |

`VISIONCLAW_LEGACY_SESSIONS` and `VISIONCLAW_DEV_MODE` stay off unless set. The launcher's
agent-container commands and `--with-agent` are gone; use `workspace` or `up dev --with-workspace`.

#### 3. One server for each data directory

The server locks `visionclaw-server.lock` in `DATA_DIR` before it opens any store. A second server on
the same data logs `Refusing to start: another VisionClaw server already uses ...` and exits; the first
is not disturbed. Development and production containers share one data volume, so they cannot run
together. No setting turns this off.

- **After a crash, a kill or a container restart** the server recovers by itself: the kernel drops the
  lock with the process. The file stays behind, does no harm and need not be deleted.
- **If the old server is still stopping** when the new one starts, supervisord retries quickly, 3 times
  in development and 5 in production, and then gives up. The container stays up without a server. Run
  `supervisorctl start rust-backend` in the container, or restart the container.

#### 4. Sockets and routes

- No socket path changes. No socket reads a token from the query string, in any build.
- `/wss/agent-events`, `/ws/mcp-relay`, `/ws/client-messages` and `/api/multi-mcp/ws` take a signed
  event only; a session token no longer opens them.
- `/ws/speech`, `/wss/agent-events`, `/ws/mcp-relay` and `/ws/client-messages` need the Editor role.
- `POST /api/client-logs` needs a signed-in user.
- Removed: `POST /api/health/mcp/start`, `GET /api/health/mcp/logs`, and `/api/briefs`.
- Added: `GET /api/admin/rbac/audit`. Under `/api/broker`: `cases/lifecycle`, `cases/{id}/history`,
  `cases/{id}/retry`, `cases/{id}/signer-decisions`, `signer-decisions/{request_id}`,
  `decisions/agent-only`, `decisions/superseded` and `headset-signer/*`.

#### 5. Data and cases

- Back up the data directory first. The server applies migrations `0007` to `0010` itself.
- Per-user settings are read under the lower-case key. A row saved under an upper-case key is not found
  until `fold-respelt-keys --apply` moves it (see the entry above).
- Propose older pending cases again; they cannot be decided as they are.
- The write-back route no longer approves an elevation case; that takes a signed decision.
- When the consistency gate refuses an approved case, the case becomes `failed` and can be retried. It
  used to become `rejected`.

#### 6. Changes to deployment files, left for the operator

This change does not touch the compose files, launcher, templates or nginx files. Patches for them are
held by the maintainers. Without each one:

| Patch | Without it |
|---|---|
| Compose role defaults | In development any valid signer is an Editor, and the server starts with no Owner. |
| Security profile in the templates | The production template names no profile, and a release build refuses to serve without one. |
| Retired agent hosts in compose and the templates | The server keeps trying hosts that no longer exist. |
| Local ontology release build | The script still calls the retired `vault` program. |
| Docker socket | The development container keeps the host's Docker socket, which no server code uses. |
| nginx rule for the removed MCP health routes | Nothing once the server is rebuilt; it protects a server that is not. |
| New settings in the templates and compose (unsigned writes, forum API, presence rooms) | They work, but the templates do not show them. |
| Launcher warning about the development decision profile | No warning when a development server is published beyond this machine. |
| CI check for development sign-in in release binaries | No automatic check. |
| Agent instructions and comments | Some stay out of date. |

### 2026-11-01: three.js 0.183.0 → 0.187.0 (ADR-2170 decision 2)

Owner-approved ("we can bump to 187"); no splat code. `three` and `@types/three` to 0.187.0 (`client/package.json`, `overrides.three`, lockfile).

- `GlassEdgeMaterial`: `iridescenceThicknessRange` → `iridescenceThicknessMinimum`/`Maximum` (deprecated r187).
- `PerfProbe`: `navigator.gpu` typed locally; `@types/three` no longer depends on `@webgpu/types`.
- `GemPostProcessing`, `cloudSprites`: type-only casts for the stricter TSL node generics. No runtime change.
- `postprocessing` held at 6.38.2 (no release allows three 0.187; unused by `client/src`).

### 2026-10-18: Codescape section (ADR-2143)

Codescape, a separate section for human and agent voice collaboration over a live 3D code graph,
landed in `b63068e3d^..098d3ff98`. That range also carries unrelated commits (`a12ebedee`, `cefd9d1d7`,
`2bf892c3f`, `392628eef`: TODO rows, ER-13, ER-24).
`implementation_status: partial`; P0 done, P1 gate green, P2-P6 open.

- **Crates.** Own Cargo workspace and lock (first at `crates/codescape/`, since ADR-2143 A5 the `codescape/` submodule), never a root member:
  `codescape-model`, `codescape-ingest` (graphicle at a pinned rev), `codescape-layout`,
  `codescape-collab`, `codescape-server`, all AGPL-3.0-only today. A build-graph isolation test
  bans ontology, vault, RuVector and VisionClaw-server crates; the server exits 2 when handed
  `RUVECTOR_PG_CONNINFO` (ADR-2143 I1, I8).
- **Ports and service.** `:4100` serves clients (loopback by default), `:4101` takes hook ingest
  with a bearer token on `visionclaw_network` only. Opt-in compose service via
  `CODESCAPE=1 ./scripts/launch.sh up dev`; the token is readable with `DAC_READ_SEARCH` alone (A3).
- **Proxy.** The dev nginx serves it at `http://<host>:3001/codescape/` as a network peer
  (lazy DNS, 502 when down, one copy of COOP/COEP/CORP), with `--trust-proxy` and
  `--trust-proxy-from` gating forwarded headers. Dev-only LAN waiver; prod untouched (A4).
- **Wire and XR.** No new wire format: frozen V3 records in V5 envelopes, `0x23` agent actions,
  `0x34` ack pacing, `/wss` emulation with a file-tier `initialGraphLoad` and a `/ws/presence`
  shim. `xr-client/rust/tests/codescape_wire.rs` pins captured frames with the Godot client's own
  decoders; the headset rendered 1,699 file nodes at 90 FPS through `:3001`. Mode switches in the
  VisionClaw control bar, the Codescape client and the XR HUD (ADR-2018, ADR-2019, ADR-2141).
- **Voice.** Push-to-talk on `/ws/voice` with a single floor, nemotron-asr, pocket-tts and the Loom
  door for out-of-grammar parsing; every action is a typed command, and LLM output that fails the
  schema is spoken, never executed.
- **GPU.** visionclaw-gpu's build-compiled PTX through a thin cust driver, refused unless
  `c_params` is 212 B, the launched kernels' arities match and the manifest says
  `provenance=compiled`; CPU Barnes-Hut is the fallback and conformance oracle (A1, A2). The 100k
  step (7.8 ms) and cold-settle (13.7 s) targets are still missed.
- **Next.** Extraction to DreamLab-AI/codescape with a licence split, in progress (A5).

### 2026-09-14 — augmentation conditions, VisionClaw substrate (ADR-2110)

The judgment surfaces are instrumented against the six augmentation conditions
of arXiv 2609.12482 (PRD-augmentation-conditions, EXP-AC-002/004/005/006). Nothing
here is deployed — `activation_status: inactive`.

- **Intent kept (FR5.1–5.2).** `kpi_agent_events.intent` persists the
  `/wss/agent-events` envelope's declared intent verbatim
  (`migrations/sqlite/0006_kpi_agent_event_intent.sql`); `None` stays `NULL` and
  is never synthesised. `/api/trace` reports `intent` and a three-valued
  `intent_match` from the new pure `services::intent_match` — `null` for "no
  claim was made" is never conflated with `false`.
- **HITL Precision is real (FR5.3).** The `awaiting_data_source` stub is gone.
  Warranted ÷ decided over human-decided cases, one row per case, denominator
  always reported, `value: None` at a zero denominator rather than a number.
- **System actors are not humans (FR5.4).** The EL++ consistency gate's own
  rejections carried the *human's* pubkey; they now carry `system:whelk-gate` and
  are excluded from the Trust Variance human series and from both HITL terms.
- **A restart no longer drops a decision (FR4.5).** `ElevationActor` gains a
  14-day `OPEN_CASE_TTL`, boot reconciliation of durable `pending` rows before
  the first cycle, and an `elevation_expired` kind-31404 receipt. Previously a
  kind-31403 arriving after a restart returned early at an empty in-memory map.
- **The rationale gate is enforced server-side (FR2.2).** `apply_decision` — the
  one core both decide routes funnel through — refuses with HTTP 422 and a
  structured `rationale_required` body any approve/reject/amend/delegate on a
  `high`/`critical` case whose reasoning is absent or under 20 trimmed
  characters, before anything is minted or persisted. It refuses; it never fills
  the rationale in. `low`/`medium`/untiered stay optional.
- **The case card can be judged (FR2.3–2.4, FR6.5).** Full proposal payload
  pretty-printed and unclipped; proposal URN, reasoning summary, reasoning hash
  and generation provenance shown only when present; the human's typed rationale
  published byte-for-byte, mandatory (20 chars) on `high`/`critical`; the agent's
  self-assessment moved BELOW the controls; queue sorted oldest first with an age
  badge. The fabricated `operator {outcome} via control centre` rationale is
  deleted, and `AgentContext.confidence` is `Option<f32>` so the hardcoded `0.5`
  no longer reaches a reviewer as the agent's own judgement.

### 2026-09-05 sprint, diagrams-as-code overhaul and Wave 3 remediation

- **Sprint (2026-09-05):** actor set trimmed to graph-service / agent-beam / presence (346fff7af); GPU actor and compute pipeline consolidated onto `visionclaw-gpu` (da2f5cac7); dead settings, config and physics-v1 modules removed (35c2448a8); explicit runtime security profile and RBAC gate (ac3e12dd1); Oxigraph/SQLite repository and vault-migrate (b47db377c); agent-visualisation, provenance and vault services (1b513295a); backup-posture and dev-build-input contract tests (ca80eafa5); client websocket/binary-protocol and settings surface (1d68d8eb1); xr-client render-store, transport and HUD (f21d30922).
- **Diagrams as code:** `docs/diagrams/{visionclaw,agentbox,estate}` — 71 topic files, 841 mermaid diagrams, every fact a `path:line` citation, gated by `scripts/diagram-index-gen.js` (structure and mmdc render). Phase 2 ADRs 2043–2093 remediated the findings the diagrams exposed.
- **Wave 3 (2026-09-05/06, 2cf222406):** fail-closed `MANAGEMENT_API_KEY` in `AgentMonitorActor` and a cached health verdict (ADR-2094); typed `urn:ngm:class` mint (ADR-2095); vault reader through `vault::parse` (ADR-2096); dead `RefreshMetadata` deleted (ADR-2097); `SOLID_POD_URL` names the in-process pod (ADR-2098); dead V4 0x23 client branch removed and one Solid socket client (ADR-2099/2100); durable decision-elevation state with boot reconciliation (ADR-2101); inferred edges through the shared materialiser and now carrying the `inferred` key (ADR-2071); GPU analytics kernels measured against the CPU oracle — PageRank, DBSCAN, Louvain trusted, LOF broken and recorded (ADR-2061); briefing workflow integration tests (ADR-2085); federation kind map from one shared artefact. Proposed: cross-store erasure orchestration (2102), Oxigraph point-in-time backup (2103), SOPS execute-or-withdraw (2104), correlated promotion chain (2105).
- **Build:** three test targets that no longer compiled at HEAD and two stale integration tests fixed test-side; `cargo fmt --all` (57 files); `vault-migrate` and the hermetic integration contracts added to CI; ESLint errors 25 → 0.
- **Ledger:** 22 stale records re-verified with citations re-derived after formatting; ADR-2038 promoted; ADR-2045 complete; the actor-supervision and external-services diagrams redrawn against surviving code; 360 diagram `sources:` entries added.

### XR immersive-interaction + constrained-layout programme (ADR-137–141)

Landed the week of 2026-08-31 across the Godot/OpenXR client, the GPU layout
engine, and the REST/wire surfaces. New endpoint families are catalogued in
`docs/reference/rest-api.md`; RenderStore + force-channel internals in
`docs/reference/render-store-and-force-channels.md`.

#### Added

- **XR render offload + runtime quality dials (ADR-137).** Per-frame position
  hunt and MultiMesh buffer packing moved from GDScript to a pure-Rust
  `RenderStore` (`xr-client/rust/src/render_store.rs`), exposed via
  `BinaryProtocolClient` — full density (13,164 nodes / 145,692 edges) at 90 fps.
  Draw budgets derived from received topology (was hardcoded 640/3000);
  initial-load quality is now the `initialNodeLimit` settings dial on
  `/api/settings/physics`; WebSocket receive cap raised to 256 MiB. Full-3D force
  layout is the default (`axisCompressionZ` removed; dual-disc flatten opt-in via
  `enableDualDiscLayout`, default OFF).
- **V5 wire protocol.** Client decodes the V5 position wrapper
  (`[0x05][u64 broadcast_seq][V3 records]`); see `docs/reference/binary-protocol.md`.
- **GPU force-channel registry + pinned-node mask (ADR-138).** Bounded
  `ForceChannel` enum (`src/models/force_channels.rs`) mapping each named channel
  to existing `SimParams` scalars + feature-flag bits (mapping-layer seam toward a
  later array-backed `SimParams`); adds the pinned-node bitmask and DAG
  radial-bias channel, with zero change to struct layout, CUDA kernels, or the
  settings wire.
- **Graph2VR-class immersive interaction (ADR-139).** Two-hand pinch
  scale/rotate, radial menu, in-graph search, node expansion API — adopted into
  the Godot/OpenXR client as ideas-level / clean-room re-implementations against
  VisionClaw's own RenderStore, CUDA kernels, and Graph V3 wire (no external code
  or assets vendored).
- **Agent-swarm visualisation in XR (ADR-140, P1 shipped).** Consumes the
  `0x23 AGENT_ACTION` frames (`AgentBeamActor`/`BeamCoalescer`): embodied agent
  capsules hover near their target node, directional work beams, 4-channel status
  halo, and a HUD Swarm tab with tap-to-teleport. Server/XR motion-authority
  split means zero server change; all per-frame cost stays in the RenderStore.
- **Constrained-layout engine programme (ADR-141, P1–P4 complete).** 13-pattern
  taxonomy: Sugiyama layers, stratified planes, spherical shells, ego-radial
  `RadialModes`. New endpoints `POST /api/layout/mode`, `POST /api/layout/radial`.
- **Visual query builder** — `POST /api/graph/query/pattern` (graph-pattern query
  over the semantic planes).
- **Fold ladder** — `GET /api/graph/fold` (hierarchical-density fold levels;
  application layer is the ADR-137 RenderStore).

### Judgment Broker: kernel ported, `BrokerActor` transport superseded (gap-close REC-2 — ADR-130 Decision 2)

Branch `gap-close/2026-07`. Closes the REC-2 register gap on the architecture
`main` actually committed to (ADR-110 ACSP), correcting five documents that
described the unmerged `crashbug` `BrokerActor` as live `main` infrastructure.

#### Added

- **Storage-agnostic broker domain kernel** cherry-picked from `crashbug` to
  `src/domain/broker/` (`BrokerCase` aggregate, `DecisionOrchestrator`,
  six-variant `DecisionOutcome`, `PrecedentRegistry`; 21 kernel tests). The
  kernel is the domain model behind the enrichment REST fallback and the ACSP
  producer — the decision invariants (append-only history, no self-review,
  terminal idempotency, forward-only share-state) live here.
- **`broker:new_case` / `broker:case_decided` WebSocket events** emitted from the
  enrichment-decide handler over the multiplexed `/wss` graph socket
  (`services::broker_events`), so a control-centre case queue can subscribe
  without a second transport.
- **ACSP↔kernel vocabulary reconciliation** locked by tests in
  `services::acsp::events` (kernel `CaseCategory`/`SubjectKind` serde forms are
  byte-identical to the ACSP producer's tag values; `ActionResponse` parses into
  a kernel `DecisionOutcome`).
- **`CANARY-VC-REC2-CASE`** now fires from the decide path when a queued case
  reaches a decision over live traffic (observed traffic only, never a probe).

#### Changed

- **`ElevationActor` (the ACSP consumer) defaults ON in dev/staging**, opt-in in
  production (`ELEVATION_ACTOR_ENABLED` still overrides; also requires
  `FORUM_RELAY_URL` + a panel secret to publish).

#### Corrected (documentation)

- `BrokerActor` was described as live `main` infrastructure in ADR-033, ADR-041,
  `docs/explanation/ecosystem-convergence.md` and `docs/reference/rest-api.md`.
  It never merged from `crashbug` and was tied to a Neo4j store this stack does
  not run (Oxigraph + SQLite). Those documents now describe the ADR-110 ACSP
  producer + ported kernel that actually ships; ADR-041 is marked
  superseded-in-part.

## [Unreleased] — dated entries merged from `docs/CHANGELOG.md` (2026-09-06)

The documentation tree carried a second, diverged changelog from 2026-02 to 2026-08-31.
Its dated `[Unreleased]` blocks are preserved here verbatim; `docs/CHANGELOG.md` is now a
redirect to this file. Versioned releases below are the root history and were not merged.

> **Correction (gap-close REC-2, branch `gap-close/2026-07`, 2026-07-08).** Entries
> below attribute governance-panel and case events to a `BrokerActor` in
> `src/actors/broker_actor.rs`. That actor never merged to `main` (it lives only
> on the unmerged `crashbug` branch, tied to a Neo4j store this stack does not
> run). Per ADR-130 Decision 2, `main` ships ADR-110's ACSP producer
> (`ElevationActor` over the ported `src/domain/broker/` kernel), and the
> `broker:new_case` / `broker:case_decided` WebSocket events are emitted from the
> enrichment-decide handler (`services::broker_events`) over the multiplexed graph
> socket. Read "`BrokerActor`" below as "the broker governance publisher".

## [Unreleased] - 2026-08-31

### Added — XR immersive-interaction + layout programme (ADR-137–141)

The week's landing across the Godot/OpenXR client, the GPU layout engine, and
the REST/wire surfaces. New endpoint families are documented in
`docs/reference/rest-api.md`; the RenderStore and force-channel registry have a
dedicated developer reference at
`docs/reference/render-store-and-force-channels.md`.

- **XR render offload + runtime quality dials (ADR-137).** Per-frame position
  hunt and MultiMesh buffer packing moved out of GDScript into a pure-Rust
  `RenderStore` (`xr-client/rust/src/render_store.rs`) exposed through
  `BinaryProtocolClient`; full density (13,164 nodes / 145,692 edges) now renders
  at 90 fps (was ~11 fps in GDScript). Draw budgets are derived from the received
  topology rather than the hardcoded 640/3000 gates; initial-load quality is a
  settings dial (`initialNodeLimit` on `/api/settings/physics`, replacing the
  compiled-in `DEFAULT_INITIAL_NODE_LIMIT`); WebSocket receive cap raised to
  256 MiB. Full-3D force layout is now the default — `axisCompressionZ` removed,
  dual-disc flatten opt-in (`enableDualDiscLayout`, default OFF).
- **V5 wire protocol.** The client decodes the V5 position wrapper
  (`[0x05][u64 broadcast_seq][V3 records]`); documented in
  `docs/reference/binary-protocol.md`. WebSocket upgrade `frame_size` raised so
  large V5 broadcasts are not truncated.
- **GPU force-channel registry (ADR-138).** A bounded `ForceChannel` enum
  (`src/models/force_channels.rs`) mapping each named channel to the existing
  `SimParams` scalar field(s) and feature-flag bit(s) — one enumerable
  "what channels exist / on-off / strength" registry with zero change to the
  struct layout, CUDA kernels, or settings wire (the migration seam toward the
  later array-backed `SimParams` refactor). Includes the pinned-node bitmask and
  DAG radial-bias channel.
- **Graph2VR-class immersive interaction (ADR-139).** Two-hand pinch
  scale/rotate, radial menu, in-graph search, and a node expansion API adopted
  into the Godot/OpenXR client (ideas-level / clean-room mining record — no
  external code or assets vendored; every feature re-implemented against
  VisionClaw's own `RenderStore`, CUDA kernels, and Graph V3 wire).
- **Agent-swarm visualisation in XR (ADR-140, P1 shipped).** Consumes the
  `0x23 AGENT_ACTION` frames (`AgentBeamActor`/`BeamCoalescer`, server side):
  embodied agent capsules hover near their target node, directional work beams
  stream agent→node, 4-channel status halo, and a Swarm tab on the HUD control
  centre with tap-to-teleport. Motion-authority split — server owns *which* node
  + status, XR client owns *where in the room* — so zero server change. All
  per-frame cost stays in the Rust RenderStore.
- **Constrained-layout engine programme (ADR-141, P1–P4 complete; P5/P6
  deferred).** 13-pattern taxonomy audited and mapped to soft force channel / hard
  projection / CPU one-shot placement methods: Sugiyama layers, stratified planes,
  spherical shells, and ego-radial `RadialModes`. New endpoints
  `POST /api/layout/mode` and `POST /api/layout/radial`.
- **Visual query builder.** `POST /api/graph/query/pattern` — build a graph
  pattern query against the semantic planes.
- **Fold ladder.** `GET /api/graph/fold` — hierarchical-density fold levels; the
  fold application layer is the ADR-137 `RenderStore`.

## [Unreleased] - 2026-08-15

### Added — Semantic-trust gap closures (PRD-022 WS-1/WS-2, PRD-010 G4)

Four long-standing scaffolds finished and verified (four-agent mesh, all gates
green; per-workstream detail in the commit messages):

- **SHACL enforcement** — the five `.shacl.ttl` NodeShapes now load at startup
  and drive a shape-derived validator; the ingest gate is enforcing by default
  (`ontology_agent.shacl_mode`, rollback `advisory`), and the trust-status
  endpoint reports the live mode. Live GitHub sync now skips shape-invalid
  blocks instead of silently ingesting them.
- **PROV-O provenance** — unified into the single append-only ledger
  `urn:ngm:graph:provenance`; `propose_create`/`propose_amend`, inference, and
  decision paths all reify (fail-open). New query surface
  `GET /api/ontology/provenance?entity=<urn>[&depth=N]`.
- **Forum NIP-42 AUTH** (`nostr-rust-forum`) — NIP-42 is the universal write
  gate; the pubkey allowlist is authorisation-after-authentication. Escape
  hatch `AUTH_MODE=allowlist`.
- **Mesh federation** (`nostr-rust-forum`) — PRD-010 forum reference
  implementation shipped: IS-Envelope v1 (JCS/RFC 8785), in-crate NIP-26,
  tri-mode `[mesh]` config, CF-compatible MeshTransport, fan-out planner
  gated on live NIP-42 sessions via `SessionAuthBoundary`.

### Fixed

- Three stale test expectations repaired: two V3 wire-format size asserts
  (48 → 52 bytes/node, ADR-031) and an f64-scale epsilon on the f32 GPU
  community-modularity oracle.

## [Unreleased] - 2026-08-10

### Added — Live linkage: reasoned graph → visible graph (`graphUpdated`)

- **Server now signals connected clients when the reasoned graph changes.**
  `GraphServiceSupervisor` broadcasts a debounced `{"type":"graphUpdated",
  "revision":N,"reason":…}` text frame over the existing
  `ClientCoordinatorActor` fan-out on: full database reload (GitHub sync /
  admin reload — fires *after* the reload completes), bulk node ingest,
  runtime edge inserts, full topology replacement, ontology axiom add/remove,
  and stored Whelk inference results. Previously connected clients were never
  told about any structural change and stayed stale until reconnect.
- **Client refetches on signal.** `textMessageHandler.ts` handles
  `graphUpdated` with a 750 ms trailing debounce: refetch REST
  `/api/graph/data` (topology-hash dedup makes no-change refetches free) and
  refresh the inferred-axioms overlay so `InferredEdges` tracks the evolving
  reasoner output live.
- **Self-heal backstop.** `graphDataManager.updateNodePositions` sample-checks
  the id-keyed binary position stream (~every 2 s, 30 s refetch cooldown); if
  frames reference node ids the client never learned, topology is refetched —
  covers missed signals and frame/refetch races.
- Protocol documented in `docs/reference/websocket-protocol.md` (§ Live
  linkage).

### Fixed — Graph interactions restored (drag + double-click)

- **Node drag and double-click→narrativegoldmine both work again.** Five
  compounding faults: StrictMode unmount disposed the GPU-transform picking
  texture while the memoised mesh survived (raycast fed a null buffer);
  `useMemo` ref side-effects leaked from discarded renders so `useFrame` drove
  a phantom mesh while the R3F-committed mesh (with the pointer handlers)
  rendered nothing; the R3F event manager could mount unconnected (async `gl`
  factory); the `onDragStateChange` → OrbitControls-disable wiring was lost
  when `GraphViewport` was retired; and the `WebSocketAdapter` lacked
  `sendMessage`, so hidden `as unknown as` casts threw at runtime — killing the
  `nodeDragStart/Update/End` server pin protocol *and* stranding OrbitControls
  disabled. Pointer capture now uses R3F's capture shim so drags no longer
  stall when the cursor outruns the node. Commit `2644fdeea`.

### Changed — Ontology reasoner is live by default

- **`ontology_validation` feature flag now defaults ON** (`FeatureFlags::default()` in `src/handlers/api_handler/analytics/types.rs`; `FEATURE_FLAGS` initialises from it in `analytics/state.rs`). The Whelk EL reasoner's HTTP read endpoints (`/api/ontology/*`) are therefore exposed by default — the reasoner is no longer opt-in. Commit `ea8d5e360`.
- **Whelk classifier runs at boot** and materialises ~37k inferred axioms into the named graph `urn:ngm:graph:ontology:inferred` (reflexive `X ⊑ X`, `X ⊑ owl:Thing`, `owl:Nothing ⊑ X`, plus the asserted-subclass closure). The "live reasoned graph" is now actually served, not aspirational.

### Fixed

- **`GET /api/ontology/hierarchy` no longer panics.** It was crashing with a `block_on`-in-async panic; it now returns `200` with the full OWL class hierarchy (~12,417 nodes). The class list/hierarchy is fetched async-direct via `state.ontology_repository.list_owl_classes().await` rather than through the sync `QueryHandler`. Commit `2d17365c5`.

## [Unreleased] - 2026-06-21

### Added — Semantic Trust Layer (PRD-022 Phase 1, ADR-127)

- **W3C SHACL shape catalogue** (`crates/visionclaw-ontology/shapes/*.ttl`): 5 shapes for OntologyClass, InferredAxiom, BridgeRecord, KnowledgeNode, AgentNode. Loaded into dedicated `urn:ngm:graph:shapes` named graph via SPARQL migration.
- **Dual-mode SHACL gate** (`shacl_gate.rs`): Enforcing mode (write paths reject violations) and Advisory mode (read paths log and proceed). Gate produces `ShaclGateReport` with severity-tagged violations.
- **W3C PROV-O provenance reification** (`provenance_emitter.rs`): `reify_activity()` inserts PROV-O triples into append-only `urn:ngm:graph:provenance` named graph. `query_agent_activities()` and `count_*()` SPARQL queries for liveness.
- **BC20 provenance crossing** (`receipt-minter.js`): `crossActivityOutbound()` wired into `mintSpendActivity()` — every spend activity auto-crosses through the BC20 bridge to the VisionClaw provenance graph. Fail-open.
- **Trust status endpoint** (`GET /api/ontology-physics/trust-status`): WS-5 liveness canary reporting shapes loaded, provenance triples, gate modes, federation status.
- **SPARQL migrations**: `0002_bootstrap_shapes_graph` and `0003_bootstrap_provenance_graph` added to the migration registry.
- **Docs**: PRD-022, ADR-127 (keystone), DDD Semantic Trust Layer bounded context (BC22).

## [Unreleased] - 2026-05-12

### Added — Agent Control Surface Protocol Integration

> **Superseded design (ADR-130 Decision 2).** The entries in this section
> record the `crashbug`-branch ACSP integration built around a `BrokerActor`
> (`src/actors/broker_actor.rs`) and a `ServerNostrActor`
> (`src/actors/server_nostr_actor.rs`). **Neither file merged to `main`.** What
> actually ships on `main` is the ADR-110 stateless ACSP producer: kinds 31400
> and 31402 are built by `src/services/acsp/events.rs` (`build_panel_definition`
> / `build_action_request`) over the ported `src/domain/broker/` kernel, and the
> `broker:new_case` / `broker:case_decided` WebSocket events are emitted from the
> enrichment-decide handler (`services::broker_events`). Read every `BrokerActor`
> / `ServerNostrActor` reference below as that superseded transport, not shipped
> `main` code.

- **Governance panel publishing** (kind 31400): registers/updates NIP-33
  parameterized replaceable control panels on the Nostr relay. Panel definitions
  include schema type (ActionInbox, Dashboard, ConfigForm, StatusBoard,
  ChatBridge), field definitions, action buttons, layout hints, and
  capabilities. Wire-compatible with `nostr-bbs-core::PanelDefinition`. On `main`
  this ships as `src/services/acsp/events.rs::build_panel_definition` (ADR-110
  ACSP producer); the `crashbug` `src/actors/server_nostr_actor.rs`
  `PublishGovernancePanel` message named in earlier drafts never merged.
- **Action request publishing** (kind 31402): emits a case for human review with
  case ID, title, category, priority, structured fields, and agent reasoning.
  Wire-compatible with `nostr-bbs-core::ActionRequest`. On `main` this ships as
  `src/services/acsp/events.rs::build_action_request` (ADR-110 ACSP producer);
  the `crashbug` `src/actors/server_nostr_actor.rs` `PublishActionRequest`
  message never merged.
- **Broker startup panel** (superseded `crashbug` `src/actors/broker_actor.rs`,
  never merged): the design published a PanelDefinition (kind 31400, d-tag
  `visionclaw-broker`) from `Actor::started()` with 5 fields (case_id, title,
  category, priority, state), 3 actions (approve, reject, escalate), table
  layout, and a 30-second refresh interval, discoverable via relay subscription.
  On `main` the panel is registered by the ADR-110 ACSP producer, not an actor
  `started()` hook.
- **Broker → forum ActionRequest** (superseded `crashbug`
  `src/actors/broker_actor.rs`, never merged): the design published a kind-31402
  ActionRequest to the forum relay on every `SubmitBrokerCase` (all case
  categories, not just KnowledgeEnrichment), with priority mapping u8 90+ →
  Critical, 70+ → High, 40+ → Medium, else → Low. On `main` the equivalent
  kind-31402 case event is produced by the ACSP producer over the
  enrichment-decide path.
- **Broadened Nostr decision events**: `SignBrokerDecision` (kind 30300) is now emitted for all case categories on `DecideBrokerCase`, not just `KnowledgeEnrichment`.
- **NIP-98 enterprise RBAC** (`src/middleware/enterprise_auth.rs`): `nip98-auth` feature gate adds a Nostr NIP-98 authentication path to the `RequireRole` middleware. When enabled, reads `Authorization: Nostr <base64>`, verifies the Schnorr signature, and resolves the signer's pubkey to an `EnterpriseRole` via the `Nip98RoleResolver` trait. `InMemoryRoleMap` provided for dev/test; `Nip98IdentityExt` request extension carries verified pubkey and role. The `X-Enterprise-Role` header path remains as the default when the feature is disabled.
- **Prometheus counters**: `NostrKind::K31400` and `K31402` variants added to `src/services/metrics.rs` for governance event observability.
- **Supported kinds extended**: `SUPPORTED_KINDS` in `src/services/server_identity.rs` now includes 31400 and 31402.
- **Tests**: `handles_publish_governance_panel` and `handles_publish_action_request` in `server_nostr_actor.rs`; 3 NIP-98 tests in `enterprise_auth.rs` (feature-gated).

### Changed

- `RequireRole` middleware now supports dual-path auth: NIP-98 Schnorr verification (when `nip98-auth` feature enabled and resolver attached) or `X-Enterprise-Role` header extraction (default).
- `crashbug` `ServerNostrActor` module doc (superseded design, not on `main`) updated to list 9 message variants across 7 event kinds (was 7 variants across 5 kinds).
- `crashbug` `BrokerActor` imports consolidated (superseded design, not on
  `main`): all governance types (`PublishGovernancePanel`, `PublishActionRequest`,
  `ActionPriority`, `PanelDefinitionPayload`, etc.) imported at module level.

---

## [Unreleased] - 2026-04-23

### Added — Agentbox integration planning

- **PRD-004** (`docs/PRD-004-agentbox-visionclaw-integration.md`): deprecate `multi-agent-docker/` in favour of `agentbox/` as VisionClaw's agent-container subsystem. 5 milestones (M1-M5), 17 port-in rows (P0-P3), 13 agentbox-design-improvement rows (D.1-D.13), 11 explicit rejections, 10 resolved open questions. All milestone exit criteria are now passable predicates.
- **ADR-058** (`docs/adr/ADR-058-mad-to-agentbox-migration.md`): MAD deprecation with four predicate-based gates, mid-cutover rollback protocol (< 5 min target, CI-verified), 30-day post-cutover window with frozen-MAD container.
- **DDD-BC20 AgentboxIntegration** (`docs/ddd-agentbox-integration-context.md`): new bounded context acting as Anti-Corruption Layer between agentbox's adapter protocol and VisionClaw Rust aggregates. `FederationSession` + `AgentExecution` aggregates, five ACL translator modules, composed `SessionHealth` with per-slot degrade policies, `/v1/meta` handshake protocol, signed Ed25519 `LocalFallbackProbe`.
- **Agentbox subdir**: `agentbox/` added as sibling to `multi-agent-docker/` for in-situ radical-upgrade work. Slated for promotion to standalone repo `github.com/DreamLab-AI/agentbox` once stable.
- **QE fleet pre-implementation audit** (RuVector `agentbox-comparison :: qe-fleet-review-2026-04-23`): verdict **Conditional GO** for M1; five P0 doc edits landed before any code work.

### Changed

- `multi-agent-docker/` is on a deprecation track per ADR-058; no new features land there.
- Durable state (beads, pods, memory) is henceforth a VisionClaw-Rust concern, not a container-internal concern. Agentbox is a federation client (see agentbox ADR-005).

## [Unreleased] - 2026-04-18

### Added

#### Insight Migration Loop design corpus
- Phase 1 research: 9 artefacts totalling ~19,700 words defining the dual-tier identity, sigmoid scoring, broker workflow, physics forces, acceptance tests
- ADR-048 Dual-tier identity model (KGNode + OntologyClass with BRIDGE_TO edges)
- ADR-049 Insight-migration broker workflow (MigrationCase subtype, DecisionOrchestrator contract)
- PRD: Insight Migration Loop (3 personas, 10 capabilities, 6 migration KPIs)
- DDD context refinement (BC13 MigrationCandidate aggregate, BC11 MigrationCase)
- 00-master.md: synthesised reconciliation resolving 5 cross-artefact contradictions, 8 blocking questions for owner decision

#### Enterprise & Regression Testing
- Enterprise drawer (`EnterpriseDrawerMount`, `EnterpriseDrawer`) — full-viewport slide-out panel with frosted-glass alpha blend, Ctrl+Shift+E / Cmd+Shift+E toggle, floating FAB button
- `drawer-fx` WASM crate (`client/src/wasm/drawer-fx/`) — Rust flow-field ambient effect for enterprise drawer canvas layer; zero-copy `Float32Array` pattern matching `scene-effects`
- Regression tests: `tests/physics_orchestrator_settle_regression.rs`, `tests/settings_physics_propagation_regression.rs`
- `tests/smoke/nginx-coep-headers.sh` — COEP header smoke test
- Enterprise drawer design document: `docs/design/2026-04-17-enterprise-drawer.md`
- QE audit report: `docs/audits/2026-04-17/` (master, frontend graph loading, backend settings routing, failure patterns, regression risk, regression tests — 6 files)
- `enterprise-standalone.tsx` with `#/drawer-demo` hash route for isolated drawer preview

### Fixed
- **PHYSICS: Dual `ClientCoordinatorActor` instances** — `SocketFlowServer` registered clients in one coordinator instance while `PhysicsOrchestratorActor` broadcast to a second internally-created instance, causing 0 binary frames to reach any connected client. Fixed by injecting the shared `ClientCoordinatorActor` address into `GraphServiceSupervisor::with_client()` and skipping internal creation when an external instance is provided.
- **PHYSICS: `ClientFilter` default filter to zero** — `ClientFilter::default()` had `enabled: true` with empty `filtered_node_ids`, causing `broadcast_with_filter` to produce no payload for fresh clients. Fixed by setting `enabled: false` as the default (opt-in filtering, not opt-out).
- **PHYSICS: `FastSettle` permanent latch** — `FastSettle` mode set `fast_settle_complete = true` and `is_physics_paused = true` on reaching the iteration cap even when energy had not converged, preventing subsequent physics parameter changes from resuming simulation. Fixed by falling back to `Continuous` mode on non-convergent exhaustion rather than halting.
- **PHYSICS: Boundary-pinned node rescue** — Added detection for nodes oscillating at viewport boundary (`|coord| >= viewport_bounds - 1` for 60+ consecutive frames) and teleporting them to randomised interior positions, complementing the existing runaway-node rescue (nodes beyond 10× viewport bounds).
- **SLIDER RANGES: Calibrated physics UI sliders** — Attraction (`attractionK`) capped at 10, Dual Graph Separation (`graphSeparationX`) capped at 500, Flatten to Planes (`zDamping`) capped at 0.1. Previous maximums were orders of magnitude too wide.
- **AUTH: Enterprise endpoints returning 403** — `apiFetch` was not injecting auth headers; added auth header injection mirroring `authRequestInterceptor`. Backend `verify_access` now accepts `Bearer dev-session-token` in non-production environments before NIP-98 path.
- **NGINX: COEP headers lost on Vite proxy routes** — Per-location `add_header` now set for all Vite module proxy paths (`/.vite`, `/node_modules`, `/@vite`, etc.) because `add_header` in a `location` block drops server-level headers.
- **DEBUG: Console spam from RemoteLogger** — Gated `originalConsole.log/debug/info` echo behind `localStorage.debug.consoleLogging === 'true'`; `warn` and `error` continue to echo unconditionally.
- **DEBUG: BotsDataProvider polling churn** — `pollingConfig` literal re-created on every render caused `useAgentPolling` to stop and restart every 2 seconds. Fixed with `useMemo` + `useCallback`.
- **WebSocket: `permessage-deflate` misused as subprotocol** — Removed `.protocols(&["permessage-deflate"])` from WebSocket upgrade handler (it is a WebSocket extension, not a subprotocol; placing it in `.protocols()` produced a malformed negotiation header).
- **WebSocket: Frame size limit** — Added `.frame_size(4 * 1024 * 1024)` to WebSocket upgrade handler; default 64 KiB was silently truncating large V5 broadcasts.
- **First-frame render** — `GraphManager` now polls via `window.setInterval` for non-zero positions from `graphWorkerProxy` and calls R3F `invalidate()` when data arrives, fixing the case where the graph was invisible until window resize triggered a re-render.

---

## [Unreleased] - 2026-04-12

### Added
- Layout mode system with 6 algorithms (ADR-141; corrected 2026-08-31 from the mis-attributed ADR-031 — ADR-031 defines only the `LayoutMode` enum, the constrained-layout engine programme that lands the algorithms is ADR-141)
- ForceAtlas2 LinLog kernel for community-revealing layout
- Spectral, Hierarchical, Radial, Temporal, Clustered layout engines
- PageRank HTTP API endpoints (compute/result/clear)
- DBSCAN standalone clustering API
- GET /api/graph/positions endpoint (GPU position snapshot)
- Layout API endpoints (modes/status/zones/reset)
- Camera auto-fit to graph bounding box
- Degree-weighted node sizing (sqrt scaling, 10.7x ratio)
- Mass-aware physics (hub inertia)
- Dual-graph X-axis offset (graphSeparationX)
- Constraint zone system for node type separation
- 5 ontology constraint specialized GPU kernels
- 7 semantic force GPU FFI bridges
- Stress majorization GPU-only path
- DBSCAN in settings dropdown

### Fixed
- CUDA_ARCH runtime auto-detection (was using stale .env)
- PTX module lookup in community.rs (wrong module for clustering kernels)  
- Two-sheet Z-axis degeneration (polar angle sampling bias)
- Slider ranges capped to sane values (was 50000 max)
- Clustering visualization: analytics panel writes to node_analytics
- Louvain writes to both cluster_id and community_id slots
- Community detection results stored in node_analytics
- Settings auth bypass for dev containers
- Route registration for pagerank/pathfinding (was 404)
- Node ID type flag encoding in binary protocol

---

## [Unreleased] - 2026-02-08

### Client Architecture Overhaul

#### Graph Worker & Physics

- **Position preservation in setGraphData()**: Worker now preserves interpolated positions for existing nodes when setGraphData is called (from initialGraphLoad, filter updates, reconnects). Only genuinely new nodes receive fresh positions, eliminating the visual "explosion" on graph reload.
- **Interpolation fix**: Server physics lerp factor was 1000x too slow due to `deltaTime / 1000` bug (deltaTime is already in seconds from Three.js clock). Fixed to `1 - Math.pow(0.001, deltaTime)`, converging in ~1 second instead of ~16 minutes.
- **Stable ID mapping**: Non-numeric node IDs now use FNV-1a hash (shared `stringToU32` in `client/src/types/idMapping.ts`) instead of unstable `index + 1`. Collision resolution via linear probe. Ensures consistent numeric IDs across setGraphData calls.
- **ForceComputeActor state preservation**: `iteration_count`, `stability_iterations`, and `reheat_factor` are no longer reset when settings updates arrive. Physics simulation maintains continuity across settings changes.

#### WebSocket Architecture

- **WebSocketEventBus** (`client/src/services/WebSocketEventBus.ts`): New typed pub/sub for cross-service WebSocket events. Event categories: `connection:open/close/error`, `message:graph/voice/bots/pod`, `registry:registered/unregistered/closedAll`.
- **WebSocketRegistry** (`client/src/services/WebSocketRegistry.ts`): Central connection lifecycle tracker. All WebSocket services (Voice, Bots, SolidPod, Graph) register/unregister connections through the registry.
- Eliminated `window.webSocketService` global in favour of direct module imports.

#### Settings Pipeline

- **Simplified useSelectiveSettingsStore**: Reduced from 548 to 152 lines. Removed manual caching, TTL, and debouncing; uses Zustand selectors natively.
- **Backend accepts partial JSON**: Physics and quality-gate PUT handlers now merge partial patches into current settings instead of requiring full payloads.
- **Quality gate defaults raised**: `maxNodeCount` increased from 10,000 to 500,000.

#### Visual System

- **MetadataShapes**: Now respects `nodeSize` setting (applies `sizeMultiplier`). Geometry sizes normalized to ~0.5 bounding sphere radius. Settings lookups hoisted out of per-node per-frame loop for performance.
- **KnowledgeRings**: Only renders on nodes positively identified as `knowledge_graph` type. No longer falls back to the `graphMode` default, preventing incorrect ring display on non-knowledge nodes.

#### Code Quality

- Deleted `lucide-react.d.ts` manual type declarations; converted 32 deep-path imports to barrel imports.
- Replaced `window.webSocketService` global with direct imports across all consuming modules.
- Removed V1 binary protocol dead code. Fixed V4 log spam (warn-once pattern).
- Replaced 14 `console.log` calls with proper logger usage.
- Removed dead functions/imports from GraphManager, websocketStore, and graphDataManager.

### Algorithm Pipeline Completion

- Wire SSSP distances into GPU force kernel `d_sssp_dist` buffer (SSSP-aware spring forces now active)
- Implement delta-stepping for GPU SSSP (configurable bucket width)
- Wire GPU APSP kernel (`approximate_apsp_kernel`) into `ShortestPathActor`
- Add multi-source batched SSSP for efficient landmark computation
- Implement LSH (Locality-Sensitive Hashing) replacing O(n^2) pairwise similarity
- Add CPU SIMD vectorization (AVX2/SSE4.1) for physics fallback
- Implement A* search with Euclidean 3D heuristic
- Implement bidirectional Dijkstra for point-to-point queries
- Add semantic pathfinding with trait-based embedding provider

---

## [1.2.0] - 2026-02-11

### Voice-to-Voice System (b92150b)

- **Multi-User Real-Time Voice Routing** with push-to-talk support
- **LiveKit SFU Sidecar** integration for spatial audio
- **Turbo-Whisper STT** for speech recognition
- **Opus Audio Codec** support for high-quality, low-latency audio
- New components: `VoiceRoutingService`, `SpeechService`, `PttCoordinator`

### Ontology-Guided Agent Intelligence (d856dfe + 1bd5dc4)

#### Added

- **OntologyQueryService**: semantic discovery, enriched note reading, Cypher validation with Levenshtein hints
- **OntologyMutationService**: proposal creation, Logseq markdown generation, Whelk consistency checks, quality scoring
- **GitHubPRService**: full GitHub REST API flow for ontology change PRs
- **7 MCP Tool Definitions**:
  - `ontology_discover` - semantic search across OWL classes
  - `ontology_read` - enriched note reading with axioms and relationships
  - `ontology_query` - schema-aware Cypher query validation
  - `ontology_traverse` - BFS graph traversal with configurable depth
  - `ontology_propose` - create/amend notes with Whelk consistency checks
  - `ontology_validate` - automated completeness and quality scoring
  - `ontology_status` - proposal and PR lifecycle tracking
- **7 REST API Endpoints** under `/ontology-agent/*`
- **13 Integration Tests** for the full ontology pipeline
- **Actix-web DI Wiring** for all new services
- **OntologyAgentSettings** configuration struct

### Documentation Overhaul

- Fixed 11 broken links in `docs/README.md` (`explanations/` → `explanation/`)
- Updated project structure documentation
- Corrected SQLite references to Neo4j throughout documentation
- Added missing documentation for voice and ontology systems

---

## [1.1.0] - 2026-01-12

### 🚀 Heroic Refactor Sprint - Quality Gate Achievement

**Sprint Duration:** 2026-01-08 to 2026-01-12 (5 days)
**Protocol:** AISP 5.1 Platinum (AI-to-AI Coordination with ∎ QED Confirmations)
**Quality Gate:** 60 → 75/100 (+15 points) ✅

---

#### Sprint Summary

The Heroic Refactor Sprint deployed 17 specialized QE agents across 3 waves using AISP 5.1 Platinum hive-mind coordination. All 8 critical issues resolved, test coverage significantly expanded, and code quality metrics improved across the board.

#### Wave 1: Foundation (2026-01-08)
| Agent | Task | Result |
|-------|------|--------|
| qe-coverage-analyzer | Test gap analysis | 62% baseline identified |
| qe-security-auditor | Vulnerability scan | 3 CRITICAL found |
| qe-code-reviewer | Quality standards | 439 unwrap() flagged |
| qe-performance-validator | Bottleneck analysis | Binary protocol mismatch |
| qe-architecture-reviewer | System design audit | CQRS validated |

#### Wave 2: Remediation (2026-01-09-11)
| Agent | Task | Result |
|-------|------|--------|
| security-remediator | Rotate secrets | ✅ Fixed 3 CVEs |
| unwrap-auditor | Critical path fixes | 439 → 371 (-16%) |
| coverage-booster | TypeScript tests | +145 tests |
| flaky-test-stabilizer | Test reliability | 0 flaky tests |
| clippy-cleaner | Lint warnings | 2429 → 1051 (-56%) |

#### Wave 3: Polish (2026-01-12)
| Agent | Task | Result |
|-------|------|--------|
| graph-export-handler | unwrap cleanup | 3 fixes applied |
| useTelemetry-tester | Hook test coverage | +45 tests |
| quality-gate-assessor | Final validation | 75/100 PASS |

---

#### Added

- **337 New Tests**
  - GPU memory manager: 48 tests (11 config, 37 GPU-gated)
  - Neo4j adapters: 49 tests (44 pass, 5 ignored)
  - useActionConnections: 50 tests
  - useTelemetry: 45 tests
  - Binary protocol: 20 tests
  - Agent visualization: 80+ tests

- **Test Framework Migration**
  - Migrated Jest → Vitest 2.1.8 for ESM compatibility
  - Fixed chalk TypeError in Node v23
  - Created `client/vitest.config.ts` with jsdom environment
  - Test pass rate: 77/81 (95.1%)

- **Agent Visualization Feature** (AGENT_ACTION 0x23)
  - `ActionConnectionsLayer.tsx` - 3D animated connections
  - `useActionConnections.ts` - Connection lifecycle management
  - `useAgentActionVisualization.ts` - WebSocket integration
  - Protocol: 15-byte header + variable payload
  - Quest 3 VR optimization (25 max connections)

#### Changed

- **Binary Protocol V2 Unification**
  - Position updates: 21 bytes (u32 ID + 3×f32 pos + u32 ts + u8 flags)
  - Agent state: 49 bytes V2 format
  - Version byte prefix mandatory
  - `createVersionedPayload()` test helper

- **Error Handling Improvements**
  - 68 unwrap()/expect() calls replaced with proper error handling
  - RwLock poison-safe helpers in `semantic_type_registry.rs`
  - Actor unwraps converted to `if let` patterns
  - Handler unwraps converted to `unwrap_or_default()`

#### Fixed

- **Security (3 CRITICAL)**
  - Removed hardcoded secret key fallback from `agent_monitor_actor.rs`
  - WebSocket authentication enabled
  - `.env.example` created for secure defaults

- **Code Quality**
  - Clippy warnings: 2429 → 1051 (56% reduction)
  - Removed ~1381 empty doc comments
  - Converted 6 manual Default impls to `#[derive(Default)]`
  - Fixed MutexGuard await issues

- **Test Reliability**
  - Fixed flaky assertions with deterministic timing
  - Hardcoded timeouts replaced with configurable values
  - Test isolation via `resetInstance()` patterns

#### Quality Metrics

| Metric | Before | After | Target | Status |
|--------|--------|-------|--------|--------|
| Clippy warnings | 2429 | 1051 | <2000 | ✅ PASS |
| Production unwrap() | 439 | 368 | <400 | ✅ PASS |
| Test count | ~500 | 837 | +300 | ✅ PASS |
| Test pass rate | 70% | 95.1% | 90% | ✅ PASS |
| Quality gate | 60 | 75 | 75 | ✅ PASS |

---

## [1.0.0] - 2025-10-27

### 🎉 Major Release - Hexagonal Architecture

VisionClaw v1.0.0 represents a complete architectural transformation from monolithic design to clean hexagonal architecture with CQRS pattern, delivering enterprise-grade reliability, maintainability, and scalability.

---

## Added

### Phase 1: Core Ports & Domain Layer (Completed)
- ✅ **Hexagonal Architecture Foundation**
  - Implemented 8 core ports for clean separation of concerns
  - Created domain-driven design layer with business logic isolation
  - Established CQRS pattern with Hexser framework

- ✅ **Repository Ports** (3 core interfaces)
  - `KnowledgeGraphRepository` - Graph data persistence abstraction
  - `OntologyRepository` - Semantic ontology storage interface
  - `SettingsRepository` - Application configuration management

- ✅ **Service Ports** (5 specialized interfaces)
  - `PhysicsSimulator` - GPU-accelerated physics computation
  - `SemanticAnalyzer` - Knowledge graph semantic analysis
  - `OntologyValidator` - OWL/RDF reasoning and validation
  - `NotificationService` - Cross-cutting notification delivery
  - `AuditLogger` - Compliance and audit trail management

- ✅ **CQRS Application Layer**
  - Command handlers for write operations (Directives)
  - Query handlers for read operations (Queries)
  - Event-driven architecture with domain events

### Phase 2: Adapter Implementation (Completed)
- ✅ **SQLite Repository Adapters** (3 databases)
  - `SqliteKnowledgeGraphRepository` - Knowledge graph persistence
  - `SqliteOntologyRepository` - Ontology data storage
  - `SqliteSettingsRepository` - Settings persistence with validation
  - *Note: v1.2.0 migrated the knowledge graph and ontology stores to Neo4j (see [1.2.0] changelog)*

- ✅ **Actor System Wrappers**
  - `ActorGraphRepository` - Actix actor wrapper for graph operations
  - `ActorOntologyRepository` - Actor-based ontology management
  - Thread-safe message passing for concurrent operations

- ✅ **Performance Optimizations**
  - WAL mode for SQLite (30% write speedup)
  - Connection pooling with r2d2 (5x concurrency improvement)
  - Batch operations (10x throughput for bulk inserts)

### Phase 3: Event-Driven Architecture (Completed)
- ✅ **Event Bus System**
  - Asynchronous domain event publishing
  - Type-safe event handlers with middleware support
  - Event persistence for audit trails

- ✅ **Domain Events** (8 event types)
  - `NodeCreated`, `NodeUpdated`, `NodeDeleted`
  - `EdgeCreated`, `EdgeUpdated`, `EdgeDeleted`
  - `OntologyLoaded`, `ValidationCompleted`

- ✅ **Event Handlers** (4 specialized handlers)
  - `GraphEventHandler` - Graph state change reactions
  - `OntologyEventHandler` - Semantic validation triggers
  - `NotificationEventHandler` - Real-time user notifications
  - `AuditEventHandler` - Compliance event logging

- ✅ **CQRS Integration**
  - Event publishing from command handlers
  - Query optimization with event-sourced projections
  - Eventual consistency management

### Phase 4: Advanced Features (Completed)
- ✅ **Multi-Database Architecture**
  - `settings.db` - Application configuration and physics settings
  - `knowledge_graph.db` - Graph nodes, edges, and metadata
  - `ontology.db` - OWL/RDF semantic framework
  - *Note: v1.2.0 migrated knowledge graph and ontology persistence from SQLite to Neo4j*

- ✅ **Type-Safe Code Generation**
  - Specta integration for TypeScript type generation
  - Automatic TypeScript definitions from Rust structs
  - Client-server type safety guarantees

- ✅ **Binary WebSocket Protocol V2**
  - 36-byte compact message format (80% bandwidth reduction)
  - <10ms latency for real-time synchronization
  - Protocol version negotiation

### Phase 5: Testing & Quality (Completed)
- ✅ **Comprehensive Test Suite** (90%+ coverage)
  - 150+ unit tests for ports and adapters
  - 50+ integration tests for CQRS workflows
  - 25+ event bus integration tests
  - Performance benchmarks (100k+ nodes)

- ✅ **Testing Infrastructure**
  - Mock adapters for isolated unit testing
  - Test fixtures for reproducible scenarios
  - Benchmark suite for performance validation
  - CI/CD pipeline integration

- ✅ **Quality Assurance**
  - Cargo clippy linting (zero warnings)
  - Rustfmt code formatting enforcement
  - Static analysis with cargo-audit
  - Memory safety verification

### Phase 6: Documentation & Cleanup (This Release)
- ✅ **Architecture Documentation**
  - Hexagonal architecture guide (3,000+ lines)
  - Ports and adapters pattern reference
  - CQRS implementation details
  - Event-driven architecture guide

- ✅ **API Documentation**
  - Complete OpenAPI/Swagger specification
  - REST endpoint catalog with examples
  - WebSocket protocol documentation
  - Binary protocol specification

- ✅ **Developer Guides**
  - Getting started tutorial
  - Contributing guidelines
  - Testing strategies
  - Code style guide

- ✅ **Migration Guides**
  - v0.x to v1.0 migration path
  - Breaking changes catalog
  - Deprecation timeline
  - Database migration scripts

- ✅ **Performance Documentation**
  - Benchmark results and analysis
  - Optimization techniques
  - Profiling guide
  - Scalability recommendations

- ✅ **Security Documentation**
  - Security architecture overview
  - Authentication flows
  - Authorization model
  - Vulnerability reporting process

---

## Changed

### Architecture Transformation
- **Database-First Design**: All state now persists in three SQLite databases
- **Server-Authoritative State**: Eliminated client-side caching for consistency
- **CQRS Pattern**: Separated read and write operations for clarity
- **Actor Integration**: Seamless integration with Actix actor system

### API Changes
- **Hexser Directives**: Write operations now use type-safe command handlers
- **Hexser Queries**: Read operations use optimized query handlers
- **Event Notifications**: All state changes emit domain events
- **Error Handling**: Consistent error types across all layers

### Performance Improvements
- **100x GPU Speedup**: Physics simulation with 39 CUDA kernels
- **80% Bandwidth Reduction**: Binary WebSocket protocol V2
- **30% Write Speedup**: SQLite WAL mode
- **5x Concurrency**: R2D2 connection pooling
- **10x Bulk Insert**: Batch operations

### Database Schema Updates
- **Settings Database**: Migrated from YAML/TOML to SQLite
- **Knowledge Graph Database**: Optimized indexes for graph queries
- **Ontology Database**: Support for OWL 2 EL profile reasoning

---

## Deprecated

### Legacy Code Marked for Removal
- **Direct SQL Calls**: Use repository ports instead
  ```rust
  #[deprecated(since = "1.0.0", note = "Use KnowledgeGraphRepository port")]
  pub fn execute_direct_sql(...) { ... }
  ```

- **Direct Actor Messages**: Use adapters instead
  ```rust
  #[deprecated(since = "1.0.0", note = "Use ActorGraphRepository adapter")]
  pub fn send_actor_message(...) { ... }
  ```

- **Monolithic Handlers**: Use CQRS command/query handlers
  ```rust
  #[deprecated(since = "1.0.0", note = "Use GraphApplicationService")]
  pub async fn handle_graph_save(...) { ... }
  ```

- **File-Based Configuration**: Migrated to database
  ```rust
  #[deprecated(since = "1.0.0", note = "Use SettingsRepository")]
  pub fn load_config_file(...) { ... }
  ```

### Deprecation Timeline
- **v1.0.0** (This Release): Deprecated code marked with compiler warnings
- **v1.1.0** (Q2 2025): Deprecated code triggers errors in tests
- **v2.0.0** (Q4 2025): Deprecated code completely removed

---

## Removed

### Legacy Systems Removed
- ❌ Client-side caching layer (caused sync issues)
- ❌ Monolithic configuration files (`config.yml`)
- ❌ Direct database access from handlers
- ❌ Untyped actor messages
- ❌ Hard-coded connection strings

### Unused Dependencies Removed
- Removed 15 unused crates (reduced binary size by 12MB)
- Eliminated deprecated actix-web 3.x dependencies
- Removed legacy serde serialization code

---

## Fixed

### Critical Bug Fixes
- **Settings Persistence**: Fixed race condition in concurrent writes
- **Actor Supervision**: Proper error handling and restart strategies
- **WebSocket Reconnection**: Improved connection stability
- **GPU Memory Leaks**: Fixed cuDNN memory management
- **Ontology Validation**: Corrected inference for class hierarchies

### Performance Fixes
- **Query Optimization**: Added indexes for common graph queries (10x speedup)
- **Connection Pooling**: Eliminated connection exhaustion under load
- **Event Processing**: Fixed event ordering for consistency
- **Binary Protocol**: Corrected byte alignment for 32-bit platforms
- **Physics Simulation**: Optimized force calculations (2x faster)

### Documentation Fixes
- Corrected 247 broken internal links
- Updated 85 outdated code examples
- Fixed 12 architecture diagrams
- Standardized 156 API endpoint descriptions

---

## Security

### Security Enhancements
- **SQL Injection Prevention**: Parameterized queries enforced by type system
- **Actor Isolation**: Message validation prevents unauthorized access
- **Audit Logging**: All state changes logged for compliance
- **Input Validation**: Comprehensive validation with `validator` crate
- **Error Sanitization**: Sensitive data stripped from error responses

### Vulnerability Fixes
- Fixed potential race condition in settings service
- Addressed actor message deserialization vulnerability
- Corrected file path traversal in ontology loader
- Hardened WebSocket authentication flow

---

## Performance Metrics

### Rendering Performance
| Metric | v0.x | v1.0.0 | Improvement |
|--------|------|--------|-------------|
| Frame Rate | 45 FPS | 60 FPS | +33% |
| Node Capacity | 50,000 | 100,000+ | +100% |
| Render Latency | 22ms | <16ms | -27% |

### Database Performance
| Operation | v0.x | v1.0.0 | Improvement |
|-----------|------|--------|-------------|
| Node Insert | 15ms | 2ms | -87% |
| Graph Query | 100ms | 8ms | -92% |
| Batch Insert (1000) | 15s | 1.2s | -92% |

### Network Performance
| Metric | v0.x (JSON) | v1.0.0 (Binary) | Improvement |
|--------|-------------|-----------------|-------------|
| Message Size | 180 bytes | 36 bytes | -80% |
| Latency | 25ms | <10ms | -60% |
| Bandwidth | 2.5 MB/s | 0.5 MB/s | -80% |

### GPU Acceleration
| Operation | CPU Time | GPU Time | Speedup |
|-----------|----------|----------|---------|
| Physics | 1,600ms | 16ms | 100x |
| Clustering | 800ms | 12ms | 67x |
| Pathfinding | 500ms | 8ms | 62x |

---

## Migration Guide

### Upgrading from v0.x to v1.0.0

#### 1. Database Migration
```bash
# Backup existing data
cp data/*.db data/backup/

# Run migration script
cargo run --bin migrate_legacy_configs

# Verify migration
cargo test --test migration_tests
```

#### 2. Environment Variables
```bash
# v0.x (deprecated)
DATABASE_URL=data/visionclaw.db
CONFIG_FILE=config.yml

# v1.0.0 (new)
SETTINGS_DB_PATH=data/settings.db
KNOWLEDGE_GRAPH_DB_PATH=data/knowledge_graph.db
ONTOLOGY_DB_PATH=data/ontology.db
```

#### 3. API Changes
```rust
// v0.x (deprecated)
let graph = database.execute_query("SELECT * FROM nodes").await?;

// v1.0.0 (new - use repository port)
let graph = knowledge_graph_repo.get_graph(graph_id).await?;
```

#### 4. Configuration Migration
```bash
# Remove legacy config files
rm config.yml ontology_physics.toml

# Configuration now in settings.db
# Use Hexser directives to update settings
```

See  for complete upgrade instructions.

---

## Breaking Changes

### API Breaking Changes
1. **Database Access**: All direct SQL calls removed
   - **Migration**: Use repository ports (`KnowledgeGraphRepository`, etc.)

2. **Actor Messages**: Untyped messages deprecated
   - **Migration**: Use typed adapters (`ActorGraphRepository`, etc.)

3. **Configuration**: File-based config removed
   - **Migration**: Use `SettingsRepository` for all config

4. **WebSocket Protocol**: Binary protocol V2 required
   - **Migration**: Client must implement binary message parser

### Database Schema Changes
1. **Settings Table**: New schema with validation
2. **Nodes Table**: Added `metadata_json` column
3. **Edges Table**: Added `semantic_weight` column
4. **Ontology Table**: Support for OWL axioms

### Dependency Updates
1. **Rust**: Minimum version 1.75.0 (was 1.70.0)
2. **actix-web**: Upgraded to 4.11.0 (was 4.8.0)
3. **cudarc**: Upgraded to 0.12.1 (was 0.11.7)

---

## Known Issues

### Resolved in v1.0.0
- ✅ Settings persistence race condition (Fixed)
- ✅ Actor supervision restart loops (Fixed)
- ✅ WebSocket reconnection hangs (Fixed)
- ✅ GPU memory leaks on long runs (Fixed)

### Planned for v1.1.0
- ⏳ Redis distributed caching layer
- ⏳ Multi-server deployment support
- ⏳ Advanced RBAC permission system
- ⏳ SPARQL query interface for ontologies

### Workarounds
- **Large Graphs (>100k nodes)**: Enable GPU acceleration for optimal performance
- **Concurrent Writes**: Use batch operations for high-throughput scenarios

---

## Upgrade Path

### Recommended Upgrade Strategy

1. **Development Environment**
   - Test migration on development database
   - Verify all integration tests pass
   - Review deprecated code warnings

2. **Staging Environment**
   - Deploy v1.0.0 to staging
   - Run performance benchmarks
   - Test with production-like data

3. **Production Deployment**
   - Schedule maintenance window
   - Backup all databases
   - Deploy with rollback plan
   - Monitor performance metrics

### Rollback Procedure
```bash
# If issues arise, rollback to v0.x
docker-compose down
docker-compose -f docker-compose.v0.yml up -d

# Restore database backup
cp data/backup/*.db data/
```

---

## Acknowledgments

### Phase 6 Contributors
- **Architecture Team**: Hexagonal architecture design and implementation
- **Documentation Team**: 10,000+ lines of comprehensive documentation
- **Testing Team**: 90%+ test coverage across all layers
- **Performance Team**: Benchmarking and optimization

### Special Thanks
- **Hexser Framework**: CQRS pattern implementation
- **Actix Project**: Actor system and web framework
- **Neo4j Team**: High-performance graph database
- **NVIDIA**: CUDA GPU computing platform

---

## Resources

### Documentation
- **[Architecture Guide](docs/explanation/backend-architecture.md)** - Hexagonal architecture deep dive
- **[API Reference](docs/reference/rest-api.md)** - Complete API documentation
- **** - Upgrade instructions
- **** - Optimization techniques

### Community
- **GitHub Issues**: https://github.com/DreamLab-AI/VisionClaw/issues
- **Discussions**: https://github.com/DreamLab-AI/VisionClaw/discussions
- **Discord**: https://discord.gg/visionclaw

### Support
- **Enterprise Support**: support@visionclaw.io
- **Documentation**: https://docs.visionclaw.io
- **Roadmap**: 

---

## License

This project is licensed under the Mozilla Public License 2.0 (MPL-2.0).
See [LICENSE](LICENSE) for full details.

---

**VisionClaw v1.0.0** - Enterprise-Grade Knowledge Graph Visualization
Built with ❤️ by the VisionClaw Team
