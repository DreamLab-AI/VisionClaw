// GPU PageRank Centrality Implementation
// Compiled by build.rs as an object file and linked into libthrust_wrapper.a.
// FFI declarations in src/utils/unified_gpu_compute/types.rs.
//
// Implements the power iteration algorithm for PageRank computation
//
// PageRank Formula: PR(v) = (1-d)/N + d * Σ(PR(u)/deg(u))
// where d = damping factor (typically 0.85), N = number of nodes
//
// This kernel uses sparse CSC (Compressed Sparse Column) format for O(n+m) iteration.
// The caller must transpose the CSR graph to CSC before passing to the iterate kernels.

#include <cuda_runtime.h>
#include <cmath>

// Device constants for PageRank computation
__constant__ float DAMPING_FACTOR = 0.85f;
__constant__ float EPSILON = 1e-6f;

/**
 * Kernel 1: Initialize PageRank values uniformly
 * Each node starts with PR = 1/N
 */
__global__ void pagerank_init_kernel(
    float* __restrict__ pagerank,       // Output: initial PageRank values
    const int num_nodes)                // Number of nodes in graph
{
    int tid = blockIdx.x * blockDim.x + threadIdx.x;

    if (tid < num_nodes) {
        pagerank[tid] = 1.0f / (float)num_nodes;
    }
}

/**
 * Kernel 2: Compute PageRank iteration using CSC (Compressed Sparse Column) format.
 *
 * CSC format provides O(in-degree) access to incoming edges per node, giving
 * overall O(n + m) complexity instead of the previous O(n^2) brute-force scan.
 *
 * CSC Format (transpose of CSR):
 * - col_offsets[v]..col_offsets[v+1] = range in row_indices for node v's INCOMING edges
 * - row_indices[j] = source node for incoming edge j
 * - out_degree[u] = number of outgoing edges from node u (used to weight contribution)
 */
__global__ void pagerank_iteration_kernel(
    const float* __restrict__ pagerank_old,     // Previous iteration values
    float* __restrict__ pagerank_new,           // New iteration values
    const int* __restrict__ col_offsets,        // CSC column pointers (incoming edge ranges)
    const int* __restrict__ row_indices,        // CSC row indices (source nodes)
    const int* __restrict__ out_degree,         // Outgoing edge count per node
    const int num_nodes,                        // Number of nodes
    const float damping,                        // Damping factor (0.85)
    const float teleport)                       // Teleport probability (1-d)/N
{
    const int node = blockIdx.x * blockDim.x + threadIdx.x;

    if (node < num_nodes) {
        float sum = 0.0f;

        // Iterate only over actual incoming edges via CSC structure
        const int start = col_offsets[node];
        const int end = col_offsets[node + 1];
        for (int j = start; j < end; j++) {
            const int src = row_indices[j];
            const int deg = out_degree[src];
            if (deg > 0) {
                sum += pagerank_old[src] / (float)deg;
            }
        }

        pagerank_new[node] = teleport + damping * sum;
    }
}

/**
 * Kernel 3: Optimized PageRank iteration using CSC format with shared memory
 * Uses shared memory to cache frequently accessed pagerank values
 *
 * Like kernel 2, this uses CSC format for O(n+m) complexity.
 * Additionally caches source node pagerank values in shared memory when they
 * fall within the current block's range.
 */
__global__ void pagerank_iteration_optimized_kernel(
    const float* __restrict__ pagerank_old,
    float* __restrict__ pagerank_new,
    const int* __restrict__ col_offsets,
    const int* __restrict__ row_indices,
    const int* __restrict__ out_degree,
    const int num_nodes,
    const float damping,
    const float teleport)
{
    extern __shared__ float shared_pagerank[];

    int tid = blockIdx.x * blockDim.x + threadIdx.x;
    int local_tid = threadIdx.x;
    int block_start = blockIdx.x * blockDim.x;

    // Load this block's pagerank values into shared memory
    if (tid < num_nodes) {
        shared_pagerank[local_tid] = pagerank_old[tid];
    }
    __syncthreads();

    if (tid < num_nodes) {
        float sum = 0.0f;

        // Iterate only over actual incoming edges via CSC structure
        const int start = col_offsets[tid];
        const int end = col_offsets[tid + 1];
        for (int j = start; j < end; j++) {
            int src = row_indices[j];
            int degree = out_degree[src];

            if (degree == 0) continue;

            // Use shared memory when source is within this block's range
            float src_pr;
            if (src >= block_start && src < block_start + (int)blockDim.x && src < num_nodes) {
                src_pr = shared_pagerank[src - block_start];
            } else {
                src_pr = pagerank_old[src];
            }
            sum += src_pr / (float)degree;
        }

        pagerank_new[tid] = teleport + damping * sum;
    }
}

/**
 * Kernel 4: Compute convergence metric (L1 norm of difference)
 * Reduction kernel to check if PageRank has converged
 */
__global__ void pagerank_convergence_kernel(
    const float* __restrict__ pagerank_old,
    const float* __restrict__ pagerank_new,
    float* __restrict__ diff_buffer,        // Output: per-block differences
    const int num_nodes)
{
    extern __shared__ float shared_diff[];

    int tid = blockIdx.x * blockDim.x + threadIdx.x;
    int local_tid = threadIdx.x;

    // Compute local difference
    float local_diff = 0.0f;
    if (tid < num_nodes) {
        local_diff = fabsf(pagerank_new[tid] - pagerank_old[tid]);
    }
    shared_diff[local_tid] = local_diff;
    __syncthreads();

    // Parallel reduction in shared memory with unrolling
    #pragma unroll
    for (int stride = blockDim.x / 2; stride > 0; stride >>= 1) {
        if (local_tid < stride) {
            shared_diff[local_tid] += shared_diff[local_tid + stride];
        }
        __syncthreads();
    }

    // First thread writes block result
    if (local_tid == 0) {
        diff_buffer[blockIdx.x] = shared_diff[0];
    }
}

/**
 * Kernel 5a: Compute dangling node mass using parallel reduction.
 * Each block reduces its portion; block partial sums are written to dangling_partial.
 * A second pass (or host-side sum) combines block results.
 */
__global__ void pagerank_dangling_sum_kernel(
    const float* __restrict__ pagerank_old,
    const int* __restrict__ out_degree,
    float* __restrict__ dangling_partial,       // Output: per-block partial sums
    const int num_nodes)
{
    extern __shared__ float sdata[];

    int tid = blockIdx.x * blockDim.x + threadIdx.x;
    int local_tid = threadIdx.x;

    // Each thread accumulates dangling mass for its element
    float val = 0.0f;
    if (tid < num_nodes && out_degree[tid] == 0) {
        val = pagerank_old[tid];
    }
    sdata[local_tid] = val;
    __syncthreads();

    // Parallel reduction in shared memory
    #pragma unroll
    for (int stride = blockDim.x / 2; stride > 0; stride >>= 1) {
        if (local_tid < stride) {
            sdata[local_tid] += sdata[local_tid + stride];
        }
        __syncthreads();
    }

    if (local_tid == 0) {
        dangling_partial[blockIdx.x] = sdata[0];
    }
}

/**
 * Kernel 5b: Distribute dangling mass uniformly across all nodes.
 * dangling_partial contains per-block partial sums from kernel 5a.
 * Block 0, thread 0 reduces them to a single total, then all threads distribute.
 */
__global__ void pagerank_dangling_distribute_kernel(
    float* __restrict__ pagerank_new,
    const float* __restrict__ dangling_partial,
    const int num_partial_blocks,
    const int num_nodes,
    const float damping)
{
    __shared__ float total_dangling;

    // First thread of first block sums partial results
    if (threadIdx.x == 0 && blockIdx.x == 0) {
        float sum = 0.0f;
        for (int i = 0; i < num_partial_blocks; i++) {
            sum += dangling_partial[i];
        }
        total_dangling = sum;
    }
    // Only block 0 has the computed total — broadcast via shared memory
    // For other blocks, we use a two-kernel approach: the FFI wrapper handles this.
    // This kernel is launched with a single block for simplicity.
    __syncthreads();

    // Distribute from a single block — iterate over all nodes
    for (int i = threadIdx.x; i < num_nodes; i += blockDim.x) {
        pagerank_new[i] += damping * total_dangling / (float)num_nodes;
    }
}

// D8 fix — the legacy per-block `pagerank_dangling_kernel` (and its
// `pagerank_handle_dangling` FFI wrapper) distributed each BLOCK's local
// dangling mass independently. With more than one block the global dangling
// mass was never assembled before redistribution, so the result was
// unnormalised (it did not sum to 1) and depended on block count. It is
// deleted; the correct global path is the two-kernel reduction
// (`pagerank_dangling_sum_kernel` 5a -> `pagerank_dangling_distribute_kernel`
// 5b) driven by the `pagerank_handle_dangling_global` wrapper below.

// C-style wrappers for Rust FFI
extern "C" {
    /**
     * Initialize PageRank values
     */
    void pagerank_init(
        float* pagerank,
        int num_nodes,
        void* stream)
    {
        int block_size = 256;
        int grid_size = (num_nodes + block_size - 1) / block_size;

        pagerank_init_kernel<<<grid_size, block_size, 0, (cudaStream_t)stream>>>(
            pagerank,
            num_nodes
        );
    }

    /**
     * Execute one PageRank iteration.
     *
     * IMPORTANT: The graph must be provided in CSC (Compressed Sparse Column) format:
     *   - row_offsets is actually col_offsets[num_nodes+1]: range of incoming edges per node
     *   - col_indices is actually row_indices[num_edges]: source node for each incoming edge
     *   - out_degree[u] = number of outgoing edges from node u
     *
     * The caller must transpose the CSR representation to CSC before calling this.
     */
    void pagerank_iterate(
        const float* pagerank_old,
        float* pagerank_new,
        const int* row_offsets,      // CSC col_offsets (incoming edge ranges)
        const int* col_indices,      // CSC row_indices (source nodes)
        const int* out_degree,
        int num_nodes,
        float damping,
        void* stream)
    {
        int block_size = 256;
        int grid_size = (num_nodes + block_size - 1) / block_size;

        float teleport = (1.0f - damping) / (float)num_nodes;

        pagerank_iteration_kernel<<<grid_size, block_size, 0, (cudaStream_t)stream>>>(
            pagerank_old,
            pagerank_new,
            row_offsets,
            col_indices,
            out_degree,
            num_nodes,
            damping,
            teleport
        );
    }

    /**
     * Execute optimized PageRank iteration with shared memory.
     * Same CSC format requirement as pagerank_iterate.
     */
    void pagerank_iterate_optimized(
        const float* pagerank_old,
        float* pagerank_new,
        const int* row_offsets,      // CSC col_offsets
        const int* col_indices,      // CSC row_indices
        const int* out_degree,
        int num_nodes,
        float damping,
        void* stream)
    {
        int block_size = 256;
        int grid_size = (num_nodes + block_size - 1) / block_size;
        size_t shared_mem_size = block_size * sizeof(float);

        float teleport = (1.0f - damping) / (float)num_nodes;

        pagerank_iteration_optimized_kernel<<<grid_size, block_size, shared_mem_size, (cudaStream_t)stream>>>(
            pagerank_old,
            pagerank_new,
            row_offsets,
            col_indices,
            out_degree,
            num_nodes,
            damping,
            teleport
        );
    }

    /**
     * Check convergence
     */
    float pagerank_check_convergence(
        const float* pagerank_old,
        const float* pagerank_new,
        float* diff_buffer,
        int num_nodes,
        void* stream)
    {
        int block_size = 256;
        int grid_size = (num_nodes + block_size - 1) / block_size;
        size_t shared_mem_size = block_size * sizeof(float);

        pagerank_convergence_kernel<<<grid_size, block_size, shared_mem_size, (cudaStream_t)stream>>>(
            pagerank_old,
            pagerank_new,
            diff_buffer,
            num_nodes
        );

        // Sum up block results on CPU (simplified)
        float total_diff = 0.0f;
        float* host_buffer = new float[grid_size];
        cudaMemcpyAsync(host_buffer, diff_buffer, grid_size * sizeof(float),
                       cudaMemcpyDeviceToHost, (cudaStream_t)stream);
        cudaStreamSynchronize((cudaStream_t)stream);

        for (int i = 0; i < grid_size; i++) {
            total_diff += host_buffer[i];
        }
        delete[] host_buffer;

        return total_diff;
    }

    /**
     * Handle dangling nodes with GLOBALLY-aggregated mass (correct path).
     *
     * Drop-in replacement for the deleted `pagerank_handle_dangling`: identical
     * signature, so the Rust FFI binding is a one-line symbol rename
     * (`pagerank_handle_dangling` -> `pagerank_handle_dangling_global`).
     *
     * Two-kernel reduction:
     *   5a `pagerank_dangling_sum_kernel`  — per-block partial sums of the
     *      dangling mass (Σ pagerank_old[v] over out_degree[v]==0).
     *   5b `pagerank_dangling_distribute_kernel` — launched as a SINGLE block,
     *      sums every partial into the one global total and distributes
     *      damping * total / N uniformly across ALL nodes.
     * The global total is therefore assembled before redistribution, so the
     * post-iteration vector is mass-conserving and normalises to sum 1.
     */
    void pagerank_handle_dangling_global(
        float* pagerank_new,
        const float* pagerank_old,
        const int* out_degree,
        int num_nodes,
        float damping,
        void* stream)
    {
        int block_size = 256;
        int grid_size = (num_nodes + block_size - 1) / block_size;
        size_t shared_mem_size = block_size * sizeof(float);
        cudaStream_t s = (cudaStream_t)stream;

        // Transient per-block partial-sum buffer.
        float* dangling_partial = nullptr;
        if (cudaMalloc(&dangling_partial, grid_size * sizeof(float)) != cudaSuccess) {
            // Allocation failure: leave pagerank_new untouched (no dangling
            // contribution) rather than corrupt it. Caller's convergence check
            // still terminates; the result degrades gracefully on OOM.
            return;
        }

        // 5a: per-block partial dangling sums.
        pagerank_dangling_sum_kernel<<<grid_size, block_size, shared_mem_size, s>>>(
            pagerank_old,
            out_degree,
            dangling_partial,
            num_nodes
        );

        // 5b: single block sums all partials -> global total, then distributes.
        pagerank_dangling_distribute_kernel<<<1, block_size, 0, s>>>(
            pagerank_new,
            dangling_partial,
            grid_size,        // num_partial_blocks
            num_nodes,
            damping
        );

        // Free after the stream work completes.
        cudaStreamSynchronize(s);
        cudaFree(dangling_partial);
    }
}
