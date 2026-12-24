//! Room pose frame codec (opcode 0x43, server to client): the newest pose of each other member
//! who has moved, in one frame.
//!
//! It shares its opcode with [`crate::wire`], the pose a headset sends of itself, and nothing
//! else: a socket carries one of the two in each direction. The poses here are named by the
//! room's short `local_id`, which room events tie to a member.
//!
//! Wire layout (little-endian):
//! ```text
//! [u8  opcode = 0x43]
//! [u64 broadcast_seq]
//! [u8;4 room_tag]               // first four bytes of the room's wire hash
//! [u16 pose_count]
//! per pose:
//!   [u32 local_id]
//!   [u64 timestamp_us]
//!   [u8  transform_mask]        // bit0 head (always), bit1 left hand, bit2 right hand
//!   [{u8;28} transforms...]     // present slots in head, left, right order
//! ```
//!
//! `tests/golden/room_frame_0x43.bin` is one such frame, for any other implementation to test
//! itself against; `tests/room_frame.rs` says what is in it.

use bytes::BufMut;

use crate::error::WireError;
use crate::types::{PoseFrame, RoomId, Transform};
use crate::wire::{get_pose, put_pose, OPCODE_AVATAR_POSE, POSE_FIXED};

const HEADER: usize = 1 + 8 + 4 + 2;
const LOCAL_ID: usize = 4;

/// One member's pose in a [`RoomFrame`].
#[derive(Debug, Clone, PartialEq)]
pub struct RoomPose {
    pub local_id: u32,
    pub frame: PoseFrame,
}

/// A decoded room pose frame.
#[derive(Debug, Clone, PartialEq)]
pub struct RoomFrame {
    pub broadcast_seq: u64,
    /// The first four bytes of [`RoomId::wire_hash`]. A routing hint, not a proof of anything.
    pub room_tag: [u8; 4],
    pub poses: Vec<RoomPose>,
}

/// Encode `poses`, each with its member's `local_id`, for `room`.
pub fn encode_room_frame(
    broadcast_seq: u64,
    room: &RoomId,
    poses: &[(u32, &PoseFrame)],
) -> Result<Vec<u8>, WireError> {
    let count = u16::try_from(poses.len()).map_err(|_| WireError::TooManyPoses {
        count: poses.len(),
        max: usize::from(u16::MAX),
    })?;
    let body: usize = poses
        .iter()
        .map(|(_, p)| {
            LOCAL_ID + POSE_FIXED + usize::from(p.transform_count()) * Transform::WIRE_SIZE
        })
        .sum();
    let mut buf = Vec::with_capacity(HEADER + body);
    buf.put_u8(OPCODE_AVATAR_POSE);
    buf.put_u64_le(broadcast_seq);
    buf.put_slice(&room.wire_hash()[..4]);
    buf.put_u16_le(count);
    for (local_id, pose) in poses {
        buf.put_u32_le(*local_id);
        put_pose(&mut buf, pose);
    }
    Ok(buf)
}

/// Decode a room pose frame. It is all or nothing: a frame cut short is refused whole. Bytes
/// after the last pose are ignored. The numbers are as sent, so a reader checks them itself.
pub fn decode_room_frame(bytes: &[u8]) -> Result<RoomFrame, WireError> {
    let Some((header, mut rest)) = bytes.split_first_chunk::<HEADER>() else {
        return Err(WireError::TooShort {
            need: HEADER,
            got: bytes.len(),
        });
    };
    let [opcode, s0, s1, s2, s3, s4, s5, s6, s7, r0, r1, r2, r3, c0, c1] = *header;
    if opcode != OPCODE_AVATAR_POSE {
        return Err(WireError::BadOpcode {
            found: opcode,
            expected: OPCODE_AVATAR_POSE,
        });
    }
    let count = usize::from(u16::from_le_bytes([c0, c1]));
    // The count is the sender's word; the bytes that came bound what is set aside for it.
    let smallest = LOCAL_ID + POSE_FIXED + Transform::WIRE_SIZE;
    let mut poses = Vec::with_capacity(count.min(rest.len() / smallest));
    for _ in 0..count {
        let Some((id, after)) = rest.split_first_chunk::<LOCAL_ID>() else {
            return Err(WireError::TooShort {
                need: LOCAL_ID,
                got: rest.len(),
            });
        };
        let (frame, after) = get_pose(after)?;
        poses.push(RoomPose {
            local_id: u32::from_le_bytes(*id),
            frame,
        });
        rest = after;
    }
    Ok(RoomFrame {
        broadcast_seq: u64::from_le_bytes([s0, s1, s2, s3, s4, s5, s6, s7]),
        room_tag: [r0, r1, r2, r3],
        poses,
    })
}
