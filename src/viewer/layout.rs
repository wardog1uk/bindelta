use crate::diff::{DiffReport, Endianness, SearchScope};

use super::SearchMode;
use super::render::endian_badge;

pub(super) const INSPECTOR_TITLE_LEFT: &str = "CURSOR INSPECTOR";
pub(super) const INSPECTOR_TITLE_SEP: &str = " · ";
pub(super) const SEARCH_BRAND_LABEL: &str = " FIND ";

const INSPECTOR_ENDIAN_BADGE_W: usize = {
    let le = endian_badge(Endianness::Little).len();
    let be = endian_badge(Endianness::Big).len();
    assert!(le == be);
    le
};

/// Axis-aligned cell rectangle in viewport coordinates.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Rect {
    pub x: usize,
    pub y: usize,
    pub w: usize,
    pub h: usize,
}

impl Rect {
    pub const EMPTY: Self = Self {
        x: 0,
        y: 0,
        w: 0,
        h: 0,
    };

    pub const fn new(x: usize, y: usize, w: usize, h: usize) -> Self {
        Self { x, y, w, h }
    }

    pub const fn is_empty(self) -> bool {
        self.w == 0 || self.h == 0
    }

    pub const fn right(self) -> usize {
        self.x + self.w
    }

    pub const fn bottom(self) -> usize {
        self.y + self.h
    }

    pub const fn contains(self, x: usize, y: usize) -> bool {
        x >= self.x && x < self.right() && y >= self.y && y < self.bottom()
    }

    /// Interior rectangle inset by a 1-cell border on every edge.
    pub const fn inner(self) -> Self {
        if self.w <= 2 || self.h <= 2 {
            Self::EMPTY
        } else {
            Self {
                x: self.x + 1,
                y: self.y + 1,
                w: self.w - 2,
                h: self.h - 2,
            }
        }
    }
}

/// Horizontal single-row rectangle clipped to `[x, right)`.
const fn clipped_row_rect(x: usize, y: usize, w: usize, right: usize) -> Rect {
    if x >= right || w == 0 {
        return Rect::EMPTY;
    }
    let avail = right - x;
    let clipped_w = if w < avail { w } else { avail };
    Rect::new(x, y, clipped_w, 1)
}

/// Cell geometry for a bordered box's top or bottom border row, shared between
/// `Canvas::draw_border_row` and interactive chrome placement (such as the
/// inspector endianness badge).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct BorderRowLayout {
    pub left_corner_x: usize,
    pub right_corner_x: usize,
    pub y: usize,
    pub has_left: bool,
    pub left_label: Rect,
    pub dashes_start: usize,
    pub dashes_end: usize,
    pub right_label: Rect,
}

impl BorderRowLayout {
    /// Width of border chrome around a title (`"─ " + label + " "` or `" " + label + " ─"`).
    const LABEL_CHROME_W: usize = 3;

    pub(super) const fn compute(
        box_rect: Rect,
        y: usize,
        left_label_w: usize,
        right_label_w: usize,
    ) -> Self {
        if box_rect.is_empty() || box_rect.w < 4 || box_rect.h < 2 {
            return Self {
                left_corner_x: 0,
                right_corner_x: 0,
                y: 0,
                has_left: false,
                left_label: Rect::EMPTY,
                dashes_start: 0,
                dashes_end: 0,
                right_label: Rect::EMPTY,
            };
        }

        let inner_x = box_rect.x + 1;
        let inner_w = box_rect.w - 2;
        let inner_end = inner_x + inner_w;

        let lw = if left_label_w == 0 {
            0
        } else {
            left_label_w + Self::LABEL_CHROME_W
        };
        let mut rw = if right_label_w == 0 {
            0
        } else {
            right_label_w + Self::LABEL_CHROME_W
        };
        if lw + rw > inner_w {
            rw = 0;
        }

        let left_label = if lw > 0 {
            clipped_row_rect(inner_x + 2, y, left_label_w, inner_end)
        } else {
            Rect::EMPTY
        };
        let dashes_start = if inner_x + lw < inner_end {
            inner_x + lw
        } else {
            inner_end
        };
        let dashes_end = inner_end.saturating_sub(rw);
        let right_label = if rw > 0 {
            Rect::new(dashes_end + 1, y, right_label_w, 1)
        } else {
            Rect::EMPTY
        };

        Self {
            left_corner_x: box_rect.x,
            right_corner_x: inner_end,
            y,
            has_left: lw > 0,
            left_label,
            dashes_start,
            dashes_end,
            right_label,
        }
    }
}

/// Formatted text segments for the Summary card body row, shared by layout geometry
/// and rendering so minimap bounds and painted text cannot diverge.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct SummaryBarText {
    pub pct: String,
    pub changed: String,
    pub modified: String,
    pub string: String,
    pub added: String,
    pub deleted: String,
}

impl SummaryBarText {
    pub(super) fn from_diff(diff: &DiffReport) -> Self {
        Self {
            pct: format!(" {:.1}%", diff.identical_pct),
            changed: format!("{}B Δ", diff.total_changed_bytes),
            modified: format!("MOD:{}", diff.counts.modified),
            string: format!("STR:{}", diff.counts.string),
            added: format!("ADD:{}", diff.counts.added),
            deleted: format!("DEL:{}", diff.counts.deleted),
        }
    }

    pub(super) fn left_width(&self) -> usize {
        self.pct.chars().count()
    }

    pub(super) fn right_width(&self, sep: &str) -> usize {
        let sep_w = sep.chars().count();
        self.changed.chars().count()
            + sep_w
            + 1 // "│"
            + sep_w
            + self.modified.chars().count()
            + sep_w
            + self.string.chars().count()
            + sep_w
            + self.added.chars().count()
            + sep_w
            + self.deleted.chars().count()
            + 1 // trailing " "
    }
}

/// Computed geometry for the Summary card and its clickable spatial diff minimap bar.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct SummaryLayout {
    pub outer: Rect,
    pub inner: Rect,
    pub minimap: Rect,
    pub right_x: usize,
    pub left_w: usize,
    pub right_w: usize,
    pub wide_sep: bool,
}

impl SummaryLayout {
    fn compute(outer: Rect, wide_sep: bool, diff: &DiffReport) -> Self {
        let inner = outer.inner();
        if inner.is_empty() {
            return Self {
                outer,
                inner: Rect::EMPTY,
                minimap: Rect::EMPTY,
                right_x: 0,
                left_w: 0,
                right_w: 0,
                wide_sep,
            };
        }

        let sep = if wide_sep { "  " } else { " " };
        let text = SummaryBarText::from_diff(diff);
        let left_w = text.left_width();
        let right_w = text.right_width(sep);
        let bar_w = inner.w.saturating_sub(left_w + right_w + 2);

        let (minimap, right_x) = if bar_w > 0 {
            let minimap = clipped_row_rect(inner.x + left_w + 1, inner.y, bar_w, inner.right());
            let right_x = (minimap.right() + 1).min(inner.right());
            (minimap, right_x)
        } else {
            let right_x = (inner.x + left_w + 1).min(inner.right());
            (Rect::EMPTY, right_x)
        };

        Self {
            outer,
            inner,
            minimap,
            right_x,
            left_w,
            right_w,
            wide_sep,
        }
    }

    pub(super) const fn sep(self) -> &'static str {
        if self.wide_sep { "  " } else { " " }
    }

    /// Bucket index (`0..minimap.w`) containing `cursor`, or `None` when the minimap
    /// is hidden or the files are empty.
    pub(super) fn minimap_cursor_bucket(self, cursor: usize, max_len: usize) -> Option<usize> {
        if max_len == 0 || self.minimap.is_empty() {
            return None;
        }
        let bucket = ((cursor as u128 * self.minimap.w as u128) / max_len as u128) as usize;
        Some(bucket.min(self.minimap.w - 1))
    }

    /// Resolve a viewport click `(col, row)` inside the minimap bar to a target byte offset.
    pub(super) fn minimap_offset_at(self, col: usize, row: usize, max_len: usize) -> Option<usize> {
        if max_len == 0 || !self.minimap.contains(col, row) {
            return None;
        }
        let off = ((((col - self.minimap.x) as u128 * 2 + 1) * max_len as u128)
            / (self.minimap.w as u128 * 2)) as usize;
        Some(off.min(max_len - 1))
    }
}

/// Side of the dual-pane hex/ASCII grid.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PaneSide {
    Left,
    Right,
}

/// Geometry for a single hex+ASCII file pane, shared by header/row painting and click hit-testing.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct PaneLayout {
    pub outer: Rect,
    pub inner: Rect,
    /// Visible data rows area inside `inner` (row 0 sits at `data_rows.y`).
    pub data_rows: Rect,
    pub offset_x: usize,
    pub hex_x: usize,
    pub hex_w: usize,
    pub ascii_x: usize,
    pub stride: usize,
}

impl PaneLayout {
    const fn compute(
        outer: Rect,
        offset_digits: usize,
        stride: usize,
        body_rows: usize,
        pad: usize,
        asc_sep: usize,
    ) -> Self {
        let inner = outer.inner();
        let hex_w = hex_area_width(stride);
        if inner.is_empty() {
            return Self {
                outer,
                inner: Rect::EMPTY,
                data_rows: Rect::EMPTY,
                offset_x: 0,
                hex_x: 0,
                hex_w,
                ascii_x: 0,
                stride,
            };
        }

        let max_data_h = inner.h.saturating_sub(1);
        let data_h = if body_rows < max_data_h {
            body_rows
        } else {
            max_data_h
        };
        let data_rows = if data_h > 0 {
            Rect::new(inner.x, inner.y + 1, inner.w, data_h)
        } else {
            Rect::EMPTY
        };

        let offset_x = inner.x + pad;
        let hex_x = offset_x + offset_digits + 1;
        let ascii_x = hex_x + hex_w + asc_sep;

        Self {
            outer,
            inner,
            data_rows,
            offset_x,
            hex_x,
            hex_w,
            ascii_x,
            stride,
        }
    }

    pub(super) const fn header_y(self) -> usize {
        self.inner.y
    }

    /// X coordinate of the first hex digit for `byte_col` (`0..self.stride`).
    pub(super) const fn hex_byte_x(self, byte_col: usize) -> usize {
        let mid_gap = if self.stride == 16 && byte_col >= 8 {
            1
        } else {
            0
        };
        self.hex_x + byte_col * 3 + mid_gap
    }

    /// X coordinate of the ASCII character for `byte_col` (`0..self.stride`).
    pub(super) const fn ascii_byte_x(self, byte_col: usize) -> usize {
        self.ascii_x + byte_col
    }

    /// Byte column (`0..self.stride`) at viewport column `x` within `self.inner`,
    /// matching either hex nibble or the corresponding ASCII cell.
    pub(super) fn byte_col_at_x(self, x: usize) -> Option<usize> {
        if self.inner.is_empty() || x < self.inner.x || x >= self.inner.right() {
            return None;
        }

        if x >= self.hex_x && x < self.hex_x + self.hex_w {
            let rel = x - self.hex_x;
            if self.stride == 16 {
                if rel < 23 {
                    return (rel % 3 < 2).then_some(rel / 3);
                }
                if rel >= 25 {
                    let adj = rel - 25;
                    return (adj % 3 < 2).then_some(8 + adj / 3);
                }
                return None;
            }
            return (rel % 3 < 2).then_some(rel / 3);
        }

        if x >= self.ascii_x && x < self.ascii_x + self.stride {
            return Some(x - self.ascii_x);
        }

        None
    }

    /// Resolve a viewport cell `(col, row)` inside `self.data_rows` to `(vis_row, byte_col)`.
    pub(super) fn byte_cell_at(self, col: usize, row: usize) -> Option<(usize, usize)> {
        if !self.data_rows.contains(col, row) {
            return None;
        }
        let vis_row = row - self.data_rows.y;
        let byte_col = self.byte_col_at_x(col)?;
        Some((vis_row, byte_col))
    }
}

/// Geometry for the central gutter between the dual panes and its clickable swap (`⇄`) control.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct GutterLayout {
    pub outer: Rect,
    pub center_x: usize,
    pub swap_hit: Rect,
    pub swap_icon: Option<(usize, usize)>,
    pub header_divider: Option<(usize, usize)>,
}

impl GutterLayout {
    const fn compute(outer: Rect, left_pane_w: usize, wide_gutter: bool) -> Self {
        if outer.is_empty() {
            return Self {
                outer: Rect::EMPTY,
                center_x: 0,
                swap_hit: Rect::EMPTY,
                swap_icon: None,
                header_divider: None,
            };
        }
        let center_x = outer.x + if wide_gutter { 1 } else { 0 };
        let has_header = outer.h >= 2;
        let (swap_hit, swap_icon) = if has_header && left_pane_w >= 4 {
            (
                Rect::new(outer.x, outer.y, outer.w, 1),
                Some((center_x, outer.y)),
            )
        } else {
            (Rect::EMPTY, None)
        };
        let header_divider = if has_header {
            Some((center_x, outer.y + 1))
        } else {
            None
        };

        Self {
            outer,
            center_x,
            swap_hit,
            swap_icon,
            header_divider,
        }
    }
}

/// Which right-side title variant fits in the Cursor Inspector card's top border.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum InspectorTitleMode {
    None,
    Compact,
    Full,
}

/// Computed geometry and responsive flags for the Cursor Inspector card and its
/// clickable `[LE]`/`[BE]` endianness badge.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct InspectorLayout {
    pub outer: Rect,
    pub inner: Rect,
    pub endian_badge: Rect,
    pub show_u32: bool,
    pub wide_bits: bool,
    pub wide_extra: bool,
}

impl InspectorLayout {
    const fn compute(outer: Rect, viewport_width: usize) -> Self {
        let inner = outer.inner();
        let endian_badge = BorderRowLayout::compute(
            outer,
            outer.y,
            INSPECTOR_TITLE_LEFT.len(),
            INSPECTOR_ENDIAN_BADGE_W,
        )
        .right_label;

        Self {
            outer,
            inner,
            endian_badge,
            show_u32: viewport_width >= 104,
            wide_bits: viewport_width >= 134,
            wide_extra: viewport_width >= 156,
        }
    }

    /// Determine whether the inspector top border fits the full `"<hunk> · [LE]"` title,
    /// the compact `"[LE]"` badge only, or neither.
    pub(super) fn title_mode(self, hunk_info_chars: usize) -> InspectorTitleMode {
        if self.endian_badge.is_empty() {
            return InspectorTitleMode::None;
        }
        let full_right_w =
            hunk_info_chars + INSPECTOR_TITLE_SEP.chars().count() + INSPECTOR_ENDIAN_BADGE_W;
        let full = BorderRowLayout::compute(
            self.outer,
            self.outer.y,
            INSPECTOR_TITLE_LEFT.len(),
            full_right_w,
        );
        if !full.right_label.is_empty() {
            InspectorTitleMode::Full
        } else {
            InspectorTitleMode::Compact
        }
    }
}

/// Horizontal regions for the interactive and committed search status bars.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct SearchBarLayout {
    pub brand: Rect,
    pub scope_pill: Rect,
    pub mode_pill: Rect,
    pub edit_input_x: usize,
    pub committed_prefix_x: usize,
    pub committed_query_x: usize,
}

impl SearchBarLayout {
    pub(super) const fn compute(status: Rect, scope: SearchScope, mode: SearchMode) -> Self {
        if status.is_empty() {
            return Self {
                brand: Rect::EMPTY,
                scope_pill: Rect::EMPTY,
                mode_pill: Rect::EMPTY,
                edit_input_x: 0,
                committed_prefix_x: 0,
                committed_query_x: 0,
            };
        }

        let y = status.y;
        let right = status.right();

        let brand_x = status.x;
        let brand_w = SEARCH_BRAND_LABEL.len();
        let brand = clipped_row_rect(brand_x, y, brand_w, right);

        let scope_x = brand_x + brand_w + 1;
        let scope_w = scope.label().len() + 2;
        let scope_pill = clipped_row_rect(scope_x, y, scope_w, right);

        let mode_x = scope_x + scope_w + 1;
        let mode_w = mode.label().len() + 2;
        let mode_pill = clipped_row_rect(mode_x, y, mode_w, right);

        let after_mode_x = mode_x + mode_w;
        let edit_input_x = if after_mode_x + 1 < right {
            after_mode_x + 1
        } else {
            right
        };
        let committed_prefix_x = if after_mode_x < right {
            after_mode_x
        } else {
            right
        };
        let committed_query_x = if after_mode_x + 2 < right {
            after_mode_x + 2
        } else {
            right
        };

        Self {
            brand,
            scope_pill,
            mode_pill,
            edit_input_x,
            committed_prefix_x,
            committed_query_x,
        }
    }
}

/// Display context needed to resolve state-dependent interactive chrome targets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct ChromeContext {
    pub max_len: usize,
    pub search_bar: Option<(SearchScope, SearchMode)>,
}

/// Interactive chrome or byte-grid target resolved from viewport coordinates `(col, row)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum HitTarget {
    SearchScopePill,
    SearchModePill,
    SummaryMinimap {
        offset: usize,
    },
    InspectorEndianBadge,
    SwapSides,
    PaneByte {
        side: PaneSide,
        vis_row: usize,
        byte_col: usize,
    },
}

/// Computed viewport geometry and interactive chrome targets shared by scroll clamping,
/// pagination, rendering, and hit-testing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Layout {
    pub width: usize,
    pub height: usize,
    pub offset_digits: usize,
    pub stride: usize,
    pub body_rows: usize,
    pub total_rows: usize,
    pub data_y: usize,
    pub summary: SummaryLayout,
    pub left_pane: PaneLayout,
    pub gutter: GutterLayout,
    pub right_pane: PaneLayout,
    pub inspector: InspectorLayout,
    pub status: Rect,
}

impl Layout {
    /// Compute all responsive layout metrics, section rectangles, chrome targets, and
    /// breakpoints for `diff` at `width` x `height`.
    pub(super) fn compute(diff: &DiffReport, width: usize, height: usize) -> Self {
        let max_len = diff.aligned_len();
        let offset_digits = offset_digits(max_len);
        let (_, tight_16_total) = pane_widths(offset_digits, 16);
        let stride = if width >= tight_16_total { 16 } else { 8 };

        let total_rows = if max_len == 0 {
            0
        } else {
            max_len.div_ceil(stride)
        };

        if width == 0 || height == 0 {
            return Self {
                width,
                height,
                offset_digits,
                stride,
                body_rows: 0,
                total_rows,
                data_y: 0,
                summary: SummaryLayout::default(),
                left_pane: PaneLayout::compute(Rect::EMPTY, offset_digits, stride, 0, 0, 1),
                gutter: GutterLayout::default(),
                right_pane: PaneLayout::compute(Rect::EMPTY, offset_digits, stride, 0, 0, 1),
                inspector: InspectorLayout::default(),
                status: Rect::EMPTY,
            };
        }

        const BOX_CHROME_ROWS: usize = 2;
        const HEX_HEADER_ROWS: usize = 1;

        let has_status = height > 1;
        let view_height = if has_status { height - 1 } else { height };
        let kpi_h = if view_height >= 12 { 3 } else { 0 };
        let insp_h = if view_height >= 10 { 3 } else { 0 };
        let main_h = view_height.saturating_sub(kpi_h + insp_h);
        let body_rows = main_h.saturating_sub(BOX_CHROME_ROWS + HEX_HEADER_ROWS);

        let (comfy_box_w, comfy_total) = comfy_pane_widths(offset_digits, stride);
        let (tight_box_w, tight_total) = pane_widths(offset_digits, stride);

        let (pane_w, gutter_w, pad, asc_sep) = if width >= comfy_total {
            (comfy_box_w, 3usize, 1usize, 2usize)
        } else if width >= tight_total {
            (tight_box_w, 1usize, 0usize, 1usize)
        } else {
            (width.saturating_sub(1) / 2, 1usize, 0usize, 1usize)
        };

        let summary_rect = if kpi_h > 0 {
            Rect::new(0, 0, width, kpi_h)
        } else {
            Rect::EMPTY
        };

        let main_y = kpi_h;
        let data_y = if main_h > 0 { main_y + 2 } else { 0 };
        let paired_w = pane_w * 2 + gutter_w;
        let left_margin = width.saturating_sub(paired_w) / 2;
        let (left_rect, gutter_rect, right_rect) = if main_h > 0 {
            (
                Rect::new(left_margin, main_y, pane_w, main_h),
                Rect::new(left_margin + pane_w, main_y, gutter_w, main_h),
                Rect::new(left_margin + pane_w + gutter_w, main_y, pane_w, main_h),
            )
        } else {
            (Rect::EMPTY, Rect::EMPTY, Rect::EMPTY)
        };

        let inspector_rect = if insp_h > 0 {
            Rect::new(0, main_y + main_h, width, insp_h)
        } else {
            Rect::EMPTY
        };

        let status = if has_status {
            Rect::new(0, height - 1, width, 1)
        } else {
            Rect::EMPTY
        };

        let wide_gutter = gutter_w >= 3;
        let wide_summary_sep = width >= 96;

        Self {
            width,
            height,
            offset_digits,
            stride,
            body_rows,
            total_rows,
            data_y,
            summary: SummaryLayout::compute(summary_rect, wide_summary_sep, diff),
            left_pane: PaneLayout::compute(
                left_rect,
                offset_digits,
                stride,
                body_rows,
                pad,
                asc_sep,
            ),
            gutter: GutterLayout::compute(gutter_rect, left_rect.w, wide_gutter),
            right_pane: PaneLayout::compute(
                right_rect,
                offset_digits,
                stride,
                body_rows,
                pad,
                asc_sep,
            ),
            inspector: InspectorLayout::compute(inspector_rect, width),
            status,
        }
    }

    /// Viewport row Y coordinate for visible data row `vis_row` (`0..self.body_rows`).
    pub(super) const fn data_row_y(&self, vis_row: usize) -> usize {
        self.data_y + vis_row
    }

    /// Compute the search status bar pill and input geometry for `(scope, mode)`.
    pub(super) const fn search_bar(&self, scope: SearchScope, mode: SearchMode) -> SearchBarLayout {
        SearchBarLayout::compute(self.status, scope, mode)
    }

    /// Resolve a viewport cell `(col, row)` inside either pane's byte grid to
    /// `(side, vis_row, byte_col)`.
    pub(super) fn pane_byte_at(&self, col: usize, row: usize) -> Option<(PaneSide, usize, usize)> {
        if let Some((vis_row, byte_col)) = self.left_pane.byte_cell_at(col, row) {
            return Some((PaneSide::Left, vis_row, byte_col));
        }
        if let Some((vis_row, byte_col)) = self.right_pane.byte_cell_at(col, row) {
            return Some((PaneSide::Right, vis_row, byte_col));
        }
        None
    }

    /// Resolve a 0-based viewport click `(col, row)` against all shared chrome and
    /// dual-pane byte grid regions.
    pub(super) fn hit_test(&self, col: usize, row: usize, ctx: ChromeContext) -> Option<HitTarget> {
        if let Some((scope, mode)) = ctx.search_bar {
            let bar = self.search_bar(scope, mode);
            if bar.scope_pill.contains(col, row) {
                return Some(HitTarget::SearchScopePill);
            }
            if bar.mode_pill.contains(col, row) {
                return Some(HitTarget::SearchModePill);
            }
        }

        if let Some(offset) = self.summary.minimap_offset_at(col, row, ctx.max_len) {
            return Some(HitTarget::SummaryMinimap { offset });
        }

        if self.inspector.endian_badge.contains(col, row) {
            return Some(HitTarget::InspectorEndianBadge);
        }

        if self.gutter.swap_hit.contains(col, row) {
            return Some(HitTarget::SwapSides);
        }

        if let Some((side, vis_row, byte_col)) = self.pane_byte_at(col, row) {
            return Some(HitTarget::PaneByte {
                side,
                vis_row,
                byte_col,
            });
        }

        None
    }
}

/// Width in cells of the hex byte columns for a given `stride`.
const fn hex_area_width(stride: usize) -> usize {
    if stride == 16 { 48 } else { 23 }
}

/// Tight single-pane box width and combined dual-pane width for a given `stride`.
const fn pane_widths(offset_digits: usize, stride: usize) -> (usize, usize) {
    let hex_w = hex_area_width(stride);
    let box_w = (offset_digits + 1 + hex_w + 1 + stride) + 2;
    (box_w, box_w * 2 + 1)
}

/// Comfortable single-pane box width (with lead padding and wider ASCII/gutter spacing)
/// and combined dual-pane width for a given `stride`.
const fn comfy_pane_widths(offset_digits: usize, stride: usize) -> (usize, usize) {
    let hex_w = hex_area_width(stride);
    let box_w = (offset_digits + 1 + hex_w + 2 + stride + 2) + 2;
    (box_w, box_w * 2 + 3)
}

/// Hex digit width required to render file offsets cleanly (`4`, `6`, or `8`).
pub(super) fn offset_digits(max_len: usize) -> usize {
    let max_off = max_len.saturating_sub(1);
    if max_off <= 0xFFFF {
        4
    } else if max_off <= 0xFF_FFFF {
        6
    } else {
        8
    }
}
