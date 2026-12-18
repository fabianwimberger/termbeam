#![allow(dead_code)]

use std::io::Cursor;

use image::{GrayImage, ImageFormat, Luma};
use termbeam::{encode_symbol, pad_symbol, Matrix, Symbology};
use termbeam_core::{prepare, Sender};

pub const SYMBOL_SIZE: u16 = 45;
pub const MODULE_SCALE: u32 = 4;
pub const BORDER_MODULES: u32 = 2;

pub fn text_plain() -> Vec<u8> {
    b"termbeam decoder roundtrip payload: the quick brown fox jumps over the lazy dog\n"
        .iter()
        .copied()
        .cycle()
        .take(120)
        .collect()
}

pub fn binary_plain() -> Vec<u8> {
    let mut bytes = Vec::with_capacity(64);
    for i in 0..64u32 {
        bytes.push([0x00, 0x01, 0x7f, 0x80, 0xfe, 0xff, 0xc3, 0x28][i as usize % 8] ^ (i as u8));
    }
    assert!(std::str::from_utf8(&bytes).is_err());
    bytes
}

pub fn sender(plain: &[u8], block_size: u16, session: u32) -> Sender {
    prepare(plain, block_size, session).expect("prepare transfer")
}

pub fn frame_png(
    frame: &[u8],
    symbology: Symbology,
    size: u16,
    scale: u32,
    border_modules: u32,
) -> Vec<u8> {
    let matrix = encode_symbol(frame, symbology, size).expect("encode symbol");
    matrix_png(&matrix, symbology, scale, border_modules)
}

pub fn matrix_png(
    matrix: &Matrix,
    symbology: Symbology,
    scale: u32,
    border_modules: u32,
) -> Vec<u8> {
    let padded = pad_symbol(matrix, symbology);
    let side = padded.width as u32 * scale + 2 * border_modules * scale;
    let offset = border_modules * scale;
    let mut image = GrayImage::from_pixel(side, side, Luma([255]));
    for y in 0..padded.height {
        for x in 0..padded.width {
            if padded.get(x, y) {
                for dy in 0..scale {
                    for dx in 0..scale {
                        let px = offset + x as u32 * scale + dx;
                        let py = offset + y as u32 * scale + dy;
                        image.put_pixel(px, py, Luma([0]));
                    }
                }
            }
        }
    }
    let mut cursor = Cursor::new(Vec::new());
    image::DynamicImage::ImageLuma8(image)
        .write_to(&mut cursor, ImageFormat::Png)
        .expect("encode PNG");
    cursor.into_inner()
}

pub fn rgb24_frame(
    matrix: &Matrix,
    symbology: Symbology,
    scale: u32,
    border_modules: u32,
) -> (u32, u32, Vec<u8>) {
    let padded = pad_symbol(matrix, symbology);
    let side = padded.width as u32 * scale + 2 * border_modules * scale;
    let offset = border_modules * scale;
    let mut rgb = vec![255u8; (side as usize) * (side as usize) * 3];
    for y in 0..padded.height {
        for x in 0..padded.width {
            if padded.get(x, y) {
                for dy in 0..scale {
                    for dx in 0..scale {
                        let px = offset + x as u32 * scale + dx;
                        let py = offset + y as u32 * scale + dy;
                        let start = ((py * side + px) as usize) * 3;
                        rgb[start..start + 3].fill(0);
                    }
                }
            }
        }
    }
    (side, side, rgb)
}

pub fn systematic_pngs(
    sender: &Sender,
    symbology: Symbology,
    size: u16,
    scale: u32,
    border_modules: u32,
) -> Vec<Vec<u8>> {
    let k = u32::from(sender.k());
    (0..k)
        .map(|block| sender.frame(block * 2))
        .map(|frame| frame_png(&frame, symbology, size, scale, border_modules))
        .collect()
}

pub fn systematic_frames(sender: &Sender) -> Vec<Vec<u8>> {
    let k = u32::from(sender.k());
    (0..k).map(|block| sender.frame(block * 2)).collect()
}
