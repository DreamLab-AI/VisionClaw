use std::collections::BTreeSet;
use std::fs;

use coanalysis::corpus::Snapshot;
use coanalysis::run::synthetic;
use coanalysis::synth::{Size, Spec};
use coanalysis::text::{
    following_unit, masked_tokens, split_units, text_tokens, without_urls, Passage, Texts, UnitKind,
};

use crate::vault::{ix, Vault};

fn units(body: &str) -> Vec<&str> {
    split_units(body)
        .into_iter()
        .map(|u| &body[u.range])
        .collect()
}

#[test]
fn a_line_is_split_at_sentence_ends() {
    assert_eq!(
        units("One zorb. Two zorbs! Is it? \"Yes.\" [[Vell]] ends. 4 more.\n\nLast"),
        [
            "One zorb.",
            "Two zorbs!",
            "Is it?",
            "\"Yes.\" [[Vell]] ends.",
            "4 more.",
            "Last"
        ]
    );
    // A small letter, or no white space, does not start a unit.
    assert_eq!(
        units("One zorb. two zorbs.Three"),
        ["One zorb. two zorbs.Three"]
    );
    assert!(units(" \n\n").is_empty());
}

#[test]
fn listed_words_letters_and_numbers_end_no_sentence() {
    for word in [
        "e.g", "i.e", "etc", "vs", "cf", "al", "Fig", "No", "Dr", "J", "12", "3.5", "1,200",
    ] {
        let line = format!("See {word}. Vell");
        assert_eq!(units(&line), [line.as_str()], "{word}");
        let line = format!("See ({word}. Vell");
        assert_eq!(units(&line), [line.as_str()], "({word}");
    }
    for word in ["fig", "no", "DR", "JR", "v2", "12%", "U.S"] {
        assert_eq!(units(&format!("See {word}. Vell")).len(), 2, "{word}");
    }
}

#[test]
fn a_unit_never_ends_inside_a_wikilink() {
    assert_eq!(
        units("The [[Zorb Inc. Vell|label. Two]] ends. New"),
        ["The [[Zorb Inc. Vell|label. Two]] ends.", "New"]
    );
}

#[test]
fn lines_have_kinds_and_a_fence_is_one_unit() {
    let body = "# Head. Two\n- item\n* item\n+ item\n1. item\n| a | b |\n#tag\n-not\n\
                ```rust\nLet a. Be\n\n[[Vell]]\n```\nAfter\n~~~\nopen. End";
    let found: Vec<(UnitKind, usize)> =
        split_units(body).iter().map(|u| (u.kind, u.line)).collect();
    use UnitKind::{Bullet, Code, Heading, Prose, TableRow};
    assert_eq!(
        found,
        [
            (Heading, 0),
            (Heading, 0),
            (Bullet, 1),
            (Bullet, 2),
            (Bullet, 3),
            (Prose, 4),
            (TableRow, 5),
            (Prose, 6),
            (Prose, 7),
            (Code, 8),
            (Prose, 9),
            (Code, 10)
        ]
    );
    assert_eq!(units(body)[9], "```rust\nLet a. Be\n\n[[Vell]]\n```");
}

#[test]
fn only_prose_lines_without_a_gap_share_a_paragraph() {
    let body = "One. Two\nthree\n \t\nfour\n# Head\nfive\n- six. Seven\neight\n1. nine\n\
                | ten |\n| eleven |\n```\ncode\n```\ntwelve\n~~~\nopen";
    let found: Vec<usize> = split_units(body).iter().map(|u| u.paragraph).collect();
    assert_eq!(found, [0, 0, 0, 1, 2, 3, 4, 4, 5, 5, 6, 7, 8, 9, 10]);
}

#[test]
fn a_block_takes_the_following_unit_but_no_heading_bullet_or_row() {
    let follows = |body: &str| following_unit(&split_units(body), 0).is_some();
    assert!(follows("One. Two"));
    assert!(follows("One.\n\n\nTwo"));
    assert!(follows("- One\nTwo"));
    assert!(follows("# One\nTwo"));
    // Within one line the kind does not matter.
    assert!(follows("- One. Two"));
    // A fenced block is the first unit of the next non-empty line.
    assert!(follows("One\n```\ncode\n```"));
    assert!(!follows("One\n# Two"));
    assert!(!follows("One\n- Two"));
    assert!(!follows("One\n\n| Two |"));
    assert!(!follows("One"));
}

/// Which units of `body` name the page `stem` with this header.
fn naming(stem: &str, header: &str, body: &str) -> Vec<usize> {
    let snapshot = Vault::default()
        .page(stem, header, "Text.")
        .page("Reader", "", body)
        .load();
    let texts = Texts::new(&snapshot.corpus);
    texts
        .page(ix(&snapshot, "Reader"))
        .blocks(ix(&snapshot, stem))
}

#[test]
fn every_kind_of_name_matches_as_joined_folded_tokens() {
    let header = "title: Quux Frames\naliases: [Blorp Behaviour]\nslug: gronk-hold\n\
                  resource: 'urn:ngm:class:snarf-tail'";
    let body = "- a quuxframe\n- QUUX-frame here\n- the Café, blorp behaviors\n- gronk hold\n\
                - snarf tails\n- Stem Name\n- quux\n- framequux\n- xquux frame\n- https://x.org/quux-frame";
    assert_eq!(naming("Stem Name", header, body), [0, 1, 2, 3, 4, 5, 9]);
}

/// The gap that the pre-freeze review found: a name across a line break or a cut
/// of the splitter names the page in every unit it touches.
#[test]
fn a_name_is_found_across_the_units_of_a_paragraph() {
    let named = |body| naming("Zorb Vell Quux", "", body);
    assert_eq!(named("The Zorb Vell\nQuux turns. Last."), [0, 1]);
    assert_eq!(named("The Zorb\r\nVell\r\nQuux turns."), [0, 1, 2]);
    // The loader reads no link here, and its words stand as written.
    assert_eq!(named("The [[Zorb Vell\nQuux]] turns."), [0, 1]);
    assert_eq!(named("The [[Reader|old Zorb]]\nVell Quux turns."), [0, 1]);
    for apart in [
        "The Zorb Vell\n\nQuux turns.",
        "The Zorb Vell\n- Quux turns.",
        "# Zorb Vell\nQuux turns.",
        "| Zorb Vell |\n| Quux |",
        "Zorb Vell\n```\nQuux\n```",
    ] {
        assert!(named(apart).is_empty(), "{apart}");
    }
    // The splitter cuts this title, in prose and in a bullet.
    let cut = "title: 'Zorb? Vell Quux'\nslug: other";
    assert_eq!(naming("zq", cut, "The Zorb? Vell Quux turns."), [0, 1]);
    assert_eq!(naming("zq", cut, "- One. Zorb? Vell Quux. Two"), [1, 2]);
    // With case too, and an abbreviation introduced across a line.
    assert_eq!(naming("QIT", "", "A Q\nIT and a q\nit"), [0, 1]);
    let body = "A Zorb Vell\n(ZoVe) turns.\n\nZoVe";
    assert_eq!(naming("Zorb Vell", "", body), [0, 1, 2]);
}

/// The words beside a gap show no part of a name that runs over units.
#[test]
fn a_name_across_units_is_masked_in_each() {
    let snapshot = Vault::default()
        .page("Zorb Vell Quux", "", "Text.")
        .page("Reader", "", "One zorb\nvell\nquux two.")
        .load();
    let texts = Texts::new(&snapshot.corpus);
    let body = &snapshot.corpus.pages[ix(&snapshot, "Reader")].body;
    let passage = Passage::new(body, &split_units(body), &snapshot.corpus.resolver);
    assert_eq!(
        masked_tokens(&passage, texts.names()),
        [
            vec!["one", "PAGENAME"],
            vec!["PAGENAME"],
            vec!["PAGENAME", "two"]
        ]
    );
}

/// Where the lines of a paragraph break makes no difference to which pages it
/// names. Before, wrapping hid a name wherever a line ended inside it.
#[test]
fn wrapping_the_lines_of_a_vault_changes_no_page_named() {
    let dir = tempfile::tempdir().unwrap();
    synthetic::write(&Spec::wording_only(Size::Small), dir.path()).unwrap();
    let named = || {
        let corpus = Snapshot::load(dir.path()).unwrap().corpus;
        let texts = Texts::new(&corpus);
        let all: Vec<BTreeSet<usize>> = (0..corpus.pages.len())
            .map(|p| {
                let of = |other: &usize| !texts.page(p).blocks(*other).is_empty();
                (0..corpus.pages.len()).filter(of).collect()
            })
            .collect();
        let units: usize = (0..all.len()).map(|p| texts.page(p).units().len()).sum();
        (all, units)
    };
    let (plain, units) = named();
    for entry in fs::read_dir(dir.path().join("knowledge")).unwrap() {
        let path = entry.unwrap().path();
        let text = fs::read_to_string(&path).unwrap();
        let (header, body) = text.split_at(text[4..].find("\n---\n").unwrap() + 9);
        let mut fenced = false;
        let lines = body.split('\n').map(|line| {
            fenced ^= line.starts_with("```");
            // A link broken by a line end is none to the loader.
            let keep = fenced || line.starts_with(['#', '|', '-', '`']) || line.contains("[[");
            let mut width = 0;
            let words = line.split(' ').map(|word| {
                let wrap = !keep && width + word.len() > 30;
                width = if wrap { 0 } else { width } + word.len() + 1;
                if wrap { "\n" } else { " " }.to_owned() + word
            });
            words.collect::<String>()[1..].to_owned()
        });
        let body = lines.collect::<Vec<_>>().join("\n");
        fs::write(&path, format!("{header}{body}")).unwrap();
    }
    let (wrapped, more_units) = named();
    assert!(
        more_units > units * 5 / 4,
        "{units} units, then {more_units}"
    );
    assert!(plain.iter().map(BTreeSet::len).sum::<usize>() > 1_000);
    assert!(plain == wrapped);
}

#[test]
fn both_parts_of_a_bracketed_name_are_names() {
    let named = |title: &str, body| naming("page", &format!("title: '{title}'"), body);
    let body = "- a zorb vell frame\n- the ZoVF\n- the zovf\n- Zorb Vell Frame (ZoVF)\n- frame";
    assert_eq!(named("Zorb Vell Frame (ZoVF)", body), [0, 1, 3]);
    // Not an abbreviation: an ordinary name.
    assert_eq!(
        named("Zorb (Old Gronk)", "- zorb\n- old gronks\n- old"),
        [0, 1]
    );
    // The slug `zovf` is the abbreviation in other letters (D1, item 1).
    let header = "title: 'Zorb Vell (ZoVF)'\nslug: zovf";
    assert_eq!(naming("page", header, "- zovf\n- ZoVF"), [1]);
    // An alias and the file stem too, and names within the parts.
    assert_eq!(
        naming("Blorp (Snarf)", "title: Quux", "- blorp\n- snarf"),
        [0, 1]
    );
    assert_eq!(
        naming("page", "aliases: ['Blorp (BLP)']", "- blorp\n- BLP"),
        [0, 1]
    );
    assert_eq!(
        named("Zorb (Vell (VLL))", "- zorb\n- vell\n- VLL"),
        [0, 1, 2]
    );
    assert_eq!(
        named("Zorb (Vell) (VLL)", "- zorb\n- vell\n- VLL"),
        [0, 1, 2]
    );
    // A bracket that is not at the end, or holds no word, makes no part.
    assert!(named("Zorb (Old) Vell", "- zorb\n- old").is_empty());
    assert!(named("Zorb Vell (?)", "- zorb\n- vell").is_empty());
}

#[test]
fn an_abbreviation_follows_a_name_that_ends_in_a_sign() {
    let snapshot = Vault::default()
        .page("Zorb (Old)", "", "Text.")
        .page("Vell", "aliases: ['Vell+']", "Text.")
        .page(
            "Other",
            "",
            "A Zorb (Old) (ZOx) is. An old) (NOPE). Vell+ (VPx) and vell, (NOPE) and vell! (NOPE).",
        )
        .load();
    let texts = Texts::new(&snapshot.corpus);
    let cased = |page| &texts.names().page(ix(&snapshot, page)).cased;
    assert_eq!(cased("Zorb (Old)").iter().collect::<Vec<_>>(), ["ZOx"]);
    assert_eq!(cased("Vell").iter().collect::<Vec<_>>(), ["VPx"]);
}

#[test]
fn initials_match_with_case_in_both_forms() {
    let header = "title: Union of the Zorbs in Vell";
    // All words: UotZiV; without small words: UZV. Each also in capitals.
    let body = "- UotZiV\n- UOTZIV\n- UZV\n- UZVs\n- uzv\n- Uzv\n- XUZV\n- U.Z.V.\n- UZV's";
    assert_eq!(naming("Page", header, body), [0, 1, 2, 3, 7, 8]);
    // Two words have no initials.
    assert!(naming("Page", "title: Zorb Vell", "ZV").is_empty());
}

#[test]
fn a_bracketed_string_after_a_name_is_an_abbreviation_everywhere() {
    let snapshot = Vault::default()
        .page("Zorb Vell", "", "Text.")
        .page(
            "Other",
            "",
            "A **zorb vell** (ZoVe) is. The [[Zorb Vell|old thing]] (OTg) too.",
        )
        .page(
            "Chain",
            "",
            "ZoVe (ZVX) and zorb vell, (NOPE), zorb vell (Nope), (ALSO)",
        )
        .page(
            "Reader",
            "",
            "- ZoVe\n- OTgs\n- ZVX\n- NOPE\n- Nope\n- zove\n- old thing",
        )
        .load();
    let texts = Texts::new(&snapshot.corpus);
    let page = ix(&snapshot, "Zorb Vell");
    assert_eq!(texts.page(ix(&snapshot, "Reader")).blocks(page), [0, 1, 2]);
    let cased: Vec<&String> = texts.names().page(page).cased.iter().collect();
    assert_eq!(cased, ["OTg", "ZVX", "ZoVe"]);
}

#[test]
fn short_capital_names_match_with_case_and_their_slug_does_not_undo_it() {
    let body = "- QIT\n- QITs\n- qit\n- Qit\n- QITx\n- [[qit|it]]";
    // The link counts because it resolves, not by its label.
    assert_eq!(naming("QIT", "", body), [0, 1, 5]);
    // Five characters, or a small letter, and the name folds.
    assert_eq!(naming("QITER", "", "- qiter\n- QITER"), [0, 1]);
    assert_eq!(naming("QiT", "", "- qit\n- QIT"), [0, 1]);
    // An alias in small letters is a name of its own.
    assert_eq!(naming("QIT", "aliases: [qit]", "- qit\n- QIT"), [0, 1]);
}

#[test]
fn a_label_names_the_page_in_its_link_only() {
    let body = "- the [[Zorb|round thing]] here\n- a round thing\n- [[Vell|zorb]]\n- [[Zorb#part]]";
    // Unit 2 names it by its label's words; unit 1 does not.
    assert_eq!(naming("Zorb", "", body), [0, 2, 3]);
    // A target hidden by a label is not read, and an unresolved one is no link.
    assert!(naming("Zorb Vell", "", "[[Zorb Vells of old|thing]]").is_empty());
}

#[test]
fn overlapping_blocks_count_a_unit_once() {
    let snapshot = Vault::default()
        .page("Zorb", "", "Text.")
        .page("Reader", "", "One zorb. A zorb. Third. Fourth. Zorb")
        .load();
    let texts = Texts::new(&snapshot.corpus);
    let text = texts.page(ix(&snapshot, "Reader"));
    let blocks = text.blocks(ix(&snapshot, "Zorb"));
    assert_eq!(blocks, [0, 1, 4]);
    assert_eq!(text.removed_by(&blocks), [0, 1, 2, 4]);
    assert!(text.loses_over_half(3));
    assert!(!text.loses_over_half(2));
}

#[test]
fn text_drops_urls_and_single_characters() {
    assert_eq!(
        text_tokens("A zorb (https://x.org/a_(b)/c?d=e) and www.vell.org/x, [t](http://q.r) end"),
        ["zorb", "and", "end"]
    );
    assert_eq!(without_urls("see http://a.b/c"), "see  ");
}
