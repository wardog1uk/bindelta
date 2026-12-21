use std::env;
use std::fmt::Write as _;
use std::io::{self, Write};

use crate::app::{Action, AppState};
use crate::ui::render_lines;

#[cfg(target_os = "linux")]
mod sys {
    use std::ffi::{c_int, c_short, c_ulong, c_ushort};
    use std::io;
    use std::sync::atomic::{AtomicBool, Ordering};

    pub const STDIN_FILENO: c_int = 0;
    pub const STDOUT_FILENO: c_int = 1;
    pub const SIGWINCH: c_int = 28;
    pub const TIOCGWINSZ: c_ulong = 0x5413;
    pub const POLLIN: c_short = 0x0001;
    pub const POLLERR: c_short = 0x0008;
    pub const POLLHUP: c_short = 0x0010;
    pub const SIG_ERR: usize = usize::MAX;

    #[repr(C)]
    pub struct Winsize {
        pub ws_row: c_ushort,
        pub ws_col: c_ushort,
        pub ws_xpixel: c_ushort,
        pub ws_ypixel: c_ushort,
    }

    #[repr(C)]
    pub struct PollFd {
        pub fd: c_int,
        pub events: c_short,
        pub revents: c_short,
    }

    unsafe extern "C" {
        pub fn signal(signum: c_int, handler: usize) -> usize;
        pub fn poll(fds: *mut PollFd, nfds: c_ulong, timeout: c_int) -> c_int;
        pub fn ioctl(fd: c_int, request: c_ulong, ...) -> c_int;
    }

    static RESIZED: AtomicBool = AtomicBool::new(false);

    extern "C" fn handle_sigwinch(_sig: c_int) {
        RESIZED.store(true, Ordering::Release);
    }

    pub struct SigwinchGuard {
        prev_handler: usize,
    }

    impl SigwinchGuard {
        pub fn install() -> Self {
            RESIZED.store(false, Ordering::Release);
            let handler = handle_sigwinch as *const () as usize;
            // SAFETY: `handle_sigwinch` is async-signal-safe (only performs an atomic store).
            let prev = unsafe { signal(SIGWINCH, handler) };
            Self { prev_handler: prev }
        }
    }

    impl Drop for SigwinchGuard {
        fn drop(&mut self) {
            if self.prev_handler != SIG_ERR {
                // SAFETY: restores the exact handler returned by `signal`.
                unsafe {
                    let _ = signal(SIGWINCH, self.prev_handler);
                }
            }
        }
    }

    pub fn take_resized() -> bool {
        RESIZED.swap(false, Ordering::AcqRel)
    }

    pub fn query_winsize() -> Option<(usize, usize)> {
        for fd in [STDOUT_FILENO, STDIN_FILENO] {
            let mut ws = Winsize {
                ws_row: 0,
                ws_col: 0,
                ws_xpixel: 0,
                ws_ypixel: 0,
            };
            // SAFETY: `TIOCGWINSZ` writes a `Winsize` struct into `&mut ws`.
            let rc = unsafe { ioctl(fd, TIOCGWINSZ, &mut ws) };
            if rc == 0 && ws.ws_col > 0 && ws.ws_row > 0 {
                return Some((usize::from(ws.ws_col), usize::from(ws.ws_row)));
            }
        }
        None
    }

    pub fn wait_for_event(timeout_ms: c_int) -> io::Result<super::WaitEvent> {
        if take_resized() {
            return Ok(super::WaitEvent::Resized);
        }

        let mut pfd = PollFd {
            fd: STDIN_FILENO,
            events: POLLIN,
            revents: 0,
        };
        // SAFETY: `pfd` points to a single valid `PollFd` entry.
        let rc = unsafe { poll(&mut pfd, 1, timeout_ms) };
        if rc < 0 {
            let err = io::Error::last_os_error();
            if err.kind() == io::ErrorKind::Interrupted {
                let _ = take_resized();
                return Ok(super::WaitEvent::Resized);
            }
            return Err(err);
        }
        if take_resized() {
            return Ok(super::WaitEvent::Resized);
        }
        if rc == 0 {
            return Ok(super::WaitEvent::Timeout);
        }
        if (pfd.revents & POLLIN) != 0 {
            return Ok(super::WaitEvent::Input);
        }
        if (pfd.revents & (POLLHUP | POLLERR)) != 0 {
            return Ok(super::WaitEvent::Eof);
        }
        Ok(super::WaitEvent::Timeout)
    }
}

#[cfg(windows)]
mod win {
    use std::ffi::c_void;
    use std::io;
    use std::mem::zeroed;

    use crate::app::Action;

    pub type Handle = *mut c_void;

    pub const STD_INPUT_HANDLE: u32 = 0xFFFF_FFF6; // -10
    pub const STD_OUTPUT_HANDLE: u32 = 0xFFFF_FFF5; // -11
    pub const STD_ERROR_HANDLE: u32 = 0xFFFF_FFF4; // -12

    pub const ENABLE_WINDOW_INPUT: u32 = 0x0008;
    pub const ENABLE_EXTENDED_FLAGS: u32 = 0x0080;
    pub const ENABLE_PROCESSED_OUTPUT: u32 = 0x0001;
    pub const ENABLE_VIRTUAL_TERMINAL_PROCESSING: u32 = 0x0004;

    pub const WAIT_OBJECT_0: u32 = 0x0000_0000;
    pub const WAIT_TIMEOUT: u32 = 0x0000_0102;
    pub const WAIT_FAILED: u32 = 0xFFFF_FFFF;

    pub const KEY_EVENT: u16 = 0x0001;
    pub const WINDOW_BUFFER_SIZE_EVENT: u16 = 0x0004;

    pub const RIGHT_ALT_PRESSED: u32 = 0x0001;
    pub const LEFT_ALT_PRESSED: u32 = 0x0002;
    pub const RIGHT_CTRL_PRESSED: u32 = 0x0004;
    pub const LEFT_CTRL_PRESSED: u32 = 0x0008;
    pub const SHIFT_PRESSED: u32 = 0x0010;

    pub const VK_TAB: u16 = 0x09;
    pub const VK_ESCAPE: u16 = 0x1B;
    pub const VK_PRIOR: u16 = 0x21;
    pub const VK_NEXT: u16 = 0x22;
    pub const VK_END: u16 = 0x23;
    pub const VK_HOME: u16 = 0x24;
    pub const VK_LEFT: u16 = 0x25;
    pub const VK_UP: u16 = 0x26;
    pub const VK_RIGHT: u16 = 0x27;
    pub const VK_DOWN: u16 = 0x28;
    pub const VK_C: u16 = 0x43;
    pub const VK_D: u16 = 0x44;
    pub const VK_U: u16 = 0x55;

    pub const CP_UTF8: u32 = 65001;

    const ERROR_BROKEN_PIPE: i32 = 109;
    const ERROR_HANDLE_EOF: i32 = 38;

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct Coord {
        pub x: i16,
        pub y: i16,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct SmallRect {
        pub left: i16,
        pub top: i16,
        pub right: i16,
        pub bottom: i16,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct ConsoleScreenBufferInfo {
        pub dw_size: Coord,
        pub dw_cursor_position: Coord,
        pub w_attributes: u16,
        pub sr_window: SmallRect,
        pub dw_maximum_window_size: Coord,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct KeyEventRecord {
        pub b_key_down: i32,
        pub w_repeat_count: u16,
        pub w_virtual_key_code: u16,
        pub w_virtual_scan_code: u16,
        pub u_char: u16,
        pub dw_control_key_state: u32,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct MouseEventRecord {
        pub dw_mouse_position: Coord,
        pub dw_button_state: u32,
        pub dw_control_key_state: u32,
        pub dw_event_flags: u32,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct WindowBufferSizeRecord {
        pub dw_size: Coord,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub union InputEvent {
        pub key_event: KeyEventRecord,
        pub mouse_event: MouseEventRecord,
        pub window_buffer_size_event: WindowBufferSizeRecord,
        pub menu_event: u32,
        pub focus_event: i32,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct InputRecord {
        pub event_type: u16,
        pub event: InputEvent,
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        pub fn GetStdHandle(n_std_handle: u32) -> Handle;
        pub fn GetConsoleMode(h_console_handle: Handle, lp_mode: *mut u32) -> i32;
        pub fn SetConsoleMode(h_console_handle: Handle, dw_mode: u32) -> i32;
        pub fn GetConsoleScreenBufferInfo(
            h_console_output: Handle,
            lp_console_screen_buffer_info: *mut ConsoleScreenBufferInfo,
        ) -> i32;
        pub fn WaitForSingleObject(h_handle: Handle, dw_milliseconds: u32) -> u32;
        pub fn ReadConsoleInputW(
            h_console_input: Handle,
            lp_buffer: *mut InputRecord,
            n_length: u32,
            lp_number_of_events_read: *mut u32,
        ) -> i32;
        pub fn GetConsoleOutputCP() -> u32;
        pub fn SetConsoleOutputCP(w_code_page_id: u32) -> i32;
    }

    pub fn is_valid_handle(h: Handle) -> bool {
        !h.is_null() && h != std::ptr::without_provenance_mut(usize::MAX)
    }

    pub fn std_handle(kind: u32) -> io::Result<Handle> {
        // SAFETY: `GetStdHandle` is safe to call with standard handle constants.
        let handle = unsafe { GetStdHandle(kind) };
        if is_valid_handle(handle) {
            Ok(handle)
        } else {
            Err(io::Error::last_os_error())
        }
    }

    pub fn get_console_mode(handle: Handle) -> io::Result<u32> {
        let mut mode = 0u32;
        // SAFETY: `handle` is a valid Win32 handle and `mode` is writable.
        if unsafe { GetConsoleMode(handle, &mut mode) } != 0 {
            Ok(mode)
        } else {
            Err(io::Error::last_os_error())
        }
    }

    pub fn set_console_mode(handle: Handle, mode: u32) -> io::Result<()> {
        // SAFETY: `handle` is a valid Win32 console handle.
        if unsafe { SetConsoleMode(handle, mode) } != 0 {
            Ok(())
        } else {
            Err(io::Error::last_os_error())
        }
    }

    pub fn query_console_size() -> Option<(usize, usize)> {
        for kind in [STD_OUTPUT_HANDLE, STD_ERROR_HANDLE] {
            let Ok(handle) = std_handle(kind) else {
                continue;
            };
            // SAFETY: `ConsoleScreenBufferInfo` is a plain C struct safe to zero-initialize.
            let mut info: ConsoleScreenBufferInfo = unsafe { zeroed() };
            // SAFETY: `handle` is valid and `info` points to an initialized buffer.
            if unsafe { GetConsoleScreenBufferInfo(handle, &mut info) } != 0 {
                let cols = i32::from(info.sr_window.right) - i32::from(info.sr_window.left) + 1;
                let rows = i32::from(info.sr_window.bottom) - i32::from(info.sr_window.top) + 1;
                if cols > 0 && rows > 0 {
                    return Some((cols as usize, rows as usize));
                }
            }
        }
        None
    }

    pub fn decode_key_event(key: &KeyEventRecord) -> Option<Action> {
        if key.b_key_down == 0 {
            return None;
        }

        let ctrl = (key.dw_control_key_state & (LEFT_CTRL_PRESSED | RIGHT_CTRL_PRESSED)) != 0;
        let alt = (key.dw_control_key_state & (LEFT_ALT_PRESSED | RIGHT_ALT_PRESSED)) != 0;
        let shift = (key.dw_control_key_state & SHIFT_PRESSED) != 0;

        match key.u_char {
            0x03 => return Some(Action::Quit),
            0x15 => return Some(Action::PageUp),
            0x04 => return Some(Action::PageDown),
            _ => {}
        }

        if ctrl && !alt {
            return match key.w_virtual_key_code {
                VK_C => Some(Action::Quit),
                VK_U => Some(Action::PageUp),
                VK_D => Some(Action::PageDown),
                _ => None,
            };
        }

        match key.w_virtual_key_code {
            VK_ESCAPE => return Some(Action::Quit),
            VK_LEFT => return Some(Action::MoveBytes(-1)),
            VK_RIGHT => return Some(Action::MoveBytes(1)),
            VK_UP => return Some(Action::MoveRows(-1)),
            VK_DOWN => return Some(Action::MoveRows(1)),
            VK_PRIOR => return Some(Action::PageUp),
            VK_NEXT => return Some(Action::PageDown),
            VK_HOME => return Some(Action::JumpStart),
            VK_END => return Some(Action::JumpEnd),
            VK_TAB => {
                return Some(if shift {
                    Action::PrevHunk
                } else {
                    Action::NextHunk
                });
            }
            _ => {}
        }

        if alt {
            return None;
        }

        match char::from_u32(u32::from(key.u_char)) {
            Some('\x1b' | 'q' | 'Q') => Some(Action::Quit),
            Some('h' | 'H') => Some(Action::MoveBytes(-1)),
            Some('l' | 'L') => Some(Action::MoveBytes(1)),
            Some('k' | 'K') => Some(Action::MoveRows(-1)),
            Some('j' | 'J') => Some(Action::MoveRows(1)),
            Some('g') => Some(Action::JumpStart),
            Some('G') => Some(Action::JumpEnd),
            Some('\t' | 'n' | 'N') => Some(Action::NextHunk),
            Some('p' | 'P') => Some(Action::PrevHunk),
            _ => None,
        }
    }

    pub enum PollOutcome {
        Events { resized: bool },
        Timeout,
        Eof,
    }

    pub fn poll_console_events(
        stdin_handle: Handle,
        timeout_ms: u32,
        actions: &mut Vec<Action>,
    ) -> io::Result<PollOutcome> {
        actions.clear();

        // SAFETY: `stdin_handle` is a valid console input handle.
        match unsafe { WaitForSingleObject(stdin_handle, timeout_ms) } {
            WAIT_TIMEOUT => return Ok(PollOutcome::Timeout),
            WAIT_OBJECT_0 => {}
            WAIT_FAILED => return Err(io::Error::last_os_error()),
            _ => return Ok(PollOutcome::Timeout),
        }

        // SAFETY: `InputRecord` is a plain C struct/union safe to zero-initialize.
        let mut records: [InputRecord; 16] = unsafe { zeroed() };
        let mut read_count = 0u32;
        // SAFETY: `records` has capacity 16 and `read_count` is a valid out-pointer.
        let ok = unsafe {
            ReadConsoleInputW(
                stdin_handle,
                records.as_mut_ptr(),
                records.len() as u32,
                &mut read_count,
            )
        };
        if ok == 0 {
            let err = io::Error::last_os_error();
            if matches!(
                err.raw_os_error(),
                Some(ERROR_BROKEN_PIPE | ERROR_HANDLE_EOF)
            ) {
                return Ok(PollOutcome::Eof);
            }
            return Err(err);
        }

        let mut resized = false;
        for record in &records[..(read_count as usize).min(records.len())] {
            match record.event_type {
                KEY_EVENT => {
                    // SAFETY: `event_type == KEY_EVENT` selects the `key_event` union field.
                    let key = unsafe { record.event.key_event };
                    if let Some(action) = decode_key_event(&key) {
                        let repeats = usize::from(key.w_repeat_count.clamp(1, 64));
                        for _ in 0..repeats {
                            actions.push(action);
                        }
                    }
                }
                WINDOW_BUFFER_SIZE_EVENT => {
                    resized = true;
                }
                _ => {}
            }
        }

        Ok(PollOutcome::Events { resized })
    }
}

#[cfg(not(windows))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WaitEvent {
    Input,
    #[cfg(target_os = "linux")]
    Resized,
    #[cfg(target_os = "linux")]
    Timeout,
    #[cfg(target_os = "linux")]
    Eof,
}

/// RAII guard that switches the terminal into raw alternate-screen mode and restores it on drop.
#[cfg(windows)]
pub struct TerminalGuard {
    stdin_handle: win::Handle,
    stdout_handle: win::Handle,
    saved_in_mode: u32,
    saved_out_mode: u32,
    saved_output_cp: Option<u32>,
}

#[cfg(windows)]
impl TerminalGuard {
    /// Enter raw mode, enable ANSI/VT output, switch to the alternate screen buffer, and hide the cursor.
    pub fn enter() -> io::Result<Self> {
        let stdin_handle = win::std_handle(win::STD_INPUT_HANDLE)?;
        let stdout_handle = win::std_handle(win::STD_OUTPUT_HANDLE)?;
        let saved_in_mode = win::get_console_mode(stdin_handle)?;
        let saved_out_mode = win::get_console_mode(stdout_handle)?;

        // SAFETY: `GetConsoleOutputCP` and `SetConsoleOutputCP` have no pointer preconditions.
        let prev_cp = unsafe { win::GetConsoleOutputCP() };
        let saved_output_cp = if prev_cp != 0 && prev_cp != win::CP_UTF8 {
            if unsafe { win::SetConsoleOutputCP(win::CP_UTF8) } != 0 {
                Some(prev_cp)
            } else {
                None
            }
        } else {
            None
        };

        let guard = Self {
            stdin_handle,
            stdout_handle,
            saved_in_mode,
            saved_out_mode,
            saved_output_cp,
        };

        let out_mode =
            saved_out_mode | win::ENABLE_PROCESSED_OUTPUT | win::ENABLE_VIRTUAL_TERMINAL_PROCESSING;
        win::set_console_mode(stdout_handle, out_mode)?;

        let in_mode = win::ENABLE_WINDOW_INPUT | win::ENABLE_EXTENDED_FLAGS;
        win::set_console_mode(stdin_handle, in_mode)?;

        let mut out = io::stdout();
        out.write_all(b"\x1b[?1049h\x1b[?25l")?;
        out.flush()?;

        Ok(guard)
    }
}

#[cfg(windows)]
impl Drop for TerminalGuard {
    fn drop(&mut self) {
        let mut out = io::stdout();
        let _ = out.write_all(b"\x1b[?2026l\x1b[?25h\x1b[?1049l\x1b[0m");
        let _ = out.flush();

        let _ = win::set_console_mode(self.stdin_handle, self.saved_in_mode);
        let _ = win::set_console_mode(self.stdout_handle, self.saved_out_mode);
        if let Some(cp) = self.saved_output_cp {
            // SAFETY: restores the previous console output code page.
            unsafe {
                let _ = win::SetConsoleOutputCP(cp);
            }
        }
    }
}

/// RAII guard that switches the terminal into raw alternate-screen mode and restores it on drop.
#[cfg(not(windows))]
pub struct TerminalGuard {
    saved_stty: Option<String>,
    #[cfg(target_os = "linux")]
    _sigwinch: sys::SigwinchGuard,
}

#[cfg(not(windows))]
impl TerminalGuard {
    /// Enter raw mode, switch to the alternate screen buffer, and hide the cursor.
    pub fn enter() -> io::Result<Self> {
        use std::process::{Command, Stdio};

        let saved = Command::new("stty")
            .arg("-g")
            .stdin(Stdio::inherit())
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string());

        let status = Command::new("stty")
            .args(["-icanon", "-echo", "-isig", "min", "1", "time", "0"])
            .stdin(Stdio::inherit())
            .status()?;
        if !status.success() {
            return Err(io::Error::other("stty raw mode setup failed"));
        }

        #[cfg(target_os = "linux")]
        let sigwinch = sys::SigwinchGuard::install();

        let mut out = io::stdout();
        out.write_all(b"\x1b[?1049h\x1b[?25l")?;
        out.flush()?;
        Ok(Self {
            saved_stty: saved,
            #[cfg(target_os = "linux")]
            _sigwinch: sigwinch,
        })
    }
}

#[cfg(not(windows))]
impl Drop for TerminalGuard {
    fn drop(&mut self) {
        use std::process::{Command, Stdio};

        if let Some(ref mode) = self.saved_stty {
            let _ = Command::new("stty")
                .arg(mode)
                .stdin(Stdio::inherit())
                .status();
        } else {
            let _ = Command::new("stty")
                .arg("sane")
                .stdin(Stdio::inherit())
                .status();
        }
        let mut out = io::stdout();
        let _ = out.write_all(b"\x1b[?2026l\x1b[?25h\x1b[?1049l\x1b[0m");
        let _ = out.flush();
    }
}

/// Query terminal `(columns, rows)` via native OS APIs (`GetConsoleScreenBufferInfo` on Windows,
/// `ioctl(TIOCGWINSZ)` on Linux, `stty size` on other Unix), `COLUMNS`/`LINES`, or `(120, 32)`
/// fallback.
pub fn query_terminal_size() -> (usize, usize) {
    #[cfg(windows)]
    if let Some(size) = win::query_console_size() {
        return size;
    }

    #[cfg(target_os = "linux")]
    if let Some(size) = sys::query_winsize() {
        return size;
    }

    #[cfg(not(windows))]
    {
        use std::process::{Command, Stdio};

        if let Ok(out) = Command::new("stty")
            .arg("size")
            .stdin(Stdio::inherit())
            .output()
            && out.status.success()
        {
            let txt = String::from_utf8_lossy(&out.stdout);
            let mut parts = txt.split_whitespace();
            if let (Some(r), Some(c)) = (parts.next(), parts.next())
                && let (Ok(rows), Ok(cols)) = (r.parse::<usize>(), c.parse::<usize>())
                && rows > 0
                && cols > 0
            {
                return (cols, rows);
            }
        }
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

/// Decode a raw terminal input byte slice into an [`Action`].
pub fn decode_input(buf: &[u8]) -> Option<Action> {
    match buf {
        [b'q'] | [b'Q'] | [0x03] | [0x1B] => Some(Action::Quit),
        [0x1B, b'[', b'D'] | [b'h'] | [b'H'] => Some(Action::MoveBytes(-1)),
        [0x1B, b'[', b'C'] | [b'l'] | [b'L'] => Some(Action::MoveBytes(1)),
        [0x1B, b'[', b'A'] | [b'k'] | [b'K'] => Some(Action::MoveRows(-1)),
        [0x1B, b'[', b'B'] | [b'j'] | [b'J'] => Some(Action::MoveRows(1)),
        [0x1B, b'[', b'5', b'~'] | [0x15] => Some(Action::PageUp),
        [0x1B, b'[', b'6', b'~'] | [0x04] => Some(Action::PageDown),
        [0x1B, b'[', b'H'] | [0x1B, b'[', b'1', b'~'] | [0x1B, b'O', b'H'] | [b'g'] => {
            Some(Action::JumpStart)
        }
        [0x1B, b'[', b'F'] | [0x1B, b'[', b'4', b'~'] | [0x1B, b'O', b'F'] | [b'G'] => {
            Some(Action::JumpEnd)
        }
        [b'\t'] | [b'n'] | [b'N'] => Some(Action::NextHunk),
        [0x1B, b'[', b'Z'] | [b'p'] | [b'P'] => Some(Action::PrevHunk),
        _ => None,
    }
}

/// Double-buffered terminal frame differ that emits ANSI updates only for changed rows.
#[derive(Debug, Default)]
pub struct ScreenBuffer {
    width: usize,
    height: usize,
    lines: Vec<String>,
}

impl ScreenBuffer {
    /// Compute the minimal ANSI escape sequence needed to update the screen to `next_lines`.
    ///
    /// Returns an empty string when nothing changed. Performs a full clear and redraw only on the
    /// initial frame or when `width`/`height` changes.
    pub fn diff_frame(&mut self, width: usize, height: usize, next_lines: Vec<String>) -> String {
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

#[cfg(not(windows))]
fn wait_for_input_or_resize() -> io::Result<WaitEvent> {
    #[cfg(target_os = "linux")]
    {
        sys::wait_for_event(100)
    }
    #[cfg(not(target_os = "linux"))]
    {
        Ok(WaitEvent::Input)
    }
}

/// Run the interactive terminal event loop until the user quits or input closes.
#[cfg(windows)]
pub fn run_interactive(state: &mut AppState) -> io::Result<()> {
    let guard = TerminalGuard::enter()?;
    let mut stdout = io::stdout();
    let mut screen = ScreenBuffer::default();
    let mut actions = Vec::with_capacity(16);

    let mut size = query_terminal_size();
    let mut dirty = true;

    loop {
        if dirty {
            let (width, height) = size;
            let next_lines = render_lines(state, width, height);
            let patch = screen.diff_frame(width, height, next_lines);
            if !patch.is_empty() {
                stdout.write_all(patch.as_bytes())?;
                stdout.flush()?;
            }
            dirty = false;
        }

        match win::poll_console_events(guard.stdin_handle, 100, &mut actions)? {
            win::PollOutcome::Timeout => {
                let next_size = query_terminal_size();
                if next_size != size {
                    size = next_size;
                    dirty = true;
                }
            }
            win::PollOutcome::Eof => break,
            win::PollOutcome::Events { resized } => {
                if resized {
                    let next_size = query_terminal_size();
                    if next_size != size {
                        size = next_size;
                        dirty = true;
                    }
                }
                for &action in &actions {
                    if !state.apply(action, size.0, size.1) {
                        return Ok(());
                    }
                    dirty = true;
                }
            }
        }
    }

    Ok(())
}

/// Run the interactive terminal event loop until the user quits or input closes.
#[cfg(not(windows))]
pub fn run_interactive(state: &mut AppState) -> io::Result<()> {
    use std::io::Read;

    let _guard = TerminalGuard::enter()?;
    let mut stdin = io::stdin();
    let mut stdout = io::stdout();
    let mut screen = ScreenBuffer::default();
    let mut buf = [0u8; 16];

    let mut size = query_terminal_size();
    let mut dirty = true;

    loop {
        if dirty {
            let (width, height) = size;
            let next_lines = render_lines(state, width, height);
            let patch = screen.diff_frame(width, height, next_lines);
            if !patch.is_empty() {
                stdout.write_all(patch.as_bytes())?;
                stdout.flush()?;
            }
            dirty = false;
        }

        match wait_for_input_or_resize()? {
            #[cfg(target_os = "linux")]
            WaitEvent::Resized | WaitEvent::Timeout => {
                let next_size = query_terminal_size();
                if next_size != size {
                    size = next_size;
                    dirty = true;
                }
            }
            #[cfg(target_os = "linux")]
            WaitEvent::Eof => break,
            WaitEvent::Input => {
                let n = stdin.read(&mut buf)?;
                if n == 0 {
                    break;
                }
                if let Some(action) = decode_input(&buf[..n]) {
                    if !state.apply(action, size.0, size.1) {
                        break;
                    }
                    dirty = true;
                }
            }
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_quit_navigation_and_hunk_keys() {
        assert_eq!(decode_input(b"q"), Some(Action::Quit));
        assert_eq!(decode_input(&[0x03]), Some(Action::Quit));
        assert_eq!(decode_input(&[0x1B]), Some(Action::Quit));

        assert_eq!(decode_input(b"\x1b[D"), Some(Action::MoveBytes(-1)));
        assert_eq!(decode_input(b"\x1b[C"), Some(Action::MoveBytes(1)));
        assert_eq!(decode_input(b"h"), Some(Action::MoveBytes(-1)));
        assert_eq!(decode_input(b"l"), Some(Action::MoveBytes(1)));

        assert_eq!(decode_input(b"\x1b[A"), Some(Action::MoveRows(-1)));
        assert_eq!(decode_input(b"\x1b[B"), Some(Action::MoveRows(1)));
        assert_eq!(decode_input(b"k"), Some(Action::MoveRows(-1)));
        assert_eq!(decode_input(b"j"), Some(Action::MoveRows(1)));

        assert_eq!(decode_input(b"\x1b[5~"), Some(Action::PageUp));
        assert_eq!(decode_input(&[0x15]), Some(Action::PageUp));
        assert_eq!(decode_input(b"\x1b[6~"), Some(Action::PageDown));
        assert_eq!(decode_input(&[0x04]), Some(Action::PageDown));

        assert_eq!(decode_input(b"g"), Some(Action::JumpStart));
        assert_eq!(decode_input(b"\x1b[H"), Some(Action::JumpStart));
        assert_eq!(decode_input(b"G"), Some(Action::JumpEnd));
        assert_eq!(decode_input(b"\x1b[F"), Some(Action::JumpEnd));

        assert_eq!(decode_input(b"n"), Some(Action::NextHunk));
        assert_eq!(decode_input(b"\t"), Some(Action::NextHunk));
        assert_eq!(decode_input(b"p"), Some(Action::PrevHunk));
        assert_eq!(decode_input(b"\x1b[Z"), Some(Action::PrevHunk));

        assert_eq!(decode_input(b""), None);
        assert_eq!(decode_input(b"?"), None);
    }

    #[test]
    fn screen_buffer_initial_draw_clears_and_positions_all_rows() {
        let mut screen = ScreenBuffer::default();
        let out = screen.diff_frame(10, 3, vec!["row1".into(), "row2".into(), "row3".into()]);
        assert!(out.starts_with("\x1b[?2026h\x1b[H\x1b[2J"));
        assert!(out.contains("\x1b[1;1Hrow1"));
        assert!(out.contains("\x1b[2;1Hrow2"));
        assert!(out.contains("\x1b[3;1Hrow3"));
        assert!(out.ends_with("\x1b[?2026l"));
    }

    #[test]
    fn screen_buffer_unchanged_frame_emits_nothing() {
        let mut screen = ScreenBuffer::default();
        let lines = vec!["a".into(), "b".into(), "c".into()];
        let _ = screen.diff_frame(10, 3, lines.clone());
        assert_eq!(screen.diff_frame(10, 3, lines), "");
    }

    #[test]
    fn screen_buffer_updates_only_changed_rows_without_clearing() {
        let mut screen = ScreenBuffer::default();
        let _ = screen.diff_frame(10, 3, vec!["a".into(), "b".into(), "c".into()]);
        let patch = screen.diff_frame(10, 3, vec!["a".into(), "B2".into(), "c".into()]);
        assert!(!patch.contains("\x1b[2J"));
        assert!(patch.starts_with("\x1b[?2026h"));
        assert!(patch.contains("\x1b[2;1HB2"));
        assert!(!patch.contains("\x1b[1;1H"));
        assert!(!patch.contains("\x1b[3;1H"));
        assert!(patch.ends_with("\x1b[?2026l"));
    }

    #[test]
    fn screen_buffer_resize_clears_and_redraws_all_rows() {
        let mut screen = ScreenBuffer::default();
        let _ = screen.diff_frame(10, 2, vec!["a".into(), "b".into()]);
        let resized = screen.diff_frame(12, 2, vec!["a".into(), "b".into()]);
        assert!(resized.contains("\x1b[2J"));
        assert!(resized.contains("\x1b[1;1Ha"));
        assert!(resized.contains("\x1b[2;1Hb"));
    }

    #[test]
    fn cursor_step_updates_only_affected_rows_in_real_dashboard() {
        use crate::diff::{DiffReport, FileData};

        let left = vec![0x41; 256];
        let mut right = left.clone();
        right[4] = 0x42;
        let report = DiffReport::compute(
            FileData::from_bytes("a.bin", left),
            FileData::from_bytes("b.bin", right),
        );
        let mut state = AppState::new(report);
        let mut screen = ScreenBuffer::default();

        let (w, h) = (120, 32);
        let _ = screen.diff_frame(w, h, render_lines(&mut state, w, h));

        assert!(state.apply(Action::MoveBytes(1), w, h));
        let patch = screen.diff_frame(w, h, render_lines(&mut state, w, h));

        assert!(!patch.is_empty());
        assert!(!patch.contains("\x1b[2J"));
        let row_updates = patch.matches(";1H").count();
        assert!(
            row_updates < h / 2,
            "expected partial redraw, got {row_updates} of {h} rows"
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn sigwinch_sets_resized_flag_and_restores_handler() {
        use std::ffi::c_int;

        unsafe extern "C" {
            fn raise(sig: c_int) -> c_int;
        }

        let _guard = sys::SigwinchGuard::install();
        assert!(!sys::take_resized());
        // SAFETY: SIGWINCH is caught by our async-signal-safe handler while `_guard` is alive.
        assert_eq!(unsafe { raise(sys::SIGWINCH) }, 0);
        assert!(sys::take_resized());
        assert!(!sys::take_resized());
    }

    #[cfg(windows)]
    #[test]
    fn win32_console_struct_layouts_match_abi() {
        use std::mem::size_of;

        assert_eq!(size_of::<win::Coord>(), 4);
        assert_eq!(size_of::<win::SmallRect>(), 8);
        assert_eq!(size_of::<win::ConsoleScreenBufferInfo>(), 22);
        assert_eq!(size_of::<win::KeyEventRecord>(), 16);
        assert_eq!(size_of::<win::MouseEventRecord>(), 16);
        assert_eq!(size_of::<win::InputRecord>(), 20);
    }

    #[cfg(windows)]
    #[test]
    fn win32_key_decoder_maps_all_keybindings_and_ignores_key_up() {
        let make_key = |down: bool, vk: u16, ch: u16, mods: u32| win::KeyEventRecord {
            b_key_down: i32::from(down),
            w_repeat_count: 1,
            w_virtual_key_code: vk,
            w_virtual_scan_code: 0,
            u_char: ch,
            dw_control_key_state: mods,
        };

        // Key-up events must be ignored
        assert_eq!(
            win::decode_key_event(&make_key(false, 0x51, u16::from(b'q'), 0)),
            None
        );

        // Quit bindings
        assert_eq!(
            win::decode_key_event(&make_key(true, 0x51, u16::from(b'q'), 0)),
            Some(Action::Quit)
        );
        assert_eq!(
            win::decode_key_event(&make_key(true, win::VK_ESCAPE, 0x1B, 0)),
            Some(Action::Quit)
        );
        assert_eq!(
            win::decode_key_event(&make_key(true, win::VK_C, 0x03, win::LEFT_CTRL_PRESSED)),
            Some(Action::Quit)
        );

        // Arrow and hjkl navigation
        assert_eq!(
            win::decode_key_event(&make_key(true, win::VK_LEFT, 0, 0)),
            Some(Action::MoveBytes(-1))
        );
        assert_eq!(
            win::decode_key_event(&make_key(true, win::VK_RIGHT, 0, 0)),
            Some(Action::MoveBytes(1))
        );
        assert_eq!(
            win::decode_key_event(&make_key(true, win::VK_UP, 0, 0)),
            Some(Action::MoveRows(-1))
        );
        assert_eq!(
            win::decode_key_event(&make_key(true, win::VK_DOWN, 0, 0)),
            Some(Action::MoveRows(1))
        );
        assert_eq!(
            win::decode_key_event(&make_key(true, 0x48, u16::from(b'h'), 0)),
            Some(Action::MoveBytes(-1))
        );
        assert_eq!(
            win::decode_key_event(&make_key(true, 0x4C, u16::from(b'l'), 0)),
            Some(Action::MoveBytes(1))
        );
        assert_eq!(
            win::decode_key_event(&make_key(true, 0x4B, u16::from(b'k'), 0)),
            Some(Action::MoveRows(-1))
        );
        assert_eq!(
            win::decode_key_event(&make_key(true, 0x4A, u16::from(b'j'), 0)),
            Some(Action::MoveRows(1))
        );

        // Page and file jumps
        assert_eq!(
            win::decode_key_event(&make_key(true, win::VK_PRIOR, 0, 0)),
            Some(Action::PageUp)
        );
        assert_eq!(
            win::decode_key_event(&make_key(true, win::VK_U, 0x15, win::LEFT_CTRL_PRESSED)),
            Some(Action::PageUp)
        );
        assert_eq!(
            win::decode_key_event(&make_key(true, win::VK_NEXT, 0, 0)),
            Some(Action::PageDown)
        );
        assert_eq!(
            win::decode_key_event(&make_key(true, win::VK_D, 0x04, win::RIGHT_CTRL_PRESSED)),
            Some(Action::PageDown)
        );
        assert_eq!(
            win::decode_key_event(&make_key(true, win::VK_HOME, 0, 0)),
            Some(Action::JumpStart)
        );
        assert_eq!(
            win::decode_key_event(&make_key(true, 0x47, u16::from(b'g'), 0)),
            Some(Action::JumpStart)
        );
        assert_eq!(
            win::decode_key_event(&make_key(true, 0x47, u16::from(b'G'), win::SHIFT_PRESSED)),
            Some(Action::JumpEnd)
        );
        assert_eq!(
            win::decode_key_event(&make_key(true, win::VK_END, 0, 0)),
            Some(Action::JumpEnd)
        );

        // Hunk jumps
        assert_eq!(
            win::decode_key_event(&make_key(true, win::VK_TAB, u16::from(b'\t'), 0)),
            Some(Action::NextHunk)
        );
        assert_eq!(
            win::decode_key_event(&make_key(true, win::VK_TAB, 0, win::SHIFT_PRESSED)),
            Some(Action::PrevHunk)
        );
        assert_eq!(
            win::decode_key_event(&make_key(true, 0x4E, u16::from(b'n'), 0)),
            Some(Action::NextHunk)
        );
        assert_eq!(
            win::decode_key_event(&make_key(true, 0x50, u16::from(b'p'), 0)),
            Some(Action::PrevHunk)
        );
    }
}
