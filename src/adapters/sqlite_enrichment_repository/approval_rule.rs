//! Which signed outcomes approve a case.
//!
//! For every case VisionClaw raises itself that is [`status_for_outcome`]. A
//! vault case (`vault-<digest>`, ADR-2234) asks for one of two opposite
//! things, by its proposal's level, and the forum contract
//! (`nostr-bbs-core` `DecisionOutcome`) gives `promote` and `demote` a meaning
//! of their own: `promote` raises the subject to `status: stable`, `demote`
//! lowers it to `status: deprecated`. So on a demotion proposal `demote`
//! approves and `promote` does not, and on any other proposal it is the other
//! way round. `approve` approves what was proposed, whichever that is.

use super::status_for_outcome;

/// The rule for one case.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ApprovalRule {
    /// [`status_for_outcome`], as for every case but a demotion.
    #[default]
    Standard,
    /// A vault case whose proposal deprecates its page.
    VaultDemotion,
    /// A vault case whose stored proposal has no readable level: what an
    /// approval would approve is unknown, so nothing approves it.
    VaultUnreadable,
}

impl ApprovalRule {
    /// The rule for `case_id`, whose stored body is `body`.
    pub fn of(case_id: &str, body: &serde_json::Value) -> Self {
        if !case_id.starts_with(vault_core::apply::VAULT_CASE_PREFIX) {
            return Self::Standard;
        }
        let level = body.pointer("/proposal/level").cloned().unwrap_or_default();
        match serde_json::from_value::<vault_core::proposal::Level>(level) {
            Ok(vault_core::proposal::Level::Demotion) => Self::VaultDemotion,
            Ok(_) => Self::Standard,
            Err(_) => Self::VaultUnreadable,
        }
    }

    /// The durable status `outcome` gives the case: `approved`, `rejected` or
    /// `reviewed`.
    pub fn status_for(self, outcome: &str) -> &'static str {
        let standard = status_for_outcome(outcome);
        let verb = outcome.trim().to_ascii_lowercase();
        match (self, verb.as_str()) {
            (Self::VaultDemotion, "demote") => "approved",
            (Self::VaultDemotion, "promote") => "reviewed",
            (Self::VaultUnreadable, _) if standard == "approved" => "reviewed",
            _ => standard,
        }
    }

    /// Whether `outcome` approves the case.
    pub fn approves(self, outcome: &str) -> bool {
        self.status_for(outcome) == "approved"
    }

    /// Why `outcome` does not approve the case, when the signed verb names the
    /// opposite of what the case proposes.
    pub fn mismatch(self, outcome: &str) -> Option<&'static str> {
        match (self, outcome.trim().to_ascii_lowercase().as_str()) {
            (Self::VaultDemotion, "promote") => Some(
                "the case proposes to deprecate the page and 'promote' says to raise it to stable, so nothing is \
                 changed; a demotion is applied by 'demote' (or 'approve')",
            ),
            (Self::Standard, "demote") => Some(
                "the case does not propose to deprecate the page, which is what 'demote' says, so nothing is changed; \
                 it is applied by 'promote' (or 'approve'), and a page is deprecated by a proposal made with \
                 `vault propose --level demotion`",
            ),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// Every action of the contract, on each kind of vault proposal and on a
    /// case VisionClaw raised itself.
    #[test]
    fn every_action_on_every_kind_of_case() {
        let case = format!("vault-{}", "a".repeat(64));
        let of = |level: &str| ApprovalRule::of(&case, &json!({ "proposal": { "level": level } }));
        for (action, content, demotion, elevation) in [
            ("approve", "approved", "approved", "approved"),
            ("promote", "approved", "reviewed", "approved"),
            ("demote", "reviewed", "approved", "reviewed"),
            ("reject", "rejected", "rejected", "rejected"),
            ("amend", "reviewed", "reviewed", "reviewed"),
            ("delegate", "reviewed", "reviewed", "reviewed"),
            ("precedent", "reviewed", "reviewed", "reviewed"),
            (" Demote ", "reviewed", "approved", "reviewed"),
            ("", "reviewed", "reviewed", "reviewed"),
        ] {
            assert_eq!(
                of("content").status_for(action),
                content,
                "content {action}"
            );
            assert_eq!(of("schema").status_for(action), content, "schema {action}");
            assert_eq!(
                of("demotion").status_for(action),
                demotion,
                "demotion {action}"
            );
            let own =
                ApprovalRule::of("vc-elev-1", &json!({ "proposal": { "level": "demotion" } }));
            assert_eq!(own.status_for(action), elevation, "elevation {action}");
            for unreadable in [json!({}), json!({ "proposal": { "level": "Demotion!" } })] {
                assert!(
                    !ApprovalRule::of(&case, &unreadable).approves(action),
                    "unreadable {action}"
                );
            }
        }
    }
}
