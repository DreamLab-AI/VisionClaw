// GPU kernel for connected components using label propagation
// Compiled by build.rs as an object file and linked into libthrust_wrapper.a.
// FFI declarations in src/utils/unified_gpu_compute/types.rs.
//
// This kernel implements parallel label propagation to find connected components.
// Each node starts with its own label, then iteratively adopts the minimum label
// of its neighbors until convergence.

#include <cuda_runtime.h>

extern "C" {

/// Label propagation kernel for connected components
/// Each thread processes one node and updates its label to the minimum of its neighbors
__global__ void label_propagation_kernel(
    const int* __restrict__ edge_row_offsets,   // CSR row offsets [num_nodes + 1]
    const int* __restrict__ edge_col_indices,   // CSR column indices [num_edges]
    int* __restrict__ labels,                   // Node labels [num_nodes]
    int* __restrict__ changed,                  // Flag: did any label change?
    const int num_nodes
) {
    int node = blockIdx.x * blockDim.x + threadIdx.x;

    if (node >= num_nodes) return;

    int current_label = labels[node];
    int min_label = current_label;

    // Find minimum label among neighbors
    int row_start = edge_row_offsets[node];
    int row_end = edge_row_offsets[node + 1];

    // Unroll neighbor iteration for better performance
    #pragma unroll 8
    for (int edge_idx = row_start; edge_idx < row_end; edge_idx++) {
        const int neighbor = edge_col_indices[edge_idx];
        const int neighbor_label = labels[neighbor];

        // Use min() intrinsic for branchless comparison
        min_label = min(min_label, neighbor_label);
    }

    // Update label if a smaller one was found
    if (min_label < current_label) {
        labels[node] = min_label;
        atomicAdd(changed, 1);  // Signal that a change occurred
    }
}

/// Initialize labels kernel - each node gets its own ID as initial label
__global__ void initialize_labels_kernel(
    int* __restrict__ labels,
    const int num_nodes
) {
    int node = blockIdx.x * blockDim.x + threadIdx.x;

    if (node < num_nodes) {
        labels[node] = node;
    }
}

/// Count components kernel - compact unique labels
__global__ void count_components_kernel(
    const int* __restrict__ labels,
    int* __restrict__ component_map,    // Maps old label -> component ID
    int* __restrict__ component_count,  // Output: total components
    const int num_nodes
) {
    // This is a simplified version - in production, use parallel reduction
    // or thrust::unique for better performance

    int node = blockIdx.x * blockDim.x + threadIdx.x;

    if (node < num_nodes) {
        int label = labels[node];

        // Mark this label as seen using atomic operation
        int old_val = atomicCAS(&component_map[label], -1, 0);

        if (old_val == -1) {
            // First time seeing this label - it's a new component
            int comp_id = atomicAdd(component_count, 1);
            component_map[label] = comp_id;
        }
    }
}

/// Host-callable wrapper for connected components computation.
/// `num_components` is on the host. It receives the count, or a failed call's cudaError_t as a
/// negative number. `sweeps`, on the host too, receives the propagation sweeps taken, or -1 if the
/// labels were still changing after `max_iterations` of them: the count is then of no use.
void compute_connected_components_gpu(
    const int* edge_row_offsets,
    const int* edge_col_indices,
    int* labels,
    int* num_components,
    const int num_nodes,
    const int max_iterations,
    int* sweeps,
    void* stream
) {
    cudaStream_t cuda_stream = (cudaStream_t)stream;

    int block_size = 256;
    int grid_size = (num_nodes + block_size - 1) / block_size;

    // The first error stands. A launch returns none itself, so ask after each one, and forget
    // first what an earlier caller on this thread left unread.
    cudaGetLastError();
    cudaError_t err = cudaSuccess;
    auto ok = [&err](cudaError_t result) {
        if (err == cudaSuccess) err = result;
        return err == cudaSuccess;
    };

    int* d_changed = nullptr;
    int* d_component_map = nullptr;
    int* d_component_count = nullptr;
    int h_changed = 1;
    int h_count = 0;
    int taken = 0;

    if (ok(cudaMalloc(&d_changed, sizeof(int))) &&
        ok(cudaMalloc(&d_component_map, num_nodes * sizeof(int))) &&
        ok(cudaMalloc(&d_component_count, sizeof(int)))) {
        initialize_labels_kernel<<<grid_size, block_size, 0, cuda_stream>>>(
            labels,
            num_nodes
        );
        ok(cudaGetLastError());

        // Iteratively propagate labels until convergence
        for (; err == cudaSuccess && h_changed > 0 && taken < max_iterations; taken++) {
            ok(cudaMemsetAsync(d_changed, 0, sizeof(int), cuda_stream));
            label_propagation_kernel<<<grid_size, block_size, 0, cuda_stream>>>(
                edge_row_offsets,
                edge_col_indices,
                labels,
                d_changed,
                num_nodes
            );
            ok(cudaGetLastError());
            ok(cudaMemcpyAsync(&h_changed, d_changed, sizeof(int),
                               cudaMemcpyDeviceToHost, cuda_stream));
            ok(cudaStreamSynchronize(cuda_stream));
        }
    }

    if (err == cudaSuccess) {
        // Count unique components: no label is mapped yet
        ok(cudaMemsetAsync(d_component_map, -1, num_nodes * sizeof(int), cuda_stream));
        ok(cudaMemsetAsync(d_component_count, 0, sizeof(int), cuda_stream));
        count_components_kernel<<<grid_size, block_size, 0, cuda_stream>>>(
            labels,
            d_component_map,
            d_component_count,
            num_nodes
        );
        ok(cudaGetLastError());
        ok(cudaMemcpyAsync(&h_count, d_component_count, sizeof(int),
                           cudaMemcpyDeviceToHost, cuda_stream));
    }

    // Also after an error: nothing may still write to the buffers or to this stack.
    ok(cudaStreamSynchronize(cuda_stream));
    ok(cudaFree(d_changed));
    ok(cudaFree(d_component_map));
    ok(cudaFree(d_component_count));

    *num_components = err == cudaSuccess ? h_count : -(int)err;
    *sweeps = h_changed > 0 ? -1 : taken;
}

} // extern "C"
