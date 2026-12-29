//! Closed lists of codes. Each code has a written form and one English wording,
//! so that the desktop and the headset say the same (ADR-2282, point 1).

use crate::CandidateError;

/// A closed list: `ALL`, `as_str`, `wording`, `Display`, `FromStr`, and serde
/// that refuses what is not in the list.
macro_rules! codes {
    ($(#[$meta:meta])* $name:ident, $what:literal {
        $($(#[$vmeta:meta])* $variant:ident = $wire:literal, $words:literal;)+
    }) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub enum $name {
            $($(#[$vmeta])* $variant,)+
        }

        impl $name {
            /// Every code, in the order of the list.
            pub const ALL: &'static [Self] = &[$(Self::$variant,)+];

            /// The written form, as in JSON.
            #[must_use]
            pub fn as_str(self) -> &'static str {
                match self { $(Self::$variant => $wire,)+ }
            }

            /// The wording to show. Words in braces, such as `{first}`, are
            /// for the reader to fill in from the question or the note.
            #[must_use]
            pub fn wording(self) -> &'static str {
                match self { $(Self::$variant => $words,)+ }
            }
        }

        impl std::fmt::Display for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(self.as_str())
            }
        }

        impl std::str::FromStr for $name {
            type Err = CandidateError;
            fn from_str(s: &str) -> Result<Self, Self::Err> {
                Self::ALL.iter().copied().find(|code| code.as_str() == s).ok_or_else(|| {
                    CandidateError::UnknownCode {
                        what: $what,
                        got: s.chars().take(40).collect(),
                        known: [$($wire),+].join(", "),
                    }
                })
            }
        }

        impl serde::Serialize for $name {
            fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                serializer.serialize_str(self.as_str())
            }
        }

        impl<'de> serde::Deserialize<'de> for $name {
            fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                <String as serde::Deserialize>::deserialize(deserializer)?
                    .parse()
                    .map_err(serde::de::Error::custom)
            }
        }
    };
}

codes! {
    /// The five kinds of candidate, (a) to (e) of ADR-2275. The written form is
    /// part of the hashed bytes, so it never changes.
    Kind, "kind of candidate" {
        /// (a) Passages that disagree about one claim.
        ConflictingEvidence = "conflicting-evidence", "Conflicting evidence";
        /// (b) A step that may be missing between two linked pages.
        MissingStep = "missing-step", "Missing step";
        /// (c) A link that is not recorded.
        MissingLink = "missing-link", "Missing link";
        /// (d) A recorded link that is unexpected.
        UnexpectedLink = "unexpected-link", "Unexpected link";
        /// (e) A chain A–B–C whose ends are not linked.
        OpenChain = "open-chain", "Open chain";
    }
}

codes! {
    /// What a person says about a candidate (ADR-2275, point 5). A verdict
    /// changes nothing in the graph.
    Verdict, "verdict" {
        /// Worth following up. It approves nothing.
        WorthPursuing = "worth-pursuing", "Worth pursuing";
        /// Known already, here or elsewhere.
        AlreadyKnown = "already-known", "Already known";
        /// The answer to the question is no.
        Wrong = "wrong", "Wrong";
        /// The evidence does not settle it.
        CannotTell = "cannot-tell", "Cannot tell";
    }
}

codes! {
    /// How a question is worded. It follows from the question
    /// ([`Question::code`](crate::Question::code)); no method chooses it.
    ///
    /// `{first}`, `{step}`, `{middle}` and `{other}` are pages of the question
    /// in their order; `{relation}` is its relation; `{subject}` and `{object}`
    /// belong to a claim.
    QuestionCode, "question code" {
        /// A conflict about a relation.
        ConflictOnRelation = "conflict-on-relation",
            "Do these pages disagree about \u{201c}{subject} {relation} {object}\u{201d}?";
        /// A conflict about a claim in words, of which only the digest is kept.
        ConflictOnText = "conflict-on-text", "Do these passages disagree?";
        /// A missing step that no page is proposed for.
        StepUnknown = "step-unknown",
            "{first} and {other} are linked by \u{201c}{relation}\u{201d}. Is there a step missing between them?";
        /// A missing step with a proposed page.
        StepProposed = "step-proposed",
            "{first} and {other} are linked by \u{201c}{relation}\u{201d}. Is {step} a missing step between them?";
        /// Two pages and no relation.
        LinkUnstated = "link-unstated", "Is something missing between {first} and {other}?";
        /// Two pages and a relation that is not recorded.
        LinkNamed = "link-named",
            "\u{201c}{relation}\u{201d} is not recorded between {first} and {other}. Should it be?";
        /// A recorded link that is in question.
        RecordedLink = "recorded-link",
            "\u{201c}{relation}\u{201d} is recorded between {first} and {other}. Does it hold?";
        /// A chain, and no relation for its ends.
        ChainUnstated = "chain-unstated",
            "{middle} is linked with {first} and with {other}. Is something missing between {first} and {other}?";
        /// A chain, and a relation asked about between its ends.
        ChainNamed = "chain-named",
            "{middle} is linked with {first} and with {other}. \u{201c}{relation}\u{201d} is not recorded between {first} and {other}. Should it be?";
    }
}

codes! {
    /// Evidence against a candidate that is no passage. `{pages}` are the pages
    /// of the note.
    CounterCode, "counter-evidence code" {
        /// What joins the ends are pages that link to very many others.
        JoinedByHubs = "joined-by-hubs",
            "What joins these pages links to very many others: {pages}.";
        /// The pages are linked already, by another relation.
        LinkedOtherwise = "linked-otherwise",
            "These pages are already linked by another relation: {pages}.";
        /// The passages rest on one source, so they are not independent.
        OneSource = "one-source", "The passages on these pages rest on one source: {pages}.";
        /// The pages may use one word for different things.
        DifferentMeaning = "different-meaning",
            "These pages may use the same word for different things: {pages}.";
        /// The passages may speak of different times or conditions.
        DifferentScope = "different-scope",
            "These pages may speak of different times or conditions: {pages}.";
    }
}

codes! {
    /// What would show that the answer to the question is no. `{pages}` are the
    /// pages of the note.
    DisproofCode, "disproof code" {
        /// A source that denies the relation.
        SourceDenies = "source-denies",
            "A reliable source that says the relation does not hold: {pages}.";
        /// The pages are about different things after all.
        MeaningsDiffer = "meanings-differ",
            "Showing that the pages use one word for different things: {pages}.";
        /// Nothing lies between the pages: the link is direct.
        LinkIsDirect = "link-is-direct",
            "Showing that nothing lies between these pages: {pages}.";
        /// The passages can both be true.
        BothCanHold = "both-can-hold", "Showing that both passages can be true: {pages}.";
        /// The recorded link has a good source.
        LinkIsSourced = "link-is-sourced",
            "A reliable source for the recorded link: {pages}.";
    }
}

codes! {
    /// A part of the evidence that is missing. Worked out from the evidence
    /// ([`Evidence::missing`](crate::Evidence::missing)), never stated by a method.
    MissingCode, "missing-part code" {
        /// No passage for it.
        NoPassageFor = "no-passage-for", "No passage for it was found.";
        /// No passage and no note against it.
        NoEvidenceAgainst = "no-evidence-against", "No evidence against it was found.";
        /// No path of recorded links.
        NoPath = "no-path", "No path of recorded links is given.";
        /// Every passage is from the corpus itself.
        NoOutsideSource = "no-outside-source", "No source outside the corpus is given.";
        /// A web address that the run held no copy of.
        UrlNotChecked = "url-not-checked", "A web source was not checked.";
        /// Nothing says what would disprove it.
        NoDisproof = "no-disproof", "What would disprove it is not stated.";
    }
}

codes! {
    /// The level of novelty of ADR-2276, point 8.
    Novelty, "novelty level" {
        /// Stated in the material.
        D0 = "D0", "Stated in the material";
        /// Reworded.
        D1 = "D1", "Reworded";
        /// Follows by logic.
        D2 = "D2", "Follows by logic";
        /// Confirmed by a source outside the corpus.
        D3 = "D3", "Confirmed by a source outside the corpus";
        /// Supported but not confirmed.
        D4 = "D4", "Supported but not confirmed";
        /// New and independently confirmed.
        D5 = "D5", "New and independently confirmed";
    }
}

codes! {
    /// Why a passage is not shown: the `status` of every
    /// [`PassageState`](crate::PassageState) but `shown`.
    PassageNotShown, "passage state" {
        /// The page has changed since the run.
        PageChanged = "page-changed",
            "This page has changed since the run, so the passage is not shown.";
        /// A web address that the run held a copy of. The server has no copy.
        CopyWithRun = "copy-with-run",
            "The run read a copy of this web page. The server has no copy, so the passage is not shown.";
        /// A web address that nobody checked.
        NotChecked = "not-checked", "This web address was not checked.";
    }
}

codes! {
    /// What is said of the simplest method when none is named: the `status` of
    /// every [`SimplestMethod`](crate::SimplestMethod) but `found`, which is
    /// shown by the method's name and version.
    SimplestUnnamed, "simplest-method state" {
        /// No simple method finds it.
        NoneFindsIt = "none-finds-it", "No simpler method finds it.";
        /// The run did not look.
        NotChecked = "not-checked", "Not checked.";
    }
}

codes! {
    /// Why a verdict was not stored: the `error` of a
    /// [`VerdictConflict`](crate::VerdictConflict).
    ConflictCode, "verdict conflict" {
        /// The evidence is not that which was judged.
        BasisChanged = "basis-changed",
            "The evidence for this question has changed since you opened it, so your verdict was not stored. This is the question as it is now. Read it again before you give a verdict.";
        /// The blind verdict is given already.
        AlreadyGiven = "already-given",
            "You have already given your first verdict on this question, perhaps in another window or in a headset. It was kept, and the one you have just chosen was not stored.";
        /// A revision without a blind verdict.
        NothingToRevise = "nothing-to-revise",
            "You have no verdict on this question any more, so there was nothing to revise. Nothing was stored.";
    }
}

/// What is shown beside everything from a made-up corpus (ADR-2279, point 7).
pub const SYNTHETIC_LABEL: &str = "Synthetic data: made-up test data";

codes! {
    /// What is said of a question that is open in a shared room (ADR-2282, point 7). No code says
    /// anything of a verdict on it, because no client can know that of another person.
    RoomCode, "room wording" {
        /// The button that tells the room.
        Show = "show", "Show in the room";
        /// The button that takes it back.
        Stop = "stop", "Stop showing it";
        /// Beside the first button.
        ShowMeans = "show-means",
            "Editors in this room are told that you have this question open, if they may see it. They are not told your verdict.";
        /// While it is shown.
        Shown = "shown",
            "You are showing the room that you have this question open. Your verdict is not shown.";
        /// Somebody else shows one. `{who}` is their name.
        TheyShow = "they-show", "{who} has a question open in the room.";
        /// Beside that, where the client has fetched as much for the room as it does in a minute.
        Unread = "unread", "It is shown in the room; open it yourself to read it.";
        /// Somebody else shows the one that is open here.
        TheySame = "they-same", "{who} has this question open too.";
        /// The button that opens the one somebody else shows.
        OpenTheirs = "open-theirs", "Open the room\u{2019}s question";
        /// Beside the verdicts, in a room.
        Recorded = "recorded", "You are in a shared room, so your verdict is recorded as given in a room.";
    }
}

codes! {
    /// Why a request about candidates was refused, as `{"error": <code>}`. A 404
    /// has no body, and a 409 on a verdict is a
    /// [`VerdictConflict`](crate::VerdictConflict).
    RefusalCode, "refusal code" {
        /// 401. The signature does not cover the body, or covers another one.
        BodyNotSigned = "body-not-signed", "The request must be signed together with its body.";
        /// 403. Only an administrator may do this.
        AdminOnly = "admin-only", "Only an administrator can do this.";
        /// 403. A paired headset signed, and this is for the person's own key alone (ADR-2233).
        OwnKeyOnly = "own-key-only",
            "This needs your own key. A headset cannot do it for you; use the desktop page.";
        /// 403. The verdict names a room that the person is not in now, or that does not admit them.
        NotInRoom = "not-in-room",
            "The server does not have you in this room now, so your verdict was not stored.";
        /// 409. A draft needs one's own latest verdict to be "worth pursuing".
        NotWorthPursuing = "not-worth-pursuing",
            "A proposal can be drafted once your own verdict is \u{201c}worth pursuing\u{201d}.";
        /// 413.
        TooLarge = "too-large", "The request is too large.";
        /// 422. The body, the room, the cursor or the limit does not have its form.
        NotUnderstood = "not-understood", "The request was not understood.";
        /// 422. Not JSON, not a bundle, or with a kind or code that is unknown.
        BundleUnreadable = "bundle-unreadable", "The bundle cannot be read.";
        /// 422. Written for another version of the layout.
        BundleSchema = "bundle-schema", "The bundle has an unknown schema version.";
        /// 422. Its content is not what was digested.
        BundleDigest = "bundle-digest", "The bundle's digest does not match its content.";
        /// 422. A candidate, a question or the list of pages breaks a rule.
        BundleInvalid = "bundle-invalid", "The bundle breaks a rule of its layout.";
        /// 422. Two different questions would share an identifier.
        BundleSharedIdentifier = "bundle-shared-identifier",
            "Two different questions would get the same identifier.";
        /// 422. The run did not read a made-up corpus.
        BundleNotSynthetic = "bundle-not-synthetic",
            "Only bundles of a made-up corpus can be loaded.";
        /// 503. The graph, the corpus, the roles or the store cannot be read now.
        Unavailable = "unavailable", "This cannot be answered now. Try again later.";
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn written_forms_that_are_hashed_or_stored() {
        let kinds: Vec<_> = Kind::ALL.iter().map(|k| k.as_str()).collect();
        assert_eq!(
            kinds,
            [
                "conflicting-evidence",
                "missing-step",
                "missing-link",
                "unexpected-link",
                "open-chain"
            ]
        );
        let verdicts: Vec<_> = Verdict::ALL.iter().map(|v| v.as_str()).collect();
        assert_eq!(
            verdicts,
            ["worth-pursuing", "already-known", "wrong", "cannot-tell"]
        );
    }

    /// Reads back every code of a list and refuses another.
    macro_rules! round_trips {
        ($($name:ident),+) => {$(
            for &code in $name::ALL {
                assert_eq!(code.as_str().parse(), Ok(code));
                let json = serde_json::to_string(&code).unwrap();
                assert_eq!(serde_json::from_str::<$name>(&json).unwrap(), code);
                assert!(!code.wording().is_empty());
            }
            assert!(serde_json::from_str::<$name>("\"no such code\"").is_err());
        )+};
    }

    #[test]
    fn every_code_reads_back() {
        round_trips!(
            Kind,
            Verdict,
            QuestionCode,
            CounterCode,
            DisproofCode,
            MissingCode,
            Novelty,
            PassageNotShown,
            SimplestUnnamed,
            ConflictCode,
            RoomCode,
            RefusalCode
        );
    }

    #[test]
    fn an_unknown_code_is_named() {
        let error = serde_json::from_str::<Kind>("\"shared-structure\"").unwrap_err();
        let text = error.to_string();
        assert!(
            text.contains(r#"unknown kind of candidate "shared-structure""#),
            "{text}"
        );
        assert!(text.contains("open-chain"), "{text}");
    }

    /// ADR-2127: what is not recorded is never called false.
    #[test]
    fn no_wording_calls_a_missing_link_false() {
        for code in QuestionCode::ALL {
            assert!(!code.wording().to_lowercase().contains("false"), "{code}");
            assert!(code.wording().ends_with('?'), "{code}");
        }
    }
}
