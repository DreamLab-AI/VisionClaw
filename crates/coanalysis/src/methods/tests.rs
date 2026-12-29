use std::collections::BTreeMap;

use rand::seq::SliceRandom;
use rand::Rng;

use super::*;
use crate::seeds::Seeds;

/// One page of the in-memory view.
#[derive(Debug, Clone, Default)]
struct Page {
    neighbours: Vec<u32>,
    text: Vec<String>,
    title: Vec<String>,
    names_other: bool,
}

/// An [`ItemView`] held in memory.
#[derive(Debug, Clone)]
struct Memory {
    pages: Vec<Page>,
    df: BTreeMap<String, u32>,
    avgdl: f64,
    counted: u32,
}

impl ItemView for Memory {
    fn degree(&self, p: u32) -> u32 {
        self.pages[p as usize].neighbours.len() as u32
    }
    fn neighbours(&self, p: u32) -> &[u32] {
        &self.pages[p as usize].neighbours
    }
    fn text(&self, p: u32) -> &[String] {
        &self.pages[p as usize].text
    }
    fn title_tokens(&self, p: u32) -> &[String] {
        &self.pages[p as usize].title
    }
    fn doc_freq(&self, token: &str) -> u32 {
        self.df.get(token).copied().unwrap_or(0)
    }
    fn avgdl(&self) -> f64 {
        self.avgdl
    }
    fn pages_counted(&self) -> u32 {
        self.counted
    }
    fn names_other(&self, p: u32) -> bool {
        self.pages[p as usize].names_other
    }
}

fn words(text: &str) -> Vec<String> {
    text.split_whitespace().map(str::to_owned).collect()
}

fn page(title: &str, text: &str) -> Page {
    Page {
        title: words(title),
        text: words(text),
        ..Page::default()
    }
}

/// M = 8, avgdl = 4.
fn view(a: Page, b: Page, df: &[(&str, u32)]) -> Memory {
    Memory {
        pages: vec![a, b],
        df: df.iter().map(|&(t, n)| (t.to_owned(), n)).collect(),
        avgdl: 4.0,
        counted: 8,
    }
}

fn near(found: Score, expected: f64) {
    assert!(
        (found.value() - expected).abs() < 1e-12,
        "{} is not {expected}",
        found.value()
    );
}

#[test]
fn links_neighbours_and_naming_by_hand() {
    let mut v = view(Page::default(), Page::default(), &[]);
    v.pages[0].neighbours = vec![2, 3, 5, 9];
    v.pages[1].neighbours = vec![1, 3, 9];
    // d = 4 and 3; shared {3, 9}.
    near(number_of_links(&v, 0, 1).unwrap(), 12.0);
    near(shared_neighbours(&v, 0, 1).unwrap(), 2.0);
    near(naming(&v, 0, 1).unwrap(), 0.0);
    for named in [0, 1] {
        let mut w = v.clone();
        w.pages[named].names_other = true;
        near(naming(&w, 0, 1).unwrap(), 1.0);
        near(naming(&w, 1, 0).unwrap(), 1.0);
    }
    v.pages[1].neighbours.clear();
    near(number_of_links(&v, 0, 1).unwrap(), 0.0);
    near(shared_neighbours(&v, 0, 1).unwrap(), 0.0);
}

#[test]
fn keyword_search_by_hand() {
    // M = 8, avgdl = 4, df(cat) = 2, df(dog) = 5.
    // idf(cat) = ln(1 + 6.5/2.5) = ln 3.6
    // idf(dog) = ln(1 + 3.5/5.5) = ln(18/11)
    let v = view(
        page("cat dog", "fish"),
        page("fish", "cat cat cat dog emu emu emu emu"),
        &[("cat", 2), ("dog", 5), ("fish", 1)],
    );
    // p→q: |D| = 8, norm = 1.2·(0.25 + 0.75·8/4) = 2.1.
    // cat: f = 3, 3·2.2/(3 + 2.1) = 6.6/5.1; dog: f = 1, 2.2/3.1.
    let (cat, dog) = (3.6f64.ln(), (18.0f64 / 11.0).ln());
    let forward = (cat * 6.6 / 5.1 + dog * 2.2 / 3.1) / (cat + dog);
    // q→p: |D| = 1, norm = 1.2·(0.25 + 0.75/4) = 0.525; fish: f = 1,
    // 2.2/1.525. One query token, so idf cancels.
    let backward = 2.2 / 1.525;
    near(
        keyword_search(&v, 0, 1).unwrap(),
        0.5 * (forward + backward),
    );
    assert_eq!(keyword_search(&v, 0, 1), keyword_search(&v, 1, 0));
}

#[test]
fn a_token_absent_from_the_counts_has_the_largest_idf() {
    // df(yak) = 0: idf = ln(1 + 8.5/0.5) = ln 18. It is not in q's text, so it
    // only lengthens the sum: df(cat) = 2, idf = ln 3.6.
    let v = view(page("cat yak", ""), page("", "cat a2 a3 a4"), &[("cat", 2)]);
    // |D| = 4 = avgdl, norm = 1.2, f = 1: 2.2/2.2 = 1.
    // p→q = ln 3.6 / (ln 3.6 + ln 18); q has no query and p no text.
    let (cat, yak) = (3.6f64.ln(), 18.0f64.ln());
    near(keyword_search(&v, 0, 1).unwrap(), 0.5 * cat / (cat + yak));
}

#[test]
fn text_similarity_by_hand() {
    // M = 8: weight = (1 + ln f)·(ln(9/(df + 1)) + 1).
    // df(cat) = 2: ln 3 + 1. df(dog) = 8: ln 1 + 1 = 1. df(emu) = 0: ln 9 + 1.
    let v = view(
        page("", "cat cat dog"),
        page("", "emu cat dog dog dog"),
        &[("cat", 2), ("dog", 8)],
    );
    let (cat, emu) = (3.0f64.ln() + 1.0, 9.0f64.ln() + 1.0);
    let a = [(1.0 + 2.0f64.ln()) * cat, 1.0];
    let b = [cat, 1.0 + 3.0f64.ln(), emu];
    let dot = a[0] * b[0] + a[1] * b[1];
    let length = (a[0] * a[0] + a[1] * a[1]).sqrt() * (b.iter().map(|x| x * x).sum::<f64>()).sqrt();
    near(text_similarity(&v, 0, 1).unwrap(), dot / length);
    assert_eq!(text_similarity(&v, 0, 1), text_similarity(&v, 1, 0));
}

#[test]
fn one_token_texts() {
    let same = view(page("cat", "cat"), page("cat", "cat"), &[("cat", 2)]);
    near(text_similarity(&same, 0, 1).unwrap(), 1.0);
    // |D| = 1, norm = 0.525, f = 1: 2.2/1.525 in both directions.
    near(keyword_search(&same, 0, 1).unwrap(), 2.2 / 1.525);
    let apart = view(page("cat", "cat"), page("dog", "dog"), &[]);
    near(text_similarity(&apart, 0, 1).unwrap(), 0.0);
    near(keyword_search(&apart, 0, 1).unwrap(), 0.0);
}

#[test]
fn empty_texts_and_queries_score_zero() {
    for text in ["", "cat dog"] {
        let v = view(page("cat", ""), page("cat", text), &[("cat", 2)]);
        near(text_similarity(&v, 0, 1).unwrap(), 0.0);
        near(text_similarity(&v, 1, 0).unwrap(), 0.0);
    }
    let neither = view(page("cat", ""), page("cat", ""), &[]);
    near(keyword_search(&neither, 0, 1).unwrap(), 0.0);
    // No query at all: a zero sum of idf.
    let untitled = view(page("", "cat"), page("", "cat"), &[]);
    near(keyword_search(&untitled, 0, 1).unwrap(), 0.0);
}

#[test]
fn repeated_query_tokens_count_once_and_repeated_text_tokens_count() {
    let df = [("cat", 2), ("dog", 5)];
    let once = view(page("cat dog", "x1"), page("", "cat x2"), &df);
    let twice = view(page("cat dog cat", "x1"), page("", "cat x2"), &df);
    assert_eq!(keyword_search(&once, 0, 1), keyword_search(&twice, 0, 1));
    let more = view(page("cat dog", "x1"), page("", "cat cat"), &df);
    assert!(keyword_search(&more, 0, 1).unwrap() > keyword_search(&once, 0, 1).unwrap());
}

#[test]
fn token_order_does_not_matter() {
    let mut rng = Seeds::default().generator("test/methods/order");
    let vocabulary: Vec<String> = (0..40).map(|i| format!("w{i}")).collect();
    for _ in 0..200 {
        let draw = |rng: &mut crate::seeds::ChaCha20Rng, most: usize| -> Vec<String> {
            (0..rng.gen_range(0..most as u32))
                .map(|_| vocabulary[rng.gen_range(0..40u32) as usize].clone())
                .collect()
        };
        let mut v = view(Page::default(), Page::default(), &[]);
        v.df = vocabulary
            .iter()
            .map(|t| (t.clone(), rng.gen_range(0..=8)))
            .collect();
        for page in &mut v.pages {
            page.text = draw(&mut rng, 60);
            page.title = draw(&mut rng, 8);
        }
        let before = score_all(&v, 0, 1).unwrap();
        assert_eq!(before, score_all(&v, 1, 0).unwrap());
        for page in &mut v.pages {
            page.text.shuffle(&mut rng);
            page.title.shuffle(&mut rng);
        }
        assert_eq!(before, score_all(&v, 0, 1).unwrap());
    }
}

#[test]
fn all_five_come_in_the_named_order() {
    let mut v = view(page("cat", "dog"), page("dog", "cat dog"), &[("cat", 2)]);
    v.pages[0].neighbours = vec![4, 6];
    v.pages[1].neighbours = vec![6];
    v.pages[1].names_other = true;
    let all = score_all(&v, 0, 1).unwrap();
    assert_eq!(NAMES, ["NL", "SN", "NM", "KW", "TS"]);
    assert_eq!(
        all,
        [
            number_of_links(&v, 0, 1).unwrap(),
            shared_neighbours(&v, 0, 1).unwrap(),
            naming(&v, 0, 1).unwrap(),
            keyword_search(&v, 0, 1).unwrap(),
            text_similarity(&v, 0, 1).unwrap(),
        ]
    );
    assert_eq!(
        [all[0].value(), all[1].value(), all[2].value()],
        [2.0, 1.0, 1.0]
    );
}
