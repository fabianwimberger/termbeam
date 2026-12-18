//! Regenerate `vectors/hello-termbeam.json` from the public protocol API.
//!
//! Usage: `cargo run -p termbeam-core --example generate-vectors [path]`

use std::fs;
use std::path::PathBuf;

use termbeam_core::{prepare, prepare_encrypted_with, EncryptionInfo};

const PLAIN: &[u8] = b"Hello termbeam\n";
const BLOCK_SIZE: u16 = 64;
const SESSION_ID: u32 = 0x1234_5678;
const PASSWORD: &[u8] = b"vector-pass";
const KDF_ITERATIONS: u32 = 100_000;
const SALT: [u8; 16] = [
    0x00, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0a, 0x0b, 0x0c, 0x0d, 0x0e, 0x0f,
];
const NONCE: [u8; 12] = [
    0xa0, 0xa1, 0xa2, 0xa3, 0xa4, 0xa5, 0xa6, 0xa7, 0xa8, 0xa9, 0xaa, 0xab,
];

fn render_vector() -> String {
    let sender = prepare(PLAIN, BLOCK_SIZE, SESSION_ID).expect("prepare deterministic vector");
    let frame_0 = hex::encode(sender.frame(0));
    let frame_1 = hex::encode(sender.frame(1));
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
        frame_0,
        frame_1,
    )
}

fn render_encrypted_vector() -> String {
    let info = EncryptionInfo {
        iterations: KDF_ITERATIONS,
        salt: SALT,
        nonce: NONCE,
    };
    let sender = prepare_encrypted_with(PLAIN, BLOCK_SIZE, SESSION_ID, PASSWORD, info)
        .expect("prepare encrypted deterministic vector");
    format!(
        concat!(
            "{{\n",
            "  \"name\": \"hello-termbeam-encrypted\",\n",
            "  \"plain_hex\": \"{}\",\n",
            "  \"password\": \"vector-pass\",\n",
            "  \"block_size\": {},\n",
            "  \"session_id\": {},\n",
            "  \"session_id_hex\": \"0x{:08x}\",\n",
            "  \"plain_len\": {},\n",
            "  \"compressed_len\": {},\n",
            "  \"stored_len\": {},\n",
            "  \"k\": {},\n",
            "  \"hash_prefix\": \"{}\",\n",
            "  \"header_len\": {},\n",
            "  \"kdf_iterations\": {},\n",
            "  \"salt_hex\": \"{}\",\n",
            "  \"nonce_hex\": \"{}\",\n",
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
        sender.stored_len(),
        sender.k(),
        hex::encode(sender.hash_prefix()),
        sender.header_len(),
        KDF_ITERATIONS,
        hex::encode(SALT),
        hex::encode(NONCE),
        sender.frame_len(),
        hex::encode(sender.frame(0)),
        hex::encode(sender.frame(1)),
    )
}

fn render_fountain_vector() -> String {
    let plain: Vec<u8> = (0..600u32).map(|i| ((i * 73 + 19) % 256) as u8).collect();
    let info = EncryptionInfo {
        iterations: KDF_ITERATIONS,
        salt: [
            0x10, 0x11, 0x12, 0x13, 0x14, 0x15, 0x16, 0x17, 0x18, 0x19, 0x1a, 0x1b, 0x1c, 0x1d,
            0x1e, 0x1f,
        ],
        nonce: [
            0xb0, 0xb1, 0xb2, 0xb3, 0xb4, 0xb5, 0xb6, 0xb7, 0xb8, 0xb9, 0xba, 0xbb,
        ],
    };
    let sender = prepare_encrypted_with(&plain, 64, 0x0bad_c0de, b"fountain-pass", info)
        .expect("prepare encrypted fountain vector");
    let frame_count = u32::from(sender.k()) * 2 + 4;
    let frames: Vec<String> = (0..frame_count)
        .map(|seq| format!("\"{}\"", hex::encode(sender.frame(seq))))
        .collect();
    format!(
        concat!(
            "{{\n",
            "  \"name\": \"fountain-termbeam-encrypted\",\n",
            "  \"plain_hex\": \"{}\",\n",
            "  \"password\": \"fountain-pass\",\n",
            "  \"block_size\": {},\n",
            "  \"session_id\": {},\n",
            "  \"session_id_hex\": \"0x{:08x}\",\n",
            "  \"plain_len\": {},\n",
            "  \"compressed_len\": {},\n",
            "  \"stored_len\": {},\n",
            "  \"k\": {},\n",
            "  \"hash_prefix\": \"{}\",\n",
            "  \"header_len\": {},\n",
            "  \"kdf_iterations\": {},\n",
            "  \"salt_hex\": \"{}\",\n",
            "  \"nonce_hex\": \"{}\",\n",
            "  \"frame_len\": {},\n",
            "  \"frames_hex\": [\n    {}\n  ]\n",
            "}}\n"
        ),
        hex::encode(&plain),
        sender.block_size(),
        sender.session_id(),
        sender.session_id(),
        sender.plain_len(),
        sender.compressed_len(),
        sender.stored_len(),
        sender.k(),
        hex::encode(sender.hash_prefix()),
        sender.header_len(),
        KDF_ITERATIONS,
        hex::encode(info.salt),
        hex::encode(info.nonce),
        sender.frame_len(),
        frames.join(",\n    "),
    )
}

fn main() {
    let path = std::env::args().nth(1).map(PathBuf::from);
    let base_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../vectors");
    let path = path.unwrap_or_else(|| base_dir.join("hello-termbeam.json"));
    let rendered = render_vector();
    fs::write(&path, &rendered)
        .unwrap_or_else(|e| panic!("failed to write {}: {e}", path.display()));
    println!("wrote {}", path.display());

    let encrypted_path = path
        .parent()
        .unwrap_or_else(|| std::path::Path::new("."))
        .join("hello-termbeam-encrypted.json");
    fs::write(&encrypted_path, render_encrypted_vector())
        .unwrap_or_else(|e| panic!("failed to write {}: {e}", encrypted_path.display()));
    println!("wrote {}", encrypted_path.display());

    let fountain_path = path
        .parent()
        .unwrap_or_else(|| std::path::Path::new("."))
        .join("fountain-termbeam-encrypted.json");
    fs::write(&fountain_path, render_fountain_vector())
        .unwrap_or_else(|e| panic!("failed to write {}: {e}", fountain_path.display()));
    println!("wrote {}", fountain_path.display());
}
