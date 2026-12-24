//! The room pose frame (0x43, server to client), against bytes the server sent before its layout
//! moved into this crate.

use visionclaw_xr_presence::{
    decode_room_frame, encode_room_frame, PoseFrame, RoomFrame, RoomId, RoomPose, Transform,
    WireError,
};

/// Recorded from the room actor on 2026-12-24. Codescape sends the same frame from a codec of its
/// own and may copy this file to test it.
const GOLDEN: &[u8] = include_bytes!("golden/room_frame_0x43.bin");

fn room() -> RoomId {
    RoomId::parse("urn:visionclaw:room:sha256-12-aaaaaaaaaaaa").unwrap()
}

fn at(position: [f32; 3], rotation: [f32; 4]) -> Transform {
    Transform { position, rotation }
}

/// What the golden frame holds: member 1 with both hands, then member 2 with the right one alone.
fn golden() -> RoomFrame {
    RoomFrame {
        broadcast_seq: 3,
        room_tag: [0xdc, 0xe7, 0x02, 0x8d],
        poses: vec![
            RoomPose {
                local_id: 1,
                frame: PoseFrame {
                    timestamp_us: 1_700_000_000_123_456,
                    head: at([0.1, 1.65, -0.3], [-0.0, 0.6, 0.0, 0.8]),
                    left_hand: Some(at([-0.2, 1.1, -0.45], [0.0, 0.0, 0.0, 1.0])),
                    right_hand: Some(at([0.35, 1.2, -0.5], [0.5, -0.5, 0.5, 0.5])),
                },
            },
            RoomPose {
                local_id: 2,
                frame: PoseFrame {
                    timestamp_us: 1_700_000_000_234_567,
                    head: at([-2.5, 1.7, 3.25], [0.0, 1.0, 0.0, 0.0]),
                    left_hand: None,
                    right_hand: Some(at([-2.2, 1.0, 3.0], [0.0, 0.0, -0.6, 0.8])),
                },
            },
        ],
    }
}

fn encode(frame: &RoomFrame) -> Vec<u8> {
    let poses: Vec<_> = frame.poses.iter().map(|p| (p.local_id, &p.frame)).collect();
    encode_room_frame(frame.broadcast_seq, &room(), &poses).unwrap()
}

#[test]
fn the_golden_frame_is_written_and_read() {
    assert_eq!(encode(&golden()), GOLDEN);
    assert_eq!(decode_room_frame(GOLDEN).unwrap(), golden());
    // `==` takes -0.0 for 0.0; the wire does not.
    assert_eq!(encode(&decode_room_frame(GOLDEN).unwrap()), GOLDEN);
}

#[test]
fn a_frame_of_nobody_is_only_a_header() {
    let empty = RoomFrame {
        poses: Vec::new(),
        ..golden()
    };
    let bytes = encode(&empty);
    assert_eq!(bytes.len(), 15);
    assert_eq!(decode_room_frame(&bytes).unwrap(), empty);
}

#[test]
fn a_frame_cut_short_anywhere_is_refused_whole() {
    for len in 0..GOLDEN.len() {
        let cut = decode_room_frame(&GOLDEN[..len]);
        assert!(
            matches!(cut, Err(WireError::TooShort { .. })),
            "{len}: {cut:?}"
        );
    }
    // Bytes after the last pose are ignored, as a headset always has.
    let longer = [GOLDEN, &[0xff; 9]].concat();
    assert_eq!(decode_room_frame(&longer).unwrap(), golden());
}

#[test]
fn a_wrong_opcode_and_a_wrong_mask_are_refused() {
    let mut bytes = GOLDEN.to_vec();
    bytes[0] = 0x44;
    assert!(matches!(
        decode_room_frame(&bytes),
        Err(WireError::BadOpcode { found: 0x44, .. })
    ));
    // The first pose's mask: no head, then a slot there is none of.
    const MASK: usize = 15 + 4 + 8;
    for mask in [0b110, 0b1001] {
        let mut bytes = GOLDEN.to_vec();
        bytes[MASK] = mask;
        assert_eq!(
            decode_room_frame(&bytes),
            Err(WireError::BadTransformCount { count: mask })
        );
    }
}

#[test]
fn a_count_the_frame_cannot_hold_costs_no_memory_and_one_too_many_is_not_sent() {
    let mut bytes = GOLDEN[..15].to_vec();
    bytes[13..15].copy_from_slice(&u16::MAX.to_le_bytes());
    assert!(matches!(
        decode_room_frame(&bytes),
        Err(WireError::TooShort { .. })
    ));
    let pose = golden().poses[1].frame.clone();
    let crowd = vec![(1, &pose); usize::from(u16::MAX) + 1];
    assert_eq!(
        encode_room_frame(1, &room(), &crowd),
        Err(WireError::TooManyPoses {
            count: 65_536,
            max: 65_535
        })
    );
}

// --- added by review ---------------------------------------------------------

struct Largest;
static LARGEST: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
thread_local!(static WATCH: std::cell::Cell<bool> = const { std::cell::Cell::new(false) });

unsafe impl std::alloc::GlobalAlloc for Largest {
    unsafe fn alloc(&self, l: std::alloc::Layout) -> *mut u8 {
        if WATCH.try_with(std::cell::Cell::get).unwrap_or(false) {
            LARGEST.fetch_max(l.size(), std::sync::atomic::Ordering::SeqCst);
        }
        std::alloc::System.alloc(l)
    }
    unsafe fn dealloc(&self, p: *mut u8, l: std::alloc::Layout) {
        std::alloc::System.dealloc(p, l)
    }
}

#[global_allocator]
static ALLOCATOR: Largest = Largest;

#[test]
fn a_claimed_count_reserves_nothing_the_bytes_cannot_fill() {
    let mut bytes = GOLDEN[..15].to_vec();
    bytes[13..15].copy_from_slice(&u16::MAX.to_le_bytes());
    WATCH.with(|w| w.set(true));
    let refused = decode_room_frame(&bytes);
    WATCH.with(|w| w.set(false));
    assert!(refused.is_err());
    let largest = LARGEST.load(std::sync::atomic::Ordering::SeqCst);
    assert!(largest < 4096, "one allocation of {largest} bytes");
}
