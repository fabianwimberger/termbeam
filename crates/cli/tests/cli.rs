use std::collections::HashMap;
use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};

fn temp_file(tag: &str, contents: &[u8]) -> PathBuf {
    let path =
        std::env::temp_dir().join(format!("termbeam-cli-bin-{}-{tag}.bin", std::process::id()));
    fs::write(&path, contents).unwrap();
    path
}

fn isolated_command() -> Command {
    let missing =
        std::env::temp_dir().join(format!("termbeam-cli-no-config-{}", std::process::id()));
    let mut command = Command::new(env!("CARGO_BIN_EXE_termbeam"));
    command
        .env("TERMBEAM_SYSTEM_CONFIG", missing.join("system.conf"))
        .env("XDG_CONFIG_HOME", missing.join("xdg"))
        .env("HOME", missing.join("home"));
    command
}

fn termbeam(args: &[&str], cols: &str, rows: &str) -> Output {
    isolated_command()
        .args(args)
        .env("COLUMNS", cols)
        .env("LINES", rows)
        .env("TERM", "xterm-256color")
        .env("LC_ALL", "C.UTF-8")
        .env_remove("LC_CTYPE")
        .env_remove("LANG")
        .stdin(Stdio::null())
        .output()
        .unwrap()
}

fn parse_info(stdout: &[u8]) -> HashMap<String, String> {
    let text = String::from_utf8(stdout.to_vec()).unwrap();
    let mut map = HashMap::new();
    for line in text.lines() {
        let (key, value) = line
            .split_once(": ")
            .unwrap_or_else(|| panic!("bad line {line:?}"));
        map.insert(key.to_string(), value.to_string());
    }
    map
}

#[test]
fn help_and_version_exit_zero() {
    let help = termbeam(&["--help"], "80", "24");
    assert!(help.status.success());
    let text = String::from_utf8(help.stdout).unwrap();
    assert!(text.contains("USAGE"));
    assert!(text.contains("--info"));
    assert!(text.contains("--symbology"));
    assert!(help.stderr.is_empty());

    let version = termbeam(&["--version"], "80", "24");
    assert!(version.status.success());
    let text = String::from_utf8(version.stdout).unwrap();
    assert!(text.starts_with("termbeam "));
    assert!(text.contains(env!("CARGO_PKG_VERSION")));
}

#[test]
fn info_aztec_reports_parameters_without_rendering() {
    let file = temp_file("info-aztec", b"hello world\n");
    let path = file.to_str().unwrap();
    let output = termbeam(&["--info", "--renderer", "halfblock", path], "80", "24");
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(output.stderr.is_empty());
    let info = parse_info(&output.stdout);
    assert_eq!(info["symbology"], "aztec");
    assert_eq!(info["symbol"], "41");
    assert_eq!(info["capacity"], "109");
    assert_eq!(info["block_size"], "72");
    assert_eq!(info["plain_len"], "12");
    let compressed_len: usize = info["compressed_len"].parse().unwrap();
    assert!(compressed_len > 0);
    assert_eq!(
        info["k"].parse::<usize>().unwrap(),
        compressed_len.div_ceil(72)
    );
    assert_eq!(info["hash_prefix"], "a948904f2f0f479b");
    let session_id: u32 = info["session_id"].parse().unwrap();
    assert_ne!(session_id, 0);
    assert_eq!(info["fps"], "12");
    assert_eq!(info["grid"], "80x24");
    assert_eq!(info.len(), 11);
    // --info must not emit terminal control sequences.
    assert!(!output.stdout.contains(&0x1b));
    fs::remove_file(file).unwrap();
}

#[test]
fn info_auto_geometry_tracks_ascii_vs_halfblock() {
    let file = temp_file("info-geometry", b"hello world\n");
    let path = file.to_str().unwrap();

    // 80x40 half-block: usable 78x76 modules -> capped at 45.
    let half = termbeam(&["--info", "--renderer", "halfblock", path], "80", "40");
    assert!(
        half.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&half.stderr)
    );
    assert_eq!(parse_info(&half.stdout)["symbol"], "45");

    // ASCII always uses the 2-column-per-module geometry: 80x40 -> 39x38
    // usable modules, so Aztec auto picks 37 instead of 45.
    let ascii = termbeam(&["--info", "--renderer", "ascii", path], "80", "40");
    assert!(
        ascii.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&ascii.stderr)
    );
    let info = parse_info(&ascii.stdout);
    assert_eq!(info["symbol"], "37");
    assert_eq!(info["grid"], "80x40");
    fs::remove_file(file).unwrap();
}

#[test]
fn info_qr_forced_symbol_and_block_size() {
    let file = temp_file("info-qr", b"hello world\n");
    let path = file.to_str().unwrap();
    // 80x40 ASCII (scale-2 geometry): (78/2)x(38) = 39x38 modules. QR size 29
    // has a 37-module footprint including the 4-module quiet zone.
    let output = termbeam(
        &[
            "--info",
            "--renderer",
            "ascii",
            "--symbology",
            "qr",
            "--symbol",
            "29",
            path,
        ],
        "80",
        "40",
    );
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let info = parse_info(&output.stdout);
    assert_eq!(info["symbology"], "qr");
    assert_eq!(info["symbol"], "29");
    assert_eq!(info["capacity"], "53");
    assert_eq!(info["block_size"], "16");
    assert_eq!(info["k"], "2"); // compressed_len 21 / 16 rounds up
    assert_eq!(info["grid"], "80x40");
    fs::remove_file(file).unwrap();
}

#[test]
fn info_reads_stdin_marker() {
    let mut child = isolated_command()
        .args(["--info", "--renderer", "halfblock", "-"])
        .env("COLUMNS", "80")
        .env("LINES", "24")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.as_mut().unwrap().write_all(b"hello").unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    let info = parse_info(&output.stdout);
    assert_eq!(info["plain_len"], "5");
}

#[test]
fn invalid_forced_symbol_size_fails_without_stdout() {
    let file = temp_file("invalid-size", b"data");
    let path = file.to_str().unwrap();
    let output = termbeam(
        &["--info", "--renderer", "halfblock", "--symbol", "20", path],
        "80",
        "24",
    );
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("invalid aztec symbol size 20"), "{stderr}");
    fs::remove_file(file).unwrap();
}

#[test]
fn forced_symbol_too_large_names_required_cols_and_rows() {
    let file = temp_file("too-large", b"data");
    let path = file.to_str().unwrap();
    let output = termbeam(
        &["--info", "--renderer", "halfblock", "--symbol", "45", path],
        "80",
        "24",
    );
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
    let stderr = String::from_utf8(output.stderr).unwrap();
    // 45 modules at half-block needs 47 cols x ceil(45/2)+2 = 25 rows.
    assert!(stderr.contains("47 cols"), "{stderr}");
    assert!(stderr.contains("25 rows"), "{stderr}");
    assert!(stderr.contains("80x24"), "{stderr}");
    fs::remove_file(file).unwrap();
}

#[test]
fn too_small_terminal_reports_helpful_errors() {
    let file = temp_file("small", b"data");
    let path = file.to_str().unwrap();
    let output = termbeam(&["--info", "--renderer", "halfblock", path], "10", "10");
    assert!(!output.status.success());
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("no aztec symbol fits"), "{stderr}");
    assert!(stderr.contains("requires at least"), "{stderr}");

    // 20x10 fits only the 15-module Aztec, whose capacity is too small for a
    // 37-byte header plus body.
    let output = termbeam(&["--info", "--renderer", "halfblock", path], "20", "10");
    assert!(!output.status.success());
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("too small for a frame"), "{stderr}");
    fs::remove_file(file).unwrap();
}

#[test]
fn streaming_without_tty_fails_cleanly_without_dumping_frames() {
    let file = temp_file("notty", b"hello world\n");
    let path = file.to_str().unwrap();
    let output = termbeam(&["--renderer", "halfblock", path], "80", "24");
    assert!(!output.status.success());
    assert!(
        output.stdout.is_empty(),
        "must not dump frames when stdout is not a tty"
    );
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("not a terminal"), "{stderr}");
    fs::remove_file(file).unwrap();
}

#[test]
fn bad_flags_fail_with_clear_stderr() {
    let file = temp_file("badflags", b"data");
    let path = file.to_str().unwrap();
    for args in [
        vec!["--fps", "0", path],
        vec!["--fps", "31", path],
        vec!["--module-scale", "3", path],
        vec!["--symbol", "abc", path],
        vec!["--renderer", "bogus", path],
        vec!["--symbology", "bogus", path],
        vec!["--wat", path],
        vec![path, path],
    ] {
        let output = termbeam(&args, "80", "24");
        assert!(!output.status.success(), "args {args:?} should fail");
        assert!(output.stdout.is_empty());
        assert!(!output.stderr.is_empty());
    }
    fs::remove_file(file).unwrap();
}

#[test]
fn info_with_password_file_uses_encrypted_header_and_sizing() {
    let file = temp_file("enc-info", b"hello world\n");
    let pass = temp_file("enc-pass", b"unit-test-pass\n");
    let path = file.to_str().unwrap();
    let pass_path = pass.to_str().unwrap();
    let output = termbeam(
        &[
            "--info",
            "--renderer",
            "halfblock",
            "--password-file",
            pass_path,
            path,
        ],
        "80",
        "24",
    );
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(output.stderr.is_empty());
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(!text.contains("unit-test-pass"));
    let info = parse_info(text.as_bytes());
    assert_eq!(info["encrypted"], "yes");
    assert_eq!(info["kdf_iterations"], "600000");
    assert_eq!(info["symbol"], "41");
    // 41-module Aztec holds 109 bytes; encrypted header is 69 bytes.
    assert_eq!(info["block_size"], "40");
    let compressed_len: usize = info["compressed_len"].parse().unwrap();
    let expected_k = compressed_len.div_ceil(40).max(1);
    let stored_k = (compressed_len + 16).div_ceil(40);
    assert_eq!(info["k"].parse::<usize>().unwrap(), stored_k);
    assert!(expected_k <= stored_k);
    assert_ne!(info["hash_prefix"], "a948904f2f0f479b");
    fs::remove_file(file).unwrap();
    fs::remove_file(pass).unwrap();
}

#[test]
fn config_from_xdg_enables_encryption_and_no_encrypt_disables_it() {
    let file = temp_file("enc-config-data", b"hello world\n");
    let dir = std::env::temp_dir().join(format!("termbeam-xdg-{}", std::process::id()));
    fs::create_dir_all(dir.join("termbeam")).unwrap();
    let cfg = dir.join("termbeam/termbeam.conf");
    fs::write(&cfg, "password = from-xdg\n").unwrap();
    let path = file.to_str().unwrap();
    let run = |args: &[&str]| {
        isolated_command()
            .args(args)
            .env("COLUMNS", "80")
            .env("LINES", "24")
            .env("TERM", "xterm-256color")
            .env("LC_ALL", "C.UTF-8")
            .env("XDG_CONFIG_HOME", dir.to_str().unwrap())
            .stdin(Stdio::null())
            .output()
            .unwrap()
    };
    let auto = run(&["--info", "--renderer", "halfblock", path]);
    assert!(
        auto.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&auto.stderr)
    );
    let info = parse_info(&auto.stdout);
    assert_eq!(info["encrypted"], "yes");
    assert_eq!(info["block_size"], "40");

    let plain = run(&["--info", "--renderer", "halfblock", "--no-encrypt", path]);
    assert!(
        plain.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&plain.stderr)
    );
    let info = parse_info(&plain.stdout);
    assert!(!info.contains_key("encrypted"));
    assert_eq!(info["block_size"], "72");

    let conflict = run(&[
        "--info",
        "--renderer",
        "halfblock",
        "--no-encrypt",
        "--config",
        cfg.to_str().unwrap(),
        path,
    ]);
    assert!(!conflict.status.success());
    fs::remove_dir_all(dir).unwrap();
    fs::remove_file(file).unwrap();
}

#[test]
fn encrypted_non_tty_fails_before_prompting_or_reading_input() {
    let file = temp_file("enc-notty", b"hello world\n");
    let output = termbeam(&["--encrypt", file.to_str().unwrap()], "80", "24");
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("not a terminal"), "{stderr}");
    assert!(
        !stderr.contains("passphrase"),
        "must fail before prompting: {stderr}"
    );
    fs::remove_file(file).unwrap();

    let missing =
        std::env::temp_dir().join(format!("termbeam-missing-input-{}.bin", std::process::id()));
    let _ = fs::remove_file(&missing);
    let output = termbeam(&["--encrypt", missing.to_str().unwrap()], "80", "24");
    assert!(!output.status.success());
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("not a terminal"), "{stderr}");
}

#[test]
fn user_config_overrides_unreadable_system_config() {
    let file = temp_file("user-over-system-data", b"hello world\n");
    let dir =
        std::env::temp_dir().join(format!("termbeam-user-over-system-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let user_config = dir.join("config/termbeam/termbeam.conf");
    fs::create_dir_all(user_config.parent().unwrap()).unwrap();
    fs::write(&user_config, "password = \"user pass\"\n").unwrap();
    let system_dir = dir.join("system-dir");
    fs::create_dir_all(&system_dir).unwrap();
    let output = isolated_command()
        .args(["--info", "--renderer", "halfblock", file.to_str().unwrap()])
        .env("COLUMNS", "80")
        .env("LINES", "24")
        .env("TERM", "xterm-256color")
        .env("LC_ALL", "C.UTF-8")
        .env("XDG_CONFIG_HOME", dir.join("config").to_str().unwrap())
        .env("TERMBEAM_SYSTEM_CONFIG", system_dir.to_str().unwrap())
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let info = parse_info(&output.stdout);
    assert_eq!(info["encrypted"], "yes");
    assert_eq!(info["block_size"], "40");
    fs::remove_dir_all(&dir).unwrap();
    fs::remove_file(file).unwrap();
}

#[test]
fn unreadable_system_config_fails_closed() {
    let file = temp_file("unreadable-system-data", b"hello world\n");
    let dir =
        std::env::temp_dir().join(format!("termbeam-unreadable-system-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let system_dir = dir.join("system-dir");
    fs::create_dir_all(&system_dir).unwrap();
    let output = isolated_command()
        .args(["--info", "--renderer", "halfblock", file.to_str().unwrap()])
        .env("COLUMNS", "80")
        .env("LINES", "24")
        .env("TERM", "xterm-256color")
        .env("LC_ALL", "C.UTF-8")
        .env("XDG_CONFIG_HOME", dir.join("missing-xdg").to_str().unwrap())
        .env("TERMBEAM_SYSTEM_CONFIG", system_dir.to_str().unwrap())
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(!output.status.success());
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("cannot read"), "{stderr}");
    assert!(stderr.contains("--no-encrypt"), "{stderr}");
    fs::remove_dir_all(&dir).unwrap();
    fs::remove_file(file).unwrap();
}
