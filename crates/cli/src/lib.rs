//! CLI library for termbeam: symbol encoding, terminal rendering and sizing.
//!
//! Frame payload bytes are encoded as raw binary data: Aztec uses the ISO-8859-1
//! byte stream (binary shift for non-text bytes, no ECI), QR uses byte mode at
//! error correction level L.

mod args;
mod config;
mod error;
mod render;
mod runtime;
mod symbol;

pub use args::{
    parse_args, CliOptions, EncryptionChoice, ParsedArgs, DEFAULT_FPS, DEFAULT_MODULE_SCALE,
    MAX_FPS, MIN_FPS,
};
pub use config::{
    load_default_password, parse_config, read_password_file, resolve_password, SYSTEM_CONFIG_ENV,
    SYSTEM_CONFIG_PATH,
};
pub use error::Error;
pub use render::{
    effective_module_scale, enter_terminal_sequence, locale_is_utf8, render_frame, render_rows,
    resolve_renderer, term_is_dumb, RenderMode, Renderer, RESTORE_TERMINAL_SEQUENCE,
};
pub use runtime::{
    random_session_id, read_input, schedule_slot, slot_deadline, slot_for_elapsed, MAX_PLAIN_BYTES,
};
pub use symbol::{
    auto_symbol, check_symbol_fits, encode_symbol, grid_modules, pad_symbol, symbol_capacity,
    valid_symbol_sizes, Matrix, Symbology, AZTEC_EC_PERCENT, MAX_AUTO_SYMBOL_SIDE, QR_QUIET_ZONE,
};
pub use termbeam_core::{DEFAULT_KDF_ITERATIONS, ENCRYPTED_HEADER_LEN, HEADER_LEN};

#[cfg(test)]
mod tests;
