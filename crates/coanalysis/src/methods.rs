//! The simple methods of `PROTOCOL.md` section 6: NL, SN, NM, KW and TS.
//!
//! A method sees two pages of one item only through [`ItemView`], the edited
//! view `V` of section 6. This module reads no file and knows nothing of the
//! corpus. Every score is an `f64`, every sum runs over tokens in sorted order,
//! and every result is rounded by [`Score::round`].
//!
//! Both pages are assumed to be different. Tokens are folded tokens of two or
//! more characters (section 3); the view is responsible for that, and for
//! taking `df`, `avgdl` and `M` from the unedited public bodies without the two
//! pages scored.

use crate::stats::{Error, Score};

/// Names of the methods, in the order of [`score_all`] (section 6).
pub const NAMES: [&str; 5] = ["NL", "SN", "NM", "KW", "TS"];

/// `k1 + 1` of the keyword search, `k1` = 1.2 (section 6).
const K1_PLUS_1: f64 = 2.2;
/// `k1` of the keyword search (section 6).
const K1: f64 = 1.2;
/// `b` of the keyword search (section 6).
const B: f64 = 0.75;

/// What a method may read about the two pages of one item (section 6).
///
/// One value stands for one item: the hidden pairs are absent from the graph,
/// the bodies are edited, and the word counts leave out the two pages scored.
/// Methods call the page accessors with those two pages only.
pub trait ItemView {
    /// `d(p)`, the degree of `p` in `V`.
    fn degree(&self, p: u32) -> u32;
    /// `Nb(p)`, the neighbours of `p` in `V`: page indices, sorted, distinct.
    fn neighbours(&self, p: u32) -> &[u32];
    /// The text of `p`: folded tokens of its edited body, in any order, with
    /// repeats.
    fn text(&self, p: u32) -> &[String];
    /// The distinct folded tokens of the title and aliases of `p`.
    fn title_tokens(&self, p: u32) -> &[String];
    /// `df(token)`, at most [`ItemView::pages_counted`].
    fn doc_freq(&self, token: &str) -> u32;
    /// `avgdl`, the mean length of a body in tokens.
    fn avgdl(&self) -> f64;
    /// `M = N − 2`, the number of pages counted.
    fn pages_counted(&self) -> u32;
    /// Whether a unit of the body of `p` names the other page of the item.
    fn names_other(&self, p: u32) -> bool;
}

/// NL, number of links: `d(p) · d(q)` (section 6).
///
/// # Errors
/// None in practice; the signature is that of [`Score::round`].
pub fn number_of_links<V: ItemView + ?Sized>(view: &V, p: u32, q: u32) -> Result<Score, Error> {
    Score::round((u64::from(view.degree(p)) * u64::from(view.degree(q))) as f64)
}

/// SN, shared neighbours: the size of `Nb(p) ∩ Nb(q)`, unweighted (section 6).
///
/// # Errors
/// None in practice; the signature is that of [`Score::round`].
pub fn shared_neighbours<V: ItemView + ?Sized>(view: &V, p: u32, q: u32) -> Result<Score, Error> {
    let (a, b) = (view.neighbours(p), view.neighbours(q));
    debug_assert!(a.windows(2).all(|w| w[0] < w[1]), "neighbours are sorted");
    debug_assert!(b.windows(2).all(|w| w[0] < w[1]), "neighbours are sorted");
    let (mut i, mut j, mut shared) = (0, 0, 0u32);
    while i < a.len() && j < b.len() {
        match a[i].cmp(&b[j]) {
            std::cmp::Ordering::Less => i += 1,
            std::cmp::Ordering::Greater => j += 1,
            std::cmp::Ordering::Equal => {
                shared += 1;
                i += 1;
                j += 1;
            }
        }
    }
    Score::round(f64::from(shared))
}

/// NM, one page naming the other: 1 if a unit of either body does, else 0
/// (section 6).
///
/// # Errors
/// None in practice; the signature is that of [`Score::round`].
pub fn naming<V: ItemView + ?Sized>(view: &V, p: u32, q: u32) -> Result<Score, Error> {
    let named = view.names_other(p) || view.names_other(q);
    Score::round(f64::from(u8::from(named)))
}

/// Distinct tokens in sorted order, each with the number of times it occurs.
fn counts(tokens: &[String]) -> Vec<(&str, u32)> {
    let mut sorted: Vec<&str> = tokens.iter().map(String::as_str).collect();
    sorted.sort_unstable();
    sorted
        .chunk_by(|a, b| a == b)
        .map(|run| (run[0], run.len() as u32))
        .collect()
}

/// `S(p→q)`: the title and aliases of `p` searched for in the text of `q`.
///
/// `body` and `length` are the counts and `|D|` of the text of `q`.
fn search<V: ItemView + ?Sized>(view: &V, p: u32, body: &[(&str, u32)], length: usize) -> f64 {
    if length == 0 {
        return 0.0;
    }
    let pages = f64::from(view.pages_counted());
    let norm = K1 * ((1.0 - B) + B * length as f64 / view.avgdl());
    let (mut sum, mut idf_sum) = (0.0, 0.0);
    for (token, _) in counts(view.title_tokens(p)) {
        let df = f64::from(view.doc_freq(token));
        let idf = (1.0 + (pages - df + 0.5) / (df + 0.5)).ln();
        idf_sum += idf;
        if let Ok(at) = body.binary_search_by(|&(t, _)| t.cmp(token)) {
            let f = f64::from(body[at].1);
            sum += idf * f * K1_PLUS_1 / (f + norm);
        }
    }
    if idf_sum == 0.0 {
        0.0
    } else {
        sum / idf_sum
    }
}

/// KW, keyword search: `½ (S(p→q) + S(q→p))`, the BM25 form of section 6 with
/// `k1` = 1.2 and `b` = 0.75, divided by the sum of `idf` over the query.
///
/// `idf(t) = ln(1 + (M − df(t) + 0.5)/(df(t) + 0.5))`. A direction whose text is
/// empty, or whose sum of `idf` is zero, scores 0.
///
/// # Errors
/// [`Error::ScoreNotFinite`] if the view's `avgdl` is not a number.
pub fn keyword_search<V: ItemView + ?Sized>(view: &V, p: u32, q: u32) -> Result<Score, Error> {
    let towards = |from: u32, to: u32| {
        let text = view.text(to);
        search(view, from, &counts(text), text.len())
    };
    Score::round(0.5 * (towards(p, q) + towards(q, p)))
}

/// The TF-IDF vector of a text, scaled to length 1; empty if the text is.
fn tf_idf<'a, V: ItemView + ?Sized>(view: &V, text: &'a [String]) -> Vec<(&'a str, f64)> {
    let pages = f64::from(view.pages_counted());
    let mut vector: Vec<(&str, f64)> = counts(text)
        .into_iter()
        .map(|(token, f)| {
            let df = f64::from(view.doc_freq(token));
            let weight = (1.0 + f64::from(f).ln()) * (((pages + 1.0) / (df + 1.0)).ln() + 1.0);
            (token, weight)
        })
        .collect();
    let length = vector.iter().fold(0.0, |sum, &(_, w)| sum + w * w).sqrt();
    if length == 0.0 {
        return Vec::new();
    }
    for (_, weight) in &mut vector {
        *weight /= length;
    }
    vector
}

/// TS, text similarity: the cosine of the two TF-IDF vectors, with weight
/// `(1 + ln f) · (ln((M + 1)/(df(t) + 1)) + 1)` (section 6). An empty text
/// scores 0.
///
/// # Errors
/// None in practice; the signature is that of [`Score::round`].
pub fn text_similarity<V: ItemView + ?Sized>(view: &V, p: u32, q: u32) -> Result<Score, Error> {
    let a = tf_idf(view, view.text(p));
    let b = tf_idf(view, view.text(q));
    let (mut i, mut j, mut dot) = (0, 0, 0.0);
    while i < a.len() && j < b.len() {
        match a[i].0.cmp(b[j].0) {
            std::cmp::Ordering::Less => i += 1,
            std::cmp::Ordering::Greater => j += 1,
            std::cmp::Ordering::Equal => {
                dot += a[i].1 * b[j].1;
                i += 1;
                j += 1;
            }
        }
    }
    Score::round(dot)
}

/// The five scores of the pair `{p, q}`, in the order of [`NAMES`].
///
/// # Errors
/// As [`keyword_search`].
pub fn score_all<V: ItemView + ?Sized>(view: &V, p: u32, q: u32) -> Result<[Score; 5], Error> {
    Ok([
        number_of_links(view, p, q)?,
        shared_neighbours(view, p, q)?,
        naming(view, p, q)?,
        keyword_search(view, p, q)?,
        text_similarity(view, p, q)?,
    ])
}

#[cfg(test)]
mod tests;
