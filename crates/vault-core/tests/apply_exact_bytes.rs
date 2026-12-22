//! What a human signs is exactly what is written (VisionClaw ADR-2234): over
//! generated pages with awkward headers, every byte `apply_promotion` changes
//! is in the signed diff, the `status` line or the `verified` block.
//!
//! The oracle reads lines, not YAML: it takes the page as the signed diff
//! leaves it, removes the `status` line and the `verified` block from both
//! texts, and requires the rest to be the same bytes.

use vault_core::apply::{
    apply_promotion, case_id_for, page_digest, Applied, ApplyRefusal, Citation,
};
use vault_core::proposal::{Level, PatchProposal};
use vault_core::roster::Roster;

const HUMAN: &str = "b41654017f6850b13857d19d8ae0e3f88f1365600cab0321e8101c9e92682f7a";
const PAGE: &str = "Invented Page";

/// Header lines whose value a YAML writer would spell differently.
const AWKWARD: &[&str] = &[
    "version: 1.10",
    "ratio: 2.500",
    "code: 0x1F",
    "mode: 0o17",
    "zip: 00123",
    "octal: 0755",
    "exp: 1e3",
    "exp2: 1.0E+05",
    "under: 1_000",
    "date: 2026-12-21",
    "time: 2026-12-21 10:00:00",
    "sexagesimal: 12:30:45",
    "flag: \"true\"",
    "norway: no",
    "yes: 'yes'",
    "null-ish: ~",
    "empty:",
    "quoted: \"a \\u00e9 b\"",
    "single: 'it''s'",
    "spaced:    wide   ",
    "commented: x   # why this",
    "# a comment on its own line",
    "  # an indented comment",
    "",
    "flow: {b: 2, a: 1.0}",
    "flowlist: [ 1.0, 0x0A , 'x' ]",
    "links:\n  - \"[[A]]\"\n  -   '[[B|b]]'",
    "folded: >-\n  one\n  two",
    "literal: |+\n  one\n\n  two\n",
    "nested:\n    deep: 1.50\n    # inside\n    more: 0x0F",
    "\"quoted key\": 1.0",
    "tab: a\tb",
    "plain: one\n  two",
    "nan: .nan",
    "inf: -.inf",
];

/// Header lines the applier may refuse, and must never rewrite.
const REFUSABLE: &[&str] = &[
    "anchor: &a 1.10\nalias: *a",
    "tagged: !!str 1.10",
    // The vault does not load a page holding this.
    "big: 123456789012345678901234567890",
    "dup: 1\ndup: 2",
    "merge: &m {k: 1.10}\n<<: *m",
];

const STATUS: &[&str] = &[
    "",
    "status: draft",
    "status:   draft  ",
    "status: \"draft\"   # reviewed by nobody",
    "status: 'draft'",
    "status:",
    "\"status\": draft",
];

const VERIFIED: &[&str] = &[
    "",
    "verified:",
    "verified: []",
    "verified: [ ]   # none yet",
    "verified:\n- by: process:vault/0.9\n  at: 2026-01-01T00:00:00Z   # first",
    "verified:\n  - by:   process:vault/0.9\n    at: \"2026-01-01T00:00:00Z\"\n    score: 1.10",
];

/// xorshift64*: repeatable, no dependency.
struct Rng(u64);
impl Rng {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        usize::try_from((self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 33) % n as u64).unwrap()
    }
    fn pick<'a>(&mut self, from: &[&'a str]) -> &'a str {
        from[self.below(from.len())]
    }
}

struct Generated {
    before: String,
    after: String,
    refusable: bool,
}

/// A page and the same page with `quality` and one body line changed.
fn page(rng: &mut Rng) -> Generated {
    let mut keys: Vec<&str> = AWKWARD.to_vec();
    let mut parts = vec!["type: Class".to_owned()];
    for _ in 0..rng.below(9) {
        parts.push(keys.remove(rng.below(keys.len())).to_owned());
    }
    let refusable = rng.below(8) == 0;
    if refusable {
        parts.push(rng.pick(REFUSABLE).to_owned());
    }
    for block in [rng.pick(STATUS), rng.pick(VERIFIED), "quality: 0.350"] {
        if !block.is_empty() {
            let at = 1 + rng.below(parts.len());
            parts.insert(at, block.to_owned());
        }
    }
    let end = ["", "\n"][rng.below(2)];
    let body = "\nFirst line.  \n\n---\n\tstatus: draft in the body\nold line\n\nlast";
    let mut text = format!("---\n{}\n---\n{body}{end}", parts.join("\n"));
    if rng.below(3) == 0 {
        text = text.replace('\n', "\r\n");
    }
    if rng.below(4) == 0 {
        text.insert(0, '\u{feff}');
    }
    let after = text
        .replace("quality: 0.350", "quality: 0.550")
        .replace("old line", "new line");
    Generated {
        before: text,
        after,
        refusable,
    }
}

fn lines(text: &str) -> Vec<&str> {
    text.split_inclusive('\n').collect()
}

/// A one-hunk unified diff over texts with the same number of lines.
fn diff(before: &str, after: &str) -> String {
    let (old, new) = (lines(before), lines(after));
    let n = old.len();
    assert_eq!(n, new.len());
    let mut out = format!("--- a/{PAGE}\n+++ b/{PAGE}\n@@ -1,{n} +1,{n} @@\n");
    let mut put = |tag: char, line: &str| {
        out.push(tag);
        out.push_str(line);
        if !line.ends_with('\n') {
            out.push_str("\n\\ No newline at end of file\n");
        }
    };
    for (o, w) in old.iter().zip(&new) {
        if o == w {
            put(' ', o);
        } else {
            put('-', o);
            put('+', w);
        }
    }
    out
}

/// `text` without its `status` line and `verified` block, read line by line:
/// the block is its key line and the lines after it that are indented or
/// begin with `-`, except comments. A header with neither is returned whole.
fn without_permitted(text: &str) -> String {
    let mut out = String::new();
    let (mut in_header, mut in_verified) = (false, false);
    for (i, line) in lines(text).into_iter().enumerate() {
        let bare = line.trim_end_matches(['\n', '\r']);
        if i == 0 {
            in_header = bare.trim_start_matches('\u{feff}') == "---";
        } else if in_header && bare == "---" {
            in_header = false;
            in_verified = false;
        } else if in_header {
            if in_verified && (bare.trim().is_empty() || bare.trim_start().starts_with('#')) {
                out.push_str(line);
                continue;
            }
            if in_verified && bare.starts_with([' ', '-']) {
                continue;
            }
            in_verified = bare.starts_with("verified:");
            if in_verified || bare.starts_with("status:") || bare.starts_with("\"status\":") {
                continue;
            }
        }
        out.push_str(line);
    }
    out
}

fn decide(before: &str, after: &str, level: Level) -> Result<Applied, ApplyRefusal> {
    let roster = Roster::from_yaml_str(&format!(
        "principals:\n  - did: did:nostr:{HUMAN}\n    label: owner\n    kind: human\n"
    ));
    let p = PatchProposal::new(
        level,
        "urn:ngm:class:invented",
        PAGE,
        "why",
        diff(before, after),
        vec![],
        "process:vault/1.0",
        "g",
        "2027-01-01T00:00:00Z",
    )
    .with_base(page_digest(Some(before)));
    let citation = Citation {
        case_id: case_id_for(&p),
        proposal_event_id: "a".repeat(64),
        proposal_signed_at: "2026-12-20T10:00:00Z".into(),
        decision_event_id: "b".repeat(64),
        decision_signed_at: "2026-12-21T10:00:00Z".into(),
        decider: HUMAN.into(),
        human: true,
    };
    apply_promotion(PAGE, Some(before), &p, &citation, &roster)
}

#[test]
fn every_changed_byte_is_in_the_signed_diff_or_a_permitted_field() {
    let mut rng = Rng(0x5EED_2234);
    let (mut applied, mut refused) = (0, 0);
    let mut wrong = Vec::new();
    for n in 0..4000 {
        let g = page(&mut rng);
        let level = if n % 4 == 0 {
            Level::Demotion
        } else {
            Level::Content
        };
        match decide(&g.before, &g.after, level) {
            Ok(a) => {
                applied += 1;
                let status = if level == Level::Demotion {
                    "deprecated"
                } else {
                    "stable"
                };
                assert!(a.text.contains(status), "{}", a.text);
                if without_permitted(&a.text) != without_permitted(&g.after) {
                    wrong.push((g.after, a.text));
                }
            }
            Err(e) => {
                refused += 1;
                assert!(g.refusable, "refused a page it can edit: {e}\n{}", g.before);
            }
        }
    }
    assert!(
        wrong.is_empty(),
        "{} of {applied} applied pages hold bytes the human was not shown; the first:\n--- signed ---\n{}\n--- written ---\n{}",
        wrong.len(),
        wrong[0].0,
        wrong[0].1
    );
    assert!(
        applied > 3000 && refused > 200,
        "applied {applied}, refused {refused}"
    );
}

/// The named cases of the independent review: numbers, a comment, a CRLF
/// header and a byte-order mark, for an amendment and a demotion.
#[test]
fn the_reviewed_spellings_survive() {
    let before = "\u{feff}---\r\nversion: 1.10\r\ncode: 0x1F # hex\r\nmode: 0o17\r\nexp: 1e3\r\nstatus: draft\r\n---\r\nold\r\n";
    for level in [Level::Content, Level::Demotion] {
        let after = before.replace("old", "new");
        let text = decide(before, &after, level).unwrap().text;
        assert_eq!(without_permitted(&text), without_permitted(&after));
    }
}
