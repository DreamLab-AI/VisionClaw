//! What a wearer may say, and which node a spoken name means (ADR-2262).
//!
//! A fixed grammar over the whole utterance: it is one of these sentences or it is
//! nothing. Every command only moves the wearer or changes what they alone see. The
//! names are looked up among the labels this headset was sent, which the server has
//! already cut down to what its user may see; nothing is asked of the server.

// gdext's #[godot_api] expands to closures returning its own CallError
// (176 bytes); that generated code is outside this crate's control.
#![allow(clippy::result_large_err)]

/// One thing a wearer may ask for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// Find the node of this name and go to it.
    Find(String),
    /// One of the names offered, counted from 1.
    Choose(usize),
    /// Put the choice away.
    Dismiss,
    OpenDocument,
    ClearSelection,
    /// The panel's "Fit view".
    FitView,
    /// The panel's "Back".
    GoBack,
    /// Close the microphone. It cannot be opened by voice: nothing would hear it.
    Mute,
    ShowLabels(bool),
    /// Show or hide one of [`POPULATIONS`], by its key.
    Show(&'static str, bool),
    /// Bring the panel, open at one of [`PLACES`], by its key.
    Place(&'static str),
    NextVolume,
    /// The volume at this place in the list the grammar was given.
    Volume(usize),
    Help,
}

/// The most names offered to choose from.
pub const MAX_CHOICES: usize = 5;

/// What can be shown and hidden: what is said, and the key `voice_control.gd` knows it by.
pub const POPULATIONS: [(&str, &str); 4] = [
    ("knowledge", "knowledge"),
    ("ontology", "ontology"),
    ("agents", "agent"),
    ("memory", "memory"),
];

/// The panel's places and pages that can be called by name: what is said, and the id
/// `hud_ia.gd` knows it by.
pub const PLACES: [(&str, &str); 12] = [
    ("agents", "agents"),
    ("room", "room"),
    ("legend", "legend"),
    ("boxes", "boxes"),
    ("colours", "colours"),
    ("colors", "colours"),
    ("memory", "memory"),
    ("query", "query"),
    ("layout", "arrange"),
    ("forces", "forces"),
    ("settings", "comfort"),
    ("server", "server"),
];

/// What the help lists: what to say, and what it does.
pub const PHRASES: [(&str, &str); 12] = [
    (
        "Go to …  or  Find …",
        "find a node by its name and go to it",
    ),
    ("One … five", "choose from the names offered"),
    ("Go back", "undo the last move"),
    ("Fit view", "bring the whole box back into view"),
    (
        "Show …  or  Hide …",
        "knowledge, ontology, agents, memory, labels",
    ),
    ("Open page", "read the selected node's page"),
    ("Clear selection", "let go of the selected node"),
    ("Next box", "look at the next box"),
    ("Switch to …", "look at a box by its name"),
    ("Agents, room, legend …", "open that place on the panel"),
    ("Mute", "mic on becomes muted"),
    ("Help", "show this list"),
];

const NUMBERS: [&str; 21] = [
    "zero",
    "one",
    "two",
    "three",
    "four",
    "five",
    "six",
    "seven",
    "eight",
    "nine",
    "ten",
    "eleven",
    "twelve",
    "thirteen",
    "fourteen",
    "fifteen",
    "sixteen",
    "seventeen",
    "eighteen",
    "nineteen",
    "twenty",
];
const ORDINALS: [&str; MAX_CHOICES] = ["first", "second", "third", "fourth", "fifth"];
/// Said without meaning anything, before or after a command.
const FILLERS: [&str; 7] = ["um", "uh", "er", "erm", "please", "okay", "ok"];
/// Longer than any name worth saying: a recogniser that ran on.
const MAX_NAME_WORDS: usize = 10;

/// The words of a name or an utterance: lower case, without punctuation, numbers as
/// digits, and `CamelCase`, `snake_case` and `kebab-case` taken apart.
pub fn words(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut word = String::new();
    let mut before = ' ';
    for c in text.chars() {
        // An apostrophe joins: "Hall's" is one word, said and written.
        if matches!(c, '\'' | '’') {
            continue;
        }
        let new_word = c.is_uppercase() && before.is_lowercase()
            || c.is_numeric() != before.is_numeric() && before.is_alphanumeric();
        if (new_word || !c.is_alphanumeric()) && !word.is_empty() {
            out.push(std::mem::take(&mut word));
        }
        if c.is_alphanumeric() {
            word.extend(c.to_lowercase());
        }
        before = c;
    }
    if !word.is_empty() {
        out.push(word);
    }
    for w in &mut out {
        if let Some(n) = NUMBERS.iter().position(|n| n == w) {
            *w = n.to_string();
        }
    }
    out
}

/// The command `text` is, or `None`. `volumes` are the names of the volumes in view;
/// `choosing` is whether names are on offer, for only then is a number a command.
pub fn parse(text: &str, volumes: &[String], choosing: bool) -> Option<Command> {
    let said = words(text);
    let mut said: &[String] = &said;
    while let Some((_, rest)) = said.split_first().filter(|(w, _)| filler(w)) {
        said = rest;
    }
    while let Some((_, rest)) = said.split_last().filter(|(w, _)| filler(w)) {
        said = rest;
    }
    let said: Vec<&str> = said.iter().map(String::as_str).collect();

    if choosing {
        if let Some(n) = choice(&said) {
            return Some(Command::Choose(n));
        }
        if matches!(
            said[..],
            ["cancel"] | ["never", "mind"] | ["none", "of", "them"]
        ) {
            return Some(Command::Dismiss);
        }
    }
    match said[..] {
        ["help"] | ["what", "can", "i", "say"] => return Some(Command::Help),
        ["open", "document" | "page"] | ["open", "the" | "its", "document" | "page"] => {
            return Some(Command::OpenDocument)
        }
        ["clear", "selection"] | ["clear", "the", "selection"] | ["deselect"] => {
            return Some(Command::ClearSelection)
        }
        ["fit" | "reset", "view"] | ["fit" | "reset", "the", "view"] => {
            return Some(Command::FitView)
        }
        ["back"] | ["go", "back"] => return Some(Command::GoBack),
        ["mute"] | ["mute", "microphone"] | ["mute", "the", "microphone"] => {
            return Some(Command::Mute)
        }
        ["show", "labels"] | ["show", "the", "labels"] => return Some(Command::ShowLabels(true)),
        ["hide", "labels"] | ["hide", "the", "labels"] => return Some(Command::ShowLabels(false)),
        ["next", "volume" | "box"] | ["switch", "volume"] => return Some(Command::NextVolume),
        ["show", what] | ["show", "the", what] => {
            return keyed(&POPULATIONS, what).map(|key| Command::Show(key, true))
        }
        ["hide", what] | ["hide", "the", what] => {
            return keyed(&POPULATIONS, what).map(|key| Command::Show(key, false))
        }
        [name] | ["open", name] | ["open", "the", name] => {
            return keyed(&PLACES, name).map(Command::Place)
        }
        _ => {}
    }
    if let ["switch", "to", rest @ ..] = &said[..] {
        // Only a volume is switched to; a node of that name is gone to.
        let rest = match rest {
            ["the", name @ ..] => name,
            name => name,
        };
        let rest = match rest {
            [name @ .., "volume" | "box"] => name,
            name => name,
        };
        if rest == ["next"] {
            return Some(Command::NextVolume);
        }
        return volumes
            .iter()
            .position(|v| !rest.is_empty() && words(v) == rest)
            .map(Command::Volume);
    }
    let name = match &said[..] {
        ["go", "to", name @ ..] | ["goto" | "find", name @ ..] => name,
        _ => return None,
    };
    (!name.is_empty() && name.len() <= MAX_NAME_WORDS).then(|| Command::Find(name.join(" ")))
}

fn keyed(names: &[(&str, &'static str)], said: &str) -> Option<&'static str> {
    names.iter().find(|(n, _)| *n == said).map(|(_, key)| *key)
}

fn filler(word: &str) -> bool {
    FILLERS.contains(&word)
}

fn choice(said: &[&str]) -> Option<usize> {
    let said = match said {
        ["number" | "choose", n] => *n,
        ["the", n, "1"] | ["the", n] => *n,
        // `words` has made the last word a digit.
        [n, "1"] if ORDINALS.contains(n) => *n,
        [n] => *n,
        _ => return None,
    };
    let n = match ORDINALS.iter().position(|o| *o == said) {
        Some(i) => i + 1,
        None => said.parse().ok()?,
    };
    (1..=MAX_CHOICES).contains(&n).then_some(n)
}

/// How well a label answers to a spoken name, the best first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Fit {
    /// The same words, however they are spaced.
    Same,
    /// The label begins with what was said.
    Begins,
    /// Every word said is in the label.
    Holds,
    /// Nearly the same words: a recogniser's mishearing. Only ever offered.
    Near,
}

/// A spoken name, made ready to be held against many labels.
pub struct SpokenName {
    words: Vec<String>,
    joined: String,
}

impl SpokenName {
    /// `None` when nothing is left of it.
    pub fn new(name: &str) -> Option<Self> {
        let words = words(name);
        let joined = words.concat();
        (!joined.is_empty()).then_some(Self { words, joined })
    }

    pub fn fit(&self, label: &str) -> Option<Fit> {
        let label = words(label);
        if label.is_empty() {
            return None;
        }
        let joined = label.concat();
        if joined == self.joined {
            return Some(Fit::Same);
        }
        if label.starts_with(&self.words) {
            return Some(Fit::Begins);
        }
        if self.words.iter().all(|w| label.contains(w)) {
            return Some(Fit::Holds);
        }
        near(&self.joined, &joined).then_some(Fit::Near)
    }
}

/// Whether two names differ by no more than a letter in five, up to three.
fn near(a: &str, b: &str) -> bool {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let allowed = (a.len().min(b.len()) / 5).min(3);
    if allowed == 0 || a.len().abs_diff(b.len()) > allowed {
        return false;
    }
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.iter().enumerate() {
        let mut diagonal = row[0];
        row[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let changed = diagonal + usize::from(ca != cb);
            diagonal = row[j + 1];
            row[j + 1] = changed.min(diagonal + 1).min(row[j] + 1);
        }
    }
    row[b.len()] <= allowed
}

/// What came of looking a name up.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Found {
    /// The best first, at most [`MAX_CHOICES`].
    pub ids: Vec<u32>,
    /// How many there were in all.
    pub total: usize,
    /// Whether the first is meant without asking.
    pub sure: bool,
}

/// A name said as "the violet gate" or "the node violet gate", without the ornament.
fn without_article(mut words: Vec<String>) -> Option<SpokenName> {
    let before = words.len();
    for ornament in ["the", "node"] {
        if words.len() > 1 && words[0] == ornament {
            words.remove(0);
        }
    }
    (words.len() < before).then(|| SpokenName {
        joined: words.concat(),
        words,
    })
}

/// Pick from `labels` (id, label, weight) those that answer to `name`. One whose
/// name is exactly what was said is sure, and so is an only match that holds every word;
/// two of the same name are not, and a mishearing never is.
pub fn find<'a>(name: &str, labels: impl Iterator<Item = (u32, &'a str, f32)>) -> Found {
    let Some(name) = SpokenName::new(name) else {
        return Found::default();
    };
    let without = without_article(name.words.clone());
    let mut hits: Vec<(Fit, f32, u32)> = labels
        .filter_map(|(id, label, weight)| {
            let plain = name.fit(label);
            let other = without.as_ref().and_then(|w| w.fit(label));
            // `None` sorts before every fit, so it is left out of the comparison.
            Some((plain.into_iter().chain(other).min()?, weight, id))
        })
        .collect();
    hits.sort_by(|a, b| a.0.cmp(&b.0).then(b.1.total_cmp(&a.1)).then(a.2.cmp(&b.2)));
    // Guesses are worth showing only when nothing answered.
    if hits.first().is_some_and(|h| h.0 != Fit::Near) {
        hits.retain(|h| h.0 != Fit::Near);
    }
    let same = hits.iter().filter(|h| h.0 == Fit::Same).count();
    Found {
        sure: same == 1 || (hits.len() == 1 && hits[0].0 != Fit::Near),
        total: hits.len(),
        ids: hits.iter().take(MAX_CHOICES).map(|h| h.2).collect(),
    }
}

#[cfg(not(test))]
mod glue {
    use super::*;
    use godot::prelude::*;

    /// The grammar, for `voice_control.gd`.
    #[derive(GodotClass)]
    #[class(no_init, base=RefCounted)]
    pub struct VoiceGrammar {}

    #[godot_api]
    impl VoiceGrammar {
        /// `{kind, name | index | on}`; empty when `text` is no command.
        #[func]
        fn parse(text: GString, volumes: PackedStringArray, choosing: bool) -> Dictionary {
            let volumes: Vec<String> = volumes.as_slice().iter().map(GString::to_string).collect();
            let Some(command) = super::parse(&text.to_string(), &volumes, choosing) else {
                return Dictionary::new();
            };
            let index = |n: usize| n as i64;
            match command {
                Command::Find(name) => dict! {"kind": "find", "name": name},
                Command::Choose(n) => dict! {"kind": "choose", "index": index(n - 1)},
                Command::Dismiss => dict! {"kind": "dismiss"},
                Command::OpenDocument => dict! {"kind": "open_document"},
                Command::ClearSelection => dict! {"kind": "clear_selection"},
                Command::FitView => dict! {"kind": "fit_view"},
                Command::GoBack => dict! {"kind": "back"},
                Command::Mute => dict! {"kind": "mute"},
                Command::Show(key, on) => dict! {"kind": "show", "what": key, "on": on},
                Command::Place(id) => dict! {"kind": "place", "page": id},
                Command::ShowLabels(on) => dict! {"kind": "labels", "on": on},
                Command::NextVolume => dict! {"kind": "next_volume"},
                Command::Volume(n) => dict! {"kind": "volume", "index": index(n)},
                Command::Help => dict! {"kind": "help"},
            }
        }

        /// What can be said, as pairs of what to say and what it does.
        #[func]
        fn phrases() -> Array<PackedStringArray> {
            PHRASES
                .iter()
                .map(|(say, does)| PackedStringArray::from(&[(*say).into(), (*does).into()]))
                .collect()
        }

        /// Every sentence that shows or hides something or opens a place. A test says each of
        /// them over a connection without encryption, one added later too.
        #[func]
        fn shows_and_places() -> PackedStringArray {
            POPULATIONS
                .iter()
                .map(|(name, _)| *name)
                .chain(["labels"])
                .flat_map(|name| [format!("show {name}"), format!("hide {name}")])
                .chain(PLACES.iter().map(|(name, _)| name.to_string()))
                .map(|say| GString::from(&say))
                .collect()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn volumes() -> Vec<String> {
        ["Knowledge", "Ontology", "Agents", "Code"]
            .map(String::from)
            .to_vec()
    }

    fn said(text: &str) -> Option<Command> {
        parse(text, &volumes(), false)
    }

    #[test]
    fn every_sentence_of_the_grammar_is_understood_as_a_recogniser_writes_it() {
        use Command::*;
        for (text, want) in [
            ("Go to Ion Traps.", Find("ion traps".into())),
            ("um, find Hall's zones please", Find("halls zones".into())),
            ("Find chapter three", Find("chapter 3".into())),
            ("Open document.", OpenDocument),
            ("open its document", OpenDocument),
            ("Clear the selection.", ClearSelection),
            ("Reset view", FitView),
            ("Fit the view.", FitView),
            ("Back.", GoBack),
            ("Go back", GoBack),
            ("Mute.", Mute),
            ("Show agents", Show("agent", true)),
            ("Hide the ontology.", Show("ontology", false)),
            ("Show memory", Show("memory", true)),
            ("Agents.", Place("agents")),
            ("Open the legend", Place("legend")),
            ("Settings", Place("comfort")),
            ("Open page", OpenDocument),
            ("Next box", NextVolume),
            ("Switch to the ontology box", Volume(1)),
            ("Show labels!", ShowLabels(true)),
            ("Hide the labels", ShowLabels(false)),
            ("Next volume.", NextVolume),
            ("Switch to the ontology volume", Volume(1)),
            ("Switch to code.", Volume(3)),
            ("Help.", Help),
            ("What can I say?", Help),
        ] {
            assert_eq!(said(text), Some(want), "{text}");
        }
    }

    #[test]
    fn near_misses_and_noise_are_nothing() {
        for text in [
            "",
            "   ",
            "...",
            "um",
            "please",
            "go",
            "go to",
            "find",
            "don't go to ion traps",
            "do not find it",
            "I will go to ion traps",
            "open",
            "open documents and delete them",
            "show label",
            "labels",
            "hide",
            "clear",
            "reset",
            "reset layout",
            "show",
            "show people",
            "hide everything",
            "open everything",
            "unmute",
            "back to the start",
            "reset the view and then help",
            "help me",
            "helped",
            "switch",
            "switch to",
            "switch to the",
            "switch to nonsense",
            "volume",
            "one",
            "number two",
            "cancel",
            "the the the the",
            "I said reset view yesterday",
            "can you show labels for me",
            "she told me to open document nine",
            "we should hide labels and then talk",
            "is there a next volume after this",
            "he asked what can I say about it",
            "please do not clear selection",
            "then switch to ontology",
        ] {
            assert_eq!(said(text), None, "{text}");
        }
        let ran_on = format!("find {}", "word ".repeat(40));
        assert_eq!(said(&ran_on), None);
    }

    /// What the hard limits forbid has no sentence here.
    #[test]
    fn nothing_that_writes_decides_or_commands_an_agent_can_be_said() {
        for text in [
            "approve",
            "approve it",
            "deny",
            "sign",
            "sign it",
            "delete the node",
            "pin this node",
            "make me an admin",
            "spawn a researcher agent",
            "stop the swarm",
            "run the weekly report",
            "tell the agent to stop",
            "unmute",
            "unpin all",
            "join the room",
            "dim the hologram",
            "reset the layout",
        ] {
            assert_eq!(said(text), None, "{text}");
            assert_eq!(parse(text, &volumes(), true), None, "{text}");
        }
    }

    #[test]
    fn a_number_is_a_command_only_while_names_are_on_offer() {
        for (text, n) in [
            ("One.", 1),
            ("2", 2),
            ("number three", 3),
            ("the fourth one", 4),
            ("Second one", 2),
            ("the first", 1),
        ] {
            assert_eq!(said(text), None, "{text}");
            let got = parse(text, &volumes(), true);
            assert_eq!(got, Some(Command::Choose(n)), "{text}");
        }
        for text in ["six", "zero", "one two", "twenty"] {
            assert_eq!(parse(text, &volumes(), true), None, "{text}");
        }
        assert_eq!(
            parse("Never mind.", &volumes(), true),
            Some(Command::Dismiss)
        );
        // Everything else can still be said.
        assert_eq!(parse("help", &volumes(), true), Some(Command::Help));
    }

    fn look(name: &str, labels: &[&str]) -> Found {
        find(
            name,
            labels
                .iter()
                .enumerate()
                .map(|(i, l)| (i as u32, *l, 1.0 / (i + 1) as f32)),
        )
    }

    #[test]
    fn a_name_is_found_however_it_is_written() {
        for label in [
            "Ion Traps",
            "ion_traps",
            "ion-traps",
            "IonTraps",
            "IONTRAPS",
        ] {
            let got = look("ion traps", &["Something Else", label]);
            assert_eq!((got.ids, got.sure), (vec![1], true), "{label}");
        }
        assert!(look("the ion traps", &["Ion Traps"]).sure);
        assert!(look("the node ion traps", &["Ion Traps"]).sure);
        assert!(look("the wire", &["The Wire", "Wire"]).ids == [0, 1]);
        assert!(look("chapter 3", &["Chapter Three"]).sure);
        assert!(look("halls zones", &["Hall’s Zones"]).sure);
    }

    #[test]
    fn several_matches_are_offered_and_an_exact_one_is_not_put_in_question() {
        let labels = ["Agent Swarm", "Agent", "The Agent Registry", "Swarm"];
        let one = look("agent", &labels);
        assert_eq!((one.ids[0], one.sure), (1, true));
        let some = look("swarm agent", &["Agent Swarm", "Agent Swarm Notes"]);
        assert_eq!((some.ids, some.sure), (vec![0, 1], false));
        // Two nodes of one name.
        let twins = look("agent", &["Agent", "agent"]);
        assert_eq!((twins.ids, twins.sure), (vec![0, 1], false));
        let many: Vec<String> = (0..9).map(|i| format!("Agent {i}")).collect();
        let many: Vec<&str> = many.iter().map(String::as_str).collect();
        let got = look("agent", &many);
        assert_eq!((got.ids.len(), got.total, got.sure), (5, 9, false));
    }

    #[test]
    fn a_mishearing_is_offered_and_never_followed() {
        let got = look("violent gate", &["Violet Gate", "Harbour"]);
        assert_eq!((got.ids, got.sure), (vec![0], false));
        // Short names are not guessed at, and neither is anything far off.
        for (name, label) in [
            ("cat", "Car"),
            ("ion", "Iona Trap"),
            ("violent great", "Harbour"),
        ] {
            assert_eq!(look(name, &[label]), Found::default(), "{name}");
        }
        assert_eq!(look("anything", &["", "…"]), Found::default());
        assert_eq!(look("…", &["Agent"]), Found::default());
    }
}
