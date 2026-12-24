#![no_main]

//! Fuzz target for the room pose frame decoder (opcode 0x43, server to client).
//!
//! Sibling of `wire_decode`, with the same contract: `decode_room_frame(any &[u8])` must be
//! total, with no panic and no read out of bounds. What decodes must also encode to the bytes it
//! came from, less any after the last pose.

use libfuzzer_sys::fuzz_target;
use visionclaw_xr_presence::{decode_room_frame, encode_room_frame, RoomId};

fuzz_target!(|data: &[u8]| {
    let Ok(room) = decode_room_frame(data) else {
        return;
    };
    let id = RoomId::parse("urn:visionclaw:room:sha256-12-aaaaaaaaaaaa").expect("a room id");
    let poses: Vec<_> = room.poses.iter().map(|p| (p.local_id, &p.frame)).collect();
    let bytes = encode_room_frame(room.broadcast_seq, &id, &poses).expect("a u16 of poses");
    // The room tag is this target's own.
    assert_eq!(bytes[..9], data[..9]);
    assert_eq!(bytes[13..], data[13..bytes.len()]);
});
