#!/usr/bin/env bash
# scripts/backup-secrets.sh takes the files a start reads (.env, .env.dev, .env.prod), leaves the
# templates out, writes a backup only its owner can read, says it is not encrypted, prints no
# value, and works on a branch whose name has a slash. Runs on a scratch tree with made-up
# values; needs `git`, `zip` and `unzip`.
set -euo pipefail

root="$(cd "$(dirname "$0")/../.." && pwd)"
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
mkdir -p "$tmp/project/scripts" "$tmp/home"
cp "$root/scripts/backup-secrets.sh" "$tmp/project/scripts/"
printf 'MADE_UP=sentinel-one\n' > "$tmp/project/.env"
printf 'MADE_UP=sentinel-two\n' > "$tmp/project/.env.prod"
printf 'MADE_UP=sentinel-dev\n' > "$tmp/project/.env.dev"
printf 'MADE_UP=\n' > "$tmp/project/.env.example"
git -C "$tmp/project" init -q -b topic/with-slash
git -C "$tmp/project" -c user.name=test -c user.email=test@example.invalid \
    commit -q --allow-empty -m start

fail() { echo "FAIL: $*" >&2; exit 1; }
(umask 022; HOME="$tmp/home" bash "$tmp/project/scripts/backup-secrets.sh" > "$tmp/out" 2>&1) \
    || fail "the backup failed: $(cat "$tmp/out")"

backups="$tmp/home/workspace/secret-backups"
zips=("$backups"/*.zip)
listed="$(unzip -Z1 "${zips[0]}" | LC_ALL=C sort | tr '\n' ' ')"
[[ "$listed" == ".env .env.dev .env.prod " ]] || fail "the backup holds: $listed"
for f in "$backups" "$backups"/*; do
    mode="$(stat -c %a "$f")"
    [[ "$mode" == *00 ]] || fail "$(basename "$f") is readable by others (mode $mode)"
done
grep -q 'NOT ENCRYPTED' "$tmp/out" || fail "the run does not say the backup is not encrypted"
grep -q 'sentinel' "$tmp/out" "$backups"/*.manifest.txt && fail "a value was printed"
echo "ok: backup-secrets"
