//! Symbol capacity, grid math and auto-sizing tests through the CLI library.

use termbeam::{auto_symbol, encode_symbol, grid_modules, symbol_capacity, Symbology};
use termbeam_core::HEADER_LEN;

#[test]
fn grid_modules_scale_one_and_two() {
    // One cell border on every side. Scale 1 is half-block: one module per
    // column, two modules per row.
    let (w, h) = grid_modules(80, 24, 1);
    assert_eq!((w, h), (78, 44));
    let (w, h) = grid_modules(81, 25, 1);
    assert_eq!((w, h), (79, 46));

    // Scale 2: 2 columns per module, 1 row per module.
    let (w, h) = grid_modules(80, 24, 2);
    assert_eq!((w, h), (39, 22));
    let (w, h) = grid_modules(81, 25, 2);
    assert_eq!((w, h), (39, 23));
    let (w, h) = grid_modules(90, 40, 2);
    assert_eq!((w, h), (44, 38));
}

#[test]
fn auto_symbol_picks_largest_valid_symbol_not_above_45() {
    // Large grids cap at 45 modules for both symbologies.
    assert_eq!(auto_symbol(80, 60, 1, Symbology::Aztec).unwrap(), 45);
    assert_eq!(auto_symbol(80, 60, 1, Symbology::Qr).unwrap(), 45);
    assert_eq!(auto_symbol(120, 80, 2, Symbology::Aztec).unwrap(), 45);
    assert_eq!(auto_symbol(120, 80, 2, Symbology::Qr).unwrap(), 45);

    // Width-limited grid: 40 cols gives 38 usable module columns. Aztec 37
    // fits; QR 29 plus its 8-module quiet zone is the largest QR footprint.
    assert_eq!(auto_symbol(40, 100, 1, Symbology::Aztec).unwrap(), 37);
    assert_eq!(auto_symbol(40, 100, 1, Symbology::Qr).unwrap(), 29);

    // Height-limited grid: 18 rows at scale 1 give 32 usable module rows.
    // Aztec 31 fits; for QR 21 + 8 = 29 fits and 25 + 8 = 33 does not.
    assert_eq!(auto_symbol(100, 18, 1, Symbology::Aztec).unwrap(), 31);
    assert_eq!(auto_symbol(100, 18, 1, Symbology::Qr).unwrap(), 21);

    // Scale 2 grid: 60x40 cells give 29x38 usable modules.
    assert_eq!(auto_symbol(60, 40, 2, Symbology::Aztec).unwrap(), 27);
    assert_eq!(auto_symbol(60, 40, 2, Symbology::Qr).unwrap(), 21);
}

#[test]
fn auto_symbol_rejects_grid_too_small() {
    assert!(auto_symbol(4, 2, 1, Symbology::Aztec).is_err());
    assert!(auto_symbol(4, 2, 1, Symbology::Qr).is_err());
    assert!(auto_symbol(10, 10, 2, Symbology::Aztec).is_err());
    assert!(auto_symbol(10, 10, 2, Symbology::Qr).is_err());
}

#[test]
fn symbol_capacity_is_monotonic_with_size() {
    for qr in [false, true] {
        let mut previous: Option<usize> = None;
        let mut valid_sizes = 0usize;
        let mut max_capacity = 0usize;
        for size in 15u16..=45 {
            let result = if qr {
                symbol_capacity(Symbology::Qr, size)
            } else {
                symbol_capacity(Symbology::Aztec, size)
            };
            let Ok(capacity) = result else {
                continue;
            };
            valid_sizes += 1;
            max_capacity = max_capacity.max(capacity);
            if let Some(prev) = previous {
                assert!(
                    capacity >= prev,
                    "capacity decreased at size {size} (qr={qr}): {prev} -> {capacity}"
                );
            }
            previous = Some(capacity);
        }
        assert!(
            valid_sizes >= 2,
            "expected multiple valid sizes (qr={qr}), got {valid_sizes}"
        );
        // The largest size must be able to carry the header plus at least one body byte.
        assert!(
            max_capacity > HEADER_LEN,
            "max capacity {max_capacity} too small for header"
        );
    }
}

#[test]
fn symbol_capacity_rejects_invalid_sizes() {
    assert!(symbol_capacity(Symbology::Aztec, 0).is_err());
    assert!(symbol_capacity(Symbology::Aztec, 20).is_err());
    assert!(symbol_capacity(Symbology::Qr, 0).is_err());
    assert!(symbol_capacity(Symbology::Qr, 22).is_err());
    assert!(symbol_capacity(Symbology::Aztec, 47).is_err());
    assert!(symbol_capacity(Symbology::Qr, 47).is_err());
}

#[test]
fn encode_symbol_rejects_payload_over_capacity() {
    for qr in [false, true] {
        let size = 37u16;
        let capacity = if qr {
            symbol_capacity(Symbology::Qr, size)
        } else {
            symbol_capacity(Symbology::Aztec, size)
        }
        .unwrap();
        let payload = vec![0xA5u8; capacity + 1];
        let result = if qr {
            encode_symbol(&payload, Symbology::Qr, size)
        } else {
            encode_symbol(&payload, Symbology::Aztec, size)
        };
        assert!(result.is_err(), "payload over capacity must be rejected");
    }
}
