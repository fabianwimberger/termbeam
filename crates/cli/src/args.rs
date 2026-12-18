//! Command-line parsing and options for the sender.

use std::str::FromStr;

use crate::error::Error;
use crate::render::Renderer;
use crate::symbol::Symbology;

pub const DEFAULT_FPS: u8 = 12;
pub const MIN_FPS: u8 = 1;
pub const MAX_FPS: u8 = 30;
pub const DEFAULT_MODULE_SCALE: u8 = 1;

/// Whether the transfer should be encrypted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EncryptionChoice {
    /// Encrypt when a password is configured or found in the default config.
    Auto,
    /// Require a passphrase (prompt on the terminal when none is configured).
    Required,
    /// Never encrypt, even when a default config contains a password.
    Disabled,
}

/// Parsed CLI options for a streaming/info run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CliOptions {
    pub input: String,
    pub fps: u8,
    pub symbol: Option<u16>,
    pub module_scale: u8,
    pub renderer: Renderer,
    pub symbology: Symbology,
    pub info: bool,
    pub encryption: EncryptionChoice,
    pub password_file: Option<String>,
    pub config: Option<String>,
}

/// Top-level result of command-line parsing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParsedArgs {
    Run(CliOptions),
    Help,
    Version,
}

fn take_value(
    args: &[String],
    index: &mut usize,
    option: &str,
    inline: Option<String>,
) -> Result<String, Error> {
    if let Some(value) = inline {
        return Ok(value);
    }
    let value = args
        .get(*index)
        .cloned()
        .ok_or_else(|| Error::InvalidArgument(format!("option {option} requires a value")))?;
    *index += 1;
    Ok(value)
}

fn parse_number<T: FromStr>(option: &str, value: &str) -> Result<T, Error> {
    value
        .parse::<T>()
        .map_err(|_| Error::InvalidArgument(format!("invalid value '{value}' for option {option}")))
}

/// Hand-rolled CLI argument parser. Accepts `--opt value` and `--opt=value`.
pub fn parse_args<I, S>(args: I) -> Result<ParsedArgs, Error>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let args: Vec<String> = args
        .into_iter()
        .map(|arg| arg.as_ref().to_string())
        .collect();
    let mut fps = DEFAULT_FPS;
    let mut symbol: Option<u16> = None;
    let mut module_scale = DEFAULT_MODULE_SCALE;
    let mut renderer = Renderer::Auto;
    let mut symbology = Symbology::Aztec;
    let mut info = false;
    let mut encryption = EncryptionChoice::Auto;
    let mut password_file: Option<String> = None;
    let mut config: Option<String> = None;
    let mut help = false;
    let mut version = false;
    let mut input: Option<String> = None;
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
                        return Err(Error::InvalidArgument(
                            "--help does not take a value".to_string(),
                        ));
                    }
                    help = true;
                }
                "--version" => {
                    if inline.is_some() {
                        return Err(Error::InvalidArgument(
                            "--version does not take a value".to_string(),
                        ));
                    }
                    version = true;
                }
                "--info" => {
                    if inline.is_some() {
                        return Err(Error::InvalidArgument(
                            "--info does not take a value".to_string(),
                        ));
                    }
                    info = true;
                }
                "--encrypt" => {
                    if inline.is_some() {
                        return Err(Error::InvalidArgument(
                            "--encrypt does not take a value".to_string(),
                        ));
                    }
                    if encryption == EncryptionChoice::Disabled {
                        return Err(Error::InvalidArgument(
                            "--encrypt cannot be combined with --no-encrypt".to_string(),
                        ));
                    }
                    encryption = EncryptionChoice::Required;
                }
                "--no-encrypt" => {
                    if inline.is_some() {
                        return Err(Error::InvalidArgument(
                            "--no-encrypt does not take a value".to_string(),
                        ));
                    }
                    if encryption == EncryptionChoice::Required {
                        return Err(Error::InvalidArgument(
                            "--no-encrypt cannot be combined with --encrypt".to_string(),
                        ));
                    }
                    encryption = EncryptionChoice::Disabled;
                }
                "--password-file" => {
                    let value = take_value(&args, &mut index, "--password-file", inline)?;
                    if password_file.is_some() {
                        return Err(Error::InvalidArgument(
                            "--password-file may be given only once".to_string(),
                        ));
                    }
                    password_file = Some(value);
                }
                "--config" => {
                    let value = take_value(&args, &mut index, "--config", inline)?;
                    if config.is_some() {
                        return Err(Error::InvalidArgument(
                            "--config may be given only once".to_string(),
                        ));
                    }
                    config = Some(value);
                }
                "--fps" => {
                    let value = take_value(&args, &mut index, "--fps", inline)?;
                    let parsed: u32 = parse_number("--fps", &value)?;
                    if !(u32::from(MIN_FPS)..=u32::from(MAX_FPS)).contains(&parsed) {
                        return Err(Error::InvalidArgument(format!(
                            "invalid value '{value}' for option --fps; expected {MIN_FPS}..={MAX_FPS}"
                        )));
                    }
                    fps = parsed as u8;
                }
                "--symbol" => {
                    let value = take_value(&args, &mut index, "--symbol", inline)?;
                    let parsed: u16 = parse_number("--symbol", &value)?;
                    symbol = Some(parsed);
                }
                "--module-scale" => {
                    let value = take_value(&args, &mut index, "--module-scale", inline)?;
                    let parsed: u8 = parse_number("--module-scale", &value)?;
                    if !matches!(parsed, 1 | 2) {
                        return Err(Error::InvalidModuleScale(parsed));
                    }
                    module_scale = parsed;
                }
                "--renderer" => {
                    let value = take_value(&args, &mut index, "--renderer", inline)?;
                    renderer = value.parse::<Renderer>()?;
                }
                "--symbology" => {
                    let value = take_value(&args, &mut index, "--symbology", inline)?;
                    symbology = value.parse::<Symbology>()?;
                }
                _ => {
                    return Err(Error::InvalidArgument(format!(
                        "unknown option '{name}'; run with --help for usage"
                    )));
                }
            }
            continue;
        }
        if !only_positional && arg.starts_with('-') && arg != "-" {
            match arg.as_str() {
                "-h" => help = true,
                "-V" => version = true,
                _ => {
                    return Err(Error::InvalidArgument(format!(
                        "unknown option '{arg}'; run with --help for usage"
                    )));
                }
            }
            continue;
        }
        if input.is_some() {
            return Err(Error::InvalidArgument(
                "expected exactly one input file (or '-' for stdin)".to_string(),
            ));
        }
        input = Some(arg);
    }

    if help {
        return Ok(ParsedArgs::Help);
    }
    if version {
        return Ok(ParsedArgs::Version);
    }
    let input = input.ok_or_else(|| {
        Error::InvalidArgument("missing input file (or '-' for stdin)".to_string())
    })?;
    Ok(ParsedArgs::Run(CliOptions {
        input,
        fps,
        symbol,
        module_scale,
        renderer,
        symbology,
        info,
        encryption,
        password_file,
        config,
    }))
}
