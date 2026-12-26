---
id: ADR-2061
title: Validate the GPU analytics kernels against the CPU reference oracle
date: 2026-09-05
decision_status: accepted
implementation_status: partial
activation_status: staged
supersedes: []
superseded_by: []
verified_commit: ef9e23e50d0fb86a6c6d6a8fdeeb9122676f09f6
verified_paths: [crates/visionclaw-gpu/src/cuda_sources/gpu_clustering_kernels.cu, crates/visionclaw-gpu/tests/analytics_oracle_conformance.rs, docs/GPU-wire-abi.md]
owner: jjohare
review_trigger: Before any claim that Louvain, PageRank or DBSCAN output is trustworthy, or before a release that surfaces community/centrality/cluster values to users; activates when a rebuilt running backend serves Louvain/PageRank/DBSCAN output that is checked against the CPU oracle
repo: visionclaw
---

# ADR-2061 — Validate the GPU analytics kernels against the CPU reference oracle

## External review note, 2026-11-02

The external summary's numerical "proof" is fixture conformance, as detailed in
the [scoped reconciliation](../reference/external-review-2026-11-02.md). In the retained
receipt, PageRank 3.4e-11 is one fixture's result, not the maximum over all graphs
or even all recorded fixtures; two_clique records 4.3e-10. LOF 4.759e-7 belongs
to the corrected bounded-neighbour fixture. Neither establishes production
activation. Thresholds and the accepted decision remain unchanged.

## Context

`docs/GPU-wire-abi.md` "Analytics kernel trust status" records that Louvain, PageRank and
DBSCAN carry in-source fix markers but that **no reference-implementation benchmark has
confirmed their outputs**: the fixes are code-verified, not output-verified. Those values
are not internal — they reach clients on the wire at V3 offsets `cluster_id@36`,
`anomaly_score@40`, `community_id@44` and `centrality@48`, so a wrong kernel is a wrong
pixel and a wrong answer to a user-facing query.

The comparison basis already exists and is unused for this purpose.
`crates/visionclaw-analytics-oracle` is a dependency-free CPU reference crate containing
`modularity` (`:303`), `pagerank` (`:342`), `dbscan` (`:392`) and `lof` (`:443`), plus
deterministic graph fixtures — `two_clique` (`:192`), `triangle` (`:206`), `star` (`:215`),
`linear_chain` (`:225`) and `canonical_live_scale` (`:246`) — and
`two_clique_optimal_partition` (`:502`), which is a known-correct answer rather than merely
a comparison. Diagram VC-15.13 carries the divergence note.

This was proposed rather than accepted because closing it is a benchmark and a numerical
tolerance policy, not an edit — it exceeds the bounded scope Phase 2 sets for a FIX. It is
now **accepted**: the suite exists and has run. Three of the four kernels clear their bars
and one does not — see *Verification — 2026-09-05* below, which is the authority for what
`GPU-wire-abi.md` now records.

## Decision

A conformance test suite compares each GPU analytics kernel against the CPU oracle on the
oracle's own fixtures, and the trust table in `GPU-wire-abi.md` records a kernel as trusted
only once its conformance test passes.

Per kernel, the acceptance test is:

- **Louvain / community detection** — on `two_clique`, the partition must have exactly 2
  communities and match `two_clique_optimal_partition` up to label permutation; on `triangle`
  and `star`, exactly 1. On `canonical_live_scale`, GPU modularity must be within `0.02`
  absolute of the oracle's `modularity` for the GPU's own partition, and must not be lower
  than the oracle partition's modularity by more than `0.05`. Louvain is stochastic, so the
  test asserts on modularity quality and community count, never on exact labels.
- **PageRank** — on every fixture, per-node absolute difference from `pagerank(g, 0.85, 100)`
  must be `< 1e-4`, and the ranking order of the top decile must match exactly. Damping and
  iteration count are pinned to the oracle's.
- **DBSCAN** — for pinned `eps`/`min_pts`, the GPU labelling must match `dbscan` exactly up to
  cluster-label permutation, including which points are noise. DBSCAN is deterministic, so
  exact agreement is the bar.
- **LOF / anomaly** — per-point absolute difference from `lof(points, k)` must be `< 1e-3`,
  and the set of points above the 95th percentile must match exactly.

A kernel that fails is marked BROKEN in the trust table and its wire slot publishes a
documented sentinel rather than a plausible-looking wrong number.

## Consequences

Once landed, the trust table stops being an assertion of intent and becomes a test result,
and the "code-fixed but not output-validated" divergence closes for real rather than by
assertion. The suite also becomes the regression gate for any future kernel change, which is
the larger long-term value.

The costs are real: the tests need a GPU in CI or a documented skip, `canonical_live_scale`
makes them slower than a unit test, and the tolerances above are engineering judgement that
will need adjustment on first contact — the numbers are stated here so that adjustment is a
visible amendment to this ADR rather than a quiet edit to a test.

*(Landed 2026-09-05.)* `GPU-wire-abi.md` no longer carries a blanket trust-status caveat —
its table now records a per-kernel verdict — and diagram VC-15.13 reads `PARTIAL ADR-2061`.
The caveat survives only for LOF, which is the one kernel still unverified against its bar. The existing process-global counters
(`analytics_telemetry::snapshot()` / `total_cpu_fallbacks()`, surfaced unconditionally by
`/analytics/gpu-metrics`) remain the only live signal, and they measure execution path, not
correctness — a kernel can run entirely on the GPU and still be wrong.

## Verification — 2026-09-05

Working-tree base **`b0bc275f6501aae7751b85a72ce15fe1e730e7e8`** (uncommitted; the suite and
the doc edits below are the change). GPU: **NVIDIA RTX A6000, sm_86, driver 610.57.04**
(device 0 of three; the other two are RTX 6000 Ada, sm_89). Toolchain: **nvcc 12.9**, kernels
compiled by `build.rs` to **PTX ISA 8.8** under the ADR-2030/2056 downgrade policy.

### Commands

```sh
# build the suite (compiles all 9 .cu modules to PTX in OUT_DIR)
cargo test -p visionclaw-gpu --test analytics_oracle_conformance --no-run

# run it on the GPU host
cargo test -p visionclaw-gpu --test analytics_oracle_conformance \
    -- --ignored --nocapture --test-threads=1

# gates
cargo fmt --all --check
cargo clippy -p visionclaw-gpu --all-targets
```

`--test-threads=1` matters: each test creates its own CUDA context. Every test is
`#[ignore]`-gated, matching the root crate's `tests/analytics_correctness_test.rs`
convention, so a CPU-only CI job runs `cargo test` green; a host with no device or no
compiled PTX prints `SKIP:` and returns rather than failing.

**The skip path is why a result of "3 passed, 1 failed" is itself evidence the kernels
ran.** `setup()` returns `None` — printing `SKIP:` and passing vacuously — on any of PTX
load failure, `cust::quick_init()` failure, or `Module::from_ptx` failure. A driverless host
therefore yields four skips and zero numbers. Numbers in the table above can only come from
executed kernels.

### Driver resolution (recorded because it caused a false alarm)

This container ships **both** a real driver and Nix link-time stubs, and which one wins is
`LD_LIBRARY_PATH`-dependent. The run above resolved the real one:

```sh
$ ldd target/debug/deps/analytics_oracle_conformance-* | grep libcuda
        libcuda.so.1 => /usr/lib/libcuda.so.1        # -> libcuda.so.610.57.04, 112 MB, real
```

The stubs live under `/nix/store/*-cuda*/lib/stubs/libcuda.so` (≈109 KB). Putting one ahead
of `/usr/lib` turns every CUDA entry point into **error 34, `CUDA_ERROR_STUB_LIBRARY`
("CUDA driver is a stub library")** — verified directly:

```sh
$ ./apitest                     # driver cuInit OK, 3 devices, cuCtxCreate OK,
                                # runtime cudaSetDevice OK, cudaMalloc OK
$ LD_LIBRARY_PATH=/nix/store/…-cuda12.9-cuda_cudart-12.9.79/lib/stubs ./apitest
driver  cuInit(0)        -> 34 FAIL
runtime cudaSetDevice(0) -> 34 CUDA driver is a stub library
```

So a sweeping "this host has no CUDA driver" conclusion drawn from a failing GPU-test run is
an environment artefact, not a fact about the host. Check `ldd` on the test binary before
concluding a kernel could not be executed.

### Result: 3 passed, 1 failed

| Kernel | Test | Bar | Measured | Verdict |
|---|---|---|---|---|
| PageRank | `adr_2061_pagerank_matches_oracle` | per-node \|Δ\| < 1e-4; top-decile order exact | max \|Δ\| **3.4e-11**; order matches on all five fixtures | **PASS** |
| DBSCAN | `adr_2061_dbscan_matches_oracle` | exact up to label permutation, noise included | **exact** | **PASS** |
| Louvain | `adr_2061_louvain_matches_oracle` | 2 / 1 / 1 communities; Q deficit ≤ 0.05 | 2 (= optimal partition) / 1 / 1; **16** communities on `canonical_live_scale`, deficit **0.0186** | **PASS** |
| LOF | `adr_2061_lof_matches_oracle` | per-point \|Δ\| < 1e-3; >p95 set exact | >p95 set **matches**; max \|Δ\| **0.702** — **702× the bar** | **FAIL** |

Per-fixture PageRank (`damping = 0.85`, 100 iterations, D8 global-dangling path launched
every iteration): `triangle` 5.6e-17, `star(6)` 6.2e-8, `linear_chain(10)` 9.9e-9,
`two_clique` 4.3e-10, `canonical_live_scale` (n = 10,676) **3.4e-11**. Every vector sums to
1.000000.

DBSCAN on a 21-point fixture (two separated 3×3 lattices, one border point, two isolated
noise points; `eps = 1.5`, `min_pts = 4`): GPU `[0×9, 9×9, 0, -1, -1]` against oracle
`[0×9, 1×9, 0, -1, -1]` — identical under the permutation `9 ↦ 1`. The border point at
`[-1.4, 1.0]` joins its core's cluster, which is the ADR-031 D7 contract. One calling
convention is now pinned by the test: the kernel's `neighbor_counts` excludes the point
itself, so the device must be given `min_pts - 1` to mean the oracle's self-inclusive
`min_pts`.

Louvain: `two_clique` → 2 communities equal to `two_clique_optimal_partition` up to
permutation, Q **0.4524** = Q_optimal; `triangle` and `star(6)` → 1 community each;
`canonical_live_scale` → **16** communities, exactly the planted count, Q **0.8960** against
the planted partition's 0.9146.

### LOF: a recorded failure, not a loosened threshold

The bar stands at 1e-3 and the kernel misses it by 702×. The cause is located, not guessed.
`lof_lrd_from_neighbors` (`crates/visionclaw-gpu/src/cuda_sources/gpu_clustering_kernels.cu:404-417`)
computes `reach_sum = Σ_o fmaxf(nbr_dist[o], k_distance)` where `k_distance = nbr_dist[count-1]`
is the **query's own** k-distance. `nbr_dist` is sorted ascending, so that `fmaxf` returns
`k_distance` for every term; `reach_sum == count * k_distance`, and the whole expression
collapses to `lrd(p) == 1 / k_distance(p)`. Breunig's definition requires the **neighbour's**
k-distance: `reach-dist_k(p, o) = max(k_distance(o), d(p, o))`. The kernel therefore computes

    LOF_kdist(p) = k_distance(p) · mean_o( 1 / k_distance(o) )

The test asserts this closed form reproduces the kernel's output to **5.6e-7 on every
point**, so the diagnosis is measured. Consequences on the 8-point fixture (`k = 3`): the
>95th-percentile set still matches — the gross outlier at `[8, 8]` scores 7.12 (GPU) against
6.88 (oracle) — but the inlier ordering is materially wrong. The GPU calls points 3 and 4 the
most inlying at 0.69 where the oracle's minimum is point 1 at 0.86, and the GPU's highest
inlier is point 6 at 1.83 where the oracle's is point 3 at 1.24.

The fix was **not** attempted here because it is not bounded. Correct Breunig LOF needs
`k_distance(o)` for each neighbour, which the single-kernel structure cannot supply without
either a third level of nested gathering inside an already-nested loop, or a three-pass split
(k-distance array → lrd array → ratio). The latter is the right shape, but it adds kernels
and buffers to the FFI surface and so requires a matching change to the server-side driver in
`visionclaw-server`, outside this change's scope — and it would change the value published at
`anomaly_score@40` for every deployment. Recorded BROKEN in the `GPU-wire-abi.md` trust table
with these numbers; the failing test is the specification for the fix.

### Scope of the claim

The suite drives the **compiled kernels** directly: `visionclaw-gpu` owns the `.cu` sources
and the PTX loader, while the production driver (`UnifiedGPUCompute`) lives in the root
`visionclaw-server` crate, which depends on this one — asserting from there would invert the
dependency edge. The harness therefore reimplements each kernel's host-side launch sequence
against the same PTX the server loads. That covers every fix marker in the trust table, since
those all live in the kernels. It does **not** cover the thin server-side wrapper that
marshals buffers into these launches.

One harness finding is worth recording because it nearly produced a false accusation. A
first pass ran only Louvain's level-0 local move and measured 3,071 communities at Q 0.1824
on `canonical_live_scale` — an apparent gross failure. It was the harness, not the kernel:
`gpu_clustering_kernels.cu` says so at its aggregation kernels ("Running local-move again on
the contracted graph lets Louvain escape the first local optimum — the step the single-pass
kernel was missing"). Adding the contraction levels via `louvain_relabel_nodes_kernel` and
`louvain_aggregate_edges_kernel` moved the same graph to 16 communities at Q 0.8960 in three
levels. Convergence also needs **two** consecutive quiet passes rather than one, because the
kernel's symmetry break alternates move direction by `iteration` parity.

### Prior verification (retained)

The oracle's contents were verified to exist and to be suitable as a comparison basis at
`b00c28a0d766c8cf46cd00b100dab60ef2dd74a4`:
`grep -n "pub fn " crates/visionclaw-analytics-oracle/src/lib.rs` lists `modularity:303`,
`pagerank:342`, `dbscan:392`, `lof:443`, `two_clique:192`, `triangle:206`, `star:215`,
`linear_chain:225`, `canonical_live_scale:246`, `two_clique_optimal_partition:502` and
`distinct_communities:510`.

The APSP kernel is deliberately excluded from this suite: it is `#if 0`-quarantined
(`gpu_landmark_apsp.cu:25`, `#endif` at `:65`) and refused at
`src/actors/gpu/shortest_path_actor.rs:353-360` under NFR-7, so there is no live output to
validate.

Acceptance for this ADR: the suite exists, runs in CI (or documents its GPU skip), and every
kernel listed in the `GPU-wire-abi.md` trust table has a passing or explicitly-failing entry
traceable to a test name. **Met** — `implementation_status: partial` records that one of the
four entries is a failure, not that the suite is incomplete. The tolerances above survived
first contact unchanged: PageRank cleared its 1e-4 bar by seven orders of magnitude and
Louvain its 0.05 allowance by 2.7×, so no adjustment is proposed. The 1e-3 LOF bar is
deliberately left where it is; the kernel, not the number, is what needs to move.

## Numerical closeout — 2026-09-07

Implementation `1ad881cab` corrects neighbour k-distance and includes ties at the
kth distance within the existing 32-slot bounded search. Actual A6000 execution
passes all four governed oracle tests with zero skips. LOF max absolute delta is
4.759e-7 against the unchanged 1e-3 bar, and the >95th-percentile set matches.
The original 0.702 failing receipt and intermediate 0.071 failure are retained.
Only the old diagnostic assertion requiring the broken formula was removed;
the numerical acceptance tests were not weakened.

Implementation is complete for the stated fixture conformance decision; activation
is staged because the corrected kernel has not been verified in a rebuilt deployed
service. Earlier BROKEN/partial observations are historical. The bounded neighbour
buffer, radius/grid search and extra recomputation cost require separate broader
coverage/performance qualification; this result is not an unrestricted LOF claim.
See the [execution report](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/estate-review/closeout/2026-09-07-execution-visionclaw.md)
and `vc-analytics-green2.log` in its evidence directory.

## Re-verification — 2026-10-31

`docs/GPU-wire-abi.md` (a governed path) gained additive text at 0.1.6 for the ADR-2029 GPU test and the ADR-2030
runtime PTX identity check. Nothing this decision rests on changed: the diff of that document was read and touches
only the PTX-loading paragraph, invariant 5 and the changelog. `verified_commit` bumped to the commit carrying that
edit. **Still holds.**

## Re-verification — 2026-10-31 (`2f8a74118`)

Governed-path delta since `f68ad414f`: `docs/GPU-wire-abi.md` wording only. The build-fallback sentence now says both a failure to launch `nvcc` and a non-zero exit reach the pre-compiled fallback (`ptx_policy::NvccOutcome::needs_fallback`), replacing stale `build.rs` line citations, and the ADR-2030 runtime-identity paragraph now states the check is inert in the runtime images. Nothing this record decides is changed; status axes unchanged. Re-run: `git diff f68ad414f..2f8a74118 -- docs/GPU-wire-abi.md`.

Re-verified at `d184e89fb` after ADR-2173 added a section and an invariant to `docs/GPU-wire-abi.md` (the analytics-trust table is untouched): `cargo test -p visionclaw-gpu --test analytics_oracle_conformance -- --ignored` on an RTX 6000 Ada (sm_89), 4 passed (LOF, DBSCAN, Louvain, PageRank).

## Re-stamp — 2026-11-01 (ADR-2169 item 9, `phys/hold-springs`)

**Governed change:** `GPU-wire-abi.md` gains documentation of the overlay kernel parameter; no analytics kernel or oracle changes. Re-stamped from `2f8a74118` to `bfaf6e77c`. Re-run: `git diff --stat 531df5ef7 bfaf6e77c -- docs/GPU-wire-abi.md` → `1 file changed, 12 insertions(+), 1 deletion(-)`.

## Re-stamp — 2026-11-01 (integration of `phys/tick-rate` and `phys/hold-springs`, `8f796ad86`)

`GPU-wire-abi.md` gained the constraint-index and hold-overlay documentation; the analytics-trust table this record cites is untouched. `cargo test -p visionclaw-gpu --test analytics_oracle_conformance -- --ignored` on an RTX 6000 Ada (sm_89, GPU 1): 4 passed (LOF, DBSCAN, Louvain, PageRank). Re-run: `git diff --stat 531df5ef7 8f796ad86 -- crates/visionclaw-gpu/src/cuda_sources/gpu_clustering_kernels.cu crates/visionclaw-gpu/tests/analytics_oracle_conformance.rs docs/GPU-wire-abi.md` → `1 file changed, 32 insertions(+), 1 deletion(-)`.

## Re-verification — 2026-11-07 (`7bd25427e`)

Governed-path change since `8f796ad86`: `docs/GPU-wire-abi.md` gains two preamble paragraphs (`:35-40`; `221d8b559`, `8c6b9541c`). The 2026-11-02 external-review reconciliation qualifies the numerical oracle results as **fixture conformance**, and a 2026-11-05 line records hold ownership at the orchestrator. Neither repeats a GPU test. That qualification matches this record: a kernel counts as trusted only on its fixture conformance test. The "Analytics kernel trust status" table (`:196` on), the kernels and `analytics_oracle_conformance.rs` are unchanged. **Decision unaffected.** Re-run: `git diff 8f796ad86..7bd25427e -- <verified_paths>`. Checked by reading that diff; the GPU suite was not re-run for this stamp (last run: the 2026-11-01 stamp above).

## Re-verification — 2026-11-10 (ADR-2191, `83b405941`)

**Decision unaffected.** Governed change: `docs/GPU-wire-abi.md` gained an SSSP row in the trust table. It is marked **output-checked, not yet in the ADR-2061 suite**: the check (`lifecycle_gpu_tests::f1_sssp_matches_dijkstra`) compares against a Dijkstra in that test module, not the `visionclaw-analytics-oracle` crate, so under this record's decision it is not "trusted". The PageRank, DBSCAN, Louvain and LOF rows are unchanged, as are `gpu_clustering_kernels.cu` and `analytics_oracle_conformance.rs`. Re-run at `83b405941` on the RTX 6000 Ada (bus 0xAF): `cargo test -p visionclaw-gpu --test analytics_oracle_conformance -- --ignored --test-threads=1` → 4 passed. Follow-on: move the Dijkstra into the oracle crate and add an `adr_2061_sssp_matches_oracle` test to make the row trusted.

Re-stamped 2026-11-10 at `6b4caafdc`: the only change to the governed docs since the previous stamp is renumbering ADR-2190 to ADR-2191 (number collision with agentbox); checked with `git diff` of the governed paths, no content change, no test re-run.

Re-stamped 2026-11-10 at `fd7525907`: `docs/GPU-wire-abi.md` 0.1.10 widens invariant 9 and adds the SSSP `delta` policy to the trust-table row (ADR-2191 review round 1). This record's claims are unaffected; checked by reading the diff, no test re-run for this stamp.

## Re-verification — 2026-12-23 (`2a820b9ce`)

Governed changes in `c108c4b97..2a820b9ce`, branch `revamp/server-truth`: `docs/GPU-wire-abi.md` no longer names embedded PTX copies, because there are none. The trust table and the conformance tests are unchanged. **The decision holds.** Checked by reading the change; the GPU tests were not run for this stamp.

## Re-verification — 2026-12-23 (`f6ab36f32`)

`docs/GPU-wire-abi.md`: the quoted comment on stress majorisation names `StressMajorizationActor` where it named the deleted `SemanticProcessorActor`. The trust table is unchanged. **The decision holds.** Checked by reading the change; no test was run for this stamp.

## Amendment — 2026-12-23: the server's outlier analysis is a second, staged version with its own oracle test (re-verified at `79ce9dde5`)

Governed changes since `f6ab36f32`:

- `gpu_clustering_kernels.cu`: LOF now runs as `lof_knn_kernel`, `lof_density_kernel` and `lof_score_kernel`, over exact neighbours from every pair. `compute_lof_kernel`, which this record's LOF text describes, stays only for its conformance test; the server does not launch it.
- `analytics_oracle_conformance.rs`: `adr_2061_staged_lof_matches_oracle` holds the staged kernels to the same CPU reference. Commit `21ee03815` reports agreement to 4e-7 on 601 points.
- `docs/GPU-wire-abi.md` 0.1.12: the trust table has a row for each version.

So the limits recorded for LOF here (the grid's extent, a 32-entry neighbourhood) are those of the older kernel. The staged one takes `k` up to 32 and keeps 64 neighbours, ties included.

**The decision holds:** the kernel the server runs has an oracle test. Checked by reading the diff; the GPU tests were not run for this stamp.

## Re-verified 2026-12-23 (`1eb37f599`, unused kernels removed)

The single-pass LOF kernel is deleted; the staged LOF kernels the server runs keep their oracle test. K-means and PageRank sums gain barriers. No tolerance or fixture changes.

**Not checked clause by clause** (corrected 2026-12-26). The GPU crate's accuracy tests passed on an RTX A6000 with the change.

## Re-verified 2026-12-23 (`65727989b`, neighbours follow a held node)

`docs/GPU-wire-abi.md` gains a paragraph on `ForceExtras`. The analytics kernels and the trust table are unchanged.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-23 (`19e100494`, the revamp branches together)

The unused-kernel removal (`1eb37f599`) and the held-node change (`65727989b`) were each checked against this record on their own branches; the notes above say how.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-23 (`6581f3852`, withdrawn features)

The two stress kernels, which no code could reach, left `gpu_clustering_kernels.cu` (ADR-2247). The kernels checked against the oracle are unchanged, and the GPU suites pass.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff; the server, GPU and client suites pass.

## Re-verified 2026-12-24 (`4522892bd`, one copy of each GPU kernel)

Since the last stamp, the conformance suite changed in a comment only and `GPU-wire-abi.md` in its preamble and path list. The four conformance tests were run before and after on an RTX A6000 (sm_86) and printed identical results. Decision unaffected.

## Re-verified 2026-12-24 (`e7ffc80ad`, GPU wire ABI record)

Since the last stamp, `GPU-wire-abi.md` gained one source entry. Decision unaffected.

## Amendment — 2026-12-24: a Louvain pass is linear in the links

`louvain_local_pass_kernel` read all links of a node again for each neighbouring community, so a hub cost
the square of its links, and the layout stands still while it runs. Each node now adds up its links per
community once, in an open-addressing table in two scratch buffers the host passes in (`slot_community`,
`slot_weight`: two entries for each directed link, 16 bytes together). A node has at most as many neighbouring
communities as links, so its table is never more than half full and cannot overflow.

Measured on an RTX A6000, old and new kernel started from the same state at every pass:

| Graph | Passes | Choices that differ | Old, per pass | New, per pass |
|---|---|---|---|---|
| 1,000 nodes, 20 graphs | 960 | 0 of 847,483 | 17 to 20 ms | 2 ms |
| 10,000 nodes, 20 graphs | 785 | 0 of 7,255,286 | 49 to 55 ms | 1.7 to 1.8 ms |
| 100,000 nodes, 6 graphs | 807 | 0 of 31,011,254 | 84 to 106 ms | 3.0 to 3.6 ms |
| 10,000 nodes with one hub of 5,000 links, 4 graphs, first passes only | 92 | 0 of 557,680 | 449 to 510 ms | 5.7 ms |
| the real 9,909-node graph, largest hub 1,801 links | 228 | 0 of 1,011,416 | 20 to 24 ms | 1.0 to 1.2 ms |

Half the runs had weighted links. In a server with that graph, one whole detection while the layout ran took
0.25 s instead of 7.9 s on a shared GPU (about 4 s when it was quiet), with the same 12 communities, modularity 0.5898 and 224 passes.

Two things made the communities of an unchanged graph differ from run to run:

- Leiden's refinement settled equal gains in the random order of a hash map. The lowest id wins now.
- The threads of a pass added up the community weights in any order. The rounding differed, and with it the
  choice between equal gains: with all links at 0.7, up to 2,939 of 3,000 nodes changed community. The host
  adds them up between passes now, in the order of the nodes (`community_weights`). On made-up graphs of
  10,000 nodes that takes 3.1 to 4.3 ms per pass, where it took 3.4 to 4.8 ms, since two copies fall away.

- The threads added up the links between two communities in any order when a level was contracted. On a
  sparse graph of 3,000 nodes with all links at 0.1, up to 2,738 nodes changed community (RTX 6000 Ada). The
  host contracts now, in the order of the nodes (`contract`). It needs no matrix of all pairs of
  communities, so the limit of 512 MB, at which a large graph stopped early, is gone too.
  `louvain_relabel_nodes_kernel` and `louvain_aggregate_edges_kernel` are removed (ADR-2238).

`leiden_finds_the_same_communities_every_time`, `a_weighted_graph_has_the_same_communities_every_time` and
`a_sparse_weighted_graph_has_the_same_communities_every_time` check all three, 20 runs per case.

On 40 unweighted graphs the mean modularity was 0.5054, and 0.5062 with the random order: 5 better, 6 worse, 29
the same.

**New link weights detect the communities again.** Switching the weighting mode or hub damping gave the
links other weights and kept the old groups for up to 3,600 steps. The engine now compares links and
weights with those it has (`links_fingerprint`); the same graph uploaded again keeps its groups.

## Re-verified 2026-12-24 (`ca540a85d`, linear Louvain pass)

Community detection reads each link once and is otherwise unchanged (ADR-2061, amendment of 2026-12-24). Nothing this record describes has changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`191e3d227`, a kernel without a caller removed)

init_communities_kernel, which only a test called, is removed. Nothing this record describes has changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`35c228cfa`, community weights added up on the host)

The host adds up community weights between Louvain passes, in node order (ADR-2061). Nothing this record describes has changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`eaf3fd247`, communities contracted on the host, main taken in)

Communities are contracted on the host in node order, and two clustering kernels are gone (ADR-2061, ADR-2238). Main with pins that follow their page (#117) is in. What this record describes has not changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Amendment — 2026-12-24: Louvain and Leiden run on the host

`src/utils/communities.rs` replaces the GPU kernel and its two drivers. It serves the engine (cohesion force
and the detection route) and callers with a restricted view, who until now got only the first phase of
Louvain. PageRank, DBSCAN, LOF and label propagation stay on the GPU.

**Why.** On the GPU all nodes chose at once, by the state before the pass. On an evenly linked graph they
follow each other round and never settle: a ring of 1,000 nodes ran out its passes with 978 communities. A
community could also come back in parts that no link joins (a 30 x 30 grid: 284 communities in 449 parts).
Splitting them did not help the grid, whose partition stayed poor. One node after the other, every move
raises the modularity, so the search ends by itself.

**What it does.** Levels as Leiden has them (Traag, Waltman and van Eck, 2019): move nodes, split communities
into their connected parts, refine (Leiden), contract. Then further rounds from the communities found, until
a round gains nothing (until the amendment on steady groups: less than 0.001). `clusteringIterations` and `max_iterations` limit the rounds; the graphs below
needed two to five with the old limit. No random numbers, no threads: the same graph, with its nodes in the same
order, gives the same communities on any machine.

Modularity, and the time of one detection on the HP (RTX 6000 Ada before, one core of its processor after):

| Graph | Louvain before | Louvain now | Leiden before | Leiden now | Time now, Louvain / Leiden |
|---|---|---|---|---|---|
| grid, 900 nodes | 0.596 | 0.830 | 0.261 | 0.830 | 0.3 / 0.7 ms |
| ring, 1,000 nodes | 0.021 | 0.937 | 0.021 | 0.937 | 0.2 / 0.3 ms |
| 3,000 nodes, 4 random links each | 0.187 to 0.199 | 0.334 to 0.337 | 0.297 to 0.302 | 0.345 to 0.346 | 5 to 6 / 15 ms |
| the same in groups of 100 | 0.650 to 0.663 | 0.732 to 0.739 | 0.695 to 0.700 | 0.733 to 0.739 | 4 / 7 to 8 ms |
| 10,000 nodes, 3 links each, groups of 50 | 0.668 to 0.674 | 0.742 to 0.744 | 0.699 to 0.708 | 0.744 to 0.747 | 11 / 22 ms |
| 10,000 nodes, 8 links each, groups of 200 | 0.762 to 0.763 | the same | 0.762 to 0.763 | the same | 15 / 29 ms |
| 100,000 nodes, 5 links each | 0.779 | 0.798 | 0.789 | 0.799 | 198 / 397 ms |
| 100,000 nodes, 1 link each | 0.993 | 0.994 | 0.994 | 0.994 | 40 / 61 ms |

One graph got worse: with a hub of 5,000 links Louvain went from 0.649 to 0.631 (networkx: 0.632).

Whole detections on the GPU took 20 to 90 ms at 10,000 nodes and 390 to 610 ms at 100,000 nodes with about a
million directed links. The real graph of 9,909 nodes, with its weights, went from modularity 0.5898 to
0.5998, 12 communities both times (Leiden; 61 ms on a busy machine).

**Consequences.** Community ids change once after the update; colours follow the usual matching. The run's
`executionPath` says `cpu`. The bars of this record for Louvain are checked without a GPU
(`matches_the_oracle`); what the *Decision* says of Louvain as a stochastic kernel no longer applies. The engine stays locked while a detection runs, as before.

## Re-verified 2026-12-24 (`b7daef001`, communities found on the host)

Louvain and Leiden run on the host (ADR-2061, amendment of 2026-12-24); their kernel and its buffer are gone. Nothing else this record describes has changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Amendment — 2026-12-24: the layout does not wait for a community search

This supersedes "The engine stays locked while a detection runs" above. The engine copies its links and lets
the layout go on.

- **Cohesion force** (`follow_communities`): the search runs on a thread of its own and a later step takes
  the result over. One search at a time: a thread cannot be stopped, so one that is given up keeps its place
  until it is done and its result is thrown away. A result is used although weights or settings have moved on, and the
  next search starts in the same step; otherwise a stream of changes would never get any groups. A changed
  graph (`invalidate_node_indexed_state`) gives the search up, since its nodes may have other numbers.
- **After a panic** the old groups stay, with one warning, until the next change or, after 3,600 steps, another try. An unchanged graph is not
  searched again. The process can
  end while a search runs.
- **At rest:** the stability check does not skip steps while a search is under way.
- **Detection route:** the actor lets go of the engine after copying the links and node ids. Runs take turns. If
  the graph changed during a run it runs again on the new one, three times at most, then answers with an error;
  an answer from an older graph is not published.
- **K-means** works in the same label buffer. The cohesion force used to pull to its clusters until the next
  search; now it rests until the communities are found again.

Copying the links on the HP (RTX 6000 Ada): 0.25 ms with 9,909 nodes and 234,862 directed links, 1.0 to
1.6 ms with 100,000 nodes and 999,624. The search itself takes the times above. The step at which new groups
take effect now depends on the machine, so two runs with cohesion on can differ slightly in their layout.

## Amendment — 2026-12-24: groups stay as they are when little changes

Many groupings of a sparse graph are about equally good, and a search from single nodes lands on another one
after the least change. Two hundred small changes one after the other (a page added, one removed, five weights
raised), nodes that changed group per change:

| Graph | From nothing, mean / most | Now, mean / most |
|---|---|---|
| 10,000 nodes, 2 links each, groups of 50 | 38 / 51 % | 0.1 / 3.5 % |
| the same, 3 links | 19 / 39 % | 0.05 / 1.0 % |
| the same, 5 links | 0.9 / 9 % | 0.07 / 1.5 % |
| the real graph, 9,909 nodes (40 changes) | 0.6 / 5 % | 0.01 / 0.1 % |

(Leiden; Louvain moves fewer.) `communities::detect_near` searches from the previous communities and from
nothing, and takes the second only if its modularity is higher by more than 0.01. So the groups cannot drift
away from what a fresh search finds; the widest gap seen was 0.004. It costs about a quarter more time
(real graph: 82 ms for 63 ms).

A search used to stop when a round gained less than 0.001. What it left undone the next one did: on a sparse
graph a repeat moved up to 3.5 % of the nodes although nothing had changed. It now goes on until a round gains
nothing, and that round is not used: a repeat runs the same round again and stays, so it moves no node (`a_repeated_search_changes_nothing`; also on the real graph).
If a link weighs more one way than the other, nodes could follow each other for ever; `local_move` stops after 100 looks
per node on average, where the graphs measured need fewer than 5. If that ends a round, the log says so and
`converged` is false. The live links weigh the same both ways. One search from
nothing on the real graph takes 89 ms instead of 61 (Leiden, best of five on a busy machine), beside the layout.

- **Detection route:** starts from the communities on the wire, by node id, if algorithm and resolution are the same.
- **Cohesion force:** starts from the engine's last communities, by index. New settings start from nothing, unless a
  search was under way; its groups are then the start.
- **Callers with a restricted view** and label propagation start from nothing, as before.
- **On the wire** `community_id` is the community's stable id (ADR-2206), no longer its rank by size.
- A weight that is not finite counts as 0. Telemetry counts runs on the host as `cpu_runs`.

## Re-verified 2026-12-24 (`2479c8201`, GPU tests do not skip unseen)

Tests only: a GPU test fails when a card is required and says so when it skips.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Checked 2026-12-26 at `2092e3cfe`, clause by clause

**The code differs from this record in the points below.** 10 clauses hold, 1 differ, 0 cannot be shown from the source, 1 were replaced by later amendments. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

10 earlier sections above said that the decision holds without recording a check of each clause; they say so now, and what they tell of diffs and test runs stands.

Where an earlier section says, in any wording, that the decision holds or is unaffected, only the cited change was read. This section replaces it.

**Differs**

- No test asserts the bar for LOF, the exact set above the 95th percentile. The remaining test looks at the first place only. (VC-CHECKS-PROMISED-NOT-RUN)

The decision is not changed by this note. The ids are rows of the open-work register.

**Holds**

- A conformance suite compares each GPU analytics kernel with the CPU oracle on fixtures (`crates/visionclaw-gpu/tests/analytics_oracle_conformance.rs`, `src/actors/gpu/clustering_actor.rs:561`)
- PageRank: every fixture, per-node difference < 1e-4 and exact top-decile order (by search)
- DBSCAN: exact labels up to permutation, noise included (by search)
- LOF: per-point difference < 1e-3 (by search)
- Louvain/Leiden bars on the host: two_clique optimal, triangle and star one community, canonical_live_scale within 0.05 of the planted modularity, reported modularity equal to the oracle's (`src/utils/communities.rs:864-912`)
- Host search: move, split into connected parts, refine (Leiden), contract, rounds until one gains nothing; deterministic; non-finite weight counts as 0; at most 100 looks per node on average, then … (`src/utils/communities.rs`)
- Groups stay when little changes: search from the previous groups and from nothing, take the latter only if more than 0.01 better (`src/utils/communities.rs`)
- The layout does not wait: search on its own thread, one at a time, given up on a graph change, retried after a panic or 3,600 steps, no skipped steps while searching (`src/utils/unified_gpu_compute/community.rs`, `buffers.rs:302-315`)
- Detection route: engine released after copying links and ids, runs take turns, up to three runs if the graph changes, starts from wire groups for the same method and resolution, community_id is the … (`src/actors/gpu/clustering_actor.rs`)
- The trust table records a kernel as trusted only once its test passes (`docs/GPU-wire-abi.md:233-250`)

## Re-verified 2026-12-25 (`0c1ec6d03`, repulsion by domain as stored numbers)

The document changed for the force kernels only; no analytics kernel and no row of the trust table did.

**Not checked clause by clause.** Checked by reading the diff.

## Re-verified, 2026-12-26 at `d40acfde3`

Of the cited files only `docs/GPU-wire-abi.md` changed: it describes the global `g_force_settings` and the unread `class_charge`. No analytics kernel, conformance test or row of the trust table changed. The clauses hold; the point under **Differs** (no test of the exact set for LOF) stands.

## Re-verified, 2026-12-26 at `ef9e23e50`

Of the cited files only `docs/GPU-wire-abi.md` changed: it now says that a GPU build stops when `nvcc` cannot compile a linked file, PageRank among them. No kernel, conformance test or row of the trust table changed. The three conformance tests passed on a GPU at this commit.
