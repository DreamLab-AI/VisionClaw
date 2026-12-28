//! The first engine of a process starts by itself. This test is alone in its file, and so in its
//! process, because any other GPU test would start CUDA for it and hide a failure.
#![cfg(feature = "gpu")]

use visionclaw_gpu::ptx_loader::{load_ptx_module_sync, PTXModule};
use visionclaw_server::utils::unified_gpu_compute::UnifiedGPUCompute;

#[test]
#[ignore = "needs a CUDA device: run with --ignored on a GPU"]
fn the_first_engine_of_a_process_starts_cuda_itself() {
    // Which card this is has to be asked in another process: asking here would start CUDA.
    if std::env::var_os("FIRST_START_CARD_CHECK").is_some() {
        drop(visionclaw_gpu::test_device::context("first engine"));
        return;
    }
    let checked = std::process::Command::new(std::env::current_exe().expect("this binary"))
        .args([
            "--exact",
            "the_first_engine_of_a_process_starts_cuda_itself",
            "--ignored",
            "--nocapture",
        ])
        .env("FIRST_START_CARD_CHECK", "1")
        .status()
        .expect("run");
    assert!(checked.success(), "the card was not accepted");

    let ptx = load_ptx_module_sync(PTXModule::VisionflowUnified).expect("the layout kernels");
    if let Err(e) = UnifiedGPUCompute::new(4, 4, &ptx) {
        panic!("the first engine did not start: {e:#}");
    }
}
