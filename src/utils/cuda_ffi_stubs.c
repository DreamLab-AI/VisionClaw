// No-op stubs for CUDA FFI symbols when nvcc cannot compile object files
// (e.g. host GCC too new). GPU functions will use PTX JIT at runtime instead.
// These stubs satisfy the linker but return error codes / do nothing.

#include <stdint.h>
#include <stdbool.h>

// --- visionclaw_unified.cu (thrust_wrapper) ---
void thrust_sort_key_value(const void *k_in, void *k_out, const void *v_in, void *v_out,
                           int n, int key_size, int val_size, void *stream) {}
void thrust_exclusive_scan(const void *in, void *out, int n, void *stream) {}

// --- pagerank.cu ---
void pagerank_init(float *pr, int n, void *stream) {}
void pagerank_iterate(const int *row_off, const int *col_idx, const float *vals,
                      const float *pr_in, float *pr_out, int n, float damping, void *stream) {}
void pagerank_iterate_optimized(const int *row_off, const int *col_idx, const float *vals,
                                const float *pr_in, float *pr_out, int n, float damping, void *stream) {}
void pagerank_check_convergence(const float *pr_old, const float *pr_new, float *diff, int n, void *stream) {}
void pagerank_handle_dangling_global(float *pagerank_new, const float *pagerank_old, const int *out_degree, int num_nodes, float damping, void *stream) {}

// --- gpu_connected_components.cu ---
void compute_connected_components_gpu(const int *row_off, const int *col_idx, int *labels, int *num_comp, int n, void *stream) {}
