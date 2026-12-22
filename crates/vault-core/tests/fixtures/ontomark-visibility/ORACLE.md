# Regenerating `generated.json`

`cases.json` is ontomark's own table. `generated.json` goes beyond it: 600
generated pages (300 public, 300 not), each with the answer ontomark's compiler
gives under vocabulary 3 (`check::v3::state::is_published_in`). VisionClaw's
readers must give the same answer.

ontomark's rule is not in the published `ontomark-parse` (0.1.5), so it cannot
be a dev-dependency here. The harness is a throwaway crate OUTSIDE this
workspace that links an ontomark checkout and VisionClaw, compares them over
any number of pages under vocabularies 3, 2 and none, and writes the rows. The
seed is fixed, so a run is repeatable.

1. Put the two files below in a scratch directory and copy ontomark's
   `Cargo.lock` beside `Cargo.toml`.
2. `cargo run --offline -- 200000 rows.json 600`. It prints every kind of
   disagreement with its count and shortest example.
3. Write `rows.json` here as `generated.json`, one row to a line.

Result on 2026-12-21, ontomark commit as in `PROVENANCE.md`: 200,000 pages,
600,000 comparisons, 144,578 of them public. The page build
(`Page::is_public`) disagreed 0 times. The domain reader (`vault::parse`)
disagreed 6,312 times, all one way and for one reason: it reads a page that
starts with a byte-order mark as having no header, so it holds back a page
ontomark publishes.

## `Cargo.toml`

```toml
[package]
name = "vis-harness"
version = "0.0.0"
edition = "2021"
publish = false
[dependencies]
ontomark-compile = { path = "<ontomark checkout>/crates/ontomark-compile" }
vault-core = { path = "<this repository>/crates/vault-core" }
visionclaw-domain = { path = "<this repository>/crates/visionclaw-domain" }
serde_json = "1"
proptest = "1"
[workspace]
```

## `src/main.rs`

```rust
//! ontomark's compiler rule against VisionClaw's, over generated pages.
//! Usage: vis-harness <cases> [<table.json> <rows>]
use ontomark_compile::check::v3::state::is_published_in;
use ontomark_compile::input::page as om;
use ontomark_compile::input::vocabulary::Vocabulary;
use proptest::prelude::*;
use proptest::strategy::ValueTree;
use proptest::test_runner::{Config, RngAlgorithm, TestRng, TestRunner};
use std::collections::BTreeMap;

const WORDS: &[&str] = &["public","public","public","true","true","true","private","shared","false","yes","no","on","1","0","1.0","null","~","","world"];
const TAGS: &[&str] = &["","","","","","!!str ","!!bool ","!str ","!<tag:yaml.org,2002:str> ","!!null ","&a "];
const DIRS: &[&str] = &["sub","a","misc","_misc","Misc","miscellany","journals","templates","bases","assets",".trash",".obsidian","working","knowledge","bak"];
const FILES: &[&str] = &["X.md","misc.md","journals.md",".hidden.md","A B.md","misc\\X.md","a\\X.md"];
const EXTRAS: &[&str] = &["","","","","","note: \u{7f}\n","note: *a\n","note: !!str x\n","public: true\n","visibility: public\n","\"public\": true\n","? public\n: true\n","# public: false\n","<<: {public: true}\n","tags: [a, b]\n","note: |\n  public: false\n"," bad\n"];

fn value(plain: &'static [&'static str]) -> impl Strategy<Value = String> {
    prop_oneof![3 => prop::sample::select(plain).prop_map(str::to_owned), 1 => scalar()]
}
fn scalar() -> impl Strategy<Value = String> {
    (prop::sample::select(WORDS), 0usize..8, 0usize..12, prop::sample::select(TAGS), 0usize..6).prop_map(|(w, case, style, tag, c)| {
        let w = match case { 0 => { let mut i = w.chars(); i.next().map_or_else(String::new, |f| f.to_uppercase().collect::<String>() + i.as_str()) } 1 => w.to_uppercase(), _ => w.to_owned() };
        let note = if c == 0 { " # a comment" } else { "" };
        match style { 1 => format!("{tag}'{w}'{note}"), 2 => format!("{tag}\"{w}\"{note}"), 3 => format!("{tag}|\n  {w}"), 4 => format!("{tag}>-\n  {w}"), 5 => format!("{tag}[{w}]{note}"), 6 => format!("{tag}{{v: {w}}}{note}"), _ => format!("{tag}{w}{note}") }
    })
}
fn path() -> impl Strategy<Value = String> {
    (prop::collection::vec(prop_oneof![3 => prop::sample::select(&["sub","a","b c"][..]), 1 => prop::sample::select(DIRS)], 0..4), prop_oneof![2 => Just("X.md"), 1 => prop::sample::select(FILES)]).prop_map(|(d, f)| { let mut p = d.join("/"); if !p.is_empty() { p.push('/'); } p + f })
}
type Case = (Option<String>, Option<String>, bool, String, String, String, usize, bool);
fn case() -> impl Strategy<Value = Case> {
    (prop::option::weighted(0.8, value(&["true"])), prop::option::weighted(0.7, value(&["public"])), any::<bool>(), path(),
     prop_oneof![2 => Just(String::new()), 1 => prop::sample::select(EXTRAS).prop_map(str::to_owned)], prop_oneof![2 => Just(String::new()), 1 => prop::sample::select(EXTRAS).prop_map(str::to_owned)], 0usize..28, any::<bool>())
}
fn text((public, vis, _, _, before, after, shape, order): &Case) -> String {
    let p = public.as_ref().map_or(String::new(), |v| format!("public: {v}\n"));
    let v = vis.as_ref().map_or(String::new(), |v| format!("visibility: {v}\n"));
    let f = if *order { format!("{p}{v}") } else { format!("{v}{p}") };
    let t = format!("---\ntype: Note\n{before}{f}{after}---\nBody.\n");
    match shape { 0 => t.replace('\n', "\r\n"), 1 => format!("\u{feff}{t}"), 2 => t.replace("---\nBody", "--- \nBody"), 3 => t.replace("---\nBody", "...\nBody"), 4 => t.replace("---\nBody", "Body"), 5 => format!("\n{t}"), 6 => t.replacen("---\n", "--- \n", 1), _ => t }
}
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let n: usize = a[1].parse().unwrap();
    let yaml = |v: u32| Vocabulary::from_yaml_str(&format!("version: {v}\nnamespace: \"urn:ngm:class:\"\ntypes:\n  Class: {{ owl: \"owl:Class\" }}\nrelations:\n  is-a: {{ owl: \"rdfs:subClassOf\" }}\n")).unwrap();
    let vocabs = [(Some(3), Some(yaml(3))), (Some(2), Some(yaml(2))), (None, None)];
    let mut runner = TestRunner::new_with_rng(Config::default(), TestRng::from_seed(RngAlgorithm::ChaCha, &[45; 32]));
    let (mut diff, mut published) = (BTreeMap::<String, (usize, String)>::new(), 0usize);
    let mut compared = 0usize;
    let mut rows = Vec::new();
    let keep: usize = a.get(3).map_or(0, |r| r.parse().unwrap());
    let (mut yes, mut no) = (0, 0);
    let strat = case();
    for _ in 0..n {
        let c = strat.new_tree(&mut runner).unwrap().current();
        let t = text(&c);
        let (working, path) = (c.2, &c.3);
        let dir = if working { "working" } else { "knowledge" };
        let repo = format!("{dir}/{path}");
        for (ver, vocab) in &vocabs {
            let ok = if working { om::VaultKind::Working } else { om::VaultKind::Knowledge };
            let id = path.strip_suffix(".md").unwrap_or(path);
            let theirs = om::Page::parse(format!("/v/{path}"), path, id, &t).is_ok_and(|p| is_published_in(&p, ok, vocab.as_ref()));
            let vk = if working { vault_core::page::VaultKind::Working } else { vault_core::page::VaultKind::Knowledge };
            let build = vault_core::page::parse_page(dir, &repo, &t).is_ok_and(|p| p.is_public(vault_core::visibility::Rules::for_page(vk, *ver)));
            let gate = visionclaw_domain::vault::parse(&t, visionclaw_domain::vault::Rules::for_path(&repo, *ver)).public;
            compared += 1; published += usize::from(theirs);
            for (who, ours) in [("vault-core page", build), ("domain gate", gate)] {
                if ours != theirs {
                    let e = diff.entry(format!("{who}: VisionClaw {ours}, ontomark {theirs}, byte-order mark {}", t.starts_with('\u{feff}'))).or_insert((0, String::new()));
                    e.0 += 1; if e.1.is_empty() || t.len() + repo.len() < e.1.len() - 20 { e.1 = format!("{ver:?} {repo}\n{t:?}"); }
                }
            }
            if *ver == Some(3) && ((theirs && yes < keep / 2) || (!theirs && no < keep / 2)) {
                if theirs { yes += 1 } else { no += 1 }
                rows.push(serde_json::json!({"path": repo, "text": t, "public": theirs}));
            }
        }
    }
    println!("generated pages {n}, comparisons {compared}, ontomark publishes {published}, kinds of disagreement {}", diff.len());
    for (k, (n, ex)) in &diff { println!("{n:>8}  {k}\n          e.g. {ex}"); }
    if let Some(out) = a.get(2) { std::fs::write(out, serde_json::to_string_pretty(&rows).unwrap() + "\n").unwrap(); println!("wrote {} rows ({yes} public)", rows.len()); }
}
```
