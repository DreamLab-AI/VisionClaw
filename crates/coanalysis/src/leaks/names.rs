//! The *name* and *blind* plants for the search of 7.3 (`PROTOCOL.md` section
//! 7.4).

use std::ops::Range;

use rayon::prelude::*;
use serde::Serialize;

use super::{below, choose, Edited, Effort, BLIND_ITEMS, COUNTS};
use crate::corpus::{Corpus, PageIx, PageRecord};
use crate::residue;
use crate::seeds::{plant_purpose, ChaCha20Rng, Seeds};
use crate::text::{file_stem, paragraphs, split_units, NameTable, Passage};
use crate::view::{KeptUnit, Level};

/// A form in which a name is put back.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Form {
    /// The title as written.
    Title,
    /// An alias.
    Alias,
    /// The publish slug.
    Slug,
    /// A wikilink to the page with another label.
    Wikilink,
    /// A name matched with case: initials or a bracketed abbreviation.
    Abbreviation,
    /// The title with hyphens for spaces.
    Hyphenated,
    /// The title in the plural.
    Plural,
    /// The title in the other of the UK and US spellings.
    Spelling,
    /// The title broken across a line, at any of its white space.
    Broken,
}

impl Form {
    /// Every form, in the order of section 7.4.
    pub const ALL: [Self; 9] = [
        Self::Title,
        Self::Alias,
        Self::Slug,
        Self::Wikilink,
        Self::Abbreviation,
        Self::Hyphenated,
        Self::Plural,
        Self::Spelling,
        Self::Broken,
    ];
}

/// A plant that the search is known not to see.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Blind {
    /// The title with one letter changed.
    Misspelling,
    /// One of 20 fixed patterns that do not name the page.
    Paraphrase,
}

/// The fixed list of 20 paraphrase patterns; `{}` is the last word of the title.
pub const PARAPHRASES: [&str; 20] = [
    "the {} described above",
    "the {} mentioned earlier",
    "this kind of {}",
    "that {}",
    "the same {} again",
    "the {} in question",
    "a closely related {}",
    "the other {}",
    "such a {}",
    "the {} we met before",
    "its companion {}",
    "the {} discussed elsewhere",
    "the better known {}",
    "one particular {}",
    "the {} of the previous section",
    "a {} of this type",
    "the corresponding {}",
    "the {} it depends on",
    "the wider {}",
    "the {} named after it",
];

/// Ends of words with their other spelling. Each pair is tried both ways on the
/// end of a word, a final `s` aside.
const SPELLINGS: [(&str, &str); 22] = [
    ("isation", "ization"),
    ("ising", "izing"),
    ("ised", "ized"),
    ("iser", "izer"),
    ("ise", "ize"),
    ("ysing", "yzing"),
    ("yser", "yzer"),
    ("yse", "yze"),
    ("colour", "color"),
    ("behaviour", "behavior"),
    ("labour", "labor"),
    ("harbour", "harbor"),
    ("neighbour", "neighbor"),
    ("centre", "center"),
    ("metre", "meter"),
    ("programme", "program"),
    ("catalogue", "catalog"),
    ("modelling", "modeling"),
    ("labelling", "labeling"),
    ("defence", "defense"),
    ("licence", "license"),
    ("grey", "gray"),
];

/// The English plural of a title that ends in a letter other than `s`.
fn plural(title: &str) -> Option<String> {
    let last = title.chars().next_back()?;
    if !last.is_ascii_alphabetic() || last.eq_ignore_ascii_case(&'s') {
        return None;
    }
    let lower = title.to_lowercase();
    let ends = |list: &[&str]| list.iter().any(|end| lower.ends_with(end));
    let vowel_y = ends(&["ay", "ey", "iy", "oy", "uy"]);
    Some(if last == 'y' && !vowel_y && title.len() > 1 {
        format!("{}ies", &title[..title.len() - 1])
    } else if ends(&["ch", "sh", "x", "z"]) && last.is_ascii_lowercase() {
        format!("{title}es")
    } else {
        format!("{title}s")
    })
}

/// The title with the first word that has another spelling written that way.
fn respelt(title: &str) -> Option<String> {
    let mut at = 0;
    for word in title.split_inclusive(|c: char| !c.is_alphanumeric()) {
        let start = at;
        at += word.len();
        let word = word.trim_end_matches(|c: char| !c.is_alphanumeric());
        let lower = word.to_ascii_lowercase();
        for (british, american) in SPELLINGS {
            for (from, to) in [(british, american), (american, british)] {
                for plural in ["", "s"] {
                    let stem = lower
                        .strip_suffix(plural)
                        .and_then(|w| w.strip_suffix(from))
                        // An ending such as `ise` needs a word before it.
                        .filter(|stem| !stem.is_empty() || from.len() > 3);
                    let Some(stem) = stem.map(str::len) else {
                        continue;
                    };
                    let mut end = to.to_owned();
                    if word[stem..].starts_with(|c: char| c.is_ascii_uppercase()) {
                        end[..1].make_ascii_uppercase();
                    }
                    return Some(format!(
                        "{}{}{end}{plural}{}",
                        &title[..start],
                        &word[..stem],
                        &title[start + word.len()..]
                    ));
                }
            }
        }
    }
    None
}

/// The title with one ASCII letter replaced by another.
fn misspelt(title: &str, rng: &mut ChaCha20Rng) -> Option<String> {
    let letters: Vec<usize> = title
        .char_indices()
        .filter(|(_, c)| c.is_ascii_alphabetic())
        .map(|(at, _)| at)
        .collect();
    if letters.is_empty() {
        return None;
    }
    let at = letters[below(rng, letters.len())];
    let old = title.as_bytes()[at];
    let step = 1 + below(rng, 25) as u8;
    let base = if old.is_ascii_uppercase() { b'A' } else { b'a' };
    let new = char::from(base + (old - base + step) % 26);
    Some(format!("{}{new}{}", &title[..at], &title[at + 1..]))
}

/// The forms of one page's names that section 3 makes names of that page.
fn forms_of(corpus: &Corpus, names: &NameTable, page: PageIx) -> [Vec<String>; 9] {
    let record: &PageRecord = &corpus.pages[page];
    let title = record.title.trim();
    let mut forms = Form::ALL.map(|form| match form {
        Form::Title => vec![title.to_owned()],
        Form::Alias => record.aliases.clone(),
        Form::Slug => vec![record.slug.clone()],
        Form::Wikilink => {
            let stem = file_stem(&record.id);
            let resolves = corpus.resolver.resolve(stem, Some("zzlabel")).page() == Some(page);
            let link = resolves && !stem.contains(['|', '[', ']']);
            link.then(|| format!("[[{stem}|zzlabel]]"))
                .into_iter()
                .collect()
        }
        Form::Abbreviation => names.page(page).cased.iter().cloned().collect(),
        Form::Hyphenated => {
            let words: Vec<&str> = title.split_whitespace().collect();
            (words.len() > 1)
                .then(|| words.join("-"))
                .into_iter()
                .collect()
        }
        Form::Plural => plural(title).into_iter().collect(),
        Form::Spelling => respelt(title).into_iter().collect(),
        Form::Broken => {
            let words: Vec<&str> = title.split_whitespace().collect();
            (1..words.len())
                .map(|at| format!("{}\n{}", words[..at].join(" "), words[at..].join(" ")))
                .collect()
        }
    });
    for (form, texts) in Form::ALL.into_iter().zip(&mut forms) {
        if form != Form::Wikilink {
            texts.retain(|text| is_named(corpus, names, page, &unit_of(text)));
        }
    }
    forms
}

/// Whether section 3 finds a name of `page` in a body.
fn is_named(corpus: &Corpus, names: &NameTable, page: PageIx, body: &str) -> bool {
    paragraphs(&split_units(body)).any(|units| {
        let passage = Passage::new(body, units, &corpus.resolver);
        let matches = names.matches(&passage.reading.text);
        matches.iter().any(|(_, named)| *named == page)
    })
}

/// The unit in which a form is put back; two or more if the splitter cuts it.
fn unit_of(form: &str) -> String {
    format!("zzplant {form} zzplant.")
}

/// One form of a name at one strength.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FormRow {
    /// The form.
    pub form: Form,
    /// Items asked for.
    pub wanted: usize,
    /// Items planted in each seed. 0 if no page of the sample has the form.
    pub planted: usize,
    /// Items planted, over all seeds.
    pub planted_in_all: usize,
    /// Of those, items in which the search found something.
    pub caught: usize,
}

/// One *blind* plant.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BlindRow {
    /// The plant.
    pub plant: Blind,
    /// Items asked for.
    pub wanted: usize,
    /// Items planted in each seed.
    pub planted: usize,
    /// Items planted, over all seeds.
    pub planted_in_all: usize,
    /// Of those, items in which the search found something.
    pub caught: usize,
}

/// The forms of every page's names.
pub(super) struct Forms {
    pages: Vec<[Vec<String>; 9]>,
    plurals_not_undone: usize,
}

/// A plant: the item, the end that gets the text, and the text.
type Planted = (usize, usize, String);

impl Forms {
    pub(super) fn new(edited: &Edited<'_>) -> Self {
        let corpus = edited.corpus();
        let names = edited.ground.texts().names();
        let pages: Vec<[Vec<String>; 9]> = (0..corpus.pages.len())
            .into_par_iter()
            .map(|page| forms_of(corpus, names, page))
            .collect();
        let plurals_not_undone = pages
            .iter()
            .zip(&corpus.pages)
            .filter(|(forms, record)| {
                forms[Form::Plural as usize].is_empty() && plural(record.title.trim()).is_some()
            })
            .count();
        Self {
            pages,
            plurals_not_undone,
        }
    }

    pub(super) fn plurals_not_undone(&self) -> usize {
        self.plurals_not_undone
    }

    /// How many plants the search of 7.3 catches, each in the whole edited body.
    fn caught(edited: &Edited<'_>, planted: &[Planted]) -> usize {
        let names = edited.ground.texts().names();
        planted
            .par_iter()
            .filter(|(i, end, text)| {
                let item = &edited.items[*i];
                let kept = &edited.views.kept_units(item, Level::L3)[*end];
                let other = item.pages()[1 - *end];
                let body = &edited.corpus().pages[item.pages()[*end]].body;
                let clean = |body: &str, units: Vec<Range<usize>>| {
                    residue::search(body, units, other, names, &edited.corpus().resolver).is_clean()
                };
                !clean(body, kept.iter().map(KeptUnit::range).collect())
                    || !clean(
                        text,
                        split_units(text).into_iter().map(|u| u.range).collect(),
                    )
            })
            .count()
    }

    /// Plant `wanted` items with a text made for the other page of a drawn end.
    /// `texts` gives the texts possible for a page, and may draw.
    fn plant(
        edited: &Edited<'_>,
        wanted: usize,
        rng: &mut ChaCha20Rng,
        possible: impl Fn(PageIx) -> bool,
        text: impl Fn(PageIx, &mut ChaCha20Rng) -> String,
    ) -> Vec<Planted> {
        let candidates: Vec<(usize, Vec<usize>)> = edited
            .items
            .iter()
            .enumerate()
            .map(|(i, item)| {
                let ends = [0, 1].into_iter();
                let ends = ends.filter(|&end| possible(item.pages()[1 - end]));
                (i, ends.collect())
            })
            .filter(|(_, ends): &(usize, Vec<usize>)| !ends.is_empty())
            .collect();
        choose(candidates, wanted, rng)
            .into_iter()
            .map(|(i, ends)| {
                let end = ends[below(rng, ends.len())];
                let other = edited.items[i].pages()[1 - end];
                (i, end, unit_of(&text(other, rng)))
            })
            .collect()
    }

    pub(super) fn rows(&self, edited: &Edited<'_>, seeds: &Seeds, effort: &Effort) -> Vec<FormRow> {
        let mut rows = Vec::new();
        for form in Form::ALL {
            let of = |page: PageIx| &self.pages[page][form as usize];
            for wanted in COUNTS {
                let mut row = FormRow {
                    form,
                    wanted,
                    planted: 0,
                    planted_in_all: 0,
                    caught: 0,
                };
                for k in 0..effort.seeds {
                    let mut rng = seeds.generator(&plant_purpose("name", k));
                    let planted = Self::plant(
                        edited,
                        wanted,
                        &mut rng,
                        |page| !of(page).is_empty(),
                        |page, rng| of(page)[below(rng, of(page).len())].clone(),
                    );
                    row.planted = planted.len();
                    row.planted_in_all += planted.len();
                    row.caught += Self::caught(edited, &planted);
                }
                rows.push(row);
            }
        }
        rows
    }

    pub(super) fn blind_rows(
        &self,
        edited: &Edited<'_>,
        seeds: &Seeds,
        effort: &Effort,
    ) -> Vec<BlindRow> {
        let title = |page: PageIx| edited.corpus().pages[page].title.trim();
        let has_letter = |page: PageIx| title(page).contains(|c: char| c.is_ascii_alphabetic());
        let has_words = |page: PageIx| title(page).split_whitespace().count() > 1;
        [Blind::Misspelling, Blind::Paraphrase]
            .into_iter()
            .map(|plant| {
                let mut row = BlindRow {
                    plant,
                    wanted: BLIND_ITEMS,
                    planted: 0,
                    planted_in_all: 0,
                    caught: 0,
                };
                for k in 0..effort.seeds {
                    let mut rng = seeds.generator(&plant_purpose("blind", k));
                    let planted = Self::plant(
                        edited,
                        BLIND_ITEMS,
                        &mut rng,
                        |page| match plant {
                            Blind::Misspelling => has_letter(page),
                            Blind::Paraphrase => has_words(page),
                        },
                        |page, rng| match plant {
                            Blind::Misspelling => {
                                misspelt(title(page), rng).expect("a title with a letter")
                            }
                            Blind::Paraphrase => {
                                let last = title(page).split_whitespace().next_back();
                                PARAPHRASES[below(rng, PARAPHRASES.len())]
                                    .replace("{}", last.unwrap_or_default())
                            }
                        },
                    );
                    row.planted = planted.len();
                    row.planted_in_all += planted.len();
                    row.caught += Self::caught(edited, &planted);
                }
                row
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn variants_by_hand() {
        let plural = |t| plural(t).unwrap_or_default();
        assert_eq!(plural("Zorb Policy"), "Zorb Policies");
        assert_eq!(plural("Zorb Key"), "Zorb Keys");
        assert_eq!(plural("Quux Box"), "Quux Boxes");
        assert_eq!(plural("QIT"), "QITs");
        assert_eq!(plural("Zorb Glass"), "");
        assert_eq!(plural("Zorb (Old)"), "");
        let other = |t| respelt(t).unwrap_or_default();
        assert_eq!(other("Zorb Colours of Vell"), "Zorb Colors of Vell");
        assert_eq!(other("Zorb Program"), "Zorb Programme");
        assert_eq!(other("Quux Optimization"), "Quux Optimisation");
        assert_eq!(other("Quux-Center"), "Quux-Centre");
        assert_eq!(other("Zorb of Vell"), "");
    }

    #[test]
    fn a_misspelling_changes_one_letter() {
        let mut rng = Seeds::default().generator("test/misspelling");
        for _ in 0..200 {
            let new = misspelt("Zörb Az", &mut rng).unwrap();
            let changed = new.chars().zip("Zörb Az".chars()).filter(|(a, b)| a != b);
            assert_eq!(changed.count(), 1, "{new}");
        }
        assert_eq!(misspelt("中", &mut rng), None);
    }
}
