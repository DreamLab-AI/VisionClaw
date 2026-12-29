use coanalysis::corpus::Snapshot;
use coanalysis::eligible::{Exclusion, Ground, Key, Rule};
use coanalysis::text::Texts;

use crate::vault::{ix, Vault};

fn with<T>(vault: &Vault, check: impl FnOnce(&Snapshot, &Ground<'_>) -> T) -> T {
    let snapshot = vault.load();
    let texts = Texts::new(&snapshot.corpus);
    check(&snapshot, &Ground::new(&snapshot, &texts))
}

fn exclusion(vault: &Vault, a: &str, b: &str) -> Option<Exclusion> {
    with(vault, |s, g| g.exclusion(ix(s, a), ix(s, b)))
}

#[test]
fn same_as_is_no_edge_and_other_relations_merge() {
    let vault = Vault::default()
        .page(
            "Zorb",
            "same-as: ['[[Vell]]']\nuses: ['[[Gronk]]']",
            "Text.",
        )
        .page("Vell", "", "Text.")
        .page("Gronk", "related-to: ['[[Zorb]]']", "Text.");
    with(&vault, |s, g| {
        let (zorb, vell, gronk) = (ix(s, "Zorb"), ix(s, "Vell"), ix(s, "Gronk"));
        assert_eq!(g.graph().edges().len(), 1);
        assert_eq!(g.graph().neighbours(zorb), [gronk]);
        assert_eq!(g.graph().degree(vell), 0);
        // Neither linked nor unlinked.
        assert!(!g.graph().linked(zorb, vell) && !g.unlinked(zorb, vell));
        assert!(g.unlinked(vell, gronk));
    });
}

#[test]
fn any_wikilink_or_spelling_variant_makes_a_pair_not_unlinked() {
    let vault = Vault::default()
        .page(
            "Zorb",
            "links: ['[[Vell]]', '[[Fremu-Behaviours]]']",
            "A [[Gronk]].",
        )
        .page("Vell", "", "A [[Fremu-Behaviours]].")
        .page("Gronk", "", "Text.")
        .page("Fremu Behavior", "", "Text.");
    with(&vault, |s, g| {
        let [zorb, vell, gronk, fremu] =
            ["Zorb", "Vell", "Gronk", "Fremu Behavior"].map(|p| ix(s, p));
        assert!(!g.unlinked(zorb, vell), "curated");
        assert!(!g.unlinked(gronk, zorb), "body");
        assert!(!g.unlinked(zorb, fremu), "curated variant");
        assert!(g.unlinked(vell, fremu), "a body variant does not count");
        assert!(!g.graph().linked(zorb, vell));
        assert_eq!(g.keys(zorb, vell), [Key::Links]);
        assert!(g.keys(vell, zorb).is_empty());
    });
}

#[test]
fn equivalents_come_from_same_as_shared_names_and_synonym_rules() {
    let others = |v: Vault| {
        v.page("Linker", "uses: ['[[Zorb]]', '[[Gronk]]']", "Text.")
            .page("Gronk", "", "Text.")
    };
    let cases = [
        ("same-as: ['[[Vell]]']", "Vell", ""),
        ("aliases: [Vell Frames]", "Vell", "aliases: [vell-frame]"),
        ("slug: vell-hold", "Vell", "title: Vell Hold"),
        ("", "Zorb (Old)", ""),
    ];
    for (header, other, other_header) in cases {
        let vault = others(Vault::default()).page("Zorb", header, "Text.").page(
            other,
            other_header,
            "Text.",
        );
        assert_eq!(
            exclusion(&vault, "Linker", "Zorb"),
            Some(Exclusion::Equivalent),
            "{header}"
        );
        assert_eq!(exclusion(&vault, "Linker", "Gronk"), None);
    }
    // A reviewed homonym is no likely synonym; a shared name counts even so.
    let vault = others(Vault::default())
        .page("Zorb", "", "Text.")
        .page("Zorb (Old)", "", "Text.")
        .allow("Zorb", "Zorb (Old)");
    assert_eq!(exclusion(&vault, "Linker", "Zorb"), None);
    // Abbreviations do not count.
    let vault = others(Vault::default())
        .page("Zorb", "aliases: [Union of Vell]", "Text.")
        .page("Vell", "aliases: [Upper Older Vat]", "Text.");
    assert_eq!(exclusion(&vault, "Linker", "Zorb"), None);
}

#[test]
fn each_exclusion_applies_and_the_first_is_given() {
    // Each page adds the next reason; dropping the earlier ones shows it.
    let body = "A Zorb. End";
    let linker = |title: &str, header: &str, body: &str| {
        Vault::default()
            .page("Zorb", "is-a: ['[[Mid]]']", "Text.")
            .page("Mid", "is-a: ['[[Linker]]']", "Text.")
            .page("Other", "", "Text.")
            .page(
                "Linker",
                &format!("title: {title}\nuses: ['[[Zorb]]']{header}"),
                body,
            )
    };
    let same = "\nsame-as: ['[[Other]]']";
    let first = |v: Vault| exclusion(&v, "Zorb", "Linker");
    assert_eq!(
        first(linker("Grand Vell", same, body)),
        Some(Exclusion::Equivalent)
    );
    let root = linker("Grand Vell", "\naliases: [Old Zorb Hold]", body);
    assert_eq!(first(root), Some(Exclusion::DomainRoot));
    assert_eq!(
        first(linker("Old Zorbs Hold", "", body)),
        Some(Exclusion::NestedName)
    );
    assert_eq!(first(linker("Linker", "", body)), Some(Exclusion::OverHalf));
    assert_eq!(
        first(linker("Linker", "", "Text.")),
        Some(Exclusion::Derivable)
    );
    let free = Vault::default().page("Zorb", "", "Text.").page(
        "Linker",
        "uses: ['[[Zorb]]']",
        "A Zorb. Two. Three. Four",
    );
    assert_eq!(first(free), None);
}

#[test]
fn half_the_units_may_go_and_an_empty_body_passes() {
    let half = |body: &str| {
        let vault =
            Vault::default()
                .page("Zorb", "", "")
                .page("Linker", "uses: ['[[Zorb]]']", body);
        exclusion(&vault, "Linker", "Zorb")
    };
    assert_eq!(half("A Zorb. Two. Three. Four"), None);
    assert_eq!(half("A Zorb. Two. Three"), Some(Exclusion::OverHalf));
    assert_eq!(half("A Zorb"), Some(Exclusion::OverHalf));
    assert_eq!(half(""), None);
}

#[test]
fn unresolved_roots_are_counted() {
    let vault = Vault::default().page("Grand Vell", "", "Text.");
    with(&vault, |_, g| assert_eq!(g.unresolved_roots(), 1));
}

/// Pages `Pa` to `Pf`, each with one header.
fn chain(headers: [&str; 6]) -> Vault {
    let names = ["Pa", "Pb", "Pc", "Pd", "Pe", "Pf"];
    names
        .iter()
        .zip(headers)
        .fold(Vault::default(), |v, (n, h)| v.page(n, h, "Text."))
}

fn derivable(vault: &Vault, a: &str, b: &str, absent: &[(&str, &str)], rule: Rule) -> bool {
    with(vault, |s, g| {
        let absent: Vec<_> = absent.iter().map(|(p, q)| (ix(s, p), ix(s, q))).collect();
        let found = g.derivations().derivable(ix(s, a), ix(s, b), &absent, rule);
        // Either direction counts, so the order of the pair does not matter.
        assert_eq!(
            found,
            g.derivations().derivable(ix(s, b), ix(s, a), &absent, rule)
        );
        found
    })
}

#[test]
fn the_three_path_forms_derive() {
    use Rule::Registered;
    let isa = |t: &str| format!("is-a: ['[[{t}]]']");
    let req = |t: &str| format!("requires: ['[[{t}]]']");
    let part = |t: &str| format!("has-part: ['[[{t}]]']");
    let run = |steps: &[String]| {
        let mut headers = [""; 6];
        for (slot, step) in headers.iter_mut().zip(steps) {
            *slot = step;
        }
        let last = ["Pa", "Pb", "Pc", "Pd", "Pe", "Pf"][steps.len()];
        derivable(&chain(headers), "Pa", last, &[], Registered)
    };
    assert!(run(&[isa("Pb"), isa("Pc")]), "T+");
    assert!(
        run(&[isa("Pb"), req("Pc"), isa("Pd"), req("Pe"), isa("Pf")]),
        "requires"
    );
    assert!(run(&[isa("Pb"), part("Pc"), isa("Pd")]), "has-part");
    assert!(
        !run(&[part("Pb"), part("Pc")]),
        "has-part is not transitive"
    );
    assert!(!run(&[req("Pb"), part("Pc")]), "no has-part after requires");
    assert!(!run(&[part("Pb"), req("Pc")]), "no requires after has-part");
    assert!(!run(&["uses: ['[[Pb]]']".into()]));
}

#[test]
fn absent_pairs_carry_no_path() {
    let vault = chain([
        "is-a: ['[[Pb]]', '[[Pc]]']\nrequires: ['[[Pb]]']",
        "part-of: ['[[Pa]]']",
        "is-a: ['[[Pb]]']",
        "",
        "",
        "",
    ]);
    let check = |absent: &[_]| derivable(&vault, "Pa", "Pb", absent, Rule::Registered);
    assert!(check(&[("Pa", "Pb")]), "through Pc");
    assert!(check(&[("Pb", "Pc")]), "directly");
    assert!(!check(&[("Pb", "Pa"), ("Pc", "Pb")]));
    assert!(!check(&[("Pb", "Pa"), ("Pa", "Pc")]));
}

#[test]
fn the_wide_rule_adds_depends_on_and_reversed_part_of() {
    use Rule::{Registered, Wide};
    let depends = chain([
        "depends-on: ['[[Pb]]']",
        "requires: ['[[Pc]]']",
        "",
        "",
        "",
        "",
    ]);
    assert!(!derivable(&depends, "Pa", "Pc", &[], Registered));
    assert!(derivable(&depends, "Pa", "Pc", &[], Wide));
    let parts = chain(["is-a: ['[[Pb]]']", "", "part-of: ['[[Pb]]']", "", "", ""]);
    assert!(!derivable(&parts, "Pa", "Pc", &[], Registered));
    assert!(derivable(&parts, "Pa", "Pc", &[], Wide));
    // The flag travels with the eligible pair.
    let flagged = chain([
        "uses: ['[[Pc]]', '[[Pd]]']\ndepends-on: ['[[Pb]]']",
        "requires: ['[[Pc]]']",
        "",
        "",
        "",
        "",
    ]);
    with(&flagged, |s, g| {
        let eligible = g.eligible();
        assert!(eligible.excluded.is_empty() && eligible.counts().is_empty());
        for pair in &eligible.pairs {
            let is_flagged = pair.pages == (ix(s, "Pa"), ix(s, "Pc"));
            assert_eq!(pair.wide, is_flagged);
        }
    });
}
