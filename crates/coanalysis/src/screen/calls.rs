//! One request for every call, and what comes back (`PROTOCOL-MODEL-SCREEN.md`
//! sections 5 and 9).
//!
//! A request holds the frozen prompt and one item, and nothing else: no number of a
//! pair, no arm and no pass. The kit does not speak to any provider. It writes request
//! files, and reads answer files that [`super::runner`] wrote.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use rand::seq::SliceRandom;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::draw::{Key, Shown};
use super::shown::Side;
use super::Error;
use crate::hex;
use crate::names::fold_tokens;
use crate::seeds::Seeds;

/// The prompt of the full pass and of the second asking.
pub const FULL: &str = include_str!("prompts/full.txt");
/// The second wording.
pub const REWORDED: &str = include_str!("prompts/reworded.txt");
/// The prompt of the pass by titles.
pub const TITLES: &str = include_str!("prompts/titles.txt");
/// Fewest words of a quote, folded.
pub const LEAST_QUOTE: usize = 4;

/// A model that is asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Model {
    /// Claude Opus.
    Opus,
    /// Claude Sonnet.
    Sonnet,
}

impl Model {
    /// Both.
    pub const ALL: [Self; 2] = [Self::Opus, Self::Sonnet];

    /// The exact id that is asked for and must answer.
    #[must_use]
    pub fn id(self) -> &'static str {
        match self {
            Self::Opus => "claude-opus-5-6",
            Self::Sonnet => "claude-sonnet-5-6",
        }
    }
}

/// Why a pair is asked about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Pass {
    /// Every pair, with the texts.
    Full,
    /// By title and domain alone.
    Titles,
    /// Some pairs once more, with the sides swapped.
    Again,
    /// The same pairs once more as they were: the same request again.
    SameOrder,
    /// The same pairs with the second wording.
    Reworded,
}

impl Pass {
    /// The three ways in which a pair is asked about again. Only the first is a gate.
    pub const REPEATS: [Self; 3] = [Self::Again, Self::SameOrder, Self::Reworded];

    /// The frozen prompt.
    #[must_use]
    pub fn prompt(self) -> &'static str {
        match self {
            Self::Full | Self::Again | Self::SameOrder => FULL,
            Self::Titles => TITLES,
            Self::Reworded => REWORDED,
        }
    }
}

/// SHA-256 of each prompt, for the freeze.
#[must_use]
pub fn prompt_digests() -> BTreeMap<String, String> {
    [("full", FULL), ("reworded", REWORDED), ("titles", TITLES)]
        .map(|(name, text)| (name.to_owned(), hex(&Sha256::digest(text))))
        .into()
}

/// One call. Private: it says which pair and pass a request belongs to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Call {
    /// The model.
    pub model: Model,
    /// The name of its files. Names follow a random order.
    pub name: String,
    /// The pass.
    pub pass: Pass,
    /// The number of the pair.
    pub pair: usize,
}

/// Every call of a list, in random order for each model.
#[must_use]
pub fn calls(key: &[Key], seeds: &Seeds) -> Vec<Call> {
    let mut all = Vec::new();
    for (at, model) in Model::ALL.into_iter().enumerate() {
        let mut of: Vec<(Pass, usize)> = Vec::new();
        for item in key {
            // By titles for every arm: pages that share neighbours have similar texts, so
            // no method is free of the bias that this pass bounds.
            of.extend([Pass::Full, Pass::Titles].map(|pass| (pass, item.number)));
            if item.repeated {
                of.extend(Pass::REPEATS.map(|pass| (pass, item.number)));
            }
        }
        of.shuffle(&mut seeds.indexed("screen/calls", at as u64));
        all.extend(of.into_iter().enumerate().map(|(i, (pass, pair))| Call {
            model,
            name: format!("{:04}", i + 1),
            pass,
            pair,
        }));
    }
    all
}

/// What a model is given.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    /// The system prompt.
    pub prompt: String,
    /// The message.
    pub item: String,
}

/// The two sides of a pair in the order in which a pass shows them.
#[must_use]
pub fn sides(pass: Pass, pair: &Shown) -> [&Side; 2] {
    if pass == Pass::Again {
        [&pair.b, &pair.a]
    } else {
        [&pair.a, &pair.b]
    }
}

impl Request {
    /// The request of a pass about a pair.
    #[must_use]
    pub fn new(pass: Pass, pair: &Shown) -> Self {
        let mut item = String::new();
        for (name, side) in ["A", "B"].iter().zip(sides(pass, pair)) {
            item.push_str(&format!(
                "=== PAGE {name} ===\nTitle: {}\nDomain: {}\n",
                side.title, side.domain
            ));
            if pass != Pass::Titles {
                item.push_str(&format!("Text:\n{}\n", side.text));
            }
            item.push_str(&format!("=== END OF PAGE {name} ===\n\n"));
        }
        Self {
            prompt: pass.prompt().to_owned(),
            item: item.trim_end().to_owned(),
        }
    }

    /// The text of its file.
    #[must_use]
    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).expect("two strings") + "\n"
    }
}

/// SHA-256 of a text, as the files name it.
#[must_use]
pub fn digest(text: &str) -> String {
    hex(&Sha256::digest(text))
}

/// The file that the runner writes for a call.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Answer {
    /// SHA-256 of the request file.
    pub request: String,
    /// The model that answered, by its id.
    pub model: String,
    /// Its whole reply, or nothing if the call failed.
    pub reply: Option<String>,
}

impl Answer {
    /// The text of its file.
    #[must_use]
    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).expect("strings") + "\n"
    }
}

/// Where the files of a call lie in the folder of the calls.
#[must_use]
pub fn file(folder: &Path, kind: &str, model: Model, name: &str) -> PathBuf {
    folder
        .join(kind)
        .join(model.id())
        .join(format!("{name}.json"))
}

/// What a reply comes to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Reading {
    /// Yes, with both quotes found where they should be.
    Yes,
    /// No.
    No,
    /// The call failed.
    Failed,
    /// The reply is not the JSON asked for.
    Malformed,
    /// It says yes, but a quote is too short or not in the text shown.
    QuoteNotFound,
}

impl Reading {
    /// Whether it says yes in a way that counts.
    #[must_use]
    pub fn is_yes(self) -> bool {
        self == Self::Yes
    }

    /// Whether it is an answer. The others count as no, and towards the limit on
    /// unusable answers.
    #[must_use]
    pub fn is_usable(self) -> bool {
        matches!(self, Self::Yes | Self::No)
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Word {
    Yes,
    No,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Full {
    answer: Word,
    relation: String,
    quote_a: String,
    quote_b: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Titles {
    answer: Word,
    relation: String,
}

/// Whether the words of `quote` stand in the text shown, in their order and with none
/// between them. Words are compared as the recovery test folds them
/// ([`fold_tokens`], `PROTOCOL.md` section 3): marks, white space, capitals, accents,
/// Unicode forms, plurals and spellings do not count.
fn is_quote(quote: &str, side: &Side) -> bool {
    let (quote, text) = (fold_tokens(quote), fold_tokens(&side.text));
    quote.len() >= LEAST_QUOTE && text.windows(quote.len()).any(|words| words == quote)
}

/// Read a reply to a pass about a pair.
#[must_use]
pub fn read(reply: Option<&str>, pass: Pass, pair: &Shown) -> Reading {
    let Some(reply) = reply else {
        return Reading::Failed;
    };
    let answer = if pass == Pass::Titles {
        serde_json::from_str(reply).map(|Titles { answer, relation }| (answer, relation, None))
    } else {
        serde_json::from_str(reply)
            .map(|f: Full| (f.answer, f.relation, Some([f.quote_a, f.quote_b])))
    };
    match answer {
        Err(_) => Reading::Malformed,
        Ok((Word::No, ..)) => Reading::No,
        Ok((Word::Yes, relation, _)) if relation.trim().is_empty() => Reading::Malformed,
        Ok((Word::Yes, _, None)) => Reading::Yes,
        Ok((Word::Yes, _, Some(quotes))) => {
            let found = quotes
                .iter()
                .zip(sides(pass, pair))
                .all(|(quote, side)| is_quote(quote, side));
            if found {
                Reading::Yes
            } else {
                Reading::QuoteNotFound
            }
        }
    }
}

/// Write the request files of every call.
///
/// # Errors
/// [`Error::Io`].
pub fn write_requests(folder: &Path, calls: &[Call], shown: &[Shown]) -> Result<(), Error> {
    for call in calls {
        let path = file(folder, "requests", call.model, &call.name);
        let request = Request::new(call.pass, &shown[call.pair - 1]);
        super::flow::write(&path, &request.to_json())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pair() -> Shown {
        let side = |title: &str, text: &str| Side {
            title: title.into(),
            domain: "d".into(),
            text: text.into(),
            cut: 3,
        };
        Shown {
            number: 7,
            a: side("Yeast", "Bakers feed yeast\nwith a little sugar first."),
            b: side("Sugar", "Sugar feeds the yeast in a dough."),
        }
    }

    fn yes(a: &str, b: &str) -> String {
        serde_json::json!({"answer":"yes","relation":"r","quote_a":a,"quote_b":b}).to_string()
    }

    #[test]
    fn a_yes_needs_both_quotes_word_for_word_from_the_right_page() {
        let read = |reply: &str, pass| read(Some(reply), pass, &pair());
        let (a, b) = ("feed yeast with a little", "Sugar feeds the yeast");
        assert_eq!(read(&yes(a, b), Pass::Full), Reading::Yes);
        assert_eq!(read(&yes(b, a), Pass::Full), Reading::QuoteNotFound);
        assert_eq!(read(&yes(b, a), Pass::Again), Reading::Yes, "sides swapped");
        assert_eq!(
            read(&yes(a, "Sugar feeds"), Pass::Full),
            Reading::QuoteNotFound
        );
        assert_eq!(
            read(&yes(a, "Sugar feeds all yeast"), Pass::Full),
            Reading::QuoteNotFound
        );
        let titles = r#"{"answer":"yes","relation":"r"}"#;
        assert_eq!(read(titles, Pass::Titles), Reading::Yes);
        assert_eq!(read(titles, Pass::Full), Reading::Malformed);
    }

    /// A screen must not end because a model writes a quotation mark in another way.
    #[test]
    fn a_quote_counts_by_its_words_and_not_by_its_marks() {
        let mut pair = pair();
        pair.a.text = "- **Bakers** “feed” yeast,\n- with a naïve bit of sugar first.".into();
        let read = |a: &str| read(Some(&yes(a, "Sugar feeds the yeast")), Pass::Full, &pair);
        for good in [
            "Bakers \"feed\" yeast, with a naïve bit",
            "bakers feed yeast with a naive bit of sugar",
            "  Yeast,  with a  ",
        ] {
            let of = read(good);
            let short = fold_tokens(good).len() < LEAST_QUOTE;
            assert_eq!(of == Reading::Yes, !short, "{good}");
        }
        for bad in [
            "Bakers feed yeast - *** !",
            "Bakers feed yeast a naive bit",
            "Bakers always feed yeast with a naive bit",
            "akers feed yeast with a",
        ] {
            assert_eq!(read(bad), Reading::QuoteNotFound, "{bad}");
        }
    }

    #[test]
    fn anything_but_the_json_asked_for_is_refused() {
        let no = r#"{"answer":"no","relation":"","quote_a":"","quote_b":""}"#;
        let read = |reply: &str| read(Some(reply), Pass::Full, &pair());
        assert_eq!(read(no), Reading::No);
        for bad in [
            &format!("```json\n{no}\n```"),
            &format!("Here it is: {no}"),
            &no.replace("no", "maybe"),
            &no.replace("}", r#","sure":1}"#),
            r#"{"answer":"no"}"#,
            "",
        ] {
            assert_eq!(read(bad), Reading::Malformed, "{bad}");
        }
        assert_eq!(super::read(None, Pass::Full, &pair()), Reading::Failed);
    }

    #[test]
    fn a_request_holds_the_prompt_and_the_pages_and_nothing_else() {
        let request = Request::new(Pass::Full, &pair());
        assert_eq!(request.prompt, FULL);
        assert_eq!(
            request.item,
            "=== PAGE A ===\nTitle: Yeast\nDomain: d\nText:\nBakers feed yeast\nwith a \
             little sugar first.\n=== END OF PAGE A ===\n\n=== PAGE B ===\nTitle: Sugar\n\
             Domain: d\nText:\nSugar feeds the yeast in a dough.\n=== END OF PAGE B ==="
        );
        let titles = Request::new(Pass::Titles, &pair());
        assert!(!titles.item.contains("dough") && !titles.item.contains("Text"));
    }
}
