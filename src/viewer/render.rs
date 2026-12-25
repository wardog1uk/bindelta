use crate::diff::{ByteRelation, HunkKind, OffsetInspection, SearchScope, is_printable_ascii};

use super::canvas::{
    BG_BRAND_PILL, BG_CANVAS, BG_CURSOR_DIFF, BG_CURSOR_EQ, BG_ELEVATED, BG_LEFT_TINT, BG_MATCH,
    BG_MATCH_ACTIVE, BG_RIGHT_TINT, BG_STATUS_BAR, BG_SURFACE, BoxSpec, Canvas, Color, FG_BORDER,
    FG_BORDER_ACCENT, FG_BORDER_EMERALD, FG_BORDER_ROSE, FG_DARK, FG_DIM, FG_GREEN, FG_LEFT,
    FG_MOD, FG_MUTED, FG_PRIMARY, FG_RIGHT, FG_SKY, FG_VIOLET, FG_WHITE, Span, Style, spans_width,
};
use super::layout::{Layout, Rect};
use super::{MatchHighlight, Viewer};

const HEX_DIGITS: &[u8; 16] = b"0123456789ABCDEF";

/// Render the full terminal frame for `viewer` as a `\n`-joined exact-width ANSI string.
pub(super) fn render_frame(viewer: &Viewer) -> String {
    let layout = viewer.layout();
    if layout.width == 0 || layout.height == 0 {
        return String::new();
    }

    let mut canvas = Canvas::new(layout.width, layout.height, BG_CANVAS);
    let insp = viewer.diff().inspect(viewer.cursor());

    if !layout.summary.is_empty() {
        paint_summary_card(&mut canvas, viewer, &layout, &insp);
    }
    if !layout.left_pane.is_empty() {
        paint_dual_panes(&mut canvas, viewer, &layout);
    }
    if !layout.inspector.is_empty() {
        paint_inspector_card(&mut canvas, viewer, &layout, &insp);
    }
    if !layout.status.is_empty() {
        paint_status_bar(&mut canvas, viewer, &layout);
    }

    canvas.into_frame()
}

fn truncate_plain(s: &str, max_chars: usize) -> String {
    let count = s.chars().count();
    if count <= max_chars {
        return s.to_string();
    }
    if max_chars <= 1 {
        return ".".repeat(max_chars);
    }
    let mut out: String = s.chars().take(max_chars - 1).collect();
    out.push('…');
    out
}

fn format_size_delta(delta: isize) -> String {
    if delta > 0 {
        format!("+{delta} B")
    } else if delta < 0 {
        format!("{delta} B")
    } else {
        "0 B".to_string()
    }
}

fn format_offset(off: usize, digits: usize) -> String {
    format!("{off:0digits$X}")
}

fn ascii_char(b: u8) -> char {
    if is_printable_ascii(b) {
        b as char
    } else {
        '.'
    }
}

fn hunk_tag(kind: HunkKind) -> &'static str {
    match kind {
        HunkKind::Mod => "MOD",
        HunkKind::Str => "STR",
        HunkKind::Add => "ADD",
        HunkKind::Del => "DEL",
    }
}

fn hunk_color(kind: HunkKind) -> Color {
    match kind {
        HunkKind::Mod => FG_MOD,
        HunkKind::Str => FG_SKY,
        HunkKind::Add => FG_GREEN,
        HunkKind::Del => FG_LEFT,
    }
}

fn hex_byte_style(
    byte: Option<u8>,
    rel: ByteRelation,
    is_cursor: bool,
    is_left_side: bool,
    match_hl: MatchHighlight,
    row_bg: Color,
) -> Style {
    match byte {
        None => {
            if is_cursor {
                Style::new(FG_DARK, BG_CURSOR_DIFF).bold()
            } else {
                Style::new(FG_DIM, row_bg)
            }
        }
        Some(b) => {
            if is_cursor {
                let bg = if rel == ByteRelation::Equal {
                    BG_CURSOR_EQ
                } else {
                    BG_CURSOR_DIFF
                };
                Style::new(FG_DARK, bg).bold()
            } else {
                match match_hl {
                    MatchHighlight::Active => Style::new(FG_WHITE, BG_MATCH_ACTIVE).bold(),
                    MatchHighlight::Other => Style::new(FG_VIOLET, BG_MATCH).bold(),
                    MatchHighlight::None => match rel {
                        ByteRelation::Equal => {
                            let fg = if b == 0 { FG_DIM } else { FG_PRIMARY };
                            Style::new(fg, row_bg)
                        }
                        ByteRelation::Modified => {
                            if is_left_side {
                                Style::new(FG_LEFT, BG_LEFT_TINT).bold()
                            } else {
                                Style::new(FG_GREEN, BG_RIGHT_TINT).bold()
                            }
                        }
                        ByteRelation::Added => Style::new(FG_GREEN, BG_RIGHT_TINT).bold(),
                        ByteRelation::Deleted => Style::new(FG_LEFT, BG_LEFT_TINT).bold(),
                    },
                }
            }
        }
    }
}

fn ascii_byte_style(
    byte: Option<u8>,
    rel: ByteRelation,
    is_cursor: bool,
    is_left_side: bool,
    match_hl: MatchHighlight,
    row_bg: Color,
) -> (char, Style) {
    match byte {
        None => {
            if is_cursor {
                (' ', Style::new(FG_DARK, BG_CURSOR_DIFF).bold())
            } else {
                (' ', Style::new(FG_PRIMARY, row_bg))
            }
        }
        Some(b) => {
            let ch = ascii_char(b);
            if is_cursor {
                let bg = if rel == ByteRelation::Equal {
                    BG_CURSOR_EQ
                } else {
                    BG_CURSOR_DIFF
                };
                (ch, Style::new(FG_DARK, bg).bold())
            } else {
                let style = match match_hl {
                    MatchHighlight::Active => Style::new(FG_WHITE, BG_MATCH_ACTIVE).bold(),
                    MatchHighlight::Other => Style::new(FG_VIOLET, BG_MATCH).bold(),
                    MatchHighlight::None => match rel {
                        ByteRelation::Equal => {
                            let fg = if is_printable_ascii(b) {
                                FG_PRIMARY
                            } else {
                                FG_DIM
                            };
                            Style::new(fg, row_bg)
                        }
                        ByteRelation::Modified => {
                            if is_left_side {
                                Style::new(FG_LEFT, BG_LEFT_TINT).bold()
                            } else {
                                Style::new(FG_GREEN, BG_RIGHT_TINT).bold()
                            }
                        }
                        ByteRelation::Added => Style::new(FG_GREEN, BG_RIGHT_TINT).bold(),
                        ByteRelation::Deleted => Style::new(FG_LEFT, BG_LEFT_TINT).bold(),
                    },
                };
                (ch, style)
            }
        }
    }
}

fn paint_summary_card(
    canvas: &mut Canvas,
    viewer: &Viewer,
    layout: &Layout,
    insp: &OffsetInspection,
) {
    let diff = viewer.diff();
    let hunk_count = diff.hunk_count();
    let delta_str = format_size_delta(diff.size_delta);
    let hunks_label = format!("HUNKS ({hunk_count})");

    let title_left = [
        Span::bold("SIMILARITY", FG_SKY),
        Span::new(" & ", FG_MUTED),
        Span::bold(&hunks_label, FG_VIOLET),
    ];

    let hunk_badge;
    let title_right_ident;
    let title_right_active;
    let title_right_delta;
    let title_right: &[Span<'_>] = if hunk_count == 0 {
        title_right_ident = [
            Span::new("Identical", FG_GREEN),
            Span::new(" · ", FG_MUTED),
            Span::new(&delta_str, FG_MOD),
        ];
        &title_right_ident
    } else if let Some(h) = insp.hunk {
        hunk_badge = format!("#{} {}", h.id, hunk_tag(h.kind));
        title_right_active = [
            Span::new(&hunk_badge, hunk_color(h.kind)),
            Span::new(" · ", FG_MUTED),
            Span::new(&delta_str, FG_MOD),
        ];
        &title_right_active
    } else {
        title_right_delta = [Span::new(&delta_str, FG_MOD)];
        &title_right_delta
    };

    canvas.draw_box(
        layout.summary,
        &BoxSpec {
            title_left: &title_left,
            title_right,
            bottom_left: &[],
            bottom_right: &[],
            border_fg: FG_BORDER_ACCENT,
            surface_bg: BG_SURFACE,
            scrollbar: None,
        },
    );

    let inner = layout.summary.inner();
    if inner.is_empty() {
        return;
    }

    let sep = if layout.wide_summary_sep { "  " } else { " " };
    let pct_str = format!(" {:.1}%", diff.identical_pct);
    let changed_str = format!("{}B Δ", diff.total_changed_bytes);
    let mod_str = format!("MOD:{}", diff.counts.modified);
    let str_str = format!("STR:{}", diff.counts.string);
    let add_str = format!("ADD:{}", diff.counts.added);
    let del_str = format!("DEL:{}", diff.counts.deleted);

    let left_spans = [Span::bold(&pct_str, FG_SKY)];
    let right_spans = [
        Span::new(&changed_str, FG_MOD),
        Span::new(sep, FG_PRIMARY),
        Span::new("│", FG_BORDER),
        Span::new(sep, FG_PRIMARY),
        Span::new(&mod_str, FG_MOD),
        Span::new(sep, FG_PRIMARY),
        Span::new(&str_str, FG_SKY),
        Span::new(sep, FG_PRIMARY),
        Span::new(&add_str, FG_GREEN),
        Span::new(sep, FG_PRIMARY),
        Span::new(&del_str, FG_LEFT),
        Span::new(" ", FG_PRIMARY),
    ];

    let fixed_w = spans_width(&left_spans) + spans_width(&right_spans);
    let bar_w = inner.w.saturating_sub(fixed_w + 2);
    let y = inner.y;
    let surface_style = Style::new(FG_PRIMARY, BG_SURFACE);

    let mut x = canvas.put_spans(inner.x, y, inner.right(), &left_spans, BG_SURFACE);
    x = canvas.put_str(x, y, inner.right(), " ", surface_style);

    if bar_w > 0 {
        let filled = ((diff.identical_pct / 100.0) * bar_w as f64).round() as usize;
        let filled = filled.min(bar_w);
        let filled_style = Style::new(FG_RIGHT, BG_SURFACE);
        let empty_style = Style::new(FG_DIM, BG_SURFACE);
        for i in 0..bar_w {
            if x >= inner.right() {
                break;
            }
            let (ch, style) = if i < filled {
                ('█', filled_style)
            } else {
                ('░', empty_style)
            };
            canvas.set(x, y, ch, style);
            x += 1;
        }
        x = canvas.put_str(x, y, inner.right(), " ", surface_style);
    }

    canvas.put_spans(x, y, inner.right(), &right_spans, BG_SURFACE);
}

fn paint_hex_header(canvas: &mut Canvas, inner: Rect, layout: &Layout) {
    if inner.is_empty() {
        return;
    }
    let y = inner.y;
    let style = Style::new(FG_MUTED, BG_SURFACE);
    let cols = if layout.stride == 16 {
        " 00 01 02 03 04 05 06 07  08 09 0A 0B 0C 0D 0E 0F"
    } else {
        " 00 01 02 03 04 05 06 07"
    };
    let mut x = inner.x + layout.pad + layout.offset_digits;
    x = canvas.put_str(x, y, inner.right(), cols, style);
    x += layout.asc_sep;
    canvas.put_str(x, y, inner.right(), "ASCII", style);
}

#[allow(clippy::too_many_arguments)]
fn paint_hex_row(
    canvas: &mut Canvas,
    inner: Rect,
    y: usize,
    viewer: &Viewer,
    layout: &Layout,
    base: usize,
    is_left: bool,
    row_diff: bool,
    cursor_in_row: bool,
    active_match_idx: Option<usize>,
) {
    let diff = viewer.diff();
    let cursor = viewer.cursor();
    let search = viewer.search();
    let bytes = if is_left {
        &diff.left.bytes
    } else {
        &diff.right.bytes
    };

    let row_bg = if cursor_in_row {
        BG_ELEVATED
    } else {
        BG_SURFACE
    };
    if cursor_in_row {
        canvas.fill_rect(
            Rect::new(inner.x, y, inner.w, 1),
            Style::new(FG_PRIMARY, BG_ELEVATED),
        );
    }

    let off_str = format_offset(base, layout.offset_digits);
    let off_style = if cursor_in_row {
        Style::new(FG_SKY, row_bg).bold()
    } else if row_diff {
        Style::new(FG_MOD, row_bg)
    } else {
        Style::new(FG_MUTED, row_bg)
    };

    let limit = inner.right();
    canvas.put_str(inner.x + layout.pad, y, limit, &off_str, off_style);

    for i in 0..layout.stride {
        let x = layout.hex_byte_x(inner, i);
        if x >= limit {
            break;
        }
        let off = base + i;
        let rel = diff.relation_at(off);
        let is_cur = off == cursor;
        let byte = bytes.get(off).copied();
        let match_hl = search.match_highlight_at(off, is_left, active_match_idx);
        let style = hex_byte_style(byte, rel, is_cur, is_left, match_hl, row_bg);
        let (hi, lo) = match byte {
            Some(b) => (
                HEX_DIGITS[(b >> 4) as usize] as char,
                HEX_DIGITS[(b & 0x0F) as usize] as char,
            ),
            None if is_cur => ('-', '-'),
            None => (' ', ' '),
        };
        canvas.set(x, y, hi, style);
        if x + 1 < limit {
            canvas.set(x + 1, y, lo, style);
        }
    }

    for i in 0..layout.stride {
        let x = layout.ascii_byte_x(inner, i);
        if x >= limit {
            break;
        }
        let off = base + i;
        let rel = diff.relation_at(off);
        let is_cur = off == cursor;
        let byte = bytes.get(off).copied();
        let match_hl = search.match_highlight_at(off, is_left, active_match_idx);
        let (ch, style) = ascii_byte_style(byte, rel, is_cur, is_left, match_hl, row_bg);
        canvas.set(x, y, ch, style);
    }
}

fn paint_dual_panes(canvas: &mut Canvas, viewer: &Viewer, layout: &Layout) {
    let diff = viewer.diff();
    let cursor = viewer.cursor();
    let scroll_row = viewer.scroll_row();
    let max_len = diff.max_len();

    let inner_w = layout.left_pane.w.saturating_sub(2);
    let left_size_str = format!("{}B", diff.left.bytes.len());
    let right_size_str = format!("{}B", diff.right.bytes.len());
    let left_name_max = inner_w
        .saturating_sub("LEFT · ".len() + left_size_str.len() + 7)
        .max(6);
    let right_name_max = inner_w
        .saturating_sub("RIGHT · ".len() + right_size_str.len() + 7)
        .max(6);

    let left_title = format!("LEFT · {}", truncate_plain(&diff.left.name, left_name_max));
    let right_title = format!(
        "RIGHT · {}",
        truncate_plain(&diff.right.name, right_name_max)
    );
    let left_footer = format!("H={:.2} · #{:08X}", diff.left.entropy, diff.left.hash);
    let right_footer = format!("H={:.2} · #{:08X}", diff.right.entropy, diff.right.hash);
    let stride_label = format!("{}B/row", layout.stride);
    let cur_row_label = if layout.total_rows == 0 {
        "row 0/0".to_string()
    } else {
        format!("row {}/{}", cursor / layout.stride + 1, layout.total_rows)
    };

    let sb = Some((layout.total_rows, layout.body_rows, scroll_row));

    canvas.draw_box(
        layout.left_pane,
        &BoxSpec {
            title_left: &[Span::bold(&left_title, FG_LEFT)],
            title_right: &[Span::new(&left_size_str, FG_MUTED)],
            bottom_left: &[Span::new(&left_footer, FG_MUTED)],
            bottom_right: &[Span::new(&stride_label, FG_MUTED)],
            border_fg: FG_BORDER_ROSE,
            surface_bg: BG_SURFACE,
            scrollbar: sb,
        },
    );

    canvas.draw_box(
        layout.right_pane,
        &BoxSpec {
            title_left: &[Span::bold(&right_title, FG_RIGHT)],
            title_right: &[Span::new(&right_size_str, FG_MUTED)],
            bottom_left: &[Span::new(&right_footer, FG_MUTED)],
            bottom_right: &[Span::new(&cur_row_label, FG_MUTED)],
            border_fg: FG_BORDER_EMERALD,
            surface_bg: BG_SURFACE,
            scrollbar: sb,
        },
    );

    let gutter_x = layout.gutter.x + usize::from(layout.wide_gutter);
    if let Some((swap_x, swap_y)) = layout.swap_indicator_pos() {
        canvas.set(swap_x, swap_y, '⇄', Style::new(FG_SKY, BG_CANVAS));
    }
    if !layout.gutter.is_empty() && layout.gutter.h >= 2 {
        canvas.set(
            gutter_x,
            layout.gutter.y + 1,
            '│',
            Style::new(FG_MUTED, BG_CANVAS),
        );
    }

    let left_inner = layout.left_pane.inner();
    let right_inner = layout.right_pane.inner();

    paint_hex_header(canvas, left_inner, layout);
    paint_hex_header(canvas, right_inner, layout);

    let dim_surface = Style::new(FG_DIM, BG_SURFACE);
    let dim_gutter = Style::new(FG_DIM, BG_CANVAS);
    let active_match_idx = viewer.search().active_match_index(cursor);

    for r in 0..layout.body_rows {
        let row_idx = scroll_row + r;
        let y = layout.gutter.y + 2 + r;

        if max_len == 0 {
            let label = if r == 0 { "<empty>" } else { "~" };
            if !left_inner.is_empty() {
                canvas.put_str(
                    left_inner.x + layout.pad,
                    y,
                    left_inner.right(),
                    label,
                    dim_surface,
                );
            }
            if !right_inner.is_empty() {
                canvas.put_str(
                    right_inner.x + layout.pad,
                    y,
                    right_inner.right(),
                    label,
                    dim_surface,
                );
            }
            if !layout.gutter.is_empty() {
                canvas.set(gutter_x, y, '·', dim_gutter);
            }
            continue;
        }

        if row_idx >= layout.total_rows {
            if !left_inner.is_empty() {
                canvas.put_str(
                    left_inner.x + layout.pad,
                    y,
                    left_inner.right(),
                    "~",
                    dim_surface,
                );
            }
            if !right_inner.is_empty() {
                canvas.put_str(
                    right_inner.x + layout.pad,
                    y,
                    right_inner.right(),
                    "~",
                    dim_surface,
                );
            }
            if !layout.gutter.is_empty() {
                canvas.set(gutter_x, y, '·', dim_gutter);
            }
            continue;
        }

        let base = row_idx * layout.stride;
        let row_diff = diff.row_has_diff(base, layout.stride);
        let cursor_in_row = cursor >= base && cursor < base + layout.stride;

        if !left_inner.is_empty() {
            if base < diff.left.bytes.len() {
                paint_hex_row(
                    canvas,
                    left_inner,
                    y,
                    viewer,
                    layout,
                    base,
                    true,
                    row_diff,
                    cursor_in_row,
                    active_match_idx,
                );
            } else {
                let placeholder = if r == 0 && diff.left.bytes.is_empty() {
                    "<empty>"
                } else {
                    "<EOF>"
                };
                canvas.put_str(
                    left_inner.x + layout.pad,
                    y,
                    left_inner.right(),
                    placeholder,
                    dim_surface,
                );
            }
        }

        if !right_inner.is_empty() {
            if base < diff.right.bytes.len() {
                paint_hex_row(
                    canvas,
                    right_inner,
                    y,
                    viewer,
                    layout,
                    base,
                    false,
                    row_diff,
                    cursor_in_row,
                    active_match_idx,
                );
            } else {
                let placeholder = if r == 0 && diff.right.bytes.is_empty() {
                    "<empty>"
                } else {
                    "<EOF>"
                };
                canvas.put_str(
                    right_inner.x + layout.pad,
                    y,
                    right_inner.right(),
                    placeholder,
                    dim_surface,
                );
            }
        }

        if !layout.gutter.is_empty() {
            let (g_ch, g_style) = if cursor_in_row && row_diff {
                ('≠', Style::new(FG_MOD, BG_CANVAS).bold())
            } else if cursor_in_row {
                ('▶', Style::new(FG_SKY, BG_CANVAS).bold())
            } else if row_diff {
                ('≠', Style::new(FG_MOD, BG_CANVAS))
            } else {
                ('·', dim_gutter)
            };
            canvas.set(gutter_x, y, g_ch, g_style);
        }
    }
}

fn paint_inspector_card(
    canvas: &mut Canvas,
    viewer: &Viewer,
    layout: &Layout,
    insp: &OffsetInspection,
) {
    let diff = viewer.diff();
    let max_len = diff.max_len();
    let hunk_count = diff.hunk_count();

    let l_txt = insp.left.map_or("--".to_string(), |b| {
        if layout.wide_inspector_bits {
            format!("0x{b:02X} ({b:08b} '{}')", ascii_char(b))
        } else {
            format!("0x{b:02X} '{}'", ascii_char(b))
        }
    });
    let r_txt = insp.right.map_or("--".to_string(), |b| {
        if layout.wide_inspector_bits {
            format!("0x{b:02X} ({b:08b} '{}')", ascii_char(b))
        } else {
            format!("0x{b:02X} '{}'", ascii_char(b))
        }
    });
    let xor_txt = match (insp.xor, insp.diff_bits, insp.relation) {
        (Some(x), Some(bits), _) => format!(
            "XOR 0x{x:02X} ({bits} bit{})",
            if bits == 1 { "" } else { "s" }
        ),
        (_, _, ByteRelation::Added) => "EOF+ADD".to_string(),
        (_, _, ByteRelation::Deleted) => "EOF-DEL".to_string(),
        _ => "-".to_string(),
    };
    let u16_info = match insp.u16_le {
        Some((a, b)) => format!("u16le:{a}→{b}"),
        None => "u16le:-".to_string(),
    };
    let u32_info = match insp.u32_le {
        Some((a, b)) => format!("u32le:{a}→{b}"),
        None => "u32le:-".to_string(),
    };
    let hunk_info = if hunk_count == 0 {
        "Identical files".to_string()
    } else {
        insp.hunk
            .map(|h| format!("Hunk #{}/{hunk_count}", h.id))
            .unwrap_or_else(|| "Equal region".to_string())
    };

    canvas.draw_box(
        layout.inspector,
        &BoxSpec {
            title_left: &[Span::bold("CURSOR INSPECTOR", FG_SKY)],
            title_right: &[Span::new(&hunk_info, FG_VIOLET)],
            bottom_left: &[],
            bottom_right: &[],
            border_fg: FG_BORDER_ACCENT,
            surface_bg: BG_SURFACE,
            scrollbar: None,
        },
    );

    let inner = layout.inspector.inner();
    if inner.is_empty() {
        return;
    }

    if max_len == 0 {
        canvas.put_spans_centered(
            inner,
            &[Span::new("Both files are empty (0 bytes)", FG_DIM)],
            BG_SURFACE,
        );
        return;
    }

    let off = insp.offset;
    let off_label = format!("@0x{}", format_offset(off, layout.offset_digits));
    let dec_label = format!(" ({off})");
    let left_label = format!("L:{l_txt}");
    let right_label = format!("R:{r_txt}");
    let int_label = if layout.show_inspector_u32 {
        format!("{u16_info} · {u32_info}")
    } else {
        u16_info
    };

    if layout.show_inspector_u32 {
        let spans = [
            Span::bold(&off_label, FG_SKY),
            Span::new(&dec_label, FG_MUTED),
            Span::new(" ", FG_PRIMARY),
            Span::new("│", FG_BORDER),
            Span::new(" ", FG_PRIMARY),
            Span::new(&left_label, FG_LEFT),
            Span::new(" ", FG_PRIMARY),
            Span::new("→", FG_MOD),
            Span::new(" ", FG_PRIMARY),
            Span::new(&right_label, FG_RIGHT),
            Span::new(" ", FG_PRIMARY),
            Span::new("│", FG_BORDER),
            Span::new(" ", FG_PRIMARY),
            Span::new(&xor_txt, FG_MOD),
            Span::new(" ", FG_PRIMARY),
            Span::new("│", FG_BORDER),
            Span::new(" ", FG_PRIMARY),
            Span::new(&int_label, FG_MUTED),
        ];
        canvas.put_spans_centered(inner, &spans, BG_SURFACE);
    } else {
        let spans = [
            Span::bold(&off_label, FG_SKY),
            Span::new(" ", FG_PRIMARY),
            Span::new("│", FG_BORDER),
            Span::new(" ", FG_PRIMARY),
            Span::new(&left_label, FG_LEFT),
            Span::new(" ", FG_PRIMARY),
            Span::new("→", FG_MOD),
            Span::new(" ", FG_PRIMARY),
            Span::new(&right_label, FG_RIGHT),
            Span::new(" ", FG_PRIMARY),
            Span::new("│", FG_BORDER),
            Span::new(" ", FG_PRIMARY),
            Span::new(&xor_txt, FG_MOD),
            Span::new(" ", FG_PRIMARY),
            Span::new("│", FG_BORDER),
            Span::new(" ", FG_PRIMARY),
            Span::new(&int_label, FG_MUTED),
        ];
        canvas.put_spans_centered(inner, &spans, BG_SURFACE);
    }
}

fn scope_color(scope: SearchScope) -> Color {
    match scope {
        SearchScope::Both => FG_SKY,
        SearchScope::Left => FG_LEFT,
        SearchScope::Right => FG_RIGHT,
    }
}

fn format_match_counter(viewer: &Viewer) -> (String, Color, bool) {
    let search = viewer.search();
    if search.query.is_empty() {
        return ("type string…".to_string(), FG_DIM, false);
    }
    if search.matches.is_empty() {
        return ("No match".to_string(), FG_LEFT, true);
    }
    let total = search.matches.len();
    if let Some(idx) = search.active_match_index(viewer.cursor()) {
        let text = if search.scope == SearchScope::Both {
            format!("{}/{} ({})", idx + 1, total, search.matches[idx].side.tag())
        } else {
            format!("{}/{total}", idx + 1)
        };
        (text, FG_GREEN, true)
    } else {
        (format!("–/{total}"), FG_MOD, true)
    }
}

fn paint_search_edit_bar(canvas: &mut Canvas, viewer: &Viewer, status: Rect) {
    let search = viewer.search();
    canvas.fill_rect(status, Style::new(FG_PRIMARY, BG_STATUS_BAR));

    let y = status.y;
    let right = status.right();
    let scope_text = format!("[{}]", search.scope.label());
    let prefix = [
        Span::bold(" FIND ", FG_WHITE).with_bg(BG_BRAND_PILL),
        Span::new(" ", FG_PRIMARY),
        Span::bold(&scope_text, scope_color(search.scope)).with_bg(BG_ELEVATED),
        Span::new(" ", FG_PRIMARY),
    ];
    let input_x = canvas.put_spans(status.x, y, right, &prefix, BG_STATUS_BAR);
    if input_x >= right {
        return;
    }

    let (counter_text, counter_fg, counter_bold) = format_match_counter(viewer);
    let counter_span = if counter_bold {
        Span::bold(&counter_text, counter_fg)
    } else {
        Span::new(&counter_text, counter_fg)
    };
    let full_hint = "  Tab scope · ↑↓ match · Enter · Esc ";
    let compact_hint = "  Tab · ↑↓ · Esc ";
    let minimal_hint = " ";

    let remaining = right.saturating_sub(input_x);
    let counter_w = counter_text.chars().count();
    let min_input_w = 12usize;

    let hint = if remaining >= min_input_w + 2 + counter_w + full_hint.chars().count() {
        full_hint
    } else if remaining >= min_input_w + 2 + counter_w + compact_hint.chars().count() {
        compact_hint
    } else {
        minimal_hint
    };

    let right_spans = [
        Span::new(" ", FG_PRIMARY),
        counter_span,
        Span::new(hint, FG_MUTED),
    ];
    let right_w = spans_width(&right_spans);
    let (input_end, draw_right) = if remaining > right_w + 3 {
        (right - right_w, true)
    } else if remaining > counter_w + 3 {
        (right - (counter_w + 2), false)
    } else {
        (right, false)
    };

    let input_w = input_end.saturating_sub(input_x);
    if input_w > 0 {
        let field_style = Style::new(FG_PRIMARY, BG_SURFACE);
        canvas.fill_rect(Rect::new(input_x, y, input_w, 1), field_style);

        let chars: Vec<char> = search.query.chars().collect();
        let cursor_idx = search.query[..search.input_pos.min(search.query.len())]
            .chars()
            .count();
        let scroll_chars = if cursor_idx >= input_w {
            cursor_idx + 1 - input_w
        } else {
            0
        };
        let cursor_style = Style::new(FG_DARK, FG_SKY).bold();

        for col in 0..input_w {
            let ci = scroll_chars + col;
            let x = input_x + col;
            if ci == cursor_idx {
                let ch = chars.get(ci).copied().unwrap_or(' ');
                canvas.set(x, y, ch, cursor_style);
            } else if let Some(&ch) = chars.get(ci) {
                canvas.set(x, y, ch, field_style);
            }
        }
    }

    if draw_right {
        canvas.put_spans(input_end, y, right, &right_spans, BG_STATUS_BAR);
    } else if input_end < right {
        let fallback = [
            Span::new(" ", FG_PRIMARY),
            counter_span,
            Span::new(" ", FG_PRIMARY),
        ];
        canvas.put_spans(input_end, y, right, &fallback, BG_STATUS_BAR);
    }
}

fn paint_active_search_bar(canvas: &mut Canvas, viewer: &Viewer, status: Rect) {
    let search = viewer.search();
    canvas.fill_rect(status, Style::new(FG_PRIMARY, BG_STATUS_BAR));

    let y = status.y;
    let right = status.right();
    let scope_text = format!("[{}]", search.scope.label());
    let (counter_text, counter_fg, counter_bold) = format_match_counter(viewer);
    let counter_span = if counter_bold {
        Span::bold(&counter_text, counter_fg)
    } else {
        Span::new(&counter_text, counter_fg)
    };

    let prefix = [
        Span::bold(" FIND ", FG_WHITE).with_bg(BG_BRAND_PILL),
        Span::new(" ", FG_PRIMARY),
        Span::bold(&scope_text, scope_color(search.scope)).with_bg(BG_ELEVATED),
        Span::new(" /", FG_MUTED),
    ];
    let query_x = canvas.put_spans(status.x, y, right, &prefix, BG_STATUS_BAR);
    if query_x >= right {
        return;
    }

    let full_hint = "  [/] match · / new · Esc clear ";
    let compact_hint = "  [/] · Esc ";
    let minimal_hint = " ";

    let remaining = right.saturating_sub(query_x);
    let counter_w = counter_text.chars().count();
    let full_tail_w = 2 + counter_w + full_hint.chars().count();
    let compact_tail_w = 2 + counter_w + compact_hint.chars().count();

    let hint = if remaining >= 8 + full_tail_w {
        full_hint
    } else if remaining >= 6 + compact_tail_w {
        compact_hint
    } else {
        minimal_hint
    };

    let tail_spans = [
        Span::new("  ", FG_PRIMARY),
        counter_span,
        Span::new(hint, FG_MUTED),
    ];
    let tail_w = spans_width(&tail_spans);
    let query_budget = remaining.saturating_sub(tail_w);
    let query_display = truncate_plain(&search.query, query_budget.max(1));

    let x = canvas.put_str(
        query_x,
        y,
        right,
        &query_display,
        Style::new(FG_PRIMARY, BG_STATUS_BAR).bold(),
    );
    canvas.put_spans(x, y, right, &tail_spans, BG_STATUS_BAR);
}

fn paint_status_bar(canvas: &mut Canvas, viewer: &Viewer, layout: &Layout) {
    if viewer.is_searching() {
        paint_search_edit_bar(canvas, viewer, layout.status);
        return;
    }
    if viewer.has_active_search() {
        paint_active_search_bar(canvas, viewer, layout.status);
        return;
    }

    let badge = Span::bold(" ◆ bindelta ", FG_WHITE).with_bg(BG_BRAND_PILL);
    let full_hint = Span::new(
        "  ↑/↓ row · ←/→ byte · / find · s swap · PgUp/Dn · g/G · n/p hunk · q quit",
        FG_MUTED,
    );
    let medium_hint = Span::new(
        "  ↑/↓ row · ←/→ byte · / find · s swap · g/G · n/p hunk · q quit",
        FG_MUTED,
    );
    let compact_hint = Span::new("  ↑↓ · ←→ · / find · s swap · n/p · q quit", FG_MUTED);

    let full = [badge, full_hint];
    let medium = [badge, medium_hint];
    let compact = [badge, compact_hint];
    let minimal = [badge];

    let chosen: &[Span<'_>] = if spans_width(&full) <= layout.status.w {
        &full
    } else if spans_width(&medium) <= layout.status.w {
        &medium
    } else if spans_width(&compact) <= layout.status.w {
        &compact
    } else {
        &minimal
    };

    canvas.put_spans_centered(layout.status, chosen, BG_STATUS_BAR);
}
