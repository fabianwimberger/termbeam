use super::*;
use std::time::{Duration, Instant};

use barcodes::common::decode::BarcodeDecoder;
use barcodes::common::types::Encoded;
use barcodes::twod::aztec::Aztec;
use barcodes::twod::qrcode::QrCode as DecoderQrCode;

fn decode_matrix(matrix: &Matrix, qr: bool) -> Vec<u8> {
    assert_eq!(matrix.width, matrix.height, "matrix must be square");
    assert_eq!(matrix.modules.len(), matrix.width * matrix.height);
    let encoded = Encoded::Matrix {
        width: matrix.width,
        height: matrix.height,
    };
    let mut out = vec![0u8; matrix.modules.len()];
    let decoded = if qr {
        <DecoderQrCode<'static> as BarcodeDecoder>::decode_into(encoded, &matrix.modules, &mut out)
    } else {
        <Aztec as BarcodeDecoder>::decode_into(encoded, &matrix.modules, &mut out)
    }
    .expect("barcode decoder must accept encoded matrix");
    out.truncate(decoded.len);
    out
}

#[test]
fn raw_binary_payload_roundtrips_through_decoders() {
    // Compressed/protocol frames contain NULs and high bytes; neither
    // symbology may turn them into text or base64.
    let mut payload = Vec::new();
    for i in 0..100u32 {
        payload.push([0x00, 0x01, 0x7f, 0x80, 0xfe, 0xff, 0xc3, 0x28][i as usize % 8] ^ (i as u8));
    }
    assert!(std::str::from_utf8(&payload).is_err());
    for (symbology, qr) in [(Symbology::Aztec, false), (Symbology::Qr, true)] {
        let size = 45u16;
        let capacity = symbol_capacity(symbology, size).unwrap();
        assert!(payload.len() <= capacity);
        let matrix = encode_symbol(&payload, symbology, size).unwrap();
        let decoded = decode_matrix(&matrix, qr);
        assert_eq!(decoded, payload, "roundtrip failed for {symbology}");
    }
    // Also roundtrip at exact capacity for both symbologies.
    for (symbology, qr) in [(Symbology::Aztec, false), (Symbology::Qr, true)] {
        let size = 45u16;
        let capacity = symbol_capacity(symbology, size).unwrap();
        let payload: Vec<u8> = (0..capacity).map(|i| (i % 256) as u8).collect();
        let matrix = encode_symbol(&payload, symbology, size).unwrap();
        assert_eq!(
            decode_matrix(&matrix, qr),
            payload,
            "capacity roundtrip {symbology}"
        );
    }
}

#[test]
fn aztec_size_layer_mapping_is_valid_and_monotonic() {
    let sizes = valid_symbol_sizes(Symbology::Aztec);
    assert_eq!(&sizes[..8], &[15, 19, 23, 27, 31, 37, 41, 45]);
    assert_eq!(*sizes.last().unwrap(), 151);
    assert!(sizes.windows(2).all(|w| w[0] < w[1]));
    // Sizes in the gap between compact and full-range sizes are invalid.
    for invalid in [16, 17, 18, 20, 25, 29, 33, 35, 149, 152, 0] {
        assert!(matches!(
            encode_symbol(b"x", Symbology::Aztec, invalid),
            Err(Error::InvalidSymbolSize { .. })
        ));
        assert!(matches!(
            symbol_capacity(Symbology::Aztec, invalid),
            Err(Error::InvalidSymbolSize { .. })
        ));
    }
    // Compact layer mapping: each listed size encodes and reports that size.
    for size in [15u16, 19, 23, 27, 31, 37, 41, 45] {
        let matrix = encode_symbol(b"hello", Symbology::Aztec, size).unwrap();
        assert_eq!(matrix.width, usize::from(size));
        assert_eq!(matrix.height, usize::from(size));
        assert_eq!(matrix.modules.len(), usize::from(size) * usize::from(size));
    }
}

#[test]
fn aztec_capacities_increase_and_roundtrip_worst_case() {
    let mut previous = 0;
    for size in [15u16, 19, 23, 27, 31, 37, 41, 45] {
        let cap = symbol_capacity(Symbology::Aztec, size).unwrap();
        assert!(cap > previous, "size {size} cap {cap} prev {previous}");
        previous = cap;
        let worst = vec![0xFFu8; cap];
        let matrix = encode_symbol(&worst, Symbology::Aztec, size).unwrap();
        assert_eq!(matrix.width, usize::from(size));
        if let Ok(bigger) = encode_symbol(&vec![0xFFu8; cap + 1], Symbology::Aztec, size) {
            panic!(
                "size {size} unexpectedly encoded {} bytes (matrix width {})",
                cap + 1,
                bigger.width
            );
        } else {
            // Expected: worst-case payload one byte over capacity fails.
        }
    }
    assert!(symbol_capacity(Symbology::Aztec, 45).unwrap() >= 37);
    assert!(symbol_capacity(Symbology::Aztec, 15).unwrap() < 37);
}

#[test]
fn aztec_raw_binary_payloads_encode_at_exact_size() {
    let cap = symbol_capacity(Symbology::Aztec, 45).unwrap();
    assert!(cap > 0);
    // Cycle through all byte values (including NUL and 0xFF) at full capacity.
    let payload: Vec<u8> = (0..cap).map(|i| (i % 256) as u8).collect();
    let matrix = encode_symbol(&payload, Symbology::Aztec, 45).unwrap();
    assert_eq!(matrix.width, 45);
    assert_eq!(matrix.height, 45);
    // All-zero and all-one payloads at the same length are deterministic.
    let a = encode_symbol(&[0u8; 50], Symbology::Aztec, 45).unwrap();
    let b = encode_symbol(&[0u8; 50], Symbology::Aztec, 45).unwrap();
    assert_eq!(a, b);
    // The underlying encoder rejects an empty payload; frame payloads are
    // always at least HEADER_LEN bytes.
    assert!(matches!(
        encode_symbol(&[], Symbology::Aztec, 15),
        Err(Error::InvalidSymbolData { .. })
    ));
}

#[test]
fn qr_sizes_and_byte_capacities_match_standard_values() {
    let sizes = valid_symbol_sizes(Symbology::Qr);
    assert_eq!(sizes.len(), 40);
    assert_eq!(sizes[0], 21);
    assert_eq!(sizes[39], 177);
    assert!(sizes.windows(2).all(|w| w[1] - w[0] == 4));
    // Standard QR byte-mode capacities at level L.
    assert_eq!(symbol_capacity(Symbology::Qr, 21).unwrap(), 17);
    assert_eq!(symbol_capacity(Symbology::Qr, 25).unwrap(), 32);
    assert_eq!(symbol_capacity(Symbology::Qr, 29).unwrap(), 53);
    assert_eq!(symbol_capacity(Symbology::Qr, 33).unwrap(), 78);
    assert_eq!(symbol_capacity(Symbology::Qr, 177).unwrap(), 2953);
    for invalid in [0u16, 17, 20, 22, 24, 179, 180] {
        assert!(matches!(
            encode_symbol(b"x", Symbology::Qr, invalid),
            Err(Error::InvalidSymbolSize { .. })
        ));
        assert!(matches!(
            symbol_capacity(Symbology::Qr, invalid),
            Err(Error::InvalidSymbolSize { .. })
        ));
    }
}

#[test]
fn qr_encode_exact_size_and_capacity_boundaries() {
    for size in [21u16, 25, 29, 33, 45, 177] {
        let cap = symbol_capacity(Symbology::Qr, size).unwrap();
        let matrix = encode_symbol(&vec![0xA5u8; cap], Symbology::Qr, size).unwrap();
        assert_eq!(matrix.width, usize::from(size));
        assert_eq!(matrix.height, usize::from(size));
        assert_eq!(matrix.modules.len(), usize::from(size) * usize::from(size));
        assert!(matches!(
            encode_symbol(&vec![0xA5u8; cap + 1], Symbology::Qr, size),
            Err(Error::PayloadTooLarge { .. })
        ));
    }
    // QR quiet zone is not part of the encoded matrix.
    let m = encode_symbol(b"abc", Symbology::Qr, 21).unwrap();
    assert_eq!(m.width, 21);
    let padded = pad_symbol(&m, Symbology::Qr);
    assert_eq!(padded.width, 29);
    assert_eq!(padded.height, 29);
    assert!(!padded.get(0, 0));
    assert!(!padded.get(28, 28));
    // Aztec has no quiet zone.
    let a = encode_symbol(b"abc", Symbology::Aztec, 15).unwrap();
    assert_eq!(pad_symbol(&a, Symbology::Aztec), a);
}

#[test]
fn qr_binary_payload_encodes_at_exact_size() {
    // Byte-mode encoding: payload with NUL/high bytes fits in a large QR.
    let payload: Vec<u8> = (0..=255u8).collect();
    let cap = symbol_capacity(Symbology::Qr, 177).unwrap();
    assert!(payload.len() <= cap);
    let m = encode_symbol(&payload, Symbology::Qr, 177).unwrap();
    assert_eq!(m.width, 177);
    assert_eq!(m.height, 177);
    // Deterministic.
    assert_eq!(m, encode_symbol(&payload, Symbology::Qr, 177).unwrap());
}

#[test]
fn grid_modules_matches_geometry_rules() {
    assert_eq!(grid_modules(80, 24, 1), (78, 44));
    assert_eq!(grid_modules(80, 24, 2), (39, 22));
    assert_eq!(grid_modules(120, 40, 1), (118, 76));
    assert_eq!(grid_modules(120, 40, 2), (59, 38));
    assert_eq!(grid_modules(2, 2, 1), (0, 0));
    assert_eq!(grid_modules(0, 0, 2), (0, 0));
    assert_eq!(grid_modules(80, 24, 9), (0, 0));
}

#[test]
fn auto_symbol_picks_largest_fitting_under_cap() {
    // 80x24 scale 1: usable 78 x 44 modules; Aztec picks 41 (45 does not fit).
    assert_eq!(auto_symbol(80, 24, 1, Symbology::Aztec).unwrap(), 41);
    // Taller terminal fits 45, but cap keeps it at 45.
    assert_eq!(auto_symbol(120, 60, 1, Symbology::Aztec).unwrap(), 45);
    // Scale 2 on 80x24: usable 39x22; Aztec picks 19 (max side <= min(39,22)).
    assert_eq!(auto_symbol(80, 24, 2, Symbology::Aztec).unwrap(), 19);
    // QR includes 8-module quiet zone in the fit.
    // 80x24 scale1: usable 78x44 -> side <= 36 -> largest valid QR is 33.
    assert_eq!(auto_symbol(80, 24, 1, Symbology::Qr).unwrap(), 33);
    // 100x60 scale1: usable 98x116 -> side+8 <= 98 -> side <= 90, cap 45.
    assert_eq!(auto_symbol(100, 60, 1, Symbology::Qr).unwrap(), 45);
    // Exact fit boundary: QR 21 needs 29 modules; grid 29x29 -> rows>=17,
    // cols>=31 at scale1.
    assert_eq!(grid_modules(31, 17, 1), (29, 30));
    assert_eq!(auto_symbol(31, 17, 1, Symbology::Qr).unwrap(), 21);
    assert!(matches!(
        auto_symbol(30, 17, 1, Symbology::Qr),
        Err(Error::NoSymbolFits { .. })
    ));
}

#[test]
fn auto_symbol_errors_when_no_symbol_fits() {
    let err = auto_symbol(10, 10, 1, Symbology::Aztec).unwrap_err();
    match err {
        Error::NoSymbolFits {
            symbology,
            min_footprint,
            required_cols,
            required_rows,
            ..
        } => {
            assert_eq!(symbology, Symbology::Aztec);
            assert_eq!(min_footprint, 15);
            assert_eq!((required_cols, required_rows), (17, 10));
        }
        other => panic!("unexpected error: {other}"),
    }
    assert!(auto_symbol(20, 20, 2, Symbology::Qr)
        .unwrap_err()
        .to_string()
        .contains("requires at least"));
    assert!(matches!(
        auto_symbol(80, 24, 3, Symbology::Aztec),
        Err(Error::InvalidModuleScale(3))
    ));
}

#[test]
fn forced_symbol_fit_and_error_messages_name_required_cells() {
    assert!(check_symbol_fits(Symbology::Aztec, 45, 80, 24, 1).is_err());
    // 45 modules needs cols >= 47, rows >= ceil(45/2)+2 = 25 at scale1.
    let err = check_symbol_fits(Symbology::Aztec, 45, 80, 24, 1).unwrap_err();
    let msg = err.to_string();
    assert!(msg.contains("47 cols"), "{msg}");
    assert!(msg.contains("25 rows"), "{msg}");
    assert!(check_symbol_fits(Symbology::Aztec, 45, 47, 25, 1).is_ok());
    // Scale 2: 45 modules needs cols >= 2*45+2 = 92, rows >= 47.
    let err = check_symbol_fits(Symbology::Aztec, 45, 80, 24, 2).unwrap_err();
    let msg = err.to_string();
    assert!(msg.contains("92 cols"), "{msg}");
    assert!(msg.contains("47 rows"), "{msg}");
    // QR forced symbol fit includes 4-module quiet zone: size 21 -> 29 modules.
    // 21x21 symbol at scale1 needs cols>=31, rows>=ceil(29/2)+2=17.
    assert!(check_symbol_fits(Symbology::Qr, 21, 30, 17, 1).is_err());
    assert!(check_symbol_fits(Symbology::Qr, 21, 31, 17, 1).is_ok());
    // Invalid symbology-specific size is rejected.
    assert!(matches!(
        check_symbol_fits(Symbology::Aztec, 29, 200, 100, 1),
        Err(Error::InvalidSymbolSize { .. })
    ));
    assert!(matches!(
        check_symbol_fits(Symbology::Qr, 25, 200, 100, 3),
        Err(Error::InvalidModuleScale(3))
    ));
}

#[test]
fn renderer_resolution_and_ascii_geometry() {
    assert_eq!(
        resolve_renderer(Renderer::Auto, true, false),
        RenderMode::HalfBlock
    );
    assert_eq!(
        resolve_renderer(Renderer::Auto, true, true),
        RenderMode::Ascii
    );
    assert_eq!(
        resolve_renderer(Renderer::Auto, false, false),
        RenderMode::Ascii
    );
    assert_eq!(
        resolve_renderer(Renderer::HalfBlock, false, true),
        RenderMode::HalfBlock
    );
    assert_eq!(
        resolve_renderer(Renderer::Ascii, true, false),
        RenderMode::Ascii
    );
    assert_eq!(effective_module_scale(RenderMode::HalfBlock, 1), 1);
    assert_eq!(effective_module_scale(RenderMode::HalfBlock, 2), 2);
    assert_eq!(effective_module_scale(RenderMode::Ascii, 1), 2);
    assert_eq!(effective_module_scale(RenderMode::Ascii, 2), 2);
}

#[test]
fn render_halfblock_scale1_geometry_and_content() {
    let symbol = encode_symbol(b"hello", Symbology::Aztec, 15).unwrap();
    let cols = 21u16;
    let rows = 11u16;
    let lines = render_rows(
        &symbol,
        Symbology::Aztec,
        cols,
        rows,
        RenderMode::HalfBlock,
        1,
    )
    .unwrap();
    assert_eq!(lines.len(), usize::from(rows));
    for line in &lines {
        assert_eq!(line.chars().count(), usize::from(cols), "line width");
        assert!(line.chars().all(|c| matches!(c, '█' | '▀' | '▄' | ' ')));
    }
    // 15 modules at half-block needs ceil(15/2)=8 cell rows plus border.
    let dark = lines.join("");
    assert!(dark.contains('█') || dark.contains('▀') || dark.contains('▄'));
    // Frame has one SGR at start, cursor-home, 10 row separators.
    let frame = render_frame(
        &symbol,
        Symbology::Aztec,
        cols,
        rows,
        RenderMode::HalfBlock,
        1,
    )
    .unwrap();
    assert!(frame.starts_with("\x1b[H\x1b[30;107m"));
    assert_eq!(frame.matches("\x1b[").count(), 2); // home + single SGR
    assert_eq!(frame.matches("\r\n").count(), usize::from(rows) - 1);
}

#[test]
fn render_ascii_is_pure_7bit_and_uses_scale2_geometry() {
    let symbol = encode_symbol(b"hello", Symbology::Qr, 21).unwrap();
    // QR footprint 29 modules at scale2 geometry needs cols >= 60, rows >= 31.
    let cols = 64u16;
    let rows = 33u16;
    let mode = RenderMode::Ascii;
    assert_eq!(effective_module_scale(mode, 1), 2);
    let lines = render_rows(&symbol, Symbology::Qr, cols, rows, mode, 1).unwrap();
    assert_eq!(lines.len(), usize::from(rows));
    for line in &lines {
        assert_eq!(line.chars().count(), usize::from(cols));
        assert!(line.is_ascii(), "ascii mode must be 7-bit ASCII");
        assert!(line.chars().all(|c| c == '#' || c == ' '));
    }
    assert!(lines.iter().any(|line| line.contains("##")));
    // QR quiet zone: outer region has no # (dark modules start after
    // centering + 4-module quiet zone).
    for line in &lines[..2] {
        assert!(line.chars().all(|c| c == ' '));
    }
    let frame = render_frame(&symbol, Symbology::Qr, cols, rows, mode, 1).unwrap();
    // Only ANSI escape is cursor-home; no color SGR and no Unicode.
    assert!(frame.starts_with("\x1b[H"));
    assert!(!frame.contains(';'));
    assert!(!frame.contains('█'));
    let body = frame.trim_start_matches("\x1b[H");
    assert!(body.is_ascii());
    assert!(body
        .chars()
        .all(|c| c == '#' || c == ' ' || c == '\r' || c == '\n'));
}

#[test]
fn render_scale2_halfblock_uses_pairs_of_full_blocks() {
    let symbol = encode_symbol(b"hello", Symbology::Aztec, 15).unwrap();
    // Footprint 15 modules at scale 2 needs cols>=32, rows>=17.
    let cols = 34u16;
    let rows = 18u16;
    let lines = render_rows(
        &symbol,
        Symbology::Aztec,
        cols,
        rows,
        RenderMode::HalfBlock,
        2,
    )
    .unwrap();
    assert_eq!(lines.len(), usize::from(rows));
    for line in &lines {
        assert_eq!(line.chars().count(), usize::from(cols));
        assert!(line.chars().all(|c| c == '█' || c == ' '));
    }
    assert!(lines.iter().any(|line| line.contains("██")));
    let frame = render_frame(
        &symbol,
        Symbology::Aztec,
        cols,
        rows,
        RenderMode::HalfBlock,
        2,
    )
    .unwrap();
    assert!(frame.starts_with("\x1b[H\x1b[30;107m"));
    assert_eq!(frame.matches("\x1b[").count(), 2);
}

#[test]
fn render_rejects_too_small_terminal() {
    let symbol = encode_symbol(b"hello", Symbology::Aztec, 15).unwrap();
    assert!(matches!(
        render_frame(&symbol, Symbology::Aztec, 10, 10, RenderMode::HalfBlock, 1),
        Err(Error::SymbolDoesNotFit { .. })
    ));
}

#[test]
fn terminal_sequences_cover_alt_screen_cursor_and_reset() {
    let half = enter_terminal_sequence(RenderMode::HalfBlock);
    assert!(half.contains("\x1b[?1049h"));
    assert!(half.contains("\x1b[?25l"));
    assert!(half.contains("\x1b[2J"));
    assert!(half.contains("\x1b[30;107m"));
    assert!(RESTORE_TERMINAL_SEQUENCE.contains("\x1b[0m"));
    assert!(RESTORE_TERMINAL_SEQUENCE.contains("\x1b[?25h"));
    assert!(RESTORE_TERMINAL_SEQUENCE.contains("\x1b[?1049l"));
    let ascii = enter_terminal_sequence(RenderMode::Ascii);
    assert!(!ascii.contains("30;107"));
    assert!(ascii.contains("\x1b[2J"));
}

#[test]
fn schedule_uses_fixed_deadlines_and_skips_stale_slots() {
    assert_eq!(slot_for_elapsed(Duration::ZERO, 12), 0);
    assert_eq!(slot_for_elapsed(Duration::from_millis(83), 12), 0);
    assert_eq!(slot_for_elapsed(Duration::from_millis(84), 12), 1);
    assert_eq!(slot_for_elapsed(Duration::from_secs(1), 12), 12);
    assert_eq!(slot_for_elapsed(Duration::from_millis(250), 12), 3);
    assert_eq!(slot_for_elapsed(Duration::from_secs(1), 30), 30);
    // Stale slots are skipped by jumping forward, never backwards.
    assert_eq!(schedule_slot(2, Duration::from_millis(250), 12), 3);
    assert_eq!(schedule_slot(5, Duration::from_millis(250), 12), 5);
    assert_eq!(schedule_slot(0, Duration::from_secs(2), 12), 24);
    // Fixed deadline for slot n is start + n/fps without drift.
    let start = Instant::now();
    assert_eq!(slot_deadline(start, 12, 12), start + Duration::from_secs(1));
    assert_eq!(
        slot_deadline(start, 12, 6),
        start + Duration::from_nanos(500_000_000)
    );
    assert_eq!(slot_deadline(start, 30, 30), start + Duration::from_secs(1));
    assert_eq!(slot_deadline(start, 0, 5), start);
}

#[test]
fn renderer_and_symbology_from_str() {
    assert_eq!("aztec".parse::<Symbology>().unwrap(), Symbology::Aztec);
    assert_eq!("QR".parse::<Symbology>().unwrap(), Symbology::Qr);
    assert!("barcode".parse::<Symbology>().is_err());
    assert_eq!("auto".parse::<Renderer>().unwrap(), Renderer::Auto);
    assert_eq!(
        "halfblock".parse::<Renderer>().unwrap(),
        Renderer::HalfBlock
    );
    assert_eq!(
        "half-block".parse::<Renderer>().unwrap(),
        Renderer::HalfBlock
    );
    assert_eq!("ascii".parse::<Renderer>().unwrap(), Renderer::Ascii);
    assert!("unicode".parse::<Renderer>().is_err());
}

#[test]
fn parse_args_defaults_and_flags() {
    match parse_args(["--info", "file.txt"]).unwrap() {
        ParsedArgs::Run(opts) => {
            assert_eq!(opts.input, "file.txt");
            assert_eq!(opts.fps, 12);
            assert_eq!(opts.symbol, None);
            assert_eq!(opts.module_scale, 1);
            assert_eq!(opts.renderer, Renderer::Auto);
            assert_eq!(opts.symbology, Symbology::Aztec);
            assert!(opts.info);
            assert_eq!(opts.encryption, EncryptionChoice::Auto);
            assert_eq!(opts.password_file, None);
            assert_eq!(opts.config, None);
        }
        other => panic!("unexpected {other:?}"),
    }
    match parse_args([
        "--fps=6",
        "--symbol",
        "29",
        "--module-scale",
        "2",
        "--renderer",
        "ascii",
        "--symbology",
        "qr",
        "--encrypt",
        "--config",
        "/tmp/termbeam.conf",
        "-",
    ])
    .unwrap()
    {
        ParsedArgs::Run(opts) => {
            assert_eq!(opts.input, "-");
            assert_eq!(opts.fps, 6);
            assert_eq!(opts.symbol, Some(29));
            assert_eq!(opts.module_scale, 2);
            assert_eq!(opts.renderer, Renderer::Ascii);
            assert_eq!(opts.symbology, Symbology::Qr);
            assert!(!opts.info);
            assert_eq!(opts.encryption, EncryptionChoice::Required);
            assert_eq!(opts.config.as_deref(), Some("/tmp/termbeam.conf"));
        }
        other => panic!("unexpected {other:?}"),
    }
    assert_eq!(parse_args(["--help"]).unwrap(), ParsedArgs::Help);
    assert_eq!(parse_args(["--version"]).unwrap(), ParsedArgs::Version);
}

#[test]
fn parse_args_rejects_bad_usage() {
    assert!(parse_args(Vec::<String>::new()).is_err());
    assert!(parse_args(["a", "b"]).is_err());
    assert!(parse_args(["--fps", "0", "a"]).is_err());
    assert!(parse_args(["--fps", "31", "a"]).is_err());
    assert!(parse_args(["--fps", "abc", "a"]).is_err());
    assert!(parse_args(["--fps"]).is_err());
    assert!(parse_args(["--module-scale", "3", "a"]).is_err());
    assert!(parse_args(["--symbol", "abc", "a"]).is_err());
    assert!(parse_args(["--renderer", "nope", "a"]).is_err());
    assert!(parse_args(["--symbology", "nope", "a"]).is_err());
    assert!(parse_args(["--encrypt", "--no-encrypt", "a"]).is_err());
    assert!(parse_args(["--no-encrypt", "--encrypt", "a"]).is_err());
    assert!(parse_args(["--password-file"]).is_err());
    assert!(parse_args(["--config"]).is_err());
    assert!(parse_args(["--encrypt=1", "a"]).is_err());
    assert!(parse_args(["--unknown", "a"]).is_err());
    assert!(parse_args(["--info=1", "a"]).is_err());
    assert!(parse_args(["--", "-not-an-option"])
        .unwrap()
        .eq(&ParsedArgs::Run(CliOptions {
            input: "-not-an-option".to_string(),
            fps: 12,
            symbol: None,
            module_scale: 1,
            renderer: Renderer::Auto,
            symbology: Symbology::Aztec,
            info: false,
            encryption: EncryptionChoice::Auto,
            password_file: None,
            config: None,
        })));
}

#[test]
fn read_input_enforces_limit_and_reads_files() {
    let path = std::env::temp_dir().join(format!(
        "termbeam-cli-test-{}-{}.bin",
        std::process::id(),
        line!()
    ));
    std::fs::write(&path, b"abc").unwrap();
    let data = read_input(path.to_str().unwrap()).unwrap();
    assert_eq!(data, b"abc");
    std::fs::remove_file(&path).unwrap();
    // A file over 16 MiB is rejected without reading unbounded data.
    let big_path = std::env::temp_dir().join(format!(
        "termbeam-cli-big-{}-{}.bin",
        std::process::id(),
        line!()
    ));
    let big = vec![0u8; MAX_PLAIN_BYTES as usize + 1];
    std::fs::write(&big_path, &big).unwrap();
    let err = read_input(big_path.to_str().unwrap()).unwrap_err();
    assert!(matches!(err, Error::InputTooLarge { .. }));
    std::fs::remove_file(&big_path).unwrap();
}
