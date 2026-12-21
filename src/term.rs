use std::env;
use std::io::{self, Read, Write};
use std::process::{Command, Stdio};

use crate::app::{Action, AppState};
use crate::ui::render_frame;

/// RAII guard that switches the terminal into raw alternate-screen mode and restores it on drop.
pub struct TerminalGuard {
    saved_stty: Option<String>,
}

impl TerminalGuard {
    /// Enter raw mode, switch to the alternate screen buffer, and hide the cursor.
    pub fn enter() -> io::Result<Self> {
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

        let mut out = io::stdout();
        out.write_all(b"\x1b[?1049h\x1b[?25l")?;
        out.flush()?;
        Ok(Self { saved_stty: saved })
    }
}

impl Drop for TerminalGuard {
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
        let mut out = io::stdout();
        let _ = out.write_all(b"\x1b[?25h\x1b[?1049l\x1b[0m");
        let _ = out.flush();
    }
}

/// Query terminal `(columns, rows)` via `stty size`, `COLUMNS`/`LINES`, or `(120, 32)` fallback.
pub fn query_terminal_size() -> (usize, usize) {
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

/// Run the interactive terminal event loop until the user quits or input closes.
pub fn run_interactive(state: &mut AppState) -> io::Result<()> {
    let _guard = TerminalGuard::enter()?;
    let mut stdin = io::stdin();
    let mut stdout = io::stdout();
    let mut buf = [0u8; 16];

    loop {
        let (width, height) = query_terminal_size();
        let frame = render_frame(state, width, height);
        let output = format!("\x1b[H\x1b[2J{}", frame.replace('\n', "\r\n"));
        stdout.write_all(output.as_bytes())?;
        stdout.flush()?;

        let n = stdin.read(&mut buf)?;
        if n == 0 {
            break;
        }

        if let Some(action) = decode_input(&buf[..n])
            && !state.apply(action, width, height)
        {
            break;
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
}
