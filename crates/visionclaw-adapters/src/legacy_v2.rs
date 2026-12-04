//! The retired `estate-temporal-v2` binding, named in one place (ADR-2219).
//!
//! Contract v2 wrote versions and closures with a placeholder namespace and its
//! own `dl:` closure terms. Contract v3 uses the upstream terms in
//! [`crate::temporal_vocab`]. Nothing here is written by the application: these
//! constants exist so that the boot guard ([`crate::corpus_history::legacy_forms`])
//! and the store rewrite ([`crate::temporal_rewrite`]) can recognise a store
//! still in the old form. They are the only place the old names appear in code;
//! the repository's check is `git grep 'nova\.dev'`, which lists this file, the
//! frozen fixture under `tests/fixtures/temporal/` and ADR history text, and
//! nothing else.

/// The placeholder host every v2 `temporal:` and `memory:` IRI began with.
pub const PLACEHOLDER_PREFIX: &str = "http://nova.dev/";
/// v2 `temporal:validFrom`.
pub const TEMPORAL_VALID_FROM: &str = "http://nova.dev/temporal#validFrom";
/// v2 `temporal:recordedFrom`.
pub const TEMPORAL_RECORDED_FROM: &str = "http://nova.dev/temporal#recordedFrom";
/// v2 valid-time clock.
pub const MEMORY_VALID_TIME: &str = "http://nova.dev/memory#ValidTime";
/// v2 recorded-time clock.
pub const MEMORY_RECORDED_TIME: &str = "http://nova.dev/memory#RecordedTime";

/// v2 class of a closure record.
pub const DL_CLOSURE: &str = "https://narrativegoldmine.com/ns/dl#Closure";
/// v2 closure → version.
pub const DL_CLOSES_VERSION: &str = "https://narrativegoldmine.com/ns/dl#closesVersion";
/// v2 closure → clock.
pub const DL_CLOSES: &str = "https://narrativegoldmine.com/ns/dl#closes";
/// v2 exclusive valid end of a closure.
pub const DL_VALID_UNTIL: &str = "https://narrativegoldmine.com/ns/dl#validUntil";

/// The four retired `dl:` closure terms.
pub const RETIRED_DL_TERMS: [&str; 4] = [DL_CLOSURE, DL_CLOSES_VERSION, DL_CLOSES, DL_VALID_UNTIL];
