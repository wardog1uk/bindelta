mod canvas;
mod layout;
mod render;
mod screen;

use crate::diff::DiffReport;

use self::layout::Layout;
use self::screen::ScreenBuffer;

/// Pure diff-viewing navigation commands handled by a [`Viewer`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Navigation {
    MoveBytes(isize),
    MoveRows(isize),
    PageUp,
    PageDown,
    JumpStart,
    JumpEnd,
    NextHunk,
    PrevHunk,
}

/// Diff presentation state for a pair of binary files, owning cursor position,
/// clamped scroll offset, and viewport dimensions.
#[derive(Debug, Clone)]
pub struct Viewer {
    diff: DiffReport,
    cursor: usize,
    scroll_row: usize,
    width: usize,
    height: usize,
}

impl Viewer {
    /// Initialize a [`Viewer`] sized to `(width, height)`, positioning the cursor on
    /// the first hunk (or `0` when identical/empty) and clamping scroll immediately.
    pub fn new(diff: DiffReport, width: usize, height: usize) -> Self {
        let cursor = diff.hunks.first().map_or(0, |h| h.start);
        let mut viewer = Self {
            diff,
            cursor,
            scroll_row: 0,
            width,
            height,
        };
        viewer.clamp_scroll();
        viewer
    }

    /// Current byte offset under the cursor.
    pub fn cursor(&self) -> usize {
        self.cursor
    }

    /// Current viewport dimensions `(width, height)`.
    pub fn size(&self) -> (usize, usize) {
        (self.width, self.height)
    }

    /// Update viewport dimensions and re-clamp scroll.
    ///
    /// Ignores zero-width or zero-height transient sizes and returns `true` only when
    /// dimensions actually changed.
    pub fn resize(&mut self, width: usize, height: usize) -> bool {
        if width == 0 || height == 0 || (width, height) == (self.width, self.height) {
            return false;
        }
        self.width = width;
        self.height = height;
        self.clamp_scroll();
        true
    }

    /// Apply a pure [`Navigation`] command and re-clamp scroll.
    ///
    /// Returns `true` when cursor or scroll position changed.
    pub fn navigate(&mut self, command: Navigation) -> bool {
        let prev = (self.cursor, self.scroll_row);
        let layout = self.layout();

        match command {
            Navigation::MoveBytes(delta) => self.move_cursor_by(delta),
            Navigation::MoveRows(rows) => {
                let delta = rows.saturating_mul(layout.stride as isize);
                self.move_cursor_by(delta);
            }
            Navigation::PageUp => {
                let step = layout.body_rows.max(1).saturating_mul(layout.stride);
                self.cursor = self.cursor.saturating_sub(step);
            }
            Navigation::PageDown => {
                let step = layout.body_rows.max(1).saturating_mul(layout.stride);
                let max_idx = self.diff.max_len().saturating_sub(1);
                self.cursor = self.cursor.saturating_add(step).min(max_idx);
            }
            Navigation::JumpStart => {
                self.cursor = 0;
            }
            Navigation::JumpEnd => {
                self.cursor = self.diff.max_len().saturating_sub(1);
            }
            Navigation::NextHunk => self.jump_next_hunk(),
            Navigation::PrevHunk => self.jump_prev_hunk(),
        }

        self.clamp_scroll();
        (self.cursor, self.scroll_row) != prev
    }

    /// Render a complete static ANSI frame for the current state and viewport.
    ///
    /// Side-effect-free: never mutates scroll or carries interactive diff state.
    pub fn render_frame(&self) -> String {
        render::render_lines(self).join("\n")
    }

    fn diff(&self) -> &DiffReport {
        &self.diff
    }

    fn scroll_row(&self) -> usize {
        self.scroll_row
    }

    fn layout(&self) -> Layout {
        Layout::compute(self.diff.max_len(), self.width, self.height)
    }

    fn active_hunk_index(&self) -> Option<usize> {
        self.diff.hunk_index_at(self.cursor)
    }

    fn clamp_scroll(&mut self) {
        let layout = self.layout();
        if layout.body_rows == 0 || self.diff.max_len() == 0 {
            self.scroll_row = 0;
            return;
        }
        let max_scroll = layout.total_rows.saturating_sub(layout.body_rows);
        self.scroll_row = self.scroll_row.min(max_scroll);

        let cursor_row = self.cursor / layout.stride.max(1);
        if cursor_row < self.scroll_row {
            self.scroll_row = cursor_row;
        } else if cursor_row >= self.scroll_row + layout.body_rows {
            self.scroll_row = (cursor_row + 1 - layout.body_rows).min(max_scroll);
        }
    }

    fn move_cursor_by(&mut self, delta: isize) {
        let max_idx = self.diff.max_len().saturating_sub(1);
        self.cursor = if delta < 0 {
            self.cursor.saturating_sub(delta.unsigned_abs())
        } else {
            self.cursor.saturating_add(delta as usize).min(max_idx)
        };
    }

    fn jump_next_hunk(&mut self) {
        if self.diff.hunks.is_empty() {
            return;
        }
        if let Some(h) = self.diff.hunks.iter().find(|h| h.start > self.cursor) {
            self.cursor = h.start;
        } else {
            self.cursor = self.diff.hunks[0].start;
        }
    }

    fn jump_prev_hunk(&mut self) {
        if self.diff.hunks.is_empty() {
            return;
        }
        if let Some(h) = self.diff.hunks.iter().rev().find(|h| h.end <= self.cursor) {
            self.cursor = h.start;
        } else if let Some(idx) = self.active_hunk_index() {
            let prev = if idx == 0 {
                self.diff.hunks.len() - 1
            } else {
                idx - 1
            };
            self.cursor = self.diff.hunks[prev].start;
        } else {
            self.cursor = self.diff.hunks[self.diff.hunks.len() - 1].start;
        }
    }
}

/// Session-scoped incremental ANSI patch generator backed by a private screen buffer.
#[derive(Debug, Default)]
pub struct FrameDiffer {
    screen: ScreenBuffer,
}

impl FrameDiffer {
    /// Create a fresh differ whose first non-zero render emits a full clear and redraw.
    pub fn new() -> Self {
        Self::default()
    }

    /// Render `viewer` and return the minimal synchronized ANSI patch needed to update
    /// the screen, or `None` when nothing changed or the viewport is zero-sized.
    pub fn render_patch(&mut self, viewer: &Viewer) -> Option<String> {
        let (width, height) = viewer.size();
        let lines = render::render_lines(viewer);
        self.screen.diff_frame(width, height, lines)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diff::FileData;
    use crate::viewer::canvas::test_ansi::{parse_ansi_cells, strip_ansi};
    use crate::viewer::canvas::{BG_CURSOR_DIFF, BG_ELEVATED, BG_LEFT_TINT, BG_SURFACE};

    fn sample_report() -> DiffReport {
        let left = vec![0x41u8; 256];
        let mut right = left.clone();
        right[4] = 0xAA;
        right[64] = 0xBB;
        right[200] = 0xCC;
        DiffReport::compute(
            FileData::from_bytes("a.bin", left),
            FileData::from_bytes("b.bin", right),
        )
    }

    #[test]
    fn empty_files_render_safely_and_ignore_navigation() {
        let report = DiffReport::compute(
            FileData::from_bytes("a.bin", Vec::new()),
            FileData::from_bytes("b.bin", Vec::new()),
        );
        let mut viewer = Viewer::new(report, 80, 24);
        assert_eq!(viewer.cursor(), 0);
        assert!(!viewer.navigate(Navigation::MoveBytes(-5)));
        assert!(!viewer.navigate(Navigation::MoveBytes(10)));
        assert!(!viewer.navigate(Navigation::PageDown));
        assert!(!viewer.navigate(Navigation::JumpEnd));
        assert!(!viewer.navigate(Navigation::NextHunk));
        assert!(!viewer.navigate(Navigation::PrevHunk));
        assert_eq!(viewer.cursor(), 0);

        let plain = strip_ansi(&viewer.render_frame());
        assert!(plain.contains("<empty>"));
        assert!(plain.contains("Both files are empty (0 bytes)"));
    }

    #[test]
    fn hunk_navigation_wraps_and_renders_inspector_details() {
        let mut viewer = Viewer::new(sample_report(), 140, 32);
        assert_eq!(viewer.cursor(), 4);

        let frame = strip_ansi(&viewer.render_frame());
        assert!(frame.contains("@0x0004 (4)"));
        assert!(frame.contains("L:0x41 (01000001 'A')"));
        assert!(frame.contains("R:0xAA (10101010 '.')"));
        assert!(frame.contains("XOR 0xEB (6 bits)"));
        assert!(frame.contains("Hunk #1/3"));
        assert!(frame.contains("u16le:"));
        assert!(frame.contains("u32le:"));

        assert!(viewer.navigate(Navigation::NextHunk));
        assert_eq!(viewer.cursor(), 64);

        assert!(viewer.navigate(Navigation::NextHunk));
        assert_eq!(viewer.cursor(), 200);

        // Wrap forward to first hunk
        assert!(viewer.navigate(Navigation::NextHunk));
        assert_eq!(viewer.cursor(), 4);

        // Wrap backward to last hunk
        assert!(viewer.navigate(Navigation::PrevHunk));
        assert_eq!(viewer.cursor(), 200);

        assert!(viewer.navigate(Navigation::PrevHunk));
        assert_eq!(viewer.cursor(), 64);
    }

    #[test]
    fn distant_first_hunk_and_resizes_keep_cursor_visible() {
        let left = vec![0u8; 4096];
        let mut right = left.clone();
        right[2000] = 0xFF;
        let report = DiffReport::compute(
            FileData::from_bytes("a.bin", left),
            FileData::from_bytes("b.bin", right),
        );

        let mut viewer = Viewer::new(report, 120, 24);
        assert_eq!(viewer.cursor(), 2000);
        // Offset 0x07D0 (row containing byte 2000) must already be scrolled into view on new().
        let plain = strip_ansi(&viewer.render_frame());
        assert!(plain.contains("07D0"));
        assert!(plain.contains("@0x07D0"));

        // Transient zero resize and unchanged resize are no-ops.
        assert!(!viewer.resize(0, 24));
        assert!(!viewer.resize(120, 0));
        assert!(!viewer.resize(120, 24));
        assert_eq!(viewer.size(), (120, 24));

        // Shrinking and growing viewport keeps the cursor row visible and clamps upper scroll.
        assert!(viewer.resize(80, 14));
        assert!(strip_ansi(&viewer.render_frame()).contains("07D0"));

        assert!(viewer.navigate(Navigation::JumpEnd));
        assert_eq!(viewer.cursor(), 4095);
        assert!(viewer.resize(120, 40));
        assert!(strip_ansi(&viewer.render_frame()).contains("@0x0FFF"));

        assert!(viewer.navigate(Navigation::PageUp));
        assert!(viewer.cursor() < 4095);
        assert!(viewer.navigate(Navigation::JumpStart));
        assert_eq!(viewer.cursor(), 0);
        assert!(!viewer.navigate(Navigation::MoveBytes(-1)));
    }

    #[test]
    fn rendered_frames_match_exact_dimensions_across_sizes_and_narrow_thresholds() {
        let normal = DiffReport::compute(
            FileData::from_bytes("firmware_v1.4.bin", vec![0x42; 320]),
            FileData::from_bytes("firmware_v1.5.bin", {
                let mut v = vec![0x42; 336];
                v[5] = 0x99;
                v
            }),
        );
        let identical = DiffReport::compute(
            FileData::from_bytes("same_a.bin", vec![1, 2, 3, 4]),
            FileData::from_bytes("same_b.bin", vec![1, 2, 3, 4]),
        );
        let empty = DiffReport::compute(
            FileData::from_bytes("empty_a.bin", Vec::new()),
            FileData::from_bytes("empty_b.bin", Vec::new()),
        );

        let sizes = [
            (40, 6),   // collapses both summary (<12) and inspector (<10)
            (60, 11),  // inspector visible (>=10), summary collapsed (<12)
            (80, 24),  // 8B/row tight layout
            (120, 32), // standard layout
            (148, 36), // wide 16B/row layout
            (170, 36), // comfy 16B/row layout
        ];

        for report in [normal.clone(), identical, empty] {
            for &(w, h) in &sizes {
                let viewer = Viewer::new(report.clone(), w, h);
                let frame = viewer.render_frame();
                let lines: Vec<&str> = frame.split('\n').collect();
                assert_eq!(lines.len(), h, "height mismatch at {w}x{h}");
                for (idx, line) in lines.iter().enumerate() {
                    let plain = strip_ansi(line);
                    assert_eq!(
                        plain.chars().count(),
                        w,
                        "width mismatch on line {idx} at {w}x{h}: {plain:?}"
                    );
                }
            }
        }

        // Verify card collapse thresholds on short terminals.
        let short = strip_ansi(&Viewer::new(normal.clone(), 60, 6).render_frame());
        assert!(!short.contains("SIMILARITY"));
        assert!(!short.contains("CURSOR INSPECTOR"));

        let mid = strip_ansi(&Viewer::new(normal, 60, 11).render_frame());
        assert!(!mid.contains("SIMILARITY"));
        assert!(mid.contains("CURSOR INSPECTOR"));
    }

    #[test]
    fn summary_card_right_aligns_hunks_and_stretches_progress_bar() {
        let report = sample_report();

        let summary_body = |width: usize| -> String {
            let viewer = Viewer::new(report.clone(), width, 24);
            let frame = strip_ansi(&viewer.render_frame());
            frame.lines().nth(1).expect("summary body line").to_string()
        };

        let line_80 = summary_body(80);
        let line_140 = summary_body(140);

        assert_eq!(line_80.chars().count(), 80);
        assert_eq!(line_140.chars().count(), 140);

        // Hunks breakdown is flush to the right border with 1-column padding.
        assert!(
            line_80.ends_with("DEL:0 │"),
            "expected right-aligned hunks at 80 cols: {line_80:?}"
        );
        assert!(
            line_140.ends_with("DEL:0 │"),
            "expected right-aligned hunks at 140 cols: {line_140:?}"
        );

        let bar_chars =
            |line: &str| -> usize { line.chars().filter(|&c| c == '█' || c == '░').count() };
        let bar_80 = bar_chars(&line_80);
        let bar_140 = bar_chars(&line_140);
        assert!(
            bar_80 > 28,
            "expected bar to stretch beyond 28 cols: {bar_80}"
        );
        assert!(
            bar_140 > bar_80 + 40,
            "expected wider viewport to stretch bar proportionally: 80->{bar_80}, 140->{bar_140}"
        );

        // Very narrow viewport gracefully omits bar without double spacing or width mismatch.
        let line_38 = summary_body(38);
        assert_eq!(line_38.chars().count(), 38);
        assert_eq!(bar_chars(&line_38), 0);
        assert!(!line_38.contains("  "));
    }

    #[test]
    fn frame_differ_emits_full_then_minimal_patches_and_resets_across_sessions() {
        let mut viewer = Viewer::new(sample_report(), 120, 32);
        let mut differ = FrameDiffer::new();

        // Initial draw clears and paints all rows inside synchronized output.
        let initial = differ.render_patch(&viewer).expect("initial full frame");
        assert!(initial.starts_with("\x1b[?2026h\x1b[H\x1b[2J"));
        assert!(initial.contains("\x1b[1;1H"));
        assert!(initial.contains("\x1b[32;1H"));
        assert!(initial.ends_with("\x1b[?2026l"));

        // Unchanged frame returns None.
        assert!(differ.render_patch(&viewer).is_none());

        // Single-byte step emits partial row patch without clearing.
        assert!(viewer.navigate(Navigation::MoveBytes(1)));
        let patch = differ.render_patch(&viewer).expect("cursor step patch");
        assert!(patch.starts_with("\x1b[?2026h"));
        assert!(patch.ends_with("\x1b[?2026l"));
        assert!(!patch.contains("\x1b[2J"));
        assert!(patch.matches(";1H").count() < 16);

        // Resize triggers a full clear and redraw at new dimensions.
        assert!(viewer.resize(80, 24));
        let resized = differ.render_patch(&viewer).expect("resize redraw");
        assert!(resized.contains("\x1b[2J"));
        assert!(resized.contains("\x1b[24;1H"));
        assert!(!resized.contains("\x1b[25;1H"));

        // A fresh FrameDiffer on the same Viewer always emits a full redraw.
        let mut fresh_differ = FrameDiffer::new();
        let fresh = fresh_differ
            .render_patch(&viewer)
            .expect("fresh session must redraw");
        assert!(fresh.starts_with("\x1b[?2026h\x1b[H\x1b[2J"));

        // Zero-sized Viewer produces empty static frame and None patch.
        let zero = Viewer::new(sample_report(), 0, 0);
        assert!(zero.render_frame().is_empty());
        assert!(FrameDiffer::new().render_patch(&zero).is_none());
    }

    #[test]
    fn cursor_row_preserves_elevated_bg_while_keeping_diff_and_cursor_tints() {
        let mut left = vec![0x41u8; 64];
        let mut right = left.clone();
        left[2] = 0x11;
        right[2] = 0x22; // first hunk -> cursor starts at offset 2
        left[5] = 0x33;
        right[5] = 0x44; // second diff byte on the same cursor row

        let report = DiffReport::compute(
            FileData::from_bytes("a.bin", left),
            FileData::from_bytes("b.bin", right),
        );
        let viewer = Viewer::new(report, 120, 24);
        let frame = viewer.render_frame();
        let lines: Vec<&str> = frame.split('\n').collect();

        // Cursor row (offset 0000) and non-cursor row (offset 0008 or 0010).
        let cursor_line = lines
            .iter()
            .find(|l| strip_ansi(l).contains("0000 "))
            .expect("cursor hex row");
        let plain_cursor = strip_ansi(cursor_line);
        let cells = parse_ansi_cells(cursor_line);

        let offset_byte = plain_cursor.find("0000 ").expect("left offset column");
        let offset_col = plain_cursor[..offset_byte].chars().count();
        // Offset digits on cursor row sit on BG_ELEVATED.
        assert_eq!(cells[offset_col].bg, Some(BG_ELEVATED));
        // Byte 0 ("41", equal) on cursor row sits on BG_ELEVATED (not clobbered back to BG_SURFACE).
        let byte0_col = offset_col + 5;
        assert_eq!(cells[byte0_col].ch, '4');
        assert_eq!(cells[byte0_col].bg, Some(BG_ELEVATED));
        // Byte 2 ("11", active cursor on a diff) keeps BG_CURSOR_DIFF.
        let byte2_col = byte0_col + 6;
        assert_eq!(cells[byte2_col].ch, '1');
        assert_eq!(cells[byte2_col].bg, Some(BG_CURSOR_DIFF));
        // Byte 3 ("41", equal byte *after* cursor) still has BG_ELEVATED!
        let byte3_col = byte0_col + 9;
        assert_eq!(cells[byte3_col].ch, '4');
        assert_eq!(cells[byte3_col].bg, Some(BG_ELEVATED));
        // Byte 5 ("33", non-cursor diff on same row) keeps BG_LEFT_TINT.
        let byte5_col = byte0_col + 15;
        assert_eq!(cells[byte5_col].ch, '3');
        assert_eq!(cells[byte5_col].bg, Some(BG_LEFT_TINT));

        // Next hex row (non-cursor) uses BG_SURFACE on equal bytes.
        let next_line = lines
            .iter()
            .find(|l| {
                let p = strip_ansi(l);
                p.contains("0008 ") || p.contains("0010 ")
            })
            .expect("second hex row");
        let plain_next = strip_ansi(next_line);
        let next_cells = parse_ansi_cells(next_line);
        let next_off_byte = plain_next
            .find("0008 ")
            .or_else(|| plain_next.find("0010 "))
            .expect("second row offset");
        let next_off_col = plain_next[..next_off_byte].chars().count();
        assert_eq!(next_cells[next_off_col + 5].bg, Some(BG_SURFACE));
    }

    #[test]
    fn control_characters_in_filenames_are_sanitized_and_emit_minimal_resets() {
        let report = DiffReport::compute(
            FileData::from_bytes("evil\x1b[31m\n\r\tleft.bin", vec![0x41; 32]),
            FileData::from_bytes("clean\x07\x7fright.bin", vec![0x42; 32]),
        );
        let viewer = Viewer::new(report, 120, 24);
        let frame = viewer.render_frame();
        let lines: Vec<&str> = frame.split('\n').collect();
        assert_eq!(lines.len(), 24);

        for (idx, line) in lines.iter().enumerate() {
            let plain = strip_ansi(line);
            assert_eq!(
                plain.chars().count(),
                120,
                "width mismatch on line {idx}: {plain:?}"
            );
            assert!(
                !plain.chars().any(char::is_control),
                "unsanitized control char on line {idx}: {plain:?}"
            );
            // Single-pass SGR delta emitter terminates each row with exactly one RESET.
            assert_eq!(
                line.matches("\x1b[0m").count(),
                1,
                "expected single trailing RESET on line {idx}"
            );
            assert!(line.ends_with("\x1b[0m"));
        }

        let header = strip_ansi(lines[3]);
        assert!(header.contains("evil?[31m???left.bin"));
        assert!(header.contains("clean??right.bin"));
    }

    #[test]
    fn ultra_small_viewports_never_panic_and_match_exact_dimensions() {
        let report = sample_report();
        for &(w, h) in &[(1, 1), (3, 1), (3, 3), (4, 2), (10, 4), (20, 8)] {
            let viewer = Viewer::new(report.clone(), w, h);
            let frame = viewer.render_frame();
            let lines: Vec<&str> = frame.split('\n').collect();
            assert_eq!(lines.len(), h, "height mismatch at {w}x{h}");
            for (idx, line) in lines.iter().enumerate() {
                assert_eq!(
                    strip_ansi(line).chars().count(),
                    w,
                    "width mismatch on line {idx} at {w}x{h}"
                );
            }
        }
    }
}
