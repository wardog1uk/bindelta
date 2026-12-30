use crate::diff::DiffReport;

/// A virtual display row shown inside the dual hex/ASCII panes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum DisplayRow {
    /// Actual file row index (`base = file_row * stride`).
    Data(usize),
    /// Collapsed run of unchanged rows between differing regions.
    Fold { skipped_rows: usize },
}

/// Layout and file-bound dimensions required by [`RowProjection`] operations.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct RowGeometry {
    pub stride: usize,
    pub max_len: usize,
    pub total_rows: usize,
    pub body_rows: usize,
}

impl RowGeometry {
    pub fn new(stride: usize, max_len: usize, total_rows: usize, body_rows: usize) -> Self {
        Self {
            stride: stride.max(1),
            max_len,
            total_rows,
            body_rows,
        }
    }

    fn offset(self, file_row: usize, col: usize) -> usize {
        file_row
            .saturating_mul(self.stride)
            .saturating_add(col)
            .min(self.max_len.saturating_sub(1))
    }

    fn row_end(self, file_row: usize) -> usize {
        file_row
            .saturating_add(1)
            .saturating_mul(self.stride)
            .saturating_sub(1)
            .min(self.max_len.saturating_sub(1))
    }
}

/// Unified full-view and diff-only folded row projection owned by [`super::Viewer`].
///
/// Caches folded display rows, sorted differing file-row indices, and their parallel
/// display-row offsets per stride using an explicit `Option<usize>` validity sentinel,
/// so identical files never recompute diff rows repeatedly and all cursor/scroll lookups
/// run in O(log N) time with zero per-keypress heap allocations.
#[derive(Debug, Clone, Default)]
pub(super) struct RowProjection {
    diff_only: bool,
    cached_stride: Option<usize>,
    display_rows: Vec<DisplayRow>,
    data_rows: Vec<usize>,
    data_display_indices: Vec<usize>,
}

impl RowProjection {
    pub fn is_diff_only(&self) -> bool {
        self.diff_only
    }

    /// Enable or disable diff-only folded mode, populating the stride cache if needed.
    pub fn set_diff_only(&mut self, enabled: bool, diff: &DiffReport, geom: RowGeometry) {
        self.diff_only = enabled;
        if enabled {
            self.ensure_cache(diff, geom);
        }
    }

    /// Refresh cached diff rows when the layout stride changes while diff-only mode is active.
    pub fn sync_layout(&mut self, diff: &DiffReport, geom: RowGeometry) {
        if self.diff_only {
            self.ensure_cache(diff, geom);
        }
    }

    /// Clear cached diff-only projection rows (for example after switching diff mode).
    pub fn invalidate(&mut self) {
        self.cached_stride = None;
        self.display_rows.clear();
        self.data_rows.clear();
        self.data_display_indices.clear();
    }

    /// Populate the diff-only projection cache for `geom.stride` if not already cached.
    ///
    /// Returns `true` when the cache was rebuilt and `false` on a cache hit.
    fn ensure_cache(&mut self, diff: &DiffReport, geom: RowGeometry) -> bool {
        let stride = geom.stride.max(1);
        if self.cached_stride == Some(stride) {
            return false;
        }
        self.cached_stride = Some(stride);
        self.display_rows.clear();
        self.data_rows.clear();
        self.data_display_indices.clear();

        let diff_rows = diff.diff_rows(stride);
        if diff_rows.is_empty() {
            return true;
        }

        self.data_rows.reserve(diff_rows.len());
        self.data_display_indices.reserve(diff_rows.len());

        if diff_rows[0] > 0 {
            self.display_rows.push(DisplayRow::Fold {
                skipped_rows: diff_rows[0],
            });
        }
        for (i, &file_row) in diff_rows.iter().enumerate() {
            if i > 0 && file_row > diff_rows[i - 1] + 1 {
                self.display_rows.push(DisplayRow::Fold {
                    skipped_rows: file_row - diff_rows[i - 1] - 1,
                });
            }
            let disp_idx = self.display_rows.len();
            self.display_rows.push(DisplayRow::Data(file_row));
            self.data_rows.push(file_row);
            self.data_display_indices.push(disp_idx);
        }
        if let Some(&last) = diff_rows.last()
            && last + 1 < geom.total_rows
        {
            self.display_rows.push(DisplayRow::Fold {
                skipped_rows: geom.total_rows - (last + 1),
            });
        }
        true
    }

    /// Exit diff-only mode if `offset` lies on an unchanged (folded) file row.
    pub fn exit_diff_only_if_hidden(&mut self, offset: usize, geom: RowGeometry) {
        if self.diff_only {
            let file_row = offset / geom.stride;
            if self.display_index_of(file_row, geom.total_rows).is_none() {
                self.diff_only = false;
            }
        }
    }

    /// Total number of virtual display rows (including fold dividers in diff-only mode).
    pub fn display_len(&self, total_rows: usize) -> usize {
        if self.diff_only {
            self.display_rows.len()
        } else {
            total_rows
        }
    }

    /// Whether at least one addressable data row exists in the current projection.
    pub fn has_data_rows(&self, total_rows: usize) -> bool {
        self.data_row_count(total_rows) > 0
    }

    /// Virtual display row at `display_idx`, or `None` past the end of the projection.
    pub fn display_row_at(&self, display_idx: usize, total_rows: usize) -> Option<DisplayRow> {
        if self.diff_only {
            self.display_rows.get(display_idx).copied()
        } else {
            (display_idx < total_rows).then_some(DisplayRow::Data(display_idx))
        }
    }

    /// File row index rendered at `display_idx`, or `None` for fold dividers / out-of-range rows.
    pub fn file_row_at_display(&self, display_idx: usize, total_rows: usize) -> Option<usize> {
        match self.display_row_at(display_idx, total_rows)? {
            DisplayRow::Data(file_row) => Some(file_row),
            DisplayRow::Fold { .. } => None,
        }
    }

    /// Display-row index of `file_row` in O(1) (full view) or O(log N) (diff-only view).
    pub fn display_index_of(&self, file_row: usize, total_rows: usize) -> Option<usize> {
        if self.diff_only {
            self.data_rows
                .binary_search(&file_row)
                .ok()
                .map(|pos| self.data_display_indices[pos])
        } else {
            (file_row < total_rows).then_some(file_row)
        }
    }

    /// Snap `cursor` to the nearest visible differing file row when diff-only mode is active
    /// and `cursor` currently sits on an unchanged folded row (preserving byte column).
    pub fn snap_cursor(&self, cursor: usize, geom: RowGeometry) -> usize {
        if !self.diff_only || geom.max_len == 0 {
            return cursor;
        }
        let cur_file_row = cursor / geom.stride;
        if self
            .display_index_of(cur_file_row, geom.total_rows)
            .is_some()
        {
            return cursor;
        }
        let Some(target_row) = self.nearest_diff_file_row(cur_file_row) else {
            return cursor;
        };
        geom.offset(target_row, cursor % geom.stride)
    }

    /// Step the cursor by `delta` bytes across addressable data rows.
    pub fn step_bytes(&self, cursor: usize, delta: isize, geom: RowGeometry) -> usize {
        let count = self.data_row_count(geom.total_rows);
        if geom.max_len == 0 || count == 0 || delta == 0 {
            return cursor;
        }
        let cur_row = cursor / geom.stride;
        let cur_col = cursor % geom.stride;
        let cur_pos = self.data_pos_of(cur_row, count);
        let max_virt = (count - 1)
            .saturating_mul(geom.stride)
            .saturating_add(geom.stride - 1);
        let virt = cur_pos.saturating_mul(geom.stride).saturating_add(cur_col);
        let new_virt = if delta < 0 {
            virt.saturating_sub(delta.unsigned_abs())
        } else {
            virt.saturating_add(delta as usize).min(max_virt)
        };
        geom.offset(
            self.data_row_at(new_virt / geom.stride),
            new_virt % geom.stride,
        )
    }

    /// Step the cursor by `row_delta` addressable data rows, preserving byte column.
    pub fn step_rows(&self, cursor: usize, row_delta: isize, geom: RowGeometry) -> usize {
        let count = self.data_row_count(geom.total_rows);
        if geom.max_len == 0 || count == 0 || row_delta == 0 {
            return cursor;
        }
        let cur_row = cursor / geom.stride;
        let cur_col = cursor % geom.stride;
        let cur_pos = self.data_pos_of(cur_row, count);

        let target_pos = if row_delta < 0 {
            cur_pos.saturating_sub(row_delta.unsigned_abs())
        } else {
            cur_pos.saturating_add(row_delta as usize).min(count - 1)
        };
        geom.offset(self.data_row_at(target_pos), cur_col)
    }

    /// First addressable byte offset in the current projection.
    pub fn first_offset(&self, geom: RowGeometry) -> Option<usize> {
        let count = self.data_row_count(geom.total_rows);
        if geom.max_len == 0 || count == 0 {
            return None;
        }
        Some(geom.offset(self.data_row_at(0), 0))
    }

    /// Last addressable byte offset in the current projection.
    pub fn last_offset(&self, geom: RowGeometry) -> Option<usize> {
        let count = self.data_row_count(geom.total_rows);
        if geom.max_len == 0 || count == 0 {
            return None;
        }
        Some(geom.row_end(self.data_row_at(count - 1)))
    }

    /// Scroll the viewport by `row_delta` display rows and pull `cursor` into the visible
    /// window (preserving byte column) if scrolling moved it out of view.
    pub fn scroll_viewport(
        &self,
        scroll_row: usize,
        cursor: usize,
        row_delta: isize,
        geom: RowGeometry,
    ) -> (usize, usize) {
        let disp_len = self.display_len(geom.total_rows);
        if geom.body_rows == 0 || geom.max_len == 0 || disp_len == 0 {
            return (scroll_row, cursor);
        }
        let max_scroll = disp_len.saturating_sub(geom.body_rows);
        let new_scroll = if row_delta < 0 {
            scroll_row.saturating_sub(row_delta.unsigned_abs())
        } else {
            scroll_row
                .saturating_add(row_delta as usize)
                .min(max_scroll)
        };

        let cur_file_row = cursor / geom.stride;
        let cur_disp = self
            .display_index_of(cur_file_row, geom.total_rows)
            .unwrap_or(0);
        let max_vis = (new_scroll + geom.body_rows)
            .min(disp_len)
            .saturating_sub(1);
        if cur_disp < new_scroll || cur_disp > max_vis {
            let target_row = if cur_disp < new_scroll {
                (new_scroll..=max_vis).find_map(|d| self.file_row_at_display(d, geom.total_rows))
            } else {
                (new_scroll..=max_vis)
                    .rev()
                    .find_map(|d| self.file_row_at_display(d, geom.total_rows))
            };
            if let Some(fr) = target_row {
                return (new_scroll, geom.offset(fr, cursor % geom.stride));
            }
        }

        (new_scroll, cursor)
    }

    /// Clamp `scroll_row` to valid display bounds and keep `cursor` inside the visible window.
    pub fn clamp_scroll(&self, scroll_row: usize, cursor: usize, geom: RowGeometry) -> usize {
        if geom.body_rows == 0 || geom.max_len == 0 {
            return 0;
        }
        let disp_len = self.display_len(geom.total_rows);
        let max_scroll = disp_len.saturating_sub(geom.body_rows);
        let mut clamped = scroll_row.min(max_scroll);

        let cursor_file_row = cursor / geom.stride;
        if let Some(cursor_disp) = self.display_index_of(cursor_file_row, geom.total_rows) {
            if cursor_disp < clamped {
                clamped = cursor_disp;
            } else if cursor_disp >= clamped + geom.body_rows {
                clamped = (cursor_disp + 1 - geom.body_rows).min(max_scroll);
            }
        }
        clamped
    }

    fn data_row_count(&self, total_rows: usize) -> usize {
        if self.diff_only {
            self.data_rows.len()
        } else {
            total_rows
        }
    }

    fn data_row_at(&self, pos: usize) -> usize {
        if self.diff_only {
            self.data_rows[pos]
        } else {
            pos
        }
    }

    fn data_pos_of(&self, file_row: usize, count: usize) -> usize {
        if self.diff_only {
            self.data_rows
                .binary_search(&file_row)
                .unwrap_or_else(|i| i.min(count - 1))
        } else {
            file_row.min(count - 1)
        }
    }

    fn nearest_diff_file_row(&self, target_row: usize) -> Option<usize> {
        if self.data_rows.is_empty() {
            return None;
        }
        match self.data_rows.binary_search(&target_row) {
            Ok(i) => Some(self.data_rows[i]),
            Err(0) => Some(self.data_rows[0]),
            Err(i) if i == self.data_rows.len() => self.data_rows.last().copied(),
            Err(i) => {
                let lo = self.data_rows[i - 1];
                let hi = self.data_rows[i];
                if target_row - lo <= hi - target_row {
                    Some(lo)
                } else {
                    Some(hi)
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diff::FileData;

    #[test]
    fn identical_files_cache_sentinel_avoids_redundant_rebuilds() {
        let report = DiffReport::compute(
            FileData::from_bytes("a.bin", vec![0x42; 512]),
            FileData::from_bytes("b.bin", vec![0x42; 512]),
        );
        let mut proj = RowProjection::default();
        assert_eq!(proj.cached_stride, None);

        let geom16 = RowGeometry::new(16, 512, 32, 10);
        let geom8 = RowGeometry::new(8, 512, 64, 10);

        // First build populates sentinel even though display_rows/data_rows are empty.
        assert!(proj.ensure_cache(&report, geom16));
        assert_eq!(proj.cached_stride, Some(16));
        assert!(proj.display_rows.is_empty());
        assert!(proj.data_rows.is_empty());

        // Subsequent calls at the same stride are O(1) cache hits (no rebuild).
        assert!(!proj.ensure_cache(&report, geom16));
        assert!(!proj.ensure_cache(&report, geom16));

        // Changing stride triggers exactly one rebuild and then caches again.
        assert!(proj.ensure_cache(&report, geom8));
        assert_eq!(proj.cached_stride, Some(8));
        assert!(!proj.ensure_cache(&report, geom8));
    }

    #[test]
    fn binary_search_lookup_and_nearest_row_snapping_handle_folds_and_ties() {
        let left = vec![0x11u8; 256]; // 16 rows at stride 16
        let mut right = left.clone();
        // Differing file rows: 2, 6, 12 -> display rows:
        // [0] Fold(2), [1] Data(2), [2] Fold(3), [3] Data(6), [4] Fold(5), [5] Data(12), [6] Fold(3)
        right[2 * 16] = 0xAA;
        right[6 * 16] = 0xBB;
        right[12 * 16] = 0xCC;

        let report = DiffReport::compute(
            FileData::from_bytes("a.bin", left),
            FileData::from_bytes("b.bin", right),
        );
        let mut proj = RowProjection::default();
        proj.set_diff_only(true, &report, RowGeometry::new(16, 256, 16, 10));

        assert_eq!(proj.display_len(16), 7);
        assert_eq!(proj.display_index_of(2, 16), Some(1));
        assert_eq!(proj.display_index_of(6, 16), Some(3));
        assert_eq!(proj.display_index_of(12, 16), Some(5));
        assert_eq!(proj.display_index_of(4, 16), None);

        // Nearest row snapping: below first, exact tie (row 4 equidistant from 2 & 6 -> prefers 2),
        // closer to upper (row 10 -> 12), above last (row 15 -> 12).
        assert_eq!(proj.nearest_diff_file_row(0), Some(2));
        assert_eq!(proj.nearest_diff_file_row(4), Some(2));
        assert_eq!(proj.nearest_diff_file_row(5), Some(6));
        assert_eq!(proj.nearest_diff_file_row(10), Some(12));
        assert_eq!(proj.nearest_diff_file_row(15), Some(12));
    }
}
