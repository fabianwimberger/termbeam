//! PC-side decoder for termbeam screen captures.
//!
//! Decodes Aztec and QR symbols from image bytes or raw RGB24 frames and
//! returns the raw symbol payload bytes. Frame reassembly, verification and
//! decompression are handled by [`termbeam_core::Receiver`].

use std::collections::HashSet;
use std::fmt;

use rxing::{
    common::HybridBinarizer,
    multi::{GenericMultipleBarcodeReader, MultipleBarcodeReader},
    BarcodeFormat, BinaryBitmap, DecodeHints, Luma8Source, MultiFormatReader, RXingResult,
    RXingResultMetadataType, RXingResultMetadataValue,
};

/// Errors returned by the frame decoder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// The input bytes could not be decoded as an image.
    Image(String),
    /// Width or height is zero or overflows the addressable buffer size.
    InvalidDimensions { width: u32, height: u32 },
    /// A raw RGB24 buffer does not have exactly `width * height * 3` bytes.
    RawLengthMismatch { expected: usize, actual: usize },
    /// The luminance source rejected the frame dimensions or buffer length.
    Luminance(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Image(message) => write!(f, "failed to decode image: {message}"),
            Error::InvalidDimensions { width, height } => {
                write!(f, "invalid frame dimensions {width}x{height}")
            }
            Error::RawLengthMismatch { expected, actual } => write!(
                f,
                "raw RGB24 buffer has {actual} bytes, expected {expected} (width * height * 3)"
            ),
            Error::Luminance(message) => {
                write!(f, "failed to prepare frame for decoding: {message}")
            }
        }
    }
}

impl std::error::Error for Error {}

/// Decodes all Aztec and QR barcodes in encoded image bytes (PNG or JPEG) and
/// returns their raw payload bytes in order.
///
/// Returns `Ok(empty)` when the image is valid but contains no readable
/// barcode. Invalid image data returns [`Error::Image`].
pub fn decode_image_bytes(bytes: &[u8]) -> Result<Vec<Vec<u8>>, Error> {
    let image = image::load_from_memory(bytes).map_err(|err| Error::Image(err.to_string()))?;
    let luma = image.to_luma8();
    decode_luma(luma.width(), luma.height(), luma.as_raw())
}

/// Decodes all Aztec and QR barcodes in a raw RGB24 frame.
///
/// `rgb` must contain exactly `width * height * 3` bytes (row-major, red,
/// green, blue). Returns `Ok(empty)` when no barcode is readable.
pub fn decode_rgb24(width: u32, height: u32, rgb: &[u8]) -> Result<Vec<Vec<u8>>, Error> {
    if width == 0 || height == 0 {
        return Err(Error::InvalidDimensions { width, height });
    }
    let expected = (width as usize)
        .checked_mul(height as usize)
        .and_then(|pixels| pixels.checked_mul(3))
        .ok_or(Error::InvalidDimensions { width, height })?;
    if rgb.len() != expected {
        return Err(Error::RawLengthMismatch {
            expected,
            actual: rgb.len(),
        });
    }

    let mut luma = Vec::with_capacity(expected / 3);
    for pixel in rgb.as_chunks::<3>().0 {
        // Same integer coefficients as image::rgb_to_luma.
        let value = (2126u32 * u32::from(pixel[0])
            + 7152u32 * u32::from(pixel[1])
            + 722u32 * u32::from(pixel[2]))
            / 10_000;
        luma.push(value as u8);
    }
    decode_luma(width, height, &luma)
}

/// Small images (for example a symbol rendered at one pixel per module) are
/// upscaled before decoding; rxing's detectors mis-sample very small modules.
const SMALL_IMAGE_PIXELS: usize = 100_000;
const SMALL_IMAGE_SCALE: u32 = 2;

fn decode_luma(width: u32, height: u32, luma: &[u8]) -> Result<Vec<Vec<u8>>, Error> {
    if width == 0 || height == 0 {
        return Err(Error::InvalidDimensions { width, height });
    }
    let pixels = (width as usize)
        .checked_mul(height as usize)
        .ok_or(Error::InvalidDimensions { width, height })?;
    if pixels != luma.len() {
        return Err(Error::Luminance(format!(
            "luma buffer has {} bytes, expected {pixels}",
            luma.len()
        )));
    }

    if pixels <= SMALL_IMAGE_PIXELS {
        let (scaled_width, scaled_height, scaled) =
            upscale_luma(luma, width, height, SMALL_IMAGE_SCALE);
        let payloads = decode_luma_scaled(scaled_width, scaled_height, &scaled)?;
        if !payloads.is_empty() {
            return Ok(payloads);
        }
    }
    decode_luma_scaled(width, height, luma)
}

fn upscale_luma(luma: &[u8], width: u32, height: u32, factor: u32) -> (u32, u32, Vec<u8>) {
    let width = width as usize;
    let height = height as usize;
    let factor = factor as usize;
    let scaled_width = width * factor;
    let scaled_height = height * factor;
    let mut scaled = vec![0u8; scaled_width * scaled_height];
    for y in 0..height {
        let source_row = &luma[y * width..(y + 1) * width];
        for dy in 0..factor {
            let row_start = (y * factor + dy) * scaled_width;
            let target_row = &mut scaled[row_start..row_start + scaled_width];
            for x in 0..width {
                target_row[x * factor..(x + 1) * factor].fill(source_row[x]);
            }
        }
    }
    (scaled_width as u32, scaled_height as u32, scaled)
}

fn decode_luma_scaled(width: u32, height: u32, luma: &[u8]) -> Result<Vec<Vec<u8>>, Error> {
    let source = Luma8Source::new_with_slice(luma, width, height)
        .map_err(|err| Error::Luminance(err.to_string()))?;
    let mut bitmap = BinaryBitmap::new(HybridBinarizer::new(source));

    let hints = DecodeHints {
        TryHarder: Some(true),
        CharacterSet: Some("ISO-8859-1".to_string()),
        PossibleFormats: Some(HashSet::from([
            BarcodeFormat::AZTEC,
            BarcodeFormat::QR_CODE,
        ])),
        ..Default::default()
    };

    let mut scanner = GenericMultipleBarcodeReader::new(MultiFormatReader::default());
    let results = match scanner.decode_multiple_with_hints(&mut bitmap, &hints) {
        Ok(results) => results,
        Err(_) => return Ok(Vec::new()),
    };

    let mut payloads = Vec::new();
    for result in results {
        if let Some(payload) = result_payload(&result) {
            if !payload.is_empty() {
                payloads.push(payload);
            }
        }
    }
    Ok(payloads)
}

fn result_payload(result: &RXingResult) -> Option<Vec<u8>> {
    match result.getBarcodeFormat() {
        BarcodeFormat::QR_CODE => {
            // The QRCodeReader path exposes each byte-mode segment verbatim.
            if let Some(RXingResultMetadataValue::ByteSegments(segments)) = result
                .getRXingResultMetadata()
                .get(&RXingResultMetadataType::BYTE_SEGMENTS)
            {
                let total: usize = segments.iter().map(Vec::len).sum();
                if total > 0 {
                    let mut bytes = Vec::with_capacity(total);
                    for segment in segments {
                        bytes.extend_from_slice(segment);
                    }
                    return Some(bytes);
                }
            }
            // The cpp-port QrReader path stores the raw decoded segment bytes in
            // getRawBytes(). The legacy QRCodeReader path stores codewords there,
            // but sets BYTE_SEGMENTS above.
            let raw = result.getRawBytes();
            if !raw.is_empty() {
                return Some(raw.to_vec());
            }
            latin1_bytes(result.getText())
        }
        BarcodeFormat::AZTEC => {
            // rxing 0.9.4 exposes the corrected codeword bit stream in
            // getRawBytes() for Aztec, not the payload. getText() is the decoded
            // bytes mapped through ISO-8859-1, which preserves 0x00..=0xFF.
            latin1_bytes(result.getText())
        }
        _ => None,
    }
}

fn latin1_bytes(text: &str) -> Option<Vec<u8>> {
    let mut bytes = Vec::with_capacity(text.len());
    for ch in text.chars() {
        let code = ch as u32;
        if code > 0xFF {
            return None;
        }
        bytes.push(code as u8);
    }
    if bytes.is_empty() {
        None
    } else {
        Some(bytes)
    }
}
