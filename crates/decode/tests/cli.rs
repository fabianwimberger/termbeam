mod common;

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use common::{
    rgb24_frame, systematic_frames, systematic_pngs, text_plain, BORDER_MODULES, MODULE_SCALE,
    SYMBOL_SIZE,
};
use termbeam::{encode_symbol, Symbology};

static NEXT_DIR: AtomicU64 = AtomicU64::new(0);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(tag: &str) -> Self {
        let id = NEXT_DIR.fetch_add(1, Ordering::SeqCst);
        let path = std::env::temp_dir().join(format!(
            "termbeam-decode-test-{}-{tag}-{id}",
            std::process::id()
        ));
        fs::create_dir_all(&path).unwrap();
        Self { path }
    }

    fn join(&self, name: &str) -> PathBuf {
        self.path.join(name)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn bin() -> Command {
    Command::new(env!("CARGO_BIN_EXE_termbeam-decode"))
}

fn run(args: &[&str]) -> Output {
    bin()
        .args(args)
        .stdin(Stdio::null())
        .output()
        .expect("run termbeam-decode")
}

fn sample_transfer() -> (Vec<u8>, Vec<Vec<u8>>) {
    let plain = text_plain();
    let sender = common::sender(&plain, 32, 0x1357_9bdf);
    assert!(sender.k() >= 2, "test transfer needs at least two blocks");
    let pngs = systematic_pngs(
        &sender,
        Symbology::Aztec,
        SYMBOL_SIZE,
        MODULE_SCALE,
        BORDER_MODULES,
    );
    (plain, pngs)
}

fn write_images(dir: &TempDir, pngs: &[Vec<u8>]) -> Vec<PathBuf> {
    pngs.iter()
        .enumerate()
        .map(|(index, png)| {
            let path = dir.join(&format!("frame-{index:02}.png"));
            fs::write(&path, png).unwrap();
            path
        })
        .collect()
}

fn path_str(path: &Path) -> &str {
    path.to_str().expect("UTF-8 temp path")
}

#[cfg(unix)]
fn wait_with_timeout(child: Child, timeout: Duration) -> Output {
    let pid = child.id() as libc::pid_t;
    let (sender, receiver) = mpsc::channel();
    let waiter = thread::spawn(move || {
        let output = child.wait_with_output().expect("wait for termbeam-decode");
        let _ = sender.send(output);
    });
    match receiver.recv_timeout(timeout) {
        Ok(output) => {
            waiter.join().expect("wait thread panicked");
            output
        }
        Err(_) => {
            // SAFETY: the pid belongs to the child process spawned by this test.
            unsafe {
                libc::kill(pid, libc::SIGKILL);
            }
            let _ = receiver.recv_timeout(Duration::from_secs(5));
            let _ = waiter.join();
            panic!("termbeam-decode did not exit within {timeout:?}");
        }
    }
}

#[test]
fn one_shot_images_write_output_file() {
    let dir = TempDir::new("one-shot-file");
    let (plain, pngs) = sample_transfer();
    let images = write_images(&dir, &pngs);
    let output_path = dir.join("recovered.bin");

    let mut command = bin();
    command.args(["-o", path_str(&output_path)]);
    for image in &images {
        command.arg(image);
    }
    let output = command.stdin(Stdio::null()).output().unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "stderr: {stderr}");
    assert!(output.stdout.is_empty(), "stdout: {:?}", output.stdout);
    assert_eq!(fs::read(&output_path).unwrap(), plain);
    assert!(stderr.contains("complete"), "stderr: {stderr}");
    assert!(stderr.contains("solved"), "stderr: {stderr}");
    assert!(stderr.contains("plain"), "stderr: {stderr}");
}

#[test]
fn one_shot_images_write_payload_to_stdout() {
    let dir = TempDir::new("one-shot-stdout");
    let (plain, pngs) = sample_transfer();
    let images = write_images(&dir, &pngs);

    let mut command = bin();
    for image in &images {
        command.arg(image);
    }
    let output = command.stdin(Stdio::null()).output().unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "stderr: {stderr}");
    assert_eq!(output.stdout, plain);
    assert!(stderr.contains("complete"), "stderr: {stderr}");

    // Explicit '-' selects stdout as well.
    let mut command = bin();
    command.args(["-o", "-"]);
    for image in &images {
        command.arg(image);
    }
    let output = command.stdin(Stdio::null()).output().unwrap();
    assert!(output.status.success());
    assert_eq!(output.stdout, plain);
}

#[test]
fn one_shot_incomplete_fails_without_touching_output() {
    let dir = TempDir::new("incomplete");
    let (_plain, pngs) = sample_transfer();
    let images = write_images(&dir, &pngs);
    let output_path = dir.join("never-written.bin");

    let output = run(&["-o", path_str(&output_path), path_str(&images[0])]);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
    assert!(!output_path.exists(), "output file must not be created");
    assert!(stderr.contains("incomplete"), "stderr: {stderr}");

    // An existing output file must stay untouched when the transfer fails.
    fs::write(&output_path, b"sentinel").unwrap();
    let output = run(&["-o", path_str(&output_path), path_str(&images[0])]);
    assert!(!output.status.success());
    assert_eq!(fs::read(&output_path).unwrap(), b"sentinel");
}

#[test]
fn repeat_completes_and_times_out() {
    let dir = TempDir::new("repeat");
    let (plain, pngs) = sample_transfer();
    let images = write_images(&dir, &pngs);
    let output_path = dir.join("repeated.bin");

    let mut command = bin();
    command.args(["--repeat", "--timeout", "5", "-o", path_str(&output_path)]);
    for image in &images {
        command.arg(image);
    }
    let output = command.stdin(Stdio::null()).output().unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "stderr: {stderr}");
    assert_eq!(fs::read(&output_path).unwrap(), plain);

    // An insufficient static subset loops until the timeout and exits nonzero.
    let timeout_output_path = dir.join("timed-out.bin");
    let output = run(&[
        "--repeat",
        "--timeout",
        "0.25",
        "-o",
        path_str(&timeout_output_path),
        path_str(&images[0]),
    ]);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success(), "stderr: {stderr}");
    assert!(stderr.contains("timed out"), "stderr: {stderr}");
    assert!(!timeout_output_path.exists());
}

#[test]
fn raw_stdin_frames_roundtrip() {
    let dir = TempDir::new("raw");
    let plain = text_plain();
    let sender = common::sender(&plain, 32, 0x2468_ace0);
    let frames = systematic_frames(&sender);
    assert!(!frames.is_empty());

    let mut dimensions: Option<(u32, u32)> = None;
    let mut raw_frames = Vec::new();
    for frame in &frames {
        let matrix = encode_symbol(frame, Symbology::Aztec, SYMBOL_SIZE).unwrap();
        let (width, height, rgb) =
            rgb24_frame(&matrix, Symbology::Aztec, MODULE_SCALE, BORDER_MODULES);
        match dimensions {
            Some(existing) => assert_eq!(existing, (width, height)),
            None => dimensions = Some((width, height)),
        }
        raw_frames.push(rgb);
    }
    let (width, height) = dimensions.unwrap();
    let raw_arg = format!("{width}x{height}");
    let output_path = dir.join("raw.bin");

    let mut child = bin()
        .args(["--raw", &raw_arg, "-o", path_str(&output_path)])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    {
        let mut stdin = child.stdin.take().unwrap();
        for frame in &raw_frames {
            stdin.write_all(frame).unwrap();
        }
    }
    let output = child.wait_with_output().unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "stderr: {stderr}");
    assert!(output.stdout.is_empty());
    assert_eq!(fs::read(&output_path).unwrap(), plain);
    assert!(stderr.contains("complete"), "stderr: {stderr}");
}

#[test]
fn raw_truncated_frame_fails_cleanly() {
    let dir = TempDir::new("raw-truncated");
    let frame =
        common::systematic_frames(&common::sender(&text_plain(), 32, 0x3579_bdf1)).remove(0);
    let matrix = encode_symbol(&frame, Symbology::Aztec, SYMBOL_SIZE).unwrap();
    let (width, height, rgb) = rgb24_frame(&matrix, Symbology::Aztec, MODULE_SCALE, BORDER_MODULES);
    let raw_arg = format!("{width}x{height}");
    let output_path = dir.join("truncated.bin");

    let mut child = bin()
        .args(["--raw", &raw_arg, "-o", path_str(&output_path)])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    {
        let mut stdin = child.stdin.take().unwrap();
        stdin.write_all(&rgb[..rgb.len() - 1]).unwrap();
    }
    let output = child.wait_with_output().unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success(), "stderr: {stderr}");
    assert!(stderr.contains("truncated"), "stderr: {stderr}");
    assert!(!output_path.exists());
}

#[cfg(unix)]
#[test]
fn raw_blocked_stdin_times_out_promptly() {
    let dir = TempDir::new("raw-timeout");
    let output_path = dir.join("timed-out.bin");
    let mut child = bin()
        .args([
            "--raw",
            "10x10",
            "--timeout",
            "0.3",
            "-o",
            path_str(&output_path),
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    // Keep the write end open with no data so stdin blocks without EOF.
    let _stdin = child.stdin.take().expect("piped stdin");
    let started = Instant::now();
    let output = wait_with_timeout(child, Duration::from_secs(5));
    let elapsed = started.elapsed();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success(), "stderr: {stderr}");
    assert!(stderr.contains("timed out"), "stderr: {stderr}");
    assert!(!output_path.exists(), "output must not be created");
    assert!(
        elapsed >= Duration::from_millis(200),
        "exited before timeout: {elapsed:?}"
    );
    assert!(
        elapsed < Duration::from_secs(3),
        "timed out too slowly: {elapsed:?}"
    );
}

#[cfg(unix)]
#[test]
fn raw_blocked_stdin_interrupts_on_sigint() {
    use std::io::{BufRead, BufReader, Read};

    let dir = TempDir::new("raw-sigint");
    let output_path = dir.join("interrupted.bin");
    let mut child = bin()
        .args([
            "--raw",
            "1x1",
            "--timeout",
            "30",
            "-o",
            path_str(&output_path),
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().expect("piped stdin");
    let stderr = child.stderr.take().expect("piped stderr");
    // Writing one tiny frame flushes a progress line, proving the handler is
    // installed and the process is about to block on the next frame.
    stdin.write_all(&[0u8; 3]).unwrap();
    stdin.flush().unwrap();
    let mut stderr = BufReader::new(stderr);
    let mut progress = String::new();
    stderr.read_line(&mut progress).expect("read progress line");
    assert!(
        progress.contains("progress"),
        "unexpected output: {progress:?}"
    );

    let started = Instant::now();
    // SAFETY: the pid belongs to the child process spawned by this test.
    let sent = unsafe { libc::kill(child.id() as libc::pid_t, libc::SIGINT) };
    assert_eq!(sent, 0, "failed to send SIGINT");
    let output = wait_with_timeout(child, Duration::from_secs(5));
    let elapsed = started.elapsed();
    let mut remaining = String::new();
    stderr
        .read_to_string(&mut remaining)
        .expect("read remaining stderr");
    assert_eq!(output.status.code(), Some(130), "stderr: {remaining}");
    assert!(remaining.contains("interrupted"), "stderr: {remaining}");
    assert!(
        elapsed < Duration::from_secs(2),
        "SIGINT handled too slowly: {elapsed:?}"
    );
    assert!(!output_path.exists(), "output must not be created");
    drop(stdin);
}

#[test]
fn watch_overwritten_screenshot_completes() {
    let dir = TempDir::new("watch");
    let (plain, pngs) = sample_transfer();
    let watched = dir.join("screen.png");
    let output_path = dir.join("watched.bin");

    let child = bin()
        .args([
            "--watch",
            path_str(&watched),
            "--poll-ms",
            "10",
            "--timeout",
            "5",
            "-o",
            path_str(&output_path),
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();

    let writer_path = watched.clone();
    let writer = thread::spawn(move || {
        thread::sleep(Duration::from_millis(30));
        for png in &pngs {
            fs::write(&writer_path, png).unwrap();
            thread::sleep(Duration::from_millis(30));
        }
    });

    let output = child.wait_with_output().unwrap();
    writer.join().unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "stderr: {stderr}");
    assert!(output.stdout.is_empty());
    assert_eq!(fs::read(&output_path).unwrap(), plain);
    assert!(stderr.contains("complete"), "stderr: {stderr}");
}

#[test]
fn help_and_version_exit_zero() {
    let help = run(&["--help"]);
    assert!(help.status.success());
    assert!(help.stderr.is_empty());
    let text = String::from_utf8(help.stdout).unwrap();
    assert!(text.contains("USAGE"));
    for flag in [
        "--output",
        "--watch",
        "--raw",
        "--repeat",
        "--timeout",
        "--poll-ms",
    ] {
        assert!(text.contains(flag), "help missing {flag}: {text}");
    }
    assert!(!text.contains("🚀"));

    let short_help = run(&["-h"]);
    assert!(short_help.status.success());
    assert_eq!(short_help.stdout, text.as_bytes());

    let version = run(&["--version"]);
    assert!(version.status.success());
    assert!(version.stderr.is_empty());
    let text = String::from_utf8(version.stdout).unwrap();
    assert!(text.starts_with("termbeam-decode "));
    assert!(text.contains(env!("CARGO_PKG_VERSION")));

    let short_version = run(&["-V"]);
    assert!(short_version.status.success());
    assert_eq!(short_version.stdout, text.as_bytes());
}

#[test]
fn bad_cli_arguments_fail_nonzero() {
    let cases: &[&[&str]] = &[
        &[],
        &["--unknown"],
        &["-x"],
        &["-o"],
        &["--watch"],
        &["--raw"],
        &["--raw", "0x10"],
        &["--raw", "10x0"],
        &["--raw", "abc"],
        &["--raw", "99999x99999"],
        &["--poll-ms", "0", "--watch", "screen.png"],
        &["--poll-ms", "abc", "--watch", "screen.png"],
        &["--timeout", "0", "--watch", "screen.png"],
        &["--timeout", "-1", "--watch", "screen.png"],
        &["--timeout", "nope", "--watch", "screen.png"],
        &["--repeat"],
        &["--repeat", "--watch", "screen.png"],
        &["--repeat", "--raw", "10x10"],
        &["img.png", "--watch", "screen.png"],
        &["img.png", "--raw", "10x10"],
        &["--raw", "10x10", "img.png"],
        &["img.png", "--help=1"],
        &["img.png", "--repeat=1"],
    ];
    for args in cases {
        let output = run(args);
        assert!(
            !output.status.success(),
            "args {args:?} should fail, stdout: {:?}",
            String::from_utf8_lossy(&output.stdout)
        );
        assert!(output.stdout.is_empty(), "args {args:?} wrote stdout");
        assert!(!output.stderr.is_empty(), "args {args:?} wrote no stderr");
    }
}

#[test]
fn encrypted_images_decrypt_with_password_file() {
    let dir = TempDir::new("encrypted");
    let plain = text_plain();
    let info = termbeam_core::EncryptionInfo {
        iterations: 100_000,
        salt: [11u8; 16],
        nonce: [22u8; 12],
    };
    let sender =
        termbeam_core::prepare_encrypted_with(&plain, 64, 0x2468_ace0, b"cli-decode-pass", info)
            .unwrap();
    let pngs = systematic_pngs(
        &sender,
        Symbology::Aztec,
        SYMBOL_SIZE,
        MODULE_SCALE,
        BORDER_MODULES,
    );
    let images = write_images(&dir, &pngs);
    let pass = dir.join("pass.txt");
    fs::write(&pass, "cli-decode-pass\n").unwrap();
    let output_path = dir.join("plain.txt");

    let mut command = bin();
    command.args([
        "--password-file",
        path_str(&pass),
        "-o",
        path_str(&output_path),
    ]);
    for image in &images {
        command.arg(image);
    }
    let output = command.stdin(Stdio::null()).output().unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "stderr: {stderr}");
    assert_eq!(fs::read(&output_path).unwrap(), plain);

    // Without the passphrase the decoder reports PasswordRequired instead of
    // writing the output file.
    let wrong_output = dir.join("never.txt");
    let mut command = bin();
    command.args(["-o", path_str(&wrong_output)]);
    for image in &images {
        command.arg(image);
    }
    let output = command.stdin(Stdio::null()).output().unwrap();
    assert!(!output.status.success());
    assert!(!wrong_output.exists());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("PasswordRequired"), "stderr: {stderr}");
}
