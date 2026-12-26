use super::layout::{BorderRowLayout, Rect};

const HEX_DIGITS: &[u8; 16] = b"0123456789ABCDEF";

#[inline]
fn push_u8(buf: &mut [u8], pos: &mut usize, n: u8) {
    if n >= 100 {
        let d1 = n / 100;
        let rem = n % 100;
        buf[*pos] = b'0' + d1;
        buf[*pos + 1] = b'0' + rem / 10;
        buf[*pos + 2] = b'0' + rem % 10;
        *pos += 3;
    } else if n >= 10 {
        buf[*pos] = b'0' + n / 10;
        buf[*pos + 1] = b'0' + n % 10;
        *pos += 2;
    } else {
        buf[*pos] = b'0' + n;
        *pos += 1;
    }
}

#[inline]
fn push_bytes(buf: &mut [u8], pos: &mut usize, bytes: &[u8]) {
    let end = *pos + bytes.len();
    buf[*pos..end].copy_from_slice(bytes);
    *pos = end;
}

#[inline]
fn flush_utf8(out: &mut String, buf: &[u8], pos: &mut usize) {
    if *pos > 0 {
        if let Ok(s) = std::str::from_utf8(&buf[..*pos]) {
            out.push_str(s);
        }
        *pos = 0;
    }
}

#[inline]
fn dim_toward(color: Color, target: Color) -> Color {
    Color(
        ((u16::from(color.0) + u16::from(target.0)) / 2) as u8,
        ((u16::from(color.1) + u16::from(target.1)) / 2) as u8,
        ((u16::from(color.2) + u16::from(target.2)) / 2) as u8,
    )
}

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
#[inline]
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

    #[inline]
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
        if rect.x >= x_end || rect.y >= y_end {
            return;
        }
        let blank = Cell { ch: ' ', style };
        for y in rect.y..y_end {
            let row_start = y * self.width;
            self.cells[row_start + rect.x..row_start + x_end].fill(blank);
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
        if x >= limit {
            return x;
        }
        let row_start = y * self.width;
        for (cell, ch) in self.cells[row_start + x..row_start + limit]
            .iter_mut()
            .zip(text.chars())
        {
            *cell = Cell {
                ch: sanitize_char(ch),
                style,
            };
            x += 1;
        }
        x
    }

    /// Format an uppercase hex offset directly into canvas cells with zero heap allocation,
    /// zero-padded on the left to at least `digits` columns and clipped at `max_x`.
    #[inline]
    pub(super) fn put_hex_u32(
        &mut self,
        mut x: usize,
        y: usize,
        max_x: usize,
        value: usize,
        digits: usize,
        style: Style,
    ) -> usize {
        if y >= self.height {
            return x;
        }
        let limit = max_x.min(self.width);
        if x >= limit {
            return x;
        }
        let min_digits = if value == 0 {
            1
        } else {
            ((usize::BITS - value.leading_zeros()) as usize).div_ceil(4)
        };
        let total_digits = digits.max(min_digits);
        let leading_zeros = total_digits - min_digits;
        let row_start = y * self.width;

        for _ in 0..leading_zeros {
            if x >= limit {
                return x;
            }
            self.cells[row_start + x] = Cell { ch: '0', style };
            x += 1;
        }
        for shift_idx in (0..min_digits).rev() {
            if x >= limit {
                return x;
            }
            let nibble = (value >> (shift_idx * 4)) & 0x0F;
            self.cells[row_start + x] = Cell {
                ch: HEX_DIGITS[nibble] as char,
                style,
            };
            x += 1;
        }
        x
    }

    /// Write two uppercase hex digits for `byte` directly into canvas cells with zero
    /// heap allocation, clipped at `max_x`.
    #[inline]
    pub(super) fn put_hex_byte(
        &mut self,
        mut x: usize,
        y: usize,
        max_x: usize,
        byte: u8,
        style: Style,
    ) -> usize {
        if y >= self.height {
            return x;
        }
        let limit = max_x.min(self.width);
        let row_start = y * self.width;
        if x < limit {
            self.cells[row_start + x] = Cell {
                ch: HEX_DIGITS[(byte >> 4) as usize] as char,
                style,
            };
            x += 1;
        }
        if x < limit {
            self.cells[row_start + x] = Cell {
                ch: HEX_DIGITS[(byte & 0x0F) as usize] as char,
                style,
            };
            x += 1;
        }
        x
    }

    /// Dim existing canvas cell foreground colors ~50% toward [`BG_CANVAS`] to create a
    /// modal backdrop effect behind floating overlays.
    pub(super) fn dim_all(&mut self) {
        for cell in &mut self.cells {
            cell.style.fg = dim_toward(cell.style.fg, BG_CANVAS);
        }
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
            rect,
            rect.y,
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
            rect,
            rect.bottom() - 1,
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
        box_rect: Rect,
        y: usize,
        corner_l: char,
        corner_r: char,
        left_label: &[Span<'_>],
        right_label: &[Span<'_>],
        border_fg: Color,
        surface_bg: Color,
    ) {
        let border_style = Style::new(border_fg, surface_bg);
        let pad_style = Style::new(FG_PRIMARY, surface_bg);
        let row = BorderRowLayout::compute(
            box_rect,
            y,
            spans_width(left_label),
            spans_width(right_label),
        );
        let inner_x = row.left_corner_x + 1;
        let inner_end = row.right_corner_x;

        self.set(row.left_corner_x, y, corner_l, border_style);
        self.set(row.right_corner_x, y, corner_r, border_style);

        if row.has_left {
            let mut cur = self.put_str(inner_x, y, inner_end, "─", border_style);
            cur = self.put_str(cur, y, inner_end, " ", pad_style);
            if !row.left_label.is_empty() {
                cur = self.put_spans(
                    row.left_label.x,
                    y,
                    row.left_label.right(),
                    left_label,
                    surface_bg,
                );
            }
            self.put_str(cur, y, inner_end, " ", pad_style);
        }

        for cx in row.dashes_start..row.dashes_end {
            self.set(cx, y, '─', border_style);
        }

        if !row.right_label.is_empty() {
            self.put_str(row.dashes_end, y, inner_end, " ", pad_style);
            let cur = self.put_spans(
                row.right_label.x,
                y,
                row.right_label.right(),
                right_label,
                surface_bg,
            );
            let cur = self.put_str(cur, y, inner_end, " ", pad_style);
            self.put_str(cur, y, inner_end, "─", border_style);
        }
    }

    /// Clear `out` and emit the entire grid as a single `\n`-joined ANSI frame with
    /// minimal SGR delta transitions and a single `\x1b[0m` reset at the end of each row.
    pub(super) fn write_frame(&self, out: &mut String) {
        out.clear();
        if self.width == 0 || self.height == 0 {
            return;
        }

        let estimated = self.width.saturating_mul(self.height).saturating_mul(10);
        if out.capacity() < estimated {
            out.reserve(estimated);
        }

        // Stack-buffered batching reduces thousands of per-cell/per-SGR String mutations
        // to a handful of bulk `push_str` flushes per row.
        // Max bytes appended in a single cell step: SGR (39) + UTF-8 char (4) = 43.
        const BUF_CAP: usize = 1024;
        const FLUSH_AT: usize = BUF_CAP - 64;
        let mut buf = [0u8; BUF_CAP];
        let mut pos = 0usize;

        for y in 0..self.height {
            if y > 0 {
                buf[pos] = b'\n';
                pos += 1;
            }
            let row = &self.cells[y * self.width..(y + 1) * self.width];
            let mut cur_style: Option<Style> = None;

            for cell in row {
                if pos >= FLUSH_AT {
                    flush_utf8(out, &buf, &mut pos);
                }
                let s = cell.style;
                if cur_style != Some(s) {
                    let (bold_changed, fg_changed, bg_changed) = match cur_style {
                        None => (s.bold, true, true),
                        Some(prev) => (s.bold != prev.bold, s.fg != prev.fg, s.bg != prev.bg),
                    };

                    push_bytes(&mut buf, &mut pos, b"\x1b[");
                    let mut first = true;
                    if bold_changed {
                        if s.bold {
                            buf[pos] = b'1';
                            pos += 1;
                        } else {
                            push_bytes(&mut buf, &mut pos, b"22");
                        }
                        first = false;
                    }
                    if fg_changed {
                        push_bytes(&mut buf, &mut pos, if first { b"38;2;" } else { b";38;2;" });
                        push_u8(&mut buf, &mut pos, s.fg.0);
                        buf[pos] = b';';
                        pos += 1;
                        push_u8(&mut buf, &mut pos, s.fg.1);
                        buf[pos] = b';';
                        pos += 1;
                        push_u8(&mut buf, &mut pos, s.fg.2);
                        first = false;
                    }
                    if bg_changed {
                        push_bytes(&mut buf, &mut pos, if first { b"48;2;" } else { b";48;2;" });
                        push_u8(&mut buf, &mut pos, s.bg.0);
                        buf[pos] = b';';
                        pos += 1;
                        push_u8(&mut buf, &mut pos, s.bg.1);
                        buf[pos] = b';';
                        pos += 1;
                        push_u8(&mut buf, &mut pos, s.bg.2);
                    }
                    buf[pos] = b'm';
                    pos += 1;
                    cur_style = Some(s);
                }

                let ch = cell.ch;
                if ch.is_ascii() {
                    buf[pos] = ch as u8;
                    pos += 1;
                } else {
                    pos += ch.encode_utf8(&mut buf[pos..]).len();
                }
            }

            if pos >= FLUSH_AT {
                flush_utf8(out, &buf, &mut pos);
            }
            push_bytes(&mut buf, &mut pos, b"\x1b[0m");
        }
        flush_utf8(out, &buf, &mut pos);
    }

    /// Emit the entire grid as a single `\n`-joined ANSI frame with minimal SGR delta
    /// transitions and a single `\x1b[0m` reset at the end of each row.
    pub(super) fn into_frame(self) -> String {
        let mut out = String::new();
        self.write_frame(&mut out);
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

#[cfg(test)]
mod tests {
    use std::fmt::Write as _;

    use super::*;
    use test_ansi::{parse_ansi_cells, strip_ansi};

    /// Reference `std::fmt::Write`-based frame encoder matching the original implementation.
    fn reference_encode_frame(canvas: &Canvas) -> String {
        if canvas.width == 0 || canvas.height == 0 {
            return String::new();
        }
        let mut out = String::new();
        for y in 0..canvas.height {
            if y > 0 {
                out.push('\n');
            }
            let row = &canvas.cells[y * canvas.width..(y + 1) * canvas.width];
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

    #[test]
    fn put_hex_u32_formats_offsets_with_padding_overflow_and_clipping() {
        let style = Style::new(FG_SKY, BG_SURFACE).bold();
        let cases: &[(usize, usize)] = &[
            (0, 0),
            (0, 1),
            (0, 4),
            (0, 8),
            (0xA, 4),
            (0x07D0, 4),
            (0x12345, 4),
            (0xDEAD_BEEF, 8),
            (usize::MAX, 4),
        ];

        for &(value, digits) in cases {
            let expected = format!("{value:0digits$X}");
            let mut canvas = Canvas::new(24, 2, BG_CANVAS);
            let next_x = canvas.put_hex_u32(2, 1, 24, value, digits, style);
            assert_eq!(next_x, 2 + expected.len());
            let plain = strip_ansi(&canvas.into_frame());
            let row1 = plain.split('\n').nth(1).unwrap();
            assert_eq!(&row1[2..2 + expected.len()], expected);
        }

        // Clipping at max_x and canvas width, plus out-of-bounds y.
        let mut canvas = Canvas::new(6, 1, BG_CANVAS);
        assert_eq!(canvas.put_hex_u32(3, 0, 5, 0xABCD, 4, style), 5);
        assert_eq!(canvas.put_hex_u32(0, 5, 6, 0x1234, 4, style), 0);
        assert_eq!(canvas.put_hex_u32(5, 0, 5, 0x1234, 4, style), 5);
        let cells = parse_ansi_cells(&canvas.into_frame());
        let text: String = cells.iter().map(|c| c.ch).collect();
        assert_eq!(text, "   AB ");
        assert_eq!(cells[3].fg, Some(FG_SKY));
        assert_eq!(cells[3].bg, Some(BG_SURFACE));
        assert!(cells[3].bold);
    }

    #[test]
    fn put_hex_byte_formats_all_bytes_and_clips_at_bounds() {
        let style = Style::new(FG_GREEN, BG_RIGHT_TINT).bold();
        for b in 0u8..=255 {
            let mut canvas = Canvas::new(4, 1, BG_CANVAS);
            let next_x = canvas.put_hex_byte(1, 0, 4, b, style);
            assert_eq!(next_x, 3);
            let plain = strip_ansi(&canvas.into_frame());
            assert_eq!(&plain[1..3], format!("{b:02X}"));
        }

        // Clipping to 1 cell, 0 cells, and out-of-bounds row.
        let mut canvas = Canvas::new(4, 1, BG_CANVAS);
        assert_eq!(canvas.put_hex_byte(2, 0, 3, 0xA5, style), 3);
        assert_eq!(canvas.put_hex_byte(3, 0, 3, 0xFF, style), 3);
        assert_eq!(canvas.put_hex_byte(0, 2, 4, 0xFF, style), 0);
        let cells = parse_ansi_cells(&canvas.into_frame());
        let text: String = cells.iter().map(|c| c.ch).collect();
        assert_eq!(text, "  A ");
        assert_eq!(cells[2].fg, Some(FG_GREEN));
        assert_eq!(cells[2].bg, Some(BG_RIGHT_TINT));
        assert!(cells[2].bold);
    }

    #[test]
    fn dim_all_blends_foregrounds_toward_canvas_bg_preserving_chars_and_bg() {
        let mut canvas = Canvas::new(4, 1, BG_CANVAS);
        canvas.set(0, 0, 'A', Style::new(FG_WHITE, BG_SURFACE).bold());
        canvas.set(1, 0, 'B', Style::new(BG_CANVAS, BG_ELEVATED));
        canvas.set(2, 0, 'C', Style::new(Color(0, 0, 0), BG_LEFT_TINT));
        canvas.set(3, 0, 'D', Style::new(FG_PRIMARY, BG_CANVAS));

        canvas.dim_all();

        let cells = parse_ansi_cells(&canvas.into_frame());
        assert_eq!(cells[0].ch, 'A');
        assert_eq!(cells[0].fg, Some(Color(135, 136, 140)));
        assert_eq!(cells[0].bg, Some(BG_SURFACE));
        assert!(cells[0].bold);

        assert_eq!(cells[1].ch, 'B');
        assert_eq!(cells[1].fg, Some(BG_CANVAS));
        assert_eq!(cells[1].bg, Some(BG_ELEVATED));

        assert_eq!(cells[2].ch, 'C');
        assert_eq!(cells[2].fg, Some(Color(7, 8, 13)));
        assert_eq!(cells[2].bg, Some(BG_LEFT_TINT));

        assert_eq!(cells[3].ch, 'D');
        assert_eq!(cells[3].fg, Some(Color(121, 124, 135)));
        assert_eq!(cells[3].bg, Some(BG_CANVAS));

        // Empty canvas is a safe no-op.
        let mut empty = Canvas::new(0, 0, BG_CANVAS);
        empty.dim_all();
        assert!(empty.into_frame().is_empty());
    }

    #[test]
    fn fast_frame_encoding_matches_reference_sgr_encoder_byte_for_byte() {
        // Exercise every SGR delta transition combination and RGB digit widths (1, 2, 3 digits).
        let mut canvas = Canvas::new(12, 3, BG_CANVAS);
        let styles = [
            Style::new(Color(0, 9, 10), Color(99, 100, 255)), // row 0 start: non-bold
            Style::new(Color(0, 9, 10), Color(99, 100, 255)), // identical -> no SGR
            Style::new(Color(0, 9, 10), Color(99, 100, 255)).bold(), // bold on only
            Style::new(Color(0, 9, 10), Color(99, 100, 255)), // bold off only (22)
            Style::new(Color(12, 34, 56), Color(99, 100, 255)), // fg only
            Style::new(Color(12, 34, 56), Color(78, 90, 123)), // bg only
            Style::new(Color(1, 2, 3), Color(78, 90, 123)).bold(), // bold + fg
            Style::new(Color(1, 2, 3), Color(4, 5, 6)),       // bold off + bg
            Style::new(Color(255, 0, 128), Color(128, 255, 0)), // fg + bg
            Style::new(Color(200, 100, 50), Color(50, 100, 200)).bold(), // bold + fg + bg
            Style::new(Color(200, 100, 50), Color(50, 100, 200)).bold(), // identical bold
            Style::new(Color(200, 100, 50), Color(50, 100, 200)), // bold off at row end
        ];
        for (x, &st) in styles.iter().enumerate() {
            canvas.set(x, 0, (b'a' + x as u8) as char, st);
        }
        // Row 1 starts bold to verify initial `1;38;2;...;48;2;...m` ordering.
        canvas.set(0, 1, '★', Style::new(FG_WHITE, BG_BRAND_PILL).bold());
        canvas.set(1, 1, '─', Style::new(FG_BORDER, BG_SURFACE));
        // Row 2 exercises all RGB values across 0..=255 in chunks.
        for x in 0..12 {
            let v = (x * 23) as u8;
            canvas.set(
                x,
                2,
                'X',
                Style::new(Color(v, 255 - v, v / 2), Color(v / 3, v, 255 - v / 2)),
            );
        }

        let expected = reference_encode_frame(&canvas);

        // Verify write_frame clears stale data and matches reference byte-for-byte.
        let mut reusable = String::from("stale previous frame data");
        canvas.write_frame(&mut reusable);
        assert_eq!(reusable, expected);

        // Verify into_frame produces the exact same bytes.
        let frame = canvas.into_frame();
        assert_eq!(frame, expected);

        // Verify empty canvas clears reusable buffer.
        let empty = Canvas::new(0, 4, BG_CANVAS);
        empty.write_frame(&mut reusable);
        assert!(reusable.is_empty());
    }
}
