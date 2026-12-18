//! Error type shared by the CLI library modules.

use std::fmt;

use crate::symbol::{valid_symbol_sizes, Symbology};

/// Error type for symbol encoding, sizing, argument parsing and CLI helpers.
#[derive(Debug)]
pub enum Error {
    InvalidSymbolSize {
        symbology: Symbology,
        size: u16,
    },
    PayloadTooLarge {
        symbology: Symbology,
        size: u16,
        payload_len: usize,
    },
    InvalidSymbolData {
        symbology: Symbology,
        size: u16,
        reason: String,
    },
    SymbolTooSmallForHeader {
        symbology: Symbology,
        size: u16,
        capacity: usize,
        min_capacity: usize,
        header_len: usize,
    },
    SymbolDoesNotFit {
        symbology: Symbology,
        size: u16,
        footprint: u16,
        required_cols: u32,
        required_rows: u32,
        cols: u16,
        rows: u16,
    },
    NoSymbolFits {
        symbology: Symbology,
        grid_cols: u16,
        grid_rows: u16,
        min_footprint: u16,
        required_cols: u32,
        required_rows: u32,
    },
    InvalidModuleScale(u8),
    InvalidSymbology(String),
    InvalidRenderer(String),
    InvalidArgument(String),
    InputTooLarge {
        limit: u32,
    },
    NotATerminal,
    Io(std::io::Error),
    Core(termbeam_core::Error),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::InvalidSymbolSize { symbology, size } => {
                let sizes = valid_symbol_sizes(*symbology)
                    .iter()
                    .map(u16::to_string)
                    .collect::<Vec<_>>()
                    .join(", ");
                write!(
                    f,
                    "invalid {symbology} symbol size {size}; valid sizes are: {sizes}"
                )
            }
            Error::PayloadTooLarge {
                symbology,
                size,
                payload_len,
            } => write!(
                f,
                "payload of {payload_len} bytes does not fit in a {symbology} symbol of size {size}"
            ),
            Error::InvalidSymbolData {
                symbology,
                size,
                reason,
            } => write!(
                f,
                "failed to encode {symbology} symbol of size {size}: {reason}"
            ),
            Error::SymbolTooSmallForHeader {
                symbology,
                size,
                capacity,
                min_capacity,
                header_len,
            } => write!(
                f,
                "{symbology} symbol size {size} has capacity {capacity} bytes, too small for a frame (need at least {min_capacity} bytes: {header_len}-byte header plus 1 body byte)"
            ),
            Error::SymbolDoesNotFit {
                symbology,
                size,
                footprint,
                required_cols,
                required_rows,
                cols,
                rows,
            } => write!(
                f,
                "{symbology} symbol size {size} (footprint {footprint} modules) does not fit: requires at least {required_cols} cols x {required_rows} rows, current terminal is {cols}x{rows}"
            ),
            Error::NoSymbolFits {
                symbology,
                grid_cols,
                grid_rows,
                min_footprint,
                required_cols,
                required_rows,
            } => write!(
                f,
                "no {symbology} symbol fits the terminal: usable module grid is {grid_cols}x{grid_rows}, smallest {symbology} footprint needs {min_footprint} modules per side (requires at least {required_cols} cols x {required_rows} rows)"
            ),
            Error::InvalidModuleScale(scale) => {
                write!(f, "invalid module scale {scale}; expected 1 or 2")
            }
            Error::InvalidSymbology(value) => {
                write!(
                    f,
                    "invalid symbology '{value}'; expected aztec or qr"
                )
            }
            Error::InvalidRenderer(value) => {
                write!(
                    f,
                    "invalid renderer '{value}'; expected auto, halfblock or ascii"
                )
            }
            Error::InvalidArgument(message) => write!(f, "{message}"),
            Error::InputTooLarge { limit } => write!(
                f,
                "input is too large: maximum is {limit} bytes (16 MiB)"
            ),
            Error::NotATerminal => write!(
                f,
                "stdout is not a terminal; streaming requires an interactive TTY (use --info to print parameters without rendering)"
            ),
            Error::Io(err) => write!(f, "{err}"),
            Error::Core(err) => write!(f, "core error: {err}"),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Error::Io(err) => Some(err),
            Error::Core(err) => Some(err),
            _ => None,
        }
    }
}

impl From<std::io::Error> for Error {
    fn from(err: std::io::Error) -> Self {
        Error::Io(err)
    }
}

impl From<termbeam_core::Error> for Error {
    fn from(err: termbeam_core::Error) -> Self {
        Error::Core(err)
    }
}
