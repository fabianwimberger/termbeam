//! Passphrase resolution from files, the default config paths and a terminal
//! prompt. Passphrases never appear on the command line.

use std::fs;
use std::io::{self, IsTerminal, Read, Write};
use std::os::fd::AsRawFd;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use zeroize::Zeroizing;

use crate::args::{CliOptions, EncryptionChoice};
use crate::error::Error;

pub const SYSTEM_CONFIG_PATH: &str = "/etc/termbeam/termbeam.conf";
pub const SYSTEM_CONFIG_ENV: &str = "TERMBEAM_SYSTEM_CONFIG";

/// Parses a simple `key = value` config file. Only `password` is used; other
/// keys and comment lines are ignored. Single-quoted values are literal;
/// double-quoted values decode `\\`, `\"`, `\n`, `\r` and `\t`.
pub fn parse_config(text: &str) -> Result<Option<Zeroizing<Vec<u8>>>, Error> {
    let mut password: Option<Zeroizing<Vec<u8>>> = None;
    for (index, raw) in text.lines().enumerate() {
        let line_number = index + 1;
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            return Err(Error::InvalidArgument(format!(
                "config line {line_number} is not a key = value pair"
            )));
        };
        if key.trim() != "password" {
            continue;
        }
        let bytes = parse_config_value(value.trim(), line_number)?;
        if bytes.is_empty() {
            return Err(Error::InvalidArgument(
                "config password must not be empty".to_string(),
            ));
        }
        password = Some(bytes);
    }
    Ok(password)
}

fn parse_config_value(value: &str, line: usize) -> Result<Zeroizing<Vec<u8>>, Error> {
    if let Some(rest) = value.strip_prefix('"') {
        let Some(inner) = rest.strip_suffix('"') else {
            return Err(Error::InvalidArgument(format!(
                "config line {line}: unterminated double-quoted value"
            )));
        };
        return unescape_double_quoted(inner, line);
    }
    if let Some(rest) = value.strip_prefix('\'') {
        let Some(inner) = rest.strip_suffix('\'') else {
            return Err(Error::InvalidArgument(format!(
                "config line {line}: unterminated single-quoted value"
            )));
        };
        if inner.contains('\'') {
            return Err(Error::InvalidArgument(format!(
                "config line {line}: mismatched quotes in value"
            )));
        }
        return Ok(Zeroizing::new(inner.as_bytes().to_vec()));
    }
    if value.contains('"') || value.contains('\'') {
        return Err(Error::InvalidArgument(format!(
            "config line {line}: mismatched quotes in value"
        )));
    }
    Ok(Zeroizing::new(value.as_bytes().to_vec()))
}

fn unescape_double_quoted(inner: &str, line: usize) -> Result<Zeroizing<Vec<u8>>, Error> {
    let mut bytes = Zeroizing::new(Vec::with_capacity(inner.len()));
    let mut chars = inner.chars();
    while let Some(ch) = chars.next() {
        match ch {
            '\\' => match chars.next() {
                Some('\\') => bytes.push(b'\\'),
                Some('"') => bytes.push(b'"'),
                Some('n') => bytes.push(b'\n'),
                Some('r') => bytes.push(b'\r'),
                Some('t') => bytes.push(b'\t'),
                Some(other) => {
                    return Err(Error::InvalidArgument(format!(
                        "config line {line}: invalid escape sequence \\{other} in double-quoted value"
                    )));
                }
                None => {
                    return Err(Error::InvalidArgument(format!(
                        "config line {line}: dangling backslash in double-quoted value"
                    )));
                }
            },
            '"' => {
                return Err(Error::InvalidArgument(format!(
                    "config line {line}: mismatched quotes in value"
                )));
            }
            other => {
                let mut buf = [0u8; 4];
                bytes.extend_from_slice(other.encode_utf8(&mut buf).as_bytes());
            }
        }
    }
    Ok(bytes)
}

/// Reads a passphrase from the first line of a file, stripping only the line
/// ending so intentional spaces are preserved.
pub fn read_password_file(path: &str) -> Result<Zeroizing<Vec<u8>>, Error> {
    let text = Zeroizing::new(
        fs::read_to_string(path)
            .map_err(|err| Error::InvalidArgument(format!("failed to read {path}: {err}")))?,
    );
    let line = text.split('\n').next().unwrap_or("");
    let line = line.strip_suffix('\r').unwrap_or(line);
    if line.is_empty() {
        return Err(Error::InvalidArgument(format!(
            "password file {path} is empty"
        )));
    }
    Ok(Zeroizing::new(line.as_bytes().to_vec()))
}

fn user_config_path() -> Option<PathBuf> {
    if let Ok(dir) = std::env::var("XDG_CONFIG_HOME") {
        if !dir.is_empty() {
            return Some(PathBuf::from(dir).join("termbeam/termbeam.conf"));
        }
    }
    std::env::var("HOME")
        .ok()
        .filter(|home| !home.is_empty())
        .map(|home| PathBuf::from(home).join(".config/termbeam/termbeam.conf"))
}

fn system_config_path() -> PathBuf {
    if let Some(path) = std::env::var_os(SYSTEM_CONFIG_ENV) {
        if !path.is_empty() {
            return PathBuf::from(path);
        }
    }
    PathBuf::from(SYSTEM_CONFIG_PATH)
}

fn read_config_password(path: &Path) -> Result<Option<Zeroizing<Vec<u8>>>, Error> {
    match fs::read_to_string(path) {
        Ok(text) => {
            let text = Zeroizing::new(text);
            parse_config(&text)
                .map_err(|err| Error::InvalidArgument(format!("{}: {err}", path.display())))
        }
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(Error::InvalidArgument(format!(
            "cannot read {}: {err} (use --no-encrypt to send without encryption)",
            path.display()
        ))),
    }
}

fn load_default_password_from(
    user: Option<&Path>,
    system: &Path,
) -> Result<Option<Zeroizing<Vec<u8>>>, Error> {
    if let Some(user) = user {
        if let Some(password) = read_config_password(user)? {
            return Ok(Some(password));
        }
    }
    read_config_password(system)
}

/// Checks the user config before the system config. A config file that exists
/// but cannot be read is an error so an unreadable config never silently
/// degrades to an unencrypted transfer. If the user config supplies a
/// passphrase, the system config is not read.
pub fn load_default_password() -> Result<Option<Zeroizing<Vec<u8>>>, Error> {
    let user = user_config_path();
    let system = system_config_path();
    load_default_password_from(user.as_deref(), &system)
}

/// Resolves the passphrase for this run according to options and config.
pub fn resolve_password(options: &CliOptions) -> Result<Option<Zeroizing<Vec<u8>>>, Error> {
    if options.encryption == EncryptionChoice::Disabled {
        if options.password_file.is_some() || options.config.is_some() {
            return Err(Error::InvalidArgument(
                "--no-encrypt cannot be combined with --password-file or --config".to_string(),
            ));
        }
        return Ok(None);
    }
    if options.config.is_some() && options.password_file.is_some() {
        return Err(Error::InvalidArgument(
            "use either --config or --password-file, not both".to_string(),
        ));
    }

    if let Some(path) = &options.password_file {
        return read_password_file(path).map(Some);
    }

    let configured = if let Some(path) = &options.config {
        let text = Zeroizing::new(
            fs::read_to_string(path)
                .map_err(|err| Error::InvalidArgument(format!("failed to read {path}: {err}")))?,
        );
        parse_config(&text).map_err(|err| Error::InvalidArgument(format!("{path}: {err}")))?
    } else {
        load_default_password()?
    };

    if let Some(password) = configured {
        return Ok(Some(password));
    }

    match options.encryption {
        EncryptionChoice::Required => prompt_password().map(Some),
        EncryptionChoice::Auto => Ok(None),
        EncryptionChoice::Disabled => Ok(None),
    }
}

struct EchoGuard {
    file: fs::File,
    lflag: libc::tcflag_t,
}

impl EchoGuard {
    fn restore(&self) {
        let mut term = unsafe { std::mem::zeroed::<libc::termios>() };
        let fd = self.file.as_raw_fd();
        if unsafe { libc::tcgetattr(fd, &mut term) } == 0 {
            term.c_lflag = self.lflag;
            unsafe {
                libc::tcsetattr(fd, libc::TCSANOW, &term);
            }
        }
    }
}

impl Drop for EchoGuard {
    fn drop(&mut self) {
        self.restore();
    }
}

static PROMPT_INTERRUPTED: AtomicBool = AtomicBool::new(false);

extern "C" fn prompt_signal_handler(_signal: libc::c_int) {
    PROMPT_INTERRUPTED.store(true, Ordering::SeqCst);
}

struct SignalGuard {
    old_int: libc::sigaction,
    old_term: libc::sigaction,
}

impl SignalGuard {
    fn install() -> Result<Self, Error> {
        PROMPT_INTERRUPTED.store(false, Ordering::SeqCst);
        let mut action = unsafe { std::mem::zeroed::<libc::sigaction>() };
        action.sa_sigaction = prompt_signal_handler as *const () as usize;
        action.sa_flags = 0;
        unsafe {
            libc::sigemptyset(&mut action.sa_mask);
        }
        let mut old_int = unsafe { std::mem::zeroed::<libc::sigaction>() };
        let mut old_term = unsafe { std::mem::zeroed::<libc::sigaction>() };
        if unsafe { libc::sigaction(libc::SIGINT, &action, &mut old_int) } != 0 {
            return Err(Error::InvalidArgument(
                "cannot install passphrase prompt signal handler".to_string(),
            ));
        }
        if unsafe { libc::sigaction(libc::SIGTERM, &action, &mut old_term) } != 0 {
            unsafe {
                libc::sigaction(libc::SIGINT, &old_int, std::ptr::null_mut());
            }
            return Err(Error::InvalidArgument(
                "cannot install passphrase prompt signal handler".to_string(),
            ));
        }
        Ok(Self { old_int, old_term })
    }
}

impl Drop for SignalGuard {
    fn drop(&mut self) {
        unsafe {
            libc::sigaction(libc::SIGINT, &self.old_int, std::ptr::null_mut());
            libc::sigaction(libc::SIGTERM, &self.old_term, std::ptr::null_mut());
        }
    }
}

fn prompt_password() -> Result<Zeroizing<Vec<u8>>, Error> {
    if !io::stdin().is_terminal() && !Path::new("/dev/tty").exists() {
        return Err(Error::InvalidArgument(
            "passphrase required but no terminal is available; use --config or --password-file"
                .to_string(),
        ));
    }
    let mut file = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open("/dev/tty")
        .map_err(|err| {
            Error::InvalidArgument(format!(
                "passphrase required but /dev/tty is unavailable: {err}; use --config or --password-file"
            ))
        })?;

    file.write_all(b"termbeam passphrase: ")
        .map_err(Error::Io)?;
    file.flush().map_err(Error::Io)?;

    let fd = file.as_raw_fd();
    let mut term = unsafe { std::mem::zeroed::<libc::termios>() };
    if unsafe { libc::tcgetattr(fd, &mut term) } != 0 {
        return Err(Error::InvalidArgument(
            "cannot read passphrase from /dev/tty".to_string(),
        ));
    }
    let signal_guard = SignalGuard::install()?;
    let mut guard = EchoGuard {
        file,
        lflag: term.c_lflag,
    };
    term.c_lflag &= !libc::ECHO;
    if unsafe { libc::tcsetattr(fd, libc::TCSANOW, &term) } != 0 {
        return Err(Error::InvalidArgument(
            "cannot configure /dev/tty for passphrase input".to_string(),
        ));
    }

    let mut bytes = Zeroizing::new(Vec::new());
    let mut reader = guard.file.try_clone().map_err(Error::Io)?;
    let mut byte = [0u8; 1];
    let mut read_error: Option<Error> = None;
    loop {
        match reader.read(&mut byte) {
            Ok(0) => break,
            Ok(_) if byte[0] == b'\n' => break,
            Ok(_) if byte[0] != b'\r' => bytes.push(byte[0]),
            Ok(_) => {}
            Err(err) if err.kind() == io::ErrorKind::Interrupted => {
                if PROMPT_INTERRUPTED.load(Ordering::SeqCst) {
                    read_error = Some(Error::Io(io::Error::new(
                        io::ErrorKind::Interrupted,
                        "passphrase prompt interrupted",
                    )));
                    break;
                }
            }
            Err(err) => {
                read_error = Some(Error::Io(err));
                break;
            }
        }
    }
    guard.restore();
    let _ = guard.file.write_all(b"\n");
    let _ = guard.file.flush();
    drop(reader);
    drop(guard);
    drop(signal_guard);
    if let Some(err) = read_error {
        return Err(err);
    }
    if bytes.is_empty() {
        return Err(Error::InvalidArgument(
            "passphrase must not be empty".to_string(),
        ));
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn escaped_double_quoted(raw: &[u8]) -> String {
        let mut out = String::from("\"");
        for &byte in raw {
            match byte {
                b'\\' => out.push_str("\\\\"),
                b'"' => out.push_str("\\\""),
                b'\n' => out.push_str("\\n"),
                b'\r' => out.push_str("\\r"),
                b'\t' => out.push_str("\\t"),
                other => {
                    assert!(other.is_ascii(), "test helper expects ASCII");
                    out.push(other as char);
                }
            }
        }
        out.push('"');
        out
    }

    fn test_dir(tag: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("termbeam-config-test-{}-{tag}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn parse_config_reads_password_and_ignores_other_lines() {
        let text = "# comment\nother = value\npassword = hello world\n";
        let parsed = parse_config(text).unwrap().expect("password");
        assert_eq!(parsed.as_slice(), b"hello world");
        assert!(parse_config("# only comments\n").unwrap().is_none());
        let parsed = parse_config("password = \" spaced \"\n")
            .unwrap()
            .expect("password");
        assert_eq!(parsed.as_slice(), b" spaced ");
        assert!(parse_config("password =\n").is_err());
        assert!(parse_config("not a pair\n").is_err());
    }

    #[test]
    fn parse_config_double_quoted_escapes_roundtrip() {
        let cases: &[&[u8]] = &[
            b"pass with spaces",
            b" leading and trailing ",
            b"quote\"inside",
            b"back\\slash",
            b"line\nbreak",
            b"carriage\rreturn",
            b"tab\there",
            b"mix \\\" \n \r \t end",
            b"   ",
        ];
        for raw in cases {
            let text = format!("password = {}\n", escaped_double_quoted(raw));
            let parsed = parse_config(&text).unwrap().expect("password");
            assert_eq!(parsed.as_slice(), *raw, "config text: {text:?}");
        }
        // Single-quoted values remain literal.
        let parsed = parse_config("password = 'a\\nb \"c\"  '\n")
            .unwrap()
            .expect("password");
        assert_eq!(parsed.as_slice(), b"a\\nb \"c\"  ");
    }

    #[test]
    fn parse_config_rejects_malformed_quotes_and_escapes() {
        for text in [
            "password = \"unterminated\n",
            "password = 'unterminated\n",
            "password = \"abc\\\n",
            "password = \"abc\\\"\n",
            "password = \"abc\\q\"\n",
            "password = \"ab\"cd\"\n",
            "password = 'ab'cd'\n",
            "password = abc\"\n",
            "password = abc'\n",
            "password = \"\"\n",
            "password = ''\n",
        ] {
            assert!(
                parse_config(text).is_err(),
                "text {text:?} must be rejected"
            );
        }
    }

    #[test]
    fn read_password_file_takes_first_line_verbatim() {
        let path = std::env::temp_dir().join(format!(
            "termbeam-passfile-{}-{}.txt",
            std::process::id(),
            line!()
        ));
        std::fs::write(&path, " pass with spaces \r\nsecond line\n").unwrap();
        assert_eq!(
            read_password_file(path.to_str().unwrap())
                .unwrap()
                .as_slice(),
            b" pass with spaces "
        );
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn default_password_prefers_user_config_without_reading_system() {
        let dir = test_dir("user-precedence");
        let user = dir.join("user.conf");
        fs::write(&user, "password = user-pass\n").unwrap();
        let unreadable_system = dir.join("system-dir.conf");
        fs::create_dir(&unreadable_system).unwrap();
        let password = load_default_password_from(Some(&user), &unreadable_system)
            .expect("user password wins even when system config is unreadable")
            .expect("password");
        assert_eq!(password.as_slice(), b"user-pass");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn default_password_falls_back_to_system_and_fails_closed() {
        let dir = test_dir("system-fallback");
        let user = dir.join("user.conf");
        fs::write(&user, "# no password here\nother = value\n").unwrap();
        let system = dir.join("system.conf");
        fs::write(&system, "password = system-pass\n").unwrap();
        let password = load_default_password_from(Some(&user), &system)
            .unwrap()
            .expect("password");
        assert_eq!(password.as_slice(), b"system-pass");

        // An existing but unreadable user config fails closed even when the
        // system config has a password.
        let unreadable_user = dir.join("user-dir.conf");
        fs::create_dir(&unreadable_user).unwrap();
        let err = load_default_password_from(Some(&unreadable_user), &system).unwrap_err();
        let message = err.to_string();
        assert!(message.contains("cannot read"), "{message}");
        assert!(message.contains("--no-encrypt"), "{message}");

        // An existing but unreadable system config fails closed with the
        // --no-encrypt hint.
        let missing_user = dir.join("missing-user.conf");
        let unreadable_system = dir.join("system-dir.conf");
        fs::create_dir(&unreadable_system).unwrap();
        let err = load_default_password_from(Some(&missing_user), &unreadable_system).unwrap_err();
        let message = err.to_string();
        assert!(message.contains("cannot read"), "{message}");
        assert!(message.contains("--no-encrypt"), "{message}");

        // Neither path exists -> no configured password.
        let missing_system = dir.join("missing-system.conf");
        assert!(
            load_default_password_from(Some(&missing_user), &missing_system)
                .unwrap()
                .is_none()
        );
        fs::remove_dir_all(&dir).unwrap();
    }
}
