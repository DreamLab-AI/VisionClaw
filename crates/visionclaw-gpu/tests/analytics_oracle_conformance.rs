//! ADR-2061 — GPU analytics kernel conformance against the CPU reference oracle.
//!
//! `docs/GPU-wire-abi.md` recorded PageRank, DBSCAN, LOF and Louvain as
//! *code-fixed but not output-validated*: the in-source fix markers were
//! reviewed, but no reference implementation had ever confirmed what the
//! kernels actually compute. Those four values reach clients on the wire at V3
//! offsets `cluster_id@36`, `anomaly_score@40`, `community_id@44` and
//! `centrality@48`, so an unvalidated kernel is an unvalidated answer to a
//! user-facing query.
//!
//! This suite closes that gap. Each test drives the **compiled PTX kernel
//! itself** — no server-side wrapper in the path — over a fixture from
//! `visionclaw-analytics-oracle`, and asserts the result against that crate's
//! pure-`std` CPU reference at exactly the tolerances ADR-2061 fixes:
//!
//! | Kernel   | Bar (ADR-2061) |
//! |----------|----------------|
//! | PageRank | per-node `|Δ| < 1e-4` vs `pagerank(g, 0.85, 100)`, and exact top-decile ranking order |
//! | DBSCAN   | exact label agreement up to cluster-id permutation, noise set included |
//! | LOF      | per-point `|Δ| < 1e-3` vs `lof(points, k)`, and an exactly matching >95th-percentile set |
//!
//! Louvain and Leiden run on the host since 2026-12-24; their bars are checked in the
//! server's `utils::communities` tests.
//!
//! # Why the kernels are driven directly
//!
//! `visionclaw-gpu` owns the `.cu` sources and the PTX loader; the production
//! driver (`UnifiedGPUCompute`) lives in the root `visionclaw-server` crate,
//! which *depends on* this one. Asserting from here would invert that edge, so
//! the harness below reimplements the host-side launch sequence for each kernel
//! against the same PTX the server loads. That scopes the suite honestly: it
//! validates **the kernels as compiled**, which is where every fix marker in
//! the trust table lives. The thin server-side wrapper that marshals buffers
//! into these launches is not covered here.
//!
//! # Running
//!
//! Every test is `#[ignore]`-gated (the convention the root crate's
//! `tests/analytics_correctness_test.rs` already uses), so a CPU-only CI job
//! runs `cargo test` green without a device. On a CUDA host:
//!
//! ```sh
//! cargo test -p visionclaw-gpu --test analytics_oracle_conformance \
//!     -- --ignored --nocapture --test-threads=1
//! ```
//!
//! `--test-threads=1` is not optional in spirit: each test creates its own CUDA
//! context, and serialising them keeps device memory and the measured numbers
//! reproducible. A host that has no CUDA device skips, unless one is
//! required (`visionclaw_gpu::test_device`).

#![allow(clippy::too_many_arguments)]

use cust::context::Context;
use cust::launch;
use cust::memory::{CopyDestination, DeviceBuffer, DeviceCopy};
use cust::module::Module;
use cust::stream::{Stream, StreamFlags};

use visionclaw_analytics_oracle as oracle;
use visionclaw_gpu::ptx_loader::{load_ptx_module_sync, PTXModule};

// ===========================================================================
// Harness
// ===========================================================================

/// A live CUDA context plus the PTX module a test needs.
///
/// Held for the whole test: dropping the [`Context`] tears down every device
/// allocation made under it.
///
/// **Field order is load-bearing.** Rust drops struct fields in declaration
/// order, and a [`Module`] or [`Stream`] belongs to the context that created it
/// — destroying the context first and the module second segfaults inside the
/// driver. `_ctx` is therefore declared last so it is destroyed last.
struct Gpu {
    module: Module,
    stream: Stream,
    ptx: String,
    _ctx: Context,
}

/// Bring up CUDA and load `module`, or return `None` with a printed reason.
///
/// `None` only without a device. The caller does `let Some(gpu) = setup(..) else { return }`.
fn setup(module: PTXModule, test: &str) -> Option<Gpu> {
    let ctx = visionclaw_gpu::test_device::context(test)?;
    let ptx = load_ptx_module_sync(module).expect("PTX");
    let m = Module::from_ptx(&ptx, &[]).expect("module");
    let stream = Stream::new(StreamFlags::NON_BLOCKING, None).expect("stream");
    Some(Gpu {
        module: m,
        stream,
        ptx,
        _ctx: ctx,
    })
}

impl Gpu {
    /// Resolve a kernel by its **source** name, tolerating C++ mangling.
    ///
    /// `gpu_clustering_kernels.cu` wraps its kernels in `extern "C"` so their
    /// PTX entries are unmangled, but `pagerank.cu` does not — there the entry
    /// is `_Z25pagerank_iteration_kernelPKfPfPKiS3_S3_iff`. Hard-coding mangled
    /// names would bind this suite to one nvcc release, so instead the PTX text
    /// is scanned for the entry whose symbol contains the source name. The
    /// containment test is unambiguous for every name used here: no kernel in
    /// these modules is a strict substring of another.
    fn kernel(&self, source_name: &str) -> Option<cust::function::Function<'_>> {
        let entry = self.ptx.lines().find_map(|line| {
            let rest = line.trim().strip_prefix(".visible .entry ")?;
            let sym = rest.split(['(', ' ', '\t']).next()?.trim();
            (sym == source_name || sym.contains(source_name)).then(|| sym.to_string())
        })?;
        match self.module.get_function(&entry) {
            Ok(f) => Some(f),
            Err(e) => {
                eprintln!("kernel {source_name} (entry {entry}) not loadable: {e}");
                None
            }
        }
    }
}

fn grid_for(n: usize, block: u32) -> u32 {
    (n as u32).div_ceil(block)
}

fn download<T: DeviceCopy + Default + Clone>(buf: &DeviceBuffer<T>, len: usize) -> Vec<T> {
    let mut host = vec![T::default(); len];
    buf.copy_to(&mut host).expect("device -> host copy");
    host
}

/// Both-direction unit-weight CSR, the layout the graph kernels expect.
///
/// The fixtures store each undirected edge once; the kernels want each
/// direction present, so `|indices| == 2 * |edges|`.
fn undirected_csr(g: &oracle::GraphFixture) -> (Vec<i32>, Vec<i32>, Vec<f32>) {
    let mut adj: Vec<Vec<i32>> = vec![Vec::new(); g.n];
    for &(u, v) in &g.edges {
        adj[u as usize].push(v as i32);
        adj[v as usize].push(u as i32);
    }
    let mut offsets = Vec::with_capacity(g.n + 1);
    let mut indices = Vec::new();
    offsets.push(0i32);
    for a in &adj {
        indices.extend_from_slice(a);
        offsets.push(indices.len() as i32);
    }
    let weights = vec![1.0f32; indices.len()];
    (offsets, indices, weights)
}

/// Rank indices by descending value, breaking ties by ascending index.
///
/// The tiebreak is what makes "ranking order must match exactly" a testable
/// claim on symmetric fixtures: on `triangle` every node holds exactly 1/3, so
/// without a deterministic tiebreak the ordering is meaningless and any
/// comparison is noise. Applying the same rule to both sides compares the part
/// of the order that is actually determined by the values.
fn ranking(values: &[f64]) -> Vec<usize> {
    let mut idx: Vec<usize> = (0..values.len()).collect();
    idx.sort_by(|&a, &b| {
        values[b]
            .partial_cmp(&values[a])
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(a.cmp(&b))
    });
    idx
}

/// Check that two labellings agree up to a renaming of the labels.
///
/// Verifies a *bijection*, not merely a function: `a -> b` and `b -> a` are both
/// built, so a GPU result that merges two oracle clusters into one is rejected
/// (it would be a valid function one way but not the other). Returns the first
/// disagreement as an error string.
fn same_partition(a: &[i32], b: &[i32]) -> Result<(), String> {
    if a.len() != b.len() {
        return Err(format!("length {} vs {}", a.len(), b.len()));
    }
    use std::collections::HashMap;
    let mut fwd: HashMap<i32, i32> = HashMap::new();
    let mut rev: HashMap<i32, i32> = HashMap::new();
    for (i, (&x, &y)) in a.iter().zip(b.iter()).enumerate() {
        // Noise (-1) is a distinguished label, never permuted onto a cluster.
        if (x < 0) != (y < 0) {
            return Err(format!("point {i}: noise mismatch, gpu={x} oracle={y}"));
        }
        if let Some(&m) = fwd.get(&x) {
            if m != y {
                return Err(format!("point {i}: gpu label {x} maps to both {m} and {y}"));
            }
        } else {
            fwd.insert(x, y);
        }
        if let Some(&m) = rev.get(&y) {
            if m != x {
                return Err(format!(
                    "point {i}: oracle label {y} maps to both {m} and {x}"
                ));
            }
        } else {
            rev.insert(y, x);
        }
    }
    Ok(())
}

// ===========================================================================
// PageRank — pagerank.cu
// ===========================================================================

/// Run the GPU PageRank power iteration and return the final vector.
///
/// Mirrors the oracle's schedule exactly (`damping = 0.85`, 100 iterations,
/// renormalise at the end) so any divergence is the kernel's, not the schedule's.
/// The dangling-mass path (D8's two-kernel global reduction) is launched every
/// iteration even on connected fixtures, so the corrected kernels are exercised
/// rather than merely present.
fn gpu_pagerank(gpu: &Gpu, g: &oracle::GraphFixture, damping: f32, iters: usize) -> Vec<f64> {
    let n = g.n;
    // The iteration kernel walks *incoming* edges, so it wants CSC. For an
    // undirected graph CSC == CSR, and out-degree == degree.
    let (offsets, indices, _) = undirected_csr(g);
    let out_degree: Vec<i32> = (0..n).map(|i| offsets[i + 1] - offsets[i]).collect();

    let block = 256u32;
    let grid = grid_for(n, block);
    let stream = &gpu.stream;

    let d_offsets = DeviceBuffer::from_slice(&offsets).unwrap();
    let d_indices = DeviceBuffer::from_slice(&indices).unwrap();
    let d_outdeg = DeviceBuffer::from_slice(&out_degree).unwrap();
    let mut d_old = DeviceBuffer::<f32>::zeroed(n).unwrap();
    let mut d_new = DeviceBuffer::<f32>::zeroed(n).unwrap();
    let d_partial = DeviceBuffer::<f32>::zeroed(grid as usize).unwrap();

    let k_init = gpu
        .kernel("pagerank_init_kernel")
        .expect("pagerank_init_kernel");
    let k_iter = gpu
        .kernel("pagerank_iteration_kernel")
        .expect("pagerank_iteration_kernel");
    let k_dsum = gpu
        .kernel("pagerank_dangling_sum_kernel")
        .expect("pagerank_dangling_sum_kernel");
    let k_dist = gpu
        .kernel("pagerank_dangling_distribute_kernel")
        .expect("pagerank_dangling_distribute_kernel");

    let shared = (block as usize * std::mem::size_of::<f32>()) as u32;
    let teleport = (1.0 - damping) / n as f32;

    // SAFETY (applies to every launch in this function): each buffer is
    // allocated with at least the element count passed as the kernel's `n`
    // argument, the grid covers exactly that range with an in-kernel bounds
    // check, and the dynamic shared-memory request matches the `extern
    // __shared__ float[]` each reduction kernel indexes by `threadIdx.x`
    // (< blockDim.x). Every launch is on one stream, synchronised before any
    // host read, so there is no concurrent access to a device buffer.
    unsafe {
        launch!(k_init<<<grid, block, 0, stream>>>(d_old.as_device_ptr(), n as i32)).unwrap();

        for _ in 0..iters {
            launch!(k_iter<<<grid, block, 0, stream>>>(
                d_old.as_device_ptr(),
                d_new.as_device_ptr(),
                d_offsets.as_device_ptr(),
                d_indices.as_device_ptr(),
                d_outdeg.as_device_ptr(),
                n as i32,
                damping,
                teleport
            ))
            .unwrap();

            // D8 global dangling path: per-block partial sums, then a
            // single-block distribute that reduces them to one total.
            launch!(k_dsum<<<grid, block, shared, stream>>>(
                d_old.as_device_ptr(),
                d_outdeg.as_device_ptr(),
                d_partial.as_device_ptr(),
                n as i32
            ))
            .unwrap();
            launch!(k_dist<<<1u32, block, 0, stream>>>(
                d_new.as_device_ptr(),
                d_partial.as_device_ptr(),
                grid as i32,
                n as i32,
                damping
            ))
            .unwrap();

            std::mem::swap(&mut d_old, &mut d_new);
        }
    }
    gpu.stream.synchronize().unwrap();

    let host = download(&d_old, n);
    // Renormalise host-side, matching the oracle's closing step: the contract
    // under test is the *distribution*, not the kernel's reduction epsilon.
    let s: f64 = host.iter().map(|&v| v as f64).sum();
    host.iter()
        .map(|&v| if s > 0.0 { v as f64 / s } else { 0.0 })
        .collect()
}

#[test]
#[ignore = "needs GPU: real CUDA device + compiled pagerank PTX (run with --ignored)"]
fn adr_2061_pagerank_matches_oracle() {
    const TEST: &str = "adr_2061_pagerank_matches_oracle";
    let Some(gpu) = setup(PTXModule::Pagerank, TEST) else {
        return;
    };

    let fixtures = vec![
        oracle::triangle(),
        oracle::star(6),
        oracle::linear_chain(10),
        oracle::two_clique(),
        oracle::canonical_live_scale(),
    ];

    let mut failures = Vec::new();
    for g in &fixtures {
        let cpu = oracle::pagerank(g, 0.85, 100);
        let got = gpu_pagerank(&gpu, g, 0.85f32, 100);

        let (worst_i, worst) = cpu
            .iter()
            .zip(got.iter())
            .enumerate()
            .map(|(i, (a, b))| (i, (a - b).abs()))
            .fold((0usize, 0.0f64), |acc, x| if x.1 > acc.1 { x } else { acc });

        // ADR-2061: per-node absolute difference < 1e-4.
        let tol_ok = worst < 1e-4;

        // ADR-2061: the ranking order of the top decile must match exactly.
        let decile = ((g.n as f64 * 0.1).ceil() as usize).max(1);
        let r_cpu = ranking(&cpu);
        let r_gpu = ranking(&got);
        let order_ok = r_cpu[..decile] == r_gpu[..decile];

        let sum: f64 = got.iter().sum();
        println!(
            "  pagerank/{:<20} n={:<6} max|Δ|={:.3e} top-decile({decile}) order={} sum={:.6}",
            g.name,
            g.n,
            worst,
            if order_ok { "match" } else { "DIFFER" },
            sum
        );
        if !tol_ok {
            failures.push(format!(
                "{}: max|Δ|={worst:.3e} at node {worst_i} exceeds 1e-4",
                g.name
            ));
        }
        if !order_ok {
            failures.push(format!(
                "{}: top-decile order differs: gpu={:?} oracle={:?}",
                g.name,
                &r_gpu[..decile.min(8)],
                &r_cpu[..decile.min(8)]
            ));
        }
    }
    assert!(
        failures.is_empty(),
        "PageRank conformance:\n  {}",
        failures.join("\n  ")
    );
}

// ===========================================================================
// DBSCAN — gpu_clustering_kernels.cu
// ===========================================================================

/// Deterministic DBSCAN fixture: two separated 3x3 lattices, one border point,
/// two isolated noise points.
///
/// The border point is the reason this fixture exists. At `[-1.4, 1.0]` it sits
/// 1.4 from lattice-A's `(0,1)` — inside `eps` — but has only that one
/// neighbour, so it is not a core point. ADR-031 D7's contract is that such a
/// point joins the core's cluster rather than being labelled noise, which is
/// precisely what the `atomicMax` fix at `dbscan_propagate_labels_kernel`
/// claims to do. The two lattices sit 20 apart so no point is within `eps` of
/// both, keeping the expected answer unambiguous.
///
/// Returns `(points, eps, min_pts)` with `min_pts` in the oracle's
/// **self-inclusive** convention.
fn dbscan_fixture() -> (Vec<oracle::Pt>, f64, usize) {
    let mut pts: Vec<oracle::Pt> = Vec::new();
    for i in 0..3 {
        for j in 0..3 {
            pts.push([i as f64, j as f64]);
        }
    }
    for i in 0..3 {
        for j in 0..3 {
            pts.push([20.0 + i as f64, j as f64]);
        }
    }
    pts.push([-1.4, 1.0]); // border of lattice A
    pts.push([50.0, 50.0]); // noise
    pts.push([-50.0, 50.0]); // noise
    (pts, 1.5, 4)
}

#[test]
#[ignore = "needs GPU: real CUDA device + compiled clustering PTX (run with --ignored)"]
fn adr_2061_dbscan_matches_oracle() {
    const TEST: &str = "adr_2061_dbscan_matches_oracle";
    let Some(gpu) = setup(PTXModule::GpuClusteringKernels, TEST) else {
        return;
    };

    let (pts, eps, min_pts) = dbscan_fixture();
    let n = pts.len();
    let cpu = oracle::dbscan(&pts, eps, min_pts);

    let px: Vec<f32> = pts.iter().map(|p| p[0] as f32).collect();
    let py: Vec<f32> = pts.iter().map(|p| p[1] as f32).collect();
    let pz = vec![0.0f32; n];

    let max_neighbors = n as i32;
    let offsets: Vec<i32> = (0..n as i32).map(|i| i * max_neighbors).collect();

    let block = 128u32;
    let grid = grid_for(n, block);
    let stream = &gpu.stream;

    let d_x = DeviceBuffer::from_slice(&px).unwrap();
    let d_y = DeviceBuffer::from_slice(&py).unwrap();
    let d_z = DeviceBuffer::from_slice(&pz).unwrap();
    let d_nbrs = DeviceBuffer::<i32>::zeroed(n * max_neighbors as usize).unwrap();
    let d_counts = DeviceBuffer::<i32>::zeroed(n).unwrap();
    let d_offsets = DeviceBuffer::from_slice(&offsets).unwrap();
    let d_labels = DeviceBuffer::<i32>::zeroed(n).unwrap();
    let mut d_changed = DeviceBuffer::<i32>::zeroed(1).unwrap();

    let k_nbr = gpu
        .kernel("dbscan_find_neighbors_kernel")
        .expect("dbscan_find_neighbors_kernel");
    let k_core = gpu
        .kernel("dbscan_mark_core_points_kernel")
        .expect("dbscan_mark_core_points_kernel");
    let k_prop = gpu
        .kernel("dbscan_propagate_labels_kernel")
        .expect("dbscan_propagate_labels_kernel");
    let k_noise = gpu
        .kernel("dbscan_finalize_noise_kernel")
        .expect("dbscan_finalize_noise_kernel");

    // The kernel's `neighbor_counts` excludes the point itself (`if (i == j)
    // continue`), while the oracle's core test is `nbrs.len() + 1 >= min_pts`.
    // The two agree only when the device is given `min_pts - 1`. This is a
    // host-side calling convention, not a kernel defect — pinning it here is
    // the point of the test.
    let device_min_pts = min_pts as i32 - 1;

    // SAFETY: every buffer is sized for `n` (or `n * max_neighbors` for the
    // flattened neighbour lists, which `neighbor_offsets` indexes by
    // `i * max_neighbors`), the grid covers `n` with in-kernel bounds checks,
    // and each phase is separated by a stream synchronise so no kernel reads a
    // buffer another is still writing.
    unsafe {
        launch!(k_nbr<<<grid, block, 0, stream>>>(
            d_x.as_device_ptr(),
            d_y.as_device_ptr(),
            d_z.as_device_ptr(),
            d_nbrs.as_device_ptr(),
            d_counts.as_device_ptr(),
            d_offsets.as_device_ptr(),
            eps as f32,
            n as i32,
            max_neighbors
        ))
        .unwrap();
        launch!(k_core<<<grid, block, 0, stream>>>(
            d_counts.as_device_ptr(),
            d_labels.as_device_ptr(),
            device_min_pts,
            n as i32
        ))
        .unwrap();
        gpu.stream.synchronize().unwrap();

        // Label propagation to a fixpoint. `n + 2` is a hard bound: each
        // sweep either changes at least one label or terminates, and labels
        // only ever move monotonically toward the lowest core id in a
        // component, of which there are at most `n`.
        for _ in 0..(n + 2) {
            d_changed.copy_from(&[0i32]).unwrap();
            launch!(k_prop<<<grid, block, 0, stream>>>(
                d_nbrs.as_device_ptr(),
                d_counts.as_device_ptr(),
                d_offsets.as_device_ptr(),
                d_labels.as_device_ptr(),
                d_changed.as_device_ptr(),
                n as i32
            ))
            .unwrap();
            gpu.stream.synchronize().unwrap();
            let changed = download(&d_changed, 1)[0];
            if changed == 0 {
                break;
            }
        }

        launch!(k_noise<<<grid, block, 0, stream>>>(d_labels.as_device_ptr(), n as i32)).unwrap();
    }
    gpu.stream.synchronize().unwrap();

    let got = download(&d_labels, n);
    let expect: Vec<i32> = cpu
        .iter()
        .map(|c| c.map(|v| v as i32).unwrap_or(-1))
        .collect();

    let counts = download(&d_counts, n);
    println!("  dbscan/n={n} eps={eps} min_pts={min_pts} (device min_pts={device_min_pts})");
    println!("    gpu labels    = {got:?}");
    println!("    oracle labels = {expect:?}");
    println!("    gpu nbr counts= {counts:?}");

    let gpu_noise = got.iter().filter(|&&l| l < 0).count();
    let cpu_noise = expect.iter().filter(|&&l| l < 0).count();
    println!("    noise: gpu={gpu_noise} oracle={cpu_noise}");

    // ADR-2061: exact agreement up to cluster-label permutation, noise included.
    if let Err(e) = same_partition(&got, &expect) {
        panic!("DBSCAN diverges from oracle: {e}\n  gpu={got:?}\n  oracle={expect:?}");
    }
}

// ===========================================================================
// LOF — gpu_clustering_kernels.cu
// ===========================================================================

/// Deterministic LOF fixture: seven points in general position plus one clear
/// outlier at `[8, 8]`.
///
/// "General position" is load-bearing. The oracle's k-neighbourhood keeps every
/// point at distance `<= kth` (`dd <= kth`), so on a symmetric point set it can
/// hold more than `k` members, while the GPU's insertion-sort buffer is capped
/// at exactly `k`. Choosing coordinates with no tied distances removes that
/// difference from the comparison, so what the test measures is the LOF
/// formula, not a tie-handling artefact.
fn lof_fixture() -> (Vec<oracle::Pt>, usize) {
    (
        vec![
            [0.0, 0.0],
            [1.0, 0.2],
            [0.3, 1.1],
            [1.2, 1.3],
            [0.6, 0.5],
            [2.1, 0.9],
            [0.9, 2.2],
            [8.0, 8.0],
        ],
        3,
    )
}

/// The points above the 95th percentile of `scores`, which ADR-2061 wants matched exactly. The
/// percentile is interpolated between the two scores it falls between.
fn above_95th_percentile(scores: &[f64]) -> Vec<usize> {
    let mut sorted = scores.to_vec();
    sorted.sort_by(f64::total_cmp);
    let rank = 0.95 * (sorted.len() - 1) as f64;
    let (below, above) = (sorted[rank.floor() as usize], sorted[rank.ceil() as usize]);
    let percentile = below + (above - below) * rank.fract();
    (0..scores.len())
        .filter(|&i| scores[i] > percentile)
        .collect()
}

#[test]
fn the_outlier_set_is_what_lies_above_the_95th_percentile() {
    // 0..=40: the percentile is 38, so two points lie above it.
    let scores: Vec<f64> = (0..=40).rev().map(f64::from).collect();
    assert_eq!(above_95th_percentile(&scores), [0, 1]);
    // Eight points: only the outlier.
    let mut few = vec![1.0; 7];
    few.push(7.0);
    assert_eq!(above_95th_percentile(&few), [7]);
}

/// The staged LOF kernels (`lof_knn`, `lof_density`, `lof_score`), which the server runs, on the
/// fixture above and on a planted outlier among 300 points at the default k of 20.
#[test]
#[ignore = "needs GPU: real CUDA device + compiled clustering PTX (run with --ignored)"]
fn adr_2061_staged_lof_matches_oracle() {
    const TEST: &str = "adr_2061_staged_lof_matches_oracle";
    const ROW: usize = 64;
    let Some(gpu) = setup(PTXModule::GpuClusteringKernels, TEST) else {
        return;
    };

    // A golden-angle spiral: deterministic and close to uniform over a disc of radius 100.
    let mut disc: Vec<oracle::Pt> = (0..300)
        .map(|i| {
            let r = 100.0 * ((i as f64 + 0.5) / 300.0).sqrt();
            let a = i as f64 * 2.399_963;
            [r * a.cos(), r * a.sin()]
        })
        .collect();
    disc.push([260.0, 260.0]);

    for (name, (pts, k)) in [("general", lof_fixture()), ("planted", (disc, 20))] {
        let n = pts.len();
        let cpu = oracle::lof(&pts, k);
        let axis = |a: usize| -> Vec<f32> { pts.iter().map(|p| p[a] as f32).collect() };
        let d_x = DeviceBuffer::from_slice(&axis(0)).unwrap();
        let d_y = DeviceBuffer::from_slice(&axis(1)).unwrap();
        let d_z = DeviceBuffer::<f32>::zeroed(n).unwrap();
        let d_nbr = DeviceBuffer::<i32>::zeroed(n * ROW).unwrap();
        let d_dist = DeviceBuffer::<f32>::zeroed(n * ROW).unwrap();
        let d_count = DeviceBuffer::<i32>::zeroed(n).unwrap();
        let d_lrd = DeviceBuffer::<f32>::zeroed(n).unwrap();
        let d_lof = DeviceBuffer::<f32>::zeroed(n).unwrap();
        let knn = gpu.kernel("lof_knn_kernel").expect("lof_knn_kernel");
        let density = gpu
            .kernel("lof_density_kernel")
            .expect("lof_density_kernel");
        let score = gpu.kernel("lof_score_kernel").expect("lof_score_kernel");
        let block = 64u32;
        let grid = grid_for(n, block);
        let stream = &gpu.stream;
        // SAFETY: every buffer is sized to `n`, or to `n` rows of the kernels' LOF_ROW, and each
        // kernel bounds-checks its index against `n`.
        unsafe {
            launch!(knn<<<grid, block, 0, stream>>>(
                d_x.as_device_ptr(),
                d_y.as_device_ptr(),
                d_z.as_device_ptr(),
                d_nbr.as_device_ptr(),
                d_dist.as_device_ptr(),
                d_count.as_device_ptr(),
                n as i32,
                k as i32,
                f32::INFINITY
            ))
            .unwrap();
            launch!(density<<<grid, block, 0, stream>>>(
                d_nbr.as_device_ptr(),
                d_dist.as_device_ptr(),
                d_count.as_device_ptr(),
                d_lrd.as_device_ptr(),
                n as i32
            ))
            .unwrap();
            launch!(score<<<grid, block, 0, stream>>>(
                d_nbr.as_device_ptr(),
                d_count.as_device_ptr(),
                d_lrd.as_device_ptr(),
                d_lof.as_device_ptr(),
                n as i32
            ))
            .unwrap();
        }
        gpu.stream.synchronize().unwrap();

        let got: Vec<f64> = download(&d_lof, n).iter().map(|&v| v as f64).collect();
        let worst = cpu
            .iter()
            .zip(&got)
            .map(|(a, b)| (a - b).abs())
            .fold(0.0, f64::max);
        println!(
            "  staged lof/{name} n={n} k={k}: max|Δ|={worst:.3e}, last point gpu={:.4} oracle={:.4}",
            got[n - 1],
            cpu[n - 1]
        );
        assert!(
            worst < 1e-3,
            "{name}: LOF max|Δ|={worst:.6e} exceeds the ADR-2061 bar"
        );
        assert_eq!(ranking(&got)[0], n - 1, "{name}: the outlier ranks first");
        assert_eq!(
            above_95th_percentile(&got),
            above_95th_percentile(&cpu),
            "{name}: the set above the 95th percentile"
        );
    }
}
