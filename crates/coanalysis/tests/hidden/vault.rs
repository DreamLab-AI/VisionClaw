//! Invented vaults.

use std::fmt::Write as _;
use std::fs;

use coanalysis::corpus::{PageIx, Snapshot};
use coanalysis::seeds::Seeds;
use rand::Rng;

const VOCABULARY: &str = r#"
version: 3
namespace: "urn:ngm:class:"
relations:
  is-a:       { owl: "rdfs:subClassOf", characteristics: [transitive] }
  related-to: { owl: "vc:relatedTo" }
  uses:       { owl: "vc:uses" }
  requires:   { owl: "vc:requires", characteristics: [transitive], restriction: true }
  has-part:   { owl: "vc:hasPart", inverse: part-of, restriction: true }
  part-of:    { owl: "vc:isPartOf", inverse: has-part }
  depends-on: { owl: "vc:dependsOn", characteristics: [transitive] }
  same-as:    { owl: "owl:sameAs" }
scalars:
  domain: { type: text, roots: [grand-vell, no-such-root] }
"#;

/// Pages to write: file stem, frontmatter lines, body.
#[derive(Default)]
pub struct Vault {
    pages: Vec<(String, String, String)>,
    allow: String,
}

impl Vault {
    pub fn page(mut self, stem: &str, header: &str, body: &str) -> Self {
        self.pages.push((stem.into(), header.into(), body.into()));
        self
    }

    /// The same vault with only the pages whose file stem passes.
    pub fn keep(mut self, passes: impl Fn(&str) -> bool) -> Self {
        self.pages.retain(|(stem, _, _)| passes(stem));
        self
    }

    pub fn allow(mut self, a: &str, b: &str) -> Self {
        let _ = writeln!(self.allow, "- [{a}, {b}]");
        self
    }

    pub fn load(&self) -> Snapshot {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::create_dir_all(root.join("knowledge")).unwrap();
        fs::create_dir_all(root.join("ontology")).unwrap();
        let write = |path: &str, text: &str| fs::write(root.join(path), text).unwrap();
        write("ontology/vocabulary.yaml", VOCABULARY);
        write(
            "ontology/collision-allowlist.yaml",
            &format!("allow:\n{}", self.allow),
        );
        write("ontology/collision-decisions.yaml", "decisions: []\n");
        for (stem, header, body) in &self.pages {
            let header = if header.is_empty() {
                String::new()
            } else {
                format!("{header}\n")
            };
            write(
                &format!("knowledge/{stem}.md"),
                &format!("---\ntype: Class\npublic: true\n{header}---\n{body}\n"),
            );
        }
        Snapshot::load(root).unwrap()
    }
}

/// The page with this file stem.
pub fn ix(snapshot: &Snapshot, stem: &str) -> PageIx {
    let pages = &snapshot.corpus.pages;
    pages.iter().position(|p| p.id == stem).unwrap()
}

/// A made-up word for a number, different for each and never a plural.
pub fn word(mut n: usize) -> String {
    const HEADS: [&str; 10] = ["b", "d", "f", "g", "k", "l", "m", "n", "p", "t"];
    const TAILS: [&str; 5] = ["a", "e", "i", "o", "u"];
    let mut out = String::new();
    for _ in 0..4 {
        out.push_str(HEADS[n % 10]);
        out.push_str(TAILS[n / 10 % 5]);
        n /= 50;
    }
    out
}

/// [`word`] with a capital.
pub fn name(n: usize) -> String {
    let word = word(n);
    word[..1].to_uppercase() + &word[1..]
}

/// Shape of a random vault.
pub struct Shape {
    pub pages: usize,
    pub links: usize,
    pub filler: usize,
}

/// A random vault: links that favour low page numbers, a third of them repeated
/// in the source's body, and bodies that also name pages they do not link.
pub fn random(shape: &Shape, purpose: &str) -> Vault {
    let mut rng = Seeds::default().generator(purpose);
    let mut pages: Vec<(Vec<Vec<usize>>, Vec<String>)> =
        vec![(vec![Vec::new(); 4], Vec::new()); shape.pages];
    for _ in 0..shape.links {
        let source = rng.gen_range(0..shape.pages as u32) as usize;
        let near: f64 = rng.gen_range(0.0..1.0);
        let target = (near * near * shape.pages as f64) as usize;
        if source == target {
            continue;
        }
        let key = [0, 0, 0, 1, 1, 2, 3][rng.gen_range(0..7_usize)];
        pages[source].0[key].push(target);
        let sentence = match rng.gen_range(0..9_u32) {
            0 => format!("The [[{}]] turns.", name(target)),
            1 => format!("Here [[{}|that thing]] turns.", name(target)),
            2 => format!("Then {} stops.", name(target)),
            _ => continue,
        };
        pages[source].1.push(sentence);
    }
    let mut vault = Vault::default();
    for (i, (links, mut sentences)) in pages.into_iter().enumerate() {
        for _ in 0..shape.filler {
            let words: Vec<String> = (0..12)
                .map(|_| word(200_000 + rng.gen_range(0..3_000_u32) as usize))
                .collect();
            sentences.push(format!("A{}.", words.join(" ")));
        }
        if rng.gen_range(0..5_u32) == 0 {
            let other = rng.gen_range(0..shape.pages as u32) as usize;
            sentences.push(format!("Also {} waits.", name(other)));
        }
        let mut body = format!("A{} {i} opens the page.\n", word(300_000 + i));
        while !sentences.is_empty() {
            let at = rng.gen_range(0..sentences.len() as u32) as usize;
            body.push_str(&sentences.swap_remove(at));
            body.push_str(if rng.gen_range(0..3_u32) == 0 {
                "\n\n"
            } else {
                " "
            });
        }
        let mut header = format!("domain: d{}\n", i % 2);
        let _ = write!(
            header,
            "generated: {{by: 'process:x/1', via: 'agent:t{}/1'}}",
            i / 2 % 2
        );
        for (key, targets) in ["related-to", "uses", "requires", "is-a"].iter().zip(links) {
            if !targets.is_empty() {
                let list: Vec<String> = targets
                    .iter()
                    .map(|&t| format!("'[[{}]]'", name(t)))
                    .collect();
                let _ = write!(header, "\n{key}: [{}]", list.join(", "));
            }
        }
        vault = vault.page(&name(i), &header, &body);
    }
    vault
}
