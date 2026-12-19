use std::env;
use std::ffi::OsString;
use std::fmt;
use std::fs::{self, File};
#[cfg(not(unix))]
use std::io::Read;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime};

use termbeam_core::{Progress, PushOutcome, Receiver};
use termbeam_decode::{decode_image_bytes, decode_rgb24};
use zeroize::Zeroizing;

static INTERRUPTED: AtomicBool = AtomicBool::new(false);

fn main() {
    match run(env::args().skip(1)) {
        Ok(()) => {}
        Err(CliError::Interrupted) => {
            eprintln!("termbeam-decode: interrupted");
            process::exit(130);
        }
        Err(err) => {
            eprintln!("termbeam-decode: error: {err}");
            process::exit(1);
        }
    }
}

const HELP: &str = "\
termbeam-decode - recover a termbeam transfer from screen captures

USAGE:
    termbeam-decode [OPTIONS] [IMAGE...]

ARGUMENTS:
    [IMAGE...]             Image files (PNG, JPEG) to decode in one pass

OPTIONS:
    -o, --output <FILE>    Write recovered payload to FILE ('-' = stdout, default)
        --watch <FILE>     Poll a screenshot file for new versions until complete
        --raw <WxH>        Read raw RGB24 frames of WxH pixels from stdin
        --repeat           With IMAGE inputs: cycle through the images until complete
        --timeout <SECONDS>  Stop with an error if not complete in time (watch/repeat/raw)
        --poll-ms <N>      Poll interval for --watch in milliseconds (default: 50)
        --password-file <F> Decrypt with the passphrase on the first line of FILE
        --config <FILE>    Read password = ... from FILE for decryption
    -h, --help             Print this help and exit
    -V, --version          Print version and exit

At most one input source may be used: IMAGE files, --watch, or --raw.
Progress and summaries go to stderr; the recovered payload goes to output.
--repeat loops until complete, timeout or Ctrl-C; combine it with --timeout
when repeating static images that cannot complete the transfer.
--raw reads exactly W*H*3 bytes per frame.
";

const MAX_RAW_DIMENSION: u32 = 32_768;
const MAX_RAW_PIXELS: u64 = 64_000_000;

#[derive(Debug)]
enum CliError {
    Usage(String),
    Io { context: String, source: io::Error },
    Decode(termbeam_decode::Error),
    Core(termbeam_core::Error),
    Runtime(String),
    TimedOut { timeout: Duration },
    Incomplete { progress: Progress },
    Interrupted,
}

impl fmt::Display for CliError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CliError::Usage(message) => write!(f, "{message}"),
            CliError::Io { context, source } => write!(f, "{context}: {source}"),
            CliError::Decode(err) => write!(f, "{err}"),
            CliError::Core(err) => write!(f, "core error: {err}"),
            CliError::Runtime(message) => write!(f, "{message}"),
            CliError::TimedOut { timeout } => write!(
                f,
                "timed out after {}s before transfer completed",
                timeout.as_secs_f64()
            ),
            CliError::Incomplete { progress } => write!(
                f,
                "incomplete transfer: frames seen {}, solved {}/{}",
                progress.frames_seen, progress.solved, progress.k
            ),
            CliError::Interrupted => write!(f, "interrupted"),
        }
    }
}

impl std::error::Error for CliError {}

impl From<termbeam_decode::Error> for CliError {
    fn from(err: termbeam_decode::Error) -> Self {
        CliError::Decode(err)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Output {
    Stdout,
    File(PathBuf),
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Source {
    Images(Vec<PathBuf>),
    Watch(PathBuf),
    Raw {
        width: u32,
        height: u32,
        frame_bytes: usize,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Options {
    source: Source,
    output: Output,
    repeat: bool,
    timeout: Option<Duration>,
    poll_ms: u64,
    password_file: Option<PathBuf>,
    config: Option<PathBuf>,
}

enum Parsed {
    Run(Options),
    Help,
    Version,
}

fn parse_args<I, S>(args: I) -> Result<Parsed, CliError>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let args: Vec<String> = args
        .into_iter()
        .map(|arg| arg.as_ref().to_string())
        .collect();
    let mut images: Vec<PathBuf> = Vec::new();
    let mut watch: Option<PathBuf> = None;
    let mut raw: Option<(u32, u32)> = None;
    let mut output = Output::Stdout;
    let mut repeat = false;
    let mut timeout: Option<Duration> = None;
    let mut poll_ms: u64 = 50;
    let mut password_file: Option<PathBuf> = None;
    let mut config: Option<PathBuf> = None;
    let mut help = false;
    let mut version = false;
    let mut only_positional = false;
    let mut index = 0usize;

    while index < args.len() {
        let arg = args[index].clone();
        index += 1;

        if !only_positional && arg == "--" {
            only_positional = true;
            continue;
        }
        if !only_positional && arg.starts_with("--") {
            let (name, inline) = match arg.split_once('=') {
                Some((name, value)) => (name.to_string(), Some(value.to_string())),
                None => (arg.clone(), None),
            };
            match name.as_str() {
                "--help" => {
                    if inline.is_some() {
                        return Err(CliError::Usage("--help does not take a value".to_string()));
                    }
                    help = true;
                }
                "--version" => {
                    if inline.is_some() {
                        return Err(CliError::Usage(
                            "--version does not take a value".to_string(),
                        ));
                    }
                    version = true;
                }
                "--repeat" => {
                    if inline.is_some() {
                        return Err(CliError::Usage(
                            "--repeat does not take a value".to_string(),
                        ));
                    }
                    repeat = true;
                }
                "--output" => {
                    let value = take_value(&args, &mut index, "--output", inline)?;
                    output = parse_output(&value);
                }
                "--watch" => {
                    let value = take_value(&args, &mut index, "--watch", inline)?;
                    if watch.is_some() {
                        return Err(CliError::Usage(
                            "--watch may be given only once".to_string(),
                        ));
                    }
                    watch = Some(PathBuf::from(value));
                }
                "--raw" => {
                    let value = take_value(&args, &mut index, "--raw", inline)?;
                    if raw.is_some() {
                        return Err(CliError::Usage("--raw may be given only once".to_string()));
                    }
                    raw = Some(parse_raw_dims(&value)?);
                }
                "--timeout" => {
                    let value = take_value(&args, &mut index, "--timeout", inline)?;
                    timeout = Some(parse_timeout(&value)?);
                }
                "--poll-ms" => {
                    let value = take_value(&args, &mut index, "--poll-ms", inline)?;
                    poll_ms = parse_poll_ms(&value)?;
                }
                "--password-file" => {
                    let value = take_value(&args, &mut index, "--password-file", inline)?;
                    if password_file.is_some() {
                        return Err(CliError::Usage(
                            "--password-file may be given only once".to_string(),
                        ));
                    }
                    password_file = Some(PathBuf::from(value));
                }
                "--config" => {
                    let value = take_value(&args, &mut index, "--config", inline)?;
                    if config.is_some() {
                        return Err(CliError::Usage(
                            "--config may be given only once".to_string(),
                        ));
                    }
                    config = Some(PathBuf::from(value));
                }
                _ => {
                    return Err(CliError::Usage(format!(
                        "unknown option '{name}'; run with --help for usage"
                    )));
                }
            }
            continue;
        }
        if !only_positional && arg.starts_with('-') && arg != "-" {
            if arg == "-h" {
                help = true;
            } else if arg == "-V" {
                version = true;
            } else if arg == "-o" {
                let value = take_value(&args, &mut index, "-o", None)?;
                output = parse_output(&value);
            } else if let Some(value) = arg.strip_prefix("-o=") {
                output = parse_output(value);
            } else {
                return Err(CliError::Usage(format!(
                    "unknown option '{arg}'; run with --help for usage"
                )));
            }
            continue;
        }
        images.push(PathBuf::from(arg));
    }

    if help {
        return Ok(Parsed::Help);
    }
    if version {
        return Ok(Parsed::Version);
    }

    let source_count =
        usize::from(!images.is_empty()) + usize::from(watch.is_some()) + usize::from(raw.is_some());
    if source_count == 0 {
        return Err(CliError::Usage(
            "missing input: provide IMAGE files, --watch FILE, or --raw WxH".to_string(),
        ));
    }
    if source_count > 1 {
        return Err(CliError::Usage(
            "at most one input source may be used: IMAGE files, --watch FILE, or --raw WxH"
                .to_string(),
        ));
    }

    let source = if let Some(path) = watch {
        if repeat {
            return Err(CliError::Usage(
                "--repeat requires IMAGE inputs".to_string(),
            ));
        }
        Source::Watch(path)
    } else if let Some((width, height)) = raw {
        if repeat {
            return Err(CliError::Usage(
                "--repeat requires IMAGE inputs".to_string(),
            ));
        }
        let frame_bytes = (width as usize)
            .checked_mul(height as usize)
            .and_then(|pixels| pixels.checked_mul(3))
            .ok_or_else(|| {
                CliError::Usage(format!("raw dimensions {width}x{height} are too large"))
            })?;
        Source::Raw {
            width,
            height,
            frame_bytes,
        }
    } else {
        Source::Images(images)
    };

    if password_file.is_some() && config.is_some() {
        return Err(CliError::Usage(
            "use either --config or --password-file, not both".to_string(),
        ));
    }

    Ok(Parsed::Run(Options {
        source,
        output,
        repeat,
        timeout,
        poll_ms,
        password_file,
        config,
    }))
}

fn take_value(
    args: &[String],
    index: &mut usize,
    option: &str,
    inline: Option<String>,
) -> Result<String, CliError> {
    if let Some(value) = inline {
        return Ok(value);
    }
    let value = args
        .get(*index)
        .cloned()
        .ok_or_else(|| CliError::Usage(format!("option {option} requires a value")))?;
    *index += 1;
    Ok(value)
}

fn parse_output(value: &str) -> Output {
    if value == "-" {
        Output::Stdout
    } else {
        Output::File(PathBuf::from(value))
    }
}

fn parse_raw_dims(value: &str) -> Result<(u32, u32), CliError> {
    let (width_text, height_text) = value
        .split_once('x')
        .or_else(|| value.split_once('X'))
        .ok_or_else(|| {
            CliError::Usage(format!(
                "invalid value '{value}' for option --raw; expected WxH (for example 1280x720)"
            ))
        })?;
    let parse_dim = |label: &str, text: &str| -> Result<u32, CliError> {
        text.parse::<u32>().map_err(|_| {
            CliError::Usage(format!(
                "invalid {label} '{text}' for option --raw in '{value}'"
            ))
        })
    };
    let width = parse_dim("width", width_text)?;
    let height = parse_dim("height", height_text)?;
    if width == 0 || height == 0 {
        return Err(CliError::Usage(format!(
            "invalid dimensions '{value}' for option --raw; width and height must be > 0"
        )));
    }
    if width > MAX_RAW_DIMENSION || height > MAX_RAW_DIMENSION {
        return Err(CliError::Usage(format!(
            "raw dimensions {width}x{height} exceed the maximum side length {MAX_RAW_DIMENSION}"
        )));
    }
    let pixels = u64::from(width) * u64::from(height);
    if pixels > MAX_RAW_PIXELS {
        return Err(CliError::Usage(format!(
            "raw dimensions {width}x{height} exceed the maximum of {MAX_RAW_PIXELS} pixels"
        )));
    }
    Ok((width, height))
}

fn parse_timeout(value: &str) -> Result<Duration, CliError> {
    let seconds: f64 = value.parse().map_err(|_| {
        CliError::Usage(format!(
            "invalid value '{value}' for option --timeout; expected seconds > 0"
        ))
    })?;
    if !seconds.is_finite() || seconds <= 0.0 {
        return Err(CliError::Usage(format!(
            "invalid value '{value}' for option --timeout; expected seconds > 0"
        )));
    }
    Duration::try_from_secs_f64(seconds).map_err(|_| {
        CliError::Usage(format!(
            "invalid value '{value}' for option --timeout; value is out of range"
        ))
    })
}

fn parse_poll_ms(value: &str) -> Result<u64, CliError> {
    let millis: u64 = value.parse().map_err(|_| {
        CliError::Usage(format!(
            "invalid value '{value}' for option --poll-ms; expected an integer > 0"
        ))
    })?;
    if millis == 0 {
        return Err(CliError::Usage(
            "invalid value '0' for option --poll-ms; expected an integer > 0".to_string(),
        ));
    }
    Ok(millis)
}

fn run<I: IntoIterator<Item = String>>(args: I) -> Result<(), CliError> {
    match parse_args(args)? {
        Parsed::Help => {
            let mut stdout = io::stdout().lock();
            stdout
                .write_all(HELP.as_bytes())
                .map_err(|err| CliError::Io {
                    context: "failed to write help to stdout".to_string(),
                    source: err,
                })?;
            stdout.flush().map_err(|err| CliError::Io {
                context: "failed to flush stdout".to_string(),
                source: err,
            })?;
            Ok(())
        }
        Parsed::Version => {
            let line = format!("termbeam-decode {}\n", env!("CARGO_PKG_VERSION"));
            let mut stdout = io::stdout().lock();
            stdout
                .write_all(line.as_bytes())
                .map_err(|err| CliError::Io {
                    context: "failed to write version to stdout".to_string(),
                    source: err,
                })?;
            stdout.flush().map_err(|err| CliError::Io {
                context: "failed to flush stdout".to_string(),
                source: err,
            })?;
            Ok(())
        }
        Parsed::Run(options) => execute(options),
    }
}

fn execute(options: Options) -> Result<(), CliError> {
    ctrlc::set_handler(|| INTERRUPTED.store(true, Ordering::SeqCst))
        .map_err(|err| CliError::Runtime(format!("failed to install Ctrl-C handler: {err}")))?;

    let password = resolve_password(&options)?;
    let mut scanner = Scanner::new(password.as_ref().map(|password| password.as_slice()));
    // The receiver keeps its own zeroized copy; drop this one before any
    // long-running watch/repeat/raw decode loop.
    drop(password);
    let plain = match &options.source {
        Source::Images(images) => {
            if options.repeat {
                run_repeat(images, &options, &mut scanner)?
            } else {
                run_once(images, &mut scanner)?
            }
        }
        Source::Watch(path) => run_watch(path, &options, &mut scanner)?,
        Source::Raw {
            width,
            height,
            frame_bytes,
        } => run_raw(*width, *height, *frame_bytes, &options, &mut scanner)?,
    };

    let Some(plain) = plain else {
        return Err(CliError::Incomplete {
            progress: scanner.receiver.progress(),
        });
    };

    let output_desc = emit_output(&options.output, &plain)?;
    let progress = scanner.receiver.progress();
    eprintln!(
        "termbeam-decode: complete: frames seen {}, solved {}/{}, plain {} bytes, output {} (duplicates {}, rejected {})",
        progress.frames_seen,
        progress.solved,
        progress.k,
        plain.len(),
        output_desc,
        scanner.duplicates,
        scanner.rejected
    );
    Ok(())
}

struct Scanner {
    receiver: Receiver,
    duplicates: u32,
    rejected: u32,
    last_reported: Option<(u32, u16, u16)>,
    first_decode_reported: bool,
}

impl Scanner {
    fn new(password: Option<&[u8]>) -> Self {
        let mut receiver = Receiver::new();
        if let Some(password) = password {
            receiver.set_password(Some(password));
        }
        Self {
            receiver,
            duplicates: 0,
            rejected: 0,
            last_reported: None,
            first_decode_reported: false,
        }
    }

    fn process(&mut self, payloads: &[Vec<u8>]) -> Result<Option<Vec<u8>>, CliError> {
        for payload in payloads {
            match self.receiver.push(payload) {
                Ok(PushOutcome::Accepted) => {}
                Ok(PushOutcome::Duplicate) => {
                    self.duplicates = self.duplicates.saturating_add(1);
                }
                Err(_) => {
                    self.rejected = self.rejected.saturating_add(1);
                }
            }
            match self.receiver.try_finish() {
                Ok(Some(plain)) => {
                    self.report_progress();
                    return Ok(Some(plain));
                }
                Ok(None) => {}
                Err(err) => return Err(CliError::Core(err)),
            }
        }
        self.report_progress();
        Ok(None)
    }

    fn report_progress(&mut self) {
        let progress = self.receiver.progress();
        let key = (progress.frames_seen, progress.solved, progress.k);
        let first = !self.first_decode_reported;
        if !first && self.last_reported == Some(key) {
            return;
        }
        self.first_decode_reported = true;
        self.last_reported = Some(key);
        eprintln!(
            "termbeam-decode: progress: frames seen {}, solved {}/{}, rejected {}",
            progress.frames_seen, progress.solved, progress.k, self.rejected
        );
    }
}

fn resolve_password(options: &Options) -> Result<Option<Zeroizing<Vec<u8>>>, CliError> {
    if let Some(path) = &options.password_file {
        let path = path.to_str().ok_or_else(|| {
            CliError::Usage(format!("invalid password file path '{}'", path.display()))
        })?;
        return termbeam::read_password_file(path)
            .map(Some)
            .map_err(|err| CliError::Usage(err.to_string()));
    }
    if let Some(path) = &options.config {
        let path_str = path
            .to_str()
            .ok_or_else(|| CliError::Usage(format!("invalid config path '{}'", path.display())))?;
        let text = Zeroizing::new(fs::read_to_string(path).map_err(|err| CliError::Io {
            context: format!("failed to read {}", path.display()),
            source: err,
        })?);
        return termbeam::parse_config(&text)
            .map_err(|err| CliError::Usage(format!("{path_str}: {err}")));
    }
    Ok(None)
}

fn decode_path(path: &Path) -> Result<Vec<Vec<u8>>, CliError> {
    let bytes = fs::read(path).map_err(|err| CliError::Io {
        context: format!("failed to read {}", path.display()),
        source: err,
    })?;
    decode_image_bytes(&bytes).map_err(CliError::Decode)
}

fn check_interrupted() -> Result<(), CliError> {
    if INTERRUPTED.load(Ordering::SeqCst) {
        Err(CliError::Interrupted)
    } else {
        Ok(())
    }
}

fn check_deadline(start: Instant, timeout: Option<Duration>) -> Result<(), CliError> {
    if let Some(timeout) = timeout {
        if start.elapsed() >= timeout {
            return Err(CliError::TimedOut { timeout });
        }
    }
    Ok(())
}

const SLEEP_SLICE: Duration = Duration::from_millis(20);

/// Sleeps for `total` in short slices, checking Ctrl-C and the transfer
/// timeout between slices so a long poll interval stays responsive.
fn sleep_interruptible(
    total: Duration,
    start: Instant,
    timeout: Option<Duration>,
) -> Result<(), CliError> {
    let sleep_start = Instant::now();
    loop {
        check_interrupted()?;
        check_deadline(start, timeout)?;
        let elapsed = sleep_start.elapsed();
        if elapsed >= total {
            return Ok(());
        }
        let remaining = total - elapsed;
        let mut wait = remaining.min(SLEEP_SLICE);
        if let Some(timeout) = timeout {
            let timeout_remaining = timeout.saturating_sub(start.elapsed());
            if timeout_remaining.is_zero() {
                return Err(CliError::TimedOut { timeout });
            }
            wait = wait.min(timeout_remaining);
        }
        std::thread::sleep(wait);
    }
}

fn run_once(images: &[PathBuf], scanner: &mut Scanner) -> Result<Option<Vec<u8>>, CliError> {
    for path in images {
        check_interrupted()?;
        let payloads = decode_path(path)?;
        if let Some(plain) = scanner.process(&payloads)? {
            return Ok(Some(plain));
        }
    }
    Ok(None)
}

fn run_repeat(
    images: &[PathBuf],
    options: &Options,
    scanner: &mut Scanner,
) -> Result<Option<Vec<u8>>, CliError> {
    let start = Instant::now();
    // Static images: decode each file once, then cycle the decoded payloads.
    let mut decoded: Vec<Option<Vec<Vec<u8>>>> = vec![None; images.len()];
    loop {
        check_interrupted()?;
        check_deadline(start, options.timeout)?;
        for (index, path) in images.iter().enumerate() {
            check_interrupted()?;
            check_deadline(start, options.timeout)?;
            if decoded[index].is_none() {
                decoded[index] = Some(decode_path(path)?);
            }
            let payloads = decoded[index].as_ref().expect("image was just decoded");
            if let Some(plain) = scanner.process(payloads)? {
                return Ok(Some(plain));
            }
        }
        sleep_interruptible(SLEEP_SLICE, start, options.timeout)?;
    }
}

fn run_watch(
    path: &Path,
    options: &Options,
    scanner: &mut Scanner,
) -> Result<Option<Vec<u8>>, CliError> {
    let start = Instant::now();
    let poll = Duration::from_millis(options.poll_ms);
    let mut last_signature: Option<(Option<SystemTime>, u64)> = None;

    loop {
        check_interrupted()?;
        check_deadline(start, options.timeout)?;

        if let Ok(metadata) = fs::metadata(path) {
            let signature = (metadata.modified().ok(), metadata.len());
            if last_signature.as_ref() != Some(&signature) {
                match fs::read(path) {
                    Ok(bytes) => match decode_image_bytes(&bytes) {
                        Ok(payloads) => {
                            last_signature = Some(signature);
                            if let Some(plain) = scanner.process(&payloads)? {
                                return Ok(Some(plain));
                            }
                        }
                        Err(_) => {
                            // Partial write or non-image data; retry on a later poll.
                        }
                    },
                    Err(_) => {
                        // File disappeared or is being replaced; retry later.
                    }
                }
            }
        }

        let mut wait = poll;
        if let Some(timeout) = options.timeout {
            let remaining = timeout.saturating_sub(start.elapsed());
            if remaining.is_zero() {
                return Err(CliError::TimedOut { timeout });
            }
            wait = wait.min(remaining);
        }
        sleep_interruptible(wait, start, options.timeout)?;
    }
}

#[derive(Debug)]
enum FrameRead {
    Frame,
    Eof,
}

fn run_raw(
    width: u32,
    height: u32,
    frame_bytes: usize,
    options: &Options,
    scanner: &mut Scanner,
) -> Result<Option<Vec<u8>>, CliError> {
    let mut frame = vec![0u8; frame_bytes];
    let start = Instant::now();
    #[cfg(not(unix))]
    let stdin = io::stdin();
    #[cfg(not(unix))]
    let mut reader = stdin.lock();

    loop {
        check_interrupted()?;
        check_deadline(start, options.timeout)?;
        #[cfg(unix)]
        let frame_read = read_raw_frame(libc::STDIN_FILENO, &mut frame, start, options.timeout)?;
        #[cfg(not(unix))]
        let frame_read = read_frame(&mut reader, &mut frame)?;
        match frame_read {
            FrameRead::Eof => return Ok(None),
            FrameRead::Frame => {}
        }
        let payloads = decode_rgb24(width, height, &frame)?;
        if let Some(plain) = scanner.process(&payloads)? {
            return Ok(Some(plain));
        }
    }
}

fn truncated_raw_frame(offset: usize, expected: usize) -> CliError {
    CliError::Io {
        context: format!("truncated raw frame: got {offset} of {expected} bytes"),
        source: io::Error::new(io::ErrorKind::UnexpectedEof, "truncated raw frame"),
    }
}

#[cfg(unix)]
const RAW_POLL_SLICE_MS: u64 = 20;

/// Waits until `fd` has input, an EOF/error condition, or the timeout or
/// interrupt check fires. The short poll slices keep SIGINT/SIGTERM
/// responsive even though the signal handler is installed with SA_RESTART.
#[cfg(unix)]
fn wait_for_raw_frame(
    fd: std::os::fd::RawFd,
    start: Instant,
    timeout: Option<Duration>,
) -> Result<(), CliError> {
    loop {
        check_interrupted()?;
        check_deadline(start, timeout)?;
        let wait_ms = match timeout {
            Some(timeout) => {
                let remaining = timeout.saturating_sub(start.elapsed());
                if remaining.is_zero() {
                    return Err(CliError::TimedOut { timeout });
                }
                remaining
                    .as_millis()
                    .clamp(1, u128::from(RAW_POLL_SLICE_MS)) as libc::c_int
            }
            None => RAW_POLL_SLICE_MS as libc::c_int,
        };
        let mut descriptor = libc::pollfd {
            fd,
            events: libc::POLLIN,
            revents: 0,
        };
        // SAFETY: `descriptor` is a valid pollfd and `nfds` matches the slice length.
        let result = unsafe { libc::poll(&mut descriptor, 1, wait_ms) };
        if result < 0 {
            let err = io::Error::last_os_error();
            if err.kind() == io::ErrorKind::Interrupted {
                continue;
            }
            return Err(CliError::Io {
                context: "failed to wait for raw frame on stdin".to_string(),
                source: err,
            });
        }
        if result == 0 {
            continue;
        }
        let revents = descriptor.revents;
        if revents & libc::POLLNVAL != 0 {
            return Err(CliError::Io {
                context: "failed to wait for raw frame on stdin".to_string(),
                source: io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "stdin is not an open file descriptor",
                ),
            });
        }
        if revents & (libc::POLLIN | libc::POLLHUP | libc::POLLERR) != 0 {
            return Ok(());
        }
    }
}

/// Reads one raw frame directly from the stdin descriptor, polling in short
/// slices so interrupts and `--timeout` work while stdin is idle.
#[cfg(unix)]
fn read_raw_frame(
    fd: std::os::fd::RawFd,
    buf: &mut [u8],
    start: Instant,
    timeout: Option<Duration>,
) -> Result<FrameRead, CliError> {
    let mut offset = 0usize;
    while offset < buf.len() {
        check_interrupted()?;
        check_deadline(start, timeout)?;
        wait_for_raw_frame(fd, start, timeout)?;
        let remaining = &mut buf[offset..];
        // SAFETY: `remaining` is writable for its length and `fd` is stdin.
        let result = unsafe {
            libc::read(
                fd,
                remaining.as_mut_ptr().cast::<libc::c_void>(),
                remaining.len(),
            )
        };
        if result < 0 {
            let err = io::Error::last_os_error();
            if matches!(
                err.kind(),
                io::ErrorKind::Interrupted | io::ErrorKind::WouldBlock
            ) {
                continue;
            }
            return Err(CliError::Io {
                context: "failed to read raw frame from stdin".to_string(),
                source: err,
            });
        }
        let read = result as usize;
        if read == 0 {
            if offset == 0 {
                return Ok(FrameRead::Eof);
            }
            return Err(truncated_raw_frame(offset, buf.len()));
        }
        offset += read;
    }
    Ok(FrameRead::Frame)
}

#[cfg(not(unix))]
fn read_frame<R: Read>(reader: &mut R, buf: &mut [u8]) -> Result<FrameRead, CliError> {
    let mut offset = 0usize;
    while offset < buf.len() {
        check_interrupted()?;
        match reader.read(&mut buf[offset..]) {
            Ok(0) => {
                if offset == 0 {
                    return Ok(FrameRead::Eof);
                }
                return Err(truncated_raw_frame(offset, buf.len()));
            }
            Ok(read) => offset += read,
            Err(err) if err.kind() == io::ErrorKind::Interrupted => {
                check_interrupted()?;
            }
            Err(err) => {
                return Err(CliError::Io {
                    context: "failed to read raw frame from stdin".to_string(),
                    source: err,
                });
            }
        }
    }
    Ok(FrameRead::Frame)
}

fn emit_output(output: &Output, plain: &[u8]) -> Result<String, CliError> {
    match output {
        Output::Stdout => {
            let mut stdout = io::stdout().lock();
            stdout.write_all(plain).map_err(|err| CliError::Io {
                context: "failed to write payload to stdout".to_string(),
                source: err,
            })?;
            stdout.flush().map_err(|err| CliError::Io {
                context: "failed to flush stdout".to_string(),
                source: err,
            })?;
            Ok("stdout".to_string())
        }
        Output::File(path) => {
            write_file_atomic(path, plain)?;
            Ok(path.display().to_string())
        }
    }
}

fn create_temp_file(parent: &Path, file_name: &std::ffi::OsStr) -> io::Result<(File, PathBuf)> {
    const MAX_ATTEMPTS: usize = 16;
    const HEX: &[u8; 16] = b"0123456789abcdef";
    for _ in 0..MAX_ATTEMPTS {
        let mut random = [0u8; 16];
        getrandom::fill(&mut random)
            .map_err(|err| io::Error::other(format!("failed to get random bytes: {err}")))?;
        let mut suffix = String::with_capacity(32);
        for byte in random {
            suffix.push(HEX[usize::from(byte >> 4)] as char);
            suffix.push(HEX[usize::from(byte & 0x0f)] as char);
        }
        let mut name = OsString::from(".");
        name.push(file_name);
        name.push(format!(".{suffix}.tmp"));
        let temp_path = parent.join(name);
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        match options.open(&temp_path) {
            Ok(file) => return Ok((file, temp_path)),
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(err) => return Err(err),
        }
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "failed to create a unique temporary output file",
    ))
}

fn write_file_atomic(path: &Path, data: &[u8]) -> Result<(), CliError> {
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let file_name = path
        .file_name()
        .ok_or_else(|| CliError::Usage(format!("invalid output path '{}'", path.display())))?;
    let (mut file, temp_path) =
        create_temp_file(parent, file_name).map_err(|err| CliError::Io {
            context: format!("failed to write {}", path.display()),
            source: err,
        })?;

    let result = (|| -> io::Result<()> {
        file.write_all(data)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&temp_path, path)?;
        Ok(())
    })();

    if let Err(err) = result {
        let _ = fs::remove_file(&temp_path);
        return Err(CliError::Io {
            context: format!("failed to write {}", path.display()),
            source: err,
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    // Tests run in parallel and INTERRUPTED is process-wide.
    static INTERRUPT_FLAG: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[cfg(unix)]
    #[test]
    fn raw_frame_read_times_out_on_idle_stdin() {
        use std::os::fd::{AsRawFd, FromRawFd};

        let _interrupt_flag = INTERRUPT_FLAG.lock().unwrap_or_else(|e| e.into_inner());

        let mut fds = [0; 2];
        // SAFETY: `fds` is a valid two-element array for pipe().
        assert_eq!(unsafe { libc::pipe(fds.as_mut_ptr()) }, 0);
        // SAFETY: both descriptors were just created by pipe() and are owned here.
        let read_end = unsafe { File::from_raw_fd(fds[0]) };
        // Keep the write end open so the read end never reaches EOF.
        let _write_end = unsafe { File::from_raw_fd(fds[1]) };

        let start = Instant::now();
        let timeout = Duration::from_millis(60);
        let mut buf = [0u8; 16];
        let result = read_raw_frame(read_end.as_raw_fd(), &mut buf, start, Some(timeout));
        let err = match result {
            Err(err) => err,
            Ok(frame) => panic!("idle stdin should time out, got {frame:?}"),
        };
        assert!(matches!(err, CliError::TimedOut { .. }));
        let elapsed = start.elapsed();
        assert!(elapsed >= timeout, "returned before deadline: {elapsed:?}");
        assert!(
            elapsed < Duration::from_secs(1),
            "timed out too slowly: {elapsed:?}"
        );
    }

    #[test]
    fn sleep_interruptible_honors_interrupt_and_timeout() {
        let _interrupt_flag = INTERRUPT_FLAG.lock().unwrap_or_else(|e| e.into_inner());
        INTERRUPTED.store(true, Ordering::SeqCst);
        let start = Instant::now();
        let err =
            sleep_interruptible(Duration::from_secs(5), start, None).expect_err("interrupted");
        assert!(matches!(err, CliError::Interrupted));
        assert!(start.elapsed() < Duration::from_secs(1));
        INTERRUPTED.store(false, Ordering::SeqCst);

        let start = Instant::now();
        let timeout = Duration::from_millis(30);
        let err = sleep_interruptible(Duration::from_secs(5), start, Some(timeout))
            .expect_err("timed out");
        assert!(matches!(err, CliError::TimedOut { .. }));
        assert!(start.elapsed() >= timeout);
        assert!(start.elapsed() < Duration::from_secs(1));

        let start = Instant::now();
        sleep_interruptible(Duration::from_millis(60), start, None).expect("sleep completes");
        assert!(start.elapsed() >= Duration::from_millis(60));
    }

    #[test]
    fn write_file_atomic_sets_mode_and_cleans_up() {
        let base = std::env::temp_dir().join(format!(
            "termbeam-decode-main-test-{}-{}",
            process::id(),
            line!()
        ));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).unwrap();
        let target = base.join("output.bin");
        write_file_atomic(&target, b"secret payload").unwrap();
        assert_eq!(fs::read(&target).unwrap(), b"secret payload");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&target).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600, "output must be 0600, got {mode:o}");
        }
        let names: Vec<OsString> = fs::read_dir(&base)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(names, vec![OsString::from("output.bin")]);

        write_file_atomic(&target, b"replacement").unwrap();
        assert_eq!(fs::read(&target).unwrap(), b"replacement");
        assert_eq!(fs::read_dir(&base).unwrap().count(), 1);

        // A rename failure still removes the temporary file.
        let target_dir = base.join("target-dir");
        fs::create_dir(&target_dir).unwrap();
        assert!(write_file_atomic(&target_dir, b"cannot replace a directory").is_err());
        let mut names: Vec<String> = fs::read_dir(&base)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        assert_eq!(
            names,
            vec!["output.bin".to_string(), "target-dir".to_string()]
        );
        fs::remove_dir_all(&base).unwrap();
    }
}
