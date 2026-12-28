#!/usr/bin/env bash
# scripts/backup-secrets.sh takes the file the production start requires (.env.prod), leaves the
# templates out, and writes a backup only its owner can read. Runs on a scratch tree with made-up
# values; needs `zip` and `unzip`.
set -euo pipefail

root="$(cd "$(dirname "$0")/../.." && pwd)"
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
mkdir -p "$tmp/project/scripts" "$tmp/home"
cp "$root/scripts/backup-secrets.sh" "$tmp/project/scripts/"
printf 'MADE_UP=1\n' > "$tmp/project/.env"
printf 'MADE_UP=2\n' > "$tmp/project/.env.prod"
printf 'MADE_UP=\n' > "$tmp/project/.env.example"

(umask 022; HOME="$tmp/home" bash "$tmp/project/scripts/backup-secrets.sh" > "$tmp/out")

fail() { echo "FAIL: $*" >&2; exit 1; }
backups="$tmp/home/workspace/secret-backups"
zips=("$backups"/*.zip)
listed="$(unzip -Z1 "${zips[0]}" | sort | tr '\n' ' ')"
[[ "$listed" == ".env .env.prod " ]] || fail "the backup holds: $listed"
for f in "$backups" "$backups"/*; do
    mode="$(stat -c %a "$f")"
    [[ "$mode" == *00 ]] || fail "$(basename "$f") is readable by others (mode $mode)"
done
echo "ok: backup-secrets"
