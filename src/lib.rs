mod align;
mod cli;
mod diff;
mod term;
mod viewer;

use std::ffi::OsString;
use std::io::{self, IsTerminal, Write};
use std::path::Path;
use std::process::ExitCode;

use crate::cli::Command;
use crate::diff::{DiffMode, DiffReport, FileData};
use crate::viewer::Viewer;

/// Run the `bindelta` CLI using process arguments, standard streams, and host TTY detection.
pub fn run() -> ExitCode {
    let mut stdout = io::stdout().lock();
    let mut stderr = io::stderr().lock();

    if io::stdin().is_terminal() && io::stdout().is_terminal() {
        let mut session = term::run_session;
        run_with(
            std::env::args_os(),
            OutputMode::Interactive(&mut session),
            &mut stdout,
            &mut stderr,
        )
    } else {
        let mut query_size = term::query_terminal_size;
        run_with(
            std::env::args_os(),
            OutputMode::Static(&mut query_size),
            &mut stdout,
            &mut stderr,
        )
    }
}

enum OutputMode<'a> {
    Static(&'a mut dyn FnMut() -> (usize, usize)),
    Interactive(&'a mut dyn FnMut(&mut Viewer) -> io::Result<()>),
}

fn run_with<I, S>(
    args: I,
    mode: OutputMode<'_>,
    stdout: &mut impl Write,
    stderr: &mut impl Write,
) -> ExitCode
where
    I: IntoIterator<Item = S>,
    S: Into<OsString>,
{
    match cli::parse_args(args) {
        Ok(Command::Help { program }) => {
            match writeln!(stdout, "{}", cli::format_usage(&program)) {
                Ok(()) => ExitCode::SUCCESS,
                Err(err) => {
                    let _ = writeln!(stderr, "error: output error: {err}");
                    ExitCode::FAILURE
                }
            }
        }
        Ok(Command::Version) => match writeln!(stdout, "{}", cli::format_version()) {
            Ok(()) => ExitCode::SUCCESS,
            Err(err) => {
                let _ = writeln!(stderr, "error: output error: {err}");
                ExitCode::FAILURE
            }
        },
        Ok(Command::Diff { left, right, align }) => {
            let diff_mode = if align {
                DiffMode::Aligned
            } else {
                DiffMode::Offset
            };
            match execute_diff(&left, &right, diff_mode, mode, stdout) {
                Ok(()) => ExitCode::SUCCESS,
                Err(err) => {
                    let _ = writeln!(stderr, "error: {err}");
                    ExitCode::FAILURE
                }
            }
        }
        Err(err) => {
            let _ = writeln!(stderr, "{err}");
            ExitCode::FAILURE
        }
    }
}

fn execute_diff(
    left: &Path,
    right: &Path,
    diff_mode: DiffMode,
    mode: OutputMode<'_>,
    stdout: &mut impl Write,
) -> Result<(), String> {
    let report = load_report(left, right, diff_mode)?;
    match mode {
        OutputMode::Interactive(run_session) => {
            let mut viewer = Viewer::new(report, 0, 0);
            run_session(&mut viewer).map_err(|e| format!("terminal error: {e}"))
        }
        OutputMode::Static(query_size) => {
            let (width, height) = query_size();
            let viewer = Viewer::new(report, width, height);
            writeln!(stdout, "{}", viewer.render_frame()).map_err(|e| format!("output error: {e}"))
        }
    }
}

fn load_report(left: &Path, right: &Path, mode: DiffMode) -> Result<DiffReport, String> {
    let left_data = FileData::from_path(left)
        .map_err(|e| format!("failed to read '{}': {e}", left.display()))?;
    let right_data = FileData::from_path(right)
        .map_err(|e| format!("failed to read '{}': {e}", right.display()))?;
    Ok(DiffReport::compute_with_mode(left_data, right_data, mode))
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    use super::*;
    use crate::term::{Key, Terminal, TerminalEvent};

    static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

    struct TempFile {
        path: PathBuf,
    }

    impl TempFile {
        fn new(label: &str, bytes: &[u8]) -> Self {
            let id = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
            let name = format!("bindelta_test_{}_{}_{}.bin", std::process::id(), id, label);
            let path = std::env::temp_dir().join(name);
            fs::write(&path, bytes).expect("write temp fixture");
            Self { path }
        }
    }

    impl Drop for TempFile {
        fn drop(&mut self) {
            let _ = fs::remove_file(&self.path);
        }
    }

    struct OneShotTerminal {
        size: (usize, usize),
        writes: Vec<String>,
        sent_quit: bool,
    }

    impl Terminal for OneShotTerminal {
        fn size(&self) -> (usize, usize) {
            self.size
        }

        fn write_output(&mut self, bytes: &[u8]) -> io::Result<()> {
            self.writes
                .push(String::from_utf8(bytes.to_vec()).expect("valid UTF-8"));
            Ok(())
        }

        fn read_events(&mut self, events: &mut Vec<TerminalEvent>) -> io::Result<()> {
            events.clear();
            if !self.sent_quit {
                self.sent_quit = true;
                events.push(TerminalEvent::Key(Key::Char('q')));
            } else {
                events.push(TerminalEvent::Eof);
            }
            Ok(())
        }
    }

    struct FailingWriter;

    impl Write for FailingWriter {
        fn write(&mut self, _buf: &[u8]) -> io::Result<usize> {
            Err(io::Error::new(io::ErrorKind::BrokenPipe, "broken pipe"))
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    fn run_static<I, S>(args: I, size: (usize, usize)) -> (ExitCode, String, String)
    where
        I: IntoIterator<Item = S>,
        S: Into<OsString>,
    {
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        let mut query_size = || size;
        let code = run_with(
            args,
            OutputMode::Static(&mut query_size),
            &mut stdout,
            &mut stderr,
        );
        (
            code,
            String::from_utf8(stdout).expect("UTF-8 stdout"),
            String::from_utf8(stderr).expect("UTF-8 stderr"),
        )
    }

    #[test]
    fn help_and_version_write_to_stdout_with_success_exit_code() {
        for flag in ["-h", "--help"] {
            let (code, stdout, stderr) = run_static(["/usr/local/bin/bdiff", flag], (120, 24));
            assert_eq!(code, ExitCode::SUCCESS);
            assert!(stderr.is_empty());
            assert!(stdout.starts_with(&format!(
                "{} {} - {}",
                env!("CARGO_PKG_NAME"),
                env!("CARGO_PKG_VERSION"),
                env!("CARGO_PKG_DESCRIPTION")
            )));
            assert!(stdout.contains("Usage: bdiff [OPTIONS] <LEFT> <RIGHT>"));
            assert!(stdout.contains("bdiff original.bin modified.bin"));
            assert!(stdout.contains("Keybindings:"));
        }

        // Blank argv[0] falls back to CARGO_PKG_NAME.
        let (code, stdout, stderr) = run_static(["   ", "--help"], (120, 24));
        assert_eq!(code, ExitCode::SUCCESS);
        assert!(stderr.is_empty());
        assert!(stdout.contains("Usage: bindelta [OPTIONS] <LEFT> <RIGHT>"));

        for flag in ["-V", "--version"] {
            let (code, stdout, stderr) = run_static(["bindelta", flag], (120, 24));
            assert_eq!(code, ExitCode::SUCCESS);
            assert!(stderr.is_empty());
            assert_eq!(
                stdout,
                format!("{} {}\n", env!("CARGO_PKG_NAME"), env!("CARGO_PKG_VERSION"))
            );
        }
    }

    #[test]
    fn no_arguments_writes_usage_to_stderr_without_error_prefix() {
        let (code, stdout, stderr) = run_static(["./target/debug/bindelta"], (120, 24));
        assert_eq!(code, ExitCode::FAILURE);
        assert!(stdout.is_empty());
        assert!(stderr.contains("Usage: bindelta [OPTIONS] <LEFT> <RIGHT>"));
        assert!(stderr.contains("Arguments:"));
        assert!(stderr.contains("Options:"));
        assert!(stderr.contains("Examples:"));
        assert!(stderr.contains("Keybindings:"));
        assert!(!stderr.contains("error:"));

        let (code, _, custom_err) = run_static(["/opt/tools/my-bindelta"], (120, 24));
        assert_eq!(code, ExitCode::FAILURE);
        assert!(custom_err.contains("Usage: my-bindelta [OPTIONS] <LEFT> <RIGHT>"));
        assert!(custom_err.contains("my-bindelta original.bin modified.bin"));

        let empty: [&str; 0] = [];
        let (code, _, empty_err) = run_static(empty, (120, 24));
        assert_eq!(code, ExitCode::FAILURE);
        assert!(empty_err.contains("Usage: bindelta [OPTIONS] <LEFT> <RIGHT>"));
    }

    #[test]
    fn invalid_arguments_report_diagnostics_on_stderr_without_error_prefix() {
        let (code, stdout, stderr) = run_static(["./bindelta", "only_one.bin"], (120, 24));
        assert_eq!(code, ExitCode::FAILURE);
        assert!(stdout.is_empty());
        assert!(stderr.contains("bindelta: missing second file path: <RIGHT>"));
        assert!(stderr.contains("Usage: bindelta [OPTIONS] <LEFT> <RIGHT>"));
        assert!(stderr.contains("Try 'bindelta --help' for more information."));
        assert!(!stderr.starts_with("error:"));

        let (code, _, sep_err) = run_static(["bindelta", "--"], (120, 24));
        assert_eq!(code, ExitCode::FAILURE);
        assert!(sep_err.contains("expected two file paths: <LEFT> and <RIGHT>"));

        let (code, _, extra_err) = run_static(["bindelta", "a.bin", "b.bin", "c.bin"], (120, 24));
        assert_eq!(code, ExitCode::FAILURE);
        assert!(extra_err.contains("c.bin"));
        assert!(extra_err.contains("Usage: bindelta [OPTIONS] <LEFT> <RIGHT>"));

        for bad in ["--unknown", "-x"] {
            let (code, _, flag_err) = run_static(["bindelta", bad], (120, 24));
            assert_eq!(code, ExitCode::FAILURE);
            assert!(flag_err.contains(&format!("bindelta: unknown option: {bad}")));
        }
    }

    #[test]
    fn double_dash_treats_leading_dash_arguments_as_file_paths() {
        let missing_left = format!("-bindelta_missing_left_{}.bin", std::process::id());
        let missing_right = format!("--bindelta_missing_right_{}.bin", std::process::id());

        let (code, stdout, stderr) =
            run_static(["bindelta", "--", &missing_left, &missing_right], (120, 24));
        assert_eq!(code, ExitCode::FAILURE);
        assert!(stdout.is_empty());
        assert!(stderr.starts_with("error: failed to read '"));
        assert!(stderr.contains(&missing_left));
        assert!(!stderr.contains("unknown option"));
    }

    #[test]
    fn missing_files_report_prefixed_error_without_opening_terminal() {
        let existing = TempFile::new("exists", b"hello");
        let missing = std::env::temp_dir().join(format!(
            "bindelta_definitely_missing_{}.bin",
            std::process::id()
        ));

        let mut opened_terminal = false;
        let mut runner = |_viewer: &mut Viewer| -> io::Result<()> {
            opened_terminal = true;
            Ok(())
        };

        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        let code = run_with(
            [
                OsString::from("bindelta"),
                missing.as_os_str().to_os_string(),
                existing.path.as_os_str().to_os_string(),
            ],
            OutputMode::Interactive(&mut runner),
            &mut stdout,
            &mut stderr,
        );
        assert_eq!(code, ExitCode::FAILURE);
        assert!(!opened_terminal);
        assert!(stdout.is_empty());
        let left_err = String::from_utf8(stderr).unwrap();
        assert!(left_err.starts_with("error: failed to read"));
        assert!(left_err.contains(&missing.display().to_string()));

        let (code, stdout, right_err) = run_static(
            [
                OsString::from("bindelta"),
                existing.path.as_os_str().to_os_string(),
                missing.as_os_str().to_os_string(),
            ],
            (120, 32),
        );
        assert_eq!(code, ExitCode::FAILURE);
        assert!(stdout.is_empty());
        assert!(right_err.starts_with("error: failed to read"));
        assert!(right_err.contains(&missing.display().to_string()));
    }

    #[test]
    fn static_mode_loads_files_and_writes_full_frame_to_stdout() {
        let left = TempFile::new("left", b"\x00\x01\x02\x03hello");
        let right = TempFile::new("right", b"\x00\x01\xFF\x03world");

        let (code, stdout, stderr) = run_static(
            [
                OsString::from("bindelta"),
                left.path.as_os_str().to_os_string(),
                right.path.as_os_str().to_os_string(),
            ],
            (120, 24),
        );

        assert_eq!(code, ExitCode::SUCCESS);
        assert!(stderr.is_empty());
        assert!(stdout.ends_with('\n'));
        assert_eq!(stdout.lines().count(), 24);
        assert!(stdout.contains("SIMILARITY"));
        assert!(stdout.contains("CURSOR INSPECTOR"));
        assert!(stdout.contains("@0x0002"));
    }

    #[test]
    fn align_flag_enables_sequence_alignment_in_static_mode() {
        let mut orig = Vec::new();
        for i in 0..128u8 {
            orig.push(i.wrapping_mul(17).wrapping_add(3));
        }
        let mut shifted = Vec::new();
        shifted.extend_from_slice(&orig[..8]);
        shifted.extend_from_slice(b"ABCD");
        shifted.extend_from_slice(&orig[8..]);

        let left = TempFile::new("align_left", &orig);
        let right = TempFile::new("align_right", &shifted);

        for flag in ["-a", "--align"] {
            let (code, stdout, stderr) = run_static(
                [
                    OsString::from("bindelta"),
                    OsString::from(flag),
                    left.path.as_os_str().to_os_string(),
                    right.path.as_os_str().to_os_string(),
                ],
                (140, 28),
            );
            assert_eq!(code, ExitCode::SUCCESS);
            assert!(stderr.is_empty());
            let plain = viewer::test_ansi::strip_ansi(&stdout);
            assert!(
                plain.contains("[ALIGN]"),
                "missing [ALIGN] badge for {flag}"
            );
            assert!(plain.contains("ADD:1"), "expected ADD:1 for {flag}");
            assert!(plain.contains("MOD:0"), "expected MOD:0 for {flag}");
            assert!(
                plain.contains("INS+ADD"),
                "expected INS+ADD inspector for {flag}"
            );
        }
    }

    #[test]
    fn interactive_mode_runs_session_and_reports_terminal_and_output_errors() {
        let left = TempFile::new("tty_left", b"AAAA");
        let right = TempFile::new("tty_right", b"AABA");

        let mut term = OneShotTerminal {
            size: (100, 24),
            writes: Vec::new(),
            sent_quit: false,
        };
        let mut session = |viewer: &mut Viewer| term::run_session_with(&mut term, viewer);
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();

        let code = run_with(
            [
                OsString::from("bindelta"),
                left.path.as_os_str().to_os_string(),
                right.path.as_os_str().to_os_string(),
            ],
            OutputMode::Interactive(&mut session),
            &mut stdout,
            &mut stderr,
        );

        assert_eq!(code, ExitCode::SUCCESS);
        assert!(stdout.is_empty());
        assert!(stderr.is_empty());
        assert!(term.writes.iter().any(|w| w.contains("@0x0002")));

        // Terminal open/session error surfaces on stderr with "error: terminal error:" prefix.
        let mut failing_session =
            |_viewer: &mut Viewer| Err(io::Error::other("raw mode unavailable"));
        let mut err_out = Vec::new();
        let code = run_with(
            [
                OsString::from("bindelta"),
                left.path.as_os_str().to_os_string(),
                right.path.as_os_str().to_os_string(),
            ],
            OutputMode::Interactive(&mut failing_session),
            &mut stdout,
            &mut err_out,
        );
        assert_eq!(code, ExitCode::FAILURE);
        let err_text = String::from_utf8(err_out).unwrap();
        assert!(err_text.starts_with("error: terminal error: raw mode unavailable"));

        // Static stdout write error surfaces on stderr with "error: output error:" prefix.
        let mut query_size = || (100, 24);
        let mut write_err_buf = Vec::new();
        let code = run_with(
            [
                OsString::from("bindelta"),
                left.path.as_os_str().to_os_string(),
                right.path.as_os_str().to_os_string(),
            ],
            OutputMode::Static(&mut query_size),
            &mut FailingWriter,
            &mut write_err_buf,
        );
        assert_eq!(code, ExitCode::FAILURE);
        assert!(
            String::from_utf8(write_err_buf)
                .unwrap()
                .starts_with("error: output error:")
        );
    }

    #[test]
    fn cli_usage_and_viewer_help_modal_stay_in_sync_on_all_keybindings() {
        let usage = cli::format_usage("bindelta");
        assert!(!usage.ends_with('\n'));

        let report = DiffReport::compute(
            FileData::from_bytes("a.bin", vec![0x41; 64]),
            FileData::from_bytes("b.bin", vec![0x42; 64]),
        );
        let mut viewer = Viewer::new(report, 120, 32);
        assert_eq!(
            viewer.handle_key(Key::Char('?')),
            viewer::InputOutcome::Redraw
        );

        let mut modal_frames = Vec::new();
        for &(w, h) in &[(79, 24), (80, 24), (120, 32), (170, 36)] {
            viewer.resize(w, h);
            let plain = viewer::test_ansi::strip_ansi(&viewer.render_frame());
            modal_frames.push((w, h, plain));
        }

        // Narrower widths (74..=78) cleanly fall back to single-column Navigation + Color Legend
        // without clipping right-column entries or inserting an extra blank row.
        for &(w, h) in &[(60, 24), (74, 24), (78, 24)] {
            viewer.resize(w, h);
            let plain = viewer::test_ansi::strip_ansi(&viewer.render_frame());
            assert!(
                plain.contains("NAVIGATION"),
                "missing NAVIGATION at {w}x{h}"
            );
            assert!(
                !plain.contains("SEARCH, VIEW & ACTIONS"),
                "unexpected clipped two-column layout at {w}x{h}"
            );
            assert!(
                plain.contains("COLOR LEGEND"),
                "missing COLOR LEGEND at {w}x{h}"
            );
            for entry in viewer::KEYBINDINGS
                .iter()
                .filter(|k| k.section == viewer::KeybindingSection::Navigation)
            {
                assert!(
                    plain.contains(entry.modal_keys) && plain.contains(entry.modal_desc),
                    "single-column modal at {w}x{h} missing nav entry: {} -> {}",
                    entry.modal_keys,
                    entry.modal_desc
                );
            }
        }

        // Every documented keybinding in the shared table must appear unclipped in both
        // CLI usage and the interactive Viewer help modal across standard and wide viewports.
        for entry in viewer::KEYBINDINGS {
            assert!(
                usage.contains(entry.cli_keys) && usage.contains(entry.cli_desc),
                "CLI usage missing keybinding: {} -> {}",
                entry.cli_keys,
                entry.cli_desc
            );
            for (w, h, modal) in &modal_frames {
                assert!(
                    modal.contains(entry.modal_keys) && modal.contains(entry.modal_desc),
                    "Help modal at {w}x{h} missing/clipped keybinding: {} -> {}",
                    entry.modal_keys,
                    entry.modal_desc
                );
            }
        }

        // Explicit parity check for previously-drifted shortcuts across both surfaces.
        for required in [
            "Tab",
            "Shift+Tab",
            "Home",
            "End",
            "diff map",
            "] / [",
            "Ctrl+C",
            "Clear search",
            "Ctrl+F",
            "Ctrl+G",
            "Ctrl+U/D",
        ] {
            assert!(usage.contains(required), "CLI usage missing {required:?}");
            for (w, h, modal) in &modal_frames {
                assert!(
                    modal.contains(required),
                    "Help modal at {w}x{h} missing {required:?}"
                );
            }
        }
    }
}
