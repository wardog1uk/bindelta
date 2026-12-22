use std::ffi::OsString;
use std::fmt;
use std::path::{Path, PathBuf};

/// Format the usage and help text using the invoked program name.
pub fn format_usage(program: &str) -> String {
    let program = if program.trim().is_empty() {
        env!("CARGO_PKG_NAME")
    } else {
        program
    };

    format!(
        "\
{pkg} {ver} - {desc}

Usage: {program} [OPTIONS] <LEFT> <RIGHT>

Arguments:
  <LEFT>   Path to the first (left) binary file
  <RIGHT>  Path to the second (right) binary file

Options:
  -h, --help     Print help
  -V, --version  Print version

Examples:
  {program} original.bin modified.bin
  {program} -- -left.bin -right.bin

Keybindings:
  ↑/↓, k/j             Move cursor by row
  ←/→, h/l             Move cursor by 1 byte
  PgUp/PgDn, Ctrl+U/D  Scroll by page
  g/Home, G/End        Jump to start or end of file
  n/Tab, p/Shift+Tab   Jump to next or previous diff hunk
  q, Esc, Ctrl+C       Quit",
        pkg = env!("CARGO_PKG_NAME"),
        ver = env!("CARGO_PKG_VERSION"),
        desc = env!("CARGO_PKG_DESCRIPTION"),
    )
}

/// Parsed command-line action for `bindelta`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// Compare two binary files.
    Diff { left: PathBuf, right: PathBuf },
    /// Print usage information using the invoked program name.
    Help { program: String },
    /// Print package version.
    Version,
}

/// Command-line parsing error carrying the invoked program name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CliError {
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
pub fn parse_args<I, S>(args: I) -> Result<Command, CliError>
where
    I: IntoIterator<Item = S>,
    S: Into<OsString>,
{
    let mut raw_args = args.into_iter().map(Into::into);
    let program = program_name_from_arg0(raw_args.next());

    let mut positional: Vec<PathBuf> = Vec::with_capacity(2);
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
        (Some(left), Some(right), None) => Ok(Command::Diff { left, right }),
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

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<Command, CliError> {
        parse_args(args.iter().copied())
    }

    #[test]
    fn parses_help_flags() {
        assert_eq!(
            parse(&["bindelta", "-h"]),
            Ok(Command::Help {
                program: "bindelta".to_string(),
            })
        );
        assert_eq!(
            parse(&["/usr/local/bin/bdiff", "--help"]),
            Ok(Command::Help {
                program: "bdiff".to_string(),
            })
        );
    }

    #[test]
    fn parses_version_flags() {
        assert_eq!(parse(&["bindelta", "-V"]), Ok(Command::Version));
        assert_eq!(parse(&["bindelta", "--version"]), Ok(Command::Version));
    }

    #[test]
    fn parses_two_file_paths() {
        assert_eq!(
            parse(&["bindelta", "a.bin", "b.bin"]),
            Ok(Command::Diff {
                left: PathBuf::from("a.bin"),
                right: PathBuf::from("b.bin"),
            })
        );
    }

    #[test]
    fn supports_double_dash_separator() {
        assert_eq!(
            parse(&["bindelta", "--", "-left.bin", "--right.bin"]),
            Ok(Command::Diff {
                left: PathBuf::from("-left.bin"),
                right: PathBuf::from("--right.bin"),
            })
        );
    }

    #[test]
    fn no_arguments_displays_usage_with_invoked_program_name() {
        let err = parse(&["./target/debug/bindelta"]).unwrap_err();
        assert_eq!(
            err,
            CliError::NoArguments {
                program: "bindelta".to_string(),
            }
        );

        let output = err.to_string();
        assert!(output.starts_with(&format!(
            "{} {} - {}",
            env!("CARGO_PKG_NAME"),
            env!("CARGO_PKG_VERSION"),
            env!("CARGO_PKG_DESCRIPTION")
        )));
        assert!(output.contains("Usage: bindelta [OPTIONS] <LEFT> <RIGHT>"));
        assert!(output.contains("Arguments:"));
        assert!(output.contains("Options:"));
        assert!(output.contains("Examples:"));
        assert!(output.contains("bindelta original.bin modified.bin"));
        assert!(output.contains("Keybindings:"));
        assert!(!output.contains("error:"));

        let custom = parse(&["/opt/tools/my-bindelta"]).unwrap_err().to_string();
        assert!(custom.contains("Usage: my-bindelta [OPTIONS] <LEFT> <RIGHT>"));
        assert!(custom.contains("my-bindelta original.bin modified.bin"));

        let empty_argv = parse(&[]).unwrap_err().to_string();
        assert!(empty_argv.contains("Usage: bindelta [OPTIONS] <LEFT> <RIGHT>"));
    }

    #[test]
    fn rejects_incomplete_and_missing_arguments() {
        let one = parse(&["./bindelta", "only_one.bin"]).unwrap_err();
        assert_eq!(
            one,
            CliError::InvalidArguments {
                program: "bindelta".to_string(),
                message: "missing second file path: <RIGHT>".to_string(),
            }
        );
        let one_msg = one.to_string();
        assert!(one_msg.contains("bindelta: missing second file path: <RIGHT>"));
        assert!(one_msg.contains("Usage: bindelta [OPTIONS] <LEFT> <RIGHT>"));
        assert!(one_msg.contains("Try 'bindelta --help' for more information."));

        let sep_only = parse(&["bindelta", "--"]).unwrap_err();
        assert_eq!(
            sep_only,
            CliError::InvalidArguments {
                program: "bindelta".to_string(),
                message: "expected two file paths: <LEFT> and <RIGHT>".to_string(),
            }
        );
    }

    #[test]
    fn rejects_extra_arguments() {
        let err = parse(&["bindelta", "a.bin", "b.bin", "c.bin"])
            .unwrap_err()
            .to_string();
        assert!(err.contains("c.bin"));
        assert!(err.contains("Usage: bindelta [OPTIONS] <LEFT> <RIGHT>"));
    }

    #[test]
    fn rejects_unknown_flags() {
        let err = parse(&["bindelta", "--unknown"]).unwrap_err().to_string();
        assert!(err.contains("--unknown"));
        assert!(err.contains("bindelta: unknown option: --unknown"));

        let short_err = parse(&["bindelta", "-x"]).unwrap_err().to_string();
        assert!(short_err.contains("-x"));
    }

    #[test]
    fn format_usage_falls_back_when_program_is_blank() {
        let text = format_usage("   ");
        assert!(text.contains("Usage: bindelta [OPTIONS] <LEFT> <RIGHT>"));
    }
}
