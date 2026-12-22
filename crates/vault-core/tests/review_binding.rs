//! ADR-2024: the VisionClaw adapter uses the shared exact-source review contract.
use ontomark_parse::{certification::content_digest, Document};
use vault_core::{okf::Stamp, page::Page, roster::Roster};

const REVIEWER: &str = "did:nostr:b41654017f6850b13857d19d8ae0e3f88f1365600cab0321e8101c9e92682f7a";

/// A roster in which [`REVIEWER`] is a principal of `kind`.
fn roster(kind: &str) -> Roster {
    Roster::from_yaml_str(&format!(
        "principals:\n  - did: {REVIEWER}\n    label: reviewer\n    kind: {kind}\n"
    ))
}

#[test]
fn stale_review_keeps_historical_protection_and_stamp_metadata() {
    let source = "---\nvalue: 1.00000000000000001\n---\nbody";
    let keys = vec!["value".to_owned()];
    let digest = content_digest(&Document::parse(source), "verified", Some(&keys)).unwrap();
    let yaml = format!("by: {REVIEWER}\nat: 2026-11-15\nkeys: [value]\ncontent_digest: {digest}\n");
    let value: serde_yaml::Value = serde_yaml::from_str(&yaml).unwrap();
    assert_eq!(Stamp::from_yaml(&value).unwrap().to_yaml(), value);
    let stamped = source.replace("\n---\nbody", &format!("\nverified:\n  - by: {REVIEWER}\n    at: 2026-11-15\n    keys: [value]\n    content_digest: {digest}\n---\nbody"));
    let page = Page::parse("a.md", "a.md", "a", &stamped).unwrap();
    assert_eq!(page.review_summary(&roster("human")).current, 1);
    // Only a person's review counts.
    assert_eq!(page.review_summary(&roster("organisation")).current, 0);
    assert_eq!(page.review_summary(&Roster::default()).current, 0);
    let changed = Page::parse(
        "a.md",
        "a.md",
        "a",
        &stamped.replace("1.00000000000000001", "1.00000000000000002"),
    )
    .unwrap();
    assert_eq!(changed.review_summary(&roster("human")).stale, 1);
    assert!(changed
        .review_assessment(&roster("human"))
        .keys
        .contains("value"));
}
