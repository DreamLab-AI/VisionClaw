// The one host function linked from CUDA sources for the simulation step: the spatial
// grid's key sort, which needs Thrust. Kernels in visionclaw_unified.cu are launched
// from PTX, so that file is not compiled into the library as well.

#include <cuda_runtime.h>
#include <thrust/device_ptr.h>
#include <thrust/execution_policy.h>
#include <thrust/sequence.h>
#include <thrust/sort.h>

extern "C" {

// Wrapper for thrust sort_by_key operation
void thrust_sort_key_value(
    void* d_keys_in,
    void* d_keys_out,
    void* d_values_in, 
    void* d_values_out,
    int num_items,
    cudaStream_t stream
) {
    // Keys are copied; the VALUES are always the identity 0..n-1, whatever
    // d_values_in holds. The grid sort wants "which node owns each sorted slot", and
    // cell_keys is indexed by node id, so the value paired with key i must be i.
    // Copying the previous frame's permutation here (as this once did) made the output
    // P_prev[argsort(keys)] instead of argsort(keys): wrong from the second frame on.
    (void)d_values_in;
    cudaMemcpyAsync(d_keys_out, d_keys_in, 
                    num_items * sizeof(int), 
                    cudaMemcpyDeviceToDevice, stream);
    
    // Sort in-place on output buffers
    thrust::device_ptr<int> keys(static_cast<int*>(d_keys_out));
    thrust::device_ptr<int> vals(static_cast<int*>(d_values_out));
    thrust::sequence(thrust::cuda::par.on(stream), vals, vals + num_items);
    // stable: equal keys keep ascending node-id order, so in-cell traversal order (and the
    // floating-point accumulation order built on it) is a guarantee, not an implementation detail.
    thrust::stable_sort_by_key(thrust::cuda::par.on(stream),
                       keys, keys + num_items, vals);
}

} // extern "C"
