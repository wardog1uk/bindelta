use std::ffi::OsString;
use std::fmt::{self, Write as _};
use std::path::{Path, PathBuf};

use crate::viewer::KEYBINDINGS;

/// Format the package name and version line.
pub(crate) fn format_version() -> String {
    format!("{} {}", env!("CARGO_PKG_NAME"), env!("CARGO_PKG_VERSION"))
}

/// Format the usage and help text using the invoked program name.
pub(crate) fn format_usage(program: &str) -> String {
    let program = if program.trim().is_empty() {
        env!("CARGO_PKG_NAME")
    } else {
        program
    };

    let key_col_w = KEYBINDINGS
        .iter()
        .map(|entry| entry.cli_keys.chars().count())
        .max()
        .unwrap_or(0);
    let mut keybindings = String::new();
    for (idx, entry) in KEYBINDINGS.iter().enumerate() {
        if idx > 0 {
            keybindings.push('\n');
        }
        let pad = key_col_w - entry.cli_keys.chars().count() + 2;
        let _ = write!(
            keybindings,
            "  {}{}{}",
            entry.cli_keys,
            " ".repeat(pad),
            entry.cli_desc
        );
    }

    format!(
        "\
{pkg} {ver} - {desc}

Usage: {program} [OPTIONS] <LEFT> <RIGHT>

Arguments:
  <LEFT>   Path to the first (left) binary file
  <RIGHT>  Path to the second (right) binary file

Options:
  -a, --align    Align shifted byte blocks (prevents cascading diffs)
  -h, --help     Print help
  -V, --version  Print version

Examples:
  {program} original.bin modified.bin
  {program} -a original.bin modified.bin
  {program} -- -left.bin -right.bin

Keybindings:
{keybindings}",
        pkg = env!("CARGO_PKG_NAME"),
        ver = env!("CARGO_PKG_VERSION"),
        desc = env!("CARGO_PKG_DESCRIPTION"),
    )
}

/// Parsed command-line action for `bindelta`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Command {
    /// Compare two binary files.
    Diff {
        left: PathBuf,
        right: PathBuf,
        align: bool,
    },
    /// Print usage information using the invoked program name.
    Help { program: String },
    /// Print package version.
    Version,
}

/// Command-line parsing error carrying the invoked program name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum CliError {
    /// Program was invoked with no parameters.
    NoArguments { program: String },
    /// Invalid or incomplete command-line invocation.
    InvalidArguments { program: String, message: String },
}

impl fmt::Display for CliError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoArguments { program } => write!(f, "{}", format_usage(program)),
            Self::InvalidArguments { program, message } => write!(
                f,
                "{program}: {message}\n\nUsage: {program} [OPTIONS] <LEFT> <RIGHT>\n\nTry '{program} --help' for more information."
            ),
        }
    }
}

impl std::error::Error for CliError {}

fn program_name_from_arg0(arg0: Option<OsString>) -> String {
    arg0.and_then(|raw| {
        Path::new(&raw)
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .filter(|name| !name.trim().is_empty())
    })
    .unwrap_or_else(|| env!("CARGO_PKG_NAME").to_string())
}

/// Parse command-line arguments (including `argv[0]`) into a [`Command`].
pub(crate) fn parse_args<I, S>(args: I) -> Result<Command, CliError>
where
    I: IntoIterator<Item = S>,
    S: Into<OsString>,
{
    let mut raw_args = args.into_iter().map(Into::into);
    let program = program_name_from_arg0(raw_args.next());

    let mut positional: Vec<PathBuf> = Vec::with_capacity(2);
    let mut align = false;
    let mut end_of_options = false;
    let mut saw_any_arg = false;

    for arg in raw_args {
        saw_any_arg = true;
        if !end_of_options && let Some(s) = arg.to_str() {
            match s {
                "--" => {
                    end_of_options = true;
                    continue;
                }
                "-a" | "--align" => {
                    align = true;
                    continue;
                }
                "-h" | "--help" => return Ok(Command::Help { program }),
                "-V" | "--version" => return Ok(Command::Version),
                _ if s.starts_with('-') && s != "-" => {
                    return Err(CliError::InvalidArguments {
                        program,
                        message: format!("unknown option: {s}"),
                    });
                }
                _ => {}
            }
        }
        positional.push(PathBuf::from(arg));
    }

    if !saw_any_arg {
        return Err(CliError::NoArguments { program });
    }

    let mut iter = positional.into_iter();
    match (iter.next(), iter.next(), iter.next()) {
        (Some(left), Some(right), None) => Ok(Command::Diff { left, right, align }),
        (None, _, _) => Err(CliError::InvalidArguments {
            program,
            message: "expected two file paths: <LEFT> and <RIGHT>".to_string(),
        }),
        (Some(_), None, _) => Err(CliError::InvalidArguments {
            program,
            message: "missing second file path: <RIGHT>".to_string(),
        }),
        (Some(_), Some(_), Some(extra)) => Err(CliError::InvalidArguments {
            program,
            message: format!("unexpected extra argument: {}", extra.display()),
        }),
    }
}
