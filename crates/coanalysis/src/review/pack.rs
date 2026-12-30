//! A reviewer's pack: one HTML file that holds the items, works without a network
//! and saves the answers to a file (`PROTOCOL-BLIND-REVIEW.md` section 6).

use rand::seq::SliceRandom;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use visionclaw_candidate::SYNTHETIC_LABEL;

use super::draw::{Key, Shown};
use super::verdict::Answer;
use super::{Error, QUESTION};
use crate::hex;
use crate::seeds::Seeds;

/// Minutes that a reviewer is told to spend on one item, about.
pub const MINUTES: u32 = 3;

/// The page around the items.
const PAGE: &str = include_str!("page.html");
/// Where the items go in it.
const SLOT: &str = "{{PACK}}";
/// What stands before and after them.
const OPEN: &str = "<script type=\"application/json\" id=\"pack\">";
const CLOSE: &str = "</script>";

/// What a pack holds. It has no field for an arm, a method, a score, another
/// reviewer or the number of items of any kind.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pack {
    /// The question's name, `coanalysis-blind-1`.
    pub format: String,
    /// The label of made-up data, or `None` for the real corpus.
    pub label: Option<String>,
    /// The reviewer's code: `R1`, `R2` and so on.
    pub reviewer: String,
    /// Whether outside sources may be consulted.
    pub outside_sources: bool,
    /// The time guide.
    pub minutes: u32,
    /// The answers offered.
    pub answers: Vec<Answer>,
    /// The items, in this reviewer's own order.
    pub items: Vec<Shown>,
}

/// The code of reviewer `at`, counted from 0.
#[must_use]
pub fn code(at: u8) -> String {
    format!("R{}", at + 1)
}

impl Pack {
    /// The pack of reviewer `at`: their items, in an order drawn for them.
    #[must_use]
    pub fn new(
        shown: &[Shown],
        key: &[Key],
        at: u8,
        seeds: &Seeds,
        outside_sources: bool,
        synthetic: bool,
    ) -> Self {
        let mut items: Vec<Shown> = shown
            .iter()
            .zip(key)
            .filter(|(_, key)| key.reviewers.contains(&at))
            .map(|(item, _)| item.clone())
            .collect();
        items.shuffle(&mut seeds.generator(&format!("blind/reviewer/{at}")));
        Self {
            format: QUESTION.to_owned(),
            label: synthetic.then(|| SYNTHETIC_LABEL.to_owned()),
            reviewer: code(at),
            outside_sources,
            minutes: MINUTES,
            answers: Answer::offered(outside_sources),
            items,
        }
    }

    /// SHA-256 of the pack.
    #[must_use]
    pub fn digest(&self) -> String {
        let text = serde_json::to_string(self).expect("plain data");
        hex(&Sha256::digest(text))
    }

    /// The HTML file. The digest goes with the pack, so that a file of answers says
    /// which pack it is for.
    #[must_use]
    pub fn to_html(&self) -> String {
        let whole = serde_json::json!({"digest": self.digest(), "pack": self});
        // Within a script element only `<` could end it.
        let text = whole.to_string().replace('<', "\\u003c");
        PAGE.replace(SLOT, &format!("{OPEN}{text}{CLOSE}"))
    }

    /// Read the pack back from its HTML file.
    ///
    /// # Errors
    /// [`Error::Input`] if the file is no pack.
    pub fn from_html(html: &str) -> Result<Self, Error> {
        #[derive(Deserialize)]
        struct Whole {
            pack: Pack,
        }
        let bad = Error::Input("the file is not a review pack");
        let Some((_, rest)) = html.split_once(OPEN) else {
            return Err(bad);
        };
        let Some((text, _)) = rest.split_once(CLOSE) else {
            return Err(bad);
        };
        let whole: Whole = serde_json::from_str(text).map_err(|_| bad)?;
        Ok(whole.pack)
    }
}
