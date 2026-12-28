use coanalysis::text::{following_unit, split_units, text_tokens, without_urls, Texts, UnitKind};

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
