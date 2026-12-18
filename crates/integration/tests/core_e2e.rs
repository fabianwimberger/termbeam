//! End-to-end tests of the termbeam core public API.

use sha2::{Digest, Sha256};
use termbeam_core::{
    parse_frame, prepare, Error, PushOutcome, Receiver, Sender, HEADER_LEN, MAGIC, MAX_PLAIN_BYTES,
};

const SESSION: u32 = 0x1122_3344;

fn recompute_crc(frame: &mut [u8]) {
    let block_size = u16::from_be_bytes([frame[15], frame[16]]) as usize;
    let mut hasher = crc32fast::Hasher::new();
    hasher.update(&frame[..33]);
    hasher.update(&frame[HEADER_LEN..HEADER_LEN + block_size]);
    let crc = hasher.finalize();
    frame[33..37].copy_from_slice(&crc.to_be_bytes());
}

fn stored_crc(frame: &[u8]) -> u32 {
    u32::from_be_bytes([frame[33], frame[34], frame[35], frame[36]])
}

fn pseudo_bytes(len: usize, seed: u64) -> Vec<u8> {
    let mut state = seed;
    let mut out = Vec::with_capacity(len);
    for _ in 0..len {
        state = state
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        out.push((state >> 33) as u8);
    }
    out
}

fn multiline_log() -> Vec<u8> {
    let mut log = String::new();
    let mut i = 0u64;
    while log.len() < 100_000 {
        log.push_str(&format!(
            "2026-12-18T11:{:02}:{:02}Z host termbeam[{}]: request id={:016x} status=ok latency={}ms\n",
            (i / 60) % 60,
            i % 60,
            i % 4096,
            i.wrapping_mul(0x9E37_79B9_7F4A_7C15),
            5 + i % 40
        ));
        i += 1;
    }
    log.into_bytes()
}

fn roundtrip(plain: &[u8], block_size: u16) -> Sender {
    let sender = prepare(plain, block_size, SESSION).expect("prepare");
    assert_eq!(sender.session_id(), SESSION);
    assert_eq!(sender.block_size(), block_size);
    assert_eq!(sender.plain_len(), plain.len() as u32);
    assert_eq!(sender.frame_len(), HEADER_LEN + block_size as usize);
    let expected_k = sender.compressed_len().div_ceil(u32::from(block_size)) as u16;
    assert_eq!(sender.k(), expected_k);
    assert!(sender.k() >= 1);

    let mut receiver = Receiver::new();
    let frames = sender.k() as u32 * 2;
    let mut accepted = 0u32;
    for seq in 0..frames {
        let frame = sender.frame(seq);
        assert_eq!(frame.len(), HEADER_LEN + block_size as usize);
        assert_eq!(&frame[..4], &MAGIC[..]);
        assert_eq!(frame[4], 1);
        let was_complete = receiver.is_complete();
        let outcome = receiver.push(&frame).unwrap();
        if was_complete {
            assert_eq!(outcome, PushOutcome::Duplicate, "seq {seq}");
        } else {
            assert_eq!(outcome, PushOutcome::Accepted, "seq {seq}");
            accepted += 1;
        }
        if seq + 1 == frames {
            // All systematic frames are even seq values 0..2k-2, so the
            // transfer must be complete by now.
            assert!(receiver.is_complete());
        }
    }
    assert_eq!(receiver.progress().solved, sender.k());
    assert_eq!(receiver.progress().k, sender.k());
    assert_eq!(receiver.progress().frames_seen, accepted);

    let result = receiver.try_finish().expect("finish").expect("complete");
    assert_eq!(result, plain);
    assert!(receiver.is_complete());
    // try_finish returns the cached result on later calls.
    assert_eq!(receiver.try_finish().unwrap(), Some(plain.to_vec()));
    sender
}

fn feed_until_complete(
    sender: &Sender,
    plain: &[u8],
    seqs: impl IntoIterator<Item = u32>,
) -> Receiver {
    let mut receiver = Receiver::new();
    for seq in seqs {
        let frame = sender.frame(seq);
        let was_complete = receiver.is_complete();
        let outcome = receiver.push(&frame).unwrap();
        if was_complete {
            assert_eq!(outcome, PushOutcome::Duplicate, "seq {seq}");
            continue;
        }
        if outcome == PushOutcome::Duplicate {
            continue;
        }
        if let Some(result) = receiver.try_finish().unwrap() {
            assert_eq!(result, plain);
            return receiver;
        }
    }
    panic!(
        "transfer did not complete (k={}, frames_seen={})",
        sender.k(),
        receiver.progress().frames_seen
    );
}

#[test]
fn roundtrip_empty() {
    let sender = roundtrip(b"", 64);
    assert!(sender.k() >= 1);
    assert_eq!(sender.plain_len(), 0);
}

#[test]
fn roundtrip_short_text() {
    roundtrip(b"hello termbeam integration test\n", 64);
}

#[test]
fn roundtrip_multiline_log() {
    let log = multiline_log();
    assert!(log.len() >= 100_000);
    roundtrip(&log, 120);
}

#[test]
fn roundtrip_binary_bytes() {
    let binary: Vec<u8> = (0..=255u8).cycle().take(4096).collect();
    assert!(binary.iter().any(|&b| b >= 0x80));
    assert!(binary.contains(&0));
    roundtrip(&binary, 100);
}

#[test]
fn golden_header_layout_and_crc() {
    let plain = b"termbeam header vector";
    let sender = prepare(plain, 64, SESSION).unwrap();
    let frame = sender.frame(0);

    assert_eq!(&frame[0..4], b"TBM1");
    assert_eq!(frame[4], 0x01);
    assert_eq!(u32::from_be_bytes(frame[5..9].try_into().unwrap()), SESSION);
    assert_eq!(u32::from_be_bytes(frame[9..13].try_into().unwrap()), 0);
    assert_eq!(
        u16::from_be_bytes(frame[13..15].try_into().unwrap()),
        sender.k()
    );
    assert_eq!(u16::from_be_bytes(frame[15..17].try_into().unwrap()), 64);
    assert_eq!(
        u32::from_be_bytes(frame[17..21].try_into().unwrap()),
        sender.compressed_len()
    );
    assert_eq!(
        u32::from_be_bytes(frame[21..25].try_into().unwrap()),
        plain.len() as u32
    );
    let digest = Sha256::digest(plain);
    assert_eq!(&frame[25..33], &digest[..8]);
    assert_eq!(&frame[25..33], &sender.hash_prefix());
    assert_eq!(stored_crc(&frame), {
        let mut hasher = crc32fast::Hasher::new();
        hasher.update(&frame[..33]);
        hasher.update(&frame[37..]);
        hasher.finalize()
    });

    let parsed = parse_frame(&frame).unwrap();
    assert_eq!(parsed.session_id, SESSION);
    assert_eq!(parsed.seq, 0);
    assert_eq!(parsed.k, sender.k());
    assert_eq!(parsed.block_size, 64);
    assert_eq!(parsed.compressed_len, sender.compressed_len());
    assert_eq!(parsed.plain_len, plain.len() as u32);
    assert_eq!(parsed.hash_prefix, sender.hash_prefix());
    assert_eq!(parsed.payload, &frame[HEADER_LEN..]);

    let later = parse_frame(&sender.frame(7)).unwrap();
    assert_eq!(later.seq, 7);
    assert_eq!(later.session_id, SESSION);
}

#[test]
fn k_equals_one_roundtrip() {
    let plain = b"tiny";
    let sender = prepare(plain, 200, SESSION).unwrap();
    assert_eq!(sender.k(), 1);

    // Systematic frame seq 0 alone completes the transfer.
    let mut receiver = Receiver::new();
    assert_eq!(
        receiver.push(&sender.frame(0)).unwrap(),
        PushOutcome::Accepted
    );
    assert!(receiver.is_complete());
    assert_eq!(receiver.try_finish().unwrap(), Some(plain.to_vec()));

    // The fountain frame seq 1 alone also has degree 1 for k = 1.
    let plain_odd = b"tiny odd";
    let sender_odd = prepare(plain_odd, 200, SESSION).unwrap();
    assert_eq!(sender_odd.k(), 1);
    let mut receiver_odd = Receiver::new();
    receiver_odd.push(&sender_odd.frame(1)).unwrap();
    assert!(receiver_odd.is_complete());
    assert_eq!(receiver_odd.try_finish().unwrap(), Some(plain_odd.to_vec()));
}

#[test]
fn lossy_reordered_frames() {
    let plain = pseudo_bytes(1024, 7);
    let sender = prepare(&plain, 64, SESSION).unwrap();
    let k = sender.k() as u32;
    let mut frames: Vec<Vec<u8>> = (0..2 * k).map(|seq| sender.frame(seq)).collect();
    frames.reverse();

    let mut receiver = Receiver::new();
    for frame in frames {
        receiver.push(&frame).unwrap();
    }
    assert!(receiver.is_complete());
    assert_eq!(receiver.try_finish().unwrap(), Some(plain));
}

#[test]
fn lossy_drop_every_third_frame() {
    let plain = pseudo_bytes(2048, 11);
    let sender = prepare(&plain, 64, SESSION).unwrap();
    assert!(sender.k() > 1);
    feed_until_complete(&sender, &plain, (0u32..50_000).filter(|seq| seq % 3 != 0));
}

#[test]
fn duplicate_frames_are_ignored() {
    let plain = pseudo_bytes(1024, 13);
    let sender = prepare(&plain, 64, SESSION).unwrap();
    let mut receiver = Receiver::new();
    let mut seen_before_completion = 0u32;
    for seq in 0..2 * sender.k() as u32 {
        let frame = sender.frame(seq);
        let was_complete = receiver.is_complete();
        let expected_first = if was_complete {
            PushOutcome::Duplicate
        } else {
            seen_before_completion += 1;
            PushOutcome::Accepted
        };
        assert_eq!(receiver.push(&frame).unwrap(), expected_first, "seq {seq}");
        assert_eq!(
            receiver.push(&frame).unwrap(),
            PushOutcome::Duplicate,
            "seq {seq}"
        );
        assert_eq!(
            receiver.push(&frame).unwrap(),
            PushOutcome::Duplicate,
            "seq {seq}"
        );
    }
    assert!(receiver.is_complete());
    assert_eq!(receiver.progress().frames_seen, seen_before_completion);
    assert_eq!(receiver.try_finish().unwrap(), Some(plain));
}

#[test]
fn only_even_systematic_frames_wait_for_all_blocks() {
    let plain = pseudo_bytes(1024, 17);
    let sender = prepare(&plain, 64, SESSION).unwrap();
    let k = sender.k() as u32;
    assert!(k > 1);

    let mut receiver = Receiver::new();
    for i in 0..k - 1 {
        let frame = sender.frame(2 * i);
        assert_eq!(receiver.push(&frame).unwrap(), PushOutcome::Accepted);
        assert!(!receiver.is_complete());
        assert_eq!(receiver.progress().solved, i as u16 + 1);
        assert_eq!(receiver.progress().k, sender.k());
        assert_eq!(receiver.try_finish().unwrap(), None);
    }
    assert_eq!(
        receiver.push(&sender.frame(2 * (k - 1))).unwrap(),
        PushOutcome::Accepted
    );
    assert!(receiver.is_complete());
    assert_eq!(receiver.progress().solved, sender.k());
    assert_eq!(receiver.try_finish().unwrap(), Some(plain));
}

#[test]
fn only_odd_fountain_frames_complete() {
    let plain = pseudo_bytes(2048, 19);
    let sender = prepare(&plain, 64, SESSION).unwrap();
    assert!(sender.k() > 1);

    let mut receiver = Receiver::new();
    let mut done = false;
    for i in 0u32..100_000 {
        let seq = 2 * i + 1;
        let frame = sender.frame(seq);
        assert_eq!(receiver.push(&frame).unwrap(), PushOutcome::Accepted);
        if let Some(result) = receiver.try_finish().unwrap() {
            assert_eq!(result, plain);
            done = true;
            break;
        }
    }
    assert!(done);
    assert!(receiver.is_complete());
    assert!(receiver.progress().frames_seen >= sender.k() as u32);
}

#[test]
fn late_join_at_odd_high_seq_offset() {
    let plain = pseudo_bytes(2048, 23);
    let sender = prepare(&plain, 64, SESSION).unwrap();

    let start = 4_000_001u32;
    assert_eq!(start % 2, 1);
    let receiver = feed_until_complete(&sender, &plain, start..start + 100_000);
    assert!(receiver.is_complete());
}

#[test]
fn late_join_only_odd_high_seq_offset() {
    let plain = pseudo_bytes(1024, 29);
    let sender = prepare(&plain, 64, SESSION).unwrap();

    let start = 4_000_001u32;
    let seqs = (0u32..100_000).map(|i| start + 2 * i);
    let receiver = feed_until_complete(&sender, &plain, seqs);
    assert!(receiver.is_complete());
}

#[test]
fn corrupted_payload_byte_is_rejected() {
    let sender = prepare(b"corruption payload test", 64, SESSION).unwrap();
    let mut frame = sender.frame(0);
    let last = frame.len() - 1;
    frame[last] ^= 0xff;
    assert_eq!(parse_frame(&frame), Err(Error::CrcMismatch));

    let mut receiver = Receiver::new();
    assert_eq!(receiver.push(&frame), Err(Error::CrcMismatch));
    assert_eq!(receiver.progress().frames_seen, 0);
}

#[test]
fn corrupted_header_bytes_are_rejected() {
    let sender = prepare(b"corruption header test", 64, SESSION).unwrap();

    // Header byte covered by the CRC without changing any validated field.
    let mut frame = sender.frame(0);
    frame[5] ^= 0x01;
    assert_eq!(parse_frame(&frame), Err(Error::CrcMismatch));

    // Stored CRC byte itself.
    let mut frame = sender.frame(0);
    frame[33] ^= 0x01;
    assert_eq!(parse_frame(&frame), Err(Error::CrcMismatch));

    // Magic byte.
    let mut frame = sender.frame(0);
    frame[0] ^= 0x01;
    assert!(matches!(parse_frame(&frame), Err(Error::InvalidFrame(_))));
    recompute_crc(&mut frame);
    assert!(matches!(parse_frame(&frame), Err(Error::InvalidFrame(_))));

    // Flags byte, both with stale and valid CRC.
    let mut frame = sender.frame(0);
    frame[4] = 0x02;
    assert_eq!(parse_frame(&frame), Err(Error::UnsupportedFlags(0x02)));
    recompute_crc(&mut frame);
    assert_eq!(parse_frame(&frame), Err(Error::UnsupportedFlags(0x02)));

    // Zero session id with a valid CRC.
    let mut frame = sender.frame(0);
    frame[5..9].copy_from_slice(&0u32.to_be_bytes());
    recompute_crc(&mut frame);
    assert!(matches!(parse_frame(&frame), Err(Error::InvalidFrame(_))));

    // Zero k with a valid CRC.
    let mut frame = sender.frame(0);
    frame[13..15].copy_from_slice(&0u16.to_be_bytes());
    recompute_crc(&mut frame);
    assert!(matches!(parse_frame(&frame), Err(Error::InvalidFrame(_))));
}

#[test]
fn truncated_and_oversized_frames_are_rejected() {
    let sender = prepare(b"length checks", 64, SESSION).unwrap();
    let frame = sender.frame(0);

    assert!(matches!(
        parse_frame(&frame[..frame.len() - 1]),
        Err(Error::InvalidFrame(_))
    ));
    assert!(matches!(
        parse_frame(&frame[..HEADER_LEN - 1]),
        Err(Error::InvalidFrame(_))
    ));
    assert!(matches!(parse_frame(&[]), Err(Error::InvalidFrame(_))));

    let mut oversized = frame.clone();
    oversized.push(0);
    assert!(matches!(
        parse_frame(&oversized),
        Err(Error::InvalidFrame(_))
    ));
}

#[test]
fn receiver_rejects_other_session_and_inconsistent_parameters() {
    let plain = b"session and parameter checks";

    let first = prepare(plain, 64, 1000).unwrap();
    let other_session = prepare(plain, 64, 1001).unwrap();
    let mut receiver = Receiver::new();
    assert_eq!(
        receiver.push(&first.frame(0)).unwrap(),
        PushOutcome::Accepted
    );
    assert_eq!(
        receiver.push(&other_session.frame(0)),
        Err(Error::SessionMismatch)
    );

    // Same session id, different plain content: header parameters disagree.
    let same_session_other_data = prepare(b"different contents", 64, 1000).unwrap();
    assert_eq!(
        receiver.push(&same_session_other_data.frame(1)),
        Err(Error::InconsistentParameters)
    );

    // Same session id, different block size.
    let same_session_other_block = prepare(plain, 32, 1000).unwrap();
    assert_eq!(
        receiver.push(&same_session_other_block.frame(1)),
        Err(Error::InconsistentParameters)
    );
}

#[test]
fn completion_verifies_hash_prefix() {
    let plain = b"hash prefix verification payload";
    let sender = prepare(plain, 64, SESSION).unwrap();
    let mut receiver = Receiver::new();
    let mut accepted = 0u32;
    for seq in 0..2 * sender.k() as u32 {
        let mut frame = sender.frame(seq);
        frame[25] ^= 0x80;
        recompute_crc(&mut frame);
        let was_complete = receiver.is_complete();
        let outcome = receiver.push(&frame).unwrap();
        if was_complete {
            assert_eq!(outcome, PushOutcome::Duplicate, "seq {seq}");
        } else {
            assert_eq!(outcome, PushOutcome::Accepted, "seq {seq}");
            accepted += 1;
        }
    }
    assert!(receiver.is_complete());
    assert_eq!(receiver.progress().frames_seen, accepted);
    assert_eq!(receiver.try_finish(), Err(Error::HashMismatch));
}

#[test]
fn completion_verifies_plain_length() {
    let plain = b"length verification payload";
    let sender = prepare(plain, 64, SESSION).unwrap();
    let wrong_len = sender.plain_len() + 1;
    let mut receiver = Receiver::new();
    let mut accepted = 0u32;
    for seq in 0..2 * sender.k() as u32 {
        let mut frame = sender.frame(seq);
        frame[21..25].copy_from_slice(&wrong_len.to_be_bytes());
        recompute_crc(&mut frame);
        let was_complete = receiver.is_complete();
        let outcome = receiver.push(&frame).unwrap();
        if was_complete {
            assert_eq!(outcome, PushOutcome::Duplicate, "seq {seq}");
        } else {
            assert_eq!(outcome, PushOutcome::Accepted, "seq {seq}");
            accepted += 1;
        }
    }
    assert!(receiver.is_complete());
    assert_eq!(receiver.progress().frames_seen, accepted);
    assert_eq!(receiver.try_finish(), Err(Error::LengthMismatch));
}

#[test]
fn prepare_rejects_invalid_arguments() {
    assert!(matches!(
        prepare(b"x", 0, SESSION),
        Err(Error::InvalidBlockSize)
    ));
    assert!(matches!(prepare(b"x", 64, 0), Err(Error::InvalidFrame(_))));
    let too_big = vec![0u8; MAX_PLAIN_BYTES as usize + 1];
    assert!(matches!(
        prepare(&too_big, 1024, SESSION),
        Err(Error::InputTooLarge)
    ));
}
