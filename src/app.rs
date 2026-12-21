use crate::diff::DiffReport;

/// User navigation and lifecycle actions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Quit,
    MoveBytes(isize),
    MoveRows(isize),
    PageUp,
    PageDown,
    JumpStart,
    JumpEnd,
    NextHunk,
    PrevHunk,
}

/// Interactive viewer state derived from a [`DiffReport`].
#[derive(Debug, Clone)]
pub struct AppState {
    pub diff: DiffReport,
    pub cursor: usize,
    pub scroll_row: usize,
}

impl AppState {
    /// Initialize viewer state, positioning the cursor on the first hunk if any.
    pub fn new(diff: DiffReport) -> Self {
        let cursor = diff.hunks.first().map_or(0, |h| h.start);
        Self {
            diff,
            cursor,
            scroll_row: 0,
        }
    }

    /// Bytes rendered per row in each side-by-side pane for the given terminal width.
    pub fn stride_for_width(&self, width: usize) -> usize {
        let min_16_width = 2 * (self.diff.offset_digits() + 48 + 16 + 4) + 1;
        if width >= min_16_width { 16 } else { 8 }
    }

    /// Number of visible hex data rows inside the dual panes for a terminal height.
    pub fn body_rows_for_height(&self, height: usize) -> usize {
        let view_height = height.saturating_sub(1).max(1);
        let kpi_h = if view_height >= 12 { 3 } else { 0 };
        let insp_h = if view_height >= 10 { 3 } else { 0 };
        let main_h = view_height.saturating_sub(kpi_h + insp_h);
        main_h.saturating_sub(3)
    }

    /// Index of the hunk currently containing `self.cursor`, if any.
    pub fn active_hunk_index(&self) -> Option<usize> {
        self.diff
            .hunks
            .iter()
            .position(|h| self.cursor >= h.start && self.cursor < h.end)
    }

    /// Keep `self.scroll_row` adjusted so `self.cursor` remains visible.
    pub fn clamp_scroll(&mut self, stride: usize, visible_rows: usize) {
        if visible_rows == 0 || self.diff.max_len() == 0 {
            self.scroll_row = 0;
            return;
        }
        let stride = stride.max(1);
        let cursor_row = self.cursor / stride;
        if cursor_row < self.scroll_row {
            self.scroll_row = cursor_row;
        } else if cursor_row >= self.scroll_row + visible_rows {
            self.scroll_row = cursor_row + 1 - visible_rows;
        }
    }

    /// Apply an [`Action`] and return `false` when the viewer should exit.
    pub fn apply(&mut self, action: Action, width: usize, height: usize) -> bool {
        let stride = self.stride_for_width(width);
        let body_rows = self.body_rows_for_height(height);

        match action {
            Action::Quit => return false,
            Action::MoveBytes(delta) => self.move_cursor_by(delta),
            Action::MoveRows(rows) => {
                let delta = rows.saturating_mul(stride as isize);
                self.move_cursor_by(delta);
            }
            Action::PageUp => {
                let step = body_rows.max(1).saturating_mul(stride);
                self.cursor = self.cursor.saturating_sub(step);
            }
            Action::PageDown => {
                let step = body_rows.max(1).saturating_mul(stride);
                let max_idx = self.diff.max_len().saturating_sub(1);
                self.cursor = self.cursor.saturating_add(step).min(max_idx);
            }
            Action::JumpStart => {
                self.cursor = 0;
            }
            Action::JumpEnd => {
                self.cursor = self.diff.max_len().saturating_sub(1);
            }
            Action::NextHunk => self.jump_next_hunk(),
            Action::PrevHunk => self.jump_prev_hunk(),
        }

        self.clamp_scroll(stride, body_rows);
        true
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diff::FileData;

    fn sample_state() -> AppState {
        let left = vec![0u8; 256];
        let mut right = left.clone();
        right[4] = 0xAA;
        right[64] = 0xBB;
        right[200] = 0xCC;
        let report = DiffReport::compute(
            FileData::from_bytes("a.bin", left),
            FileData::from_bytes("b.bin", right),
        );
        AppState::new(report)
    }

    #[test]
    fn empty_files_never_underflow_or_panic() {
        let report = DiffReport::compute(
            FileData::from_bytes("a.bin", Vec::new()),
            FileData::from_bytes("b.bin", Vec::new()),
        );
        let mut state = AppState::new(report);
        assert_eq!(state.cursor, 0);
        assert!(state.apply(Action::MoveBytes(-5), 80, 24));
        assert!(state.apply(Action::MoveBytes(10), 80, 24));
        assert!(state.apply(Action::PageDown, 80, 24));
        assert!(state.apply(Action::JumpEnd, 80, 24));
        assert!(state.apply(Action::NextHunk, 80, 24));
        assert!(state.apply(Action::PrevHunk, 80, 24));
        assert_eq!(state.cursor, 0);
        assert_eq!(state.scroll_row, 0);
    }

    #[test]
    fn next_and_prev_hunk_wrap_around() {
        let mut state = sample_state();
        assert_eq!(state.cursor, 4);

        assert!(state.apply(Action::NextHunk, 120, 32));
        assert_eq!(state.cursor, 64);

        assert!(state.apply(Action::NextHunk, 120, 32));
        assert_eq!(state.cursor, 200);

        // Wrap to first hunk
        assert!(state.apply(Action::NextHunk, 120, 32));
        assert_eq!(state.cursor, 4);

        // Wrap backwards to last hunk
        assert!(state.apply(Action::PrevHunk, 120, 32));
        assert_eq!(state.cursor, 200);

        assert!(state.apply(Action::PrevHunk, 120, 32));
        assert_eq!(state.cursor, 64);
    }

    #[test]
    fn page_jump_and_quit_behave_correctly() {
        let mut state = sample_state();
        assert!(state.apply(Action::JumpStart, 120, 32));
        assert_eq!(state.cursor, 0);

        assert!(state.apply(Action::PageDown, 120, 32));
        assert!(state.cursor > 0);

        assert!(state.apply(Action::PageUp, 120, 32));
        assert_eq!(state.cursor, 0);

        assert!(state.apply(Action::JumpEnd, 120, 32));
        assert_eq!(state.cursor, 255);

        assert!(!state.apply(Action::Quit, 120, 32));
    }
}
