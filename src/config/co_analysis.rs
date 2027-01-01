//! The switch of the co-analysis experiment (ADR-2279).
//!
//! Its methods have not passed their test, so it is off unless whoever runs the server switches
//! it on, and off in production whatever they say. It is an environment variable and not a stored
//! setting, because a setting can be changed over HTTP. It is read once, when the server starts.
//!
//! A second variable of the same kind, [`OWNER_TRIAL_ENV`], only adds to it: the owner of a corpus
//! may then load questions about its real pages, to try them informally (ADR-2275).

use super::security_profile::{production_determination, ProductionDetermination};

/// Only `1` or `true` switches the experiment on.
pub const CO_ANALYSIS_ENV: &str = "CO_ANALYSIS_EXPERIMENT";

/// Logged once at the start if the variable is set in production. It never quotes the value.
pub const IGNORED_IN_PRODUCTION: &str =
    "CO_ANALYSIS_EXPERIMENT is set and ignored: co-analysis stays off in production (ADR-2279)";

/// Only `1` or `true`, and only beside [`CO_ANALYSIS_ENV`], lets bundles of the real corpus be loaded.
pub const OWNER_TRIAL_ENV: &str = "CO_ANALYSIS_OWNER_TRIAL";

/// As [`IGNORED_IN_PRODUCTION`], for [`OWNER_TRIAL_ENV`].
pub const TRIAL_IGNORED_IN_PRODUCTION: &str =
    "CO_ANALYSIS_OWNER_TRIAL is set and ignored: co-analysis stays off in production (ADR-2279)";

/// Whether the experiment is on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Switch {
    /// No candidate route exists, and no store is made.
    Off,
    /// The variable is set, and production rules apply: the same as [`Self::Off`].
    IgnoredInProduction,
    /// The candidate routes are mounted, for bundles of a made-up corpus. Development only.
    On,
    /// As [`Self::On`], and a bundle of the real corpus may be loaded too.
    OnForOwnerTrial,
}

impl Switch {
    /// Read both variables, and log for each that was set in production that it is ignored.
    pub fn from_env() -> Self {
        let rules = production_determination();
        let read = |name: &str, ignored: &str| {
            // A value that is not Unicode is set too, though it can never mean "on".
            let value = std::env::var_os(name);
            let value = value.as_ref().map(|v| v.to_string_lossy());
            let switch = Self::of(value.as_deref(), &rules);
            if switch == Self::IgnoredInProduction {
                log::warn!("{ignored}");
            }
            switch
        };
        let experiment = read(CO_ANALYSIS_ENV, IGNORED_IN_PRODUCTION);
        experiment.with_trial(read(OWNER_TRIAL_ENV, TRIAL_IGNORED_IN_PRODUCTION))
    }

    /// The experiment's switch together with that of the owner's trial, which does nothing alone.
    #[must_use]
    fn with_trial(self, trial: Self) -> Self {
        match (self, trial) {
            (Self::On, Self::On) => Self::OnForOwnerTrial,
            (experiment, _) => experiment,
        }
    }

    /// What the `value` of one of the variables means under `rules`.
    #[must_use]
    pub fn of(value: Option<&str>, rules: &ProductionDetermination) -> Self {
        match value.map(str::trim).filter(|v| !v.is_empty()) {
            None => Self::Off,
            Some(_) if rules.production => Self::IgnoredInProduction,
            Some(v) if v == "1" || v.eq_ignore_ascii_case("true") => Self::On,
            Some(_) => Self::Off,
        }
    }

    /// Whether the routes and the store may exist.
    #[must_use]
    pub fn is_on(self) -> bool {
        matches!(self, Self::On | Self::OnForOwnerTrial)
    }

    /// Whether a bundle of the real corpus may be loaded.
    #[must_use]
    pub fn takes_real_bundles(self) -> bool {
        self == Self::OnForOwnerTrial
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn under(production: bool, value: Option<&str>) -> Switch {
        let from = "a test".to_string();
        Switch::of(value, &ProductionDetermination { production, from })
    }

    #[test]
    fn only_a_plain_yes_switches_it_on() {
        for (value, on) in [
            (None, false),
            (Some(""), false),
            (Some("  "), false),
            (Some("0"), false),
            (Some("false"), false),
            (Some("yes"), false),
            (Some("on"), false),
            (Some("11"), false),
            (Some("1"), true),
            (Some(" TRUE "), true),
        ] {
            assert_eq!(under(false, value).is_on(), on, "{value:?}");
        }
    }

    #[test]
    fn production_has_it_off_and_says_so_only_if_it_was_set() {
        for value in ["1", "true", "0", "yes"] {
            let switch = under(true, Some(value));
            assert_eq!(switch, Switch::IgnoredInProduction, "{value}");
            assert!(!switch.is_on());
        }
        for value in [None, Some(" ")] {
            assert_eq!(under(true, value), Switch::Off);
        }
    }

    #[test]
    fn real_bundles_need_both_and_are_never_taken_in_production() {
        let yes = Some("1");
        for (production, experiment, trial, wanted) in [
            (false, yes, yes, Switch::OnForOwnerTrial),
            (false, yes, Some(" TRUE "), Switch::OnForOwnerTrial),
            (false, yes, None, Switch::On),
            (false, yes, Some("0"), Switch::On),
            (false, yes, Some("yes"), Switch::On),
            (false, None, yes, Switch::Off),
            (false, Some("0"), yes, Switch::Off),
            (true, yes, yes, Switch::IgnoredInProduction),
            (true, None, yes, Switch::Off),
        ] {
            let switch = under(production, experiment).with_trial(under(production, trial));
            assert_eq!(switch, wanted, "{production} {experiment:?} {trial:?}");
            let both_outside = wanted == Switch::OnForOwnerTrial;
            assert_eq!(switch.takes_real_bundles(), both_outside);
            assert_eq!(switch.is_on(), both_outside || wanted == Switch::On);
        }
    }
}
