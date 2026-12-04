//! The vocabulary of temporal contract `estate-temporal-v3` (ADR-2219), in one place.
//!
//! The `temporal:` terms are those of eljeffeg/memory-ontology (CC BY 4.0),
//! namespace `https://w3id.org/agent-memory/temporal#`, tag v0.4.0; `dl:` terms
//! are VisionClaw's own and are limited to the closure's optional reason, the
//! corpus-sync writer marker and the decision-record terms. The retired forms
//! (the placeholder namespace and the `dl:` closure terms) are named in one
//! place only, [`crate::legacy_v2`], which the store rewrite and the boot guard
//! use to recognise an old store.

/// `dl:` namespace (decision layer; the closure reason).
pub const DL_NS: &str = "https://narrativegoldmine.com/ns/dl#";
/// memory-ontology `temporal:` namespace.
pub const TEMPORAL_NS: &str = "https://w3id.org/agent-memory/temporal#";

/// Class of every version and every closure.
pub const TEMPORAL_ASSERTION: &str = "https://w3id.org/agent-memory/temporal#TemporalAssertion";
/// Class of a closing record (also typed [`TEMPORAL_ASSERTION`], because the
/// upstream shapes read asserted types only).
pub const TEMPORAL_CLOSURE: &str = "https://w3id.org/agent-memory/temporal#Closure";
/// A version's valid-time start; on a closure that closes valid time, the end
/// it imposes (built as `xsd:dateTimeStamp`; stored and read back as
/// `xsd:dateTime`, see the tests below).
pub const TEMPORAL_VALID_FROM: &str = "https://w3id.org/agent-memory/temporal#validFrom";
/// When a version or closure was recorded (built as `xsd:dateTimeStamp`; stored
/// and read back as `xsd:dateTime`).
pub const TEMPORAL_RECORDED_FROM: &str = "https://w3id.org/agent-memory/temporal#recordedFrom";
/// Closure → the version it closes.
pub const TEMPORAL_SUPERSEDES: &str = "https://w3id.org/agent-memory/temporal#supersedes";
/// Closure → a clock it closes.
pub const TEMPORAL_CLOSES: &str = "https://w3id.org/agent-memory/temporal#closes";
/// The valid-time clock.
pub const TEMPORAL_VALID_TIME: &str = "https://w3id.org/agent-memory/temporal#ValidTime";
/// The recorded-time clock.
pub const TEMPORAL_RECORDED_TIME: &str = "https://w3id.org/agent-memory/temporal#RecordedTime";

/// Optional application-policy reason on a closure (upstream has no reason term).
pub const DL_REASON: &str = "https://narrativegoldmine.com/ns/dl#reason";

#[cfg(test)]
mod tests {
    use super::*;
    use oxigraph::model::vocab::xsd;
    use oxigraph::model::{GraphName, Literal, NamedNode, Quad};
    use oxigraph::sparql::QueryResults;
    use oxigraph::store::Store;

    #[test]
    fn terms_agree_with_their_namespaces() {
        for (term, local) in [
            (TEMPORAL_ASSERTION, "TemporalAssertion"),
            (TEMPORAL_CLOSURE, "Closure"),
            (TEMPORAL_VALID_FROM, "validFrom"),
            (TEMPORAL_RECORDED_FROM, "recordedFrom"),
            (TEMPORAL_SUPERSEDES, "supersedes"),
            (TEMPORAL_CLOSES, "closes"),
            (TEMPORAL_VALID_TIME, "ValidTime"),
            (TEMPORAL_RECORDED_TIME, "RecordedTime"),
        ] {
            assert_eq!(term, format!("{TEMPORAL_NS}{local}"));
        }
        assert_eq!(DL_REASON, format!("{DL_NS}reason"));
        assert!(TEMPORAL_NS.starts_with("https://w3id.org/agent-memory/"));
    }

    /// The pinned Oxigraph (0.4.11) does not keep `xsd:dateTimeStamp` as a
    /// distinct datatype: `numeric_encoder.rs` encodes both types as one
    /// date-time value and decodes it as `xsd:dateTime`. A literal written as
    /// `xsd:dateTimeStamp` therefore reads back (query, export, dump) as
    /// `xsd:dateTime`. ADR-2219 records this; if an Oxigraph upgrade starts
    /// keeping the datatype, this test flips and the ADR wording changes with it.
    #[test]
    fn date_time_stamp_is_stored_and_read_back_as_date_time() {
        let store = Store::new().unwrap();
        let (s, p) = (
            NamedNode::new_unchecked("urn:t:s"),
            NamedNode::new_unchecked(TEMPORAL_VALID_FROM),
        );
        let written = Literal::new_typed_literal("2026-11-19T13:26:13Z", xsd::DATE_TIME_STAMP);
        assert_eq!(written.datatype(), xsd::DATE_TIME_STAMP);
        store
            .insert(&Quad::new(s, p, written, GraphName::DefaultGraph))
            .unwrap();
        let read = store.iter().next().unwrap().unwrap();
        let oxigraph::model::Term::Literal(read) = read.object else {
            panic!("not a literal");
        };
        assert_eq!(read.datatype(), xsd::DATE_TIME, "read back as xsd:dateTime");
        assert_eq!(read.value(), "2026-11-19T13:26:13Z");
    }

    /// An `xsd:dateTimeStamp` literal compares by value, against both
    /// `xsd:dateTimeStamp` and `xsd:dateTime` literals, in the pinned Oxigraph.
    #[test]
    fn date_time_stamp_compares_by_value_with_date_time() {
        let store = Store::new().unwrap();
        let s = NamedNode::new_unchecked("urn:t:s");
        let p = NamedNode::new_unchecked(TEMPORAL_VALID_FROM);
        let o = Literal::new_typed_literal("2026-11-19T13:26:13Z", xsd::DATE_TIME_STAMP);
        store
            .insert(&Quad::new(s, p, o, GraphName::DefaultGraph))
            .unwrap();
        let ask = |op: &str, rhs: &str| {
            let q = format!(
                "PREFIX t: <{TEMPORAL_NS}> PREFIX xsd: <http://www.w3.org/2001/XMLSchema#> \
                 ASK {{ ?s t:validFrom ?v FILTER (?v {op} {rhs}) }}"
            );
            matches!(store.query(&q).unwrap(), QueryResults::Boolean(true))
        };
        let dt = |v: &str| format!("\"{v}\"^^xsd:dateTime");
        let stamp = |v: &str| format!("\"{v}\"^^xsd:dateTimeStamp");
        for lit in [dt, stamp] {
            assert!(ask("<=", &lit("2026-11-19T13:26:13Z")), "equal instant");
            assert!(ask("<", &lit("2026-11-19T13:26:14Z")));
            assert!(!ask("<", &lit("2026-11-19T13:26:13Z")), "strict");
            assert!(ask(">", &lit("2026-11-19T13:26:12Z")));
            // The same instant written with an offset is equal by value.
            assert!(ask("<=", &lit("2026-11-19T14:26:13+01:00")));
            assert!(ask(">=", &lit("2026-11-19T14:26:13+01:00")));
        }
    }
}
