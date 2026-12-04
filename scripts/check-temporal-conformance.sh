#!/usr/bin/env bash
# Validate the temporal history VisionClaw's builders write against upstream's
# SHACL shapes (eljeffeg/memory-ontology, tag v0.4.0), ADR-2219.
#
#   scripts/check-temporal-conformance.sh
#
# Needs: a checkout of memory-ontology with the v0.4.0 tag (UPSTREAM_REPO), Apache
# Jena 6.x with a JRE (JENA_HOME, JAVA_HOME), and the Rust toolchain.
#
# Step 1 runs tests/temporal_conformance.rs, which writes, under
# $CARGO_TARGET_DIR/tmp/temporal-conformance/: builders.nt (the builders' output),
# export.nt (temporal_export::export_provenance of a store holding it),
# store-dump.nt (a plain dump of that store), held-cases.ttl and
# held-expected.csv. Then:
#   2. builders.nt and export.nt MUST conform to upstream's shapes (exit 1 if not);
#   3. store-dump.nt is validated and only reported: Oxigraph 0.4 returns
#      xsd:dateTime for xsd:dateTimeStamp, which the shapes' datatype checks reject
#      (ADR-2219, Decision 1);
#   4. upstream's own reference query held.rq (tests/vectors/held.rq at the tag), with
#      its one record selector changed from `memory:kind memory:Belief` to "has
#      rdf:subject" (our versions are not memory records), is run with Jena arq over
#      builders.nt + held-cases.ttl and must give exactly the rows the production
#      evaluator gives (held-expected.csv), recorded-time-only closures included.
set -euo pipefail

UPSTREAM_REPO="${UPSTREAM_REPO:-$HOME/workspace/wt/memory-ontology-pr}"
UPSTREAM_TAG="${UPSTREAM_TAG:-v0.4.0}"
: "${JENA_HOME:?set JENA_HOME to an Apache Jena 6.x install}"
: "${JAVA_HOME:?set JAVA_HOME to a JRE}"
export PATH="$JAVA_HOME/bin:$JENA_HOME/bin:$PATH"

here="$(cd "$(dirname "$0")/.." && pwd)"
target="${CARGO_TARGET_DIR:-$here/target}"
work="$target/tmp/temporal-conformance"
mkdir -p "$work"

git -C "$UPSTREAM_REPO" show "$UPSTREAM_TAG:ontologies/temporal-shapes.shacl.ttl" >"$work/temporal-shapes.shacl.ttl"
echo "shapes: $UPSTREAM_REPO @ $UPSTREAM_TAG ($(git -C "$UPSTREAM_REPO" rev-parse "$UPSTREAM_TAG^{commit}"))"

(cd "$here" && cargo test -p visionclaw-adapters --test temporal_conformance --test temporal_refit_cli)

validate() { # name, must-conform
  shacl validate --shapes "$work/temporal-shapes.shacl.ttl" --data "$work/$1.nt" >"$work/$1.report.ttl"
  grep -E 'sh:conforms|sh:resultMessage' "$work/$1.report.ttl" | sort | uniq -c
  if [ "$2" = yes ]; then grep -q 'sh:conforms *true' "$work/$1.report.ttl"; fi
}

echo "== builders.nt (must conform)"; validate builders yes
echo "== export.nt (must conform)"; validate export yes
cp "$work/cli-export.nq" "$work/cli-export.nt" 2>/dev/null && { echo "== temporal-refit --export of a rewritten v2 store (must conform; Jena reads N-Quads as its triples)"; sed 's/ <urn:ngm:graph:provenance> \.$/ ./' "$work/cli-export.nq" >"$work/cli-export.nt"; validate cli-export yes; }
echo "== store-dump.nt (reported only)"; validate store-dump no || true

echo "== held.rq (upstream reference query) against the production evaluator"
git -C "$UPSTREAM_REPO" show "$UPSTREAM_TAG:tests/vectors/held.rq" |
  sed 's|?record memory:kind memory:Belief ;|?record <http://www.w3.org/1999/02/22-rdf-syntax-ns#subject> ?_subject ;|' >"$work/held.rq"
grep -q '_subject' "$work/held.rq"
arq --data "$work/builders.nt" --data "$work/held-cases.ttl" --query "$work/held.rq" --results CSV |
  tail -n +2 | tr -d '\r' | sort >"$work/held-got.csv"
sort "$work/held-expected.csv" >"$work/held-want.csv"
if [ "$(cat "$work/held-want.csv")" != "$(cat "$work/held-got.csv")" ]; then
  echo "held.rq and the production evaluator disagree (want vs got, lines in one only):"
  comm -3 "$work/held-want.csv" "$work/held-got.csv" | head -20
  exit 1
fi
echo "held.rq: $(wc -l <"$work/held-got.csv") rows, identical to the production evaluator"
