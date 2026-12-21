use std::fmt::Write as _;

/// Double-buffered terminal frame differ that emits ANSI updates only for changed rows.
#[derive(Debug, Default)]
pub(super) struct ScreenBuffer {
    width: usize,
    height: usize,
    lines: Vec<String>,
}

impl ScreenBuffer {
    /// Compute the minimal synchronized ANSI escape sequence needed to update the screen
    /// to `next_lines`, or `None` when nothing changed or the viewport is zero-sized.
    pub(super) fn diff_frame(
        &mut self,
        width: usize,
        height: usize,
        next_lines: Vec<String>,
    ) -> Option<String> {
        if width == 0 || height == 0 || next_lines.is_empty() {
            self.width = 0;
            self.height = 0;
            self.lines.clear();
            return None;
        }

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
            return Some(out);
        }

        let mut body = String::new();
        for (idx, (prev, next)) in self.lines.iter().zip(&next_lines).enumerate() {
            if prev != next {
                let _ = write!(body, "\x1b[{};1H{next}", idx + 1);
            }
        }
        if body.is_empty() {
            return None;
        }

        self.lines = next_lines;
        Some(format!("\x1b[?2026h{body}\x1b[?2026l"))
    }
}
