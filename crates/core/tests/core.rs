use std::fmt::Write as _;

use crc32fast::Hasher;
use sha2::{Digest, Sha256};
use termbeam_core::{
    parse_frame, prepare, prepare_encrypted, prepare_encrypted_with, EncryptionInfo, Error, Frame,
    Progress, PushOutcome, Receiver, Sender, ENCRYPTED_HEADER_LEN, FLAG_ZSTD, HEADER_LEN, MAGIC,
    MAX_COMPRESSED_BYTES, MAX_PLAIN_BYTES, TAG_LEN,
};

fn expect_prepare_err(plain: &[u8], block_size: u16, session_id: u32) -> Error {
    match prepare(plain, block_size, session_id) {
        Ok(_) => panic!("expected prepare to fail"),
        Err(error) => error,
    }
}

fn fix_crc_for(frame: &mut [u8], header_len: usize) {
    let crc_offset = header_len - 4;
    let mut hasher = Hasher::new();
    hasher.update(&frame[..crc_offset]);
    hasher.update(&frame[header_len..]);
    let crc = hasher.finalize();
    frame[crc_offset..header_len].copy_from_slice(&crc.to_be_bytes());
}

fn fix_crc(frame: &mut [u8]) {
    fix_crc_for(frame, HEADER_LEN);
}

fn splitmix_bytes(len: usize, seed: u64) -> Vec<u8> {
    let mut state = seed;
    let mut out = Vec::with_capacity(len + 8);
    while out.len() < len {
        state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^= z >> 31;
        out.extend_from_slice(&z.to_le_bytes());
    }
    out.truncate(len);
    out
}

#[allow(clippy::too_many_arguments)]
fn raw_frame(
    session_id: u32,
    seq: u32,
    k: u16,
    block_size: u16,
    compressed_len: u32,
    plain_len: u32,
    hash_prefix: [u8; 8],
    body: &[u8],
) -> Vec<u8> {
    assert_eq!(body.len(), usize::from(block_size));
    let mut frame = Vec::with_capacity(HEADER_LEN + body.len());
    frame.extend_from_slice(&MAGIC);
    frame.push(FLAG_ZSTD);
    frame.extend_from_slice(&session_id.to_be_bytes());
    frame.extend_from_slice(&seq.to_be_bytes());
    frame.extend_from_slice(&k.to_be_bytes());
    frame.extend_from_slice(&block_size.to_be_bytes());
    frame.extend_from_slice(&compressed_len.to_be_bytes());
    frame.extend_from_slice(&plain_len.to_be_bytes());
    frame.extend_from_slice(&hash_prefix);
    frame.extend_from_slice(&[0u8; 4]);
    frame.extend_from_slice(body);
    fix_crc(&mut frame);
    frame
}

fn splitmix_next(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

fn chosen_indices_for(session_id: u32, seq: u32, k: u16) -> Vec<u16> {
    let k64 = u64::from(k);
    let mut state = (u64::from(session_id) << 32) | u64::from(seq);
    let x = 1 + (splitmix_next(&mut state) % k64);
    let degree = k64.div_ceil(x);
    let mut chosen = Vec::new();
    let mut used = vec![false; usize::from(k)];
    while (chosen.len() as u64) < degree {
        let idx = (splitmix_next(&mut state) % k64) as u16;
        if !used[usize::from(idx)] {
            used[usize::from(idx)] = true;
            chosen.push(idx);
        }
    }
    chosen
}

fn push_degree_two_frames(receiver: &mut Receiver, session_id: u32, k: u16, count: usize) {
    let block_size = 8u16;
    let compressed_len = (u32::from(k) - 1) * u32::from(block_size) + 1;
    let body = [0u8; 8];
    let mut seq = 1u32;
    let mut pushed = 0usize;
    while pushed < count {
        if chosen_indices_for(session_id, seq, k).len() >= 2 {
            let frame = raw_frame(
                session_id,
                seq,
                k,
                block_size,
                compressed_len,
                compressed_len,
                [0u8; 8],
                &body,
            );
            assert_eq!(receiver.push(&frame).unwrap(), PushOutcome::Accepted);
            pushed += 1;
        }
        seq += 2;
    }
}

fn sample_log(target: usize) -> Vec<u8> {
    let mut text = String::new();
    let mut i = 0u64;
    while text.len() < target {
        writeln!(
            text,
            "2026-12-18T10:{:02}:{:02}Z INFO request id={} status=200 latency={}ms path=/api/v1/items/{}",
            i % 60,
            (i * 7) % 60,
            i,
            (i * 37) % 1000,
            i % 97,
        )
        .unwrap();
        i += 1;
    }
    let mut bytes = text.into_bytes();
    bytes.truncate(target);
    bytes
}

fn assert_sender_matches(sender: &Sender, plain: &[u8], block_size: u16, session_id: u32) {
    assert_eq!(sender.session_id(), session_id);
    assert_eq!(sender.block_size(), block_size);
    assert_eq!(sender.plain_len(), plain.len() as u32);
    assert!(sender.k() >= 1);
    let expected_k = u64::from(sender.compressed_len()).div_ceil(u64::from(block_size)) as u16;
    assert_eq!(sender.k(), expected_k);
    assert_eq!(sender.frame_len(), HEADER_LEN + usize::from(block_size));

    let digest = Sha256::digest(plain);
    assert_eq!(&sender.hash_prefix()[..], &digest[..8]);

    let frame = sender.frame(0);
    assert_eq!(frame.len(), sender.frame_len());
    let parsed = parse_frame(&frame).unwrap();
    assert_eq!(
        parsed,
        Frame {
            session_id,
            seq: 0,
            k: sender.k(),
            block_size,
            compressed_len: sender.compressed_len(),
            plain_len: sender.plain_len(),
            hash_prefix: sender.hash_prefix(),
            payload: frame[HEADER_LEN..].to_vec(),
            encryption: None,
        }
    );
    assert_eq!(parsed.payload.len(), usize::from(block_size));
}

fn roundtrip(plain: &[u8], block_size: u16, session_id: u32) {
    let sender = prepare(plain, block_size, session_id).unwrap();
    assert_sender_matches(&sender, plain, block_size, session_id);

    let mut receiver = Receiver::new();
    assert_eq!(receiver.progress(), Progress::default());
    assert!(!receiver.is_complete());
    assert_eq!(receiver.try_finish().unwrap(), None);

    let mut seq = 0u32;
    loop {
        let frame = sender.frame(seq);
        assert_eq!(frame.len(), sender.frame_len());
        assert_eq!(receiver.push(&frame).unwrap(), PushOutcome::Accepted);
        if receiver.is_complete() {
            break;
        }
        seq += 1;
        assert!(seq < 200_000, "receiver did not complete in time");
    }

    let progress = receiver.progress();
    assert_eq!(progress.k, sender.k());
    assert_eq!(progress.solved, sender.k());
    assert_eq!(progress.frames_seen, seq + 1);

    assert_eq!(receiver.try_finish().unwrap(), Some(plain.to_vec()));
    // Cached result on later calls.
    assert_eq!(receiver.try_finish().unwrap(), Some(plain.to_vec()));

    // Duplicates are accepted as duplicates without advancing progress.
    assert_eq!(
        receiver.push(&sender.frame(0)).unwrap(),
        PushOutcome::Duplicate
    );
    assert_eq!(receiver.progress(), progress);
    assert_eq!(receiver.try_finish().unwrap(), Some(plain.to_vec()));
}

#[test]
fn roundtrip_empty_input() {
    roundtrip(b"", 64, 0x0000_0001);
}

#[test]
fn roundtrip_short_text() {
    roundtrip(b"hello termbeam\n", 64, 0x1234_5678);
}

#[test]
fn roundtrip_binary_bytes() {
    let plain: Vec<u8> = (0..=255u8).cycle().take(1024).collect();
    roundtrip(&plain, 128, 0xDEAD_BEEF);
}

#[test]
fn roundtrip_64k_log() {
    let plain = sample_log(64 * 1024);
    assert_eq!(plain.len(), 64 * 1024);
    roundtrip(&plain, 256, 0x0BAD_F00D);
}

#[test]
fn k_equals_one() {
    let sender = prepare(b"hello termbeam\n", 256, 7).unwrap();
    assert_eq!(sender.k(), 1);
    assert_eq!(sender.frame_len(), HEADER_LEN + 256);
    roundtrip(b"hello termbeam\n", 256, 7);
}

#[test]
fn block_size_one() {
    let plain = b"hi";
    let sender = prepare(plain, 1, 9).unwrap();
    assert_eq!(sender.k(), sender.compressed_len() as u16);
    assert!(sender.k() > 1);
    assert_eq!(sender.frame_len(), HEADER_LEN + 1);
    roundtrip(plain, 1, 9);
}

#[test]
fn block_size_max() {
    let sender = prepare(b"tiny", u16::MAX, 11).unwrap();
    assert_eq!(sender.k(), 1);
    assert_eq!(sender.frame_len(), HEADER_LEN + usize::from(u16::MAX));
    roundtrip(b"tiny", u16::MAX, 11);
}

#[test]
fn prepare_validation() {
    assert_eq!(expect_prepare_err(b"x", 0, 1), Error::InvalidBlockSize);
    assert!(matches!(prepare(b"x", 64, 0), Err(Error::InvalidFrame(_))));

    let too_large = vec![0u8; MAX_PLAIN_BYTES as usize + 1];
    assert_eq!(expect_prepare_err(&too_large, 64, 1), Error::InputTooLarge);

    // 70 kB of incompressible data with block_size 1 needs more than 65535 blocks.
    let incompressible = splitmix_bytes(70_000, 0x5555_AAAA);
    assert_eq!(
        expect_prepare_err(&incompressible, 1, 1),
        Error::InvalidBlockSize
    );

    // Exact maximum input is accepted (compresses to a few blocks).
    let max_plain = vec![0u8; MAX_PLAIN_BYTES as usize];
    let sender = prepare(&max_plain, u16::MAX, 1).unwrap();
    assert_eq!(sender.plain_len(), MAX_PLAIN_BYTES);
    assert_eq!(sender.k(), 1);
}

#[test]
fn sender_frame_never_panics_for_extreme_seq() {
    let sender = prepare(&splitmix_bytes(600, 42), 64, 0xABCD_1234).unwrap();
    for seq in [0u32, 1, 2, 3, 1_000_000, u32::MAX - 1, u32::MAX] {
        let frame = sender.frame(seq);
        assert_eq!(frame.len(), sender.frame_len());
        let parsed = parse_frame(&frame).unwrap();
        assert_eq!(parsed.seq, seq);
        assert_eq!(parsed.session_id, sender.session_id());
    }
}

#[test]
fn receive_reordered_with_duplicates() {
    let plain = splitmix_bytes(2048, 12345);
    let block_size = 128;
    let sender = prepare(&plain, block_size, 0xCAFE_BABE).unwrap();
    assert!(sender.k() > 1);

    let count = u32::from(sender.k()) * 2 + 4;
    let mut frames: Vec<Vec<u8>> = (0..count).map(|seq| sender.frame(seq)).collect();
    frames.reverse();

    let mut receiver = Receiver::new();
    let mut accepted = 0u32;
    for (i, frame) in frames.iter().enumerate() {
        let was_complete = receiver.is_complete();
        let outcome = receiver.push(frame).unwrap();
        if was_complete {
            assert_eq!(outcome, PushOutcome::Duplicate);
        } else {
            assert_eq!(outcome, PushOutcome::Accepted);
            accepted += 1;
        }
        if i % 3 == 0 {
            assert_eq!(receiver.push(frame).unwrap(), PushOutcome::Duplicate);
        }
    }
    assert!(receiver.is_complete());
    assert_eq!(receiver.progress().frames_seen, accepted);
    assert_eq!(receiver.try_finish().unwrap(), Some(plain));
}

#[test]
fn receive_with_dropped_frames() {
    let plain = splitmix_bytes(3000, 777);
    let sender = prepare(&plain, 160, 0x0102_0304).unwrap();
    assert!(sender.k() > 1);

    let mut receiver = Receiver::new();
    let mut seq = 0u32;
    let mut delivered = 0u32;
    while !receiver.is_complete() {
        assert!(seq < 100_000, "receiver did not complete in time");
        // Deterministically drop roughly a fifth of the frames, including
        // systematic and fountain frames.
        if seq % 7 != 3 && seq % 11 != 5 {
            let frame = sender.frame(seq);
            assert_eq!(receiver.push(&frame).unwrap(), PushOutcome::Accepted);
            delivered += 1;
        }
        seq += 1;
    }
    assert_eq!(receiver.progress().frames_seen, delivered);
    assert_eq!(receiver.try_finish().unwrap(), Some(plain));
}

#[test]
fn receive_only_odd_fountain_frames() {
    let plain = splitmix_bytes(2048, 0x0F0F_0F0F);
    let sender = prepare(&plain, 128, 0x1111_2222).unwrap();
    assert!(sender.k() > 1);

    let mut receiver = Receiver::new();
    let mut seq = 1u32;
    let mut delivered = 0u32;
    while !receiver.is_complete() {
        assert!(seq < 100_000, "receiver did not complete in time");
        let frame = sender.frame(seq);
        assert_eq!(receiver.push(&frame).unwrap(), PushOutcome::Accepted);
        delivered += 1;
        seq += 2;
    }
    assert_eq!(receiver.progress().frames_seen, delivered);
    assert_eq!(receiver.try_finish().unwrap(), Some(plain));
}

#[test]
fn receive_only_even_systematic_frames_joining_late() {
    let plain = splitmix_bytes(2048, 0x2222_3333);
    let sender = prepare(&plain, 128, 0x3333_4444).unwrap();
    let k = u32::from(sender.k());
    assert!(k > 1);

    let mut receiver = Receiver::new();
    // Start at an even seq whose block index is not zero and wrap around mod k.
    let start_block = u64::from(sender.k()) + 5;
    for i in 0..k {
        let seq = (2 * (start_block + u64::from(i))) as u32;
        let frame = sender.frame(seq);
        assert_eq!(receiver.push(&frame).unwrap(), PushOutcome::Accepted);
        assert_eq!(receiver.progress().frames_seen, i + 1);
        if i + 1 < k {
            assert!(!receiver.is_complete());
            assert_eq!(receiver.try_finish().unwrap(), None);
        }
    }
    assert!(receiver.is_complete());
    let progress = receiver.progress();
    assert_eq!(progress.solved, sender.k());
    assert_eq!(progress.k, sender.k());
    assert_eq!(progress.frames_seen, k);
    assert_eq!(receiver.try_finish().unwrap(), Some(plain.clone()));
    assert_eq!(receiver.try_finish().unwrap(), Some(plain));
}

#[test]
fn receive_joins_at_late_odd_seq() {
    let plain = splitmix_bytes(1500, 0x9999);
    let sender = prepare(&plain, 96, 0x5555_6666).unwrap();
    assert!(sender.k() > 1);

    let mut receiver = Receiver::new();
    let mut seq = 9001u32;
    while !receiver.is_complete() {
        assert!(seq < 100_000, "receiver did not complete in time");
        assert_eq!(
            receiver.push(&sender.frame(seq)).unwrap(),
            PushOutcome::Accepted
        );
        seq += 2;
    }
    assert_eq!(receiver.try_finish().unwrap(), Some(plain));
}

#[test]
fn parse_rejects_corruption() {
    let sender = prepare(b"Hello termbeam\n", 64, 0x1234_5678).unwrap();
    let valid = sender.frame(0);
    assert_eq!(valid.len(), HEADER_LEN + 64);

    // Truncated and oversized frames.
    assert!(matches!(
        parse_frame(&valid[..valid.len() - 1]),
        Err(Error::InvalidFrame(_))
    ));
    assert!(matches!(
        parse_frame(&valid[..10]),
        Err(Error::InvalidFrame(_))
    ));
    assert!(matches!(
        parse_frame(&valid[..HEADER_LEN]),
        Err(Error::InvalidFrame(_))
    ));
    let mut extra = valid.clone();
    extra.push(0);
    assert!(matches!(parse_frame(&extra), Err(Error::InvalidFrame(_))));

    // Bad CRC on body and on the CRC field itself.
    let mut bad_body = valid.clone();
    *bad_body.last_mut().unwrap() ^= 0x01;
    assert_eq!(parse_frame(&bad_body), Err(Error::CrcMismatch));
    let mut bad_crc = valid.clone();
    bad_crc[36] ^= 0x01;
    assert_eq!(parse_frame(&bad_crc), Err(Error::CrcMismatch));

    // Wrong magic, with a valid CRC so magic is the failing check.
    let mut bad_magic = valid.clone();
    bad_magic[0] = b'X';
    fix_crc(&mut bad_magic);
    assert!(matches!(
        parse_frame(&bad_magic),
        Err(Error::InvalidFrame(_))
    ));

    // Wrong flags.
    for flags in [0x00u8, 0x02, 0x03, 0xFF] {
        let mut bad_flags = valid.clone();
        bad_flags[4] = flags;
        fix_crc(&mut bad_flags);
        assert_eq!(parse_frame(&bad_flags), Err(Error::UnsupportedFlags(flags)));
    }

    // Zero session id.
    let mut zero_session = valid.clone();
    zero_session[5..9].copy_from_slice(&0u32.to_be_bytes());
    fix_crc(&mut zero_session);
    assert!(matches!(
        parse_frame(&zero_session),
        Err(Error::InvalidFrame(_))
    ));

    // k == 0.
    let mut zero_k = valid.clone();
    zero_k[13..15].copy_from_slice(&0u16.to_be_bytes());
    fix_crc(&mut zero_k);
    assert!(matches!(parse_frame(&zero_k), Err(Error::InvalidFrame(_))));

    // block_size == 0 changes the expected frame length to HEADER_LEN.
    let mut zero_block = valid[..HEADER_LEN].to_vec();
    zero_block[15..17].copy_from_slice(&0u16.to_be_bytes());
    fix_crc(&mut zero_block);
    assert!(matches!(
        parse_frame(&zero_block),
        Err(Error::InvalidFrame(_))
    ));

    // plain_len above the protocol maximum.
    let mut huge_plain = valid.clone();
    huge_plain[21..25].copy_from_slice(&(MAX_PLAIN_BYTES + 1).to_be_bytes());
    fix_crc(&mut huge_plain);
    assert!(matches!(
        parse_frame(&huge_plain),
        Err(Error::InvalidFrame(_))
    ));

    // compressed_len larger than k * block_size.
    let mut bad_compressed_len = valid.clone();
    bad_compressed_len[17..21].copy_from_slice(&65u32.to_be_bytes());
    fix_crc(&mut bad_compressed_len);
    assert!(matches!(
        parse_frame(&bad_compressed_len),
        Err(Error::InvalidFrame(_))
    ));
}

#[test]
fn parse_invariants_accept_valid_and_reject_boundaries() {
    let valid = prepare(b"Hello termbeam\n", 64, 0x1234_5678)
        .unwrap()
        .frame(0);
    assert!(parse_frame(&valid).is_ok());

    // compressed_len == 0.
    let mut zero_compressed = valid.clone();
    zero_compressed[17..21].copy_from_slice(&0u32.to_be_bytes());
    fix_crc(&mut zero_compressed);
    assert!(matches!(
        parse_frame(&zero_compressed),
        Err(Error::InvalidFrame(_))
    ));

    // compressed_len just above the protocol bound.
    let mut oversized = valid.clone();
    oversized[17..21].copy_from_slice(&(MAX_COMPRESSED_BYTES + 1).to_be_bytes());
    fix_crc(&mut oversized);
    assert!(matches!(
        parse_frame(&oversized),
        Err(Error::InvalidFrame(_))
    ));

    // A frame at the compressed_len bound with matching k is accepted.
    let edge_block_size = u16::MAX;
    let edge_k = MAX_COMPRESSED_BYTES.div_ceil(u32::from(edge_block_size)) as u16;
    let edge_body = vec![0u8; usize::from(edge_block_size)];
    let edge = raw_frame(
        1,
        0,
        edge_k,
        edge_block_size,
        MAX_COMPRESSED_BYTES,
        15,
        [0u8; 8],
        &edge_body,
    );
    let parsed_edge = parse_frame(&edge).unwrap();
    assert_eq!(parsed_edge.compressed_len, MAX_COMPRESSED_BYTES);
    assert_eq!(parsed_edge.k, edge_k);

    // k must equal ceil(stored_len / block_size), not just be large enough.
    let mut bad_k = valid.clone();
    bad_k[13..15].copy_from_slice(&2u16.to_be_bytes());
    fix_crc(&mut bad_k);
    assert!(matches!(parse_frame(&bad_k), Err(Error::InvalidFrame(_))));

    // k=65535 and block_size=65535 with a tiny stored_len is rejected.
    let big_body = vec![0u8; usize::from(u16::MAX)];
    let huge_k = raw_frame(1, 0, u16::MAX, u16::MAX, 24, 15, [0u8; 8], &big_body);
    assert!(matches!(parse_frame(&huge_k), Err(Error::InvalidFrame(_))));

    // Encrypted compressed_len + TAG_LEN overflow.
    let info = encrypted_info(100_000);
    let encrypted_sender =
        prepare_encrypted_with(b"Hello termbeam\n", 64, 0x1234_5678, b"vector-pass", info).unwrap();
    let valid_encrypted = encrypted_sender.frame(0);
    assert!(parse_frame(&valid_encrypted).is_ok());
    let mut overflow = valid_encrypted;
    overflow[17..21].copy_from_slice(&u32::MAX.to_be_bytes());
    fix_crc_for(&mut overflow, ENCRYPTED_HEADER_LEN);
    assert!(matches!(
        parse_frame(&overflow),
        Err(Error::InvalidFrame(_))
    ));
}

#[test]
fn receiver_ignores_new_frames_after_completion() {
    let plain = b"Hello termbeam\n";
    let sender = prepare(plain, 64, 0x1234_5678).unwrap();
    let mut receiver = Receiver::new();
    assert_eq!(
        receiver.push(&sender.frame(0)).unwrap(),
        PushOutcome::Accepted
    );
    assert!(receiver.is_complete());
    let progress = receiver.progress();

    // New unseen sequences after completion do not advance progress or
    // mutate receiver state.
    assert_eq!(
        receiver.push(&sender.frame(1)).unwrap(),
        PushOutcome::Duplicate
    );
    assert_eq!(
        receiver.push(&sender.frame(2)).unwrap(),
        PushOutcome::Duplicate
    );
    assert_eq!(receiver.progress(), progress);
    assert_eq!(receiver.try_finish().unwrap(), Some(plain.to_vec()));
}

#[test]
fn receiver_caps_pending_equations() {
    let session_id = 0x1234_5678;
    let body8 = [0u8; 8];

    // Just below the floor cap of 1024, a systematic frame fits and peeling
    // solves the transfer.
    let mut receiver = Receiver::new();
    push_degree_two_frames(&mut receiver, session_id, 2, 1023);
    let systematic = raw_frame(session_id, 0, 2, 8, 9, 9, [0u8; 8], &body8);
    assert_eq!(receiver.push(&systematic).unwrap(), PushOutcome::Accepted);
    assert!(receiver.is_complete());

    // At the floor cap, a new unsolved equation is ignored rather than grown.
    let mut receiver = Receiver::new();
    push_degree_two_frames(&mut receiver, session_id, 2, 1024);
    let before = receiver.progress();
    assert_eq!(receiver.push(&systematic).unwrap(), PushOutcome::Accepted);
    assert!(!receiver.is_complete());
    assert_eq!(receiver.progress().solved, 0);
    assert_eq!(receiver.progress().frames_seen, before.frames_seen + 1);

    // For larger k the cap is 2 * k.
    let mut receiver = Receiver::new();
    push_degree_two_frames(&mut receiver, session_id, 600, 1200);
    let compressed_len = (600u32 - 1) * 8 + 1;
    let systematic = raw_frame(
        session_id,
        0,
        600,
        8,
        compressed_len,
        compressed_len,
        [0u8; 8],
        &body8,
    );
    assert_eq!(receiver.push(&systematic).unwrap(), PushOutcome::Accepted);
    assert!(!receiver.is_complete());
    assert_eq!(receiver.progress().solved, 0);
}

#[test]
fn receiver_integrity_and_parameter_errors() {
    let plain = b"Hello termbeam\n";
    let sender = prepare(plain, 64, 0x1234_5678).unwrap();
    let frame = sender.frame(0);

    // Tampered body fails CRC during push.
    let mut tampered_body = frame.clone();
    tampered_body[HEADER_LEN] ^= 0x55;
    let mut receiver = Receiver::new();
    assert_eq!(receiver.push(&tampered_body), Err(Error::CrcMismatch));
    assert_eq!(receiver.progress(), Progress::default());

    // Tampered body with a recomputed CRC is accepted as a frame but fails
    // during finish.
    fix_crc(&mut tampered_body);
    assert_eq!(
        receiver.push(&tampered_body).unwrap(),
        PushOutcome::Accepted
    );
    assert!(receiver.is_complete());
    assert!(matches!(
        receiver.try_finish(),
        Err(Error::HashMismatch | Error::DecompressFailed | Error::LengthMismatch)
    ));

    // Wrong hash prefix (valid zstd payload) fails finish with HashMismatch.
    let mut bad_hash = frame.clone();
    bad_hash[25] ^= 0x80;
    fix_crc(&mut bad_hash);
    let mut receiver = Receiver::new();
    assert_eq!(receiver.push(&bad_hash).unwrap(), PushOutcome::Accepted);
    assert_eq!(receiver.try_finish(), Err(Error::HashMismatch));

    // Wrong plain_len (valid zstd payload) fails with LengthMismatch.
    let mut bad_len = frame.clone();
    bad_len[21..25].copy_from_slice(&14u32.to_be_bytes());
    fix_crc(&mut bad_len);
    let mut receiver = Receiver::new();
    assert_eq!(receiver.push(&bad_len).unwrap(), PushOutcome::Accepted);
    assert_eq!(receiver.try_finish(), Err(Error::LengthMismatch));

    // Different session id.
    let other_session = prepare(plain, 64, 0x8765_4321).unwrap();
    let mut receiver = Receiver::new();
    assert_eq!(receiver.push(&frame).unwrap(), PushOutcome::Accepted);
    assert_eq!(
        receiver.push(&other_session.frame(0)),
        Err(Error::SessionMismatch)
    );
    assert_eq!(receiver.progress().frames_seen, 1);

    // Same session id, different parameters.
    let mut bad_params = frame.clone();
    bad_params[21..25].copy_from_slice(&16u32.to_be_bytes());
    fix_crc(&mut bad_params);
    let mut receiver = Receiver::new();
    assert_eq!(receiver.push(&frame).unwrap(), PushOutcome::Accepted);
    assert_eq!(
        receiver.push(&bad_params),
        Err(Error::InconsistentParameters)
    );
    assert_eq!(
        receiver.progress(),
        Progress {
            solved: 1,
            k: 1,
            frames_seen: 1,
        }
    );

    // A duplicate is checked after validation: corrupt duplicate is CrcMismatch.
    let mut corrupt_dup = frame.clone();
    corrupt_dup[37] ^= 0x01;
    assert_eq!(receiver.push(&corrupt_dup), Err(Error::CrcMismatch));
    assert_eq!(receiver.push(&frame).unwrap(), PushOutcome::Duplicate);
    assert_eq!(receiver.push(&frame).unwrap(), PushOutcome::Duplicate);
    assert_eq!(receiver.progress().frames_seen, 1);
}

fn encrypted_info(iterations: u32) -> EncryptionInfo {
    let mut salt = [0u8; 16];
    let mut nonce = [0u8; 12];
    for (i, byte) in salt.iter_mut().enumerate() {
        *byte = i as u8;
    }
    for (i, byte) in nonce.iter_mut().enumerate() {
        *byte = 0xa0 + i as u8;
    }
    EncryptionInfo {
        iterations,
        salt,
        nonce,
    }
}

#[test]
fn encrypted_roundtrip_multi_block_and_fountain() {
    let plain = sample_log(40 * 1024);
    let password = b"correct horse battery staple";
    let sender = prepare_encrypted(&plain, 256, 0xCAFE_1234, password).unwrap();
    assert!(sender.encryption().is_some());
    assert_eq!(sender.header_len(), ENCRYPTED_HEADER_LEN);
    assert_eq!(sender.frame_len(), ENCRYPTED_HEADER_LEN + 256);
    assert_eq!(
        sender.stored_len(),
        sender.compressed_len() as usize + TAG_LEN
    );
    assert!(sender.k() > 1);
    assert_eq!(
        sender.k(),
        (sender.stored_len() as u32).div_ceil(256) as u16
    );

    let frame = sender.frame(0);
    assert_eq!(&frame[..4], b"TBM2");
    assert_eq!(frame[4], 0x03);
    assert_eq!(frame.len(), ENCRYPTED_HEADER_LEN + 256);
    let parsed = parse_frame(&frame).unwrap();
    assert_eq!(parsed.encryption, sender.encryption().copied());

    let mut receiver = Receiver::new();
    let mut seq = 0u32;
    while !receiver.is_complete() {
        assert!(seq < 100_000, "receiver did not complete in time");
        if seq % 5 != 2 {
            assert_eq!(
                receiver.push(&sender.frame(seq)).unwrap(),
                PushOutcome::Accepted
            );
        }
        seq += 1;
    }
    // No password yet.
    assert_eq!(receiver.try_finish(), Err(Error::PasswordRequired));
    // Wrong password.
    receiver.set_password(Some(b"wrong password"));
    assert_eq!(receiver.try_finish(), Err(Error::DecryptFailed));
    // Right password after failed attempts.
    receiver.set_password(Some(password));
    assert_eq!(receiver.try_finish().unwrap(), Some(plain.clone()));
    assert_eq!(receiver.try_finish().unwrap(), Some(plain));
}

#[test]
fn encrypted_rejects_tampering_and_bad_passwords() {
    let plain = b"secret log line\n";
    let password = b"hunter2";
    let info = encrypted_info(100_000);
    let sender = prepare_encrypted_with(plain, 64, 0x0102_0304, password, info).unwrap();

    // Tampered ciphertext with recomputed CRC fails decryption.
    let mut frame = sender.frame(0);
    frame[ENCRYPTED_HEADER_LEN] ^= 0x40;
    let mut hasher = crc32fast::Hasher::new();
    hasher.update(&frame[..ENCRYPTED_HEADER_LEN - 4]);
    hasher.update(&frame[ENCRYPTED_HEADER_LEN..]);
    let crc = hasher.finalize();
    frame[ENCRYPTED_HEADER_LEN - 4..ENCRYPTED_HEADER_LEN].copy_from_slice(&crc.to_be_bytes());
    let mut receiver = Receiver::new();
    receiver.set_password(Some(password));
    receiver.push(&frame).unwrap();
    assert!(matches!(
        receiver.try_finish(),
        Err(Error::HashMismatch | Error::DecryptFailed)
    ));

    // Tampered authenticated header parameter (iterations) with valid CRC
    // fails header validation or AEAD authentication.
    let mut frame = sender.frame(0);
    frame[33..37].copy_from_slice(&(100_001u32).to_be_bytes());
    let mut hasher = crc32fast::Hasher::new();
    hasher.update(&frame[..ENCRYPTED_HEADER_LEN - 4]);
    hasher.update(&frame[ENCRYPTED_HEADER_LEN..]);
    let crc = hasher.finalize();
    frame[ENCRYPTED_HEADER_LEN - 4..ENCRYPTED_HEADER_LEN].copy_from_slice(&crc.to_be_bytes());
    let mut receiver = Receiver::new();
    receiver.set_password(Some(password));
    receiver.push(&frame).unwrap();
    assert_eq!(receiver.try_finish(), Err(Error::DecryptFailed));

    // Empty password is rejected.
    assert!(matches!(
        prepare_encrypted(plain, 64, 1, b""),
        Err(Error::InvalidPassword)
    ));
    // Out-of-range iteration count is rejected.
    let bad_info = EncryptionInfo {
        iterations: 10,
        ..info
    };
    assert!(matches!(
        prepare_encrypted_with(plain, 64, 1, password, bad_info),
        Err(Error::InvalidFrame(_))
    ));
}

#[test]
fn encrypted_deterministic_vector_frames_differ_by_seq() {
    let info = encrypted_info(100_000);
    let sender =
        prepare_encrypted_with(b"Hello termbeam\n", 64, 0x1234_5678, b"vector-pass", info).unwrap();
    let f0 = sender.frame(0);
    let f1 = sender.frame(1);
    assert_eq!(f0.len(), ENCRYPTED_HEADER_LEN + 64);
    assert_eq!(f1.len(), ENCRYPTED_HEADER_LEN + 64);
    assert_eq!(&f0[..9], &f1[..9]);
    assert_eq!(&f0[13..33], &f1[13..33]);
    assert_ne!(&f0[9..13], &f1[9..13]);
    assert_ne!(
        &f0[ENCRYPTED_HEADER_LEN - 4..ENCRYPTED_HEADER_LEN],
        &f1[ENCRYPTED_HEADER_LEN - 4..ENCRYPTED_HEADER_LEN]
    );
}
