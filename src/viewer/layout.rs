/// Computed viewport geometry shared by scroll clamping, pagination, and rendering.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Layout {
    pub width: usize,
    pub height: usize,
    pub view_height: usize,
    pub offset_digits: usize,
    pub stride: usize,
    pub kpi_h: usize,
    pub insp_h: usize,
    pub main_h: usize,
    pub body_rows: usize,
    pub pane_w: usize,
    pub gutter_w: usize,
    pub pad: usize,
    pub asc_sep: usize,
    pub total_rows: usize,
}

impl Layout {
    /// Compute all responsive layout metrics for a diff of length `max_len` at `width` x `height`.
    pub(super) fn compute(max_len: usize, width: usize, height: usize) -> Self {
        let offset_digits = offset_digits(max_len);
        let min_16_width = 2 * (offset_digits + 48 + 16 + 4) + 1;
        let stride = if width >= min_16_width { 16 } else { 8 };

        let view_height = height.saturating_sub(1).max(1);
        let kpi_h = if view_height >= 12 { 3 } else { 0 };
        let insp_h = if view_height >= 10 { 3 } else { 0 };
        let main_h = view_height.saturating_sub(kpi_h + insp_h);
        let body_rows = main_h.saturating_sub(3);

        let hex_w = if stride == 16 { 48usize } else { 23usize };
        let asc_w = stride;
        let comfy_box_w = (offset_digits + 1 + hex_w + 2 + asc_w + 2) + 2;
        let comfy_total = comfy_box_w * 2 + 3;
        let tight_box_w = (offset_digits + 1 + hex_w + 1 + asc_w) + 2;
        let tight_total = tight_box_w * 2 + 1;

        let (pane_w, gutter_w, pad, asc_sep) = if width >= comfy_total {
            (comfy_box_w, 3usize, 1usize, 2usize)
        } else if width >= tight_total {
            (tight_box_w, 1usize, 0usize, 1usize)
        } else {
            (width.saturating_sub(1) / 2, 1usize, 0usize, 1usize)
        };

        let total_rows = if max_len == 0 {
            0
        } else {
            max_len.div_ceil(stride)
        };

        Self {
            width,
            height,
            view_height,
            offset_digits,
            stride,
            kpi_h,
            insp_h,
            main_h,
            body_rows,
            pane_w,
            gutter_w,
            pad,
            asc_sep,
            total_rows,
        }
    }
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
