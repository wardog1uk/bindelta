use std::cmp::Ordering;
use std::ffi::c_void;
use std::io;
use std::mem::zeroed;

use super::{Key, MouseEvent, OsEvent, decode_ctrl_byte};

type Handle = *mut c_void;

const STD_INPUT_HANDLE: u32 = 0xFFFF_FFF6; // -10
const STD_OUTPUT_HANDLE: u32 = 0xFFFF_FFF5; // -11
const STD_ERROR_HANDLE: u32 = 0xFFFF_FFF4; // -12

const ENABLE_WINDOW_INPUT: u32 = 0x0008;
const ENABLE_MOUSE_INPUT: u32 = 0x0010;
const ENABLE_EXTENDED_FLAGS: u32 = 0x0080;
const ENABLE_PROCESSED_OUTPUT: u32 = 0x0001;
const ENABLE_VIRTUAL_TERMINAL_PROCESSING: u32 = 0x0004;

const WAIT_OBJECT_0: u32 = 0x0000_0000;
const WAIT_TIMEOUT: u32 = 0x0000_0102;
const WAIT_FAILED: u32 = 0xFFFF_FFFF;

const KEY_EVENT: u16 = 0x0001;
const MOUSE_EVENT: u16 = 0x0002;
const WINDOW_BUFFER_SIZE_EVENT: u16 = 0x0004;

const FROM_LEFT_1ST_BUTTON_PRESSED: u32 = 0x0001;
const DOUBLE_CLICK: u32 = 0x0002;
const MOUSE_WHEELED: u32 = 0x0004;

const RIGHT_ALT_PRESSED: u32 = 0x0001;
const LEFT_ALT_PRESSED: u32 = 0x0002;
const RIGHT_CTRL_PRESSED: u32 = 0x0004;
const LEFT_CTRL_PRESSED: u32 = 0x0008;
const SHIFT_PRESSED: u32 = 0x0010;

const VK_BACK: u16 = 0x08;
const VK_TAB: u16 = 0x09;
const VK_RETURN: u16 = 0x0D;
const VK_ESCAPE: u16 = 0x1B;
const VK_PRIOR: u16 = 0x21;
const VK_NEXT: u16 = 0x22;
const VK_END: u16 = 0x23;
const VK_HOME: u16 = 0x24;
const VK_LEFT: u16 = 0x25;
const VK_UP: u16 = 0x26;
const VK_RIGHT: u16 = 0x27;
const VK_DOWN: u16 = 0x28;
const VK_DELETE: u16 = 0x2E;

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

/// Query the visible console window origin `(left, top)` for translating buffer mouse coordinates.
fn query_window_origin(stdout_handle: Handle) -> (i16, i16) {
    // SAFETY: `ConsoleScreenBufferInfo` is a plain C struct safe to zero-initialize.
    let mut info: ConsoleScreenBufferInfo = unsafe { zeroed() };
    // SAFETY: `stdout_handle` is a valid console output handle and `info` is initialized.
    if unsafe { GetConsoleScreenBufferInfo(stdout_handle, &mut info) } != 0 {
        (info.sr_window.left, info.sr_window.top)
    } else {
        (0, 0)
    }
}

fn decode_mouse_event(
    mouse: &MouseEventRecord,
    origin: (i16, i16),
    prev_buttons: &mut u32,
) -> Option<MouseEvent> {
    let col = i32::from(mouse.dw_mouse_position.x) - i32::from(origin.0);
    let row = i32::from(mouse.dw_mouse_position.y) - i32::from(origin.1);
    let coords = usize::try_from(col).ok().zip(usize::try_from(row).ok());

    if mouse.dw_event_flags == MOUSE_WHEELED {
        let (col, row) = coords?;
        let delta = (mouse.dw_button_state >> 16) as i16;
        return match delta.cmp(&0) {
            Ordering::Greater => Some(MouseEvent::ScrollUp { col, row }),
            Ordering::Less => Some(MouseEvent::ScrollDown { col, row }),
            Ordering::Equal => None,
        };
    }

    let prev = *prev_buttons;
    *prev_buttons = mouse.dw_button_state;

    if mouse.dw_event_flags == 0 || mouse.dw_event_flags == DOUBLE_CLICK {
        let left_now = (mouse.dw_button_state & FROM_LEFT_1ST_BUTTON_PRESSED) != 0;
        let left_was = (prev & FROM_LEFT_1ST_BUTTON_PRESSED) != 0;
        if left_now && !left_was {
            let (col, row) = coords?;
            return Some(MouseEvent::LeftDown { col, row });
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

    if let Ok(byte) = u8::try_from(key.u_char)
        && let Some(ctrl_key) = decode_ctrl_byte(byte)
    {
        return Some(ctrl_key);
    }

    if ctrl && !alt {
        return match key.w_virtual_key_code {
            vk @ 0x41..=0x5A => Some(Key::Ctrl((b'a' + (vk - 0x41) as u8) as char)),
            _ => None,
        };
    }

    match key.w_virtual_key_code {
        VK_ESCAPE => return Some(Key::Escape),
        VK_RETURN => return Some(Key::Enter),
        VK_BACK => return Some(Key::Backspace),
        VK_DELETE => return Some(Key::Delete),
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
        Some('\r' | '\n') => Some(Key::Enter),
        Some('\x08' | '\x7f') => Some(Key::Backspace),
        Some(c) if !c.is_control() => Some(Key::Char(c)),
        _ => None,
    }
}

/// Windows input primitive managing Win32 console modes, UTF-8 code page, and console input.
pub(super) struct OsInput {
    stdin_handle: Handle,
    stdout_handle: Handle,
    saved_in_mode: u32,
    saved_out_mode: u32,
    saved_output_cp: Option<u32>,
    prev_mouse_buttons: u32,
}

impl OsInput {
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
        let input = Self {
            stdin_handle,
            stdout_handle,
            saved_in_mode,
            saved_out_mode,
            saved_output_cp,
            prev_mouse_buttons: 0,
        };

        let out_mode =
            saved_out_mode | ENABLE_PROCESSED_OUTPUT | ENABLE_VIRTUAL_TERMINAL_PROCESSING;
        set_console_mode(stdout_handle, out_mode)?;

        let in_mode = ENABLE_WINDOW_INPUT | ENABLE_MOUSE_INPUT | ENABLE_EXTENDED_FLAGS;
        set_console_mode(stdin_handle, in_mode)?;

        Ok(input)
    }

    pub(super) fn poll_events(&mut self, out: &mut Vec<OsEvent>) -> io::Result<()> {
        out.clear();

        loop {
            // SAFETY: `stdin_handle` is a valid console input handle.
            match unsafe { WaitForSingleObject(self.stdin_handle, 100) } {
                WAIT_TIMEOUT => {
                    out.push(OsEvent::CheckResize);
                    return Ok(());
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
                    out.push(OsEvent::Eof);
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
                                out.push(OsEvent::Key(decoded));
                            }
                        }
                    }
                    MOUSE_EVENT => {
                        // SAFETY: `event_type == MOUSE_EVENT` selects the `mouse_event` union field.
                        let mouse = unsafe { record.event.mouse_event };
                        let origin = query_window_origin(self.stdout_handle);
                        if let Some(decoded) =
                            decode_mouse_event(&mouse, origin, &mut self.prev_mouse_buttons)
                        {
                            out.push(OsEvent::Mouse(decoded));
                        }
                    }
                    WINDOW_BUFFER_SIZE_EVENT => {
                        out.push(OsEvent::CheckResize);
                    }
                    _ => {}
                }
            }

            if !out.is_empty() {
                return Ok(());
            }
        }
    }
}

impl Drop for OsInput {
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
            decode_key_event(&make_key(true, u16::from(b'C'), 0x03, LEFT_CTRL_PRESSED)),
            Some(Key::Ctrl('c'))
        );
        assert_eq!(
            decode_key_event(&make_key(true, u16::from(b'U'), 0x15, LEFT_CTRL_PRESSED)),
            Some(Key::Ctrl('u'))
        );
        assert_eq!(
            decode_key_event(&make_key(true, u16::from(b'D'), 0x04, RIGHT_CTRL_PRESSED)),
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
        assert_eq!(
            decode_key_event(&make_key(true, VK_RETURN, 0x0D, 0)),
            Some(Key::Enter)
        );
        assert_eq!(
            decode_key_event(&make_key(true, VK_BACK, 0x08, 0)),
            Some(Key::Backspace)
        );
        assert_eq!(
            decode_key_event(&make_key(true, VK_DELETE, 0, 0)),
            Some(Key::Delete)
        );
        assert_eq!(
            decode_key_event(&make_key(true, u16::from(b'F'), 0x06, LEFT_CTRL_PRESSED)),
            Some(Key::Ctrl('f'))
        );
        assert_eq!(
            decode_key_event(&make_key(true, u16::from(b'G'), 0x07, LEFT_CTRL_PRESSED)),
            Some(Key::Ctrl('g'))
        );
        assert_eq!(
            decode_key_event(&make_key(true, u16::from(b'N'), 0x0E, LEFT_CTRL_PRESSED)),
            Some(Key::Ctrl('n'))
        );
        assert_eq!(
            decode_key_event(&make_key(true, u16::from(b'P'), 0x10, LEFT_CTRL_PRESSED)),
            Some(Key::Ctrl('p'))
        );
        assert_eq!(
            decode_key_event(&make_key(true, u16::from(b'X'), 0x18, LEFT_CTRL_PRESSED)),
            Some(Key::Ctrl('x'))
        );
    }

    #[test]
    fn win32_key_decoder_generalizes_ctrl_a_through_z_and_preserves_special_keys() {
        let make_key = |vk: u16, ch: u16, mods: u32| KeyEventRecord {
            b_key_down: 1,
            w_repeat_count: 1,
            w_virtual_key_code: vk,
            w_virtual_scan_code: 0,
            u_char: ch,
            dw_control_key_state: mods,
        };

        // Representative previously-unlisted Ctrl letters via control char and via VK code.
        assert_eq!(
            decode_key_event(&make_key(0, 0x01, 0)),
            Some(Key::Ctrl('a'))
        );
        assert_eq!(
            decode_key_event(&make_key(0, 0x0B, 0)),
            Some(Key::Ctrl('k'))
        );
        assert_eq!(
            decode_key_event(&make_key(0, 0x1A, 0)),
            Some(Key::Ctrl('z'))
        );
        assert_eq!(
            decode_key_event(&make_key(u16::from(b'A'), 0, LEFT_CTRL_PRESSED)),
            Some(Key::Ctrl('a'))
        );
        assert_eq!(
            decode_key_event(&make_key(u16::from(b'K'), 0, RIGHT_CTRL_PRESSED)),
            Some(Key::Ctrl('k'))
        );
        assert_eq!(
            decode_key_event(&make_key(u16::from(b'Z'), 0, LEFT_CTRL_PRESSED)),
            Some(Key::Ctrl('z'))
        );

        // Full 0x01..=0x1A control-char range preserves Backspace/Tab/Enter.
        for byte in 0x01..=0x1Au8 {
            let expected = match byte {
                0x08 => Key::Backspace,
                0x09 => Key::Tab,
                0x0A | 0x0D => Key::Enter,
                _ => Key::Ctrl((b'a' + (byte - 1)) as char),
            };
            assert_eq!(
                decode_key_event(&make_key(0, u16::from(byte), 0)),
                Some(expected),
                "u_char 0x{byte:02X}"
            );
        }

        // Full 0x41..=0x5A virtual-key range with Ctrl (and without Alt) decodes Ctrl+A..Z.
        for vk in 0x41..=0x5Au16 {
            let expected = Key::Ctrl((b'a' + (vk - 0x41) as u8) as char);
            assert_eq!(
                decode_key_event(&make_key(vk, 0, LEFT_CTRL_PRESSED)),
                Some(expected),
                "vk 0x{vk:02X}"
            );
        }

        // Ctrl+Alt+letter (e.g. AltGr) and Ctrl+non-letter are ignored; non-ASCII UTF-16 is not truncated.
        assert_eq!(
            decode_key_event(&make_key(
                u16::from(b'A'),
                0,
                LEFT_CTRL_PRESSED | LEFT_ALT_PRESSED
            )),
            None
        );
        assert_eq!(
            decode_key_event(&make_key(VK_BACK, 0x7F, LEFT_CTRL_PRESSED)),
            None
        );
        assert_eq!(
            decode_key_event(&make_key(0, 0x0101, 0)),
            Some(Key::Char('\u{0101}'))
        );
    }

    #[test]
    fn win32_mouse_decoder_handles_clicks_double_clicks_wheel_and_origin() {
        const MOUSE_MOVED: u32 = 0x0001;
        const RIGHTMOST_BUTTON_PRESSED: u32 = 0x0002;

        let make_mouse = |x: i16, y: i16, buttons: u32, flags: u32| MouseEventRecord {
            dw_mouse_position: Coord { x, y },
            dw_button_state: buttons,
            dw_control_key_state: 0,
            dw_event_flags: flags,
        };

        let mut prev = 0u32;

        // Left press triggers LeftDown; pressing right while left is held does not re-trigger.
        assert_eq!(
            decode_mouse_event(
                &make_mouse(12, 7, FROM_LEFT_1ST_BUTTON_PRESSED, 0),
                (0, 0),
                &mut prev
            ),
            Some(MouseEvent::LeftDown { col: 12, row: 7 })
        );
        assert_eq!(
            decode_mouse_event(
                &make_mouse(
                    12,
                    7,
                    FROM_LEFT_1ST_BUTTON_PRESSED | RIGHTMOST_BUTTON_PRESSED,
                    0
                ),
                (0, 0),
                &mut prev
            ),
            None
        );
        // Dragging while held is ignored.
        assert_eq!(
            decode_mouse_event(
                &make_mouse(15, 7, FROM_LEFT_1ST_BUTTON_PRESSED, MOUSE_MOVED),
                (0, 0),
                &mut prev
            ),
            None
        );
        // Release resets button state without emitting an event.
        assert_eq!(
            decode_mouse_event(&make_mouse(15, 7, 0, 0), (0, 0), &mut prev),
            None
        );
        // Double click after release registers cleanly, subtracting window origin.
        assert_eq!(
            decode_mouse_event(
                &make_mouse(20, 10, FROM_LEFT_1ST_BUTTON_PRESSED, DOUBLE_CLICK),
                (5, 3),
                &mut prev
            ),
            Some(MouseEvent::LeftDown { col: 15, row: 7 })
        );
        assert_eq!(
            decode_mouse_event(&make_mouse(20, 10, 0, 0), (5, 3), &mut prev),
            None
        );

        // Vertical scroll wheel up/down does not corrupt button tracking.
        let wheel_up = u32::from(120i16 as u16) << 16;
        let wheel_down = u32::from((-120i16) as u16) << 16;
        assert_eq!(
            decode_mouse_event(
                &make_mouse(10, 6, wheel_up, MOUSE_WHEELED),
                (0, 0),
                &mut prev
            ),
            Some(MouseEvent::ScrollUp { col: 10, row: 6 })
        );
        assert_eq!(
            decode_mouse_event(
                &make_mouse(10, 6, wheel_down, MOUSE_WHEELED),
                (0, 0),
                &mut prev
            ),
            Some(MouseEvent::ScrollDown { col: 10, row: 6 })
        );

        // Coordinates above/left of window origin are ignored safely.
        assert_eq!(
            decode_mouse_event(
                &make_mouse(2, 1, FROM_LEFT_1ST_BUTTON_PRESSED, 0),
                (5, 3),
                &mut prev
            ),
            None
        );
    }
}
