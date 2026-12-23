//! Edge-case integration tests for the binary protocol public API.
//!
//! Wire format is Protocol V3 (`0x03` version byte + N x 52-byte node records).
//! The decoder reads id/pos/vel from the first 28 bytes of each record and
//! ignores the 24-byte analytics tail (sssp/cluster/anomaly/community/centrality).

use visionclaw_xr_gdext::binary_protocol::{
    decode_position_frame, FreshnessGate, NODE_RECORD_BYTES, PROTOCOL_V3, PROTOCOL_V5,
};

/// Helper: build a valid V3 frame from a slice of (node_id, position, velocity).
/// Each record is padded to the full 52-byte layout with a zeroed analytics tail.
fn build_frame(records: &[(u32, [f32; 3], [f32; 3])]) -> Vec<u8> {
    let mut out = vec![PROTOCOL_V3];
    for (id, pos, vel) in records {
        out.extend_from_slice(&id.to_le_bytes());
        for v in pos {
            out.extend_from_slice(&v.to_le_bytes());
        }
        for v in vel {
            out.extend_from_slice(&v.to_le_bytes());
        }
        // Analytics tail (24 bytes): sssp_dist, sssp_parent, cluster_id,
        // anomaly, community, centrality — ignored by the decoder.
        out.extend_from_slice(&f32::INFINITY.to_le_bytes());
        out.extend_from_slice(&(-1i32).to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&0f32.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&0f32.to_le_bytes());
    }
    out
}

#[test]
fn empty_candidates_returns_none() {
    // A version-only frame decodes to an empty vec, which means any downstream
    // "find first matching node" logic gets nothing.
    let frame = vec![PROTOCOL_V3];
    let decoded = decode_position_frame(&frame).unwrap();
    assert!(decoded.is_empty());
    assert_eq!(decoded.first(), None);
}

#[test]
fn large_frame_100_nodes() {
    let records: Vec<(u32, [f32; 3], [f32; 3])> = (0u32..100)
        .map(|i| {
            let f = i as f32;
            (i, [f, f * 2.0, f * 3.0], [f * 0.01, f * 0.02, f * 0.03])
        })
        .collect();
    let frame = build_frame(&records);

    // Verify frame size: 1-byte version header + 100 * 52-byte records.
    assert_eq!(frame.len(), 1 + 100 * NODE_RECORD_BYTES);

    let decoded = decode_position_frame(&frame).unwrap();
    assert_eq!(decoded.len(), 100);

    for (i, update) in decoded.iter().enumerate() {
        let f = i as f32;
        assert_eq!(update.node_id, i as u32);
        assert_eq!(update.position, [f, f * 2.0, f * 3.0]);
        assert_eq!(update.velocity, [f * 0.01, f * 0.02, f * 0.03]);
    }
}

#[test]
fn header_only_zero_nodes() {
    let frame = vec![PROTOCOL_V3];
    let decoded = decode_position_frame(&frame).unwrap();
    assert_eq!(decoded, vec![]);
}

#[test]
fn a_current_100_node_frame_is_admitted_whole_and_acknowledged() {
    let records: Vec<(u32, [f32; 3], [f32; 3])> =
        (0u32..100).map(|i| (i, [i as f32; 3], [0.0; 3])).collect();
    let mut frame = vec![PROTOCOL_V5];
    frame.extend_from_slice(&7u64.to_le_bytes());
    frame.extend_from_slice(&build_frame(&records)[1..]);

    let mut gate = FreshnessGate::default();
    let (_, updates, ack) = gate.admit_and_ack(&frame, 0).unwrap();
    let updates = updates.expect("a first frame is applied");
    assert_eq!(updates.len(), 100);
    assert_eq!(updates[99].node_id, 99);
    assert!(ack.is_some());

    // The same frame again is refused, and not acknowledged a second time.
    let (_, updates, ack) = gate.admit_and_ack(&frame, 0).unwrap();
    assert!(updates.is_none() && ack.is_none());
}

#[test]
fn a_frame_of_an_unknown_version_is_an_error() {
    let mut gate = FreshnessGate::default();
    assert!(gate.admit_and_ack(&[0x99, 0, 0, 0], 0).is_err());
}
