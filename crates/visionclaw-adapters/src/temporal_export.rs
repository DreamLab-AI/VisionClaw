//! Export of the provenance graph in a form that passes upstream's temporal
//! shapes (ADR-2219).
//!
//! The pinned Oxigraph (0.4.11) keeps no `xsd:dateTimeStamp`: every such literal
//! it stores comes back, from a query, an export or a dump, as `xsd:dateTime`.
//! Upstream's shapes require `xsd:dateTimeStamp` on `temporal:validFrom` and
//! `temporal:recordedFrom`, so a plain dump of the store fails them although the
//! instants are right. [`export_provenance`] returns the graph's quads with those
//! two predicates' literals retyped to `xsd:dateTimeStamp`, which is lossless:
//! the builders only ever write whole-second UTC instants with an explicit `Z`.

use oxigraph::model::vocab::xsd;
use oxigraph::model::{GraphNameRef, Literal, NamedNodeRef, Quad, Term};
use oxigraph::store::Store;

use crate::provenance_writer::GRAPH_PROVENANCE;
use crate::temporal_vocab::{TEMPORAL_RECORDED_FROM, TEMPORAL_VALID_FROM};

/// Whether a lexical `xsd:dateTime` carries an explicit timezone, which an
/// `xsd:dateTimeStamp` must.
fn has_timezone(lexical: &str) -> bool {
    lexical.ends_with('Z')
        || lexical
            .get(lexical.len().saturating_sub(6)..)
            .is_some_and(|tail| {
                let b = tail.as_bytes();
                b.len() == 6 && (b[0] == b'+' || b[0] == b'-') && b[3] == b':'
            })
}

/// Every quad of the provenance graph, with `temporal:validFrom` and
/// `temporal:recordedFrom` literals as `xsd:dateTimeStamp`.
///
/// Errors on a literal of those predicates that is not an `xsd:dateTime` or
/// `xsd:dateTimeStamp` with a timezone, rather than inventing one.
pub fn export_provenance(store: &Store) -> Result<Vec<Quad>, String> {
    let graph = GraphNameRef::NamedNode(NamedNodeRef::new_unchecked(GRAPH_PROVENANCE));
    let mut out = Vec::new();
    for quad in store.quads_for_pattern(None, None, None, Some(graph)) {
        let mut quad = quad.map_err(|e| format!("read provenance graph: {e}"))?;
        let p = quad.predicate.as_str();
        if p == TEMPORAL_VALID_FROM || p == TEMPORAL_RECORDED_FROM {
            let Term::Literal(l) = &quad.object else {
                return Err(format!("{} on {} is not a literal", p, quad.subject));
            };
            if (l.datatype() != xsd::DATE_TIME && l.datatype() != xsd::DATE_TIME_STAMP)
                || !has_timezone(l.value())
            {
                return Err(format!(
                    "{} on {} is {l}, not a zoned xsd:dateTime",
                    p, quad.subject
                ));
            }
            quad.object = Literal::new_typed_literal(l.value(), xsd::DATE_TIME_STAMP).into();
        }
        out.push(quad);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxigraph::model::{GraphName, NamedNode};

    fn quad(p: &str, o: Literal) -> Quad {
        Quad::new(
            NamedNode::new_unchecked("urn:x:s"),
            NamedNode::new_unchecked(p),
            o,
            GraphName::NamedNode(NamedNode::new_unchecked(GRAPH_PROVENANCE)),
        )
    }

    #[test]
    fn the_two_clock_predicates_come_back_as_date_time_stamp_and_nothing_else_changes() {
        let store = Store::new().unwrap();
        let when = Literal::new_typed_literal("2026-11-19T13:26:13Z", xsd::DATE_TIME);
        let other = Literal::new_typed_literal("2026-11-19T13:26:13Z", xsd::DATE_TIME);
        store
            .insert(&quad(TEMPORAL_VALID_FROM, when.clone()))
            .unwrap();
        store.insert(&quad(TEMPORAL_RECORDED_FROM, when)).unwrap();
        store
            .insert(&quad(
                "http://www.w3.org/ns/prov#startedAtTime",
                other.clone(),
            ))
            .unwrap();
        let out = export_provenance(&store).unwrap();
        assert_eq!(out.len(), 3);
        for q in out {
            let Term::Literal(l) = q.object else { panic!() };
            let want = if q.predicate.as_str().contains("agent-memory") {
                xsd::DATE_TIME_STAMP
            } else {
                xsd::DATE_TIME
            };
            assert_eq!(l.datatype(), want, "{}", q.predicate);
            assert_eq!(l.value(), "2026-11-19T13:26:13Z");
        }
    }

    #[test]
    fn a_literal_it_cannot_retype_is_an_error_not_a_guess() {
        let store = Store::new().unwrap();
        store
            .insert(&quad(
                TEMPORAL_VALID_FROM,
                Literal::new_typed_literal("2026-11-19T13:26:13", xsd::DATE_TIME),
            ))
            .unwrap();
        assert!(export_provenance(&store).unwrap_err().contains("zoned"));
        let store = Store::new().unwrap();
        store
            .insert(&quad(TEMPORAL_VALID_FROM, Literal::new_simple_literal("x")))
            .unwrap();
        assert!(export_provenance(&store).is_err());
        let store = Store::new().unwrap();
        store
            .insert(&quad(
                TEMPORAL_VALID_FROM,
                Literal::new_typed_literal("2026-11-19T14:26:13+01:00", xsd::DATE_TIME),
            ))
            .unwrap();
        assert!(export_provenance(&store).is_ok());
    }
}
