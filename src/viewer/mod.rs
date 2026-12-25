mod canvas;
mod layout;
mod render;

use crate::diff::{DiffReport, SearchMatch, SearchScope};

use self::layout::{Layout, search_scope_pill_x};

/// Pure diff-viewing navigation commands handled by a [`Viewer`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Navigation {
    MoveBytes(isize),
    MoveRows(isize),
    ScrollRows(isize),
    PageUp,
    PageDown,
    JumpStart,
    JumpEnd,
    NextHunk,
    PrevHunk,
    NextMatch,
    PrevMatch,
}

/// Pure search-bar editing and match-navigation actions handled by a [`Viewer`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SearchAction {
    InsertChar(char),
    Backspace,
    Delete,
    ClearInput,
    MoveInputLeft,
    MoveInputRight,
    MoveInputHome,
    MoveInputEnd,
    NextScope,
    PrevScope,
    NextMatch,
    PrevMatch,
    Confirm,
    Cancel,
}

/// Search match highlight level for a rendered byte cell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum MatchHighlight {
    None,
    Other,
    Active,
}

#[derive(Debug, Clone, Default)]
pub(super) struct SearchState {
    pub editing: bool,
    pub active: bool,
    pub query: String,
    pub input_pos: usize,
    pub scope: SearchScope,
    pub matches: Vec<SearchMatch>,
    origin_cursor: usize,
    origin_scroll: usize,
}

impl SearchState {
    pub(super) fn active_match_index(&self, cursor: usize) -> Option<usize> {
        if !self.active || self.query.is_empty() || self.matches.is_empty() {
            return None;
        }
        if let Ok(idx) = self.matches.binary_search_by_key(&cursor, |m| m.offset) {
            return Some(idx);
        }
        let qlen = self.query.len();
        let idx = self.matches.partition_point(|m| m.offset <= cursor);
        if let Some(prev) = idx.checked_sub(1)
            && self.matches[prev].offset.saturating_add(qlen) > cursor
        {
            return Some(prev);
        }
        None
    }

    pub(super) fn match_highlight_at(
        &self,
        offset: usize,
        is_left: bool,
        active_idx: Option<usize>,
    ) -> MatchHighlight {
        if !self.active || self.query.is_empty() || self.matches.is_empty() {
            return MatchHighlight::None;
        }
        let qlen = self.query.len();
        let mut idx = self.matches.partition_point(|m| m.offset <= offset);
        while idx > 0 {
            idx -= 1;
            let m = self.matches[idx];
            if m.offset.saturating_add(qlen) <= offset {
                break;
            }
            if m.side.matches_side(is_left) {
                return if active_idx == Some(idx) {
                    MatchHighlight::Active
                } else {
                    MatchHighlight::Other
                };
            }
        }
        MatchHighlight::None
    }

    fn next_match_offset(&self, cursor: usize) -> Option<usize> {
        if self.matches.is_empty() {
            return None;
        }
        let idx = self.matches.partition_point(|m| m.offset <= cursor);
        let target = if idx < self.matches.len() { idx } else { 0 };
        Some(self.matches[target].offset)
    }

    fn prev_match_offset(&self, cursor: usize) -> Option<usize> {
        if self.matches.is_empty() {
            return None;
        }
        let idx = self.matches.partition_point(|m| m.offset < cursor);
        let target = if idx > 0 {
            idx - 1
        } else {
            self.matches.len() - 1
        };
        Some(self.matches[target].offset)
    }

    fn first_match_from(&self, origin: usize) -> Option<usize> {
        if self.matches.is_empty() {
            return None;
        }
        let idx = self.matches.partition_point(|m| m.offset < origin);
        let target = if idx < self.matches.len() { idx } else { 0 };
        Some(self.matches[target].offset)
    }
}

/// Diff presentation state for a pair of binary files, owning cursor position,
/// clamped scroll offset, search state, and viewport dimensions.
#[derive(Debug, Clone)]
pub struct Viewer {
    diff: DiffReport,
    cursor: usize,
    scroll_row: usize,
    width: usize,
    height: usize,
    search: SearchState,
}

impl Viewer {
    /// Initialize a [`Viewer`] sized to `(width, height)`, positioning the cursor on
    /// the first hunk (or `0` when identical/empty) and clamping scroll immediately.
    pub fn new(diff: DiffReport, width: usize, height: usize) -> Self {
        let cursor = diff.first_hunk_start().unwrap_or(0);
        let mut viewer = Self {
            diff,
            cursor,
            scroll_row: 0,
            width,
            height,
            search: SearchState::default(),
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

    /// Whether the interactive string search prompt is currently open for input.
    pub fn is_searching(&self) -> bool {
        self.search.editing
    }

    /// Whether a search (editing or committed) is currently active.
    pub fn has_active_search(&self) -> bool {
        self.search.active
    }

    /// Open the interactive string search bar, saving the current cursor and scroll
    /// position so cancelling can restore them.
    pub fn open_search(&mut self) -> bool {
        if self.search.editing {
            return false;
        }
        self.search.editing = true;
        self.search.active = true;
        self.search.query.clear();
        self.search.input_pos = 0;
        self.search.matches.clear();
        self.search.origin_cursor = self.cursor;
        self.search.origin_scroll = self.scroll_row;
        true
    }

    /// Clear any active search query and match highlights.
    pub fn clear_search(&mut self) -> bool {
        if !self.search.active && !self.search.editing {
            return false;
        }
        self.search.editing = false;
        self.search.active = false;
        self.search.query.clear();
        self.search.input_pos = 0;
        self.search.matches.clear();
        true
    }

    /// Swap the left and right files, updating any active search's scope and match
    /// sides so highlights follow the swapped files while preserving cursor and scroll.
    pub fn swap_sides(&mut self) -> bool {
        self.diff.swap_sides();
        if self.search.active {
            self.search.scope = self.search.scope.swap();
            for m in &mut self.search.matches {
                m.side = m.side.swap();
            }
        }
        true
    }

    /// Apply a pure [`SearchAction`] while the search bar is open.
    ///
    /// Returns `true` when search state, cursor, or scroll changed.
    pub fn handle_search(&mut self, action: SearchAction) -> bool {
        if !self.search.editing {
            return false;
        }

        match action {
            SearchAction::InsertChar(ch) => {
                if ch.is_control() {
                    return false;
                }
                self.search.query.insert(self.search.input_pos, ch);
                self.search.input_pos += ch.len_utf8();
                self.refresh_search_matches(true);
                true
            }
            SearchAction::Backspace => {
                if self.search.input_pos == 0 {
                    return false;
                }
                let prev = prev_char_boundary(&self.search.query, self.search.input_pos);
                self.search.query.remove(prev);
                self.search.input_pos = prev;
                self.refresh_search_matches(true);
                true
            }
            SearchAction::Delete => {
                if self.search.input_pos >= self.search.query.len() {
                    return false;
                }
                self.search.query.remove(self.search.input_pos);
                self.refresh_search_matches(true);
                true
            }
            SearchAction::ClearInput => {
                if self.search.query.is_empty() {
                    return false;
                }
                self.search.query.clear();
                self.search.input_pos = 0;
                self.refresh_search_matches(true);
                true
            }
            SearchAction::MoveInputLeft => {
                if self.search.input_pos == 0 {
                    return false;
                }
                self.search.input_pos =
                    prev_char_boundary(&self.search.query, self.search.input_pos);
                true
            }
            SearchAction::MoveInputRight => {
                if self.search.input_pos >= self.search.query.len() {
                    return false;
                }
                self.search.input_pos =
                    next_char_boundary(&self.search.query, self.search.input_pos);
                true
            }
            SearchAction::MoveInputHome => {
                if self.search.input_pos == 0 {
                    return false;
                }
                self.search.input_pos = 0;
                true
            }
            SearchAction::MoveInputEnd => {
                let len = self.search.query.len();
                if self.search.input_pos == len {
                    return false;
                }
                self.search.input_pos = len;
                true
            }
            SearchAction::NextScope => {
                self.search.scope = self.search.scope.next();
                self.refresh_search_matches(true);
                true
            }
            SearchAction::PrevScope => {
                self.search.scope = self.search.scope.prev();
                self.refresh_search_matches(true);
                true
            }
            SearchAction::NextMatch => self.navigate(Navigation::NextMatch),
            SearchAction::PrevMatch => self.navigate(Navigation::PrevMatch),
            SearchAction::Confirm => {
                self.search.editing = false;
                if self.search.query.is_empty() {
                    self.search.active = false;
                    self.search.matches.clear();
                }
                true
            }
            SearchAction::Cancel => {
                self.search.editing = false;
                self.search.active = false;
                self.search.query.clear();
                self.search.input_pos = 0;
                self.search.matches.clear();
                self.cursor = self
                    .search
                    .origin_cursor
                    .min(self.diff.max_len().saturating_sub(1));
                self.scroll_row = self.search.origin_scroll;
                self.clamp_scroll();
                true
            }
        }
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
            Navigation::ScrollRows(rows) => {
                if layout.body_rows == 0 || self.diff.max_len() == 0 {
                    return false;
                }
                let max_scroll = layout.total_rows.saturating_sub(layout.body_rows);
                self.scroll_row = if rows < 0 {
                    self.scroll_row.saturating_sub(rows.unsigned_abs())
                } else {
                    self.scroll_row
                        .saturating_add(rows as usize)
                        .min(max_scroll)
                };

                let stride = layout.stride.max(1);
                let cursor_row = self.cursor / stride;
                let max_visible_row = self.scroll_row + layout.body_rows - 1;
                if cursor_row < self.scroll_row || cursor_row > max_visible_row {
                    let target_row = cursor_row.clamp(self.scroll_row, max_visible_row);
                    let byte_col = self.cursor % stride;
                    let max_idx = self.diff.max_len().saturating_sub(1);
                    self.cursor = target_row
                        .saturating_mul(stride)
                        .saturating_add(byte_col)
                        .min(max_idx);
                }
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
            Navigation::NextHunk => {
                if let Some(off) = self.diff.next_hunk_start(self.cursor) {
                    self.cursor = off;
                }
            }
            Navigation::PrevHunk => {
                if let Some(off) = self.diff.prev_hunk_start(self.cursor) {
                    self.cursor = off;
                }
            }
            Navigation::NextMatch => {
                if let Some(off) = self.search.next_match_offset(self.cursor) {
                    self.cursor = off;
                }
            }
            Navigation::PrevMatch => {
                if let Some(off) = self.search.prev_match_offset(self.cursor) {
                    self.cursor = off;
                }
            }
        }

        self.clamp_scroll();
        (self.cursor, self.scroll_row) != prev
    }

    /// Select the byte rendered at 0-based viewport cell `(col, row)`, toggle the
    /// search scope badge when clicking it in the search bar, or swap the left and
    /// right files when clicking the `⇄` control between the pane headers.
    ///
    /// Returns `true` when the cursor, file order, or search state changed.
    pub fn click(&mut self, col: usize, row: usize) -> bool {
        let layout = self.layout();
        if self.search.active
            && layout.status.contains(col, row)
            && let Some((start, end)) = search_scope_pill_x(layout.status, self.search.scope)
            && col >= start
            && col < end
        {
            self.search.scope = self.search.scope.next();
            self.refresh_search_matches(self.search.editing);
            return true;
        }

        if layout.is_swap_hit(col, row) {
            return self.swap_sides();
        }

        let Some(offset) = self.byte_offset_at(col, row) else {
            return false;
        };
        if offset == self.cursor {
            return false;
        }
        self.cursor = offset;
        self.clamp_scroll();
        true
    }

    /// Resolve a 0-based viewport cell `(col, row)` to its byte offset if it lies on
    /// a rendered hex or ASCII byte in either pane.
    fn byte_offset_at(&self, col: usize, row: usize) -> Option<usize> {
        let layout = self.layout();
        if layout.body_rows == 0 || self.diff.max_len() == 0 {
            return None;
        }

        let (pane, bytes_len) = if layout.left_pane.contains(col, row) {
            (layout.left_pane, self.diff.left.bytes.len())
        } else if layout.right_pane.contains(col, row) {
            (layout.right_pane, self.diff.right.bytes.len())
        } else {
            return None;
        };

        let vis_row = layout.data_row_at_y(pane, row)?;
        let byte_col = layout.byte_col_at_x(pane.inner(), col)?;
        let offset = (self.scroll_row + vis_row)
            .checked_mul(layout.stride)?
            .checked_add(byte_col)?;
        (offset < bytes_len).then_some(offset)
    }

    /// Render a complete static ANSI frame for the current state and viewport.
    ///
    /// Side-effect-free: never mutates scroll or carries interactive diff state.
    pub fn render_frame(&self) -> String {
        render::render_frame(self)
    }

    fn diff(&self) -> &DiffReport {
        &self.diff
    }

    fn scroll_row(&self) -> usize {
        self.scroll_row
    }

    pub(super) fn search(&self) -> &SearchState {
        &self.search
    }

    fn refresh_search_matches(&mut self, anchor_at_origin: bool) {
        self.search.matches = self.diff.find_string(&self.search.query, self.search.scope);
        if self.search.query.is_empty() {
            if anchor_at_origin {
                self.cursor = self
                    .search
                    .origin_cursor
                    .min(self.diff.max_len().saturating_sub(1));
                self.scroll_row = self.search.origin_scroll;
            }
        } else {
            let anchor = if anchor_at_origin {
                self.search.origin_cursor
            } else {
                self.cursor
            };
            if let Some(off) = self.search.first_match_from(anchor) {
                self.cursor = off;
            } else if anchor_at_origin {
                self.cursor = self
                    .search
                    .origin_cursor
                    .min(self.diff.max_len().saturating_sub(1));
                self.scroll_row = self.search.origin_scroll;
            }
        }
        self.clamp_scroll();
    }

    fn layout(&self) -> Layout {
        Layout::compute(self.diff.max_len(), self.width, self.height)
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
}

fn prev_char_boundary(s: &str, idx: usize) -> usize {
    let mut i = idx.min(s.len());
    while i > 0 {
        i -= 1;
        if s.is_char_boundary(i) {
            return i;
        }
    }
    0
}

fn next_char_boundary(s: &str, idx: usize) -> usize {
    let mut i = idx.min(s.len());
    while i < s.len() {
        i += 1;
        if s.is_char_boundary(i) {
            return i;
        }
    }
    s.len()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diff::FileData;
    use crate::viewer::canvas::test_ansi::{parse_ansi_cells, strip_ansi};
    use crate::viewer::canvas::{
        BG_CURSOR_DIFF, BG_CURSOR_EQ, BG_ELEVATED, BG_LEFT_TINT, BG_MATCH, BG_MATCH_ACTIVE,
        BG_SURFACE,
    };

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
    fn inspector_card_centers_contents_for_normal_and_empty_diffs() {
        let inspector_inner = |report: &DiffReport, width: usize| -> String {
            let viewer = Viewer::new(report.clone(), width, 24);
            let frame = strip_ansi(&viewer.render_frame());
            let lines: Vec<&str> = frame.lines().collect();
            // Bottom 4 lines: inspector top border, inspector body, inspector bottom border, status bar.
            let body = lines[lines.len() - 3];
            assert_eq!(body.chars().count(), width);
            let inner = body
                .strip_prefix('│')
                .and_then(|s| s.strip_suffix('│'))
                .expect("inspector borders");
            inner.to_string()
        };

        let assert_centered = |inner: &str| {
            let left_pad = inner.chars().take_while(|&c| c == ' ').count();
            let right_pad = inner.chars().rev().take_while(|&c| c == ' ').count();
            assert!(
                left_pad > 0 && right_pad > 0,
                "expected symmetric padding inside inspector: {inner:?}"
            );
            assert!(
                left_pad.abs_diff(right_pad) <= 1,
                "expected centered inspector contents (left={left_pad}, right={right_pad}): {inner:?}"
            );
        };

        let report = sample_report();
        for width in [90, 120, 160] {
            assert_centered(&inspector_inner(&report, width));
        }

        let empty = DiffReport::compute(
            FileData::from_bytes("a.bin", Vec::new()),
            FileData::from_bytes("b.bin", Vec::new()),
        );
        for width in [60, 120] {
            let inner = inspector_inner(&empty, width);
            assert!(inner.contains("Both files are empty (0 bytes)"));
            assert_centered(&inner);
        }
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
        assert!(Viewer::new(report.clone(), 0, 0).render_frame().is_empty());
        assert!(Viewer::new(report.clone(), 0, 10).render_frame().is_empty());
        assert!(Viewer::new(report.clone(), 10, 0).render_frame().is_empty());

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

    #[test]
    fn clicking_rendered_hex_and_ascii_bytes_moves_cursor_accurately_across_layouts() {
        // Distinct bytes so every cell's rendered text can be cross-checked against hit-testing.
        let left: Vec<u8> = (0..512usize).map(|i| (i % 256) as u8).collect();
        let right: Vec<u8> = (0..512usize).map(|i| ((i + 1) % 256) as u8).collect();
        let report = DiffReport::compute(
            FileData::from_bytes("left.bin", left.clone()),
            FileData::from_bytes("right.bin", right.clone()),
        );

        // Cover narrow 8B/row, tight 8B/row, comfy 8B/row, tight 16B/row, and comfy 16B/row.
        for &(w, h) in &[(60, 20), (80, 24), (100, 24), (148, 28), (170, 28)] {
            let mut viewer = Viewer::new(report.clone(), w, h);
            // Scroll down 2 rows so non-zero scroll_row is exercised too.
            assert!(viewer.navigate(Navigation::ScrollRows(2)));
            let layout = viewer.layout();
            let frame = strip_ansi(&viewer.render_frame());
            let grid: Vec<Vec<char>> = frame.lines().map(|l| l.chars().collect()).collect();

            for (pane, bytes) in [(layout.left_pane, &left), (layout.right_pane, &right)] {
                let inner = pane.inner();
                for vis_row in 0..layout.body_rows {
                    let y = inner.y + 1 + vis_row;
                    let base = (viewer.scroll_row() + vis_row) * layout.stride;
                    if base >= bytes.len() {
                        continue;
                    }

                    for byte_col in 0..layout.stride {
                        let expected_off = base + byte_col;
                        if expected_off >= bytes.len() {
                            continue;
                        }
                        let byte = bytes[expected_off];
                        let hex = format!("{byte:02X}");
                        let hi_x = layout.hex_byte_x(inner, byte_col);
                        let lo_x = hi_x + 1;
                        let asc_x = layout.ascii_byte_x(inner, byte_col);

                        if hi_x < inner.right() {
                            assert_eq!(grid[y][hi_x], hex.chars().next().unwrap());
                            assert_eq!(viewer.byte_offset_at(hi_x, y), Some(expected_off));
                            // Clicking moves cursor (or returns false if already selected).
                            let changed = viewer.click(hi_x, y);
                            assert_eq!(viewer.cursor(), expected_off);
                            assert!(
                                !viewer.click(hi_x, y),
                                "re-clicking cursor should not dirty"
                            );
                            let _ = changed;
                        }
                        if lo_x < inner.right() {
                            assert_eq!(grid[y][lo_x], hex.chars().nth(1).unwrap());
                            assert_eq!(viewer.byte_offset_at(lo_x, y), Some(expected_off));
                        }
                        if asc_x < inner.right() {
                            let expected_ch = if crate::diff::is_printable_ascii(byte) {
                                byte as char
                            } else {
                                '.'
                            };
                            assert_eq!(grid[y][asc_x], expected_ch);
                            assert_eq!(viewer.byte_offset_at(asc_x, y), Some(expected_off));
                        }
                    }

                    // Clicking inter-byte spaces, mid-gap, offset column, borders, and gutter yields None.
                    assert_eq!(viewer.byte_offset_at(pane.x, y), None);
                    assert_eq!(viewer.byte_offset_at(pane.right() - 1, y), None);
                    assert_eq!(viewer.byte_offset_at(inner.x + layout.pad, y), None);
                    let space_after_0 = layout.hex_byte_x(inner, 0) + 2;
                    assert_eq!(viewer.byte_offset_at(space_after_0, y), None);
                    if layout.stride == 16 {
                        let mid_gap_1 = layout.hex_byte_x(inner, 7) + 2;
                        let mid_gap_2 = layout.hex_byte_x(inner, 7) + 3;
                        assert_eq!(viewer.byte_offset_at(mid_gap_1, y), None);
                        assert_eq!(viewer.byte_offset_at(mid_gap_2, y), None);
                    }
                }

                // Header row, top border, and bottom border are not clickable bytes.
                assert_eq!(
                    viewer.byte_offset_at(layout.hex_byte_x(inner, 0), inner.y),
                    None
                );
                assert_eq!(
                    viewer.byte_offset_at(layout.hex_byte_x(inner, 0), pane.y),
                    None
                );
                assert_eq!(
                    viewer.byte_offset_at(layout.hex_byte_x(inner, 0), pane.bottom() - 1),
                    None
                );
            }

            // Summary, gutter, inspector, status bar, and out-of-bounds clicks are ignored.
            let prev = viewer.cursor();
            assert!(!viewer.click(5, 0));
            assert!(!viewer.click(layout.gutter.x, layout.gutter.y + 2));
            assert!(!viewer.click(5, h - 1));
            assert!(!viewer.click(w + 10, h + 10));
            assert_eq!(viewer.cursor(), prev);
        }
    }

    #[test]
    fn clicking_respects_eof_boundaries_and_empty_files() {
        // Left has 10 bytes, right has 24 bytes (asymmetric EOF).
        let report = DiffReport::compute(
            FileData::from_bytes("short.bin", vec![0x41; 10]),
            FileData::from_bytes("long.bin", vec![0x42; 24]),
        );
        let mut viewer = Viewer::new(report, 160, 24);
        let layout = viewer.layout();
        assert_eq!(layout.stride, 16);

        let left_inner = layout.left_pane.inner();
        let right_inner = layout.right_pane.inner();
        let row0_y = left_inner.y + 1;
        let row1_y = left_inner.y + 2;
        let row2_y = left_inner.y + 3; // '~' past max_len

        // Offset 12 exists in right pane (row 0, col 12) but is past EOF in left pane.
        assert!(!viewer.click(layout.hex_byte_x(left_inner, 12), row0_y));
        assert!(viewer.click(layout.hex_byte_x(right_inner, 12), row0_y));
        assert_eq!(viewer.cursor(), 12);

        // Offset 18 is on row 1 (<EOF> in left pane, present in right pane).
        assert!(!viewer.click(layout.hex_byte_x(left_inner, 2), row1_y));
        assert!(viewer.click(layout.ascii_byte_x(right_inner, 2), row1_y));
        assert_eq!(viewer.cursor(), 18);

        // Trailing '~' row and past-EOF slots in right pane are ignored.
        assert!(!viewer.click(layout.hex_byte_x(right_inner, 10), row1_y));
        assert!(!viewer.click(layout.hex_byte_x(right_inner, 0), row2_y));

        // Empty files ignore clicks safely.
        let empty = DiffReport::compute(
            FileData::from_bytes("a.bin", Vec::new()),
            FileData::from_bytes("b.bin", Vec::new()),
        );
        let mut empty_viewer = Viewer::new(empty, 120, 24);
        assert!(!empty_viewer.click(20, 6));
        assert_eq!(empty_viewer.cursor(), 0);
    }

    #[test]
    fn scroll_rows_shifts_viewport_and_clamps_cursor_into_view() {
        let mut viewer = Viewer::new(sample_report(), 120, 20);
        // Cursor starts at offset 4 (row 0, col 4).
        let layout = viewer.layout();
        assert_eq!(viewer.cursor(), 4);
        assert_eq!(viewer.scroll_row(), 0);

        // Scrolling up at top is a no-op.
        assert!(!viewer.navigate(Navigation::ScrollRows(-3)));

        // Scrolling down 3 rows shifts viewport and pulls cursor down to row 3, preserving col 4.
        assert!(viewer.navigate(Navigation::ScrollRows(3)));
        assert_eq!(viewer.scroll_row(), 3);
        assert_eq!(viewer.cursor(), 3 * layout.stride + 4);

        // Move cursor into the middle of the viewport, then scroll down 1 row: cursor stays put.
        assert!(viewer.navigate(Navigation::MoveRows(2)));
        let mid_cursor = viewer.cursor();
        assert!(viewer.navigate(Navigation::ScrollRows(1)));
        assert_eq!(viewer.scroll_row(), 4);
        assert_eq!(viewer.cursor(), mid_cursor);

        // Scrolling past bottom clamps to max_scroll, and further downward scrolling is a no-op.
        assert!(viewer.navigate(Navigation::ScrollRows(1000)));
        let max_scroll = layout.total_rows.saturating_sub(layout.body_rows);
        assert_eq!(viewer.scroll_row(), max_scroll);
        assert!(!viewer.navigate(Navigation::ScrollRows(3)));
    }

    #[test]
    fn string_search_jumps_edits_filters_scopes_and_restores_on_cancel() {
        let mut left = vec![0x20u8; 512];
        let mut right = left.clone();
        left[10..15].copy_from_slice(b"hello");
        right[240..245].copy_from_slice(b"hello");
        left[400..405].copy_from_slice(b"hello");
        right[400..405].copy_from_slice(b"hello");

        let report = DiffReport::compute(
            FileData::from_bytes("left.bin", left),
            FileData::from_bytes("right.bin", right),
        );
        let mut viewer = Viewer::new(report, 120, 24);
        assert!(viewer.navigate(Navigation::JumpStart));
        assert_eq!(viewer.cursor(), 0);

        // Open search and type "helo", move left, insert 'l' -> "hello".
        assert!(viewer.open_search());
        assert!(viewer.is_searching());
        assert!(viewer.has_active_search());
        for ch in ['h', 'e', 'l', 'o'] {
            assert!(viewer.handle_search(SearchAction::InsertChar(ch)));
        }
        assert_eq!(viewer.cursor(), 0); // "helo" not found -> stays at origin
        assert!(strip_ansi(&viewer.render_frame()).contains("No match"));

        assert!(viewer.handle_search(SearchAction::MoveInputLeft));
        assert!(viewer.handle_search(SearchAction::InsertChar('l')));
        assert_eq!(viewer.cursor(), 10); // live jump to first match (Left)
        let editing_frame = strip_ansi(&viewer.render_frame());
        assert!(editing_frame.contains("[BOTH]"));
        assert!(editing_frame.contains("1/3 (L)"));

        // Step matches forward and backward with wrap-around.
        assert!(viewer.handle_search(SearchAction::NextMatch));
        assert_eq!(viewer.cursor(), 240); // Right-only match (distant row scrolled into view)
        assert!(strip_ansi(&viewer.render_frame()).contains("2/3 (R)"));

        assert!(viewer.handle_search(SearchAction::NextMatch));
        assert_eq!(viewer.cursor(), 400); // Both panes match
        assert!(strip_ansi(&viewer.render_frame()).contains("3/3 (L+R)"));

        assert!(viewer.handle_search(SearchAction::NextMatch));
        assert_eq!(viewer.cursor(), 10); // wraps to first match

        assert!(viewer.handle_search(SearchAction::PrevMatch));
        assert_eq!(viewer.cursor(), 400); // wraps to last match

        // Switch scope to RIGHT only -> matches are [240, 400].
        assert!(viewer.handle_search(SearchAction::PrevScope));
        assert_eq!(viewer.cursor(), 240);
        let right_frame = strip_ansi(&viewer.render_frame());
        assert!(right_frame.contains("[RIGHT]"));
        assert!(right_frame.contains("1/2"));

        // Confirm search and step using normal-mode Navigation::NextMatch / PrevMatch.
        assert!(viewer.handle_search(SearchAction::Confirm));
        assert!(!viewer.is_searching());
        assert!(viewer.has_active_search());
        assert_eq!(viewer.cursor(), 240);
        assert!(viewer.navigate(Navigation::NextMatch));
        assert_eq!(viewer.cursor(), 400);
        assert!(viewer.navigate(Navigation::PrevMatch));
        assert_eq!(viewer.cursor(), 240);

        // Clicking the scope badge in committed search bar cycles scope (RIGHT -> BOTH).
        let layout = viewer.layout();
        assert!(viewer.click(layout.status.x + 8, layout.status.y));
        assert!(strip_ansi(&viewer.render_frame()).contains("[BOTH]"));

        // Clear search restores normal status bar.
        assert!(viewer.clear_search());
        assert!(!viewer.has_active_search());
        assert!(!viewer.clear_search());

        // Start a new search from offset 240, type "hello", then Cancel restores cursor 240.
        assert!(viewer.open_search());
        assert!(viewer.handle_search(SearchAction::NextScope)); // LEFT: [10, 400]
        for ch in "hello".chars() {
            assert!(viewer.handle_search(SearchAction::InsertChar(ch)));
        }
        assert_eq!(viewer.cursor(), 400); // first match >= origin 240
        assert!(viewer.handle_search(SearchAction::Cancel));
        assert!(!viewer.is_searching());
        assert!(!viewer.has_active_search());
        assert_eq!(viewer.cursor(), 240);

        // Input editing helpers: Home, Delete, End, Backspace, ClearInput.
        assert!(viewer.open_search());
        for ch in "abc".chars() {
            assert!(viewer.handle_search(SearchAction::InsertChar(ch)));
        }
        assert!(viewer.handle_search(SearchAction::MoveInputHome));
        assert!(!viewer.handle_search(SearchAction::MoveInputLeft));
        assert!(viewer.handle_search(SearchAction::Delete)); // "bc"
        assert!(viewer.handle_search(SearchAction::MoveInputEnd));
        assert!(!viewer.handle_search(SearchAction::MoveInputRight));
        assert!(viewer.handle_search(SearchAction::Backspace)); // "b"
        assert!(viewer.handle_search(SearchAction::ClearInput)); // ""
        assert!(!viewer.handle_search(SearchAction::ClearInput));
        assert!(viewer.handle_search(SearchAction::Confirm)); // empty confirm clears active search
        assert!(!viewer.has_active_search());
    }

    #[test]
    fn search_highlights_only_matching_pane_and_preserves_cursor_and_frame_dimensions() {
        let mut left = vec![0x20u8; 64];
        let mut right = vec![0x20u8; 64];
        // "cat" at offset 2 in left only, and "cat" at offset 10 in both.
        left[2..5].copy_from_slice(b"cat");
        left[10..13].copy_from_slice(b"cat");
        right[10..13].copy_from_slice(b"cat");

        let report = DiffReport::compute(
            FileData::from_bytes("l.bin", left),
            FileData::from_bytes("r.bin", right),
        );
        let mut viewer = Viewer::new(report, 160, 24);
        assert!(viewer.open_search());
        for ch in "cat".chars() {
            assert!(viewer.handle_search(SearchAction::InsertChar(ch)));
        }
        assert_eq!(viewer.cursor(), 2);

        let layout = viewer.layout();
        let frame = viewer.render_frame();
        let lines: Vec<&str> = frame.split('\n').collect();
        let row_y = layout.left_pane.inner().y + 1;
        let cells = parse_ansi_cells(lines[row_y]);

        let left_inner = layout.left_pane.inner();
        let right_inner = layout.right_pane.inner();

        // Active match at offset 2..5 exists only in LEFT pane:
        // byte 2 is cursor (diff -> BG_CURSOR_DIFF), byte 3 in left has BG_MATCH_ACTIVE,
        // byte 3 in right is NOT highlighted as a match.
        assert_eq!(
            cells[layout.hex_byte_x(left_inner, 2)].bg,
            Some(BG_CURSOR_DIFF)
        );
        assert_eq!(
            cells[layout.hex_byte_x(left_inner, 3)].bg,
            Some(BG_MATCH_ACTIVE)
        );
        assert_eq!(
            cells[layout.ascii_byte_x(left_inner, 3)].bg,
            Some(BG_MATCH_ACTIVE)
        );
        assert_ne!(
            cells[layout.hex_byte_x(right_inner, 3)].bg,
            Some(BG_MATCH_ACTIVE)
        );
        assert_ne!(cells[layout.hex_byte_x(right_inner, 3)].bg, Some(BG_MATCH));

        // Second match at offset 10..13 exists in BOTH panes -> BG_MATCH in both panes.
        assert_eq!(cells[layout.hex_byte_x(left_inner, 10)].bg, Some(BG_MATCH));
        assert_eq!(cells[layout.hex_byte_x(right_inner, 10)].bg, Some(BG_MATCH));

        // Jump to second match (equal bytes) -> cursor gets BG_CURSOR_EQ, rest gets BG_MATCH_ACTIVE in both.
        assert!(viewer.handle_search(SearchAction::NextMatch));
        assert_eq!(viewer.cursor(), 10);
        let cells2 = parse_ansi_cells(viewer.render_frame().split('\n').nth(row_y).unwrap());
        assert_eq!(
            cells2[layout.hex_byte_x(left_inner, 10)].bg,
            Some(BG_CURSOR_EQ)
        );
        assert_eq!(
            cells2[layout.hex_byte_x(left_inner, 11)].bg,
            Some(BG_MATCH_ACTIVE)
        );
        assert_eq!(
            cells2[layout.hex_byte_x(right_inner, 11)].bg,
            Some(BG_MATCH_ACTIVE)
        );

        // Verify exact frame dimensions across tiny and wide viewports in both editing and committed modes,
        // including a query longer than the input field.
        for ch in "0123456789abcdefghijklmnopqrstuvwxyz".chars() {
            viewer.handle_search(SearchAction::InsertChar(ch));
        }
        for committed in [false, true] {
            if committed {
                viewer.handle_search(SearchAction::Confirm);
            }
            for &(w, h) in &[(1, 1), (4, 2), (12, 4), (40, 6), (80, 24), (160, 24)] {
                viewer.resize(w, h);
                let out = viewer.render_frame();
                let out_lines: Vec<&str> = out.split('\n').collect();
                assert_eq!(out_lines.len(), h, "height mismatch at {w}x{h}");
                for (idx, line) in out_lines.iter().enumerate() {
                    assert_eq!(
                        strip_ansi(line).chars().count(),
                        w,
                        "width mismatch on line {idx} at {w}x{h}"
                    );
                }
            }
        }
    }

    #[test]
    fn swap_sides_flips_panes_summary_inspector_active_search_and_gutter_click() {
        let mut left = vec![0x20u8; 32];
        let mut right = vec![0x20u8; 36];
        left[2..5].copy_from_slice(b"cat");
        left[10..13].copy_from_slice(b"cat");
        right[10..13].copy_from_slice(b"cat");
        right[20..23].copy_from_slice(b"cat");
        right[32..36].copy_from_slice(&[0xDE, 0xAD, 0xBE, 0xEF]);

        let report = DiffReport::compute(
            FileData::from_bytes("orig.bin", left),
            FileData::from_bytes("mod.bin", right),
        );
        let mut viewer = Viewer::new(report, 160, 24);
        assert_eq!(viewer.cursor(), 2);

        let before_frame = viewer.render_frame();
        let before_plain = strip_ansi(&before_frame);
        assert!(before_plain.contains("LEFT · orig.bin"));
        assert!(before_plain.contains("RIGHT · mod.bin"));
        assert!(before_plain.contains("+4 B"));
        assert!(before_plain.contains("ADD:1"));
        assert!(before_plain.contains("DEL:0"));
        assert!(before_plain.contains("L:0x63 (01100011 'c') → R:0x20 (00100000 ' ')"));
        assert!(before_plain.contains("⇄"));

        // Clicking the swap control in the gutter header swaps sides without moving cursor.
        let layout = viewer.layout();
        let (swap_x, swap_y) = layout.swap_indicator_pos().expect("swap control visible");
        assert!(viewer.click(swap_x, swap_y));
        assert_eq!(viewer.cursor(), 2);

        let after_plain = strip_ansi(&viewer.render_frame());
        assert!(after_plain.contains("LEFT · mod.bin"));
        assert!(after_plain.contains("RIGHT · orig.bin"));
        assert!(after_plain.contains("-4 B"));
        assert!(after_plain.contains("ADD:0"));
        assert!(after_plain.contains("DEL:1"));
        assert!(after_plain.contains("L:0x20 (00100000 ' ') → R:0x63 (01100011 'c')"));

        // Non-header gutter cells do not trigger a swap.
        assert!(!viewer.click(swap_x, swap_y + 1));
        assert!(!viewer.click(swap_x, swap_y + 2));

        // Swapping back via swap_sides() restores the exact original ANSI frame.
        assert!(viewer.swap_sides());
        assert_eq!(viewer.render_frame(), before_frame);

        // Tail byte inspector flips between EOF+ADD and EOF-DEL.
        assert!(viewer.navigate(Navigation::JumpEnd));
        assert_eq!(viewer.cursor(), 35);
        assert!(strip_ansi(&viewer.render_frame()).contains("EOF+ADD"));
        assert!(viewer.swap_sides());
        assert!(strip_ansi(&viewer.render_frame()).contains("EOF-DEL"));
        assert!(viewer.swap_sides());

        // Active search with BOTH scope flips match sides and moves highlights to the opposite pane.
        assert!(viewer.navigate(Navigation::JumpStart));
        assert!(viewer.open_search());
        for ch in "cat".chars() {
            assert!(viewer.handle_search(SearchAction::InsertChar(ch)));
        }
        assert!(viewer.handle_search(SearchAction::Confirm));
        assert_eq!(viewer.cursor(), 2);
        assert!(strip_ansi(&viewer.render_frame()).contains("1/3 (L)"));

        assert!(viewer.swap_sides());
        assert_eq!(viewer.cursor(), 2);
        let swapped_search_frame = viewer.render_frame();
        assert!(strip_ansi(&swapped_search_frame).contains("1/3 (R)"));
        let row_y = layout.left_pane.inner().y + 1;
        let cells = parse_ansi_cells(swapped_search_frame.split('\n').nth(row_y).unwrap());
        let left_inner = layout.left_pane.inner();
        let right_inner = layout.right_pane.inner();
        // Byte 3 of "cat" is now highlighted on the RIGHT pane instead of LEFT.
        assert_eq!(
            cells[layout.hex_byte_x(right_inner, 3)].bg,
            Some(BG_MATCH_ACTIVE)
        );
        assert_ne!(
            cells[layout.hex_byte_x(left_inner, 3)].bg,
            Some(BG_MATCH_ACTIVE)
        );
        assert_ne!(cells[layout.hex_byte_x(left_inner, 3)].bg, Some(BG_MATCH));

        // Active search with single-file scope flips LEFT <-> RIGHT to follow the swapped file.
        assert!(viewer.open_search());
        assert!(viewer.handle_search(SearchAction::NextScope)); // LEFT (mod.bin: 10, 20)
        for ch in "cat".chars() {
            assert!(viewer.handle_search(SearchAction::InsertChar(ch)));
        }
        assert!(viewer.handle_search(SearchAction::Confirm));
        assert_eq!(viewer.cursor(), 10);
        assert!(strip_ansi(&viewer.render_frame()).contains("[LEFT]"));
        assert!(strip_ansi(&viewer.render_frame()).contains("1/2"));

        assert!(viewer.swap_sides());
        assert_eq!(viewer.cursor(), 10);
        let flipped_scope_plain = strip_ansi(&viewer.render_frame());
        assert!(flipped_scope_plain.contains("[RIGHT]"));
        assert!(flipped_scope_plain.contains("1/2"));

        // Tight 80-col layout (gutter_w == 1) also renders clickable `⇄`.
        assert!(viewer.clear_search());
        assert!(viewer.resize(80, 24));
        let tight_layout = viewer.layout();
        let (tx, ty) = tight_layout
            .swap_indicator_pos()
            .expect("tight swap control");
        assert!(strip_ansi(&viewer.render_frame()).contains("LEFT · orig.bin"));
        assert!(viewer.click(tx, ty));
        assert!(strip_ansi(&viewer.render_frame()).contains("LEFT · mod.bin"));
    }
}
