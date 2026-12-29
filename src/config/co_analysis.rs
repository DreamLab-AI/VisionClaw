//! The switch of the co-analysis experiment (ADR-2279).
//!
//! Its methods have not passed their test, so it is off unless whoever runs the server switches
//! it on, and off in production whatever they say. It is an environment variable and not a stored
//! setting, because a setting can be changed over HTTP. It is read once, when the server starts.

use super::security_profile::{production_determination, ProductionDetermination};

/// Only `1` or `true` switches the experiment on.
pub const CO_ANALYSIS_ENV: &str = "CO_ANALYSIS_EXPERIMENT";

/// Logged once at the start if the variable is set in production. It never quotes the value.
pub const IGNORED_IN_PRODUCTION: &str =
    "CO_ANALYSIS_EXPERIMENT is set and ignored: co-analysis stays off in production (ADR-2279)";

/// Whether the experiment is on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Switch {
    /// No candidate route exists, and no store is made.
    Off,
    /// The variable is set, and production rules apply: the same as [`Self::Off`].
    IgnoredInProduction,
    /// The candidate routes are mounted. Development only.
    On,
}

impl Switch {
    /// Read the variable, and log [`IGNORED_IN_PRODUCTION`] if it was set there.
    pub fn from_env() -> Self {
        // A value that is not Unicode is set too, though it can never mean "on".
        let value = std::env::var_os(CO_ANALYSIS_ENV);
        let value = value.as_ref().map(|v| v.to_string_lossy());
        let switch = Self::of(value.as_deref(), &production_determination());
        if switch == Self::IgnoredInProduction {
            log::warn!("{IGNORED_IN_PRODUCTION}");
        }
        switch
    }

    /// What `value` means under `rules`.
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
        self == Self::On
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
}
