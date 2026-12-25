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
use std::io::{self, Write as _};

use crate::viewer::{Navigation, SearchAction, Viewer};

#[cfg(not(windows))]
const ANSI_ENTER: &[u8] = b"\x1b[?1049h\x1b[?25l\x1b[?1000h\x1b[?1006h";
#[cfg(windows)]
const ANSI_ENTER: &[u8] = b"\x1b[?1049h\x1b[?25l";

#[cfg(not(windows))]
const ANSI_EXIT: &[u8] = b"\x1b[?2026l\x1b[?1006l\x1b[?1000l\x1b[?25h\x1b[?1049l\x1b[0m";
#[cfg(windows)]
const ANSI_EXIT: &[u8] = b"\x1b[?2026l\x1b[?25h\x1b[?1049l\x1b[0m";

const MOUSE_SCROLL_ROWS: isize = 3;

/// Platform-normalized keystroke emitted by a **Terminal** adapter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Char(char),
    Ctrl(char),
    Enter,
    Backspace,
    Delete,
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

/// Platform-normalized mouse action emitted by a **Terminal** adapter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MouseEvent {
    /// Primary (left) button press at 0-based viewport cell `(col, row)`.
    LeftDown { col: usize, row: usize },
    /// Vertical scroll wheel up at 0-based viewport cell `(col, row)`.
    ScrollUp { col: usize, row: usize },
    /// Vertical scroll wheel down at 0-based viewport cell `(col, row)`.
    ScrollDown { col: usize, row: usize },
}

/// Normalized input or viewport event delivered across the **Terminal** seam.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TerminalEvent {
    Key(Key),
    Mouse(MouseEvent),
    Resize(usize, usize),
    Eof,
}

/// Low-level event reported by a platform input adapter before resize deduplication.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OsEvent {
    Key(Key),
    Mouse(MouseEvent),
    CheckResize,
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

/// Shared host **Terminal** adapter owning stdout flushing, size fallback, and
/// resize-change deduplication over a downward-only platform input primitive.
struct HostTerminal {
    input: platform::OsInput,
    stdout: io::Stdout,
    last_size: (usize, usize),
    raw: Vec<OsEvent>,
}

impl HostTerminal {
    fn open() -> io::Result<Self> {
        let input = platform::OsInput::open()?;
        Ok(Self {
            input,
            stdout: io::stdout(),
            last_size: query_terminal_size(),
            raw: Vec::with_capacity(16),
        })
    }
}

impl Terminal for HostTerminal {
    fn size(&self) -> (usize, usize) {
        query_terminal_size()
    }

    fn write_output(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.stdout.write_all(bytes)?;
        self.stdout.flush()
    }

    fn read_events(&mut self, events: &mut Vec<TerminalEvent>) -> io::Result<()> {
        events.clear();
        loop {
            self.input.poll_events(&mut self.raw)?;
            translate_os_events(&self.raw, &mut self.last_size, query_terminal_size, events);
            if !events.is_empty() {
                return Ok(());
            }
        }
    }
}

fn translate_os_events(
    raw: &[OsEvent],
    last_size: &mut (usize, usize),
    mut query_size: impl FnMut() -> (usize, usize),
    out: &mut Vec<TerminalEvent>,
) {
    for &event in raw {
        match event {
            OsEvent::Key(key) => out.push(TerminalEvent::Key(key)),
            OsEvent::Mouse(mouse) => out.push(TerminalEvent::Mouse(mouse)),
            OsEvent::Eof => out.push(TerminalEvent::Eof),
            OsEvent::CheckResize => {
                let next = query_size();
                if next != *last_size {
                    *last_size = next;
                    out.push(TerminalEvent::Resize(next.0, next.1));
                }
            }
        }
    }
}

/// Open the host OS **Terminal** and run a **Terminal Session** over `viewer` until exit.
pub fn run_session(viewer: &mut Viewer) -> io::Result<()> {
    let mut terminal = HostTerminal::open()?;
    run_session_with(&mut terminal, viewer)
}

/// Run a **Terminal Session** over any **Terminal** adapter and [`Viewer`] until quit or EOF.
pub fn run_session_with<T: Terminal>(terminal: &mut T, viewer: &mut Viewer) -> io::Result<()> {
    let mut guard = ScreenGuard::enter(terminal)?;
    let mut events = Vec::with_capacity(16);

    let (init_w, init_h) = guard.terminal.size();
    viewer.resize(init_w, init_h);
    let mut dirty = true;

    loop {
        if dirty {
            guard.present(viewer.size(), viewer.render_frame())?;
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
                    dirty |= viewer.resize(w, h);
                }
                TerminalEvent::Key(key) => {
                    if viewer.is_searching() {
                        match map_search_key(key) {
                            Some(SearchKeyCommand::Exit) => {
                                should_exit = true;
                                break;
                            }
                            Some(SearchKeyCommand::Action(action)) => {
                                dirty |= viewer.handle_search(action);
                            }
                            None => {}
                        }
                    } else {
                        match map_key(key) {
                            Some(SessionCommand::Exit) => {
                                should_exit = true;
                                break;
                            }
                            Some(SessionCommand::Escape) => {
                                if viewer.has_active_search() {
                                    dirty |= viewer.clear_search();
                                } else {
                                    should_exit = true;
                                    break;
                                }
                            }
                            Some(SessionCommand::OpenSearch) => {
                                dirty |= viewer.open_search();
                            }
                            Some(SessionCommand::SwapSides) => {
                                dirty |= viewer.swap_sides();
                            }
                            Some(SessionCommand::Navigate(nav)) => {
                                dirty |= viewer.navigate(nav);
                            }
                            None => {}
                        }
                    }
                }
                TerminalEvent::Mouse(mouse) => match mouse {
                    MouseEvent::LeftDown { col, row } => {
                        dirty |= viewer.click(col, row);
                    }
                    MouseEvent::ScrollUp { .. } => {
                        dirty |= viewer.navigate(Navigation::ScrollRows(-MOUSE_SCROLL_ROWS));
                    }
                    MouseEvent::ScrollDown { .. } => {
                        dirty |= viewer.navigate(Navigation::ScrollRows(MOUSE_SCROLL_ROWS));
                    }
                },
            }
        }

        if should_exit {
            break;
        }
    }

    guard.exit()
}

/// RAII guard for alternate-screen, cursor-visibility, and synchronized row-diffing
/// ANSI screen-control sequences.
///
/// Holding `&'a mut T` statically guarantees `ANSI_EXIT` flushes before an owning
/// OS **Terminal** adapter drops and restores raw console modes.
struct ScreenGuard<'a, T: Terminal> {
    terminal: &'a mut T,
    active: bool,
    prev_size: (usize, usize),
    prev_frame: String,
}

impl<'a, T: Terminal> ScreenGuard<'a, T> {
    fn enter(terminal: &'a mut T) -> io::Result<Self> {
        let guard = Self {
            terminal,
            active: true,
            prev_size: (0, 0),
            prev_frame: String::new(),
        };
        guard.terminal.write_output(ANSI_ENTER)?;
        Ok(guard)
    }

    /// Flush a synchronized ANSI patch (full redraw on first frame or resize, or
    /// changed rows only thereafter) when `next_frame` differs from the previous frame.
    fn present(&mut self, size: (usize, usize), next_frame: String) -> io::Result<()> {
        if size.0 == 0 || size.1 == 0 || next_frame.is_empty() {
            self.prev_size = (0, 0);
            self.prev_frame.clear();
            return Ok(());
        }

        if !self.prev_frame.is_empty() && self.prev_size == size && self.prev_frame == next_frame {
            return Ok(());
        }

        let patch = if self.prev_frame.is_empty() || self.prev_size != size {
            build_full_redraw(&next_frame)
        } else {
            build_row_patch(&self.prev_frame, &next_frame)
                .unwrap_or_else(|| build_full_redraw(&next_frame))
        };

        if !patch.is_empty() {
            self.terminal.write_output(patch.as_bytes())?;
        }
        self.prev_size = size;
        self.prev_frame = next_frame;
        Ok(())
    }

    fn exit(mut self) -> io::Result<()> {
        self.active = false;
        self.terminal.write_output(ANSI_EXIT)
    }
}

fn build_full_redraw(frame: &str) -> String {
    let mut out = String::with_capacity(frame.len() + 64);
    out.push_str("\x1b[?2026h\x1b[H\x1b[2J");
    for (idx, line) in frame.split('\n').enumerate() {
        let _ = write!(out, "\x1b[{};1H{line}", idx + 1);
    }
    out.push_str("\x1b[?2026l");
    out
}

fn build_row_patch(prev_frame: &str, next_frame: &str) -> Option<String> {
    let mut prev_lines = prev_frame.split('\n');
    let mut next_lines = next_frame.split('\n');
    let mut body = String::new();
    let mut row = 1usize;

    loop {
        match (prev_lines.next(), next_lines.next()) {
            (Some(prev), Some(next)) => {
                if prev != next {
                    let _ = write!(body, "\x1b[{row};1H{next}");
                }
                row += 1;
            }
            (None, None) => break,
            _ => return None,
        }
    }

    if body.is_empty() {
        Some(String::new())
    } else {
        Some(format!("\x1b[?2026h{body}\x1b[?2026l"))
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

enum SessionCommand {
    Exit,
    Escape,
    OpenSearch,
    SwapSides,
    Navigate(Navigation),
}

enum SearchKeyCommand {
    Exit,
    Action(SearchAction),
}

/// Single cross-platform keymap translating normalized [`Key`]s into session or navigation commands.
fn map_key(key: Key) -> Option<SessionCommand> {
    match key {
        Key::Char('q' | 'Q') | Key::Ctrl('c' | 'C') => Some(SessionCommand::Exit),
        Key::Escape => Some(SessionCommand::Escape),
        Key::Char('/') | Key::Ctrl('f' | 'F') => Some(SessionCommand::OpenSearch),
        Key::Char('s' | 'S') => Some(SessionCommand::SwapSides),
        Key::Left | Key::Char('h' | 'H') => {
            Some(SessionCommand::Navigate(Navigation::MoveBytes(-1)))
        }
        Key::Right | Key::Char('l' | 'L') => {
            Some(SessionCommand::Navigate(Navigation::MoveBytes(1)))
        }
        Key::Up | Key::Char('k' | 'K') => Some(SessionCommand::Navigate(Navigation::MoveRows(-1))),
        Key::Down | Key::Char('j' | 'J') => Some(SessionCommand::Navigate(Navigation::MoveRows(1))),
        Key::PageUp | Key::Ctrl('u' | 'U') => Some(SessionCommand::Navigate(Navigation::PageUp)),
        Key::PageDown | Key::Ctrl('d' | 'D') => {
            Some(SessionCommand::Navigate(Navigation::PageDown))
        }
        Key::Home | Key::Char('g') => Some(SessionCommand::Navigate(Navigation::JumpStart)),
        Key::End | Key::Char('G') => Some(SessionCommand::Navigate(Navigation::JumpEnd)),
        Key::Tab | Key::Char('n' | 'N') => Some(SessionCommand::Navigate(Navigation::NextHunk)),
        Key::BackTab | Key::Char('p' | 'P') => Some(SessionCommand::Navigate(Navigation::PrevHunk)),
        Key::Char(']') => Some(SessionCommand::Navigate(Navigation::NextMatch)),
        Key::Char('[') => Some(SessionCommand::Navigate(Navigation::PrevMatch)),
        _ => None,
    }
}

/// Keymap active while the interactive string search prompt is open.
fn map_search_key(key: Key) -> Option<SearchKeyCommand> {
    match key {
        Key::Ctrl('c' | 'C') => Some(SearchKeyCommand::Exit),
        Key::Escape => Some(SearchKeyCommand::Action(SearchAction::Cancel)),
        Key::Enter => Some(SearchKeyCommand::Action(SearchAction::Confirm)),
        Key::Backspace => Some(SearchKeyCommand::Action(SearchAction::Backspace)),
        Key::Delete => Some(SearchKeyCommand::Action(SearchAction::Delete)),
        Key::Ctrl('u' | 'U') => Some(SearchKeyCommand::Action(SearchAction::ClearInput)),
        Key::Left => Some(SearchKeyCommand::Action(SearchAction::MoveInputLeft)),
        Key::Right => Some(SearchKeyCommand::Action(SearchAction::MoveInputRight)),
        Key::Home => Some(SearchKeyCommand::Action(SearchAction::MoveInputHome)),
        Key::End => Some(SearchKeyCommand::Action(SearchAction::MoveInputEnd)),
        Key::Tab => Some(SearchKeyCommand::Action(SearchAction::NextScope)),
        Key::BackTab => Some(SearchKeyCommand::Action(SearchAction::PrevScope)),
        Key::Down | Key::Ctrl('n' | 'N') => Some(SearchKeyCommand::Action(SearchAction::NextMatch)),
        Key::Up | Key::Ctrl('p' | 'P') => Some(SearchKeyCommand::Action(SearchAction::PrevMatch)),
        Key::Char(ch) => Some(SearchKeyCommand::Action(SearchAction::InsertChar(ch))),
        _ => None,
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

    fn sample_viewer() -> Viewer {
        let left = vec![0x41; 512];
        let mut right = left.clone();
        right[4] = 0x42;
        right[64] = 0x43;
        right[256] = 0x44;
        let report = DiffReport::compute(
            FileData::from_bytes("a.bin", left),
            FileData::from_bytes("b.bin", right),
        );
        Viewer::new(report, 120, 32)
    }

    #[test]
    fn session_enters_draws_initial_frame_and_exits_cleanly_on_quit() {
        let mut viewer = sample_viewer();
        let mut fake = FakeTerminal::new((120, 32), [vec![TerminalEvent::Key(Key::Char('q'))]]);

        run_session_with(&mut fake, &mut viewer).unwrap();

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
        let mut viewer = sample_viewer();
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

        run_session_with(&mut fake, &mut viewer).unwrap();

        assert_eq!(viewer.cursor(), 0);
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
        let mut viewer = sample_viewer(); // starts at 4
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

        run_session_with(&mut fake, &mut viewer).unwrap();

        assert_eq!(viewer.cursor(), 8);
        // Expected writes: ANSI_ENTER, initial frame, one coalesced diff, ANSI_EXIT.
        assert_eq!(fake.writes.len(), 4);
        assert!(!fake.writes[2].contains("\x1b[2J"));
        assert_eq!(fake.writes[3].as_bytes(), ANSI_EXIT);
    }

    #[test]
    fn session_syncs_initial_size_handles_resize_and_reuses_viewer_cleanly() {
        let mut viewer = sample_viewer(); // initially 120x32
        // First session runs on an 80x24 terminal and resizes to 100x28.
        let mut fake1 = FakeTerminal::new(
            (80, 24),
            [
                vec![TerminalEvent::Resize(80, 24)], // unchanged -> no redraw
                vec![TerminalEvent::Resize(0, 0)],   // invalid zero size -> ignored
                vec![TerminalEvent::Resize(100, 28)],
                vec![TerminalEvent::Eof],
            ],
        );

        run_session_with(&mut fake1, &mut viewer).unwrap();
        assert_eq!(viewer.size(), (100, 28));
        assert_eq!(fake1.writes.len(), 4);
        assert!(fake1.writes[1].contains("\x1b[24;1H"));
        assert!(!fake1.writes[1].contains("\x1b[25;1H"));
        assert!(fake1.writes[2].contains("\x1b[2J"));
        assert!(fake1.writes[2].contains("\x1b[28;1H"));

        // Second session on the same Viewer at the same size still draws a full initial frame.
        let mut fake2 = FakeTerminal::new((100, 28), [vec![TerminalEvent::Key(Key::Char('q'))]]);
        run_session_with(&mut fake2, &mut viewer).unwrap();
        assert!(fake2.writes[1].starts_with("\x1b[?2026h\x1b[H\x1b[2J"));
    }

    #[test]
    fn session_skips_write_when_action_leaves_frame_unchanged() {
        let mut viewer = sample_viewer();
        let mut fake = FakeTerminal::new(
            (120, 32),
            [
                vec![TerminalEvent::Key(Key::Home)], // 4 -> 0 (redraws)
                vec![TerminalEvent::Key(Key::Left)], // clamped at 0 -> unchanged, 0 writes
                vec![TerminalEvent::Key(Key::Char('q'))],
            ],
        );

        run_session_with(&mut fake, &mut viewer).unwrap();

        // Writes: ANSI_ENTER, initial frame, Home frame, ANSI_EXIT (Left emitted nothing).
        assert_eq!(fake.writes.len(), 4);
    }

    #[test]
    fn session_flushes_ansi_exit_before_os_restore_on_normal_and_error_paths() {
        // Normal exit ordering
        let log = Arc::new(Mutex::new(Vec::new()));
        {
            let mut viewer = sample_viewer();
            let mut fake = FakeTerminal::new((120, 32), [vec![TerminalEvent::Key(Key::Char('q'))]])
                .with_lifecycle_log(Arc::clone(&log));
            run_session_with(&mut fake, &mut viewer).unwrap();
        }
        assert_eq!(
            *log.lock().unwrap(),
            vec!["ansi_enter", "frame", "ansi_exit", "os_restore"]
        );

        // Read error ordering: original error propagates, ANSI exit still runs before OS restore.
        let err_log = Arc::new(Mutex::new(Vec::new()));
        let err = {
            let mut viewer = sample_viewer();
            let mut fake = FakeTerminal::with_results(
                (120, 32),
                [Err(io::Error::new(
                    io::ErrorKind::BrokenPipe,
                    "disconnected",
                ))],
            )
            .with_lifecycle_log(Arc::clone(&err_log));
            run_session_with(&mut fake, &mut viewer).unwrap_err()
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
        let mut viewer = sample_viewer();
        let mut fake = FakeTerminal::new((120, 32), [vec![TerminalEvent::Key(Key::Char('q'))]])
            .fail_write_on(2);
        let exit_err = run_session_with(&mut fake, &mut viewer).unwrap_err();
        assert_eq!(exit_err.kind(), io::ErrorKind::BrokenPipe);

        // Failure during initial frame draw (write index 1) must still emit ANSI_EXIT on drop.
        let mut viewer = sample_viewer();
        let mut fake = FakeTerminal::new((120, 32), [vec![TerminalEvent::Key(Key::Char('q'))]])
            .fail_write_on(1);
        let mid_err = run_session_with(&mut fake, &mut viewer).unwrap_err();
        assert_eq!(mid_err.kind(), io::ErrorKind::BrokenPipe);
        assert_eq!(fake.writes.last().unwrap().as_bytes(), ANSI_EXIT);
    }

    #[test]
    fn session_skips_frame_write_when_viewport_is_zero_sized() {
        let report = DiffReport::compute(
            FileData::from_bytes("a.bin", vec![0x41; 16]),
            FileData::from_bytes("b.bin", vec![0x42; 16]),
        );
        let mut viewer = Viewer::new(report, 0, 0);
        let mut fake = FakeTerminal::new((0, 0), [vec![TerminalEvent::Key(Key::Char('q'))]]);

        run_session_with(&mut fake, &mut viewer).unwrap();

        assert_eq!(fake.writes.len(), 2);
        assert_eq!(fake.writes[0].as_bytes(), ANSI_ENTER);
        assert_eq!(fake.writes[1].as_bytes(), ANSI_EXIT);
    }

    #[test]
    fn host_event_translation_deduplicates_resizes_and_preserves_batch_order() {
        let mut last_size = (120, 32);
        let mut out = Vec::new();

        // Unchanged size suppresses CheckResize completely.
        translate_os_events(
            &[OsEvent::CheckResize, OsEvent::CheckResize],
            &mut last_size,
            || (120, 32),
            &mut out,
        );
        assert!(out.is_empty());
        assert_eq!(last_size, (120, 32));

        // Mixed batch preserves order and deduplicates consecutive CheckResize at the same size.
        let mut sizes = [(100, 28), (100, 28), (90, 24)].into_iter();
        translate_os_events(
            &[
                OsEvent::Key(Key::Right),
                OsEvent::Mouse(MouseEvent::LeftDown { col: 10, row: 6 }),
                OsEvent::CheckResize,
                OsEvent::CheckResize,
                OsEvent::Key(Key::Down),
                OsEvent::CheckResize,
                OsEvent::Eof,
            ],
            &mut last_size,
            || sizes.next().unwrap(),
            &mut out,
        );
        assert_eq!(
            out,
            vec![
                TerminalEvent::Key(Key::Right),
                TerminalEvent::Mouse(MouseEvent::LeftDown { col: 10, row: 6 }),
                TerminalEvent::Resize(100, 28),
                TerminalEvent::Key(Key::Down),
                TerminalEvent::Resize(90, 24),
                TerminalEvent::Eof,
            ]
        );
        assert_eq!(last_size, (90, 24));
    }

    #[test]
    fn session_handles_mouse_clicks_and_scroll_wheel_with_partial_redraws() {
        let mut viewer = sample_viewer();
        // Find a clickable hex byte on row 0 (offset 0) in the left pane from a rendered frame.
        let frame = viewer.render_frame();
        let (target_col, target_row) = frame
            .split('\n')
            .enumerate()
            .find_map(|(row, line)| {
                let mut plain = String::new();
                let mut chars = line.chars().peekable();
                while let Some(c) = chars.next() {
                    if c == '\x1b' && chars.peek() == Some(&'[') {
                        chars.next();
                        for esc in chars.by_ref() {
                            if ('@'..='~').contains(&esc) {
                                break;
                            }
                        }
                    } else {
                        plain.push(c);
                    }
                }
                let idx = plain.find("0000 ")?;
                let col = plain[..idx].chars().count() + 5; // first hex byte ("41")
                Some((col, row))
            })
            .expect("first hex byte cell");

        let mut fake = FakeTerminal::new(
            (120, 24),
            [
                // Clicking non-byte summary border emits no redraw.
                vec![TerminalEvent::Mouse(MouseEvent::LeftDown {
                    col: 0,
                    row: 0,
                })],
                // Clicking byte 0 moves cursor from 4 -> 0 with a partial redraw.
                vec![TerminalEvent::Mouse(MouseEvent::LeftDown {
                    col: target_col,
                    row: target_row,
                })],
                // Re-clicking already selected byte 0 emits no redraw.
                vec![TerminalEvent::Mouse(MouseEvent::LeftDown {
                    col: target_col,
                    row: target_row,
                })],
                // Scrolling down shifts viewport and updates cursor.
                vec![TerminalEvent::Mouse(MouseEvent::ScrollDown {
                    col: target_col,
                    row: target_row,
                })],
                // Scrolling back up returns viewport to top.
                vec![TerminalEvent::Mouse(MouseEvent::ScrollUp {
                    col: target_col,
                    row: target_row,
                })],
                vec![TerminalEvent::Key(Key::Char('q'))],
            ],
        );

        run_session_with(&mut fake, &mut viewer).unwrap();

        // Writes: ANSI_ENTER, initial frame, click redraw, scroll-down redraw, scroll-up redraw, ANSI_EXIT.
        assert_eq!(fake.writes.len(), 6);
        assert!(!fake.writes[2].contains("\x1b[2J"));
        assert!(fake.writes[2].contains("@0x0000"));
        assert_eq!(fake.writes[5].as_bytes(), ANSI_EXIT);
        #[cfg(not(windows))]
        {
            assert!(fake.writes[0].contains("\x1b[?1000h\x1b[?1006h"));
            assert!(fake.writes[5].contains("\x1b[?1006l\x1b[?1000l"));
        }
    }

    #[test]
    fn session_supports_interactive_string_search_scope_switching_and_escape_handling() {
        let mut left = vec![0x20u8; 256];
        let mut right = left.clone();
        left[16..21].copy_from_slice(b"query");
        right[80..85].copy_from_slice(b"query");
        left[160..165].copy_from_slice(b"query");
        right[160..165].copy_from_slice(b"query");

        let report = DiffReport::compute(
            FileData::from_bytes("left.bin", left),
            FileData::from_bytes("right.bin", right),
        );
        let mut viewer = Viewer::new(report, 120, 24);
        assert_eq!(viewer.cursor(), 16); // first hunk

        // Move away to offset 0 first, then search "query" (note 'q' must type, not quit!).
        let mut fake = FakeTerminal::new(
            (120, 24),
            [
                vec![TerminalEvent::Key(Key::Home)], // cursor -> 0
                vec![
                    TerminalEvent::Key(Key::Char('/')),
                    TerminalEvent::Key(Key::Char('q')),
                    TerminalEvent::Key(Key::Char('u')),
                    TerminalEvent::Key(Key::Char('e')),
                    TerminalEvent::Key(Key::Char('r')),
                    TerminalEvent::Key(Key::Char('y')),
                ], // live jumps to 16 (Left)
                vec![TerminalEvent::Key(Key::Down)], // next match -> 80 (Right)
                vec![TerminalEvent::Key(Key::Enter)], // confirm search at 80
                vec![TerminalEvent::Key(Key::Char(']'))], // next match -> 160 (L+R)
                vec![TerminalEvent::Key(Key::Char('['))], // prev match -> 80 (R)
                vec![TerminalEvent::Key(Key::Escape)], // clears active search (does NOT quit!)
                // Open search via Ctrl+F, toggle to RIGHT scope with Tab twice, verify jump to 80, then cancel.
                vec![
                    TerminalEvent::Key(Key::Ctrl('f')),
                    TerminalEvent::Key(Key::Tab), // LEFT
                    TerminalEvent::Key(Key::Tab), // RIGHT
                    TerminalEvent::Key(Key::Char('q')),
                    TerminalEvent::Key(Key::Char('u')),
                    TerminalEvent::Key(Key::Char('e')),
                    TerminalEvent::Key(Key::Char('r')),
                    TerminalEvent::Key(Key::Char('y')),
                ],
                vec![TerminalEvent::Key(Key::Escape)], // cancels search, restores cursor to 80
                vec![TerminalEvent::Key(Key::Escape)], // no active search -> quits cleanly
            ],
        );

        run_session_with(&mut fake, &mut viewer).unwrap();

        assert!(!viewer.is_searching());
        assert!(!viewer.has_active_search());
        assert_eq!(viewer.cursor(), 80);
        // Searching rendered the FIND bar and match counters.
        assert!(fake.writes.iter().any(|w| w.contains("FIND")));
        assert!(fake.writes.iter().any(|w| w.contains("2/3 (R)")));
        assert!(fake.writes.iter().any(|w| w.contains("[RIGHT]")));
        assert_eq!(fake.writes.last().unwrap().as_bytes(), ANSI_EXIT);

        // Ctrl+C exits immediately even while search prompt is open.
        let mut fake_ctrl_c = FakeTerminal::new(
            (120, 24),
            [vec![
                TerminalEvent::Key(Key::Char('/')),
                TerminalEvent::Key(Key::Char('a')),
                TerminalEvent::Key(Key::Ctrl('c')),
            ]],
        );
        run_session_with(&mut fake_ctrl_c, &mut viewer).unwrap();
        assert_eq!(fake_ctrl_c.writes.last().unwrap().as_bytes(), ANSI_EXIT);
    }

    #[test]
    fn session_swaps_files_via_key_and_gutter_click_without_triggering_while_searching() {
        let left = b"alpha_only_text\x00".to_vec();
        let right = b"beta_text_here!!\xAA\xBB".to_vec();
        let report = DiffReport::compute(
            FileData::from_bytes("left.bin", left),
            FileData::from_bytes("right.bin", right),
        );
        let mut viewer = Viewer::new(report, 120, 24);

        // Locate the rendered `⇄` cell on the initial frame.
        let initial = viewer.render_frame();
        let (swap_col, swap_row) = initial
            .split('\n')
            .enumerate()
            .find_map(|(row, line)| {
                let mut plain = String::new();
                let mut chars = line.chars().peekable();
                while let Some(c) = chars.next() {
                    if c == '\x1b' && chars.peek() == Some(&'[') {
                        chars.next();
                        for esc in chars.by_ref() {
                            if ('@'..='~').contains(&esc) {
                                break;
                            }
                        }
                    } else {
                        plain.push(c);
                    }
                }
                let idx = plain.find('⇄')?;
                Some((plain[..idx].chars().count(), row))
            })
            .expect("swap glyph in initial frame");

        let mut fake = FakeTerminal::new(
            (120, 24),
            [
                // Press 's' -> swaps left.bin and right.bin with a partial redraw.
                vec![TerminalEvent::Key(Key::Char('s'))],
                // Press 'S' -> swaps back to original order.
                vec![TerminalEvent::Key(Key::Char('S'))],
                // Click `⇄` -> swaps again so right.bin is on the LEFT.
                vec![TerminalEvent::Mouse(MouseEvent::LeftDown {
                    col: swap_col,
                    row: swap_row,
                })],
                // Open search and type 's': must insert 's' rather than swapping sides.
                vec![
                    TerminalEvent::Key(Key::Char('/')),
                    TerminalEvent::Key(Key::Char('s')),
                    TerminalEvent::Key(Key::Escape),
                ],
                vec![TerminalEvent::Key(Key::Char('q'))],
            ],
        );

        run_session_with(&mut fake, &mut viewer).unwrap();

        // Write 2 is the first 's' swap: partial redraw (no clear), flipped pane headers & delta.
        assert!(!fake.writes[2].contains("\x1b[2J"));
        assert!(fake.writes[2].contains("LEFT · right.bin"));
        assert!(fake.writes[2].contains("RIGHT · left.bin"));
        assert!(fake.writes[2].contains("-2 B"));

        // Write 3 is 'S' swapping back.
        assert!(fake.writes[3].contains("LEFT · left.bin"));
        assert!(fake.writes[3].contains("+2 B"));

        // Write 4 is clicking `⇄` swapping again.
        assert!(fake.writes[4].contains("LEFT · right.bin"));
        assert!(fake.writes[4].contains("-2 B"));

        // Final frame after searching 's' and cancelling still has right.bin on the LEFT.
        let final_frame = viewer.render_frame();
        assert!(final_frame.contains("LEFT · right.bin"));
        assert!(final_frame.contains("RIGHT · left.bin"));
        assert_eq!(fake.writes.last().unwrap().as_bytes(), ANSI_EXIT);
    }
}
