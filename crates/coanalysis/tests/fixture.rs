//! A whole census over an invented vault.

use std::fs;
use std::path::Path;

use coanalysis::census::{Census, Parameters};
use coanalysis::corpus::{Cause, Match, PairRelation, Snapshot, Target};
use coanalysis::{inferred, report};

const VOCABULARY: &str = r#"
version: 3
namespace: "urn:ngm:class:"
relations:
  is-a:     { owl: "rdfs:subClassOf" }
  has-part: { owl: "vc:hasPart", inverse: part-of }
  part-of:  { owl: "vc:isPartOf", inverse: has-part }
  supports: { owl: "vc:supports" }
  supported-by: { owl: "vc:supportedBy", inverse: supports }
scalars:
  domain: { type: text }
"#;

fn page(root: &Path, id: &str, header: &str, body: &str) {
    let public = if header.contains("public:") {
        ""
    } else {
        "public: true\n"
    };
    fs::write(
        root.join("knowledge").join(format!("{id}.md")),
        format!("---\ntype: Class\n{public}{header}---\n{body}\n"),
    )
    .unwrap();
}

fn vault() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::create_dir_all(root.join("knowledge")).unwrap();
    fs::create_dir_all(root.join("ontology")).unwrap();
    fs::write(root.join("ontology/vocabulary.yaml"), VOCABULARY).unwrap();
    fs::write(
        root.join("ontology/collision-allowlist.yaml"),
        "allow:\n- [Vell, Vells]\n",
    )
    .unwrap();
    fs::write(
        root.join("ontology/collision-decisions.yaml"),
        "decisions:\n- {action: merge, winner: Zorb, loser: Zorblet, mode: append}\n",
    )
    .unwrap();
    page(
        root,
        "Zorb",
        "aliases: [Zorblet]\ndomain: vellish\ngenerated: {by: 'process:x/1', via: 'agent:maker/1'}\n\
         has-part: ['[[Quux Frame]]']\nis-a: ['[[Blorp]]']\n\
         sources: [{id: s, resource: 'https://example.org/a'}]\n",
        "A zorb is held by a [[Quux Frame]] in all the usual invented cases here.\n\n\
         A blorp is named in words.",
    );
    page(
        root,
        "Quux Frame",
        "domain: vellish\ngenerated: {by: 'process:x/1', via: 'agent:maker/2'}\n\
         part-of: ['[[zorb|Zorb]]']\n\
         supports: ['[[quux-frames]]', '[[quux-frame]]', '[[Hidden Thing]]', '[[no-such-slug]]', '[[Quux Frame]]']\n",
        "Text.",
    );
    page(root, "Blorp", "is-a: ['[[Gronk]]']\n", "Text.");
    page(root, "Gronk", "", "Text.");
    page(root, "Zorb (Z)", "", "Text.");
    page(root, "Hidden Thing", "public: false\n", "Secret.");
    dir
}

#[test]
fn links_resolve_by_the_documented_rules_and_inverses_merge() {
    let dir = vault();
    let snapshot = Snapshot::load(dir.path()).unwrap();
    let corpus = &snapshot.corpus;
    assert_eq!(corpus.pages.len(), 5);
    assert_eq!(corpus.non_public_pages, 1);
    let ix = |title: &str| corpus.pages.iter().position(|p| p.title == title).unwrap();
    let (zorb, frame) = (ix("Zorb"), ix("Quux Frame"));

    let causes: Vec<Cause> = corpus
        .links
        .iter()
        .filter_map(|l| match &l.target {
            Target::Unresolved { cause, .. } => Some(*cause),
            Target::Page { .. } => None,
        })
        .collect();
    assert_eq!(
        causes,
        [Cause::Variant, Cause::NonPublicPage, Cause::UnknownSlug]
    );
    assert!(corpus.links.iter().any(|l| matches!(
        l.target,
        Target::Page { page, via: Match::Slug, .. } if page == frame
    )));
    assert!(matches!(
        corpus.resolver.resolve("zorblet#part", None),
        Target::Page { page, via: Match::Alias, .. } if page == zorb
    ));

    // `has-part` and its inverse `part-of` are one relation of one pair.
    let (a, b) = (zorb.min(frame), zorb.max(frame));
    let pair = corpus.pairs.iter().find(|p| (p.a, p.b) == (a, b)).unwrap();
    let has_part = corpus
        .relations
        .iter()
        .position(|r| r.key == "has-part")
        .unwrap();
    assert_eq!(
        pair.relations,
        [PairRelation {
            relation: has_part,
            forward: zorb == a
        }]
    );
    let supported_by = corpus
        .relations
        .iter()
        .find(|r| r.key == "supports")
        .unwrap();
    assert!(supported_by.inverse.is_some(), "one-sided inverse is read");
}

#[test]
fn census_counts_without_names_and_repeats_byte_for_byte() {
    let dir = vault();
    let parameters = Parameters {
        corpus_commit: "invented".into(),
        community_seed: 1,
    };
    let take = || {
        let snapshot = Snapshot::load(dir.path()).unwrap();
        let census = Census::take(&snapshot, &parameters).unwrap();
        (
            serde_json::to_string(&census.public).unwrap(),
            serde_json::to_string(&census.private).unwrap(),
            census,
        )
    };
    let (public, private, census) = take();
    let (again_public, again_private, _) = take();
    assert_eq!((&public, &private), (&again_public, &again_private));

    let markdown = report::markdown(&census.public);
    for name in [
        "Zorb", "Quux", "Blorp", "Gronk", "Hidden", "maker", "vellish",
    ] {
        assert!(!public.contains(name), "public JSON names {name}");
        assert!(!markdown.contains(name), "public Markdown names {name}");
    }
    let v = &census.public;
    assert_eq!(v["size"]["public_pages"], 5);
    assert_eq!(v["pairs"]["linked_pairs"], 3);
    assert_eq!(v["pairs"]["unlinked_pairs_with_a_shared_neighbour"], 2);
    assert_eq!(v["components_typed"]["count"], 2);
    assert_eq!(v["sources"]["pages_with_a_source"], 1);
    assert_eq!(v["stamped_tools"]["distinct_names"], 1);
    assert_eq!(v["stamped_tools"]["distinct_via_values"], 2);
    assert_eq!(v["stamped_tools"]["linked_pairs_same_tool"], 1);
    assert_eq!(v["relations"]["has-part"]["repeated_in_either_body"], 1);
    assert_eq!(
        v["repetition"]["linked_pairs_where_text_names_the_other"],
        1
    );
    assert_eq!(
        v["names"]["likely_synonym_pairs_by_rule"]["qualified_form"],
        1
    );
    assert_eq!(v["names"]["merged_names_gone_but_still_resolving"], 1);
}

#[test]
fn inferred_links_come_from_the_public_closure() {
    let dir = vault();
    let snapshot = Snapshot::load(dir.path()).unwrap();
    let vocabulary =
        vault_core::Vocabulary::load(dir.path().join("ontology/vocabulary.yaml")).unwrap();
    let counts = inferred::count(&snapshot.vault, &vocabulary, "abc");
    assert_eq!(counts.direct_parent_links, 2);
    assert_eq!(counts.inferred_superclass_links, 1);
}
