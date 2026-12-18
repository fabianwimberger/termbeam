mod common;

use std::io::Cursor;

use common::{
    binary_plain, frame_png, rgb24_frame, sender, systematic_pngs, text_plain, BORDER_MODULES,
    MODULE_SCALE, SYMBOL_SIZE,
};
use termbeam::{encode_symbol, Symbology};
use termbeam_core::{PushOutcome, Receiver};
use termbeam_decode::{decode_image_bytes, decode_rgb24, Error};

fn roundtrip_pngs(plain: &[u8], symbology: Symbology, block_size: u16, session: u32) {
    let sender = sender(plain, block_size, session);
    let frames = common::systematic_frames(&sender);
    let pngs = systematic_pngs(
        &sender,
        symbology,
        SYMBOL_SIZE,
        MODULE_SCALE,
        BORDER_MODULES,
    );
    assert_eq!(pngs.len(), frames.len());

    let mut receiver = Receiver::new();
    for (index, (frame, png)) in frames.iter().zip(&pngs).enumerate() {
        let payloads = decode_image_bytes(png)
            .unwrap_or_else(|err| panic!("decode {symbology} image {index}: {err}"));
        assert_eq!(
            payloads.len(),
            1,
            "expected exactly one barcode payload in {symbology} image {index}, got {}",
            payloads.len()
        );
        assert_eq!(
            &payloads[0], frame,
            "{symbology} payload mismatch at frame index {index}"
        );
        assert_eq!(
            receiver.push(&payloads[0]).expect("receiver push"),
            PushOutcome::Accepted
        );
    }
    assert!(receiver.is_complete(), "{symbology} receiver must complete");
    let recovered = receiver
        .try_finish()
        .expect("finish")
        .expect("plain payload");
    assert_eq!(&recovered, plain, "{symbology} recovered plain mismatch");
}

#[test]
fn aztec_text_roundtrip_through_png() {
    let plain = text_plain();
    assert!(sender(&plain, 32, 0x1234_5678).k() >= 2);
    roundtrip_pngs(&plain, Symbology::Aztec, 32, 0x1234_5678);
}

#[test]
fn qr_text_roundtrip_through_png() {
    let plain = text_plain();
    roundtrip_pngs(&plain, Symbology::Qr, 32, 0x2345_6789);
}

#[test]
fn aztec_binary_non_utf8_roundtrip_through_png() {
    let plain = binary_plain();
    roundtrip_pngs(&plain, Symbology::Aztec, 48, 0x3456_789a);
}

#[test]
fn qr_binary_non_utf8_roundtrip_through_png() {
    let plain = binary_plain();
    roundtrip_pngs(&plain, Symbology::Qr, 48, 0x4567_89ab);
}

#[test]
fn aztec_without_quiet_zone_decodes() {
    let plain = b"tight aztec symbol";
    let sender = sender(plain, 32, 0x5678_9abc);
    let frame = sender.frame(0);
    let png = frame_png(&frame, Symbology::Aztec, SYMBOL_SIZE, MODULE_SCALE, 0);
    let payloads = decode_image_bytes(&png).expect("decode tight aztec");
    assert_eq!(payloads, vec![frame]);
}

#[test]
fn decode_rgb24_accepts_rendered_frames() {
    for (symbology, session) in [
        (Symbology::Aztec, 0x6789_abcd),
        (Symbology::Qr, 0x789a_bcde),
    ] {
        let sender = sender(b"rgb24 frame payload", 32, session);
        let frame = sender.frame(0);
        let matrix = encode_symbol(&frame, symbology, SYMBOL_SIZE).expect("encode");
        let (width, height, rgb) = rgb24_frame(&matrix, symbology, MODULE_SCALE, BORDER_MODULES);
        let payloads = decode_rgb24(width, height, &rgb)
            .unwrap_or_else(|err| panic!("decode {symbology}: {err}"));
        assert_eq!(payloads, vec![frame], "{symbology} rgb24 payload");
    }
}

#[test]
fn one_pixel_modules_decode() {
    for (symbology, border) in [(Symbology::Aztec, 0u32), (Symbology::Qr, BORDER_MODULES)] {
        let sender = sender(b"small module symbol", 32, 0x91a2_b3c4);
        let frame = sender.frame(0);
        let png = frame_png(&frame, symbology, SYMBOL_SIZE, 1, border);
        let payloads =
            decode_image_bytes(&png).unwrap_or_else(|err| panic!("decode {symbology}: {err}"));
        assert_eq!(payloads, vec![frame], "{symbology} one-pixel modules");
    }
}

#[test]
fn jpeg_image_decodes() {
    let sender = sender(b"jpeg image payload", 32, 0xa1b2_c3d4);
    let frame = sender.frame(0);
    let png = frame_png(
        &frame,
        Symbology::Aztec,
        SYMBOL_SIZE,
        MODULE_SCALE,
        BORDER_MODULES,
    );
    let image = image::load_from_memory(&png).unwrap();
    let mut cursor = Cursor::new(Vec::new());
    image
        .write_to(&mut cursor, image::ImageFormat::Jpeg)
        .unwrap();
    let jpeg = cursor.into_inner();
    let payloads = decode_image_bytes(&jpeg).expect("decode JPEG");
    assert_eq!(payloads, vec![frame]);
}

#[test]
fn valid_image_without_barcode_returns_empty() {
    let image = image::GrayImage::from_pixel(64, 64, image::Luma([255]));
    let mut cursor = Cursor::new(Vec::new());
    image::DynamicImage::ImageLuma8(image)
        .write_to(&mut cursor, image::ImageFormat::Png)
        .unwrap();
    let png = cursor.into_inner();
    assert_eq!(decode_image_bytes(&png).unwrap(), Vec::<Vec<u8>>::new());
}

#[test]
fn invalid_inputs_return_errors() {
    let err = decode_image_bytes(b"definitely not an image").unwrap_err();
    assert!(matches!(err, Error::Image(_)));
    assert!(!err.to_string().is_empty());

    let err = decode_rgb24(2, 2, &[0u8; 11]).unwrap_err();
    assert_eq!(
        err,
        Error::RawLengthMismatch {
            expected: 12,
            actual: 11
        }
    );
    assert!(err.to_string().contains("12"));

    let err = decode_rgb24(0, 4, &[]).unwrap_err();
    assert_eq!(
        err,
        Error::InvalidDimensions {
            width: 0,
            height: 4
        }
    );
    assert!(!err.to_string().is_empty());

    let err = decode_rgb24(1, 2, &[0u8; 5]).unwrap_err();
    assert!(matches!(err, Error::RawLengthMismatch { .. }));
}

#[test]
fn multiple_barcodes_in_one_image_are_all_returned() {
    let sender = sender(b"two symbols in one image", 32, 0x89ab_cdef);
    let frame_a = sender.frame(0);
    let frame_b = sender.frame(2);
    let matrix_a = encode_symbol(&frame_a, Symbology::Qr, 41).unwrap();
    let matrix_b = encode_symbol(&frame_b, Symbology::Qr, 41).unwrap();
    let scale = MODULE_SCALE;
    let quiet = 2u32;
    let side = (matrix_a.width as u32 + 2 * quiet) * scale;
    let gap = 16u32;
    let width = side * 2 + gap;
    let height = side;
    let mut image = image::GrayImage::from_pixel(width, height, image::Luma([255]));
    let mut paint = |matrix: &termbeam::Matrix, x_offset: u32| {
        let padded = termbeam::pad_symbol(matrix, Symbology::Qr);
        for y in 0..padded.height {
            for x in 0..padded.width {
                if padded.get(x, y) {
                    for dy in 0..scale {
                        for dx in 0..scale {
                            let px = x_offset + x as u32 * scale + dx;
                            let py = y as u32 * scale + dy;
                            image.put_pixel(px, py, image::Luma([0]));
                        }
                    }
                }
            }
        }
    };
    paint(&matrix_a, 0);
    paint(&matrix_b, side + gap);
    let mut cursor = Cursor::new(Vec::new());
    image::DynamicImage::ImageLuma8(image)
        .write_to(&mut cursor, image::ImageFormat::Png)
        .unwrap();
    let png = cursor.into_inner();
    let payloads = decode_image_bytes(&png).expect("decode two symbols");
    assert!(payloads.contains(&frame_a), "missing frame A: {payloads:?}");
    assert!(payloads.contains(&frame_b), "missing frame B: {payloads:?}");
    assert_eq!(payloads.len(), 2, "expected two payloads: {payloads:?}");
}

#[test]
fn encrypted_aztec_roundtrip_through_png() {
    use termbeam_core::{prepare_encrypted_with, EncryptionInfo};

    let plain = text_plain();
    let info = EncryptionInfo {
        iterations: 100_000,
        salt: [3u8; 16],
        nonce: [5u8; 12],
    };
    let sender = prepare_encrypted_with(&plain, 64, 0x1020_3040, b"decode-pass", info).unwrap();
    let frames = common::systematic_frames(&sender);
    let pngs = systematic_pngs(
        &sender,
        Symbology::Aztec,
        SYMBOL_SIZE,
        MODULE_SCALE,
        BORDER_MODULES,
    );
    let mut receiver = Receiver::new();
    receiver.set_password(Some(b"wrong"));
    for (frame, png) in frames.iter().zip(&pngs) {
        let payloads = decode_image_bytes(png).expect("decode encrypted aztec image");
        assert_eq!(payloads, vec![frame.clone()]);
        assert_eq!(receiver.push(&payloads[0]).unwrap(), PushOutcome::Accepted);
    }
    assert!(receiver.is_complete());
    assert_eq!(
        receiver.try_finish(),
        Err(termbeam_core::Error::DecryptFailed)
    );
    receiver.set_password(Some(b"decode-pass"));
    assert_eq!(receiver.try_finish().unwrap(), Some(plain));
}
