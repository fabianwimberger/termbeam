//! Aztec/QR symbol sizing, capacity and encoding.

use std::collections::HashMap;
use std::fmt;
use std::str::FromStr;
use std::sync::{Mutex, OnceLock};

use qrcode::bits::Bits;
use qrcode::{Color, EcLevel, QrCode, Version};

use crate::error::Error;

/// Aztec minimum error correction percentage passed to the encoder.
///
/// ISO/IEC 24778 recommends at least 23% + 3 words; PROTOCOL.md specifies
/// minimal error correction around 10-23%. The `rxing` crate's own
/// `DEFAULT_EC_PERCENT` is 33, which wastes capacity, so passing 23% explicitly
/// is deliberate and matches the protocol.
pub const AZTEC_EC_PERCENT: u32 = 23;

/// Auto sizing never picks a symbol side larger than this many modules.
pub const MAX_AUTO_SYMBOL_SIDE: u16 = 45;

/// QR quiet zone width on each side, in modules.
pub const QR_QUIET_ZONE: u16 = 4;

/// Valid Aztec symbol size in modules mapped to the encoder's layer parameter.
///
/// `rxing::aztec::encoder::aztec_encoder::encode_bytes` uses positive
/// `user_specified_layers` for full-range symbols and negative values for
/// compact symbols (`-layers`, magnitude 1..=4). Compact symbols cover sizes
/// 15, 19, 23, 27; full-range symbols start at size 19 for layer 1, so compact
/// layers are preferred where sizes collide because they carry more data.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct AztecSpec {
    compact: bool,
    layers: u32,
    size: u16,
}

const AZTEC_MAX_FULL_LAYERS: u32 = 32;
const AZTEC_MAX_COMPACT_LAYERS: u32 = 4;

/// Returns all valid Aztec symbol sizes in ascending order.
fn aztec_specs() -> Vec<AztecSpec> {
    let mut specs = Vec::with_capacity(AZTEC_MAX_FULL_LAYERS as usize);
    for layers in 1..=AZTEC_MAX_COMPACT_LAYERS {
        let size = (11 + layers * 4) as u16;
        specs.push(AztecSpec {
            compact: true,
            layers,
            size,
        });
    }
    for layers in 1..=AZTEC_MAX_FULL_LAYERS {
        let base = 14 + layers * 4;
        let size = (base + 1 + 2 * ((base / 2 - 1) / 15)) as u16;
        specs.push(AztecSpec {
            compact: false,
            layers,
            size,
        });
    }
    // Same size: compact first (more capacity), then ascending size.
    specs.sort_by_key(|s| (s.size, !s.compact));
    specs.dedup_by_key(|s| s.size);
    specs
}

fn aztec_spec_for_size(size: u16) -> Option<AztecSpec> {
    aztec_specs().into_iter().find(|s| s.size == size)
}

fn aztec_layer_param(spec: AztecSpec) -> i32 {
    if spec.compact {
        -(spec.layers as i32)
    } else {
        spec.layers as i32
    }
}

fn aztec_total_bits(spec: AztecSpec) -> u32 {
    ((if spec.compact { 88 } else { 112 }) + 16 * spec.layers) * spec.layers
}

fn qr_version_for_size(size: u16) -> Option<i16> {
    if !(21..=177).contains(&size) || !(size - 17).is_multiple_of(4) {
        return None;
    }
    Some(((size - 17) / 4) as i16)
}

/// 2D symbol bitmap. Row-major: `modules[y * width + x]`, `true` = dark.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Matrix {
    pub width: usize,
    pub height: usize,
    pub modules: Vec<bool>,
}

impl Matrix {
    /// Returns whether module `(x, y)` is dark.
    pub fn get(&self, x: usize, y: usize) -> bool {
        self.modules[y * self.width + x]
    }
}

/// Supported 2D barcode symbologies.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Symbology {
    Aztec,
    Qr,
}

impl Symbology {
    pub const fn as_str(self) -> &'static str {
        match self {
            Symbology::Aztec => "aztec",
            Symbology::Qr => "qr",
        }
    }

    /// Extra quiet-zone modules added on every side when displaying the symbol.
    pub const fn quiet_zone(self) -> u16 {
        match self {
            Symbology::Aztec => 0,
            Symbology::Qr => QR_QUIET_ZONE,
        }
    }

    /// Total per-side footprint in modules including the quiet zone.
    pub const fn footprint(self, size: u16) -> u16 {
        size.saturating_add(self.quiet_zone().saturating_mul(2))
    }

    /// Checks that `size` is a valid symbol side for this symbology.
    pub fn validate_size(self, size: u16) -> Result<(), Error> {
        let valid = match self {
            Symbology::Aztec => aztec_spec_for_size(size).is_some(),
            Symbology::Qr => qr_version_for_size(size).is_some(),
        };
        if valid {
            Ok(())
        } else {
            Err(Error::InvalidSymbolSize {
                symbology: self,
                size,
            })
        }
    }
}

impl fmt::Display for Symbology {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for Symbology {
    type Err = Error;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        if s.eq_ignore_ascii_case("aztec") {
            Ok(Symbology::Aztec)
        } else if s.eq_ignore_ascii_case("qr") {
            Ok(Symbology::Qr)
        } else {
            Err(Error::InvalidSymbology(s.to_string()))
        }
    }
}

/// Returns all valid symbol sizes for `symbology` in ascending order.
pub fn valid_symbol_sizes(symbology: Symbology) -> Vec<u16> {
    match symbology {
        Symbology::Aztec => aztec_specs().into_iter().map(|s| s.size).collect(),
        Symbology::Qr => (1..=40).map(|v| (17 + 4 * v) as u16).collect(),
    }
}

fn map_qr_error(err: qrcode::types::QrError, symbology: Symbology, size: u16) -> Error {
    match err {
        qrcode::types::QrError::DataTooLong => Error::PayloadTooLarge {
            symbology,
            size,
            payload_len: 0,
        },
        qrcode::types::QrError::InvalidVersion => Error::InvalidSymbolSize { symbology, size },
        other => Error::InvalidSymbolData {
            symbology,
            size,
            reason: other.to_string(),
        },
    }
}

fn encode_aztec(payload: &[u8], spec: AztecSpec) -> Result<Matrix, Error> {
    let code = rxing::aztec::encoder::aztec_encoder::encode_bytes(
        payload,
        AZTEC_EC_PERCENT,
        aztec_layer_param(spec),
    )
    .map_err(|err| {
        let reason = err.to_string();
        if reason.to_ascii_lowercase().contains("large") {
            Error::PayloadTooLarge {
                symbology: Symbology::Aztec,
                size: spec.size,
                payload_len: payload.len(),
            }
        } else {
            Error::InvalidSymbolData {
                symbology: Symbology::Aztec,
                size: spec.size,
                reason,
            }
        }
    })?;

    if code.getSize() != spec.size as u32 {
        return Err(Error::InvalidSymbolData {
            symbology: Symbology::Aztec,
            size: spec.size,
            reason: format!(
                "encoder returned size {} instead of {}",
                code.getSize(),
                spec.size
            ),
        });
    }

    let side = spec.size as usize;
    let bit_matrix = code.getMatrix();
    let mut modules = Vec::with_capacity(side * side);
    for y in 0..side {
        for x in 0..side {
            modules.push(bit_matrix.get(x as u32, y as u32));
        }
    }
    Ok(Matrix {
        width: side,
        height: side,
        modules,
    })
}

fn encode_qr(payload: &[u8], size: u16, version: i16) -> Result<Matrix, Error> {
    let qr_version = Version::Normal(version);
    let mut bits = Bits::new(qr_version);
    bits.push_byte_data(payload)
        .map_err(|e| qr_error_with_len(e, size, payload.len()))?;
    bits.push_terminator(EcLevel::L)
        .map_err(|e| qr_error_with_len(e, size, payload.len()))?;
    let code = QrCode::with_bits(bits, EcLevel::L)
        .map_err(|e| qr_error_with_len(e, size, payload.len()))?;

    let width = code.width();
    if width != size as usize {
        return Err(Error::InvalidSymbolData {
            symbology: Symbology::Qr,
            size,
            reason: format!("encoder returned size {width} instead of {size}"),
        });
    }
    let colors = code.to_colors();
    if colors.len() != width * width {
        return Err(Error::InvalidSymbolData {
            symbology: Symbology::Qr,
            size,
            reason: "encoder returned an unexpected module count".to_string(),
        });
    }
    let modules = colors.into_iter().map(|c| c == Color::Dark).collect();
    Ok(Matrix {
        width,
        height: width,
        modules,
    })
}

fn qr_error_with_len(err: qrcode::types::QrError, size: u16, payload_len: usize) -> Error {
    match map_qr_error(err, Symbology::Qr, size) {
        Error::PayloadTooLarge {
            symbology, size, ..
        } => Error::PayloadTooLarge {
            symbology,
            size,
            payload_len,
        },
        other => other,
    }
}

/// Encodes `payload` as raw bytes into a symbol with exact side length `size`
/// modules. Returned matrices exclude any quiet zone.
pub fn encode_symbol(payload: &[u8], symbology: Symbology, size: u16) -> Result<Matrix, Error> {
    symbology.validate_size(size)?;
    let capacity = symbol_capacity(symbology, size)?;
    if payload.len() > capacity {
        return Err(Error::PayloadTooLarge {
            symbology,
            size,
            payload_len: payload.len(),
        });
    }
    match symbology {
        Symbology::Aztec => {
            let spec =
                aztec_spec_for_size(size).ok_or(Error::InvalidSymbolSize { symbology, size })?;
            encode_aztec(payload, spec)
        }
        Symbology::Qr => {
            let version =
                qr_version_for_size(size).ok_or(Error::InvalidSymbolSize { symbology, size })?;
            encode_qr(payload, size, version)
        }
    }
}

static AZTEC_CAPACITY_CACHE: OnceLock<Mutex<HashMap<u16, usize>>> = OnceLock::new();

fn aztec_capacity(size: u16, spec: AztecSpec) -> usize {
    let cache = AZTEC_CAPACITY_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Some(capacity) = cache
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .get(&size)
        .copied()
    {
        return capacity;
    }

    // All-0xFF is the worst case for Aztec byte encoding: every byte takes a
    // binary shift slot (8 bits) plus one binary shift header per run. The
    // high-level encoder can only do better for less adversarial payloads, so
    // the resulting capacity fits every raw payload of that length.
    let max_bits = aztec_total_bits(spec) as usize;
    let mut lo = 0usize;
    let mut hi = max_bits / 8;
    while lo < hi {
        let mid = lo + (hi - lo).div_ceil(2);
        let payload = vec![0xFFu8; mid];
        let fits = rxing::aztec::encoder::aztec_encoder::encode_bytes(
            &payload,
            AZTEC_EC_PERCENT,
            aztec_layer_param(spec),
        )
        .is_ok_and(|code| code.getSize() == spec.size as u32);
        if fits {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }

    cache
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .insert(size, lo);
    lo
}

fn qr_capacity(size: u16, version: i16) -> Result<usize, Error> {
    let bits = Bits::new(Version::Normal(version));
    let max_bits = bits
        .max_len(EcLevel::L)
        .map_err(|e| qr_error_with_len(e, size, 0))?;
    let length_bits = if version <= 9 { 8 } else { 16 };
    let header_bits = 4 + length_bits;
    Ok(max_bits.saturating_sub(header_bits) / 8)
}

/// Maximum payload byte length that fits in an exact symbol side `size` at the
/// chosen error correction level (Aztec 23%, QR level L byte mode).
///
/// For Aztec this is the worst-case raw binary capacity (all bytes requiring
/// binary shift), so every payload of the returned length fits.
pub fn symbol_capacity(symbology: Symbology, size: u16) -> Result<usize, Error> {
    match symbology {
        Symbology::Aztec => {
            let spec =
                aztec_spec_for_size(size).ok_or(Error::InvalidSymbolSize { symbology, size })?;
            Ok(aztec_capacity(size, spec))
        }
        Symbology::Qr => {
            let version =
                qr_version_for_size(size).ok_or(Error::InvalidSymbolSize { symbology, size })?;
            qr_capacity(size, version)
        }
    }
}

/// Usable module grid after a one-cell border, given the terminal `cols` x
/// `rows` in character cells.
///
/// - `module_scale == 1` (half-block): each cell holds 1 module column x 2
///   module rows, so the grid is `(cols - 2)` x `(rows - 2) * 2`.
/// - `module_scale == 2` (full cell, 2 columns per module): `(cols - 2) / 2` x
///   `(rows - 2)`.
///
/// An invalid scale returns `(0, 0)`; use [`auto_symbol`] for a typed error.
pub fn grid_modules(cols: u16, rows: u16, module_scale: u8) -> (u16, u16) {
    let cols = cols.saturating_sub(2);
    let rows = rows.saturating_sub(2);
    match module_scale {
        1 => (cols, rows.saturating_mul(2)),
        2 => (cols / 2, rows),
        _ => (0, 0),
    }
}

/// Terminal cells required (including the one-cell border) for a square
/// footprint of `footprint` modules at `module_scale`.
pub(crate) fn required_terminal_cells(footprint: u16, module_scale: u8) -> (u32, u32) {
    let f = u32::from(footprint);
    match module_scale {
        1 => (f + 2, f.div_ceil(2) + 2),
        2 => (2 * f + 2, f + 2),
        _ => (0, 0),
    }
}

/// Checks that a specific symbol size is valid and fits the terminal grid.
/// Returns the per-side footprint in modules (including QR quiet zone).
pub fn check_symbol_fits(
    symbology: Symbology,
    size: u16,
    cols: u16,
    rows: u16,
    module_scale: u8,
) -> Result<(), Error> {
    if !matches!(module_scale, 1 | 2) {
        return Err(Error::InvalidModuleScale(module_scale));
    }
    symbology.validate_size(size)?;
    let footprint = symbology.footprint(size);
    let (grid_cols, grid_rows) = grid_modules(cols, rows, module_scale);
    if footprint > grid_cols || footprint > grid_rows {
        let (required_cols, required_rows) = required_terminal_cells(footprint, module_scale);
        return Err(Error::SymbolDoesNotFit {
            symbology,
            size,
            footprint,
            required_cols,
            required_rows,
            cols,
            rows,
        });
    }
    Ok(())
}

/// Picks the largest valid symbol side that fits the usable module grid and is
/// at most 45 modules (reliability cap). QR candidates include the 4-module
/// quiet zone in the fit check; the returned size is the symbol side without
/// the quiet zone.
pub fn auto_symbol(
    cols: u16,
    rows: u16,
    module_scale: u8,
    symbology: Symbology,
) -> Result<u16, Error> {
    if !matches!(module_scale, 1 | 2) {
        return Err(Error::InvalidModuleScale(module_scale));
    }
    let (grid_cols, grid_rows) = grid_modules(cols, rows, module_scale);
    let candidates: Vec<u16> = valid_symbol_sizes(symbology)
        .into_iter()
        .filter(|size| *size <= MAX_AUTO_SYMBOL_SIDE)
        .collect();
    for &size in candidates.iter().rev() {
        let footprint = symbology.footprint(size);
        if footprint <= grid_cols && footprint <= grid_rows {
            return Ok(size);
        }
    }
    let min_size = candidates.first().copied().unwrap_or(1);
    let min_footprint = symbology.footprint(min_size);
    let (required_cols, required_rows) = required_terminal_cells(min_footprint, module_scale);
    Err(Error::NoSymbolFits {
        symbology,
        grid_cols,
        grid_rows,
        min_footprint,
        required_cols,
        required_rows,
    })
}

/// Adds the symbology quiet zone around a symbol matrix (4 white modules per
/// side for QR, none for Aztec).
pub fn pad_symbol(matrix: &Matrix, symbology: Symbology) -> Matrix {
    let quiet = usize::from(symbology.quiet_zone());
    if quiet == 0 {
        return matrix.clone();
    }
    let width = matrix.width + 2 * quiet;
    let height = matrix.height + 2 * quiet;
    let mut modules = vec![false; width * height];
    for y in 0..matrix.height {
        for x in 0..matrix.width {
            if matrix.modules[y * matrix.width + x] {
                modules[(y + quiet) * width + x + quiet] = true;
            }
        }
    }
    Matrix {
        width,
        height,
        modules,
    }
}
