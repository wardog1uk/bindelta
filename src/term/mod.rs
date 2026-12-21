#[cfg(not(windows))]
mod unix;
#[cfg(windows)]
mod windows;

#[cfg(not(windows))]
use unix as platform;
#[cfg(windows)]
use windows as platform;

use std::env;
use std::fmt::Write as _;
use std::io;

use crate::app::{Action, AppState};
use crate::ui::render_lines;

const ANSI_ENTER: &[u8] = b"\x1b[?1049h\x1b[?25l";
const ANSI_EXIT: &[u8] = b"\x1b[?2026l\x1b[?25h\x1b[?1049l\x1b[0m";

/// Platform-normalized keystroke emitted by a **Terminal** adapter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Char(char),
    Ctrl(char),
    Escape,
    Tab,
    BackTab,
    Left,
    Right,
    Up,
    Down,
    PageUp,
    PageDown,
    Home,
    End,
}

/// Normalized input or viewport event delivered across the **Terminal** seam.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TerminalEvent {
    Key(Key),
    Resize(usize, usize),
    Eof,
}

/// Seam between **Terminal Session** and a host or fake **Terminal** adapter.
pub trait Terminal {
    /// Current viewport dimensions `(columns, rows)`.
    fn size(&self) -> (usize, usize);

    /// Write a complete ANSI payload and flush it to the **Terminal**.
    fn write_output(&mut self, bytes: &[u8]) -> io::Result<()>;

    /// Clear `events` and block until at least one [`TerminalEvent`] is available,
    /// appending the decoded batch into `events`.
    fn read_events(&mut self, events: &mut Vec<TerminalEvent>) -> io::Result<()>;
}

/// Query host terminal `(columns, rows)` via native OS calls, `COLUMNS`/`LINES`,
/// or `(120, 32)` fallback.
pub fn query_terminal_size() -> (usize, usize) {
    if let Some(size) = platform::query_os_size() {
        return size;
    }

    if let (Ok(c), Ok(r)) = (env::var("COLUMNS"), env::var("LINES"))
        && let (Ok(cols), Ok(rows)) = (c.parse::<usize>(), r.parse::<usize>())
        && rows > 0
        && cols > 0
    {
        return (cols, rows);
    }

    (120, 32)
}

/// Open the host OS **Terminal** and run a **Terminal Session** until exit.
pub fn run_session(state: &mut AppState) -> io::Result<()> {
    let mut terminal = platform::OsTerminal::open()?;
    run_session_with(&mut terminal, state)
}

/// Run a **Terminal Session** over any **Terminal** adapter until quit or EOF.
pub fn run_session_with<T: Terminal>(terminal: &mut T, state: &mut AppState) -> io::Result<()> {
    let guard = ScreenGuard::enter(terminal)?;
    let mut screen = ScreenBuffer::default();
    let mut events = Vec::with_capacity(16);

    let mut size = guard.terminal.size();
    let mut dirty = true;

    loop {
        if dirty {
            let (width, height) = size;
            let next_lines = render_lines(state, width, height);
            let patch = screen.diff_frame(width, height, next_lines);
            if !patch.is_empty() {
                guard.terminal.write_output(patch.as_bytes())?;
            }
            dirty = false;
        }

        guard.terminal.read_events(&mut events)?;
        if events.is_empty() {
            break;
        }

        let mut should_exit = false;
        for &event in &events {
            match event {
                TerminalEvent::Eof => {
                    should_exit = true;
                    break;
                }
                TerminalEvent::Resize(w, h) => {
                    if w > 0 && h > 0 && (w, h) != size {
                        size = (w, h);
                        dirty = true;
                    }
                }
                TerminalEvent::Key(key) => {
                    if let Some(action) = map_key(key) {
                        if !state.apply(action, size.0, size.1) {
                            should_exit = true;
                            break;
                        }
                        dirty = true;
                    }
                }
            }
        }

        if should_exit {
            break;
        }
    }

    guard.exit()
}

/// RAII guard for alternate-screen and cursor-visibility ANSI sequences.
///
/// Holding `&'a mut T` statically guarantees `ANSI_EXIT` flushes before an owning
/// OS **Terminal** adapter drops and restores raw console modes.
struct ScreenGuard<'a, T: Terminal> {
    terminal: &'a mut T,
    active: bool,
}

impl<'a, T: Terminal> ScreenGuard<'a, T> {
    fn enter(terminal: &'a mut T) -> io::Result<Self> {
        let guard = Self {
            terminal,
            active: true,
        };
        guard.terminal.write_output(ANSI_ENTER)?;
        Ok(guard)
    }

    fn exit(mut self) -> io::Result<()> {
        self.active = false;
        self.terminal.write_output(ANSI_EXIT)
    }
}

impl<T: Terminal> Drop for ScreenGuard<'_, T> {
    fn drop(&mut self) {
        if self.active {
            self.active = false;
            let _ = self.terminal.write_output(ANSI_EXIT);
        }
    }
}

/// Single cross-platform keymap translating normalized [`Key`]s into [`Action`]s.
fn map_key(key: Key) -> Option<Action> {
    match key {
        Key::Char('q' | 'Q') | Key::Ctrl('c' | 'C') | Key::Escape => Some(Action::Quit),
        Key::Left | Key::Char('h' | 'H') => Some(Action::MoveBytes(-1)),
        Key::Right | Key::Char('l' | 'L') => Some(Action::MoveBytes(1)),
        Key::Up | Key::Char('k' | 'K') => Some(Action::MoveRows(-1)),
        Key::Down | Key::Char('j' | 'J') => Some(Action::MoveRows(1)),
        Key::PageUp | Key::Ctrl('u' | 'U') => Some(Action::PageUp),
        Key::PageDown | Key::Ctrl('d' | 'D') => Some(Action::PageDown),
        Key::Home | Key::Char('g') => Some(Action::JumpStart),
        Key::End | Key::Char('G') => Some(Action::JumpEnd),
        Key::Tab | Key::Char('n' | 'N') => Some(Action::NextHunk),
        Key::BackTab | Key::Char('p' | 'P') => Some(Action::PrevHunk),
        _ => None,
    }
}

/// Double-buffered terminal frame differ that emits ANSI updates only for changed rows.
#[derive(Debug, Default)]
struct ScreenBuffer {
    width: usize,
    height: usize,
    lines: Vec<String>,
}

impl ScreenBuffer {
    fn diff_frame(&mut self, width: usize, height: usize, next_lines: Vec<String>) -> String {
        if self.lines.is_empty()
            || self.width != width
            || self.height != height
            || self.lines.len() != next_lines.len()
        {
            let mut out = String::from("\x1b[?2026h\x1b[H\x1b[2J");
            for (idx, line) in next_lines.iter().enumerate() {
                let _ = write!(out, "\x1b[{};1H{line}", idx + 1);
            }
            out.push_str("\x1b[?2026l");
            self.width = width;
            self.height = height;
            self.lines = next_lines;
            return out;
        }

        let mut body = String::new();
        for (idx, (prev, next)) in self.lines.iter().zip(&next_lines).enumerate() {
            if prev != next {
                let _ = write!(body, "\x1b[{};1H{next}", idx + 1);
            }
        }
        if body.is_empty() {
            return String::new();
        }

        self.lines = next_lines;
        format!("\x1b[?2026h{body}\x1b[?2026l")
    }
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;
    use std::sync::{Arc, Mutex};

    use super::*;
    use crate::diff::{DiffReport, FileData};

    struct FakeTerminal {
        size: (usize, usize),
        batches: VecDeque<io::Result<Vec<TerminalEvent>>>,
        writes: Vec<String>,
        fail_write_at: Option<usize>,
        lifecycle_log: Option<Arc<Mutex<Vec<&'static str>>>>,
    }

    impl FakeTerminal {
        fn new(
            size: (usize, usize),
            batches: impl IntoIterator<Item = Vec<TerminalEvent>>,
        ) -> Self {
            Self {
                size,
                batches: batches.into_iter().map(Ok).collect(),
                writes: Vec::new(),
                fail_write_at: None,
                lifecycle_log: None,
            }
        }

        fn with_results(
            size: (usize, usize),
            batches: impl IntoIterator<Item = io::Result<Vec<TerminalEvent>>>,
        ) -> Self {
            Self {
                size,
                batches: batches.into_iter().collect(),
                writes: Vec::new(),
                fail_write_at: None,
                lifecycle_log: None,
            }
        }

        fn fail_write_on(mut self, write_index: usize) -> Self {
            self.fail_write_at = Some(write_index);
            self
        }

        fn with_lifecycle_log(mut self, log: Arc<Mutex<Vec<&'static str>>>) -> Self {
            self.lifecycle_log = Some(log);
            self
        }
    }

    impl Drop for FakeTerminal {
        fn drop(&mut self) {
            if let Some(ref log) = self.lifecycle_log {
                log.lock().unwrap().push("os_restore");
            }
        }
    }

    impl Terminal for FakeTerminal {
        fn size(&self) -> (usize, usize) {
            self.size
        }

        fn write_output(&mut self, bytes: &[u8]) -> io::Result<()> {
            let idx = self.writes.len();
            let text = String::from_utf8(bytes.to_vec()).expect("valid UTF-8 ANSI output");
            if let Some(ref log) = self.lifecycle_log {
                let tag = if bytes == ANSI_ENTER {
                    "ansi_enter"
                } else if bytes == ANSI_EXIT {
                    "ansi_exit"
                } else {
                    "frame"
                };
                log.lock().unwrap().push(tag);
            }
            self.writes.push(text);
            if self.fail_write_at == Some(idx) {
                return Err(io::Error::new(io::ErrorKind::BrokenPipe, "write failed"));
            }
            Ok(())
        }

        fn read_events(&mut self, events: &mut Vec<TerminalEvent>) -> io::Result<()> {
            events.clear();
            match self.batches.pop_front() {
                Some(Ok(batch)) => {
                    events.extend(batch);
                    Ok(())
                }
                Some(Err(err)) => Err(err),
                None => {
                    events.push(TerminalEvent::Eof);
                    Ok(())
                }
            }
        }
    }

    fn sample_state() -> AppState {
        let left = vec![0x41; 512];
        let mut right = left.clone();
        right[4] = 0x42;
        right[64] = 0x43;
        right[256] = 0x44;
        let report = DiffReport::compute(
            FileData::from_bytes("a.bin", left),
            FileData::from_bytes("b.bin", right),
        );
        AppState::new(report)
    }

    #[test]
    fn session_enters_draws_initial_frame_and_exits_cleanly_on_quit() {
        let mut state = sample_state();
        let mut fake = FakeTerminal::new((120, 32), [vec![TerminalEvent::Key(Key::Char('q'))]]);

        run_session_with(&mut fake, &mut state).unwrap();

        assert_eq!(fake.writes.len(), 3);
        assert_eq!(fake.writes[0].as_bytes(), ANSI_ENTER);
        assert!(fake.writes[1].starts_with("\x1b[?2026h\x1b[H\x1b[2J"));
        assert!(fake.writes[1].contains("\x1b[1;1H"));
        assert!(fake.writes[1].contains("\x1b[32;1H"));
        assert!(fake.writes[1].ends_with("\x1b[?2026l"));
        assert_eq!(fake.writes[2].as_bytes(), ANSI_EXIT);
    }

    #[test]
    fn session_handles_navigation_keybindings_and_emits_partial_row_redraws() {
        let mut state = sample_state();
        let (w, h) = (120, 32);
        let mut fake = FakeTerminal::new(
            (w, h),
            [
                vec![TerminalEvent::Key(Key::Right)],     // 4 -> 5
                vec![TerminalEvent::Key(Key::Char('l'))], // 5 -> 6
                vec![TerminalEvent::Key(Key::Left)],      // 6 -> 5
                vec![TerminalEvent::Key(Key::Char('h'))], // 5 -> 4
                vec![TerminalEvent::Key(Key::Down)],      // +1 row
                vec![TerminalEvent::Key(Key::Up)],        // -1 row (back to 4)
                vec![TerminalEvent::Key(Key::Tab)],       // hunk #2 @ 64
                vec![TerminalEvent::Key(Key::Char('n'))], // hunk #3 @ 256
                vec![TerminalEvent::Key(Key::BackTab)],   // hunk #2 @ 64
                vec![TerminalEvent::Key(Key::Char('p'))], // hunk #1 @ 4
                vec![TerminalEvent::Key(Key::Ctrl('d'))], // page down
                vec![TerminalEvent::Key(Key::Ctrl('u'))], // page up (clamped to 0)
                vec![TerminalEvent::Key(Key::End)],       // 511
                vec![TerminalEvent::Key(Key::Char('g'))], // 0
                vec![TerminalEvent::Key(Key::Char('G'))], // 511
                vec![TerminalEvent::Key(Key::Home)],      // 0
                vec![TerminalEvent::Key(Key::Ctrl('c'))], // quit
            ],
        );

        run_session_with(&mut fake, &mut state).unwrap();

        assert_eq!(state.cursor, 0);
        // First single-byte step (write index 2) must be a partial redraw without clearing.
        let step_patch = &fake.writes[2];
        assert!(step_patch.starts_with("\x1b[?2026h"));
        assert!(step_patch.ends_with("\x1b[?2026l"));
        assert!(!step_patch.contains("\x1b[2J"));
        let row_updates = step_patch.matches(";1H").count();
        assert!(
            row_updates < h / 2,
            "expected partial redraw, got {row_updates} of {h} rows"
        );
        assert_eq!(fake.writes.last().unwrap().as_bytes(), ANSI_EXIT);
    }

    #[test]
    fn session_coalesces_batches_skips_unmapped_keys_and_short_circuits_on_quit() {
        let mut state = sample_state(); // starts at 4
        let mut fake = FakeTerminal::new(
            (120, 32),
            [
                // Unmapped key produces no redraw.
                vec![TerminalEvent::Key(Key::Char('?'))],
                // Three moves in one batch advance cursor by 3 with one diff write.
                vec![
                    TerminalEvent::Key(Key::Right),
                    TerminalEvent::Key(Key::Char('l')),
                    TerminalEvent::Key(Key::Char('L')),
                ],
                // Quit mid-batch skips trailing navigation and emits no extra frame.
                vec![
                    TerminalEvent::Key(Key::Right),
                    TerminalEvent::Key(Key::Escape),
                    TerminalEvent::Key(Key::Char('G')),
                ],
            ],
        );

        run_session_with(&mut fake, &mut state).unwrap();

        assert_eq!(state.cursor, 8);
        // Expected writes: ANSI_ENTER, initial frame, one coalesced diff, ANSI_EXIT.
        assert_eq!(fake.writes.len(), 4);
        assert!(!fake.writes[2].contains("\x1b[2J"));
        assert_eq!(fake.writes[3].as_bytes(), ANSI_EXIT);
    }

    #[test]
    fn session_redraws_full_frame_on_resize_and_ignores_unchanged_dimensions() {
        let mut state = sample_state();
        let mut fake = FakeTerminal::new(
            (120, 32),
            [
                vec![TerminalEvent::Resize(120, 32)], // identical size -> no redraw
                vec![TerminalEvent::Resize(0, 0)],    // invalid zero size -> ignored
                vec![TerminalEvent::Resize(80, 24)],  // real resize -> full clear + redraw
                vec![TerminalEvent::Eof],             // clean EOF exit
            ],
        );

        run_session_with(&mut fake, &mut state).unwrap();

        // Writes: ANSI_ENTER, initial 120x32 frame, resized 80x24 full frame, ANSI_EXIT.
        assert_eq!(fake.writes.len(), 4);
        assert!(fake.writes[2].contains("\x1b[2J"));
        assert!(fake.writes[2].contains("\x1b[24;1H"));
        assert!(!fake.writes[2].contains("\x1b[25;1H"));
        assert_eq!(fake.writes[3].as_bytes(), ANSI_EXIT);
    }

    #[test]
    fn session_skips_write_when_action_leaves_frame_unchanged() {
        let mut state = sample_state();
        let mut fake = FakeTerminal::new(
            (120, 32),
            [
                vec![TerminalEvent::Key(Key::Home)], // 4 -> 0 (redraws)
                vec![TerminalEvent::Key(Key::Left)], // clamped at 0 -> identical lines, 0 writes
                vec![TerminalEvent::Key(Key::Char('q'))],
            ],
        );

        run_session_with(&mut fake, &mut state).unwrap();

        // Writes: ANSI_ENTER, initial frame, Home frame, ANSI_EXIT (Left emitted nothing).
        assert_eq!(fake.writes.len(), 4);
    }

    #[test]
    fn session_flushes_ansi_exit_before_os_restore_on_normal_and_error_paths() {
        // Normal exit ordering
        let log = Arc::new(Mutex::new(Vec::new()));
        {
            let mut state = sample_state();
            let mut fake = FakeTerminal::new((120, 32), [vec![TerminalEvent::Key(Key::Char('q'))]])
                .with_lifecycle_log(Arc::clone(&log));
            run_session_with(&mut fake, &mut state).unwrap();
        }
        assert_eq!(
            *log.lock().unwrap(),
            vec!["ansi_enter", "frame", "ansi_exit", "os_restore"]
        );

        // Read error ordering: original error propagates, ANSI exit still runs before OS restore.
        let err_log = Arc::new(Mutex::new(Vec::new()));
        let err = {
            let mut state = sample_state();
            let mut fake = FakeTerminal::with_results(
                (120, 32),
                [Err(io::Error::new(
                    io::ErrorKind::BrokenPipe,
                    "disconnected",
                ))],
            )
            .with_lifecycle_log(Arc::clone(&err_log));
            run_session_with(&mut fake, &mut state).unwrap_err()
        };
        assert_eq!(err.kind(), io::ErrorKind::BrokenPipe);
        assert_eq!(
            *err_log.lock().unwrap(),
            vec!["ansi_enter", "frame", "ansi_exit", "os_restore"]
        );
    }

    #[test]
    fn session_propagates_exit_write_error_and_tears_down_on_mid_write_error() {
        // Failure during explicit ANSI_EXIT (write index 2) must propagate to caller.
        let mut state = sample_state();
        let mut fake = FakeTerminal::new((120, 32), [vec![TerminalEvent::Key(Key::Char('q'))]])
            .fail_write_on(2);
        let exit_err = run_session_with(&mut fake, &mut state).unwrap_err();
        assert_eq!(exit_err.kind(), io::ErrorKind::BrokenPipe);

        // Failure during initial frame draw (write index 1) must still emit ANSI_EXIT on drop.
        let mut state = sample_state();
        let mut fake = FakeTerminal::new((120, 32), [vec![TerminalEvent::Key(Key::Char('q'))]])
            .fail_write_on(1);
        let mid_err = run_session_with(&mut fake, &mut state).unwrap_err();
        assert_eq!(mid_err.kind(), io::ErrorKind::BrokenPipe);
        assert_eq!(fake.writes.last().unwrap().as_bytes(), ANSI_EXIT);
    }
}
