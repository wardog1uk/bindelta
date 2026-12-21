use std::ffi::c_void;
use std::io::{self, Write};
use std::mem::zeroed;

use super::{Key, Terminal, TerminalEvent, query_terminal_size};

type Handle = *mut c_void;

const STD_INPUT_HANDLE: u32 = 0xFFFF_FFF6; // -10
const STD_OUTPUT_HANDLE: u32 = 0xFFFF_FFF5; // -11
const STD_ERROR_HANDLE: u32 = 0xFFFF_FFF4; // -12

const ENABLE_WINDOW_INPUT: u32 = 0x0008;
const ENABLE_EXTENDED_FLAGS: u32 = 0x0080;
const ENABLE_PROCESSED_OUTPUT: u32 = 0x0001;
const ENABLE_VIRTUAL_TERMINAL_PROCESSING: u32 = 0x0004;

const WAIT_OBJECT_0: u32 = 0x0000_0000;
const WAIT_TIMEOUT: u32 = 0x0000_0102;
const WAIT_FAILED: u32 = 0xFFFF_FFFF;

const KEY_EVENT: u16 = 0x0001;
const WINDOW_BUFFER_SIZE_EVENT: u16 = 0x0004;

const RIGHT_ALT_PRESSED: u32 = 0x0001;
const LEFT_ALT_PRESSED: u32 = 0x0002;
const RIGHT_CTRL_PRESSED: u32 = 0x0004;
const LEFT_CTRL_PRESSED: u32 = 0x0008;
const SHIFT_PRESSED: u32 = 0x0010;

const VK_TAB: u16 = 0x09;
const VK_ESCAPE: u16 = 0x1B;
const VK_PRIOR: u16 = 0x21;
const VK_NEXT: u16 = 0x22;
const VK_END: u16 = 0x23;
const VK_HOME: u16 = 0x24;
const VK_LEFT: u16 = 0x25;
const VK_UP: u16 = 0x26;
const VK_RIGHT: u16 = 0x27;
const VK_DOWN: u16 = 0x28;
const VK_C: u16 = 0x43;
const VK_D: u16 = 0x44;
const VK_U: u16 = 0x55;

const CP_UTF8: u32 = 65001;

const ERROR_BROKEN_PIPE: i32 = 109;
const ERROR_HANDLE_EOF: i32 = 38;

#[repr(C)]
#[derive(Clone, Copy)]
struct Coord {
    x: i16,
    y: i16,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct SmallRect {
    left: i16,
    top: i16,
    right: i16,
    bottom: i16,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct ConsoleScreenBufferInfo {
    dw_size: Coord,
    dw_cursor_position: Coord,
    w_attributes: u16,
    sr_window: SmallRect,
    dw_maximum_window_size: Coord,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct KeyEventRecord {
    b_key_down: i32,
    w_repeat_count: u16,
    w_virtual_key_code: u16,
    w_virtual_scan_code: u16,
    u_char: u16,
    dw_control_key_state: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct MouseEventRecord {
    dw_mouse_position: Coord,
    dw_button_state: u32,
    dw_control_key_state: u32,
    dw_event_flags: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct WindowBufferSizeRecord {
    dw_size: Coord,
}

#[repr(C)]
#[derive(Clone, Copy)]
union InputEvent {
    key_event: KeyEventRecord,
    mouse_event: MouseEventRecord,
    window_buffer_size_event: WindowBufferSizeRecord,
    menu_event: u32,
    focus_event: i32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct InputRecord {
    event_type: u16,
    event: InputEvent,
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetStdHandle(n_std_handle: u32) -> Handle;
    fn GetConsoleMode(h_console_handle: Handle, lp_mode: *mut u32) -> i32;
    fn SetConsoleMode(h_console_handle: Handle, dw_mode: u32) -> i32;
    fn GetConsoleScreenBufferInfo(
        h_console_output: Handle,
        lp_console_screen_buffer_info: *mut ConsoleScreenBufferInfo,
    ) -> i32;
    fn WaitForSingleObject(h_handle: Handle, dw_milliseconds: u32) -> u32;
    fn ReadConsoleInputW(
        h_console_input: Handle,
        lp_buffer: *mut InputRecord,
        n_length: u32,
        lp_number_of_events_read: *mut u32,
    ) -> i32;
    fn GetConsoleOutputCP() -> u32;
    fn SetConsoleOutputCP(w_code_page_id: u32) -> i32;
}

fn is_valid_handle(h: Handle) -> bool {
    !h.is_null() && h != std::ptr::without_provenance_mut(usize::MAX)
}

fn std_handle(kind: u32) -> io::Result<Handle> {
    // SAFETY: `GetStdHandle` is safe to call with standard handle constants.
    let handle = unsafe { GetStdHandle(kind) };
    if is_valid_handle(handle) {
        Ok(handle)
    } else {
        Err(io::Error::last_os_error())
    }
}

fn get_console_mode(handle: Handle) -> io::Result<u32> {
    let mut mode = 0u32;
    // SAFETY: `handle` is a valid Win32 handle and `mode` is writable.
    if unsafe { GetConsoleMode(handle, &mut mode) } != 0 {
        Ok(mode)
    } else {
        Err(io::Error::last_os_error())
    }
}

fn set_console_mode(handle: Handle, mode: u32) -> io::Result<()> {
    // SAFETY: `handle` is a valid Win32 console handle.
    if unsafe { SetConsoleMode(handle, mode) } != 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

/// Query terminal `(columns, rows)` via `GetConsoleScreenBufferInfo`.
pub(super) fn query_os_size() -> Option<(usize, usize)> {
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

fn decode_key_event(key: &KeyEventRecord) -> Option<Key> {
    if key.b_key_down == 0 {
        return None;
    }

    let ctrl = (key.dw_control_key_state & (LEFT_CTRL_PRESSED | RIGHT_CTRL_PRESSED)) != 0;
    let alt = (key.dw_control_key_state & (LEFT_ALT_PRESSED | RIGHT_ALT_PRESSED)) != 0;
    let shift = (key.dw_control_key_state & SHIFT_PRESSED) != 0;

    match key.u_char {
        0x03 => return Some(Key::Ctrl('c')),
        0x15 => return Some(Key::Ctrl('u')),
        0x04 => return Some(Key::Ctrl('d')),
        _ => {}
    }

    if ctrl && !alt {
        return match key.w_virtual_key_code {
            VK_C => Some(Key::Ctrl('c')),
            VK_U => Some(Key::Ctrl('u')),
            VK_D => Some(Key::Ctrl('d')),
            _ => None,
        };
    }

    match key.w_virtual_key_code {
        VK_ESCAPE => return Some(Key::Escape),
        VK_LEFT => return Some(Key::Left),
        VK_RIGHT => return Some(Key::Right),
        VK_UP => return Some(Key::Up),
        VK_DOWN => return Some(Key::Down),
        VK_PRIOR => return Some(Key::PageUp),
        VK_NEXT => return Some(Key::PageDown),
        VK_HOME => return Some(Key::Home),
        VK_END => return Some(Key::End),
        VK_TAB => {
            return Some(if shift { Key::BackTab } else { Key::Tab });
        }
        _ => {}
    }

    if alt {
        return None;
    }

    match char::from_u32(u32::from(key.u_char)) {
        Some('\x1b') => Some(Key::Escape),
        Some('\t') => Some(Key::Tab),
        Some(c) if !c.is_control() => Some(Key::Char(c)),
        _ => None,
    }
}

/// Windows **Terminal** adapter managing Win32 console modes, UTF-8 code page, and console input.
pub(super) struct OsTerminal {
    stdin_handle: Handle,
    stdout_handle: Handle,
    saved_in_mode: u32,
    saved_out_mode: u32,
    saved_output_cp: Option<u32>,
    stdout: io::Stdout,
    last_size: (usize, usize),
}

impl OsTerminal {
    /// Enable Win32 VT output, UTF-8 code page, and raw console input (without ANSI screen sequences).
    pub(super) fn open() -> io::Result<Self> {
        let stdin_handle = std_handle(STD_INPUT_HANDLE)?;
        let stdout_handle = std_handle(STD_OUTPUT_HANDLE)?;
        let saved_in_mode = get_console_mode(stdin_handle)?;
        let saved_out_mode = get_console_mode(stdout_handle)?;

        // SAFETY: `GetConsoleOutputCP` and `SetConsoleOutputCP` have no pointer preconditions.
        let prev_cp = unsafe { GetConsoleOutputCP() };
        let saved_output_cp = if prev_cp != 0 && prev_cp != CP_UTF8 {
            if unsafe { SetConsoleOutputCP(CP_UTF8) } != 0 {
                Some(prev_cp)
            } else {
                None
            }
        } else {
            None
        };

        // Construct RAII guard before mutating console modes so partial failure rolls back cleanly.
        let terminal = Self {
            stdin_handle,
            stdout_handle,
            saved_in_mode,
            saved_out_mode,
            saved_output_cp,
            stdout: io::stdout(),
            last_size: query_terminal_size(),
        };

        let out_mode =
            saved_out_mode | ENABLE_PROCESSED_OUTPUT | ENABLE_VIRTUAL_TERMINAL_PROCESSING;
        set_console_mode(stdout_handle, out_mode)?;

        let in_mode = ENABLE_WINDOW_INPUT | ENABLE_EXTENDED_FLAGS;
        set_console_mode(stdin_handle, in_mode)?;

        Ok(terminal)
    }
}

impl Drop for OsTerminal {
    fn drop(&mut self) {
        let _ = set_console_mode(self.stdin_handle, self.saved_in_mode);
        let _ = set_console_mode(self.stdout_handle, self.saved_out_mode);
        if let Some(cp) = self.saved_output_cp {
            // SAFETY: restores the previous console output code page.
            unsafe {
                let _ = SetConsoleOutputCP(cp);
            }
        }
    }
}

impl Terminal for OsTerminal {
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
            // SAFETY: `stdin_handle` is a valid console input handle.
            match unsafe { WaitForSingleObject(self.stdin_handle, 100) } {
                WAIT_TIMEOUT => {
                    let next = query_terminal_size();
                    if next != self.last_size {
                        self.last_size = next;
                        events.push(TerminalEvent::Resize(next.0, next.1));
                        return Ok(());
                    }
                    continue;
                }
                WAIT_OBJECT_0 => {}
                WAIT_FAILED => return Err(io::Error::last_os_error()),
                _ => continue,
            }

            // SAFETY: `InputRecord` is a plain C struct/union safe to zero-initialize.
            let mut records: [InputRecord; 16] = unsafe { zeroed() };
            let mut read_count = 0u32;
            // SAFETY: `records` has capacity 16 and `read_count` is a valid out-pointer.
            let ok = unsafe {
                ReadConsoleInputW(
                    self.stdin_handle,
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
                    events.push(TerminalEvent::Eof);
                    return Ok(());
                }
                return Err(err);
            }

            for record in &records[..(read_count as usize).min(records.len())] {
                match record.event_type {
                    KEY_EVENT => {
                        // SAFETY: `event_type == KEY_EVENT` selects the `key_event` union field.
                        let key = unsafe { record.event.key_event };
                        if let Some(decoded) = decode_key_event(&key) {
                            let repeats = usize::from(key.w_repeat_count.clamp(1, 64));
                            for _ in 0..repeats {
                                events.push(TerminalEvent::Key(decoded));
                            }
                        }
                    }
                    WINDOW_BUFFER_SIZE_EVENT => {
                        let next = query_terminal_size();
                        if next != self.last_size {
                            self.last_size = next;
                            events.push(TerminalEvent::Resize(next.0, next.1));
                        }
                    }
                    _ => {}
                }
            }

            if !events.is_empty() {
                return Ok(());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn win32_console_struct_layouts_match_abi() {
        use std::mem::size_of;

        assert_eq!(size_of::<Coord>(), 4);
        assert_eq!(size_of::<SmallRect>(), 8);
        assert_eq!(size_of::<ConsoleScreenBufferInfo>(), 22);
        assert_eq!(size_of::<KeyEventRecord>(), 16);
        assert_eq!(size_of::<MouseEventRecord>(), 16);
        assert_eq!(size_of::<InputRecord>(), 20);
    }

    #[test]
    fn win32_key_decoder_normalizes_keys_and_ignores_key_up_and_alt() {
        let make_key = |down: bool, vk: u16, ch: u16, mods: u32| KeyEventRecord {
            b_key_down: i32::from(down),
            w_repeat_count: 1,
            w_virtual_key_code: vk,
            w_virtual_scan_code: 0,
            u_char: ch,
            dw_control_key_state: mods,
        };

        assert_eq!(
            decode_key_event(&make_key(false, 0x51, u16::from(b'q'), 0)),
            None
        );
        assert_eq!(
            decode_key_event(&make_key(true, 0x51, u16::from(b'q'), LEFT_ALT_PRESSED)),
            None
        );

        assert_eq!(
            decode_key_event(&make_key(true, 0x51, u16::from(b'q'), 0)),
            Some(Key::Char('q'))
        );
        assert_eq!(
            decode_key_event(&make_key(true, VK_ESCAPE, 0x1B, 0)),
            Some(Key::Escape)
        );
        assert_eq!(
            decode_key_event(&make_key(true, VK_C, 0x03, LEFT_CTRL_PRESSED)),
            Some(Key::Ctrl('c'))
        );
        assert_eq!(
            decode_key_event(&make_key(true, VK_U, 0x15, LEFT_CTRL_PRESSED)),
            Some(Key::Ctrl('u'))
        );
        assert_eq!(
            decode_key_event(&make_key(true, VK_D, 0x04, RIGHT_CTRL_PRESSED)),
            Some(Key::Ctrl('d'))
        );

        assert_eq!(
            decode_key_event(&make_key(true, VK_LEFT, 0, 0)),
            Some(Key::Left)
        );
        assert_eq!(
            decode_key_event(&make_key(true, VK_RIGHT, 0, 0)),
            Some(Key::Right)
        );
        assert_eq!(
            decode_key_event(&make_key(true, VK_UP, 0, 0)),
            Some(Key::Up)
        );
        assert_eq!(
            decode_key_event(&make_key(true, VK_DOWN, 0, 0)),
            Some(Key::Down)
        );
        assert_eq!(
            decode_key_event(&make_key(true, VK_PRIOR, 0, 0)),
            Some(Key::PageUp)
        );
        assert_eq!(
            decode_key_event(&make_key(true, VK_NEXT, 0, 0)),
            Some(Key::PageDown)
        );
        assert_eq!(
            decode_key_event(&make_key(true, VK_HOME, 0, 0)),
            Some(Key::Home)
        );
        assert_eq!(
            decode_key_event(&make_key(true, VK_END, 0, 0)),
            Some(Key::End)
        );

        assert_eq!(
            decode_key_event(&make_key(true, VK_TAB, u16::from(b'\t'), 0)),
            Some(Key::Tab)
        );
        assert_eq!(
            decode_key_event(&make_key(true, VK_TAB, 0, SHIFT_PRESSED)),
            Some(Key::BackTab)
        );
        assert_eq!(
            decode_key_event(&make_key(true, 0x47, u16::from(b'G'), SHIFT_PRESSED)),
            Some(Key::Char('G'))
        );
    }
}
