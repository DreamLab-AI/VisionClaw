---
id: ADR-2283
title: What a page rests on is answered on request, from the links held in the browser
date: 2026-12-30
decision_status: proposed
implementation_status: complete
activation_status: inactive
supersedes: []
superseded_by: []
verified_commit: 639111ce828d5f906df45d977212ef0562616576
verified_paths: [client/src/features/graph/footing]
relates: [ADR-2116, ADR-2189, ADR-2204, ADR-2275, ADR-2279]
owner: jjohare
review_trigger: "A person has used it on about six pages they rely on, or someone asks to switch it on for everyone, for the headset or for agents."
repo: visionclaw
domain: BASELINE-architecture
evidence_class: source+test
acceptance_boundary: "The calculation and the panel are tested in jsdom, and the calculation on the graph of the development trial. Nobody has used it, and it has not been seen in a real browser. Whether it helps a person is not shown."
---

# ADR-2283 — What a page rests on is answered on request, from the links held in the browser

## Context
Someone about to rely on a page can read what it is recorded to need, but not what the record leaves out. An offline
test hid one recorded need at a time, on the pages marked public. The method below put it in its first three
suggestions in 29.5 % of cases; naming pages with shared neighbours did in 18.5 % (difference +10.9 points, 95 %
interval +9.0 to +12.9). Text embeddings added nothing (29.0 % with them). The first suggestion alone was right in
about one case in six, and no confidence cut reached 40 %. Finding a hidden recorded link is not finding a missing one,
and no person has judged the suggestions.

## Decision
1. **On request only.** The node panel offers a button, "What does this rest on?". Nothing is suggested, marked or
   announced before it is pressed, because no confidence cut was good enough to interrupt anyone.
2. **Two lists, kept apart.** "Recorded as needed" holds the page's own `requires` and `depends-on` links. "May also
   need" holds at most three suggestions in dashed cards. The text says the graph does not state them and that some
   will not apply. No score is shown.
3. **Every suggestion has a reason:** up to three linked or similar pages that need it. A page that nothing near needs
   is not suggested, even if it would score.
   The page itself and pages an author already linked to it, either way, are left out. A page joined only by a link
   the import or the reasoner made can be suggested: such a link does not say that it is needed.
4. **Method.** The 20 pages with most neighbours in common, and the page's own neighbours, vote for what they need. The
   weights in `footing.ts` are those of the offline test and are not settings: a change needs a new test.
   Links the import or the reasoner made are left out. The property address decides what is a need, since the edge type
   `dependency` also covers `enables`, which points the other way.
5. **Worked out in the browser, from the graph already held.** No route, no model, no request. So a page the server did
   not send can be neither suggested, counted nor given as a reason.
6. **Answers are private.** "Matters", "Already handled", "Not needed here", "Cannot tell" and the line saying what the
   page is relied on for stay in the tab's memory. They are not sent or stored, and go on reload or a change of person.
   They are filed under the page's identity, or its name if it has none, never its number. They leave only when the reader presses "Copy my checks". They never change the graph or the suggestions.
7. **Off by default:** `provenance.showFooting`, a setting of this browser. It is not gated as ADR-2279 gates
   co-analysis, since it opens no route, stores nothing and shows nothing the reader cannot already read.
8. **Not in this version:** the headset, other people's answers, agents that look for evidence, writing a need into the
   graph (that stays with `vault propose`, ADR-2116).
9. **When it goes.** It is deleted if a person trying it on about six pages they rely on finds fewer than three
   suggestions that are new and matter, or answers "Not needed here" to more than half.

## Consequences
- It works on whatever graph is loaded, and knows less when a filter leaves pages out of the download.
- **A graph sent over the socket has no property addresses** (a filter reply with "Also remove on server", or a first
  load when the normal one failed). Nothing then says which links are needs, so the panel says that it cannot tell.
- **Links added by "Expand relations" have neither the address nor where they came from.** The panel says the answer may
  be incomplete if such a link starts at the page. The links of a page the expansion itself added are not all held, and
  the panel cannot know that: it says what is in the graph held, not what is recorded. In the vote such a link counts as
  an author's. Sending these fields on both routes is left for a record of its own.
- The first question after a load reads all links (about 0.2 s for 180,000); later ones take a few milliseconds.
- Pages that need what everyone needs can crowd out rarer needs; the vote is damped for that, not cured of it.
- The headset's settings list gains the entry as one of this browser's; it does nothing there.

## Verification
Tests in `client/src/features/graph/footing/__tests__/footing.test.tsx` and the end-of-session test. Twenty-two faults
were planted one at a time and all are noticed, two of them only after tests were added. An independent review found the
false "Nothing is recorded" on a graph from the socket; a test now sends one through the real handler. On the graph of the
development trial (9,909 pages, 179,996 links, by the normal load) a second implementation in Python found the hidden need in the same
number of cases (133 of 400) and named the same three pages in 393; the other seven are point 3. The offline
percentages come from an experiment kept outside this repository.
