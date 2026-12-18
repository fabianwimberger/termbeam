use std::env;
use std::fmt::Write as FmtWrite;
use std::io::{self, IsTerminal, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use termbeam::{
    auto_symbol, check_symbol_fits, effective_module_scale, encode_symbol, enter_terminal_sequence,
    locale_is_utf8, parse_args, random_session_id, render_frame, resolve_password,
    resolve_renderer, schedule_slot, slot_deadline, symbol_capacity, term_is_dumb, CliOptions,
    Error, ParsedArgs, RenderMode, Symbology, ENCRYPTED_HEADER_LEN, HEADER_LEN,
    RESTORE_TERMINAL_SEQUENCE,
};

fn main() {
    if let Err(err) = run() {
        eprintln!("termbeam: error: {err}");
        std::process::exit(1);
    }
}

fn run() -> Result<(), Error> {
    match parse_args(env::args().skip(1))? {
        ParsedArgs::Help => {
            print!("{HELP}");
            Ok(())
        }
        ParsedArgs::Version => {
            println!("termbeam {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        ParsedArgs::Run(options) => execute(options),
    }
}

const HELP: &str = "\
termbeam - one-way optical transfer from the terminal to a phone

USAGE:
    termbeam [OPTIONS] <FILE|->

ARGUMENTS:
    <FILE|->            Input file to send, or '-' to read from stdin (max 16 MiB)

OPTIONS:
    --fps <N>           Frames per second, 1..=30 (default: 12)
    --symbol <N>        Force symbol side in modules (validated against terminal)
    --module-scale <N>  1 = half-block cells, 2 = square 2-column modules (default: 1)
    --renderer <MODE>   auto, halfblock (alias half-block) or ascii (default: auto)
    --symbology <NAME>  aztec or qr (default: aztec)
    --encrypt           Encrypt frames; prompt for a passphrase if none is configured
    --no-encrypt        Disable encryption even if a default config sets a password
    --password-file <F> Read the passphrase from the first line of FILE
    --config <FILE>     Read settings (password = ...) from FILE
    --info              Print transfer parameters and exit without rendering
    -h, --help          Print this help and exit
    -V, --version       Print version and exit

By default a password in /etc/termbeam/termbeam.conf or
~/.config/termbeam/termbeam.conf enables AES-256-GCM encryption.

Half-block rendering needs a UTF-8 terminal; auto falls back to ASCII when the
locale is not UTF-8 or TERM=dumb. Streaming requires stdout to be a terminal.
Press Ctrl-C to stop.
";

#[derive(Debug, Clone, Copy)]
struct TransferParams {
    symbology: Symbology,
    symbol: u16,
    capacity: usize,
    block_size: u16,
}

fn current_terminal_size() -> (u16, u16) {
    if let Some((width, height)) = terminal_size::terminal_size() {
        if width.0 > 0 && height.0 > 0 {
            return (width.0, height.0);
        }
    }
    let env_dim = |name: &str, fallback: u16| -> u16 {
        env::var(name)
            .ok()
            .and_then(|value| value.parse::<u16>().ok())
            .filter(|value| *value > 0)
            .unwrap_or(fallback)
    };
    (env_dim("COLUMNS", 80), env_dim("LINES", 24))
}

fn select_symbol(
    options: &CliOptions,
    cols: u16,
    rows: u16,
    geometry_scale: u8,
    header_len: usize,
) -> Result<TransferParams, Error> {
    let symbology = options.symbology;
    let symbol = match options.symbol {
        Some(size) => {
            check_symbol_fits(symbology, size, cols, rows, geometry_scale)?;
            size
        }
        None => auto_symbol(cols, rows, geometry_scale, symbology)?,
    };
    let capacity = symbol_capacity(symbology, symbol)?;
    let min_capacity = header_len + 1;
    if capacity < min_capacity {
        return Err(Error::SymbolTooSmallForHeader {
            symbology,
            size: symbol,
            capacity,
            min_capacity,
            header_len,
        });
    }
    let block_size =
        u16::try_from(capacity - header_len).map_err(|_| Error::InvalidSymbolData {
            symbology,
            size: symbol,
            reason: "block size exceeds u16::MAX".to_string(),
        })?;
    Ok(TransferParams {
        symbology,
        symbol,
        capacity,
        block_size,
    })
}

fn execute(options: CliOptions) -> Result<(), Error> {
    if !options.info && !io::stdout().is_terminal() {
        return Err(Error::NotATerminal);
    }
    let password = resolve_password(&options)?;
    let plain = termbeam::read_input(&options.input)?;
    let mode = resolve_renderer(options.renderer, locale_is_utf8(), term_is_dumb());
    let geometry_scale = effective_module_scale(mode, options.module_scale);
    let (cols, rows) = current_terminal_size();
    let header_len = if password.is_some() {
        ENCRYPTED_HEADER_LEN
    } else {
        HEADER_LEN
    };
    let params = select_symbol(&options, cols, rows, geometry_scale, header_len)?;
    let session_id = random_session_id()?;
    let sender = if let Some(password) = &password {
        termbeam_core::prepare_encrypted(
            &plain,
            params.block_size,
            session_id,
            password.as_slice(),
        )?
    } else {
        termbeam_core::prepare(&plain, params.block_size, session_id)?
    };
    // The passphrase is no longer needed once the sender is prepared; drop it
    // before any long-running rendering loop so it is zeroized promptly.
    drop(password);

    if options.info {
        print_info(&options, &params, &sender, cols, rows)?;
        return Ok(());
    }

    let summary = stream(&options, &params, &sender, cols, rows, mode)?;
    let plain_len = sender.plain_len();
    let compressed_len = sender.compressed_len();
    let k = sender.k();
    let elapsed_secs = summary.elapsed.as_secs_f64();
    let achieved_fps = if elapsed_secs > 0.0 {
        summary.frames as f64 / elapsed_secs
    } else {
        0.0
    };
    eprintln!(
        "termbeam: file {plain_len} bytes (compressed {compressed_len} bytes), {} symbol {symbol} modules, block_size {block_size}, k {k}, {} frames in {elapsed_secs:.1}s, achieved {achieved_fps:.2} fps",
        params.symbology,
        summary.frames,
        symbol = params.symbol,
        block_size = params.block_size,
    );
    Ok(())
}

fn print_info(
    options: &CliOptions,
    params: &TransferParams,
    sender: &termbeam_core::Sender,
    cols: u16,
    rows: u16,
) -> Result<(), Error> {
    let mut hash_hex = String::with_capacity(16);
    for byte in sender.hash_prefix() {
        write!(hash_hex, "{byte:02x}").expect("writing to String cannot fail");
    }
    let stdout = io::stdout();
    let mut out = stdout.lock();
    writeln!(out, "symbology: {}", params.symbology)?;
    writeln!(out, "symbol: {}", params.symbol)?;
    writeln!(out, "capacity: {}", params.capacity)?;
    writeln!(out, "block_size: {}", params.block_size)?;
    writeln!(out, "k: {}", sender.k())?;
    writeln!(out, "plain_len: {}", sender.plain_len())?;
    writeln!(out, "compressed_len: {}", sender.compressed_len())?;
    writeln!(out, "hash_prefix: {hash_hex}")?;
    writeln!(out, "session_id: {}", sender.session_id())?;
    if let Some(info) = sender.encryption() {
        writeln!(out, "encrypted: yes")?;
        writeln!(out, "kdf_iterations: {}", info.iterations)?;
    }
    writeln!(out, "fps: {}", options.fps)?;
    writeln!(out, "grid: {cols}x{rows}")?;
    out.flush()?;
    Ok(())
}

struct StreamSummary {
    frames: u64,
    elapsed: Duration,
}

struct TerminalGuard;

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        let mut out = io::stdout();
        let _ = out.write_all(RESTORE_TERMINAL_SEQUENCE.as_bytes());
        let _ = out.flush();
    }
}

fn sleep_until(deadline: Instant, running: &AtomicBool) -> bool {
    loop {
        if !running.load(Ordering::Relaxed) {
            return false;
        }
        let now = Instant::now();
        if now >= deadline {
            return true;
        }
        let remaining = deadline - now;
        // Sleep in short slices so Ctrl-C is responsive even at low fps; the
        // deadline itself is fixed (not relative to wake time), so no drift.
        std::thread::sleep(remaining.min(Duration::from_millis(20)));
    }
}

fn stream(
    options: &CliOptions,
    params: &TransferParams,
    sender: &termbeam_core::Sender,
    cols: u16,
    rows: u16,
    mode: RenderMode,
) -> Result<StreamSummary, Error> {
    let running = Arc::new(AtomicBool::new(true));
    let handler_flag = Arc::clone(&running);
    ctrlc::set_handler(move || {
        handler_flag.store(false, Ordering::SeqCst);
    })
    .map_err(|err| {
        Error::Io(io::Error::other(format!(
            "cannot install Ctrl-C handler: {err}"
        )))
    })?;

    let start = Instant::now();
    let mut frames = 0u64;
    {
        let _guard = TerminalGuard;
        let mut out = io::stdout().lock();
        out.write_all(enter_terminal_sequence(mode).as_bytes())?;
        out.flush()?;

        let mut slot = 0u64;
        while running.load(Ordering::SeqCst) {
            let now = Instant::now();
            let elapsed = now.saturating_duration_since(start);
            slot = schedule_slot(slot, elapsed, options.fps);
            let deadline = slot_deadline(start, options.fps, slot);
            if now < deadline && !sleep_until(deadline, &running) {
                break;
            }
            if !running.load(Ordering::SeqCst) {
                break;
            }

            let seq = u32::try_from(slot).unwrap_or(u32::MAX);
            let payload = sender.frame(seq);
            let matrix = encode_symbol(&payload, params.symbology, params.symbol)?;
            let frame = render_frame(
                &matrix,
                params.symbology,
                cols,
                rows,
                mode,
                options.module_scale,
            )?;
            out.write_all(frame.as_bytes())?;
            out.flush()?;
            frames += 1;
            slot += 1;
        }
    }
    let elapsed = start.elapsed();
    Ok(StreamSummary { frames, elapsed })
}
