//! Debian's package lists as a vault that [`crate::corpus`] reads
//! (`PROTOCOL-debian.md` section 2).
//!
//! One page is one source package. Nothing here knows a score.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fmt::Write as _;
use std::io;
use std::path::Path;
use std::sync::LazyLock;

use regex::Regex;

use crate::names::fold_tokens;
use crate::text::split_units;

/// Packages a maintainer needs to be a matching class of its own.
pub const LARGE_MAINTAINER: usize = 100;
/// The matching class of all other maintainers.
pub const SMALL: &str = "small";

/// The relation fields, and the vocabulary's key for each.
const FIELDS: [(&str, &str); 5] = [
    ("Pre-Depends", "requires"),
    ("Depends", "requires"),
    ("Recommends", "related-to"),
    ("Suggests", "related-to"),
    ("Enhances", "related-to"),
];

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
static VERSION: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[-.]?[0-9][0-9.]*(-|$)").expect("fixed pattern compiles"));

/// One source package.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Source {
    /// Its binary packages, sorted.
    pub binaries: Vec<String>,
    /// Names with usual beginnings, endings and versions taken off.
    pub loose_names: BTreeSet<String>,
    /// Most common section of its binaries, first in order if tied.
    pub section: String,
    /// Maintainer of its first binary.
    pub maintainer: String,
    /// The text.
    pub body: String,
    /// Linked sources by relation key.
    pub links: BTreeMap<&'static str, BTreeSet<String>>,
    /// Sources taken as equivalent (one other is enough to join a group).
    pub twin: Option<String>,
    short: BTreeSet<String>,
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
        let listed = line.starts_with("  ")
            || ["- ", "* ", "+ ", "o "]
                .iter()
                .any(|mark| text.starts_with(mark));
        if text.is_empty() || text == "." {
            open = false;
        } else if listed {
            let text = text.trim_start_matches(['-', '*', '+']).trim();
            out.push(format!("- {}", text.strip_prefix("o ").unwrap_or(text)));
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

/// Text that Markdown would not read as prose or a list item.
fn plain(paragraph: &str) -> String {
    let (mark, text) = match paragraph.strip_prefix("- ") {
        Some(text) => ("- ", text),
        None => ("", paragraph),
    };
    let text = text.replace("[[", "[ [").replace("]]", "] ]");
    let text = text.trim_start_matches(['#', '|', '`', '~', '-', '*', '+', ' ', '>']);
    format!("{mark}{text}")
}

/// Join descriptions, each unit once.
fn body<'d>(descriptions: impl Iterator<Item = &'d str>) -> String {
    let mut seen = HashSet::new();
    let mut out = String::new();
    for paragraph in descriptions.flat_map(paragraphs) {
        let paragraph = plain(&paragraph);
        let units: Vec<&str> = split_units(&paragraph)
            .into_iter()
            .map(|unit| &paragraph[unit.range])
            .filter(|unit| {
                let folded = fold_tokens(unit).join(" ");
                !folded.is_empty() && seen.insert(folded)
            })
            .collect();
        if !units.is_empty() {
            let bullet = paragraph.starts_with("- ") && !units[0].starts_with("- ");
            let _ = writeln!(
                out,
                "{}{}\n",
                if bullet { "- " } else { "" },
                units.join(" ")
            );
        }
    }
    out
}

fn loose_names<'n>(names: impl Iterator<Item = &'n str>) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    for name in names {
        let mut name = name.to_owned();
        loop {
            let before = name.clone();
            for usual in USUAL.iter() {
                name = usual.replace(&name, "").into_owned();
                if fold_tokens(&name).concat().len() > 1 {
                    found.insert(name.clone());
                }
            }
            if name == before {
                break;
            }
        }
    }
    found
}

fn source_name(record: &Record<'_>) -> String {
    let source = record.get("Source").unwrap_or(&record["Package"]);
    source.split(' ').next().unwrap_or_default().to_owned()
}

fn package_of(entry: &str) -> &str {
    let end = entry.find(|c: char| c.is_whitespace() || "(:[".contains(c));
    &entry[..end.unwrap_or(entry.len())]
}

/// Read `Packages` and `Translation-en`, both unpacked.
#[must_use]
pub fn read(packages: &str, translations: &str) -> BTreeMap<String, Source> {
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
    let of: HashMap<&str, String> = binaries
        .iter()
        .map(|(name, record)| (name.as_str(), source_name(record)))
        .collect();
    let mut provided: HashMap<&str, BTreeSet<&str>> = HashMap::new();
    for (name, record) in &binaries {
        for entry in record.get("Provides").iter().flat_map(|v| v.split(',')) {
            let virtual_name = package_of(entry.trim());
            provided
                .entry(virtual_name)
                .or_default()
                .insert(&of[name.as_str()]);
        }
    }
    let resolve = |name: &str| -> Option<String> {
        if let Some(source) = of.get(name) {
            return Some(source.clone());
        }
        let by = provided.get(name).filter(|by| by.len() == 1)?;
        by.first().map(|s| (*s).to_owned())
    };
    let mut sources: BTreeMap<String, Source> = BTreeMap::new();
    let mut sections: BTreeMap<String, BTreeMap<String, usize>> = BTreeMap::new();
    let mut texts: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (name, record) in &binaries {
        let id = &of[name.as_str()];
        let source = sources.entry(id.clone()).or_default();
        if source.binaries.is_empty() {
            source.maintainer = record.get("Maintainer").cloned().unwrap_or_default();
        }
        source.binaries.push(name.clone());
        let section = record.get("Section").cloned().unwrap_or_default();
        *sections
            .entry(id.clone())
            .or_default()
            .entry(section)
            .or_insert(0) += 1;
        let short = record.get("Description").cloned().unwrap_or_default();
        source.short.insert(short.to_lowercase());
        let digest = record.get("Description-md5").cloned().unwrap_or_default();
        let text = long.get(&(name.clone(), digest)).cloned().unwrap_or(short);
        texts.entry(id.clone()).or_default().push(text);
        for (field, key) in FIELDS {
            for entry in record.get(field).iter().flat_map(|v| v.split(',')) {
                let first = entry.split('|').next().unwrap_or_default().trim();
                if let Some(target) = resolve(package_of(first)).filter(|t| t != id) {
                    source.links.entry(key).or_default().insert(target);
                }
            }
        }
    }
    for (id, source) in &mut sources {
        source.body = body(texts[id].iter().map(String::as_str));
        let names = std::iter::once(id.as_str()).chain(source.binaries.iter().map(String::as_str));
        source.loose_names = loose_names(names);
        let counts = &sections[id];
        let most = counts.values().max().copied().unwrap_or(0);
        let section = counts.iter().find(|(_, n)| **n == most);
        source.section = section.map(|(s, _)| s.clone()).unwrap_or_default();
    }
    mark_twins(&mut sources);
    sources
}

/// Join sources equal but for a version, or with the same short descriptions.
fn mark_twins(sources: &mut BTreeMap<String, Source>) {
    let mut first: HashMap<String, String> = HashMap::new();
    let mut twins: Vec<(String, String)> = Vec::new();
    for (id, source) in sources.iter() {
        let shorts: Vec<&str> = source.short.iter().map(String::as_str).collect();
        let base = VERSION.replace_all(id, "$1").into_owned();
        for key in [
            format!("name {base}"),
            format!("text {}", shorts.join("\n")),
        ] {
            if key == "name " {
                continue;
            }
            match first.get(&key) {
                Some(other) => twins.push((id.clone(), other.clone())),
                None => {
                    first.insert(key, id.clone());
                }
            }
        }
    }
    for (id, other) in twins {
        if id != other {
            sources.get_mut(&id).expect("a known source").twin = Some(other);
        }
    }
}

const VOCABULARY: &str = r#"version: 3
namespace: "urn:debian:source:"
relations:
  requires: { owl: "vc:requires", characteristics: [transitive], restriction: true }
  related-to: { owl: "vc:relatedTo" }
  same-as: { owl: "skos:exactMatch", emitted: false }
scalars:
  domain: { type: text, required: true, roots: [] }
"#;

/// Write the vault into the empty or missing folder `dir`.
///
/// # Errors
/// [`io::ErrorKind::AlreadyExists`] if `dir` holds anything, or any error of
/// writing.
pub fn write(sources: &BTreeMap<String, Source>, dir: &Path) -> io::Result<()> {
    let knowledge = dir.join("knowledge");
    std::fs::create_dir_all(dir)?;
    if std::fs::read_dir(dir)?.next().is_some() {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "the folder is not empty",
        ));
    }
    std::fs::create_dir_all(&knowledge)?;
    std::fs::create_dir_all(dir.join("ontology"))?;
    let put = |name: &str, text: &str| std::fs::write(dir.join(name), text);
    put(
        "vault.toml",
        "[vault]\nname = \"debian\"\n\n[vocabulary]\npath = \"ontology/vocabulary.yaml\"\n",
    )?;
    put("ontology/vocabulary.yaml", VOCABULARY)?;
    put("ontology/collision-allowlist.yaml", "allow: []\n")?;
    put("ontology/collision-decisions.yaml", "decisions: []\n")?;
    let mut sizes: HashMap<&str, usize> = HashMap::new();
    for source in sources.values() {
        *sizes.entry(&source.maintainer).or_insert(0) += 1;
    }
    // A JSON string is a YAML string.
    let quoted = |s: &str| serde_json::Value::from(s).to_string();
    for (id, source) in sources {
        let large = sizes[source.maintainer.as_str()] >= LARGE_MAINTAINER;
        let group = if large {
            source.maintainer.as_str()
        } else {
            SMALL
        };
        let mut page = format!(
            "---\ntype: Class\ntitle: {0}\nresource: {1}\nslug: {2}\npublic: true\ndomain: {3}\n\
             generated:\n  by: process:debian/1\n  via: {4}\nmatch-group: {5}\n",
            quoted(id),
            quoted(&format!("urn:debian:source:{id}")),
            quoted(&crate::debian::slug(id)),
            quoted(&source.section),
            quoted(&source.maintainer),
            quoted(group),
        );
        let mut list = |key: &str, values: &mut dyn Iterator<Item = String>| {
            let values: Vec<String> = values.map(|v| format!("  - {}\n", quoted(&v))).collect();
            if !values.is_empty() {
                let _ = write!(page, "{key}:\n{}", values.concat());
            }
        };
        list(
            "aliases",
            &mut source.binaries.iter().filter(|b| *b != id).cloned(),
        );
        list("loose-names", &mut source.loose_names.iter().cloned());
        for (key, targets) in &source.links {
            list(key, &mut targets.iter().map(|t| format!("[[{t}]]")));
        }
        list(
            "same-as",
            &mut source.twin.iter().map(|t| format!("[[{t}]]")),
        );
        let _ = write!(page, "---\n{}", source.body);
        std::fs::write(knowledge.join(format!("{id}.md")), page)?;
    }
    Ok(())
}

/// A slug that keeps `+` and `.` apart, so that no two sources share one.
fn slug(id: &str) -> String {
    id.replace('+', "-plus-").replace('.', "-dot-")
}

#[cfg(test)]
mod tests {
    use super::*;

    const PACKAGES: &str = "\
Package: libfoo2-dev
Source: foo-2 (2.1)
Maintainer: A Team
Section: libdevel
Description: Foo headers
Description-md5: 1
Depends: libbar1 (>= 1) | libbaz, foo-data:any, libfoo2
Suggests: ghost

Package: libfoo2
Source: foo-2
Maintainer: A Team
Section: libs
Description: Foo library
Description-md5: 2

Package: libbar1
Source: bar
Maintainer: B
Section: libs
Description: Bar
Description-md5: 3
Provides: ghost (= 1)

Package: foo-3
Maintainer: B
Section: libs
Description: Other
Description-md5: 4
";
    const LONG: &str = "\
Package: libfoo2-dev
Description-md5: 1
Description-en: Foo headers
 These are the headers
 of Foo. They need Bar.
 .
  - one
  - two

Package: libfoo2
Description-md5: 2
Description-en: Foo library
 They need Bar. It is fast.
";

    #[test]
    fn sources_links_and_text() {
        let all = read(PACKAGES, LONG);
        let foo = &all["foo-2"];
        assert_eq!(foo.binaries, ["libfoo2", "libfoo2-dev"]);
        assert_eq!(foo.section, "libdevel");
        assert_eq!(foo.links["requires"], BTreeSet::from(["bar".to_owned()]));
        assert_eq!(foo.links["related-to"], BTreeSet::from(["bar".to_owned()]));
        assert_eq!(
            foo.body,
            "Foo library\n\nThey need Bar. It is fast.\n\nFoo headers\n\n\
             These are the headers of Foo.\n\n- one\n\n- two\n\n"
        );
        assert!(foo.loose_names.contains("foo"));
        assert_eq!(
            foo.twin.as_deref().or(all["foo-3"].twin.as_deref()),
            Some("foo-2")
        );
        assert_eq!(all["bar"].twin, None);
    }
}
