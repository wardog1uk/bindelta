use std::io::{self, Read};
use std::process::{Command, Stdio};

use super::{Key, MouseEvent, OsEvent, decode_ctrl_byte};

mod sys {
    use std::ffi::{c_int, c_short, c_ushort};
    use std::io;
    use std::sync::atomic::{AtomicBool, Ordering};

    #[cfg(any(
        target_os = "macos",
        target_os = "ios",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd",
        target_os = "dragonfly",
        target_os = "android",
    ))]
    type Nfds = std::ffi::c_uint;
    #[cfg(not(any(
        target_os = "macos",
        target_os = "ios",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd",
        target_os = "dragonfly",
        target_os = "android",
    )))]
    type Nfds = std::ffi::c_ulong;

    #[cfg(any(
        all(target_os = "linux", target_env = "musl"),
        target_os = "android",
        target_os = "solaris",
        target_os = "illumos",
    ))]
    type IoctlRequest = c_int;
    #[cfg(not(any(
        all(target_os = "linux", target_env = "musl"),
        target_os = "android",
        target_os = "solaris",
        target_os = "illumos",
    )))]
    type IoctlRequest = std::ffi::c_ulong;

    pub const STDIN_FILENO: c_int = 0;
    pub const STDOUT_FILENO: c_int = 1;
    pub const SIG_ERR: usize = usize::MAX;

    pub const POLLIN: c_short = 0x0001;
    #[cfg(target_os = "aix")]
    pub const POLLERR: c_short = 0x4000;
    #[cfg(not(target_os = "aix"))]
    pub const POLLERR: c_short = 0x0008;
    #[cfg(target_os = "aix")]
    pub const POLLHUP: c_short = 0x2000;
    #[cfg(not(target_os = "aix"))]
    pub const POLLHUP: c_short = 0x0010;
    #[cfg(target_os = "aix")]
    pub const POLLNVAL: c_short = 0x8000u16 as c_short;
    #[cfg(not(target_os = "aix"))]
    pub const POLLNVAL: c_short = 0x0020;

    #[cfg(any(
        all(
            any(target_os = "linux", target_os = "android"),
            not(any(target_arch = "mips", target_arch = "mips64"))
        ),
        target_os = "macos",
        target_os = "ios",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd",
        target_os = "dragonfly",
        target_os = "aix",
    ))]
    pub const SIGWINCH: Option<c_int> = Some(28);
    #[cfg(any(
        all(
            any(target_os = "linux", target_os = "android"),
            any(target_arch = "mips", target_arch = "mips64")
        ),
        target_os = "solaris",
        target_os = "illumos",
    ))]
    pub const SIGWINCH: Option<c_int> = Some(20);
    #[cfg(not(any(
        target_os = "linux",
        target_os = "android",
        target_os = "macos",
        target_os = "ios",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd",
        target_os = "dragonfly",
        target_os = "aix",
        target_os = "solaris",
        target_os = "illumos",
    )))]
    pub const SIGWINCH: Option<c_int> = None;

    #[cfg(all(
        any(target_os = "linux", target_os = "android"),
        not(any(
            target_arch = "mips",
            target_arch = "mips64",
            target_arch = "powerpc",
            target_arch = "powerpc64",
            target_arch = "sparc",
            target_arch = "sparc64",
        ))
    ))]
    pub const TIOCGWINSZ: Option<IoctlRequest> = Some(0x5413);
    #[cfg(any(
        all(
            any(target_os = "linux", target_os = "android"),
            any(
                target_arch = "mips",
                target_arch = "mips64",
                target_arch = "powerpc",
                target_arch = "powerpc64",
                target_arch = "sparc",
                target_arch = "sparc64",
            )
        ),
        target_os = "macos",
        target_os = "ios",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd",
        target_os = "dragonfly",
    ))]
    pub const TIOCGWINSZ: Option<IoctlRequest> = Some(0x4008_7468);
    #[cfg(any(target_os = "solaris", target_os = "illumos"))]
    pub const TIOCGWINSZ: Option<IoctlRequest> = Some(0x5468);
    #[cfg(not(any(
        target_os = "linux",
        target_os = "android",
        target_os = "macos",
        target_os = "ios",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd",
        target_os = "dragonfly",
        target_os = "solaris",
        target_os = "illumos",
    )))]
    pub const TIOCGWINSZ: Option<IoctlRequest> = None;

    pub const POLL_TIMEOUT_MS: c_int = if TIOCGWINSZ.is_some() { 100 } else { 250 };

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
        pub fn poll(fds: *mut PollFd, nfds: Nfds, timeout: c_int) -> c_int;
        pub fn ioctl(fd: c_int, request: IoctlRequest, ...) -> c_int;
    }

    static RESIZED: AtomicBool = AtomicBool::new(false);

    extern "C" fn handle_sigwinch(_sig: c_int) {
        RESIZED.store(true, Ordering::Release);
    }

    pub struct SigwinchGuard {
        installed: Option<(c_int, usize)>,
    }

    impl SigwinchGuard {
        pub fn install() -> Self {
            RESIZED.store(false, Ordering::Release);
            let installed = SIGWINCH.and_then(|sig| {
                let handler = handle_sigwinch as *const () as usize;
                // SAFETY: `handle_sigwinch` is async-signal-safe (only performs an atomic store).
                let prev = unsafe { signal(sig, handler) };
                (prev != SIG_ERR).then_some((sig, prev))
            });
            Self { installed }
        }
    }

    impl Drop for SigwinchGuard {
        fn drop(&mut self) {
            if let Some((sig, prev_handler)) = self.installed {
                // SAFETY: restores the exact handler returned by `signal`.
                unsafe {
                    let _ = signal(sig, prev_handler);
                }
            }
        }
    }

    pub fn take_resized() -> bool {
        RESIZED.swap(false, Ordering::AcqRel)
    }

    pub fn query_winsize() -> Option<(usize, usize)> {
        let request = TIOCGWINSZ?;
        for fd in [STDOUT_FILENO, STDIN_FILENO] {
            let mut ws = Winsize {
                ws_row: 0,
                ws_col: 0,
                ws_xpixel: 0,
                ws_ypixel: 0,
            };
            // SAFETY: `TIOCGWINSZ` writes a `Winsize` struct into `&mut ws`.
            let rc = unsafe { ioctl(fd, request, &mut ws) };
            if rc == 0 && ws.ws_col > 0 && ws.ws_row > 0 {
                return Some((usize::from(ws.ws_col), usize::from(ws.ws_row)));
            }
        }
        None
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum WaitEvent {
        Input,
        Resized,
        Timeout,
        Eof,
    }

    pub fn wait_for_fd(fd: c_int, timeout_ms: c_int) -> io::Result<WaitEvent> {
        if take_resized() {
            return Ok(WaitEvent::Resized);
        }

        let mut pfd = PollFd {
            fd,
            events: POLLIN,
            revents: 0,
        };
        // SAFETY: `pfd` points to a single valid `PollFd` entry.
        let rc = unsafe { poll(&mut pfd, 1, timeout_ms) };
        if rc < 0 {
            let err = io::Error::last_os_error();
            if err.kind() == io::ErrorKind::Interrupted {
                let _ = take_resized();
                return Ok(WaitEvent::Resized);
            }
            return Err(err);
        }
        if take_resized() {
            return Ok(WaitEvent::Resized);
        }
        if rc == 0 {
            return Ok(WaitEvent::Timeout);
        }
        if (pfd.revents & POLLIN) != 0 {
            return Ok(WaitEvent::Input);
        }
        if (pfd.revents & (POLLHUP | POLLERR | POLLNVAL)) != 0 {
            return Ok(WaitEvent::Eof);
        }
        Ok(WaitEvent::Timeout)
    }

    pub fn wait_for_event(timeout_ms: c_int) -> io::Result<WaitEvent> {
        wait_for_fd(STDIN_FILENO, timeout_ms)
    }
}

/// Query terminal `(columns, rows)` via `ioctl(TIOCGWINSZ)` when available or `stty size` fallback.
pub(super) fn query_os_size() -> Option<(usize, usize)> {
    if let Some(size) = sys::query_winsize() {
        return Some(size);
    }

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
            return Some((cols, rows));
        }
    }

    None
}

/// Unix input primitive managing `stty` raw mode, `poll`/`SIGWINCH` wakeup, and VT input decoding.
pub(super) struct OsInput {
    saved_stty: Option<String>,
    _sigwinch: sys::SigwinchGuard,
    stdin: io::Stdin,
    pending: Vec<u8>,
}

impl OsInput {
    /// Switch stdin into raw mode (without emitting ANSI screen sequences).
    pub(super) fn open() -> io::Result<Self> {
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

        let sigwinch = sys::SigwinchGuard::install();

        Ok(Self {
            saved_stty: saved,
            _sigwinch: sigwinch,
            stdin: io::stdin(),
            pending: Vec::with_capacity(64),
        })
    }

    pub(super) fn poll_events(&mut self, out: &mut Vec<OsEvent>) -> io::Result<()> {
        out.clear();

        loop {
            match sys::wait_for_event(sys::POLL_TIMEOUT_MS)? {
                sys::WaitEvent::Resized | sys::WaitEvent::Timeout => {
                    out.push(OsEvent::CheckResize);
                    return Ok(());
                }
                sys::WaitEvent::Eof => {
                    out.push(OsEvent::Eof);
                    return Ok(());
                }
                sys::WaitEvent::Input => {
                    self.read_stdin_batch(out)?;
                    if !out.is_empty() {
                        return Ok(());
                    }
                }
            }
        }
    }

    fn read_stdin_batch(&mut self, out: &mut Vec<OsEvent>) -> io::Result<()> {
        let mut buf = [0u8; 256];
        loop {
            match self.stdin.read(&mut buf) {
                Ok(0) => {
                    self.pending.clear();
                    out.push(OsEvent::Eof);
                    return Ok(());
                }
                Ok(n) => {
                    self.pending.extend_from_slice(&buf[..n]);
                    let consumed = decode_vt_stream(&self.pending, out);
                    self.pending.drain(..consumed);
                    // Discard runaway malformed escape sequences that never terminate.
                    if self.pending.len() > 32 {
                        self.pending.clear();
                    }
                    return Ok(());
                }
                Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
                Err(err) => return Err(err),
            }
        }
    }
}

impl Drop for OsInput {
    fn drop(&mut self) {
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
    }
}

/// Decode all complete VT key and mouse sequences from `buf`, returning the
/// number of leading bytes consumed (leaving any trailing partial CSI/X10/SS3 sequence).
fn decode_vt_stream(buf: &[u8], out: &mut Vec<OsEvent>) -> usize {
    let mut i = 0usize;
    while i < buf.len() {
        match buf[i] {
            0x1B => {
                if i + 1 == buf.len() {
                    out.push(OsEvent::Key(Key::Escape));
                    i += 1;
                } else if buf[i + 1] == b'[' {
                    if i + 2 == buf.len() {
                        break;
                    }
                    if buf[i + 2] == b'M' {
                        // Legacy X10/normal mouse report: ESC [ M <cb> <cx> <cy>
                        if i + 6 > buf.len() {
                            break;
                        }
                        if let Some(mouse) = decode_x10_mouse(buf[i + 3], buf[i + 4], buf[i + 5]) {
                            out.push(OsEvent::Mouse(mouse));
                        }
                        i += 6;
                    } else {
                        let mut end = i + 2;
                        let mut found_final = false;
                        let mut aborted = false;
                        while end < buf.len() {
                            let b = buf[end];
                            if b == 0x1B {
                                aborted = true;
                                break;
                            }
                            end += 1;
                            if (0x40..=0x7E).contains(&b) {
                                found_final = true;
                                break;
                            }
                        }
                        if found_final {
                            if let Some(event) = decode_csi_event(&buf[i..end]) {
                                out.push(event);
                            }
                            i = end;
                        } else if aborted {
                            i = end;
                        } else {
                            break;
                        }
                    }
                } else if buf[i + 1] == b'O' {
                    if i + 2 < buf.len() {
                        if let Some(key) = decode_ss3(buf[i + 2]) {
                            out.push(OsEvent::Key(key));
                        }
                        i += 3;
                    } else {
                        break;
                    }
                } else if buf[i + 1] == 0x1B {
                    out.push(OsEvent::Key(Key::Escape));
                    i += 1;
                } else {
                    // Alt-modified byte sequence: ignore without leaking the trailing byte.
                    i += 2;
                }
            }
            b'\t' => {
                out.push(OsEvent::Key(Key::Tab));
                i += 1;
            }
            b'\r' | b'\n' => {
                out.push(OsEvent::Key(Key::Enter));
                i += 1;
            }
            0x7F | 0x08 => {
                out.push(OsEvent::Key(Key::Backspace));
                i += 1;
            }
            b @ 0x01..=0x1A => {
                if let Some(key) = decode_ctrl_byte(b) {
                    out.push(OsEvent::Key(key));
                }
                i += 1;
            }
            b @ 0x20..=0x7E => {
                out.push(OsEvent::Key(Key::Char(b as char)));
                i += 1;
            }
            b if b >= 0x80 => match std::str::from_utf8(&buf[i..]) {
                Ok(s) => {
                    let ch = s.chars().next().unwrap();
                    if !ch.is_control() {
                        out.push(OsEvent::Key(Key::Char(ch)));
                    }
                    i += ch.len_utf8();
                }
                Err(err) => {
                    if err.valid_up_to() > 0 {
                        let valid = std::str::from_utf8(&buf[i..i + err.valid_up_to()]).unwrap();
                        let ch = valid.chars().next().unwrap();
                        if !ch.is_control() {
                            out.push(OsEvent::Key(Key::Char(ch)));
                        }
                        i += ch.len_utf8();
                    } else if err.error_len().is_none() {
                        // Incomplete trailing UTF-8 sequence: wait for the next read.
                        break;
                    } else {
                        i += err.error_len().unwrap_or(1);
                    }
                }
            },
            _ => {
                i += 1;
            }
        }
    }
    i
}

fn decode_csi_event(seq: &[u8]) -> Option<OsEvent> {
    if seq.starts_with(b"\x1b[<") {
        decode_sgr_mouse(seq).map(OsEvent::Mouse)
    } else {
        decode_csi(seq).map(OsEvent::Key)
    }
}

fn decode_sgr_mouse(seq: &[u8]) -> Option<MouseEvent> {
    if *seq.last()? != b'M' {
        return None;
    }
    let body = seq.strip_prefix(b"\x1b[<")?.strip_suffix(b"M")?;
    let text = std::str::from_utf8(body).ok()?;
    let mut parts = text.split(';');
    let cb = parts.next()?.parse::<u16>().ok()?;
    let cx = parts.next()?.parse::<usize>().ok()?;
    let cy = parts.next()?.parse::<usize>().ok()?;
    if parts.next().is_some() {
        return None;
    }
    let col = cx.checked_sub(1)?;
    let row = cy.checked_sub(1)?;
    decode_mouse_button(cb, col, row)
}

fn decode_x10_mouse(cb_raw: u8, cx_raw: u8, cy_raw: u8) -> Option<MouseEvent> {
    let cb = u16::from(cb_raw.checked_sub(32)?);
    let col = usize::from(cx_raw.checked_sub(33)?);
    let row = usize::from(cy_raw.checked_sub(33)?);
    decode_mouse_button(cb, col, row)
}

fn decode_mouse_button(cb: u16, col: usize, row: usize) -> Option<MouseEvent> {
    // Strip Shift (0x04), Alt/Meta (0x08), and Ctrl (0x10) modifier bits.
    match cb & !0x1C {
        0 => Some(MouseEvent::LeftDown { col, row }),
        64 => Some(MouseEvent::ScrollUp { col, row }),
        65 => Some(MouseEvent::ScrollDown { col, row }),
        _ => None,
    }
}

fn decode_csi(seq: &[u8]) -> Option<Key> {
    match seq {
        b"\x1b[A" => Some(Key::Up),
        b"\x1b[B" => Some(Key::Down),
        b"\x1b[C" => Some(Key::Right),
        b"\x1b[D" => Some(Key::Left),
        b"\x1b[5~" => Some(Key::PageUp),
        b"\x1b[6~" => Some(Key::PageDown),
        b"\x1b[3~" => Some(Key::Delete),
        b"\x1b[H" | b"\x1b[1~" => Some(Key::Home),
        b"\x1b[F" | b"\x1b[4~" => Some(Key::End),
        b"\x1b[Z" => Some(Key::BackTab),
        _ => None,
    }
}

fn decode_ss3(final_byte: u8) -> Option<Key> {
    match final_byte {
        b'A' => Some(Key::Up),
        b'B' => Some(Key::Down),
        b'C' => Some(Key::Right),
        b'D' => Some(Key::Left),
        b'H' => Some(Key::Home),
        b'F' => Some(Key::End),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::*;

    fn decode(bytes: &[u8]) -> Vec<Key> {
        let mut events = Vec::new();
        let _ = decode_vt_stream(bytes, &mut events);
        events
            .into_iter()
            .filter_map(|e| match e {
                OsEvent::Key(k) => Some(k),
                _ => None,
            })
            .collect()
    }

    fn decode_all(bytes: &[u8]) -> Vec<OsEvent> {
        let mut events = Vec::new();
        let _ = decode_vt_stream(bytes, &mut events);
        events
    }

    #[test]
    fn decodes_single_vt_keys_and_escape_sequences() {
        assert_eq!(decode(b"q"), vec![Key::Char('q')]);
        assert_eq!(decode(&[0x03]), vec![Key::Ctrl('c')]);
        assert_eq!(decode(&[0x15]), vec![Key::Ctrl('u')]);
        assert_eq!(decode(&[0x04]), vec![Key::Ctrl('d')]);
        assert_eq!(decode(&[0x1B]), vec![Key::Escape]);
        assert_eq!(decode(b"\t"), vec![Key::Tab]);
        assert_eq!(decode(b"\x1b[Z"), vec![Key::BackTab]);

        assert_eq!(decode(b"\x1b[A"), vec![Key::Up]);
        assert_eq!(decode(b"\x1b[B"), vec![Key::Down]);
        assert_eq!(decode(b"\x1b[C"), vec![Key::Right]);
        assert_eq!(decode(b"\x1b[D"), vec![Key::Left]);
        assert_eq!(decode(b"\x1b[5~"), vec![Key::PageUp]);
        assert_eq!(decode(b"\x1b[6~"), vec![Key::PageDown]);
        assert_eq!(decode(b"\x1b[H"), vec![Key::Home]);
        assert_eq!(decode(b"\x1b[1~"), vec![Key::Home]);
        assert_eq!(decode(b"\x1bOH"), vec![Key::Home]);
        assert_eq!(decode(b"\x1b[F"), vec![Key::End]);
        assert_eq!(decode(b"\x1b[4~"), vec![Key::End]);
        assert_eq!(decode(b"\x1bOF"), vec![Key::End]);

        assert_eq!(decode(b"\r\n"), vec![Key::Enter, Key::Enter]);
        assert_eq!(decode(&[0x7F, 0x08]), vec![Key::Backspace, Key::Backspace]);
        assert_eq!(decode(b"\x1b[3~"), vec![Key::Delete]);
        assert_eq!(
            decode(&[0x06, 0x07, 0x0E, 0x10, 0x18]),
            vec![
                Key::Ctrl('f'),
                Key::Ctrl('g'),
                Key::Ctrl('n'),
                Key::Ctrl('p'),
                Key::Ctrl('x'),
            ]
        );
        // UTF-8 multi-byte characters decode cleanly and invalid bytes are skipped.
        assert_eq!(
            decode(b"/caf\xC3\xA9\xFF!"),
            vec![
                Key::Char('/'),
                Key::Char('c'),
                Key::Char('a'),
                Key::Char('f'),
                Key::Char('é'),
                Key::Char('!'),
            ]
        );

        // Split UTF-8 sequence across two chunks stays buffered until completed.
        let mut pending = b"a\xC3".to_vec();
        let mut out = Vec::new();
        let consumed = decode_vt_stream(&pending, &mut out);
        pending.drain(..consumed);
        assert_eq!(out, vec![OsEvent::Key(Key::Char('a'))]);
        assert_eq!(pending, vec![0xC3]);

        out.clear();
        pending.push(0xA9);
        let consumed = decode_vt_stream(&pending, &mut out);
        pending.drain(..consumed);
        assert_eq!(out, vec![OsEvent::Key(Key::Char('é'))]);
        assert!(pending.is_empty());
    }

    #[test]
    fn decodes_generic_ctrl_letters_and_preserves_special_control_bytes() {
        assert_eq!(
            decode(&[0x01, 0x0B, 0x1A]),
            vec![Key::Ctrl('a'), Key::Ctrl('k'), Key::Ctrl('z')]
        );
        assert_eq!(
            decode(&[0x08, 0x7F, 0x09, 0x0A, 0x0D]),
            vec![
                Key::Backspace,
                Key::Backspace,
                Key::Tab,
                Key::Enter,
                Key::Enter,
            ]
        );
        assert_eq!(decode(&[0x1B]), vec![Key::Escape]);
        assert_eq!(decode(&[0x00, 0x1C, 0x1D, 0x1E, 0x1F]), Vec::<Key>::new());

        for byte in 0x01..=0x1Au8 {
            let expected = match byte {
                0x08 => Key::Backspace,
                0x09 => Key::Tab,
                0x0A | 0x0D => Key::Enter,
                _ => Key::Ctrl((b'a' + (byte - 1)) as char),
            };
            assert_eq!(decode(&[byte]), vec![expected], "byte 0x{byte:02X}");
        }
    }

    #[test]
    fn decodes_coalesced_multi_sequence_batches_and_skips_unknown_csi_or_alt() {
        assert_eq!(
            decode(b"jjk"),
            vec![Key::Char('j'), Key::Char('j'), Key::Char('k')]
        );
        assert_eq!(
            decode(b"\x1b[B\x1b[Bq"),
            vec![Key::Down, Key::Down, Key::Char('q')]
        );
        // Unknown CSI sequence is consumed cleanly without emitting Escape or its parameters.
        assert_eq!(decode(b"\x1b[99;5~n"), vec![Key::Char('n')]);
        // Alt-modified key is ignored without leaking Escape or trailing char.
        assert_eq!(decode(b"\x1bxp"), vec![Key::Char('p')]);
        assert_eq!(decode(b""), Vec::<Key>::new());
    }

    #[test]
    fn decodes_sgr_and_x10_mouse_sequences_and_ignores_releases_and_other_buttons() {
        // SGR left press + release (release is consumed silently), including large coordinates > 223.
        assert_eq!(
            decode_all(b"\x1b[<0;15;8M\x1b[<0;15;8m\x1b[<0;300;45M"),
            vec![
                OsEvent::Mouse(MouseEvent::LeftDown { col: 14, row: 7 }),
                OsEvent::Mouse(MouseEvent::LeftDown { col: 299, row: 44 }),
            ]
        );

        // SGR scroll wheel up/down and modifier-masked left click.
        assert_eq!(
            decode_all(b"\x1b[<64;10;5M\x1b[<65;10;5M\x1b[<16;1;1M"),
            vec![
                OsEvent::Mouse(MouseEvent::ScrollUp { col: 9, row: 4 }),
                OsEvent::Mouse(MouseEvent::ScrollDown { col: 9, row: 4 }),
                OsEvent::Mouse(MouseEvent::LeftDown { col: 0, row: 0 }),
            ]
        );

        // SGR right/middle buttons, drag motion, horizontal wheel, and malformed coords are ignored cleanly.
        assert_eq!(
            decode_all(
                b"\x1b[<1;5;5M\x1b[<2;5;5M\x1b[<32;5;5M\x1b[<66;5;5M\x1b[<0;0;5M\x1b[<0;5;5;1Mq"
            ),
            vec![OsEvent::Key(Key::Char('q'))]
        );

        // Legacy X10 mouse click (coords include 'q' = 0x71 -> col 80) must NOT leak 'q' as Key::Char('q').
        assert_eq!(
            decode_all(&[
                0x1B,
                b'[',
                b'M',
                32,
                b'q',
                33 + 5,
                0x1B,
                b'[',
                b'M',
                35,
                b'q',
                38
            ]),
            vec![OsEvent::Mouse(MouseEvent::LeftDown { col: 80, row: 5 })]
        );
        // Legacy X10 scroll wheel up/down.
        assert_eq!(
            decode_all(&[
                0x1B,
                b'[',
                b'M',
                32 + 64,
                33 + 2,
                33 + 3,
                0x1B,
                b'[',
                b'M',
                32 + 65,
                33 + 2,
                33 + 3,
            ]),
            vec![
                OsEvent::Mouse(MouseEvent::ScrollUp { col: 2, row: 3 }),
                OsEvent::Mouse(MouseEvent::ScrollDown { col: 2, row: 3 }),
            ]
        );
    }

    #[test]
    fn stream_decoder_preserves_split_mouse_sequences_across_reads() {
        let mut pending = Vec::new();
        let mut out = Vec::new();

        // First chunk ends mid-SGR sequence.
        pending.extend_from_slice(b"j\x1b[<0;42;");
        let consumed = decode_vt_stream(&pending, &mut out);
        pending.drain(..consumed);
        assert_eq!(out, vec![OsEvent::Key(Key::Char('j'))]);
        assert_eq!(pending, b"\x1b[<0;42;");

        // Second chunk completes the SGR sequence and adds a trailing key.
        out.clear();
        pending.extend_from_slice(b"12Mq");
        let consumed = decode_vt_stream(&pending, &mut out);
        pending.drain(..consumed);
        assert_eq!(
            out,
            vec![
                OsEvent::Mouse(MouseEvent::LeftDown { col: 41, row: 11 }),
                OsEvent::Key(Key::Char('q')),
            ]
        );
        assert!(pending.is_empty());

        // Split X10 mouse packet across two chunks.
        out.clear();
        pending.extend_from_slice(&[0x1B, b'[', b'M', 32]);
        let consumed = decode_vt_stream(&pending, &mut out);
        pending.drain(..consumed);
        assert!(out.is_empty());
        assert_eq!(pending.len(), 4);

        pending.extend_from_slice(&[33 + 7, 33 + 9]);
        let consumed = decode_vt_stream(&pending, &mut out);
        pending.drain(..consumed);
        assert_eq!(
            out,
            vec![OsEvent::Mouse(MouseEvent::LeftDown { col: 7, row: 9 })]
        );
        assert!(pending.is_empty());
    }

    static SYS_WAIT_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[test]
    fn unix_abi_struct_layouts_match_posix() {
        use std::mem::size_of;

        assert_eq!(size_of::<sys::Winsize>(), 8);
        assert_eq!(size_of::<sys::PollFd>(), 8);
    }

    #[test]
    fn sigwinch_sets_resized_flag_and_restores_handler() {
        use std::ffi::c_int;

        unsafe extern "C" {
            fn raise(sig: c_int) -> c_int;
        }

        let Some(sig) = sys::SIGWINCH else {
            return;
        };

        let _lock = SYS_WAIT_TEST_LOCK.lock().unwrap();
        let _guard = sys::SigwinchGuard::install();
        assert!(!sys::take_resized());
        // SAFETY: SIGWINCH is caught by our async-signal-safe handler while `_guard` is alive.
        assert_eq!(unsafe { raise(sig) }, 0);
        assert!(sys::take_resized());
        assert!(!sys::take_resized());
    }

    #[test]
    fn wait_for_fd_handles_timeout_input_resize_and_eof() {
        use std::ffi::c_int;
        use std::os::fd::AsRawFd;

        unsafe extern "C" {
            fn raise(sig: c_int) -> c_int;
        }

        let _lock = SYS_WAIT_TEST_LOCK.lock().unwrap();
        let _guard = sys::SigwinchGuard::install();
        let (mut rx, mut tx) = io::pipe().expect("pipe");
        let fd = rx.as_raw_fd();

        // Idle fd wakes up on timeout so resize checks never block on input.
        assert_eq!(sys::wait_for_fd(fd, 15).unwrap(), sys::WaitEvent::Timeout);

        // Pending SIGWINCH wakes up immediately as a resize event.
        if let Some(sig) = sys::SIGWINCH {
            // SAFETY: SIGWINCH is caught by our async-signal-safe handler while `_guard` is alive.
            assert_eq!(unsafe { raise(sig) }, 0);
            assert_eq!(sys::wait_for_fd(fd, 100).unwrap(), sys::WaitEvent::Resized);
        }

        // Readable input is reported before EOF even if the writer closes immediately after.
        tx.write_all(b"q").unwrap();
        drop(tx);
        assert_eq!(sys::wait_for_fd(fd, 100).unwrap(), sys::WaitEvent::Input);

        let mut buf = [0u8; 4];
        assert_eq!(rx.read(&mut buf).unwrap(), 1);
        assert_eq!(buf[0], b'q');

        // Once drained and closed, poll reports EOF.
        assert_eq!(sys::wait_for_fd(fd, 100).unwrap(), sys::WaitEvent::Eof);
    }
}
