//! Headless end-to-end test of the terminal renderer through screen-capture
//! like images: frames are rendered with `termbeam::render_rows` and rasterized
//! to grayscale PNGs with a desktop border and title bar, then decoded with
//! the PC decoder (library and CLI).

use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::Duration;

use image::{GrayImage, ImageFormat, Luma};
use termbeam::{
    auto_symbol, encode_symbol, render_rows, symbol_capacity, RenderMode, Symbology, HEADER_LEN,
};
use termbeam_core::{prepare, PushOutcome, Receiver};

const COLS: u16 = 100;
const ROWS: u16 = 32;
const CELL_W: usize = 8;
const CELL_H: usize = 16;
const SCREEN_PAD: usize = 24;
const TITLE_BAR: usize = 24;

static NEXT_DIR: AtomicU64 = AtomicU64::new(0);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(tag: &str) -> Self {
        let id = NEXT_DIR.fetch_add(1, Ordering::SeqCst);
        let path = std::env::temp_dir().join(format!(
            "termbeam-screen-test-{}-{tag}-{id}",
            std::process::id()
        ));
        fs::create_dir_all(&path).unwrap();
        Self { path }
    }

    fn join(&self, name: &str) -> PathBuf {
        self.path.join(name)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn sample_plain() -> Vec<u8> {
    let mut text = String::new();
    for i in 0..8 {
        text.push_str(&format!(
            "termbeam screen capture test {i:02}: the quick brown fox jumps over the lazy dog 0123456789\n"
        ));
    }
    text.into_bytes()
}

/// Rasterizes already-rendered terminal rows into a screenshot-like grayscale
/// image: gray desktop, a dark title bar and a white terminal area.
fn rasterize_screen(lines: &[String]) -> Vec<u8> {
    assert_eq!(lines.len(), ROWS as usize);
    let term_w = COLS as usize * CELL_W;
    let term_h = ROWS as usize * CELL_H;
    let img_w = term_w + 2 * SCREEN_PAD;
    let img_h = term_h + 2 * SCREEN_PAD + TITLE_BAR;
    let mut image = GrayImage::from_pixel(img_w as u32, img_h as u32, Luma([88]));

    // Window title bar.
    for y in SCREEN_PAD..SCREEN_PAD + TITLE_BAR {
        for x in SCREEN_PAD..SCREEN_PAD + term_w {
            image.put_pixel(x as u32, y as u32, Luma([42]));
        }
    }

    // White terminal background.
    let term_top = SCREEN_PAD + TITLE_BAR;
    for y in term_top..term_top + term_h {
        for x in SCREEN_PAD..SCREEN_PAD + term_w {
            image.put_pixel(x as u32, y as u32, Luma([252]));
        }
    }

    // Paint half-block glyph cells: top and bottom sub-cells are separate
    // module pixels, exactly as a terminal font would draw them.
    for (row, line) in lines.iter().enumerate() {
        let chars: Vec<char> = line.chars().collect();
        assert_eq!(chars.len(), COLS as usize);
        for (col, ch) in chars.into_iter().enumerate() {
            let (top, bottom) = match ch {
                ' ' => (false, false),
                '▀' => (true, false),
                '▄' => (false, true),
                '█' => (true, true),
                other => panic!("unexpected renderer glyph {other:?}"),
            };
            let x0 = SCREEN_PAD + col * CELL_W;
            let y0 = term_top + row * CELL_H;
            for (dark, y_start) in [(top, y0), (bottom, y0 + CELL_H / 2)] {
                if dark {
                    for y in y_start..y_start + CELL_H / 2 {
                        for x in x0..x0 + CELL_W {
                            image.put_pixel(x as u32, y as u32, Luma([0]));
                        }
                    }
                }
            }
        }
    }

    let mut cursor = Cursor::new(Vec::new());
    image
        .write_to(&mut cursor, ImageFormat::Png)
        .expect("encode PNG");
    cursor.into_inner()
}

fn screen_frames(plain: &[u8], symbology: Symbology) -> (Vec<u8>, Vec<Vec<u8>>) {
    let size = auto_symbol(COLS, ROWS, 1, symbology).expect("auto symbol fits");
    let capacity = symbol_capacity(symbology, size).expect("valid symbol");
    let block_size = u16::try_from(capacity - HEADER_LEN).expect("block size");
    let sender = prepare(plain, block_size, 0x2468_ace1).expect("prepare");
    assert!(sender.k() >= 2, "test transfer needs at least two blocks");

    let mut screens = Vec::new();
    for seq in 0..2 * u32::from(sender.k()) {
        let frame = sender.frame(seq);
        let matrix = encode_symbol(&frame, symbology, size).expect("encode symbol");
        let lines = render_rows(&matrix, symbology, COLS, ROWS, RenderMode::HalfBlock, 1)
            .expect("render rows");
        screens.push(rasterize_screen(&lines));
    }
    (plain.to_vec(), screens)
}

fn decode_screens(plain: &[u8], screens: &[Vec<u8>]) {
    let mut receiver = Receiver::new();
    for png in screens {
        let payloads = termbeam_decode::decode_image_bytes(png).expect("decode image");
        assert!(!payloads.is_empty(), "screen must contain a readable code");
        for payload in payloads {
            let _ = receiver.push(&payload);
        }
    }
    assert!(
        receiver.is_complete(),
        "all systematic frames were provided"
    );
    let result = receiver
        .try_finish()
        .expect("finish succeeds")
        .expect("transfer complete");
    assert_eq!(result, plain);
}

#[test]
fn aztec_terminal_screen_roundtrip() {
    let plain = sample_plain();
    let (plain, screens) = screen_frames(&plain, Symbology::Aztec);
    decode_screens(&plain, &screens);
}

#[test]
fn qr_terminal_screen_roundtrip() {
    let plain = sample_plain();
    let (plain, screens) = screen_frames(&plain, Symbology::Qr);
    decode_screens(&plain, &screens);
    // Sanity check that the renderer path was not bypassed: decoded payloads
    // must come from the actual screen PNGs.
    let mut accepted = 0;
    let mut receiver = Receiver::new();
    for png in &screens {
        for payload in termbeam_decode::decode_image_bytes(png).unwrap() {
            if receiver.push(&payload) == Ok(PushOutcome::Accepted) {
                accepted += 1;
            }
        }
    }
    assert!(accepted >= 2);
}

#[test]
fn cli_decodes_terminal_screens_to_file() {
    let dir = TempDir::new("cli-screens");
    let plain = sample_plain();
    let (plain, screens) = screen_frames(&plain, Symbology::Aztec);
    let mut paths = Vec::new();
    for (index, png) in screens.iter().enumerate() {
        let path = dir.join(&format!("screen-{index:02}.png"));
        fs::write(&path, png).unwrap();
        paths.push(path);
    }
    let output_path = dir.join("recovered.bin");
    let mut command = Command::new(env!("CARGO_BIN_EXE_termbeam-decode"));
    command
        .args(["-o", path_str(&output_path)])
        .args(&paths)
        .stdin(Stdio::null());
    let output = command.output().expect("run termbeam-decode");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "stderr: {stderr}");
    assert_eq!(fs::read(&output_path).unwrap(), plain);
}

#[test]
fn cli_watches_overwritten_terminal_screens() {
    let dir = TempDir::new("cli-watch-screens");
    let plain = sample_plain();
    let (plain, screens) = screen_frames(&plain, Symbology::Aztec);
    let watch_path = dir.join("current-screen.png");
    let output_path = dir.join("watched.bin");

    let child = Command::new(env!("CARGO_BIN_EXE_termbeam-decode"))
        .args([
            "--watch",
            path_str(&watch_path),
            "-o",
            path_str(&output_path),
            "--timeout",
            "5",
            "--poll-ms",
            "10",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn termbeam-decode");

    thread::sleep(Duration::from_millis(100));
    for (index, png) in screens.iter().enumerate() {
        let tmp = dir.join(&format!("next-{index:02}.png"));
        fs::write(&tmp, png).unwrap();
        fs::rename(&tmp, &watch_path).unwrap();
        thread::sleep(Duration::from_millis(60));
    }

    let output = child.wait_with_output().expect("wait for decoder");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "stderr: {stderr}");
    assert_eq!(fs::read(&output_path).unwrap(), plain);
}

fn path_str(path: &Path) -> &str {
    path.to_str().expect("UTF-8 temp path")
}
