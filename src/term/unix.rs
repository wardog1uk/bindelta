use std::io::{self, Read, Write};
use std::process::{Command, Stdio};

use super::{Key, Terminal, TerminalEvent, query_terminal_size};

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

/// Unix **Terminal** adapter managing `stty` raw mode, `poll`/`SIGWINCH` wakeup, and VT input decoding.
pub(super) struct OsTerminal {
    saved_stty: Option<String>,
    _sigwinch: sys::SigwinchGuard,
    stdin: io::Stdin,
    stdout: io::Stdout,
    last_size: (usize, usize),
}

impl OsTerminal {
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
            stdout: io::stdout(),
            last_size: query_terminal_size(),
        })
    }

    fn read_stdin_batch(&mut self, events: &mut Vec<TerminalEvent>) -> io::Result<()> {
        let mut buf = [0u8; 64];
        loop {
            match self.stdin.read(&mut buf) {
                Ok(0) => {
                    events.push(TerminalEvent::Eof);
                    return Ok(());
                }
                Ok(n) => {
                    decode_vt_batch(&buf[..n], events);
                    return Ok(());
                }
                Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
                Err(err) => return Err(err),
            }
        }
    }
}

impl Drop for OsTerminal {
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
            match sys::wait_for_event(sys::POLL_TIMEOUT_MS)? {
                sys::WaitEvent::Resized | sys::WaitEvent::Timeout => {
                    let next = query_terminal_size();
                    if next != self.last_size {
                        self.last_size = next;
                        events.push(TerminalEvent::Resize(next.0, next.1));
                        return Ok(());
                    }
                }
                sys::WaitEvent::Eof => {
                    events.push(TerminalEvent::Eof);
                    return Ok(());
                }
                sys::WaitEvent::Input => {
                    self.read_stdin_batch(events)?;
                    if !events.is_empty() {
                        return Ok(());
                    }
                }
            }
        }
    }
}

/// Decode all complete VT key sequences from a single raw stdin read buffer.
fn decode_vt_batch(buf: &[u8], out: &mut Vec<TerminalEvent>) {
    let mut i = 0usize;
    while i < buf.len() {
        match buf[i] {
            0x1B => {
                if i + 1 == buf.len() {
                    out.push(TerminalEvent::Key(Key::Escape));
                    i += 1;
                } else if buf[i + 1] == b'[' {
                    let mut end = i + 2;
                    while end < buf.len() {
                        let b = buf[end];
                        end += 1;
                        if (0x40..=0x7E).contains(&b) {
                            break;
                        }
                    }
                    if let Some(key) = decode_csi(&buf[i..end]) {
                        out.push(TerminalEvent::Key(key));
                    }
                    i = end;
                } else if buf[i + 1] == b'O' {
                    if i + 2 < buf.len() {
                        if let Some(key) = decode_ss3(buf[i + 2]) {
                            out.push(TerminalEvent::Key(key));
                        }
                        i += 3;
                    } else {
                        i += 2;
                    }
                } else if buf[i + 1] == 0x1B {
                    out.push(TerminalEvent::Key(Key::Escape));
                    i += 1;
                } else {
                    // Alt-modified byte sequence: ignore without leaking the trailing byte.
                    i += 2;
                }
            }
            b'\t' => {
                out.push(TerminalEvent::Key(Key::Tab));
                i += 1;
            }
            0x03 => {
                out.push(TerminalEvent::Key(Key::Ctrl('c')));
                i += 1;
            }
            0x04 => {
                out.push(TerminalEvent::Key(Key::Ctrl('d')));
                i += 1;
            }
            0x15 => {
                out.push(TerminalEvent::Key(Key::Ctrl('u')));
                i += 1;
            }
            b @ 0x20..=0x7E => {
                out.push(TerminalEvent::Key(Key::Char(b as char)));
                i += 1;
            }
            _ => {
                i += 1;
            }
        }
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
    use super::*;

    fn decode(bytes: &[u8]) -> Vec<Key> {
        let mut events = Vec::new();
        decode_vt_batch(bytes, &mut events);
        events
            .into_iter()
            .filter_map(|e| match e {
                TerminalEvent::Key(k) => Some(k),
                _ => None,
            })
            .collect()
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
