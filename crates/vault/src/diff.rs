//! Shared patch rendering for reviewable proposals.
//!
//! [`unified_diff`] renders the diff a `PatchProposal` carries. Its exact
//! inverse — the strict parser and applier that was `vault apply`'s staleness
//! guard — moved to the `ontomark` CLI with the verb (ADR-OM-005; ontomark
//! `docs/DEPRECATION.md` §2.1, row VC-29).

/// Render a unified diff with repository-relative file labels: the changed
/// lines with three lines around each, or the `whole` text.
pub fn unified_diff(name: &str, before: &str, after: &str, whole: bool) -> String {
    let context = if whole { before.lines().count() } else { 3 };
    similar::TextDiff::from_lines(before, after)
        .unified_diff()
        .context_radius(context)
        .header(&format!("a/{name}"), &format!("b/{name}"))
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_labels_are_repository_relative() {
        let diff = unified_diff("Page", "a\n", "b\n", false);
        assert!(diff.starts_with("--- a/Page\n+++ b/Page\n"), "{diff}");
        assert!(diff.contains("-a\n+b\n"), "{diff}");
    }

    #[test]
    fn the_whole_text_is_shown_when_asked() {
        let before: String = (0..40).map(|n| format!("line {n}\n")).collect();
        let after = before.replace("line 20\n", "changed\n");
        for whole in [false, true] {
            let diff = unified_diff("Page", &before, &after, whole);
            assert_eq!(diff.contains(" line 0\n"), whole, "{diff}");
            let file = vault_core::patch::parse(&diff).unwrap().remove(0);
            assert_eq!(file.shows_all_of(&before), whole);
            assert_eq!(file.apply(&before).unwrap(), after);
        }
    }

    #[test]
    fn identical_texts_render_an_empty_diff() {
        assert_eq!(unified_diff("Page", "a\n", "a\n", true), "");
    }
}
