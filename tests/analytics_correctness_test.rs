//! ADR-031 D7 — Analytics correctness-as-contract suite: GPU-gated companions.
//!
//! The CPU-reference known-answer tests (two_clique/pagerank/dbscan/lof), the
//! property-based invariants, the NFR checks, and the writer invariants moved to
//! the CUDA-free `visionclaw-analytics-oracle` crate
//! (`crates/visionclaw-analytics-oracle/tests/analytics_correctness.rs`) so the
//! ubuntu `CPU_CRATES` CI job (`cargo test`) actually runs them as a merge gate —
//! this root crate links libcuda and is excluded from that job, so the suite
//! previously gated nothing.
//!
//! What remains here are the tests that genuinely need a real CUDA device +
//! compiled PTX. They are `#[ignore]` and run on the developer's GPU host via
//! `cargo test -- --ignored`. A host without a CUDA device or compiled PTX skips
//! cleanly (lacking a GPU is not a correctness failure); only a real bad result
//! fails. The CPU oracle they are asserted against is the crate above.

// ===========================================================================
// GPU-GATED KNOWN-ANSWER + ORACLE TESTS (real CUDA device + compiled PTX)
// ===========================================================================

mod lof_tests {
    use visionclaw_analytics_oracle::lof;
    use visionclaw_server::utils::ptx::{load_ptx_module_sync, PTXModule};
    use visionclaw_server::utils::unified_gpu_compute::UnifiedGPUCompute;

    /// The server's LOF pass against the CPU oracle, on a golden-angle spiral (close to uniform
    /// over a disc of radius 150) and one point far outside it.
    #[test]
    #[ignore = "needs GPU: real CUDA device + compiled PTX (run with --ignored)"]
    fn gpu_lof_matches_cpu_reference() {
        let mut points: Vec<[f64; 2]> = (0..400)
            .map(|i| {
                let r = 150.0 * ((i as f64 + 0.5) / 400.0).sqrt();
                let a = i as f64 * 2.399_963;
                [r * a.cos(), r * a.sin()]
            })
            .collect();
        points.push([380.0, -380.0]);
        let n = points.len();

        // Kept for the life of the process: releasing it would pull the primary context from
        // under the tests that follow.
        let Some(cuda) = visionclaw_gpu::test_device::context("gpu_lof_matches_cpu_reference")
        else {
            return;
        };
        std::mem::forget(cuda);
        let unified = load_ptx_module_sync(PTXModule::VisionflowUnified).expect("unified PTX");
        let clustering =
            load_ptx_module_sync(PTXModule::GpuClusteringKernels).expect("clustering PTX");
        let mut gpu =
            UnifiedGPUCompute::new_with_modules(n, n, &unified, Some(&clustering)).expect("engine");
        let axis = |a: usize| -> Vec<f32> { points.iter().map(|p| p[a] as f32).collect() };
        gpu.upload_positions(&axis(0), &axis(1), &vec![0.0; n])
            .expect("positions");

        let run = gpu.detect_lof_outliers(20, None, 1.5).expect("LOF");
        for (i, (&got, want)) in run.scores.iter().zip(lof(&points, 20)).enumerate() {
            assert!(
                (f64::from(got) - want).abs() < 1e-3,
                "point {i}: GPU {got}, oracle {want}"
            );
        }
        assert_eq!(run.outliers, vec![n - 1]);
    }
}
