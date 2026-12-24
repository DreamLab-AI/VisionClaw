// PTX cold-start smoke tests
// Without a CUDA device they skip, or fail if one is required (`visionclaw_gpu::test_device`).
// Validates that PTX loads, Module::from_ptx succeeds, and required kernels exist.
// Also sanity-checks UnifiedGPUCompute::new for a tiny graph.

use cust::module::Module;

#[test]
fn ptx_module_loads_and_kernels_present() {
    let Some(_ctx) = visionclaw_gpu::test_device::context("PTX smoke") else {
        return;
    };

    // 1) Load PTX (build-time path or runtime nvcc fallback)
    let ptx = match visionclaw_server::utils::ptx::load_ptx_sync() {
        Ok(s) => {
            println!(
                "[PTX-SMOKE] PTX loaded ({} bytes), arch=sm_{}",
                s.len(),
                visionclaw_server::utils::ptx::effective_cuda_arch()
            );
            s
        }
        Err(e) => {
            panic!("[PTX-SMOKE] Failed to load PTX: {e}");
        }
    };

    // 2) Create module from PTX
    let module = match Module::from_ptx(&ptx, &[]) {
        Ok(m) => {
            println!("[PTX-SMOKE] PTX module created successfully");
            m
        }
        Err(e) => {
            // Surface diagnosis like the runtime does
            let diag = visionclaw_server::utils::gpu_diagnostics::diagnose_ptx_error(&format!(
                "Module::from_ptx error: {e}"
            ));
            panic!("[PTX-SMOKE] Module::from_ptx failed: {e}\n{diag}");
        }
    };

    // 3) Validate expected kernels exist
    let expected = [
        "build_grid_kernel",
        "compute_cell_bounds_kernel",
        "force_pass_kernel",
        "integrate_pass_kernel",
        "relaxation_step_kernel",
    ];

    for k in expected {
        assert!(
            module.get_function(k).is_ok(),
            "[PTX-SMOKE] Missing expected kernel symbol: {k}"
        );
    }

    println!("[PTX-SMOKE] ✅ All expected kernels present");
}

#[test]
fn unified_gpu_compute_new_smoke() {
    let Some(_ctx) = visionclaw_gpu::test_device::context("PTX smoke") else {
        return;
    };

    // Try building a minimal UnifiedGPUCompute context to catch wiring issues end-to-end.
    let ptx = match visionclaw_server::utils::ptx::load_ptx_sync() {
        Ok(s) => s,
        Err(e) => {
            panic!("[PTX-SMOKE] Failed to load PTX: {e}");
        }
    };

    // Tiny graph: 16 nodes, 0 edges
    match visionclaw_server::utils::unified_gpu_compute::UnifiedGPUCompute::new(16, 0, &ptx) {
        Ok(_gpu) => {
            println!("[PTX-SMOKE] ✅ UnifiedGPUCompute::new succeeded for tiny graph");
            // Drop to release resources
        }
        Err(e) => {
            panic!("[PTX-SMOKE] UnifiedGPUCompute::new failed: {e}");
        }
    };
}
