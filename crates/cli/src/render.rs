//! Terminal renderer selection, sizing geometry and frame output.

use std::fmt;
use std::str::FromStr;

use crate::error::Error;
use crate::symbol::{grid_modules, pad_symbol, required_terminal_cells, Matrix, Symbology};

/// Requested renderer (`--renderer`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Renderer {
    Auto,
    HalfBlock,
    Ascii,
}

impl Renderer {
    pub const fn as_str(self) -> &'static str {
        match self {
            Renderer::Auto => "auto",
            Renderer::HalfBlock => "halfblock",
            Renderer::Ascii => "ascii",
        }
    }
}

impl fmt::Display for Renderer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for Renderer {
    type Err = Error;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        if s.eq_ignore_ascii_case("auto") {
            Ok(Renderer::Auto)
        } else if s.eq_ignore_ascii_case("halfblock")
            || s.eq_ignore_ascii_case("half-block")
            || s.eq_ignore_ascii_case("half_block")
        {
            Ok(Renderer::HalfBlock)
        } else if s.eq_ignore_ascii_case("ascii") {
            Ok(Renderer::Ascii)
        } else {
            Err(Error::InvalidRenderer(s.to_string()))
        }
    }
}

/// Resolved renderer actually used for drawing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RenderMode {
    HalfBlock,
    Ascii,
}

impl RenderMode {
    pub const fn as_str(self) -> &'static str {
        match self {
            RenderMode::HalfBlock => "halfblock",
            RenderMode::Ascii => "ascii",
        }
    }
}

impl fmt::Display for RenderMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Resolves `--renderer auto`: Unicode half-block when the locale is UTF-8 and
/// `TERM` is not `dumb`, otherwise pure ASCII.
pub fn resolve_renderer(requested: Renderer, utf8_locale: bool, term_is_dumb: bool) -> RenderMode {
    match requested {
        Renderer::Auto => {
            if utf8_locale && !term_is_dumb {
                RenderMode::HalfBlock
            } else {
                RenderMode::Ascii
            }
        }
        Renderer::HalfBlock => RenderMode::HalfBlock,
        Renderer::Ascii => RenderMode::Ascii,
    }
}

/// Returns true if LC_ALL, LC_CTYPE or LANG (first non-empty) names UTF-8.
pub fn locale_is_utf8() -> bool {
    let value = ["LC_ALL", "LC_CTYPE", "LANG"]
        .iter()
        .find_map(|key| std::env::var(key).ok().filter(|v| !v.is_empty()));
    match value {
        Some(v) => {
            let lower = v.to_ascii_lowercase();
            lower.contains("utf-8") || lower.contains("utf8") || lower.contains("utf_8")
        }
        None => false,
    }
}

/// Returns true if `TERM` is exactly `dumb`.
pub fn term_is_dumb() -> bool {
    std::env::var("TERM").is_ok_and(|v| v == "dumb")
}

/// Actual module geometry used for rendering and therefore auto sizing.
///
/// ASCII mode always renders each module as two characters (2 columns x 1 row),
/// even with `--module-scale 1`, so its geometry is the scale-2 geometry.
pub fn effective_module_scale(mode: RenderMode, module_scale: u8) -> u8 {
    match mode {
        RenderMode::Ascii => 2,
        RenderMode::HalfBlock => module_scale,
    }
}

/// Renders the symbol centered in the terminal as plain row strings (no ANSI
/// escapes), including wide screen fill. Each returned string is exactly `cols`
/// display cells wide and there are exactly `rows` strings.
///
/// `symbol` must be an unpadded matrix from [`encode_symbol`]; the QR quiet zone
/// is added here. In ASCII mode every returned character is 7-bit ASCII.
pub fn render_rows(
    symbol: &Matrix,
    symbology: Symbology,
    cols: u16,
    rows: u16,
    mode: RenderMode,
    module_scale: u8,
) -> Result<Vec<String>, Error> {
    if !matches!(module_scale, 1 | 2) {
        return Err(Error::InvalidModuleScale(module_scale));
    }
    let padded = pad_symbol(symbol, symbology);
    let footprint = if padded.width == padded.height && padded.width <= u16::MAX as usize {
        padded.width as u16
    } else {
        return Err(Error::InvalidSymbolData {
            symbology,
            size: symbol.width as u16,
            reason: "symbol matrix must be square and non-empty".to_string(),
        });
    };
    let geom_scale = effective_module_scale(mode, module_scale);
    let (grid_cols, grid_rows) = grid_modules(cols, rows, geom_scale);
    if footprint > grid_cols || footprint > grid_rows {
        let (required_cols, required_rows) = required_terminal_cells(footprint, geom_scale);
        return Err(Error::SymbolDoesNotFit {
            symbology,
            size: symbol.width as u16,
            footprint,
            required_cols,
            required_rows,
            cols,
            rows,
        });
    }

    let f = padded.width;
    let cols_usize = usize::from(cols);
    let rows_usize = usize::from(rows);
    let grid_cols = usize::from(grid_cols);
    let grid_rows = usize::from(grid_rows);
    let ox = (grid_cols - f) / 2;
    let oy = (grid_rows - f) / 2;

    let mut lines = Vec::with_capacity(rows_usize);
    if mode == RenderMode::HalfBlock && module_scale == 1 {
        for r in 0..rows_usize {
            let mut line = String::with_capacity(cols_usize * 3);
            for c in 0..cols_usize {
                let (top, bottom) = if (1..rows_usize.saturating_sub(1)).contains(&r)
                    && (1..cols_usize.saturating_sub(1)).contains(&c)
                {
                    let ux = c - 1;
                    let gy_top = (r - 1) * 2;
                    let gy_bottom = gy_top + 1;
                    let module = |gy: usize| -> bool {
                        if ux >= ox && ux < ox + f && gy >= oy && gy < oy + f {
                            padded.modules[(gy - oy) * f + (ux - ox)]
                        } else {
                            false
                        }
                    };
                    (module(gy_top), module(gy_bottom))
                } else {
                    (false, false)
                };
                let ch = match (top, bottom) {
                    (true, true) => '█',
                    (true, false) => '▀',
                    (false, true) => '▄',
                    (false, false) => ' ',
                };
                line.push(ch);
            }
            lines.push(line);
        }
    } else {
        // Scale-2 geometry: each module is two terminal columns wide and one
        // full row tall (square cells); ASCII always uses this geometry.
        for r in 0..rows_usize {
            let mut cells = vec![' '; cols_usize];
            if (1..rows_usize.saturating_sub(1)).contains(&r) {
                let uy = r - 1;
                if uy >= oy && uy < oy + f {
                    for mx in 0..grid_cols {
                        let start = 1 + mx * 2;
                        if start + 1 >= cols_usize {
                            break;
                        }
                        let dark = if mx >= ox && mx < ox + f {
                            padded.modules[(uy - oy) * f + (mx - ox)]
                        } else {
                            false
                        };
                        let (c0, c1) = match (mode, dark) {
                            (RenderMode::Ascii, true) => ('#', '#'),
                            (RenderMode::Ascii, false) => (' ', ' '),
                            (RenderMode::HalfBlock, true) => ('█', '█'),
                            (RenderMode::HalfBlock, false) => (' ', ' '),
                        };
                        if start + 1 < cols_usize {
                            cells[start] = c0;
                            cells[start + 1] = c1;
                        }
                    }
                }
            }
            lines.push(cells.into_iter().collect());
        }
    }
    Ok(lines)
}

/// Builds one complete frame string with cursor-home and renderer-appropriate
/// SGR prefix, ready for a single `write_all`.
///
/// Half-block frames start with exactly one SGR sequence (`\x1b[H\x1b[30;107m`,
/// black foreground, bright white background). ASCII frames contain no color
/// SGR or non-ASCII data, only the cursor-home escape prefix and pure 7-bit
/// ASCII cells.
pub fn render_frame(
    symbol: &Matrix,
    symbology: Symbology,
    cols: u16,
    rows: u16,
    mode: RenderMode,
    module_scale: u8,
) -> Result<String, Error> {
    let lines = render_rows(symbol, symbology, cols, rows, mode, module_scale)?;
    let mut frame = String::new();
    match mode {
        RenderMode::HalfBlock => frame.push_str("\x1b[H\x1b[30;107m"),
        RenderMode::Ascii => frame.push_str("\x1b[H"),
    }
    frame.push_str(&lines.join("\r\n"));
    Ok(frame)
}

/// Terminal setup sequence written once before streaming.
pub fn enter_terminal_sequence(mode: RenderMode) -> &'static str {
    match mode {
        RenderMode::HalfBlock => "\x1b[?1049h\x1b[?25l\x1b[?7l\x1b[30;107m\x1b[2J\x1b[H",
        RenderMode::Ascii => "\x1b[?1049h\x1b[?25l\x1b[?7l\x1b[2J\x1b[H",
    }
}

/// Terminal restore sequence: reset colours, re-enable autowrap, show cursor,
/// leave alternate screen.
pub const RESTORE_TERMINAL_SEQUENCE: &str = "\x1b[0m\x1b[?7h\x1b[?25h\x1b[?1049l";
