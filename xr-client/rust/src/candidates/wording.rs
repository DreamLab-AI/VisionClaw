//! What the page says: a question that is never cut, and its evidence as leaves to turn.
//!
//! The words are the shared crate's (`wording()` of its codes), so that the desk and the headset
//! say the same. Here they are filled in and fitted to the panel. How wide a line runs is worked
//! out from a table that errs on the wide side; `test_hud_candidates.gd` lays the longest texts
//! out with the panel's own font.

use std::collections::HashMap;

use visionclaw_candidate::{
    CandidateBlind, Claim, FindingView, PageName, PageTitle, PassageRef, PassageState, PassageView,
    Question, RefusalCode, Relation, RoomCode, SimplestMethod, Subject, VerdictView,
    SYNTHETIC_LABEL,
};

use super::room::InRoom;
use super::state::{Judged, Machine, Revealed, Said, State, Why};

/// The label of ADR-2279, point 6.
pub const EXPERIMENT: &str = "Experiment. No method has passed its test yet.";
/// The button for the whole list, beside the one for the questions about the selected page (ADR-2282,
/// point 9). The desktop has the same words (`wording.ts`).
pub const ALL_QUESTIONS: &str = "All questions";
/// The button that reads more of the list while it is narrowed. In the whole list "Next" does.
pub const MORE_QUESTIONS: &str = "More questions";
pub const NONE_ABOUT: &str = "No questions about this page.";
pub const NONE_ABOUT_SO_FAR: &str = "None of the questions read so far is about this page.";
/// Lines the page keeps for the question, at its largest text (24 px over 976 px).
pub const QUESTION_LINES: usize = 3;
pub const QUESTION_EMS: f32 = 38.0;
/// Lines the page keeps for a leaf, at the panel's smallest text (22 px over 892 px).
pub const LEAF_LINES: usize = 5;
pub const LEAF_EMS: f32 = 38.0;

/// A title in a question starts at this many characters and is shortened by [`TITLE_STEP`] until
/// the question fits, but never under [`TITLE_LEAST`], which still tells one page from another.
const TITLE_MOST: usize = 72;
const TITLE_STEP: usize = 4;
const TITLE_LEAST: usize = 10;
/// A relation in a question. Its name may have 64 characters.
const RELATION_MOST: usize = 28;
/// A title in the one line over a leaf, beside "Passage for it, 12 of 12".
const HEADING_TITLE: usize = 40;

/// One screen of the evidence, or of what was hidden.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Leaf {
    pub heading: String,
    pub text: String,
}

/// What the page has about the shared room. Empty outside one.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RoomView {
    /// The button: show the open question, take that back, or open somebody else's. "" for none.
    pub button: &'static str,
    /// What the button does, or has done.
    pub hint: &'static str,
    /// The open question is shown.
    pub shown: bool,
    /// Who else has one open.
    pub note: String,
}

/// What the page shows of the room.
pub fn room_view(machine: &Machine, room: &InRoom) -> RoomView {
    if room.room().is_none() || *machine.state() == State::Absent {
        return RoomView::default();
    }
    let open = machine.open().map(|open| &open.id);
    let shown = room.shown().is_some();
    let (button, hint) = match (shown, open) {
        (true, _) => (RoomCode::Stop, RoomCode::Shown.wording()),
        (false, Some(_)) => (RoomCode::Show, RoomCode::ShowMeans.wording()),
        (false, None) if room.theirs().is_some() && !machine.is_waiting() => (
            RoomCode::OpenTheirs,
            "Shows what speaks for and against it, and marks its pages in the graph",
        ),
        (false, None) => {
            return RoomView {
                note: room.words(None),
                ..RoomView::default()
            }
        }
    };
    RoomView {
        button: button.wording(),
        hint,
        shown,
        note: room.words(open),
    }
}

/// Everything GDScript is given.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct View {
    /// absent, unavailable, list, blind, pending, revealed or conflict.
    pub state: &'static str,
    pub label: String,
    /// "Question 3", "" without one.
    pub place: String,
    pub question: String,
    /// One line: what is under way, what went wrong, or what the wearer can do.
    pub note: String,
    pub leaves: Vec<Leaf>,
    /// The wearer's own latest verdict in its written form, or the one on its way; else "".
    pub own: &'static str,
    pub can_judge: bool,
    /// A verdict given now would be a revision, not the first.
    pub is_revision: bool,
    pub can_open: bool,
    pub can_close: bool,
    pub can_previous: bool,
    pub can_next: bool,
    pub can_ask_again: bool,
    /// The button for the questions about the selected page, beside [`ALL_QUESTIONS`]. "" for none of
    /// the two: a question is open, or no page is selected.
    pub about_button: String,
    /// The list has only those questions.
    pub is_narrowed: bool,
    /// [`MORE_QUESTIONS`], or "" where there is no such button.
    pub more_button: &'static str,
    pub can_read_more: bool,
}

/// What the page shows of `machine`.
pub fn view(machine: &Machine) -> View {
    let waiting = machine.is_waiting();
    let mut view = View {
        label: EXPERIMENT.to_string(),
        note: machine.said().map(said).unwrap_or_default().to_string(),
        can_previous: machine.has_previous(),
        can_next: machine.has_next(),
        can_judge: machine.first_verdict().is_some(),
        is_revision: machine.first_verdict() == Some(false),
        ..View::default()
    };
    let item = machine.item();
    let mut synthetic = item.is_some_and(|item| item.synthetic);
    if machine.is_visiting() {
        // Not in the list, so it has no number there.
        synthetic = false;
    } else if let Some(item) = item {
        let at = machine.at() + 1;
        view.place = match machine.about_page().filter(|_| machine.is_narrowed()) {
            Some((of, more)) => format!("Question {at} of {} about this page", counted(of, more)),
            None => format!("Question {at}"),
        };
        view.question = question(&item.question, &item.pages);
    }
    let mut open = |view: &mut View, blind: &CandidateBlind| {
        synthetic = blind.synthetic;
        view.question = question(&blind.question, &blind.pages);
        view.leaves.extend(evidence(blind));
        view.can_close = true;
    };
    let otherwise = |view: &mut View, text: &str| {
        if view.note.is_empty() {
            view.note = text.to_string();
        }
    };
    match machine.state() {
        State::Absent => {
            return View {
                state: "absent",
                ..View::default()
            }
        }
        State::Unavailable(why) => {
            view.state = "unavailable";
            view.can_ask_again = !waiting;
            view.can_close = item.is_some() || machine.is_visiting();
            view.note = match (waiting, why) {
                (true, _) => "Asking the server…",
                (_, Why::Busy) => RefusalCode::Unavailable.wording(),
                (_, Why::Lost) => "The server did not answer. Ask again to see what it has.",
                (_, Why::NotUnderstood) => {
                    "The server's answer is not one this headset understands, so it is not shown."
                }
            }
            .to_string();
        }
        State::List => {
            view.state = "list";
            view.can_open = item.is_some() && !waiting;
            view.can_ask_again = machine.is_empty() && !waiting;
            let those = machine.about_page();
            view.about_button = those.map_or(String::new(), |(of, more)| about(of, more));
            view.is_narrowed = machine.is_narrowed();
            if machine.has_more() {
                view.more_button = MORE_QUESTIONS;
                view.can_read_more = !waiting;
            }
            if waiting {
                view.note = "Asking the server…".to_string();
            } else if item.is_none() {
                match those {
                    None => otherwise(&mut view, "There is no question now."),
                    Some((_, false)) => otherwise(&mut view, NONE_ABOUT),
                    Some((_, true)) => otherwise(&mut view, NONE_ABOUT_SO_FAR),
                }
            } else {
                otherwise(&mut view, "Open it to see what speaks for and against it.");
            }
        }
        State::Blind(blind) => {
            view.state = "blind";
            open(&mut view, blind);
            otherwise(
                &mut view,
                "Who or what found it is shown after your verdict, which cannot be taken back.",
            );
        }
        State::Conflict(blind) => {
            view.state = "conflict";
            open(&mut view, blind);
        }
        State::Pending { on, verdict } => {
            view.state = "pending";
            view.own = verdict.as_str();
            match on {
                Judged::First(blind) => open(&mut view, blind),
                Judged::Again(revealed) => {
                    view.leaves = hidden_before(revealed);
                    open(&mut view, &revealed.get().candidate);
                }
            }
            view.can_close = false;
            view.note = format!("Sending: {}…", verdict.wording());
        }
        State::Revealed(revealed) => {
            view.state = "revealed";
            view.own = revealed.own().as_str();
            view.leaves = hidden_before(revealed);
            open(&mut view, &revealed.get().candidate);
            let own = format!(
                "Your verdict: {}. Press another to revise it.",
                revealed.own().wording()
            );
            otherwise(&mut view, &own);
        }
    }
    if let Some(Said::NotStored(code)) = machine.said() {
        if !view.leaves.is_empty() {
            let why = paged("Your verdict was not stored", code.wording());
            view.leaves.splice(0..0, why);
        }
    }
    if synthetic {
        view.label = format!("{SYNTHETIC_LABEL}. {EXPERIMENT}");
    }
    view
}

/// The button for the questions about the selected page.
pub fn about(of: usize, more: bool) -> String {
    format!("About this page ({})", counted(of, more))
}

/// `more`: the server has questions that were not read yet, so there may be others.
fn counted(of: usize, more: bool) -> String {
    format!("{of}{}", if more { " so far" } else { "" })
}

/// Why there may be fewer rings in the graph than pages in the question.
pub fn marked(marked: usize, of: usize) -> String {
    match (marked, of) {
        (_, 0) => String::new(),
        (0, _) => "None of its pages is shown in the graph now.".to_string(),
        _ => format!("Ringed in the graph: {marked} of its {of} pages."),
    }
}

fn said(said: Said) -> &'static str {
    match said {
        Said::Gone => "That question is no longer available.",
        // Too long for the note: it has a leaf of its own, the first.
        Said::NotStored(_) => "",
        Said::Refused => "The server refused this. Nothing was stored.",
        Said::RefusedAs(code) => code.wording(),
        Said::NoMoreNow => "No more questions can be fetched now.",
        Said::NoneOfThese => "None of the questions read just now is about this page.",
    }
}

// --- the question ----------------------------------------------------------------------

/// The question in words. Titles are shortened until it fits, so its end is never cut off.
pub fn question(asked: &Question, titles: &[PageTitle]) -> String {
    let mut most = TITLE_MOST;
    loop {
        let text = worded(asked, titles, most);
        if most <= TITLE_LEAST || question_lines(&text) <= QUESTION_LINES {
            return text;
        }
        most -= TITLE_STEP;
    }
}

/// Lines a question takes on the panel, at most.
pub fn question_lines(text: &str) -> usize {
    broken(text, QUESTION_EMS).len()
}

fn worded(asked: &Question, titles: &[PageTitle], most: usize) -> String {
    let name = |page: &PageName| short(title(page, titles), most);
    let pages = asked.pages();
    let mut words: HashMap<&str, String> = HashMap::new();
    words.insert("first", name(&pages[0]));
    words.insert("other", name(&pages[pages.len() - 1]));
    if let [_, between, _] = pages {
        words.insert("step", name(between));
        words.insert("middle", name(between));
    }
    match asked.subject() {
        Subject::Relation(relation) => {
            words.insert("relation", relation_words(relation));
        }
        Subject::Claim(Claim::Relation {
            subject,
            relation,
            object,
        }) => {
            words.insert("subject", name(subject));
            words.insert("relation", relation_words(relation));
            words.insert("object", name(object));
        }
        Subject::Claim(Claim::Text { .. }) => {}
    }
    fill(asked.code().wording(), &words)
}

fn relation_words(relation: &Relation) -> String {
    short(relation.name(), RELATION_MOST)
}

/// Fills `{word}` in a wording. One pass, so a title with braces in it is left alone.
fn fill(wording: &str, words: &HashMap<&str, String>) -> String {
    let mut out = String::new();
    let mut rest = wording;
    while let Some((before, after)) = rest.split_once('{') {
        out.push_str(before);
        let (word, after) = after.split_once('}').unwrap_or((after, ""));
        out.push_str(words.get(word).map_or("…", String::as_str));
        rest = after;
    }
    out + rest
}

fn title<'a>(page: &'a PageName, titles: &'a [PageTitle]) -> &'a str {
    let known = titles.iter().find(|t| t.page == *page);
    known
        .map(|t| t.title.trim())
        .filter(|t| !t.is_empty())
        .unwrap_or(page.as_str())
}

/// At most `most` characters, on one line, with "…" for what is left out.
fn short(text: &str, most: usize) -> String {
    let one_line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if one_line.chars().count() <= most {
        return one_line;
    }
    let kept: String = one_line.chars().take(most.saturating_sub(1)).collect();
    kept.trim_end().to_string() + "…"
}

// --- the leaves ------------------------------------------------------------------------

/// What speaks for and against, and what is missing. No method, no score, no verdict.
fn evidence(blind: &CandidateBlind) -> Vec<Leaf> {
    let titles = &blind.pages;
    let names = |pages: &[PageName]| {
        let names: Vec<_> = pages
            .iter()
            .map(|p| short(title(p, titles), TITLE_MOST))
            .collect();
        HashMap::from([("pages", names.join(", "))])
    };
    let mut leaves = Vec::new();
    for (what, passages) in [
        ("Passage for it", &blind.passages_for),
        ("Passage against it", &blind.passages_against),
    ] {
        for (i, view) in passages.iter().enumerate() {
            let (from, text) = passage(view, titles);
            let heading = format!("{what}, {} of {}{from}", i + 1, passages.len());
            leaves.extend(paged(&heading, &text));
        }
    }
    let against = blind.counter.iter();
    let against: Vec<_> = against
        .map(|n| fill(n.code.wording(), &names(&n.pages)))
        .collect();
    leaves.extend(paged("Also against it", &against.join("\n")));
    let disproof = blind.disproof.iter();
    let disproof: Vec<_> = disproof
        .map(|n| fill(n.code.wording(), &names(&n.pages)))
        .collect();
    leaves.extend(paged("What would disprove it", &disproof.join("\n")));
    let paths = blind.paths.iter().map(|path| {
        let links = path.links().iter().map(|link| {
            let name = |page| short(title(page, titles), HEADING_TITLE);
            let relation = link.relation.as_str();
            format!("{} · {relation} · {}", name(&link.from), name(&link.to))
        });
        links.collect::<Vec<_>>().join("\n")
    });
    let paths: Vec<_> = paths.collect();
    for (i, path) in paths.iter().enumerate() {
        let heading = format!("Recorded links that led here, {} of {}", i + 1, paths.len());
        leaves.extend(paged(&heading, path));
    }
    let missing: Vec<_> = blind.missing.iter().map(|m| m.wording()).collect();
    leaves.extend(paged("What is missing", &missing.join("\n")));
    let pages: Vec<_> = blind.pages.iter().map(|p| title(&p.page, titles)).collect();
    leaves.extend(paged("Pages named here", &pages.join("\n")));
    leaves
}

/// Where a passage is from, for the heading, and its text or why there is none.
fn passage(view: &PassageView, titles: &[PageTitle]) -> (String, String) {
    let from = match &view.reference {
        PassageRef::Page { page, .. } => {
            format!(" · {}", short(title(page, titles), HEADING_TITLE))
        }
        PassageRef::Url { .. } => " · a web source".to_string(),
    };
    let address = match &view.reference {
        PassageRef::Url { url, .. } => format!("\n{}", url.as_str()),
        PassageRef::Page { .. } => String::new(),
    };
    let text = match &view.state {
        PassageState::Shown { text } => text.trim().to_string(),
        state => {
            let why = state.not_shown().map_or("", |code| code.wording());
            format!("{why}{address}")
        }
    };
    (from, text)
}

/// What was hidden before the wearer's verdict, in brief.
fn hidden_before(revealed: &Revealed) -> Vec<Leaf> {
    let reply = revealed.get();
    let mut verdicts: Vec<_> = reply.verdicts.iter().map(verdict).collect();
    if reply.verdict_removed {
        verdicts.push("A verdict was erased by the person who gave it.".to_string());
    }
    let mut leaves = paged("Verdicts", &verdicts.join("\n"));
    let of = reply.findings.len();
    for (i, found) in reply.findings.iter().enumerate() {
        let heading = if of > 1 {
            format!("How it was found, {} of {of}", i + 1)
        } else {
            "How it was found".to_string()
        };
        leaves.extend(paged(&heading, &finding(found)));
    }
    leaves
}

fn verdict(view: &VerdictView) -> String {
    let who = if view.own { "You" } else { "Somebody else" };
    let mut line = format!("{who}: {}", view.verdict.wording());
    for (is_so, words) in [
        (view.revision, "a revision, after seeing this"),
        (view.in_room, "given in a shared room"),
        (view.stale, "a page or passage has changed since"),
    ] {
        if is_so {
            line = format!("{line}, {words}");
        }
    }
    line + "."
}

fn finding(view: &FindingView) -> String {
    let found = &view.finding;
    let mut said = vec![format!(
        "Method {} {}, run {}. Score {}.",
        view.method.name.as_str(),
        view.method.version.as_str(),
        view.generation.as_str(),
        number(found.score)
    )];
    said.push(match &found.simplest {
        SimplestMethod::Found { method } => format!(
            "Simplest method that also finds it: {} {}.",
            method.name.as_str(),
            method.version.as_str()
        ),
        other => {
            let state = other.unnamed().map_or("", |code| code.wording());
            format!("Simplest method that also finds it: {state}")
        }
    });
    said.push(match &found.comparison {
        None => "The method was not compared with a simpler one.".to_string(),
        Some(c) => format!(
            "Against {} {}, {} reviewed of each: difference {} (from {} to {}).",
            c.against.name.as_str(),
            c.against.version.as_str(),
            c.reviewed,
            number(c.gain),
            number(c.low),
            number(c.high)
        ),
    });
    said.push(match found.novelty {
        None => "How new it is was not judged.".to_string(),
        Some(level) => format!("How new it is: {}.", level.wording()),
    });
    said.join("\n")
}

/// Three decimals say more than a verdict needs; noughts at the end say nothing.
fn number(n: f64) -> String {
    let text = format!("{n:.3}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    if text == "-0" { "0" } else { text }.to_string()
}

// --- fitting ---------------------------------------------------------------------------

/// `text` in leaves of [`LEAF_LINES`] lines under one heading; none for no text.
fn paged(heading: &str, text: &str) -> Vec<Leaf> {
    let lines = broken(text, LEAF_EMS);
    let leaves = lines.chunks(LEAF_LINES).enumerate().map(|(i, lines)| Leaf {
        heading: if i == 0 {
            heading.to_string()
        } else {
            format!("{heading}, continued")
        },
        text: lines.join("\n"),
    });
    leaves.collect()
}

/// Breaks `text` between words into lines of at most `ems`, and a word that is longer than a line
/// inside it. Empty lines go.
fn broken(text: &str, ems: f32) -> Vec<String> {
    let mut out = Vec::new();
    for given in text.lines() {
        let (mut line, mut wide) = (String::new(), 0.0);
        for word in given.split_whitespace() {
            let width: f32 = word.chars().map(em).sum();
            if !line.is_empty() && wide + em(' ') + width > ems {
                out.push(std::mem::take(&mut line));
                wide = 0.0;
            }
            if !line.is_empty() {
                line.push(' ');
                wide += em(' ');
            }
            for c in word.chars() {
                if wide + em(c) > ems {
                    out.push(std::mem::take(&mut line));
                    wide = 0.0;
                }
                line.push(c);
                wide += em(c);
            }
        }
        if !line.is_empty() {
            out.push(line);
        }
    }
    out
}

/// The width of a letter as a share of the text's size, on the wide side for the panel's font.
fn em(c: char) -> f32 {
    match c {
        ' ' | '.' | ',' | ':' | ';' | '\'' | '!' | '|' | 'i' | 'j' | 'l' | 'I' => 0.3,
        'f' | 'r' | 't' | '(' | ')' | '-' | '/' => 0.42,
        'm' | 'w' | 'M' | 'W' | '%' | '@' | '…' => 0.95,
        c if c.is_ascii_uppercase() => 0.75,
        c if (c as u32) < 0x2E80 => 0.62,
        // Chinese, Japanese and Korean letters, and pictures, fill the square.
        _ => 1.05,
    }
}
