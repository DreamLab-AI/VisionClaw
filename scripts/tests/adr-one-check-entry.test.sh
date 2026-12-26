#!/usr/bin/env bash
# adr-index-gen.js --check allows a record one "## Last check" entry and no appended re-verification
# sections: a new check replaces the entry.
set -uo pipefail
root="$(cd "$(dirname "$0")/../.." && pwd)"
gen="$root/scripts/adr-index-gen.js"
tmp="$(mktemp -d)"; trap 'rm -rf "$tmp"' EXIT
mkdir "$tmp/adr"
rec() { # body
cat > "$tmp/adr/ADR-9001-x.md" <<EOR
---
id: ADR-9001
title: Fixture
date: 2026-01-01
decision_status: accepted
implementation_status: complete
activation_status: live
supersedes: []
superseded_by: []
verified_commit: abc1234
owner: test
review_trigger: never
repo: visionclaw
evidence_class: source
acceptance_boundary: fixture only
---
# ADR-9001
EOR
printf '%b\n' "$1" >> "$tmp/adr/ADR-9001-x.md"
}
fails=0
expect() { # name body want-exit
  rec "$2"
  node "$gen" "$tmp/adr" --check >"$tmp/out" 2>&1; got=$?
  if [ "$3" = 1 ] && ! grep -q "Last check" "$tmp/out"; then got="$got, reason not given"; fi
  if [ "$got" = "$3" ]; then echo "ok   $1"; else echo "FAIL $1 (exit $got, want $3)"; sed 's/^/     /' "$tmp/out"; fails=$((fails+1)); fi
}
expect "no entry passes" "## Verification\ntext" 0
expect "one entry passes" "## Last check\ntext" 0
expect "two entries fail" "## Last check\ntext\n\n## Last check\ntext" 1
expect "two entries fail, one with a date" "## Last check\ntext\n\n## Last check, 2026-01-02\ntext" 1
expect "a Re-verified section fails" "## Last check\ntext\n\n## Re-verified 2026-01-02 (\`abc1234\`)\ntext" 1
expect "a Re-verification section fails" "## Re-verification — 2026-01-02\ntext" 1
expect "a Re-verification subsection fails" "### Re-verification 2026-01-02\ntext" 1
expect "a Landing re-verification fails" "## Landing re-verification — 2026-01-02\ntext" 1
expect "a Scoped re-verification fails" "## Scoped re-verification — 2026-01-02\ntext" 1
expect "a Re-checked section fails" "## Re-checked at abc1234\ntext" 1
expect "a Checked section fails" "## Checked 2026-01-02 at \`abc1234\`, clause by clause\ntext" 1
expect "an amendment that names its check passes" "## Amendment — 2026-01-02 (re-verified at \`abc1234\`)\ntext" 0
expect "a heading in a code block passes" "\`\`\`\n## Re-verified 2026-01-02\n\`\`\`" 0
exit "$fails"
