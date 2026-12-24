use std::fmt::Write as _;

use super::layout::Rect;

/// 24-bit TrueColor RGB value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Color(pub u8, pub u8, pub u8);

// 24-bit TrueColor Dark Slate Palette
pub(super) const BG_CANVAS: Color = Color(15, 17, 26); // #0F111A
pub(super) const BG_SURFACE: Color = Color(22, 25, 37); // #161925
pub(super) const BG_ELEVATED: Color = Color(31, 36, 55); // #1F2437
pub(super) const BG_LEFT_TINT: Color = Color(52, 27, 38); // #341B26
pub(super) const BG_RIGHT_TINT: Color = Color(25, 48, 38); // #193026
pub(super) const BG_CURSOR_EQ: Color = Color(125, 207, 255); // #7DCFFF
pub(super) const BG_CURSOR_DIFF: Color = Color(247, 198, 99); // #F7C663
pub(super) const BG_MATCH: Color = Color(44, 38, 74); // #2C264A
pub(super) const BG_MATCH_ACTIVE: Color = Color(74, 58, 128); // #4A3A80
pub(super) const BG_STATUS_BAR: Color = Color(11, 13, 20); // #0B0D14
pub(super) const BG_BRAND_PILL: Color = Color(59, 91, 219); // #3B5BDB

pub(super) const FG_PRIMARY: Color = Color(228, 232, 245); // #E4E8F5
pub(super) const FG_MUTED: Color = Color(126, 136, 168); // #7E88A8
pub(super) const FG_DIM: Color = Color(75, 84, 114); // #4B5472
pub(super) const FG_BORDER: Color = Color(52, 60, 89); // #343C59
pub(super) const FG_BORDER_ACCENT: Color = Color(95, 168, 255); // #5FA8FF
pub(super) const FG_BORDER_ROSE: Color = Color(155, 78, 98);
pub(super) const FG_BORDER_EMERALD: Color = Color(72, 148, 124);
pub(super) const FG_LEFT: Color = Color(247, 118, 142); // #F7768E
pub(super) const FG_RIGHT: Color = Color(115, 218, 202); // #73DACA
pub(super) const FG_GREEN: Color = Color(158, 206, 106); // #9ECE6A
pub(super) const FG_MOD: Color = Color(224, 175, 104); // #E0AF68
pub(super) const FG_SKY: Color = Color(125, 207, 255); // #7DCFFF
pub(super) const FG_VIOLET: Color = Color(187, 154, 247); // #BB9AF7
pub(super) const FG_DARK: Color = Color(15, 17, 26); // #0F111A
pub(super) const FG_WHITE: Color = Color(255, 255, 255); // #FFFFFF

/// Visual attributes for a single terminal cell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Style {
    pub fg: Color,
    pub bg: Color,
    pub bold: bool,
}

impl Style {
    pub const fn new(fg: Color, bg: Color) -> Self {
        Self {
            fg,
            bg,
            bold: false,
        }
    }

    pub const fn bold(mut self) -> Self {
        self.bold = true;
        self
    }
}

/// Borrowed styled text fragment for multi-color labels and bars.
#[derive(Debug, Clone, Copy)]
pub(super) struct Span<'a> {
    pub text: &'a str,
    pub fg: Color,
    pub bg: Option<Color>,
    pub bold: bool,
}

impl<'a> Span<'a> {
    pub const fn new(text: &'a str, fg: Color) -> Self {
        Self {
            text,
            fg,
            bg: None,
            bold: false,
        }
    }

    pub const fn bold(text: &'a str, fg: Color) -> Self {
        Self {
            text,
            fg,
            bg: None,
            bold: true,
        }
    }

    pub const fn with_bg(mut self, bg: Color) -> Self {
        self.bg = Some(bg);
        self
    }
}

pub(super) fn spans_width(spans: &[Span<'_>]) -> usize {
    spans.iter().map(|s| s.text.chars().count()).sum()
}

/// Parameters for drawing a bordered box with optional titles, footers, and scrollbar.
pub(super) struct BoxSpec<'a> {
    pub title_left: &'a [Span<'a>],
    pub title_right: &'a [Span<'a>],
    pub bottom_left: &'a [Span<'a>],
    pub bottom_right: &'a [Span<'a>],
    pub border_fg: Color,
    pub surface_bg: Color,
    pub scrollbar: Option<(usize, usize, usize)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Cell {
    ch: char,
    style: Style,
}

/// Neutralize ASCII/C1 control characters so untrusted text cannot inject escapes or line breaks.
fn sanitize_char(ch: char) -> char {
    if ch.is_control() { '?' } else { ch }
}

/// Fixed-size 2D grid of styled cells rendered to minimal single-pass ANSI rows.
pub(super) struct Canvas {
    width: usize,
    height: usize,
    cells: Vec<Cell>,
}

impl Canvas {
    pub(super) fn new(width: usize, height: usize, bg: Color) -> Self {
        let blank = Cell {
            ch: ' ',
            style: Style::new(FG_PRIMARY, bg),
        };
        Self {
            width,
            height,
            cells: vec![blank; width.saturating_mul(height)],
        }
    }

    pub(super) fn set(&mut self, x: usize, y: usize, ch: char, style: Style) {
        if x < self.width && y < self.height {
            self.cells[y * self.width + x] = Cell {
                ch: sanitize_char(ch),
                style,
            };
        }
    }

    pub(super) fn fill_rect(&mut self, rect: Rect, style: Style) {
        let x_end = rect.right().min(self.width);
        let y_end = rect.bottom().min(self.height);
        for y in rect.y..y_end {
            let row_start = y * self.width;
            for x in rect.x..x_end {
                self.cells[row_start + x] = Cell { ch: ' ', style };
            }
        }
    }

    pub(super) fn put_str(
        &mut self,
        mut x: usize,
        y: usize,
        max_x: usize,
        text: &str,
        style: Style,
    ) -> usize {
        if y >= self.height {
            return x;
        }
        let limit = max_x.min(self.width);
        let row_start = y * self.width;
        for ch in text.chars() {
            if x >= limit {
                break;
            }
            self.cells[row_start + x] = Cell {
                ch: sanitize_char(ch),
                style,
            };
            x += 1;
        }
        x
    }

    pub(super) fn put_spans(
        &mut self,
        mut x: usize,
        y: usize,
        max_x: usize,
        spans: &[Span<'_>],
        default_bg: Color,
    ) -> usize {
        for span in spans {
            let style = Style {
                fg: span.fg,
                bg: span.bg.unwrap_or(default_bg),
                bold: span.bold,
            };
            x = self.put_str(x, y, max_x, span.text, style);
            if x >= max_x.min(self.width) {
                break;
            }
        }
        x
    }

    pub(super) fn put_spans_centered(&mut self, rect: Rect, spans: &[Span<'_>], bg: Color) {
        if rect.is_empty() {
            return;
        }
        self.fill_rect(rect, Style::new(FG_PRIMARY, bg));
        let total = spans_width(spans);
        let left_pad = rect.w.saturating_sub(total) / 2;
        self.put_spans(rect.x + left_pad, rect.y, rect.right(), spans, bg);
    }

    pub(super) fn draw_box(&mut self, rect: Rect, spec: &BoxSpec<'_>) {
        if rect.is_empty() {
            return;
        }
        self.fill_rect(rect, Style::new(FG_PRIMARY, spec.surface_bg));
        if rect.w < 4 || rect.h < 2 {
            return;
        }

        self.draw_border_row(
            rect.x,
            rect.y,
            rect.w,
            '╭',
            '╮',
            spec.title_left,
            spec.title_right,
            spec.border_fg,
            spec.surface_bg,
        );

        let body_h = rect.h - 2;
        let (has_sb, thumb_pos, thumb_h) = match spec.scrollbar {
            Some((total, visible, offset)) if total > visible && visible > 0 && body_h > 0 => {
                let th = ((visible * body_h) / total).max(1).min(body_h);
                let max_scroll = total.saturating_sub(visible).max(1);
                let tp = (offset.min(max_scroll) * body_h.saturating_sub(th)) / max_scroll;
                (true, tp, th)
            }
            _ => (false, 0, 0),
        };

        let border_style = Style::new(spec.border_fg, spec.surface_bg);
        let thumb_style = Style::new(FG_SKY, spec.surface_bg);
        let right_x = rect.right() - 1;

        for r in 0..body_h {
            let y = rect.y + 1 + r;
            self.set(rect.x, y, '│', border_style);
            if has_sb && r >= thumb_pos && r < thumb_pos + thumb_h {
                self.set(right_x, y, '┃', thumb_style);
            } else {
                self.set(right_x, y, '│', border_style);
            }
        }

        self.draw_border_row(
            rect.x,
            rect.bottom() - 1,
            rect.w,
            '╰',
            '╯',
            spec.bottom_left,
            spec.bottom_right,
            spec.border_fg,
            spec.surface_bg,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_border_row(
        &mut self,
        x: usize,
        y: usize,
        width: usize,
        corner_l: char,
        corner_r: char,
        left_label: &[Span<'_>],
        right_label: &[Span<'_>],
        border_fg: Color,
        surface_bg: Color,
    ) {
        let border_style = Style::new(border_fg, surface_bg);
        let pad_style = Style::new(FG_PRIMARY, surface_bg);
        let inner_x = x + 1;
        let inner_w = width - 2;
        let inner_end = inner_x + inner_w;

        self.set(x, y, corner_l, border_style);
        self.set(inner_end, y, corner_r, border_style);

        let lw = if left_label.is_empty() {
            0
        } else {
            spans_width(left_label) + 3
        };
        let mut rw = if right_label.is_empty() {
            0
        } else {
            spans_width(right_label) + 3
        };
        if lw + rw > inner_w {
            rw = 0;
        }

        let mut cur = inner_x;
        if lw > 0 {
            cur = self.put_str(cur, y, inner_end, "─", border_style);
            cur = self.put_str(cur, y, inner_end, " ", pad_style);
            cur = self.put_spans(cur, y, inner_end, left_label, surface_bg);
            cur = self.put_str(cur, y, inner_end, " ", pad_style);
        }

        let dashes_end = inner_end.saturating_sub(rw);
        while cur < dashes_end {
            self.set(cur, y, '─', border_style);
            cur += 1;
        }

        if rw > 0 {
            cur = self.put_str(cur, y, inner_end, " ", pad_style);
            cur = self.put_spans(cur, y, inner_end, right_label, surface_bg);
            cur = self.put_str(cur, y, inner_end, " ", pad_style);
            self.put_str(cur, y, inner_end, "─", border_style);
        }
    }

    /// Emit the entire grid as a single `\n`-joined ANSI frame with minimal SGR delta
    /// transitions and a single `\x1b[0m` reset at the end of each row.
    pub(super) fn into_frame(self) -> String {
        if self.width == 0 || self.height == 0 {
            return String::new();
        }

        let mut out = String::with_capacity(self.width * self.height * 4);
        for y in 0..self.height {
            if y > 0 {
                out.push('\n');
            }
            let row = &self.cells[y * self.width..(y + 1) * self.width];
            let mut cur_fg: Option<Color> = None;
            let mut cur_bg: Option<Color> = None;
            let mut cur_bold = false;

            for cell in row {
                let s = cell.style;
                let bold_changed = s.bold != cur_bold;
                let fg_changed = cur_fg != Some(s.fg);
                let bg_changed = cur_bg != Some(s.bg);

                if bold_changed || fg_changed || bg_changed {
                    out.push_str("\x1b[");
                    let mut first = true;
                    if bold_changed {
                        out.push_str(if s.bold { "1" } else { "22" });
                        first = false;
                        cur_bold = s.bold;
                    }
                    if fg_changed {
                        if !first {
                            out.push(';');
                        }
                        let _ = write!(out, "38;2;{};{};{}", s.fg.0, s.fg.1, s.fg.2);
                        first = false;
                        cur_fg = Some(s.fg);
                    }
                    if bg_changed {
                        if !first {
                            out.push(';');
                        }
                        let _ = write!(out, "48;2;{};{};{}", s.bg.0, s.bg.1, s.bg.2);
                        cur_bg = Some(s.bg);
                    }
                    out.push('m');
                }
                out.push(cell.ch);
            }

            out.push_str("\x1b[0m");
        }
        out
    }
}

#[cfg(test)]
pub(super) mod test_ansi {
    use super::Color;

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub(in crate::viewer) struct RenderedCell {
        pub ch: char,
        pub fg: Option<Color>,
        pub bg: Option<Color>,
        pub bold: bool,
    }

    /// Strip ANSI CSI escape sequences for plain-text assertions in Viewer tests.
    pub(in crate::viewer) fn strip_ansi(s: &str) -> String {
        parse_ansi_cells(s).into_iter().map(|c| c.ch).collect()
    }

    /// Parse an ANSI-styled string into styled cells to verify real terminal styling
    /// through `Viewer::render_frame()`.
    pub(in crate::viewer) fn parse_ansi_cells(mut rest: &str) -> Vec<RenderedCell> {
        let mut cells = Vec::new();
        let mut fg: Option<Color> = None;
        let mut bg: Option<Color> = None;
        let mut bold = false;

        while let Some(ch) = rest.chars().next() {
            if ch == '\x1b' && rest.as_bytes().get(1) == Some(&b'[') {
                let mut end = rest.len();
                let mut iter = rest.char_indices();
                iter.next(); // '\x1b'
                iter.next(); // '['
                for (idx, esc) in iter {
                    if ('@'..='~').contains(&esc) {
                        end = idx + esc.len_utf8();
                        break;
                    }
                }
                let seq = &rest[..end];
                rest = &rest[end..];
                if let Some(params) = seq.strip_prefix("\x1b[").and_then(|s| s.strip_suffix('m')) {
                    apply_sgr(params, &mut fg, &mut bg, &mut bold);
                }
            } else {
                rest = &rest[ch.len_utf8()..];
                cells.push(RenderedCell { ch, fg, bg, bold });
            }
        }
        cells
    }

    fn apply_sgr(params: &str, fg: &mut Option<Color>, bg: &mut Option<Color>, bold: &mut bool) {
        if params.is_empty() {
            *fg = None;
            *bg = None;
            *bold = false;
            return;
        }
        let nums: Vec<u16> = params
            .split(';')
            .filter_map(|p| p.parse::<u16>().ok())
            .collect();
        let mut i = 0;
        while i < nums.len() {
            match nums[i] {
                0 => {
                    *fg = None;
                    *bg = None;
                    *bold = false;
                    i += 1;
                }
                1 => {
                    *bold = true;
                    i += 1;
                }
                22 => {
                    *bold = false;
                    i += 1;
                }
                38 if i + 4 < nums.len() && nums[i + 1] == 2 => {
                    *fg = Some(Color(
                        nums[i + 2] as u8,
                        nums[i + 3] as u8,
                        nums[i + 4] as u8,
                    ));
                    i += 5;
                }
                48 if i + 4 < nums.len() && nums[i + 1] == 2 => {
                    *bg = Some(Color(
                        nums[i + 2] as u8,
                        nums[i + 3] as u8,
                        nums[i + 4] as u8,
                    ));
                    i += 5;
                }
                _ => {
                    i += 1;
                }
            }
        }
    }
}
