#!/usr/bin/env bash
# GPU physics rework gate (stage S1a onwards). GitHub Actions is disabled on this repository,
# so this one command runs everything a physics pull request is judged by, on a GPU host:
#
#   1. cargo fmt --all --check
#   2. the CPU-only crates exactly as .github/workflows/ci.yml runs them (build, clippy, test,
#      and the hermetic integration-test targets)
#   3. visionclaw-server: the full lib test suite, the erasure and co-analysis tests, the
#      buffer-registry tests, and the GPU
#      buffer-lifecycle / SSSP tests under compute-sanitizer memcheck (0 errors required)
#   4. the first engine of a process, and the force-kernel golden harness (crates/visionclaw-gpu/tests/force_kernel_baseline)
#   5. clippy on visionclaw-server, failing if the warning count rises above main's
#   6. the analytics kernels against the CPU oracle (ADR-2061)
#   7. the server's start-up refusals in a release build (ADR-2037, ADR-2038)
#   8. the ADR index check, failing on any error except the records already stale on main
#
# Usage (from anywhere in the checkout):
#   scripts/gpu-physics-gate.sh
#
# GPU selection. CUDA numbers devices fastest-first unless CUDA_DEVICE_ORDER=PCI_BUS_ID, so an
# index alone can select the wrong card on a mixed host. The gate always sets PCI_BUS_ID order
# and refuses to run unless the selected card sits on the expected PCI bus. Override all three
# together for another host:
#   GATE_GPU=<index> GATE_CUDA_ARCH=<sm> GATE_PCI_BUS=<0xNN> scripts/gpu-physics-gate.sh
set -euo pipefail

cd "$(git rev-parse --show-toplevel)"

export CUDA_DEVICE_ORDER=PCI_BUS_ID
export CUDA_VISIBLE_DEVICES="${GATE_GPU:-2}"
export CUDA_ARCH="${GATE_CUDA_ARCH:-89}"
export VISIONCLAW_EXPECT_PCI_BUS="${GATE_PCI_BUS:-0xAF}"

# Root-crate clippy warnings on main at the S1a merge base (lib + lib test targets).
CLIPPY_BASELINE=33
# ADRs already stale on main for reasons unrelated to the physics rework.
KNOWN_STALE_ADRS='ADR-2004|ADR-2005|ADR-2037|ADR-2042|ADR-2147|ADR-2156|ADR-2168'
CPU_CRATES=(
  -p visionclaw-contracts -p visionclaw-domain -p visionclaw-protocol -p visionclaw-adapters
  -p visionclaw-ontology -p visionclaw-actors -p visionclaw-xr-presence
  -p visionclaw-analytics-oracle -p vault-core -p vault -p visionclaw-backup
  -p visionclaw-candidate
)

# Minimum tests each GPU step must actually execute. Every one must print its device line
# (only after a CUDA context exists on the expected bus), and no line may say SKIP, so a host
# where CUDA fails to start cannot pass with zero kernel launches.
LIFECYCLE_MIN_TESTS=12
HARNESS_MIN_TESTS=40

start=$SECONDS
step() { printf '\n=== [%4ds] %s\n' "$((SECONDS - start))" "$*"; }
die() { printf '\nGATE FAILED: %s\n' "$*" >&2; exit 1; }

# require_executed <label> <minimum> <log>: the log shows no SKIP, at least <minimum> tests
# passed in one run, and at least that many device lines on the expected bus.
require_executed() {
  local label=$1 min=$2 log=$3 passed devices
  if grep -q '^SKIP' "$log"; then
    grep '^SKIP' "$log" | head -5
    die "$label: a test skipped instead of running on the GPU"
  fi
  passed=$(sed -n 's/^test result: ok\. \([0-9]*\) passed.*/\1/p' "$log" | sort -n | tail -1)
  devices=$(grep -cE ": device .*\(PCI bus 0x0*${want_bus_hex}\)" "$log" || true)
  echo "$label: ${passed:-0} tests passed, ${devices} device lines (minimum ${min})"
  (( ${passed:-0} >= min )) || die "$label: only ${passed:-0} tests ran (minimum ${min})"
  (( devices >= min )) || die "$label: only ${devices} tests reached the GPU (minimum ${min})"
}

step "preflight: GPU ${CUDA_VISIBLE_DEVICES} (PCI order), sm_${CUDA_ARCH}, expected bus ${VISIONCLAW_EXPECT_PCI_BUS}"
command -v nvidia-smi >/dev/null || die "nvidia-smi not found: this gate needs a GPU host"
command -v compute-sanitizer >/dev/null || die "compute-sanitizer not found (CUDA toolkit)"
want_bus=$((VISIONCLAW_EXPECT_PCI_BUS))
want_bus_hex=$(printf '%X' "$want_bus")
have_bus=$(nvidia-smi --id="$CUDA_VISIBLE_DEVICES" --query-gpu=pci.bus --format=csv,noheader | tr -d ' ')
[[ $((have_bus)) -eq $want_bus ]] \
  || die "nvidia-smi GPU ${CUDA_VISIBLE_DEVICES} is on bus ${have_bus}, expected ${VISIONCLAW_EXPECT_PCI_BUS}"
nvidia-smi --id="$CUDA_VISIBLE_DEVICES" --query-gpu=name,pci.bus_id,memory.used,memory.total --format=csv,noheader
[[ -f src/uri/federation-kinds.json ]] \
  || die "the embedded federation contract is missing from src/uri"

step "cargo fmt --all --check"
cargo fmt --all --check

step "CPU crates (ci.yml): build, clippy, test"
cargo build "${CPU_CRATES[@]}"
cargo clippy "${CPU_CRATES[@]}" --all-targets
cargo test "${CPU_CRATES[@]}"
cargo clippy -p visionclaw-integration-tests --all-targets
cargo test -p visionclaw-integration-tests \
  --test backup_posture --test dev_build_inputs --test prod_ingress --test layer_direction

step "visionclaw-server: lib tests (includes the CPU-only buffer-registry tests)"
cargo test --lib -- --test-threads=8

step "generate_types: the committed types of the client are those of the crates"
cargo test --bin generate_types

step "visionclaw-server: what a sync erases, and the co-analysis routes (ADR-2279 to ADR-2281)"
cargo test --test candidate_erasure --test an_incomplete_listing_removes_nothing \
  --test candidate_routes --test co_analysis_flag --test candidate_request_log

step "visionclaw-server: GPU buffer-lifecycle and SSSP tests under compute-sanitizer memcheck"
lib_test=$(cargo test --lib --no-run --message-format=json 2>/dev/null \
  | sed -n 's/.*"executable":"\([^"]*visionclaw_server-[^"]*\)".*/\1/p' | tail -1)
[[ -x "$lib_test" ]] || die "could not locate the visionclaw-server lib test binary"
lifecycle_log=$(mktemp)
compute-sanitizer --tool memcheck --error-exitcode 1 \
  "$lib_test" --ignored lifecycle_gpu_tests --test-threads=1 --nocapture 2>&1 | tee "$lifecycle_log"
grep -q 'ERROR SUMMARY: 0 errors' "$lifecycle_log" || die "memcheck did not report 0 errors"
require_executed "lifecycle tests" "$LIFECYCLE_MIN_TESTS" "$lifecycle_log"
rm -f "$lifecycle_log"

step "first engine of a process (each test in its own, so that none starts CUDA for another)"
cargo test --test gpu_first_start_test -- --ignored
for smoke in ptx_module_loads_and_kernels_present unified_gpu_compute_new_smoke; do
  cargo test --test ptx_smoke_test -- --exact "$smoke"
done

step "hierarchy levels at the live graph size (ADR-2256)"
levels_log=$(mktemp)
cargo test --lib -- --ignored --test-threads=1 every_level_lies_at_its_height a_step_with_and_without_the_hierarchy_levels \
  2>&1 | tee "$levels_log"
grep -q '^test result: ok\. 2 passed' "$levels_log" || die "hierarchy levels: the two tests did not both run"
rm -f "$levels_log"

step "force-kernel golden harness (40 tests; the five intended_law_* are expected failures)"
harness_log=$(mktemp)
cargo test -p visionclaw-gpu --test force_kernel_baseline -- --ignored --test-threads=1 --nocapture \
  2>&1 | tee "$harness_log"
require_executed "kernel harness" "$HARNESS_MIN_TESTS" "$harness_log"
rm -f "$harness_log"

step "analytics kernels against the CPU oracle (ADR-2061)"
# `--include-ignored` asks for the card: a test that finds none fails.
cargo test -p visionclaw-gpu --test analytics_oracle_conformance -- --include-ignored --test-threads=1 --nocapture

# What only a release build shows: it refuses a development setting, and a profile it cannot
# assert, before it opens anything (tests/startup_refusals.rs, `release_build`).
step "visionclaw-server: start-up refusals of a release build"
release_log=$(mktemp)
cargo test --release --test startup_refusals --test auth_bypass_release 2>&1 | tee "$release_log"
grep -q '^test release_build::a_development_setting_refuses_start_up \.\.\. ok' "$release_log" \
  || die "release start-up refusals did not run: the build under test is not a release build"
rm -f "$release_log"

step "clippy visionclaw-server (warnings must not exceed main's ${CLIPPY_BASELINE})"
clippy_log=$(mktemp)
cargo clippy -p visionclaw-server --lib --tests 2>"$clippy_log" >/dev/null \
  || { cat "$clippy_log"; die "clippy failed"; }
warnings=$(grep -E '^warning: ' "$clippy_log" \
  | grep -vE '^warning: (visionclaw-[a-z-]+@|`visionclaw-server`|the following packages)' | wc -l)
rm -f "$clippy_log"
echo "visionclaw-server clippy warnings: ${warnings} (baseline ${CLIPPY_BASELINE})"
(( warnings <= CLIPPY_BASELINE )) || die "clippy warnings rose from ${CLIPPY_BASELINE} to ${warnings}"

step "ADR index check (ignoring the records already stale on main)"
adr_out=$(node scripts/adr-index-gen.js docs/adr --check 2>&1 || true)
unexpected=$(printf '%s\n' "$adr_out" | grep -E '^error:' \
  | grep -vE "($KNOWN_STALE_ADRS)-" | grep -v 'validation error(s); README not generated' || true)
if [[ -n "$unexpected" ]]; then
  printf '%s\n' "$unexpected"
  die "ADR index check reported errors beyond the known-stale records"
fi
echo "ADR index: no errors beyond the known-stale records"

step "GATE PASSED in $((SECONDS - start)) s"
