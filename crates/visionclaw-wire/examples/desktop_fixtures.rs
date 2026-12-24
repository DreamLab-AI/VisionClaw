//! Writes the frames the desktop client's wire test reads
//! (`client/src/types/__tests__/wireFixtures.test.ts`), so the TypeScript decoder is held to the
//! bytes this crate builds and not to a copy of the layout.
//!
//! ```text
//! cargo run -p visionclaw-wire --example desktop_fixtures
//! ```
//!
//! `tests/desktop_fixtures.rs` fails while a committed file differs from what this would write.

use std::path::PathBuf;

use visionclaw_wire::{
    agent_action_frame, broadcast_ack_frame, v3_frame, v5_frame, ActionEvent, NodeRecord,
};

/// Where the committed files are.
pub fn directory() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../client/src/types/__tests__/fixtures")
}

/// File name and contents of each frame. No two fields of a record hold the same value, so a
/// reader that takes one from the wrong offset cannot pass.
pub fn frames() -> Vec<(&'static str, Vec<u8>)> {
    let records = [
        NodeRecord {
            wire_id: 42,
            position: [1.5, -2.25, 3.75],
            velocity: [0.5, -0.25, 0.125],
            sssp_distance: 12.5,
            sssp_parent: 7,
            cluster_id: 3,
            anomaly: 0.75,
            community_id: 9,
            centrality: 0.0625,
        },
        // An agent (class flag in bit 31) with nothing analysed yet.
        NodeRecord::plain(0x8000_002A, [-10.0, 20.0, -30.0]),
    ];
    let actions = [
        ActionEvent {
            source_agent_id: 0x8200_0001,
            target_node_id: 42,
            action_type: 4,
            timestamp: 123_456,
            duration_ms: 2_000,
            payload: br#"{"intent":"linking"}"#.to_vec(),
        },
        ActionEvent::plain(0x8200_0002, 43, 123_457),
    ];
    vec![
        ("position_v3.bin", v3_frame(&records)),
        // Beyond 32 bits, so both halves of the sequence are read.
        ("position_v5.bin", v5_frame((1 << 32) + 1_234, &records)),
        (
            "ack.bin",
            broadcast_ack_frame(48_113, 2_500, 1_700_000_000_123),
        ),
        ("agent_actions.bin", agent_action_frame(&actions)),
    ]
}

// `tests/desktop_fixtures.rs` includes this file for the two functions above.
#[allow(dead_code)]
fn main() -> std::io::Result<()> {
    let directory = directory();
    std::fs::create_dir_all(&directory)?;
    for (name, bytes) in frames() {
        std::fs::write(directory.join(name), &bytes)?;
        println!("{name}: {} bytes", bytes.len());
    }
    Ok(())
}
