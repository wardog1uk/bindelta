mod cli;
mod diff;
mod term;
mod viewer;

use std::io::{self, IsTerminal, Write};
use std::path::Path;

pub use cli::{CliError, Command, format_usage, parse_args};

use crate::diff::{DiffReport, FileData};
use crate::viewer::Viewer;

/// Load both binary files and launch the interactive viewer (or print a static frame if non-TTY).
pub fn run_diff(left: &Path, right: &Path) -> Result<(), String> {
    let size = term::query_terminal_size();

    if io::stdin().is_terminal() && io::stdout().is_terminal() {
        let mut viewer = load_viewer(left, right, size)?;
        term::run_session(&mut viewer).map_err(|e| format!("terminal error: {e}"))
    } else {
        let mut stdout = io::stdout().lock();
        run_diff_static(left, right, size, &mut stdout)
    }
}

fn load_viewer(
    left: &Path,
    right: &Path,
    (width, height): (usize, usize),
) -> Result<Viewer, String> {
    let left_data = FileData::from_path(left)
        .map_err(|e| format!("failed to read '{}': {e}", left.display()))?;
    let right_data = FileData::from_path(right)
        .map_err(|e| format!("failed to read '{}': {e}", right.display()))?;

    let report = DiffReport::compute(left_data, right_data);
    Ok(Viewer::new(report, width, height))
}

fn run_diff_static(
    left: &Path,
    right: &Path,
    size: (usize, usize),
    out: &mut impl Write,
) -> Result<(), String> {
    let viewer = load_viewer(left, right, size)?;
    writeln!(out, "{}", viewer.render_frame()).map_err(|e| format!("output error: {e}"))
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

    #[test]
    fn run_diff_reports_missing_left_and_right_files() {
        let existing = TempFile::new("exists", b"hello");
        let missing = std::env::temp_dir().join(format!(
            "bindelta_definitely_missing_{}.bin",
            std::process::id()
        ));

        let mut out = Vec::new();
        let left_err = run_diff_static(&missing, &existing.path, (120, 32), &mut out).unwrap_err();
        assert!(left_err.contains("failed to read"));
        assert!(left_err.contains(&missing.display().to_string()));

        let right_err = run_diff_static(&existing.path, &missing, (120, 32), &mut out).unwrap_err();
        assert!(right_err.contains("failed to read"));
        assert!(right_err.contains(&missing.display().to_string()));
        assert!(out.is_empty());
    }

    #[test]
    fn run_diff_static_loads_files_and_writes_full_frame() {
        let left = TempFile::new("left", b"\x00\x01\x02\x03hello");
        let right = TempFile::new("right", b"\x00\x01\xFF\x03world");

        let mut out = Vec::new();
        run_diff_static(&left.path, &right.path, (120, 24), &mut out).unwrap();

        let rendered = String::from_utf8(out).expect("UTF-8 static frame");
        assert!(rendered.ends_with('\n'));
        assert_eq!(rendered.lines().count(), 24);
        assert!(rendered.contains("SIMILARITY"));
        assert!(rendered.contains("CURSOR INSPECTOR"));
        assert!(rendered.contains("@0x0002"));
    }

    #[test]
    fn run_diff_loads_files_and_drives_interactive_session() {
        let left = TempFile::new("tty_left", b"AAAA");
        let right = TempFile::new("tty_right", b"AABA");

        let mut term = OneShotTerminal {
            size: (100, 24),
            writes: Vec::new(),
            sent_quit: false,
        };
        let mut viewer = load_viewer(&left.path, &right.path, term.size()).unwrap();
        term::run_session_with(&mut term, &mut viewer).unwrap();

        assert_eq!(term.writes.len(), 3);
        assert_eq!(term.writes[0], "\x1b[?1049h\x1b[?25l");
        assert!(term.writes[1].contains("@0x0002"));
        assert_eq!(term.writes[2], "\x1b[?2026l\x1b[?25h\x1b[?1049l\x1b[0m");
    }
}
