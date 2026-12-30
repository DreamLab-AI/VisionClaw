//! One Debian release as pages, links and texts.
//!
//! A page is a source package. A *need* is a `Depends` or `Pre-Depends`, first
//! alternative; `Recommends`, `Suggests` and `Enhances` are *soft* links.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::Path;
use std::process::Command;
use std::sync::LazyLock;

use coanalysis::names::fold_tokens;
use coanalysis::text::{split_units, text_tokens, SHORTEST_WORD};
use rayon::prelude::*;
use regex::Regex;

/// Usual beginnings and endings of a package name, taken off again and again.
static USUAL: LazyLock<[Regex; 4]> = LazyLock::new(|| {
    [
        r"^lib",
        r"^(python3?|ruby|golang|node|r-cran|r-bioc|haskell|rust|php|fonts|elpa|ocaml)-",
        r"-(perl|java|dev|data|doc|common|utils|tools|clojure)$",
        r"[-.]?[0-9][0-9.]*$",
    ]
    .map(|p| Regex::new(p).expect("fixed pattern compiles"))
});
/// Longest name, in tokens, that is looked for in texts.
const LONGEST_NAME: usize = 8;

/// A release. Pages are numbered in name order; every list of pages is sorted and
/// without repeats.
#[derive(Debug, Clone, Default)]
pub struct Release {
    /// Source names.
    pub names: Vec<String>,
    index: HashMap<String, usize>,
    /// Pages needed.
    pub needs: Vec<Vec<usize>>,
    /// Pages that need it.
    pub needed_by: Vec<Vec<usize>>,
    /// Pages recommended, suggested or enhanced.
    pub soft: Vec<Vec<usize>>,
    /// Pages linked in any way, in either direction.
    pub near: Vec<Vec<usize>>,
    /// Pages named in a relation field as an alternative that is not the first.
    pub alternatives: Vec<Vec<usize>>,
    /// Commonest section of the binaries, first by name if tied.
    pub section: Vec<String>,
    /// Maintainer of the first binary.
    pub maintainer: Vec<String>,
    /// Whether another page is a version of it, by its name.
    pub versioned: Vec<bool>,
    /// The units of the text, each once.
    pub units: Vec<Vec<String>>,
    /// Folded tokens of the text.
    pub tokens: Vec<Vec<String>>,
    /// Distinct folded tokens of its own names.
    pub title_tokens: Vec<Vec<String>>,
    /// Pages that its text names.
    pub naming: Vec<Vec<usize>>,
    /// The name, and it without usual beginnings and endings, as tokens.
    core: Vec<Vec<Vec<String>>>,
    /// The package names by which each page states a need.
    asked: Vec<BTreeSet<String>>,
    /// Which page a package name leads to.
    leads: HashMap<String, usize>,
}

type Record<'t> = HashMap<&'t str, String>;

/// The records of a control file. Folded lines keep their line breaks.
fn records(text: &str) -> impl Iterator<Item = Record<'_>> {
    text.split("\n\n").filter_map(|block| {
        let mut record = Record::new();
        let mut last = "";
        for line in block.lines() {
            if line.starts_with([' ', '\t']) {
                let value = record.get_mut(last)?;
                value.push('\n');
                value.push_str(line);
            } else if let Some((key, value)) = line.split_once(':') {
                last = key;
                record.insert(key, value.trim().to_owned());
            }
        }
        record.contains_key("Package").then_some(record)
    })
}

/// The lines of a description as paragraphs, wrapped lines joined; list and
/// indented lines stand alone.
fn paragraphs(description: &str) -> Vec<String> {
    let mut lines = description.lines();
    let mut out = vec![lines.next().unwrap_or_default().trim().to_owned()];
    let mut open = false;
    for line in lines {
        let text = line.trim();
        let marks = ["- ", "* ", "+ ", "o "];
        let listed = line.starts_with("  ") || marks.iter().any(|mark| text.starts_with(mark));
        if text.is_empty() || text == "." {
            open = false;
        } else if listed {
            let text = text.trim_start_matches(['-', '*', '+']).trim();
            out.push(text.strip_prefix("o ").unwrap_or(text).to_owned());
            open = false;
        } else if open {
            let last = out.last_mut().expect("a paragraph is open");
            last.push(' ');
            last.push_str(text);
        } else {
            out.push(text.to_owned());
            open = true;
        }
    }
    out
}

/// The units of several descriptions, each once by its folded tokens.
fn units(descriptions: &[String]) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for paragraph in descriptions.iter().flat_map(|d| paragraphs(d)) {
        // Signs at the start that Markdown would not read as prose.
        let plain = paragraph.trim_start_matches(['#', '|', '`', '~', '-', '*', '+', ' ', '>']);
        for unit in split_units(plain) {
            let unit = plain[unit.range].trim();
            let folded = fold_tokens(unit);
            if !folded.is_empty() && seen.insert(folded) {
                out.push(unit.to_owned());
            }
        }
    }
    out
}

/// A name and what is left of it without usual beginnings, endings and versions.
fn core(name: &str) -> Vec<Vec<String>> {
    let mut found = BTreeSet::from([fold_tokens(name)]);
    let mut name = name.to_owned();
    loop {
        let before = name.clone();
        for usual in USUAL.iter() {
            name = usual.replace(&name, "").into_owned();
            let tokens = fold_tokens(&name);
            if tokens.concat().len() > 1 {
                found.insert(tokens);
            }
        }
        if name == before {
            return found.into_iter().filter(|t| !t.is_empty()).collect();
        }
    }
}

fn package_of(entry: &str) -> &str {
    let end = entry.find(|c: char| c.is_whitespace() || "(:[".contains(c));
    &entry[..end.unwrap_or(entry.len())]
}

/// Whether `a` holds the tokens of `b` one after another.
fn holds(a: &[String], b: &[String]) -> bool {
    a.windows(b.len()).any(|w| w == b)
}

/// Sort, drop repeats, and give the reverse lists.
fn reversed(lists: &mut [Vec<usize>]) -> Vec<Vec<usize>> {
    let mut back = vec![Vec::new(); lists.len()];
    for (page, list) in lists.iter_mut().enumerate() {
        list.sort_unstable();
        list.dedup();
        for &other in list.iter() {
            back[other].push(page);
        }
    }
    back
}

impl Release {
    /// Read the two lists of a release, packed with `xz` or `bzip2`.
    ///
    /// # Errors
    /// If a file cannot be unpacked.
    pub fn load(packages: &Path, translations: &Path) -> std::io::Result<Self> {
        let unpack = |path: &Path| {
            let tool = if path.extension().is_some_and(|e| e == "bz2") {
                "bzip2"
            } else {
                "xz"
            };
            let out = Command::new(tool).arg("-dc").arg(path).output()?;
            if !out.status.success() {
                return Err(std::io::Error::other(format!("{tool}: {}", out.status)));
            }
            Ok(String::from_utf8_lossy(&out.stdout).into_owned())
        };
        Ok(Self::read(&unpack(packages)?, &unpack(translations)?))
    }

    /// Read `Packages` and `Translation-en`.
    #[must_use]
    pub fn read(packages: &str, translations: &str) -> Self {
        let long: HashMap<(String, String), String> = records(translations)
            .filter_map(|mut r| {
                let text = r.remove("Description-en")?;
                Some(((r.remove("Package")?, r.remove("Description-md5")?), text))
            })
            .collect();
        let mut binaries: BTreeMap<String, Record<'_>> = BTreeMap::new();
        for record in records(packages) {
            binaries.insert(record["Package"].clone(), record);
        }
        let source = |record: &Record<'_>| {
            let source = record.get("Source").unwrap_or(&record["Package"]);
            source.split(' ').next().unwrap_or_default().to_owned()
        };
        let sources: BTreeSet<String> = binaries.values().map(source).collect();
        let names: Vec<String> = sources.into_iter().collect();
        let index: HashMap<String, usize> = names
            .iter()
            .enumerate()
            .map(|(i, n)| (n.clone(), i))
            .collect();

        // A package leads to its source; a virtual name to its provider if there is one.
        let mut provided: HashMap<String, BTreeSet<usize>> = HashMap::new();
        for record in binaries.values() {
            for entry in record.get("Provides").iter().flat_map(|v| v.split(',')) {
                let name = package_of(entry.trim()).to_owned();
                provided
                    .entry(name)
                    .or_default()
                    .insert(index[&source(record)]);
            }
        }
        let mut leads: HashMap<String, usize> = provided
            .into_iter()
            .filter(|(_, by)| by.len() == 1)
            .filter_map(|(name, by)| Some((name, *by.first()?)))
            .collect();
        for (name, record) in &binaries {
            leads.insert(name.clone(), index[&source(record)]);
        }

        let count = names.len();
        let mut needs = vec![Vec::new(); count];
        let mut soft = vec![Vec::new(); count];
        let mut asked = vec![BTreeSet::new(); count];
        let mut alternatives = vec![Vec::new(); count];
        let mut maintainer: Vec<Option<String>> = vec![None; count];
        let mut sections = vec![BTreeMap::<String, usize>::new(); count];
        let mut own_names: Vec<BTreeSet<String>> =
            names.iter().map(|n| BTreeSet::from([n.clone()])).collect();
        let mut texts = vec![Vec::new(); count];
        for (name, record) in &binaries {
            let page = index[&source(record)];
            let field = |key: &str| record.get(key).cloned().unwrap_or_default();
            maintainer[page].get_or_insert_with(|| field("Maintainer"));
            *sections[page].entry(field("Section")).or_insert(0) += 1;
            own_names[page].insert(name.clone());
            let brief = field("Description");
            let text = long.get(&(name.clone(), field("Description-md5")));
            texts[page].push(text.cloned().unwrap_or(brief));
            for (key, hard) in [
                ("Pre-Depends", true),
                ("Depends", true),
                ("Recommends", false),
                ("Suggests", false),
                ("Enhances", false),
            ] {
                for entry in record.get(key).iter().flat_map(|v| v.split(',')) {
                    for later in entry.split('|').skip(1) {
                        let target = leads.get(package_of(later.trim()));
                        alternatives[page].extend(target.filter(|&&t| t != page).copied());
                    }
                    let first = package_of(entry.split('|').next().unwrap_or_default().trim());
                    if hard && !first.is_empty() {
                        asked[page].insert(first.to_owned());
                    }
                    if let Some(&target) = leads.get(first).filter(|&&t| t != page) {
                        let lists = if hard { &mut needs } else { &mut soft };
                        lists[page].push(target);
                    }
                }
            }
        }
        let needed_by = reversed(&mut needs);
        let soft_by = reversed(&mut soft);
        let mut near: Vec<Vec<usize>> = (0..count)
            .map(|p| [&needs[p][..], &needed_by[p], &soft[p], &soft_by[p]].concat())
            .collect();
        reversed(&mut near);
        reversed(&mut alternatives);

        let units: Vec<Vec<String>> = texts.par_iter().map(|t| units(t)).collect();
        let tokens: Vec<Vec<String>> = units
            .par_iter()
            .map(|u| text_tokens(&u.join("\n")))
            .collect();
        let title_tokens = own_names
            .par_iter()
            .map(|names| {
                let tokens = names.iter().flat_map(|n| fold_tokens(n));
                let tokens: BTreeSet<String> =
                    tokens.filter(|t| t.len() >= SHORTEST_WORD).collect();
                tokens.into_iter().collect()
            })
            .collect();
        let section = sections.iter().map(|counts| {
            let most = counts.values().max().copied().unwrap_or(0);
            let first = counts.iter().find(|(_, n)| **n == most);
            first.map(|(s, _)| s.clone()).unwrap_or_default()
        });
        Self {
            section: section.collect(),
            versioned: versions(&names),
            naming: naming(&own_names, &units),
            core: names.iter().map(|n| core(n)).collect(),
            maintainer: maintainer
                .into_iter()
                .map(Option::unwrap_or_default)
                .collect(),
            names,
            index,
            needs,
            needed_by,
            soft,
            near,
            alternatives,
            units,
            tokens,
            title_tokens,
            asked,
            leads,
        }
    }

    /// The page of a source name.
    #[must_use]
    pub fn page(&self, name: &str) -> Option<usize> {
        self.index.get(name).copied()
    }

    /// Pages reached from `from` through needs, and pages that reach it, without the
    /// links between `from` and `hidden`.
    #[must_use]
    pub fn implied(&self, from: usize, hidden: Option<usize>) -> Vec<bool> {
        let mut implied = vec![false; self.names.len()];
        for lists in [&self.needs, &self.needed_by] {
            let mut seen = vec![false; self.names.len()];
            seen[from] = true;
            let mut queue = vec![from];
            while let Some(page) = queue.pop() {
                for &next in &lists[page] {
                    let gone = hidden
                        .is_some_and(|h| (page, next) == (from, h) || (page, next) == (h, from));
                    if !gone && !seen[next] {
                        seen[next] = true;
                        implied[next] = true;
                        queue.push(next);
                    }
                }
            }
        }
        implied
    }

    /// Whether the names of two pages nest, usual beginnings and endings aside.
    #[must_use]
    pub fn nested(&self, a: usize, b: usize) -> bool {
        self.core[a]
            .iter()
            .any(|x| self.core[b].iter().any(|y| holds(x, y) || holds(y, x)))
    }

    /// The package names by which `page` states a need that leads to `target`.
    pub fn asked_for(&self, page: usize, target: usize) -> impl Iterator<Item = &str> {
        let names = self.asked[page].iter().map(String::as_str);
        names.filter(move |n| self.leads.get(*n) == Some(&target))
    }

    /// Whether `page` states a need by this package name.
    #[must_use]
    pub fn asks(&self, page: usize, name: &str) -> bool {
        self.asked[page].contains(name)
    }

    /// The page that a package name leads to.
    #[must_use]
    pub fn leads_to(&self, name: &str) -> Option<usize> {
        self.leads.get(name).copied()
    }
}

/// Pages whose name is that of another page once digits and dots are taken out.
fn versions(names: &[String]) -> Vec<bool> {
    let base = |name: &String| {
        let left: String = name
            .chars()
            .filter(|c| !c.is_ascii_digit() && *c != '.')
            .collect();
        left.trim_matches('-').to_owned()
    };
    let bases: Vec<String> = names.iter().map(base).collect();
    let mut count: HashMap<&str, usize> = HashMap::new();
    for base in &bases {
        *count.entry(base).or_insert(0) += 1;
    }
    bases.iter().map(|base| count[base.as_str()] > 1).collect()
}

/// For each page, the other pages that a unit of its text names.
fn naming(own_names: &[BTreeSet<String>], units: &[Vec<String>]) -> Vec<Vec<usize>> {
    let mut by_name: HashMap<Vec<String>, BTreeSet<usize>> = HashMap::new();
    for (page, names) in own_names.iter().enumerate() {
        for name in names {
            let tokens = fold_tokens(name);
            if tokens.concat().len() > 1 && tokens.len() <= LONGEST_NAME {
                by_name.entry(tokens).or_default().insert(page);
            }
        }
    }
    units
        .par_iter()
        .enumerate()
        .map(|(page, units)| {
            let mut found = BTreeSet::new();
            for unit in units {
                let tokens = fold_tokens(unit);
                for length in 1..=LONGEST_NAME.min(tokens.len()) {
                    for window in tokens.windows(length) {
                        found.extend(by_name.get(window).into_iter().flatten().copied());
                    }
                }
            }
            found.remove(&page);
            found.into_iter().collect()
        })
        .collect()
}
