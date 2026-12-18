use crc32fast::Hasher;
use termbeam_core::{
    parse_frame, prepare, prepare_encrypted_with, EncryptionInfo, PushOutcome, Receiver,
    ENCRYPTED_HEADER_LEN, HEADER_LEN, MAGIC,
};

const PLAIN: &[u8] = b"Hello termbeam\n";
const BLOCK_SIZE: u16 = 64;
const SESSION_ID: u32 = 0x1234_5678;
const HASH_PREFIX_HEX: &str = "fb6313eb65c7e4d0";
const FRAME_0_HEX: &str = "54424d3101123456780000000000010040000000180000000ffb6313eb65c7e4d0f97b4e7328b52ffd200f79000048656c6c6f207465726d6265616d0a00000000000000000000000000000000000000000000000000000000000000000000000000000000";
const FRAME_1_HEX: &str = "54424d3101123456780000000100010040000000180000000ffb6313eb65c7e4d0f2fa92f228b52ffd200f79000048656c6c6f207465726d6265616d0a00000000000000000000000000000000000000000000000000000000000000000000000000000000";

fn render_vector() -> String {
    let sender = prepare(PLAIN, BLOCK_SIZE, SESSION_ID).unwrap();
    format!(
        concat!(
            "{{\n",
            "  \"name\": \"hello-termbeam\",\n",
            "  \"plain_hex\": \"{}\",\n",
            "  \"block_size\": {},\n",
            "  \"session_id\": {},\n",
            "  \"session_id_hex\": \"0x{:08x}\",\n",
            "  \"plain_len\": {},\n",
            "  \"compressed_len\": {},\n",
            "  \"k\": {},\n",
            "  \"hash_prefix\": \"{}\",\n",
            "  \"frame_len\": {},\n",
            "  \"frame_0_hex\": \"{}\",\n",
            "  \"frame_1_hex\": \"{}\"\n",
            "}}\n"
        ),
        hex::encode(PLAIN),
        sender.block_size(),
        sender.session_id(),
        sender.session_id(),
        sender.plain_len(),
        sender.compressed_len(),
        sender.k(),
        hex::encode(sender.hash_prefix()),
        sender.frame_len(),
        hex::encode(sender.frame(0)),
        hex::encode(sender.frame(1)),
    )
}

#[test]
fn committed_vector_matches_current_implementation() {
    let committed = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../vectors/hello-termbeam.json"
    ));
    assert_eq!(committed, render_vector());
}

#[test]
fn hello_vector_golden_fields_and_frames() {
    let sender = prepare(PLAIN, BLOCK_SIZE, SESSION_ID).unwrap();
    assert_eq!(sender.session_id(), SESSION_ID);
    assert_eq!(sender.block_size(), BLOCK_SIZE);
    assert_eq!(sender.plain_len(), 15);
    assert_eq!(sender.k(), 1);
    assert_eq!(sender.frame_len(), 101);
    assert_eq!(hex::encode(sender.hash_prefix()), HASH_PREFIX_HEX);

    assert_eq!(hex::encode(sender.frame(0)), FRAME_0_HEX);
    assert_eq!(hex::encode(sender.frame(1)), FRAME_1_HEX);

    let frame_0 = hex::decode(FRAME_0_HEX).unwrap();
    let frame_1 = hex::decode(FRAME_1_HEX).unwrap();
    assert_eq!(frame_0.len(), HEADER_LEN + usize::from(BLOCK_SIZE));

    // Header offsets, big-endian, per PROTOCOL.md.
    assert_eq!(&frame_0[0..4], &MAGIC);
    assert_eq!(frame_0[4], 0x01);
    assert_eq!(frame_0[5..9], SESSION_ID.to_be_bytes());
    assert_eq!(frame_0[9..13], 0u32.to_be_bytes());
    assert_eq!(frame_0[13..15], 1u16.to_be_bytes());
    assert_eq!(frame_0[15..17], BLOCK_SIZE.to_be_bytes());
    assert_eq!(frame_0[17..21], 24u32.to_be_bytes());
    assert_eq!(frame_0[21..25], 15u32.to_be_bytes());
    assert_eq!(&frame_0[25..33], &hex::decode(HASH_PREFIX_HEX).unwrap()[..]);

    // CRC-32/ISO-HDLC over header[0..33] then body, stored big-endian.
    let mut hasher = Hasher::new();
    hasher.update(&frame_0[..33]);
    hasher.update(&frame_0[37..]);
    let crc_0 = hasher.finalize();
    assert_eq!(crc_0, 0xf97b_4e73);
    assert_eq!(frame_0[33..37], crc_0.to_be_bytes());

    let mut hasher = Hasher::new();
    hasher.update(&frame_1[..33]);
    hasher.update(&frame_1[37..]);
    let crc_1 = hasher.finalize();
    assert_eq!(crc_1, 0xf2fa_92f2);
    assert_eq!(frame_1[33..37], crc_1.to_be_bytes());

    let parsed = parse_frame(&frame_0).unwrap();
    assert_eq!(parsed.session_id, SESSION_ID);
    assert_eq!(parsed.seq, 0);
    assert_eq!(parsed.k, 1);
    assert_eq!(parsed.block_size, BLOCK_SIZE);
    assert_eq!(parsed.compressed_len, 24);
    assert_eq!(parsed.plain_len, 15);
    assert_eq!(hex::encode(parsed.hash_prefix), HASH_PREFIX_HEX);

    let mut receiver = Receiver::new();
    assert_eq!(receiver.push(&frame_0).unwrap(), PushOutcome::Accepted);
    assert!(receiver.is_complete());
    assert_eq!(receiver.try_finish().unwrap(), Some(PLAIN.to_vec()));

    let mut receiver = Receiver::new();
    assert_eq!(receiver.push(&frame_1).unwrap(), PushOutcome::Accepted);
    assert_eq!(receiver.try_finish().unwrap(), Some(PLAIN.to_vec()));
}

fn json_string(json: &str, key: &str) -> String {
    let needle = format!("\"{key}\": \"");
    let start = json
        .find(&needle)
        .unwrap_or_else(|| panic!("missing {key}"))
        + needle.len();
    let end = json[start..]
        .find('"')
        .unwrap_or_else(|| panic!("unterminated {key}"));
    json[start..start + end].to_string()
}

fn json_u64(json: &str, key: &str) -> u64 {
    let needle = format!("\"{key}\": ");
    let start = json
        .find(&needle)
        .unwrap_or_else(|| panic!("missing {key}"))
        + needle.len();
    let rest = &json[start..];
    let end = rest
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(rest.len());
    rest[..end]
        .parse()
        .unwrap_or_else(|_| panic!("invalid {key}"))
}

fn json_string_array(json: &str, key: &str) -> Vec<String> {
    let needle = format!("\"{key}\": [");
    let start = json
        .find(&needle)
        .unwrap_or_else(|| panic!("missing {key}"))
        + needle.len();
    let end = json[start..]
        .find(']')
        .unwrap_or_else(|| panic!("unterminated {key}"))
        + start;
    let mut rest = &json[start..end];
    let mut out = Vec::new();
    while let Some(open) = rest.find('"') {
        rest = &rest[open + 1..];
        let close = rest.find('"').expect("closed string");
        out.push(rest[..close].to_string());
        rest = &rest[close + 1..];
    }
    out
}

fn decode_fixed<const N: usize>(hex_str: &str) -> [u8; N] {
    let bytes = hex::decode(hex_str).unwrap();
    bytes
        .try_into()
        .unwrap_or_else(|_| panic!("expected {N} bytes"))
}

fn encrypted_info_from_vector(json: &str) -> EncryptionInfo {
    EncryptionInfo {
        iterations: json_u64(json, "kdf_iterations") as u32,
        salt: decode_fixed(&json_string(json, "salt_hex")),
        nonce: decode_fixed(&json_string(json, "nonce_hex")),
    }
}

#[test]
fn hello_encrypted_vector_decodes_parses_and_decrypts() {
    let json = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../vectors/hello-termbeam-encrypted.json"
    ));
    let plain = hex::decode(json_string(json, "plain_hex")).unwrap();
    let password = json_string(json, "password");
    let block_size = json_u64(json, "block_size") as u16;
    let session_id = json_u64(json, "session_id") as u32;
    let plain_len = json_u64(json, "plain_len") as u32;
    let compressed_len = json_u64(json, "compressed_len") as u32;
    let stored_len = json_u64(json, "stored_len") as usize;
    let k = json_u64(json, "k") as u16;
    let hash_prefix = json_string(json, "hash_prefix");
    let header_len = json_u64(json, "header_len") as usize;
    let frame_len = json_u64(json, "frame_len") as usize;
    let info = encrypted_info_from_vector(json);
    let frame_0 = hex::decode(json_string(json, "frame_0_hex")).unwrap();
    let frame_1 = hex::decode(json_string(json, "frame_1_hex")).unwrap();

    assert_eq!(header_len, ENCRYPTED_HEADER_LEN);
    assert_eq!(frame_len, header_len + usize::from(block_size));
    assert_eq!(frame_0.len(), frame_len);
    assert_eq!(frame_1.len(), frame_len);
    assert_eq!(stored_len, compressed_len as usize + termbeam_core::TAG_LEN);
    assert_eq!(k, stored_len.div_ceil(usize::from(block_size)) as u16);

    for (seq, frame) in [(0u32, &frame_0), (1u32, &frame_1)] {
        let parsed = parse_frame(frame).unwrap();
        assert_eq!(parsed.session_id, session_id);
        assert_eq!(parsed.seq, seq);
        assert_eq!(parsed.k, k);
        assert_eq!(parsed.block_size, block_size);
        assert_eq!(parsed.compressed_len, compressed_len);
        assert_eq!(parsed.plain_len, plain_len);
        assert_eq!(hex::encode(parsed.hash_prefix), hash_prefix);
        assert_eq!(parsed.encryption, Some(info));
        assert_eq!(parsed.stored_len(), stored_len);
    }

    // Deterministic sender with the vector's fixed parameters reproduces the
    // committed frames byte for byte.
    let sender =
        prepare_encrypted_with(&plain, block_size, session_id, password.as_bytes(), info).unwrap();
    assert_eq!(hex::encode(sender.frame(0)), hex::encode(&frame_0));
    assert_eq!(hex::encode(sender.frame(1)), hex::encode(&frame_1));

    // Either frame alone completes the k=1 transfer and decrypts the payload.
    let mut receiver = Receiver::new();
    receiver.set_password(Some(password.as_bytes()));
    assert_eq!(receiver.push(&frame_1).unwrap(), PushOutcome::Accepted);
    assert!(receiver.is_complete());
    assert_eq!(receiver.try_finish().unwrap(), Some(plain));
    let progress = receiver.progress();
    assert_eq!(receiver.push(&frame_0).unwrap(), PushOutcome::Duplicate);
    assert_eq!(receiver.progress(), progress);
}

#[test]
fn fountain_encrypted_vector_recovers_payload_after_loss_and_reorder() {
    let json = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../vectors/fountain-termbeam-encrypted.json"
    ));
    let plain = hex::decode(json_string(json, "plain_hex")).unwrap();
    let password = json_string(json, "password");
    let block_size = json_u64(json, "block_size") as u16;
    let session_id = json_u64(json, "session_id") as u32;
    let plain_len = json_u64(json, "plain_len") as u32;
    let compressed_len = json_u64(json, "compressed_len") as u32;
    let stored_len = json_u64(json, "stored_len") as usize;
    let k = json_u64(json, "k") as u16;
    let hash_prefix = json_string(json, "hash_prefix");
    let header_len = json_u64(json, "header_len") as usize;
    let frame_len = json_u64(json, "frame_len") as usize;
    let info = encrypted_info_from_vector(json);
    let frames: Vec<Vec<u8>> = json_string_array(json, "frames_hex")
        .into_iter()
        .map(|frame| hex::decode(frame).unwrap())
        .collect();

    assert_eq!(header_len, ENCRYPTED_HEADER_LEN);
    assert_eq!(frame_len, header_len + usize::from(block_size));
    assert_eq!(stored_len, compressed_len as usize + termbeam_core::TAG_LEN);
    assert_eq!(k, stored_len.div_ceil(usize::from(block_size)) as u16);
    assert_eq!(frames.len(), usize::from(k) * 2 + 4);

    for (seq, frame) in frames.iter().enumerate() {
        assert_eq!(frame.len(), frame_len);
        let parsed = parse_frame(frame).unwrap();
        assert_eq!(parsed.session_id, session_id);
        assert_eq!(parsed.seq, seq as u32);
        assert_eq!(parsed.k, k);
        assert_eq!(parsed.block_size, block_size);
        assert_eq!(parsed.compressed_len, compressed_len);
        assert_eq!(parsed.plain_len, plain_len);
        assert_eq!(hex::encode(parsed.hash_prefix), hash_prefix);
        assert_eq!(parsed.encryption, Some(info));
    }

    // Drop the first two systematic blocks (seq 0 and 2) and feed the rest in
    // reverse order so recovery relies on the fountain equations.
    let mut receiver = Receiver::new();
    receiver.set_password(Some(password.as_bytes()));
    let mut accepted = 0u32;
    for frame in frames.iter().rev() {
        let seq = parse_frame(frame).unwrap().seq;
        if seq == 0 || seq == 2 {
            continue;
        }
        let was_complete = receiver.is_complete();
        let outcome = receiver.push(frame).unwrap();
        if was_complete {
            assert_eq!(outcome, PushOutcome::Duplicate);
        } else {
            assert_eq!(outcome, PushOutcome::Accepted);
            accepted += 1;
        }
    }
    assert!(receiver.is_complete());
    assert_eq!(receiver.progress().frames_seen, accepted);
    assert_eq!(receiver.try_finish().unwrap(), Some(plain));
}
