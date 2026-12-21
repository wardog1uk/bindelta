use std::ffi::OsString;
use std::path::PathBuf;

/// Usage text displayed for `--help` and CLI usage errors.
pub const USAGE: &str = "\
Usage: bindelta <LEFT> <RIGHT>

A console-based binary file diff viewer.

Options:
  -h, --help     Print help
  -V, --version  Print version";

/// Parsed command-line action for `bindelta`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// Compare two binary files.
    Diff { left: PathBuf, right: PathBuf },
    /// Print usage information.
    Help,
    /// Print package version.
    Version,
}

/// Parse command-line arguments (including `argv[0]`) into a [`Command`].
pub fn parse_args<I, S>(args: I) -> Result<Command, String>
where
    I: IntoIterator<Item = S>,
    S: Into<OsString>,
{
    let mut positional: Vec<PathBuf> = Vec::with_capacity(2);
    let mut end_of_options = false;

    for raw in args.into_iter().skip(1) {
        let arg: OsString = raw.into();
        if !end_of_options && let Some(s) = arg.to_str() {
            match s {
                "--" => {
                    end_of_options = true;
                    continue;
                }
                "-h" | "--help" => return Ok(Command::Help),
                "-V" | "--version" => return Ok(Command::Version),
                _ if s.starts_with('-') && s != "-" => {
                    return Err(format!("unknown option: {s}"));
                }
                _ => {}
            }
        }
        positional.push(PathBuf::from(arg));
    }

    let mut iter = positional.into_iter();
    match (iter.next(), iter.next(), iter.next()) {
        (Some(left), Some(right), None) => Ok(Command::Diff { left, right }),
        (None, _, _) | (Some(_), None, _) => {
            Err("expected two file paths: <LEFT> and <RIGHT>".to_string())
        }
        (Some(_), Some(_), Some(extra)) => {
            Err(format!("unexpected extra argument: {}", extra.display()))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<Command, String> {
        parse_args(args.iter().copied())
    }

    #[test]
    fn parses_help_flags() {
        assert_eq!(parse(&["bindelta", "-h"]), Ok(Command::Help));
        assert_eq!(parse(&["bindelta", "--help"]), Ok(Command::Help));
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
    fn rejects_missing_arguments() {
        assert!(parse(&["bindelta"]).is_err());
        assert!(parse(&["bindelta", "only_one.bin"]).is_err());
    }

    #[test]
    fn rejects_extra_arguments() {
        let err = parse(&["bindelta", "a.bin", "b.bin", "c.bin"]).unwrap_err();
        assert!(err.contains("c.bin"));
    }

    #[test]
    fn rejects_unknown_flags() {
        let err = parse(&["bindelta", "--unknown"]).unwrap_err();
        assert!(err.contains("--unknown"));

        let short_err = parse(&["bindelta", "-x"]).unwrap_err();
        assert!(short_err.contains("-x"));
    }
}
