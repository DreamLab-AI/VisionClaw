//! Stable corpus domain identities shared by publication and live graph consumers.

/// Domain slugs and labels in append-only publication order. Existing IDs 0–5 stay fixed.
pub const DOMAIN_ROOTS: &[(&str, &str)] = &[
    ("artificial-intelligence", "Artificial Intelligence"),
    ("blockchain", "Blockchain"),
    ("spatial-computing", "Spatial Computing"),
    ("robotics", "Robotics"),
    ("distributed-collaboration", "Distributed Collaboration"),
    ("infrastructure", "Infrastructure"),
    ("space-science-and-systems", "Space Science and Systems"),
    (
        "earth-observation-and-geospatial-sensing",
        "Earth Observation and Geospatial Sensing",
    ),
    ("supply-chains-and-logistics", "Supply Chains and Logistics"),
];

/// Ordered slugs derived from the single domain registry.
pub const DOMAIN_SLUGS: &[&str] = &[
    DOMAIN_ROOTS[0].0,
    DOMAIN_ROOTS[1].0,
    DOMAIN_ROOTS[2].0,
    DOMAIN_ROOTS[3].0,
    DOMAIN_ROOTS[4].0,
    DOMAIN_ROOTS[5].0,
    DOMAIN_ROOTS[6].0,
    DOMAIN_ROOTS[7].0,
    DOMAIN_ROOTS[8].0,
];

/// The first of the domains a page names (`domain`, then the older `source-domain`) that is one: a
/// plain name of at most 64 letters, digits, spaces, `-`, `_` and `&`. The key is free text, but it goes out as
/// the node's group and colour, so anything else counts as not written.
pub fn written_domain<'a>(named: impl IntoIterator<Item = Option<&'a str>>) -> Option<String> {
    let plain = |c: char| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_' | '&');
    named
        .into_iter()
        .flatten()
        .map(str::trim)
        .find(|d| {
            d.chars().count() <= 64 && d.chars().any(char::is_alphanumeric) && d.chars().all(plain)
        })
        .map(str::to_string)
}

/// GPU clustering class: zero for unknown, publication domain ID plus one otherwise.
/// Historical short names retain their existing class identities.
#[must_use]
pub fn domain_class_id(domain: &str) -> i32 {
    let canonical = match domain {
        "ai" => "artificial-intelligence",
        "bc" => "blockchain",
        "mv" => "spatial-computing",
        "rb" => "robotics",
        "ngm" => "distributed-collaboration",
        "tc" => "infrastructure",
        "supply-chain" => "supply-chains-and-logistics",
        other => other,
    };
    DOMAIN_SLUGS
        .iter()
        .position(|s| *s == canonical)
        .and_then(|id| i32::try_from(id + 1).ok())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_written_domain_is_a_plain_name() {
        for ok in ["robotics", "supply-chain", "Space Science", "R&D"] {
            assert_eq!(written_domain([Some(ok)]).as_deref(), Some(ok));
        }
        for not in ["", " ", "-", "a: b", "a/b", "a?", "a\nb"] {
            assert_eq!(written_domain([Some(not)]), None, "{not:?}");
        }
        assert!(written_domain([Some("a".repeat(64).as_str())]).is_some());
        assert_eq!(written_domain([Some("a".repeat(65).as_str())]), None);
        for not in ["a: b", ""] {
            let older = written_domain([Some(not), Some(" robotics ")]);
            assert_eq!(older.as_deref(), Some("robotics"));
        }
        assert_eq!(written_domain([None, None]), None);
    }

    #[test]
    fn canonical_and_legacy_names_share_stable_ids_and_space_ids_are_distinct() {
        for (id, alias) in ["ai", "bc", "mv", "rb", "ngm", "tc"].iter().enumerate() {
            assert_eq!(domain_class_id(alias), i32::try_from(id + 1).unwrap());
            assert_eq!(domain_class_id(DOMAIN_SLUGS[id]), domain_class_id(alias));
        }
        assert_eq!(domain_class_id("space-science-and-systems"), 7);
        assert_eq!(
            domain_class_id("earth-observation-and-geospatial-sensing"),
            8
        );
        assert_eq!(domain_class_id("supply-chains-and-logistics"), 9);
        assert_eq!(domain_class_id("supply-chain"), 9);
        assert_eq!(DOMAIN_SLUGS.len(), 9);
        assert_eq!(DOMAIN_SLUGS[8], "supply-chains-and-logistics");
        assert_eq!(DOMAIN_ROOTS[8].1, "Supply Chains and Logistics");
        assert_eq!(domain_class_id(""), 0);
        assert_eq!(domain_class_id("space-science-typo"), 0);
    }
}
