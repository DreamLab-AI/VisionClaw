use log::{error, info, warn};

pub fn validate_ptx_content(ptx_content: &str) -> Result<(), String> {
    if ptx_content.trim().is_empty() {
        return Err("PTX content is empty".to_string());
    }

    if !ptx_content.contains(".version") {
        return Err("PTX content missing .version directive".to_string());
    }

    if !ptx_content.contains(".target") {
        return Err("PTX content missing .target directive".to_string());
    }

    let required_kernels = [
        "build_grid_kernel",
        "compute_cell_bounds_kernel",
        "force_pass_kernel",
        "integrate_pass_kernel",
        "relaxation_step_kernel",
    ];

    for kernel in &required_kernels {
        if !ptx_content.contains(kernel) {
            warn!(
                "PTX validation: missing expected kernel function: {}",
                kernel
            );
        }
    }

    info!(
        "PTX validation successful: {} bytes, contains required directives",
        ptx_content.len()
    );
    Ok(())
}

pub fn diagnose_ptx_error(error: &str) -> String {
    let mut diagnosis = String::new();
    diagnosis.push_str("PTX Error Diagnosis:\n");

    if error.contains("device kernel image is invalid") {
        diagnosis.push_str("  ⚠️  'device kernel image is invalid' error detected\n");
        diagnosis.push_str("  Possible causes:\n");
        diagnosis.push_str("    - PTX architecture mismatch (check CUDA_ARCH)\n");
        diagnosis.push_str("    - Corrupted PTX file\n");
        diagnosis.push_str("    - CUDA driver/runtime version mismatch\n");
        diagnosis.push_str("  🛠️  Solutions:\n");
        diagnosis.push_str("    - Rebuild with correct CUDA_ARCH (75, 80, 86, etc.)\n");
        diagnosis.push_str("    - Check CUDA driver version with nvidia-smi\n");
        diagnosis.push_str("    - Verify PTX file integrity\n");
    } else if error.contains("no kernel image is available") {
        diagnosis.push_str("  ⚠️  'no kernel image is available' error detected\n");
        diagnosis.push_str("  Possible causes:\n");
        diagnosis.push_str("    - PTX compilation failed\n");
        diagnosis.push_str("    - Wrong GPU architecture target\n");
        diagnosis.push_str("  🛠️  Solutions:\n");
        diagnosis.push_str("    - Check nvcc compilation output\n");
        diagnosis.push_str("    - Set correct CUDA_ARCH environment variable\n");
    } else if error.contains("Module::from_ptx") {
        diagnosis.push_str("  ⚠️  Module creation from PTX failed\n");
        diagnosis.push_str("  Possible causes:\n");
        diagnosis.push_str("    - Invalid PTX syntax\n");
        diagnosis.push_str("    - Missing kernel functions\n");
        diagnosis.push_str("  🛠️  Solutions:\n");
        diagnosis.push_str("    - Validate PTX content manually\n");
        diagnosis.push_str("    - Check CUDA compilation warnings\n");
    }

    diagnosis.push('\n');
    error!("PTX Error Diagnosed: {}", diagnosis);
    diagnosis
}

pub fn validate_kernel_launch(
    kernel_name: &str,
    grid_size: u32,
    block_size: u32,
    num_nodes: usize,
) -> Result<(), String> {
    if grid_size == 0 {
        return Err(format!("Invalid grid size 0 for kernel {}", kernel_name));
    }

    if block_size == 0 || block_size > 1024 {
        return Err(format!(
            "Invalid block size {} for kernel {} (must be 1-1024)",
            block_size, kernel_name
        ));
    }

    if num_nodes == 0 {
        return Err(format!("Cannot launch kernel {} with 0 nodes", kernel_name));
    }

    let total_threads = grid_size as usize * block_size as usize;
    if total_threads < num_nodes {
        warn!(
            "Kernel {} may have insufficient threads: {} total, {} nodes",
            kernel_name, total_threads, num_nodes
        );
    }

    info!(
        "Kernel launch validation passed: {} (grid: {}, block: {}, nodes: {})",
        kernel_name, grid_size, block_size, num_nodes
    );
    Ok(())
}
