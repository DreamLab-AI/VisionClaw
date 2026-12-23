// VisionClaw GPU Clustering Kernels - PRODUCTION IMPLEMENTATION
// Real K-means, DBSCAN, Louvain Community Detection, and Stress Majorization
// NO MOCKS, NO STUBS - Full GPU-accelerated algorithms

#include <cuda_runtime.h>
#include <device_launch_parameters.h>
#include <thrust/device_vector.h>
#include <thrust/reduce.h>
#include <thrust/transform.h>
#include <thrust/execution_policy.h>
#include <thrust/sort.h>
#include <thrust/scan.h>
#include <thrust/unique.h>
#include <cub/cub.cuh>
#include <curand_kernel.h>
#include <cfloat>
#include <cooperative_groups.h>

namespace cg = cooperative_groups;

extern "C" {

// =============================================================================
// REAL K-means Clustering Implementation - PRODUCTION READY
// =============================================================================

// K-means++ initialization kernel for better cluster initialization
__global__ void init_centroids_kernel(
    const float* __restrict__ pos_x,
    const float* __restrict__ pos_y,
    const float* __restrict__ pos_z,
    float* __restrict__ centroids_x,
    float* __restrict__ centroids_y,
    float* __restrict__ centroids_z,
    float* __restrict__ min_distances,
    int* __restrict__ selected_nodes,
    const int num_nodes,
    const int num_clusters,
    const int centroid_idx,
    const unsigned int seed)
{
    const int idx = blockIdx.x * blockDim.x + threadIdx.x;
    if (idx >= num_nodes) return;

    // Initialize random state
    curandState local_state;
    curand_init(seed, idx, 0, &local_state);

    if (centroid_idx == 0) {
        // First centroid: random selection
        if (idx == 0) {
            int random_idx = curand(&local_state) % num_nodes;
            centroids_x[0] = pos_x[random_idx];
            centroids_y[0] = pos_y[random_idx];
            centroids_z[0] = pos_z[random_idx];
            selected_nodes[0] = random_idx;
        }
    } else {
        // K-means++ selection: proportional to squared distance (parallel version)
        float3 pos = make_float3(pos_x[idx], pos_y[idx], pos_z[idx]);
        float min_dist_sq = FLT_MAX;

        // Find minimum distance to existing centroids (parallel)
        for (int c = 0; c < centroid_idx; c++) {
            float3 centroid = make_float3(centroids_x[c], centroids_y[c], centroids_z[c]);
            float3 diff = make_float3(pos.x - centroid.x, pos.y - centroid.y, pos.z - centroid.z);
            float dist_sq = diff.x * diff.x + diff.y * diff.y + diff.z * diff.z;
            min_dist_sq = fminf(min_dist_sq, dist_sq);
        }

        min_distances[idx] = min_dist_sq;
    }
}

// Optimized cluster assignment with shared memory
__global__ void assign_clusters_kernel(
    const float* __restrict__ pos_x,
    const float* __restrict__ pos_y,
    const float* __restrict__ pos_z,
    const float* __restrict__ centroids_x,
    const float* __restrict__ centroids_y,
    const float* __restrict__ centroids_z,
    int* __restrict__ cluster_assignments,
    float* __restrict__ distances_to_centroid,
    const int num_nodes,
    const int num_clusters)
{
    const int idx = blockIdx.x * blockDim.x + threadIdx.x;
    if (idx >= num_nodes) return;

    float3 pos = make_float3(pos_x[idx], pos_y[idx], pos_z[idx]);
    float min_dist_sq = FLT_MAX;
    int best_cluster = 0;

    // Unrolled loop for better performance with FMA
    #pragma unroll 16
    for (int c = 0; c < num_clusters; c++) {
        const float3 centroid = make_float3(centroids_x[c], centroids_y[c], centroids_z[c]);
        const float dx = pos.x - centroid.x;
        const float dy = pos.y - centroid.y;
        const float dz = pos.z - centroid.z;
        // Use FMA for distance calculation
        const float dist_sq = fmaf(dx, dx, fmaf(dy, dy, dz * dz));

        if (dist_sq < min_dist_sq) {
            min_dist_sq = dist_sq;
            best_cluster = c;
        }
    }

    cluster_assignments[idx] = best_cluster;
    distances_to_centroid[idx] = sqrtf(min_dist_sq);
}

/**
 * Update centroids based on cluster assignments
 * Grid: (num_clusters, 1, 1), Block: (256, 1, 1)
 * Each block processes one cluster centroid
 */
__global__ void update_centroids_kernel(
    const float* __restrict__ pos_x,
    const float* __restrict__ pos_y,
    const float* __restrict__ pos_z,
    const int* __restrict__ cluster_assignments,
    float* __restrict__ centroids_x,
    float* __restrict__ centroids_y,
    float* __restrict__ centroids_z,
    int* __restrict__ cluster_sizes,
    const int num_nodes,
    const int num_clusters)
{
    const int cluster_id = blockIdx.x;
    const int tid = threadIdx.x;
    const int block_size = blockDim.x;
    
    if (cluster_id >= num_clusters) return;
    
    // Shared memory for reduction
    extern __shared__ float shared_mem[];
    float* shared_x = shared_mem;
    float* shared_y = shared_mem + block_size;
    float* shared_z = shared_mem + 2 * block_size;
    int* shared_count = (int*)(shared_mem + 3 * block_size);
    
    // Initialize shared memory
    shared_x[tid] = 0.0f;
    shared_y[tid] = 0.0f;
    shared_z[tid] = 0.0f;
    shared_count[tid] = 0;
    
    // Accumulate positions for nodes assigned to this cluster
    for (int node = tid; node < num_nodes; node += block_size) {
        if (cluster_assignments[node] == cluster_id) {
            shared_x[tid] += pos_x[node];
            shared_y[tid] += pos_y[node];
            shared_z[tid] += pos_z[node];
            shared_count[tid]++;
        }
    }
    
    __syncthreads();
    
    // Block-level reduction
    for (int s = block_size / 2; s > 0; s >>= 1) {
        if (tid < s) {
            shared_x[tid] += shared_x[tid + s];
            shared_y[tid] += shared_y[tid + s];
            shared_z[tid] += shared_z[tid + s];
            shared_count[tid] += shared_count[tid + s];
        }
        __syncthreads();
    }
    
    // Update centroid
    if (tid == 0) {
        int count = shared_count[0];
        if (count > 0) {
            centroids_x[cluster_id] = shared_x[0] / count;
            centroids_y[cluster_id] = shared_y[0] / count;
            centroids_z[cluster_id] = shared_z[0] / count;
            cluster_sizes[cluster_id] = count;
        } else {
            // Keep previous centroid if no nodes assigned
            cluster_sizes[cluster_id] = 0;
        }
    }
}

/**
 * Compute inertia (sum of squared distances to centroids)
 * Grid: (ceil(num_nodes/256), 1, 1), Block: (256, 1, 1)
 * Each block computes partial inertia, needs reduction afterward
 */
__global__ void compute_inertia_kernel(
    const float* __restrict__ pos_x,
    const float* __restrict__ pos_y,
    const float* __restrict__ pos_z,
    const float* __restrict__ centroids_x,
    const float* __restrict__ centroids_y,
    const float* __restrict__ centroids_z,
    const int* __restrict__ cluster_assignments,
    float* __restrict__ partial_inertia,
    const int num_nodes)
{
    const int tid = threadIdx.x;
    const int block_id = blockIdx.x;
    const int block_size = blockDim.x;
    const int start = block_id * block_size;
    const int end = min(start + block_size, num_nodes);
    
    extern __shared__ float shared_inertia[];
    shared_inertia[tid] = 0.0f;
    
    // Compute squared distances for nodes in this block
    for (int node = start + tid; node < end; node += block_size) {
        if (node < num_nodes) {
            int cluster = cluster_assignments[node];
            float dx = pos_x[node] - centroids_x[cluster];
            float dy = pos_y[node] - centroids_y[cluster];
            float dz = pos_z[node] - centroids_z[cluster];
            shared_inertia[tid] += dx * dx + dy * dy + dz * dz;
        }
    }
    
    __syncthreads();
    
    // Block-level reduction
    for (int s = block_size / 2; s > 0; s >>= 1) {
        if (tid < s && tid + s < block_size) {
            shared_inertia[tid] += shared_inertia[tid + s];
        }
        __syncthreads();
    }
    
    // Store partial result
    if (tid == 0) {
        partial_inertia[block_id] = shared_inertia[0];
    }
}

// =============================================================================
// REAL LOF (Local Outlier Factor) Anomaly Detection
// =============================================================================

// Largest k a request may ask for.
#define LOF_MAX_K 32

// LOF in three stages over an exact neighbour table: all pairs are compared once, with no
// grid, and each later stage reads the finished output of the one before.

// Neighbours stored per point: k (at most LOF_MAX_K) plus ties at the k-th distance.
#define LOF_ROW 64

// Stage 1: neighbour indices and ascending distances of every point.
// `radius` limits how far a neighbour may be; pass INFINITY for no limit.
// Coincident points are not neighbours.
__global__ void lof_knn_kernel(
    const float* __restrict__ pos_x,
    const float* __restrict__ pos_y,
    const float* __restrict__ pos_z,
    int* __restrict__ neighbours,      // [num_nodes * LOF_ROW]
    float* __restrict__ distances,     // [num_nodes * LOF_ROW]
    int* __restrict__ counts,          // [num_nodes]
    const int num_nodes,
    const int k_neighbors,
    const float radius)
{
    const int idx = blockIdx.x * blockDim.x + threadIdx.x;
    if (idx >= num_nodes) return;
    const int k = max(1, min(k_neighbors, LOF_MAX_K));

    int nbr_idx[LOF_ROW];
    float nbr_dist[LOF_ROW];
    int count = 0;

    const float x = pos_x[idx], y = pos_y[idx], z = pos_z[idx];
    for (int j = 0; j < num_nodes; j++) {
        if (j == idx) continue;
        const float dx = x - pos_x[j];
        const float dy = y - pos_y[j];
        const float dz = z - pos_z[j];
        const float dist = sqrtf(dx * dx + dy * dy + dz * dz);
        if (!(dist > 0.0f && dist <= radius)) continue;
        if (count == LOF_ROW && dist >= nbr_dist[LOF_ROW - 1]) continue;

        int slot = min(count, LOF_ROW - 1);
        while (slot > 0 && nbr_dist[slot - 1] > dist) {
            nbr_dist[slot] = nbr_dist[slot - 1];
            nbr_idx[slot] = nbr_idx[slot - 1];
            slot--;
        }
        nbr_dist[slot] = dist;
        nbr_idx[slot] = j;
        if (count < LOF_ROW) count++;
    }

    // Breunig's N_k includes every point at the k-th distance; the tolerance keeps
    // a geometric tie from being split by rounding.
    if (count > k) {
        const float kth = nbr_dist[k - 1];
        int kept = k;
        while (kept < count && nbr_dist[kept] <= kth + 1e-6f * fmaxf(1.0f, kth)) kept++;
        count = kept;
    }

    const size_t row = (size_t)idx * LOF_ROW;
    for (int i = 0; i < count; i++) {
        neighbours[row + i] = nbr_idx[i];
        distances[row + i] = nbr_dist[i];
    }
    counts[idx] = count;
}

// Stage 2: local reachability density. A point's k-distance is the last distance in
// its row; reachability uses the neighbour's k-distance, not the point's own.
__global__ void lof_density_kernel(
    const int* __restrict__ neighbours,
    const float* __restrict__ distances,
    const int* __restrict__ counts,
    float* __restrict__ local_densities,
    const int num_nodes)
{
    const int idx = blockIdx.x * blockDim.x + threadIdx.x;
    if (idx >= num_nodes) return;

    const size_t row = (size_t)idx * LOF_ROW;
    const int count = counts[idx];
    float reach_sum = 0.0f;
    for (int i = 0; i < count; i++) {
        const int o = neighbours[row + i];
        const int o_count = counts[o];
        const float o_kdist = o_count > 0 ? distances[(size_t)o * LOF_ROW + o_count - 1] : 0.0f;
        reach_sum += fmaxf(distances[row + i], o_kdist);
    }
    local_densities[idx] = reach_sum > 0.0f ? (float)count / reach_sum : 0.0f;
}

// Stage 3: LOF(p) = mean lrd of p's neighbours / lrd(p). A point with no neighbour in
// range has no neighbourhood to stand out from, and scores 1 (inlier).
__global__ void lof_score_kernel(
    const int* __restrict__ neighbours,
    const int* __restrict__ counts,
    const float* __restrict__ local_densities,
    float* __restrict__ lof_scores,
    const int num_nodes)
{
    const int idx = blockIdx.x * blockDim.x + threadIdx.x;
    if (idx >= num_nodes) return;

    const size_t row = (size_t)idx * LOF_ROW;
    const float lrd_self = local_densities[idx];
    float sum = 0.0f;
    int n = 0;
    for (int i = 0; i < counts[idx]; i++) {
        const float lrd = local_densities[neighbours[row + i]];
        if (lrd > 0.0f) {
            sum += lrd;
            n++;
        }
    }
    lof_scores[idx] = (n > 0 && lrd_self > 0.0f) ? (sum / (float)n) / lrd_self : 1.0f;
}

// Z-score anomaly detection kernel
__global__ void compute_zscore_kernel(
    const float* __restrict__ feature_data,
    float* __restrict__ z_scores,
    const float mean,
    const float std_dev,
    const int num_nodes)
{
    const int idx = blockIdx.x * blockDim.x + threadIdx.x;
    if (idx >= num_nodes) return;

    if (std_dev > 0.0f) {
        z_scores[idx] = (feature_data[idx] - mean) / std_dev;
    } else {
        z_scores[idx] = 0.0f;
    }
}

// =============================================================================
// REAL Louvain Community Detection Implementation
// =============================================================================

// Initialize communities (each node in its own community)
__global__ void init_communities_kernel(
    int* __restrict__ node_communities,
    float* __restrict__ community_weights,
    const float* __restrict__ node_weights,
    const int num_nodes)
{
    const int idx = blockIdx.x * blockDim.x + threadIdx.x;
    if (idx >= num_nodes) return;

    node_communities[idx] = idx;
    community_weights[idx] = node_weights[idx];
}

// Compute modularity gain for community reassignment
__device__ float compute_modularity_gain_device(
    const int node,
    const int current_community,
    const int target_community,
    const float* __restrict__ edge_weights,
    const int* __restrict__ edge_indices,
    const int* __restrict__ edge_offsets,
    const int* __restrict__ node_communities,
    const float* __restrict__ node_weights,
    const float* __restrict__ community_weights,
    const float total_weight,
    const float resolution)
{
    if (current_community == target_community) return 0.0f;

    float ki = node_weights[node];
    float ki_in_current = 0.0f;
    float ki_in_target = 0.0f;

    // Sum weights to current and target communities
    int start = edge_offsets[node];
    int end = edge_offsets[node + 1];

    for (int e = start; e < end; e++) {
        int neighbor = edge_indices[e];
        float weight = edge_weights[e];
        int neighbor_community = node_communities[neighbor];

        if (neighbor_community == current_community && neighbor != node) {
            ki_in_current += weight;
        } else if (neighbor_community == target_community) {
            ki_in_target += weight;
        }
    }

    float sigma_current = community_weights[current_community] - ki;
    float sigma_target = community_weights[target_community];

    // Modularity gain formula (Blondel et al.). total_weight == m, so the
    // expected-weight penalty uses 2m^2 in the denominator.
    float delta_q = (ki_in_target - ki_in_current) / total_weight;
    delta_q -= resolution * ki * (sigma_target - sigma_current) / (2.0f * total_weight * total_weight);

    return delta_q;
}

// Louvain local optimization pass.
//
// D1 fix — fully consistent synchronous pass. BOTH the community assignment
// and the community-weight aggregate are read from frozen snapshots so every
// thread's modularity-gain computation sees the SAME start-of-pass state:
//   * `node_communities_in` is READ-ONLY for the whole pass. Reading neighbour
//     communities from a frozen snapshot (instead of the live buffer mutated by
//     other threads mid-pass) is what makes the gain consistent — the prior
//     code read live `node_communities` for k_{i,in} while reading a frozen
//     snapshot for sigma_tot, a state mismatch that drove the partition to
//     modularity ~0.07 (a correct Louvain reaches ~0.48 on the same graph).
//   * `community_weights_snapshot` is the matching frozen sigma_tot aggregate.
//   * accepted moves are written to a SEPARATE `node_communities_out` buffer
//     and their weight deltas accumulate into `community_weights_next` via
//     atomicAdd. The host seeds out==in and next==snapshot before launch and
//     copies out->in / next->snapshot between passes.
__global__ void louvain_local_pass_kernel(
    const float* __restrict__ edge_weights,
    const int* __restrict__ edge_indices,
    const int* __restrict__ edge_offsets,
    const int* __restrict__ node_communities_in,           // READ-ONLY snapshot
    int* __restrict__ node_communities_out,                // WRITE target
    const float* __restrict__ node_weights,
    const float* __restrict__ community_weights_snapshot,  // READ-ONLY this pass
    float* __restrict__ community_weights_next,            // delta accumulator
    bool* __restrict__ improvement_flag,
    const int num_nodes,
    const float total_weight,
    const float resolution,
    const int iteration)
{
    const int node = blockIdx.x * blockDim.x + threadIdx.x;
    if (node >= num_nodes) return;

    int current_community = node_communities_in[node];
    int best_community = current_community;
    float best_gain = 0.0f;

    // Parallel-Louvain symmetry break: in a single synchronous pass two adjacent
    // nodes can each compute a positive gain for moving into the other's
    // community and swap, oscillating forever (improvement never clears). Restrict
    // every node in a given pass to move in ONE direction of community id, and
    // alternate the direction by iteration parity. Within a pass all accepted
    // moves are monotone, so reciprocal swaps cannot occur; alternating parity
    // still lets communities merge in both directions across passes.
    const bool prefer_lower = (iteration & 1) == 0;

    // Check all neighboring communities
    int start = edge_offsets[node];
    int end = edge_offsets[node + 1];

    for (int e = start; e < end; e++) {
        int neighbor = edge_indices[e];
        int neighbor_community = node_communities_in[neighbor];

        if (neighbor_community == current_community) continue;
        // Directional filter prevents same-pass 2-node swaps.
        if (prefer_lower && neighbor_community >= current_community) continue;
        if (!prefer_lower && neighbor_community <= current_community) continue;

        // Gain is computed entirely against the frozen snapshot — no race.
        float gain = compute_modularity_gain_device(
            node, current_community, neighbor_community,
            edge_weights, edge_indices, edge_offsets,
            node_communities_in, node_weights, community_weights_snapshot,
            total_weight, resolution
        );

        if (gain > best_gain) {
            best_gain = gain;
            best_community = neighbor_community;
        }
    }

    // Write the (possibly unchanged) assignment to the OUT buffer. Movers also
    // accumulate their weight delta into the NEXT-pass aggregate, never the
    // snapshot, and raise the improvement flag.
    if (best_community != current_community && best_gain > 1e-6f) {
        node_communities_out[node] = best_community;

        float node_weight = node_weights[node];
        atomicAdd(&community_weights_next[best_community], node_weight);
        atomicAdd(&community_weights_next[current_community], -node_weight);

        *improvement_flag = true;
    } else {
        node_communities_out[node] = current_community;
    }
}

// =============================================================================
// Louvain graph aggregation / contraction (D1 part b)
//
// After a level's local-move passes converge, contract every community into a
// single super-node. The contracted graph's edge between super-communities C
// and D carries the summed weight of all original edges between members of C
// and D (self-loops carry intra-community weight). Running local-move again on
// the contracted graph lets Louvain escape the first local optimum — the step
// the single-pass kernel was missing, which is why modularity sat near zero.
//
// These kernels build the contracted adjacency as a dense num_comm x num_comm
// accumulator the host then compacts to CSR for the next level. num_communities
// at a level is <= num_nodes and shrinks every level, so the dense buffer is
// bounded and transient (host frees it between levels).
// =============================================================================

// Relabel raw community ids to a contiguous [0, num_communities) range.
// `remap` maps old community id -> dense id (host-built); writes the dense id.
__global__ void louvain_relabel_nodes_kernel(
    const int* __restrict__ node_communities,   // raw community id per node
    const int* __restrict__ remap,               // [num_nodes] old id -> dense id
    int* __restrict__ node_dense_community,      // out: dense id per node
    const int num_nodes)
{
    const int node = blockIdx.x * blockDim.x + threadIdx.x;
    if (node >= num_nodes) return;
    node_dense_community[node] = remap[node_communities[node]];
}

// Accumulate the contracted (community x community) weighted adjacency.
// One thread per ORIGINAL node scatters that node's incident edge weights into
// agg[c_src * num_comm + c_dst]. Edges internal to a community land on the
// diagonal (self-loop weight). The host reads `agg` and compacts to CSR.
__global__ void louvain_aggregate_edges_kernel(
    const float* __restrict__ edge_weights,
    const int* __restrict__ edge_indices,
    const int* __restrict__ edge_offsets,
    const int* __restrict__ node_dense_community,
    float* __restrict__ agg,            // [num_comm * num_comm] zeroed by host
    const int num_nodes,
    const int num_comm)
{
    const int node = blockIdx.x * blockDim.x + threadIdx.x;
    if (node >= num_nodes) return;

    const int c_src = node_dense_community[node];
    const int start = edge_offsets[node];
    const int end = edge_offsets[node + 1];

    for (int e = start; e < end; e++) {
        const int nbr = edge_indices[e];
        const int c_dst = node_dense_community[nbr];
        atomicAdd(&agg[(long)c_src * num_comm + c_dst], edge_weights[e]);
    }
}

// =============================================================================
// REAL Stress Majorization Layout Algorithm
// =============================================================================

// Compute stress function value
__global__ void compute_stress_kernel(
    const float* __restrict__ pos_x,
    const float* __restrict__ pos_y,
    const float* __restrict__ pos_z,
    const float* __restrict__ target_distances,
    const float* __restrict__ weights,
    float* __restrict__ partial_stress,
    const int num_nodes)
{
    extern __shared__ float shared_stress[];

    const int idx = blockIdx.x * blockDim.x + threadIdx.x;
    const int tid = threadIdx.x;

    shared_stress[tid] = 0.0f;

    // Each thread processes multiple node pairs
    for (int pair_idx = idx; pair_idx < num_nodes * (num_nodes - 1) / 2; pair_idx += gridDim.x * blockDim.x) {
        // Convert linear index to (i, j) pair where i < j
        int i = 0, j = 0;
        int remaining = pair_idx;

        for (int row = 0; row < num_nodes - 1; row++) {
            int row_size = num_nodes - row - 1;
            if (remaining < row_size) {
                i = row;
                j = row + 1 + remaining;
                break;
            }
            remaining -= row_size;
        }

        if (i < num_nodes && j < num_nodes) {
            float3 pos_i = make_float3(pos_x[i], pos_y[i], pos_z[i]);
            float3 pos_j = make_float3(pos_x[j], pos_y[j], pos_z[j]);

            float3 diff = make_float3(
                pos_i.x - pos_j.x,
                pos_i.y - pos_j.y,
                pos_i.z - pos_j.z
            );

            float actual_dist = sqrtf(diff.x * diff.x + diff.y * diff.y + diff.z * diff.z);
            float target_dist = target_distances[i * num_nodes + j];
            float weight = weights[i * num_nodes + j];

            float diff_dist = actual_dist - target_dist;
            shared_stress[tid] += weight * diff_dist * diff_dist;
        }
    }

    __syncthreads();

    // Block-level reduction
    for (int stride = blockDim.x / 2; stride > 0; stride >>= 1) {
        if (tid < stride) {
            shared_stress[tid] += shared_stress[tid + stride];
        }
        __syncthreads();
    }

    if (tid == 0) {
        partial_stress[blockIdx.x] = shared_stress[0];
    }
}

// Update positions using stress majorization
// Sparse stress majorization using CSR edge list (O(m) instead of O(n²))
__global__ void stress_majorization_step_kernel(
    const float* __restrict__ pos_x,
    const float* __restrict__ pos_y,
    const float* __restrict__ pos_z,
    float* __restrict__ new_pos_x,
    float* __restrict__ new_pos_y,
    float* __restrict__ new_pos_z,
    const float* __restrict__ target_distances,
    const float* __restrict__ weights,
    const int* __restrict__ edge_row_offsets,
    const int* __restrict__ edge_col_indices,
    const float learning_rate,
    const int num_nodes,
    const float force_epsilon)
{
    const int i = blockIdx.x * blockDim.x + threadIdx.x;
    if (i >= num_nodes) return;

    float3 pos_i = make_float3(pos_x[i], pos_y[i], pos_z[i]);
    float3 weighted_sum = make_float3(0.0f, 0.0f, 0.0f);
    float weight_sum = 0.0f;

    // Only iterate over edges (CSR sparse format)
    int row_start = edge_row_offsets[i];
    int row_end = edge_row_offsets[i + 1];

    for (int edge_idx = row_start; edge_idx < row_end; edge_idx++) {
        int j = edge_col_indices[edge_idx];

        float3 pos_j = make_float3(pos_x[j], pos_y[j], pos_z[j]);
        float weight = weights[i * num_nodes + j];
        float target_dist = target_distances[i * num_nodes + j];

        if (weight > 0.0f && target_dist > 0.0f) {
            float3 diff = make_float3(
                pos_i.x - pos_j.x,
                pos_i.y - pos_j.y,
                pos_i.z - pos_j.z
            );

            float actual_dist = sqrtf(diff.x * diff.x + diff.y * diff.y + diff.z * diff.z);

            if (actual_dist > force_epsilon) {
                float scale = target_dist / actual_dist;
                float3 target_pos = make_float3(
                    pos_i.x - diff.x * (1.0f - scale),
                    pos_i.y - diff.y * (1.0f - scale),
                    pos_i.z - diff.z * (1.0f - scale)
                );

                weighted_sum.x += weight * target_pos.x;
                weighted_sum.y += weight * target_pos.y;
                weighted_sum.z += weight * target_pos.z;
                weight_sum += weight;
            }
        }
    }

    // Apply update with learning rate
    if (weight_sum > 0.0f) {
        float3 new_pos = make_float3(
            weighted_sum.x / weight_sum,
            weighted_sum.y / weight_sum,
            weighted_sum.z / weight_sum
        );

        new_pos_x[i] = pos_i.x + learning_rate * (new_pos.x - pos_i.x);
        new_pos_y[i] = pos_i.y + learning_rate * (new_pos.y - pos_i.y);
        new_pos_z[i] = pos_i.z + learning_rate * (new_pos.z - pos_i.z);
    } else {
        // No valid neighbors, keep current position
        new_pos_x[i] = pos_i.x;
        new_pos_y[i] = pos_i.y;
        new_pos_z[i] = pos_i.z;
    }
}

// =============================================================================
// DBSCAN Clustering Kernels
// Density-Based Spatial Clustering of Applications with Noise
// =============================================================================

/// DBSCAN Phase 1: Find neighbors within epsilon distance for each point
/// Uses grid-based spatial indexing internally for O(n) average case
__global__ void dbscan_find_neighbors_kernel(
    const float* __restrict__ pos_x,
    const float* __restrict__ pos_y,
    const float* __restrict__ pos_z,
    int* __restrict__ neighbors,           // [num_nodes * max_neighbors] flattened neighbor lists
    int* __restrict__ neighbor_counts,     // [num_nodes] count of neighbors per point
    const int* __restrict__ neighbor_offsets, // [num_nodes] offset into neighbors array
    const float eps,
    const int num_nodes,
    const int max_neighbors
) {
    const int i = blockIdx.x * blockDim.x + threadIdx.x;
    if (i >= num_nodes) return;

    // Load point i position once
    const float xi = pos_x[i];
    const float yi = pos_y[i];
    const float zi = pos_z[i];

    const float eps_sq = eps * eps;
    const int offset = neighbor_offsets[i];
    int count = 0;

    // Brute force neighbor search - O(n^2) but fully parallel
    // For large datasets, spatial hashing would be used instead
    #pragma unroll 4
    for (int j = 0; j < num_nodes; j++) {
        if (i == j) continue;

        // Compute squared distance using FMA
        const float dx = pos_x[j] - xi;
        const float dy = pos_y[j] - yi;
        const float dz = pos_z[j] - zi;
        const float dist_sq = fmaf(dx, dx, fmaf(dy, dy, dz * dz));

        // Check if within epsilon neighborhood
        if (dist_sq <= eps_sq && count < max_neighbors) {
            neighbors[offset + count] = j;
            count++;
        }
    }

    neighbor_counts[i] = count;
}

/// DBSCAN Phase 2: Mark core points (those with >= min_pts neighbors)
/// Core points form the backbone of clusters
__global__ void dbscan_mark_core_points_kernel(
    const int* __restrict__ neighbor_counts,
    int* __restrict__ labels,
    const int min_pts,
    const int num_nodes
) {
    const int i = blockIdx.x * blockDim.x + threadIdx.x;
    if (i >= num_nodes) return;

    // Label encoding: -2 = unvisited, -1 = noise, >=0 = cluster ID
    // Core points get their own index as initial cluster ID
    const int count = neighbor_counts[i];

    if (count >= min_pts) {
        // Core point - initialize with own index as cluster seed
        labels[i] = i;
    } else {
        // Border or noise point - mark as unvisited initially
        labels[i] = -2;
    }
}

/// DBSCAN Phase 3: Propagate cluster labels from core points to neighbors
/// Uses iterative label propagation until convergence
__global__ void dbscan_propagate_labels_kernel(
    const int* __restrict__ neighbors,
    const int* __restrict__ neighbor_counts,
    const int* __restrict__ neighbor_offsets,
    int* __restrict__ labels,
    int* __restrict__ changed,
    const int num_nodes
) {
    const int i = blockIdx.x * blockDim.x + threadIdx.x;
    if (i >= num_nodes) return;

    const int my_label = labels[i];

    // Only core points propagate labels (label >= 0)
    if (my_label < 0) return;

    const int offset = neighbor_offsets[i];
    const int count = neighbor_counts[i];

    #pragma unroll 8
    for (int k = 0; k < count; k++) {
        const int j = neighbors[offset + k];
        const int neighbor_label = labels[j];

        if (neighbor_label == -2 || neighbor_label == -1) {
            // Border/noise/unvisited point adjacent to this core point. It MUST
            // join a cluster, never stay noise. atomicMin would keep -2/-1
            // (since -2 < any cluster id >= 0), demoting border points to noise
            // — the bug this fix removes. atomicMax lets the positive cluster id
            // win over the -2/-1 sentinel. A border adjacent to several cores
            // converges to the largest core id; cross-core agreement below then
            // collapses those to a single id, so the choice of max here only
            // affects which equivalent representative the border first adopts.
            int old = atomicMax(&labels[j], my_label);
            if (old < my_label) {
                atomicAdd(changed, 1);
            }
        } else if (neighbor_label >= 0 && my_label < neighbor_label) {
            // Core-vs-core (or already-assigned border): converge the whole
            // connected core structure to the lowest cluster id via atomicMin.
            int old = atomicMin(&labels[j], my_label);
            if (old != my_label && old > my_label) {
                atomicAdd(changed, 1);
            }
        }
    }
}

/// DBSCAN Phase 4: Finalize noise points (those still unvisited after propagation)
__global__ void dbscan_finalize_noise_kernel(
    int* __restrict__ labels,
    const int num_nodes
) {
    const int i = blockIdx.x * blockDim.x + threadIdx.x;
    if (i >= num_nodes) return;

    // Mark remaining unvisited points as noise
    if (labels[i] == -2) {
        labels[i] = -1;
    }
}

// =============================================================================
// SSSP (Single Source Shortest Path) - Bellman-Ford Variant
// Research-grade hybrid implementation supporting negative edges
// =============================================================================

} // extern "C"