//! A decision no human signed never changes a page a human has reviewed
//! (VisionClaw ADR-2234), however the review is written and whatever the
//! page's status says now.

use vault_core::apply::{apply_promotion, case_id_for, page_digest, Citation};
use vault_core::proposal::{Level, PatchProposal};
use vault_core::roster::Roster;

const HUMAN: &str = "b41654017f6850b13857d19d8ae0e3f88f1365600cab0321e8101c9e92682f7a";
const CUSTODIAN: &str = "94773a699927da1ef879b90843890b1fe0e671ae898163f4337dcbe5f96992c0";
const PAGE: &str = "Invented Page";

/// The refusal code (or `written`) of a custodial change of `before` to `after`.
fn custodial(before: &str, after: &str) -> &'static str {
    let roster = Roster::from_yaml_str(&format!(
        "principals:\n  - did: did:nostr:{HUMAN}\n    label: owner\n    kind: human\n"
    ));
    let whole = |tag: char, text: &str| {
        text.split_inclusive('\n')
            .map(|l| format!("{tag}{l}"))
            .collect::<String>()
    };
    let diff = format!(
        "--- a/{PAGE}\n+++ b/{PAGE}\n@@ -1,{} +1,{} @@\n{}{}",
        before.lines().count(),
        after.lines().count(),
        whole('-', before),
        whole('+', after)
    );
    let p = PatchProposal::new(
        Level::Content,
        "urn:ngm:class:invented",
        PAGE,
        "why",
        diff,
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
        decider: CUSTODIAN.into(),
        human: false,
    };
    apply_promotion(PAGE, Some(before), &p, &citation, &roster)
        .map_or_else(|e| e.code(), |_| "written")
}

#[test]
fn a_page_with_any_human_review_is_left_alone() {
    for status in ["draft", "stable", "deprecated"] {
        for by in [
            format!("did:nostr:{HUMAN}"),
            // A key the roster does not hold, or holds no longer.
            format!("did:nostr:{}", "7".repeat(64)),
            "human:somebody".into(),
            "\"\"".into(),
            "Somebody".into(),
        ] {
            for at in ["2026-01-01T00:00:00Z", "2026-01-01"] {
                let page = format!("---\ntype: Class\nstatus: {status}\nverified:\n- by: {by}\n  at: {at}\n---\nold\n");
                assert_eq!(
                    custodial(&page, &page.replace("old", "new")),
                    "CUSTODIAL_OVER_REVIEW",
                    "{page}"
                );
            }
        }
    }
    // Control: a page only programs have stamped, or a decision applied with
    // no human signer.
    for by in [
        "process:vault/1.0".to_owned(),
        format!("did:nostr:{CUSTODIAN}\n  signer: no human signer"),
    ] {
        let page = format!("---\ntype: Class\nstatus: draft\nverified:\n- by: {by}\n  at: 2026-01-01T00:00:00Z\n---\nold\n");
        assert_eq!(
            custodial(&page, &page.replace("old", "new")),
            "written",
            "{page}"
        );
    }
}

#[test]
fn a_status_in_another_spelling_is_not_added() {
    let page = "---\ntype: Class\nstatus: draft\n---\nold\n";
    for added in ["Status: stable", "<<: {status: stable}", "VERIFIED: []"] {
        let after = page.replace("type: Class\n", &format!("type: Class\n{added}\n"));
        assert_eq!(custodial(page, &after), "CUSTODIAL_OVER_REVIEW", "{added}");
    }
}
