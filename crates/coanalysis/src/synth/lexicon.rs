//! Invented words.
//!
//! A word is an opening letter, a vowel, two or three consonant and vowel
//! pairs, and a closing letter. The opening, closing and inner letters are
//! disjoint, so a run of words and ordinary words, joined without spaces,
//! splits back one way only: no name can arise by accident (section 3, "Name
//! match"). None of the spelling or plural folds of [`crate::names`] applies.

use std::collections::HashSet;

use rand::Rng;

const OPEN: &[u8] = b"zvkgyj";
const CLOSE: &[u8] = b"xqhw";
const VOWEL: &[u8] = b"aeiou";
const INNER: &[u8] = b"lmndtpb";

/// Words that carry no content, none of them opening as an invented word does.
pub(super) const FILLER: &[&str] = &[
    "the", "of", "and", "is", "in", "to", "for", "it", "on", "or", "as", "by", "its", "are", "a",
    "with", "that", "from",
];

/// Ordinary words that serve as abbreviations when written in capitals.
pub(super) const ORDINARY: &[&str] = &[
    "map", "net", "bit", "log", "tag", "set", "bin", "pin", "tip", "node", "pad", "mat", "dot",
    "sum", "bus", "cap", "lab", "port", "pool", "loop", "pump", "lens", "mesh", "bank", "cell",
    "core", "dock", "edge", "file", "flow", "form", "heap", "hook", "lane", "link", "lock", "mark",
    "mill", "path", "peer", "pipe", "plan", "rack", "rail", "rank", "root", "rule", "seed", "slot",
    "span", "step", "tail", "task", "tide", "tile", "tool", "tree", "unit", "wall", "band", "beam",
    "belt", "disk", "drum",
];

/// Makes words that differ from every word it has made before.
#[derive(Debug, Default, Clone)]
pub(super) struct Lexicon {
    used: HashSet<String>,
}

fn pick<R: Rng>(rng: &mut R, set: &[u8]) -> char {
    char::from(set[rng.gen_range(0..set.len() as u32) as usize])
}

impl Lexicon {
    /// A new word, in lower case.
    pub(super) fn word<R: Rng>(&mut self, rng: &mut R) -> String {
        loop {
            let mut word = String::with_capacity(9);
            word.push(pick(rng, OPEN));
            word.push(pick(rng, VOWEL));
            for _ in 0..rng.gen_range(2..4u32) {
                word.push(pick(rng, INNER));
                word.push(pick(rng, VOWEL));
            }
            word.push(pick(rng, CLOSE));
            if self.used.insert(word.clone()) {
                return word;
            }
        }
    }

    /// `n` new words.
    pub(super) fn words<R: Rng>(&mut self, rng: &mut R, n: usize) -> Vec<String> {
        (0..n).map(|_| self.word(rng)).collect()
    }
}

/// `word` with a capital first letter.
pub(super) fn capital(word: &str) -> String {
    let mut chars = word.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

/// Four capitals from the opening letters, for an invented abbreviation. No
/// title has five words, so it can only clash with the initials of a
/// four-word title, which the caller rules out.
pub(super) fn abbreviation<R: Rng>(rng: &mut R) -> String {
    (0..4)
        .map(|_| pick(rng, OPEN).to_ascii_uppercase())
        .collect()
}

#[cfg(test)]
mod tests {
    use rand::SeedableRng;

    use super::*;
    use crate::seeds::ChaCha20Rng;

    /// What makes a run of words read back one way only.
    #[test]
    fn word_shapes_cannot_run_into_each_other() {
        let opens = |c: char| OPEN.contains(&(c as u8));
        let closes = |c: char| CLOSE.contains(&(c as u8));
        for set in [VOWEL, INNER] {
            assert!(set.iter().all(|&c| !opens(c.into()) && !closes(c.into())));
        }
        assert!(CLOSE.iter().all(|&c| !opens(c.into())));
        for word in FILLER.iter().chain(ORDINARY) {
            assert!(!word.starts_with(opens), "{word} opens as an invented word");
        }
        let rng = &mut ChaCha20Rng::from_seed([1; 32]);
        for word in Lexicon::default().words(rng, 1000) {
            assert!(word.starts_with(opens) && word.ends_with(closes), "{word}");
            let inner = &word[1..word.len() - 1];
            assert!(!inner.contains(|c| opens(c) || closes(c)), "{word}");
            assert_eq!(crate::names::norm(&word), word);
        }
    }
}
