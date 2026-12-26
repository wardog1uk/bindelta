use crate::diff::{DiffReport, SearchScope};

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

/// Computed viewport geometry and responsive flags shared by scroll clamping,
/// pagination, and rendering.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Layout {
    pub width: usize,
    pub height: usize,
    pub offset_digits: usize,
    pub stride: usize,
    pub body_rows: usize,
    pub pad: usize,
    pub asc_sep: usize,
    pub total_rows: usize,
    pub summary: Rect,
    pub left_pane: Rect,
    pub gutter: Rect,
    pub right_pane: Rect,
    pub inspector: Rect,
    pub status: Rect,
    pub wide_gutter: bool,
    pub wide_summary_sep: bool,
    pub show_inspector_u32: bool,
    pub wide_inspector_bits: bool,
    pub wide_inspector_extra: bool,
}

impl Layout {
    /// Compute all responsive layout metrics, section rectangles, and breakpoints
    /// for a diff of length `max_len` at `width` x `height`.
    pub(super) fn compute(max_len: usize, width: usize, height: usize) -> Self {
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
                pad: 0,
                asc_sep: 1,
                total_rows,
                summary: Rect::EMPTY,
                left_pane: Rect::EMPTY,
                gutter: Rect::EMPTY,
                right_pane: Rect::EMPTY,
                inspector: Rect::EMPTY,
                status: Rect::EMPTY,
                wide_gutter: false,
                wide_summary_sep: false,
                show_inspector_u32: false,
                wide_inspector_bits: false,
                wide_inspector_extra: false,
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

        let summary = if kpi_h > 0 {
            Rect::new(0, 0, width, kpi_h)
        } else {
            Rect::EMPTY
        };

        let main_y = kpi_h;
        let paired_w = pane_w * 2 + gutter_w;
        let left_margin = width.saturating_sub(paired_w) / 2;
        let (left_pane, gutter, right_pane) = if main_h > 0 {
            (
                Rect::new(left_margin, main_y, pane_w, main_h),
                Rect::new(left_margin + pane_w, main_y, gutter_w, main_h),
                Rect::new(left_margin + pane_w + gutter_w, main_y, pane_w, main_h),
            )
        } else {
            (Rect::EMPTY, Rect::EMPTY, Rect::EMPTY)
        };

        let inspector = if insp_h > 0 {
            Rect::new(0, main_y + main_h, width, insp_h)
        } else {
            Rect::EMPTY
        };

        let status = if has_status {
            Rect::new(0, height - 1, width, 1)
        } else {
            Rect::EMPTY
        };

        Self {
            width,
            height,
            offset_digits,
            stride,
            body_rows,
            pad,
            asc_sep,
            total_rows,
            summary,
            left_pane,
            gutter,
            right_pane,
            inspector,
            status,
            wide_gutter: gutter_w >= 3,
            wide_summary_sep: width >= 96,
            show_inspector_u32: width >= 104,
            wide_inspector_bits: width >= 134,
            wide_inspector_extra: width >= 156,
        }
    }

    /// X coordinate of the first hex digit for `byte_col` (`0..self.stride`) inside `inner`.
    pub(super) fn hex_byte_x(&self, inner: Rect, byte_col: usize) -> usize {
        let hex_start = inner.x + self.pad + self.offset_digits + 1;
        let mid_gap = usize::from(self.stride == 16 && byte_col >= 8);
        hex_start + byte_col * 3 + mid_gap
    }

    /// X coordinate of the ASCII character for `byte_col` (`0..self.stride`) inside `inner`.
    pub(super) fn ascii_byte_x(&self, inner: Rect, byte_col: usize) -> usize {
        let hex_start = inner.x + self.pad + self.offset_digits + 1;
        let ascii_start = hex_start + hex_area_width(self.stride) + self.asc_sep;
        ascii_start + byte_col
    }

    /// Viewport cell `(x, y)` of the swap control (`⇄`) in the central gutter
    /// header, or `None` when the panes are too small to draw borders.
    pub(super) fn swap_indicator_pos(&self) -> Option<(usize, usize)> {
        if self.gutter.is_empty() || self.gutter.h < 2 || self.left_pane.w < 4 {
            return None;
        }
        Some((self.gutter.x + usize::from(self.wide_gutter), self.gutter.y))
    }

    /// Whether 0-based viewport cell `(col, row)` hits the clickable swap control
    /// in the central gutter header.
    pub(super) fn is_swap_hit(&self, col: usize, row: usize) -> bool {
        self.swap_indicator_pos().is_some()
            && row == self.gutter.y
            && col >= self.gutter.x
            && col < self.gutter.right()
    }

    /// X column range `[start, end)` of the clickable `[LE]`/`[BE]` endianness badge
    /// in the Cursor Inspector card's top border, or `None` when the card is collapsed
    /// or too narrow to display the badge.
    pub(super) fn inspector_endian_badge_x(&self) -> Option<(usize, usize)> {
        let r = self.inspector;
        if r.is_empty() || r.w < 4 || r.h < 2 {
            return None;
        }
        // Left title is "CURSOR INSPECTOR" (16 chars -> lw = 19).
        // Compact right title is "[LE]"/"[BE]" (4 chars -> rw = 7).
        // Border inner width is r.w - 2; badge fits when 19 + 7 <= r.w - 2.
        if r.w - 2 < 26 {
            return None;
        }
        let inner_end = r.x + r.w - 1;
        // `Canvas::draw_border_row` places `title_right` followed by " ─" before `╮` at `inner_end`.
        // The 4-cell "[LE]"/"[BE]" badge is always the trailing element of `title_right`.
        let end = inner_end - 2;
        let start = end - 4;
        Some((start, end))
    }

    /// Whether 0-based viewport cell `(col, row)` hits the clickable `[LE]`/`[BE]` badge
    /// in the Cursor Inspector card's top border.
    pub(super) fn is_endian_badge_hit(&self, col: usize, row: usize) -> bool {
        row == self.inspector.y
            && self
                .inspector_endian_badge_x()
                .is_some_and(|(start, end)| col >= start && col < end)
    }

    /// X column range `[start, end)` of the clickable spatial diff minimap bar inside
    /// the Summary card's body row, or `None` when the summary card is collapsed or too
    /// narrow to display the bar.
    pub(super) fn summary_minimap_x(&self, diff: &DiffReport) -> Option<(usize, usize)> {
        let inner = self.summary.inner();
        if inner.is_empty() {
            return None;
        }
        let sep_w = if self.wide_summary_sep { 2 } else { 1 };
        // Left span: " {:.1}%"
        let left_w = format!(" {:.1}%", diff.identical_pct).len();
        // Right spans: "{changed}B Δ" + sep + "│" + sep + "MOD:m" + sep + "STR:s" + sep + "ADD:a" + sep + "DEL:d" + " "
        let right_w = decimal_len(diff.total_changed_bytes)
            + 3 // "B Δ" (3 display cells)
            + sep_w
            + 1 // "│"
            + sep_w
            + 4 + decimal_len(diff.counts.modified)
            + sep_w
            + 4 + decimal_len(diff.counts.string)
            + sep_w
            + 4 + decimal_len(diff.counts.added)
            + sep_w
            + 4 + decimal_len(diff.counts.deleted)
            + 1; // trailing " "
        let bar_w = inner.w.saturating_sub(left_w + right_w + 2);
        if bar_w == 0 {
            return None;
        }
        let start = inner.x + left_w + 1;
        let end = (start + bar_w).min(inner.right());
        (start < end).then_some((start, end))
    }

    /// Visible data row index (`0..self.body_rows`) at viewport row `y` within `pane`.
    pub(super) fn data_row_at_y(&self, pane: Rect, y: usize) -> Option<usize> {
        let inner = pane.inner();
        if inner.is_empty() || self.body_rows == 0 {
            return None;
        }
        // `inner.y` is the hex column header; data rows start on `inner.y + 1`.
        let data_y = inner.y + 1;
        if y >= data_y && y < data_y + self.body_rows && y < inner.bottom() {
            Some(y - data_y)
        } else {
            None
        }
    }

    /// Byte column (`0..self.stride`) at viewport column `x` within a pane's `inner` rectangle,
    /// matching either hex nibble or the corresponding ASCII cell.
    pub(super) fn byte_col_at_x(&self, inner: Rect, x: usize) -> Option<usize> {
        if inner.is_empty() || x < inner.x || x >= inner.right() {
            return None;
        }

        let hex_start = inner.x + self.pad + self.offset_digits + 1;
        let hex_w = hex_area_width(self.stride);

        if x >= hex_start && x < hex_start + hex_w {
            let rel = x - hex_start;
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

        let ascii_start = hex_start + hex_w + self.asc_sep;
        if x >= ascii_start && x < ascii_start + self.stride {
            return Some(x - ascii_start);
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

/// X column range `[start, end)` of the `[BOTH]` / `[LEFT]` / `[RIGHT]` scope badge
/// inside the search status bar.
pub(super) fn search_scope_pill_x(status: Rect, scope: SearchScope) -> Option<(usize, usize)> {
    if status.is_empty() {
        return None;
    }
    // Layout: " FIND " (6) + " " (1) + "[SCOPE]" (2 + scope.label().len())
    let start = status.x + 7;
    let end = start + scope.label().len() + 2;
    (start < status.right()).then_some((start, end.min(status.right())))
}

/// X column range `[start, end)` of the `[STR]` / `[HEX]` search mode badge inside
/// the search status bar (positioned immediately after the scope badge).
pub(super) fn search_mode_pill_x(status: Rect, scope: SearchScope) -> Option<(usize, usize)> {
    let (_, scope_end) = search_scope_pill_x(status, scope)?;
    // One space after `[SCOPE]`, then `[STR]` / `[HEX]` (5 cells).
    let start = scope_end + 1;
    let end = start + 5;
    (start < status.right()).then_some((start, end.min(status.right())))
}

const fn decimal_len(mut n: usize) -> usize {
    let mut digits = 1;
    while n >= 10 {
        n /= 10;
        digits += 1;
    }
    digits
}
