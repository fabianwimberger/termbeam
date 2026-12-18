//! Round-trip tests through the termbeam symbol encoder and a barcode decoder.

use barcodes::common::decode::BarcodeDecoder;
use barcodes::common::types::Encoded;
use barcodes::twod::aztec::Aztec;
use barcodes::twod::qrcode::QrCode;
use termbeam::{encode_symbol, symbol_capacity, Matrix, Symbology};
use termbeam_core::{prepare, PushOutcome, Receiver, HEADER_LEN};

fn decode_matrix(matrix: &Matrix, qr: bool) -> Vec<u8> {
    assert_eq!(matrix.width, matrix.height, "matrix must be square");
    assert_eq!(
        matrix.modules.len(),
        matrix.width * matrix.height,
        "module count must match matrix dimensions"
    );
    let encoded = Encoded::Matrix {
        width: matrix.width,
        height: matrix.height,
    };
    let mut out = vec![0u8; matrix.modules.len()];
    let decoded = if qr {
        <QrCode<'static> as BarcodeDecoder>::decode_into(encoded, &matrix.modules, &mut out)
    } else {
        <Aztec as BarcodeDecoder>::decode_into(encoded, &matrix.modules, &mut out)
    }
    .expect("barcode decoder must accept the encoded matrix");
    out.truncate(decoded.len);
    out
}

fn roundtrip_symbols(plain: &[u8], block_size: u16, size: u16, qr: bool) {
    let capacity = if qr {
        symbol_capacity(Symbology::Qr, size)
    } else {
        symbol_capacity(Symbology::Aztec, size)
    }
    .expect("valid symbol size");
    assert!(
        capacity >= HEADER_LEN + usize::from(block_size),
        "symbol capacity {capacity} too small for header + block_size {block_size}"
    );

    let sender = prepare(plain, block_size, 0xCAFE_BABE).expect("prepare");
    let mut receiver = Receiver::new();
    for seq in 0..2 * sender.k() as u32 {
        let frame = sender.frame(seq);
        assert_eq!(frame.len(), HEADER_LEN + usize::from(block_size));

        let matrix = if qr {
            encode_symbol(&frame, Symbology::Qr, size)
        } else {
            encode_symbol(&frame, Symbology::Aztec, size)
        }
        .unwrap_or_else(|e| panic!("encode symbol seq {seq}: {e:?}"));
        assert_eq!(matrix.width, matrix.height);
        assert_eq!(matrix.modules.len(), matrix.width * matrix.height);

        let decoded = decode_matrix(&matrix, qr);
        assert_eq!(
            decoded, frame,
            "decoded frame bytes differ at seq {seq} (qr={qr}, size={size})"
        );

        let was_complete = receiver.is_complete();
        let outcome = receiver.push(&decoded).expect("receiver push");
        if was_complete {
            assert_eq!(outcome, PushOutcome::Duplicate, "seq {seq}");
        } else {
            assert_eq!(outcome, PushOutcome::Accepted, "seq {seq}");
        }
    }

    assert!(receiver.is_complete());
    let result = receiver.try_finish().expect("finish").expect("complete");
    assert_eq!(result, plain);
}

fn text_payload() -> Vec<u8> {
    b"termbeam symbol integration payload: the quick brown fox jumps over the lazy dog 0123456789\n"
        .iter()
        .copied()
        .cycle()
        .take(160)
        .collect()
}

fn binary_payload() -> Vec<u8> {
    let mut bytes = Vec::with_capacity(160);
    for i in 0..160u32 {
        bytes.push([0x00, 0x01, 0x7f, 0x80, 0xfe, 0xff, 0xc3, 0x28][i as usize % 8] ^ (i as u8));
    }
    assert!(std::str::from_utf8(&bytes).is_err());
    bytes
}

#[test]
fn aztec_roundtrip_text_at_two_sizes() {
    let plain = text_payload();
    roundtrip_symbols(&plain, 32, 41, false);
    roundtrip_symbols(&plain, 32, 45, false);
}

#[test]
fn qr_roundtrip_text_at_two_sizes() {
    let plain = text_payload();
    roundtrip_symbols(&plain, 32, 41, true);
    roundtrip_symbols(&plain, 32, 45, true);
}

#[test]
fn aztec_roundtrip_binary_payload() {
    let plain = binary_payload();
    roundtrip_symbols(&plain, 48, 45, false);
}

#[test]
fn qr_roundtrip_binary_payload() {
    let plain = binary_payload();
    roundtrip_symbols(&plain, 48, 45, true);
}
