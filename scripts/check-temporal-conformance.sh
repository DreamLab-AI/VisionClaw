#!/usr/bin/env bash
# Validate the temporal history VisionClaw's builders write against upstream's
# SHACL shapes (eljeffeg/memory-ontology, tag v0.4.0), ADR-2219.
#
#   scripts/check-temporal-conformance.sh
#
# Needs: a checkout of memory-ontology with the v0.4.0 tag (UPSTREAM_REPO), Apache
# Jena 6.x with a JRE (JENA_HOME, JAVA_HOME), and the Rust toolchain.
#
# Step 1 runs tests/temporal_conformance.rs, which writes builders.nt (the
# builders' output) and store-dump.nt (the same after an Oxigraph 0.4 round
# trip) under $CARGO_TARGET_DIR/tmp/temporal-conformance/. Step 2 validates
# builders.nt: this one MUST conform (exit 0). Step 3 validates store-dump.nt and
# only reports: Oxigraph 0.4 returns xsd:dateTime for xsd:dateTimeStamp, which the
# shapes' datatype checks reject (ADR-2219, Decision 1).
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

(cd "$here" && cargo test -p visionclaw-adapters --test temporal_conformance)

echo "== builders.nt (must conform)"
shacl validate --shapes "$work/temporal-shapes.shacl.ttl" --data "$work/builders.nt" | tee "$work/builders.report.ttl" |
  grep -E 'sh:conforms|sh:resultMessage' || true
grep -q 'sh:conforms *true' "$work/builders.report.ttl"

echo "== store-dump.nt (reported only)"
shacl validate --shapes "$work/temporal-shapes.shacl.ttl" --data "$work/store-dump.nt" | tee "$work/store-dump.report.ttl" |
  grep -E 'sh:conforms|sh:resultMessage' | sort | uniq -c || true
