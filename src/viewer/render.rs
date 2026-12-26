use std::borrow::Cow;

use crate::diff::{ByteRelation, HunkKind, OffsetInspection, SearchScope, is_printable_ascii};

use super::canvas::{
    BG_BRAND_PILL, BG_CANVAS, BG_CURSOR_DIFF, BG_CURSOR_EQ, BG_ELEVATED, BG_LEFT_TINT, BG_MATCH,
    BG_MATCH_ACTIVE, BG_RIGHT_TINT, BG_STATUS_BAR, BG_SURFACE, BoxSpec, Canvas, Color, FG_BORDER,
    FG_BORDER_ACCENT, FG_BORDER_EMERALD, FG_BORDER_ROSE, FG_DARK, FG_DIM, FG_GREEN, FG_LEFT,
    FG_MOD, FG_MUTED, FG_PRIMARY, FG_RIGHT, FG_SKY, FG_VIOLET, FG_WHITE, Span, Style, spans_width,
};
use super::layout::{Layout, Rect};
use super::{DisplayRow, Endianness, GotoPrompt, MatchHighlight, Overlay, SearchMode, Viewer};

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
    if matches!(viewer.overlay(), Overlay::Help) {
        paint_help_modal(&mut canvas, &layout);
    }

    canvas.into_frame()
}

fn truncate_plain(s: &str, max_chars: usize) -> Cow<'_, str> {
    let count = s.chars().count();
    if count <= max_chars {
        return Cow::Borrowed(s);
    }
    if max_chars == 0 {
        return Cow::Borrowed("");
    }
    if max_chars == 1 {
        return Cow::Borrowed(".");
    }
    let mut out: String = s.chars().take(max_chars - 1).collect();
    out.push('…');
    Cow::Owned(out)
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

fn format_offset_buf(off: usize, digits: usize, buf: &mut [u8; 8]) -> &str {
    let width = digits.min(buf.len());
    let mut value = off;
    for i in (0..width).rev() {
        buf[i] = HEX_DIGITS[value & 0x0F];
        value >>= 4;
    }
    std::str::from_utf8(&buf[..width]).unwrap_or("")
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

    let title_left_normal = [
        Span::bold("SIMILARITY", FG_SKY),
        Span::new(" & ", FG_MUTED),
        Span::bold(&hunks_label, FG_VIOLET),
    ];
    let title_left_diff = [
        Span::bold("SIMILARITY", FG_SKY),
        Span::new(" & ", FG_MUTED),
        Span::bold(&hunks_label, FG_VIOLET),
        Span::new(" ", FG_PRIMARY),
        Span::bold("[DIFF ONLY]", FG_MOD).with_bg(BG_ELEVATED),
    ];
    let title_left: &[Span<'_>] = if viewer.is_diff_only() {
        &title_left_diff
    } else {
        &title_left_normal
    };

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
            title_left,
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
        let max_len = diff.max_len();
        let buckets = diff.diff_minimap(bar_w);
        let cursor_bucket = if max_len > 0 {
            (((viewer.cursor() as u128 * bar_w as u128) / max_len as u128) as usize).min(bar_w - 1)
        } else {
            usize::MAX
        };
        let identical_style = Style::new(FG_RIGHT, BG_SURFACE);
        let empty_style = Style::new(FG_DIM, BG_SURFACE);
        let cursor_diff_style = Style::new(FG_WHITE, BG_SURFACE).bold();
        let cursor_eq_style = Style::new(FG_SKY, BG_SURFACE).bold();
        let is_identical = diff.hunk_count() == 0;

        for (i, &bucket) in buckets.iter().enumerate() {
            if x >= inner.right() {
                break;
            }
            let (ch, style) = if i == cursor_bucket {
                if bucket.is_some() {
                    ('█', cursor_diff_style)
                } else {
                    ('█', cursor_eq_style)
                }
            } else if let Some(kind) = bucket {
                ('█', Style::new(hunk_color(kind), BG_SURFACE))
            } else if is_identical {
                ('█', identical_style)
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

    let off_style = if cursor_in_row {
        Style::new(FG_SKY, row_bg).bold()
    } else if row_diff {
        Style::new(FG_MOD, row_bg)
    } else {
        Style::new(FG_MUTED, row_bg)
    };

    let limit = inner.right();
    canvas.put_hex_u32(
        inner.x + layout.pad,
        y,
        limit,
        base,
        layout.offset_digits,
        off_style,
    );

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
        match byte {
            Some(b) => {
                canvas.put_hex_byte(x, y, limit, b, style);
            }
            None if is_cur => {
                canvas.set(x, y, '-', style);
                if x + 1 < limit {
                    canvas.set(x + 1, y, '-', style);
                }
            }
            None => {
                canvas.set(x, y, ' ', style);
                if x + 1 < limit {
                    canvas.set(x + 1, y, ' ', style);
                }
            }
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
    let diff_only = viewer.is_diff_only();
    let diff_rows = viewer.diff_display_rows();
    let sb_total_rows = if diff_only {
        diff_rows.len()
    } else {
        layout.total_rows
    };
    let cur_row_label = if layout.total_rows == 0 {
        "row 0/0".to_string()
    } else if diff_only {
        format!(
            "diff · row {}/{}",
            cursor / layout.stride + 1,
            layout.total_rows
        )
    } else {
        format!("row {}/{}", cursor / layout.stride + 1, layout.total_rows)
    };

    let sb = Some((sb_total_rows, layout.body_rows, scroll_row));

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

        let file_row_idx = if diff_only {
            if diff_rows.is_empty() {
                let label = if r == 0 {
                    "<no differences (d for full)>"
                } else {
                    "~"
                };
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
            match diff_rows.get(row_idx).copied() {
                Some(DisplayRow::Data(fr)) => fr,
                Some(DisplayRow::Fold { skipped_rows }) => {
                    let fold_label = format!(
                        "··· {skipped_rows} unchanged row{} ···",
                        if skipped_rows == 1 { "" } else { "s" }
                    );
                    let fold_spans = [Span::new(&fold_label, FG_DIM)];
                    if !left_inner.is_empty() {
                        canvas.put_spans_centered(
                            Rect::new(left_inner.x, y, left_inner.w, 1),
                            &fold_spans,
                            BG_SURFACE,
                        );
                    }
                    if !right_inner.is_empty() {
                        canvas.put_spans_centered(
                            Rect::new(right_inner.x, y, right_inner.w, 1),
                            &fold_spans,
                            BG_SURFACE,
                        );
                    }
                    if !layout.gutter.is_empty() {
                        canvas.set(gutter_x, y, '⋮', dim_gutter);
                    }
                    continue;
                }
                None => {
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
            }
        } else {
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
            row_idx
        };

        let base = file_row_idx * layout.stride;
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
    let endian = viewer.endianness();
    let endian_suffix = endian.suffix();
    let endian_badge = endian.badge();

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
    let u16_vals = insp.u16_le.map(|(a, b)| match endian {
        Endianness::Little => (a, b),
        Endianness::Big => (a.swap_bytes(), b.swap_bytes()),
    });
    let u32_vals = insp.u32_le.map(|(a, b)| match endian {
        Endianness::Little => (a, b),
        Endianness::Big => (a.swap_bytes(), b.swap_bytes()),
    });
    let u16_info = match u16_vals {
        Some((a, b)) => format!("u16{endian_suffix}:{a}→{b}"),
        None => format!("u16{endian_suffix}:-"),
    };
    let u32_info = match u32_vals {
        Some((a, b)) => format!("u32{endian_suffix}:{a}→{b}"),
        None => format!("u32{endian_suffix}:-"),
    };
    let hunk_info = if hunk_count == 0 {
        "Identical files".to_string()
    } else {
        insp.hunk
            .map(|h| format!("Hunk #{}/{hunk_count}", h.id))
            .unwrap_or_else(|| "Equal region".to_string())
    };

    let title_left = [Span::bold("CURSOR INSPECTOR", FG_SKY)];
    let endian_span = Span::bold(endian_badge, FG_SKY).with_bg(BG_ELEVATED);
    let full_title_right = [
        Span::new(&hunk_info, FG_VIOLET),
        Span::new(" · ", FG_MUTED),
        endian_span,
    ];
    let compact_title_right = [endian_span];

    let border_inner_w = layout.inspector.w.saturating_sub(2);
    let left_title_w = spans_width(&title_left) + 3;
    let title_right: &[Span<'_>] =
        if left_title_w + spans_width(&full_title_right) + 3 <= border_inner_w {
            &full_title_right
        } else if left_title_w + spans_width(&compact_title_right) + 3 <= border_inner_w {
            &compact_title_right
        } else {
            &[]
        };

    canvas.draw_box(
        layout.inspector,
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
    let mut off_buf = [0u8; 8];
    let off_hex = format_offset_buf(off, layout.offset_digits, &mut off_buf);
    let off_label = format!("@0x{off_hex}");
    let dec_label = format!(" ({off})");
    let left_label = format!("L:{l_txt}");
    let right_label = format!("R:{r_txt}");
    let int_label = if layout.show_inspector_u32 {
        format!("{u16_info} · {u32_info}")
    } else {
        u16_info
    };

    if layout.show_inspector_u32 {
        let mut spans = vec![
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

        // On wide terminals, show a crisp 8-bit diff mask when L != R and/or signed i16
        // preview whenever it fits cleanly with symmetric centering margins.
        let i16_label = u16_vals.map(|(a, b)| {
            let sa = a as i16;
            let sb = b as i16;
            if sa == sb {
                format!("i16{endian_suffix}:{sa}")
            } else {
                format!("i16{endian_suffix}:{sa}→{sb}")
            }
        });

        if layout.wide_inspector_extra {
            if let Some(x) = insp.xor.filter(|&x| x != 0) {
                // " │ Δ " (5) + 8 bit cells = 13 cols
                if spans_width(&spans) + 13 + 2 <= inner.w {
                    spans.push(Span::new(" ", FG_PRIMARY));
                    spans.push(Span::new("│", FG_BORDER));
                    spans.push(Span::new(" ", FG_PRIMARY));
                    spans.push(Span::bold("Δ", FG_MOD));
                    spans.push(Span::new(" ", FG_PRIMARY));
                    for bit in (0..8).rev() {
                        if (x >> bit) & 1 != 0 {
                            spans.push(Span::bold("●", FG_MOD));
                        } else {
                            spans.push(Span::new("·", FG_DIM));
                        }
                    }
                }
            }
            if let Some(ref signed) = i16_label {
                let extra_w = 3 + signed.chars().count();
                if spans_width(&spans) + extra_w + 2 <= inner.w {
                    spans.push(Span::new(" ", FG_PRIMARY));
                    spans.push(Span::new("│", FG_BORDER));
                    spans.push(Span::new(" ", FG_PRIMARY));
                    spans.push(Span::new(signed, FG_MUTED));
                }
            }
        }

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

fn mode_color(mode: SearchMode) -> Color {
    match mode {
        SearchMode::String => FG_VIOLET,
        SearchMode::Hex => FG_MOD,
    }
}

fn format_match_counter(viewer: &Viewer) -> (String, Color, bool) {
    let search = viewer.search();
    if search.query.is_empty() {
        let placeholder = match search.mode {
            SearchMode::String => "type string…",
            SearchMode::Hex => "hex (e.g. DE ?? EF)…",
        };
        return (placeholder.to_string(), FG_DIM, false);
    }
    if search.invalid_hex {
        return ("Invalid hex".to_string(), FG_MOD, true);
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

fn paint_search_edit_bar(canvas: &mut Canvas, viewer: &Viewer, input_pos: usize, status: Rect) {
    let search = viewer.search();
    canvas.fill_rect(status, Style::new(FG_PRIMARY, BG_STATUS_BAR));

    let y = status.y;
    let right = status.right();
    let scope_text = format!("[{}]", search.scope.label());
    let mode_text = format!("[{}]", search.mode.label());
    let prefix = [
        Span::bold(" FIND ", FG_WHITE).with_bg(BG_BRAND_PILL),
        Span::new(" ", FG_PRIMARY),
        Span::bold(&scope_text, scope_color(search.scope)).with_bg(BG_ELEVATED),
        Span::new(" ", FG_PRIMARY),
        Span::bold(&mode_text, mode_color(search.mode)).with_bg(BG_ELEVATED),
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
    let full_hint = "  Tab scope · ^X hex/str · ↑↓ match · Enter · Esc ";
    let compact_hint = "  Tab · ^X · ↑↓ · Esc ";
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
        let cursor_idx = search.query[..input_pos.min(search.query.len())]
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
    let mode_text = format!("[{}]", search.mode.label());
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
        Span::new(" ", FG_PRIMARY),
        Span::bold(&mode_text, mode_color(search.mode)).with_bg(BG_ELEVATED),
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

fn paint_goto_bar(canvas: &mut Canvas, goto: &GotoPrompt, layout: &Layout) {
    let status = layout.status;
    canvas.fill_rect(status, Style::new(FG_PRIMARY, BG_STATUS_BAR));

    let y = status.y;
    let right = status.right();
    let prefix = [
        Span::bold(" GOTO ", FG_WHITE).with_bg(BG_BRAND_PILL),
        Span::new(" ", FG_PRIMARY),
    ];
    let input_x = canvas.put_spans(status.x, y, right, &prefix, BG_STATUS_BAR);
    if input_x >= right {
        return;
    }

    let (badge_text, badge_fg, badge_bg, badge_bold) = if let Some(preview) = goto.preview {
        let mut off_buf = [0u8; 8];
        let off_hex = format_offset_buf(preview.offset, layout.offset_digits, &mut off_buf);
        let text = match preview.hunk {
            Some(num) => format!("H#{num} @0x{off_hex} ({})", preview.offset),
            None => format!("@0x{off_hex} ({})", preview.offset),
        };
        (text, FG_GREEN, None, true)
    } else if let Some(err) = goto.error {
        (format!(" {err} "), FG_LEFT, Some(BG_LEFT_TINT), true)
    } else {
        ("hex · =dec · % · h#".to_string(), FG_DIM, None, false)
    };

    let mut badge_span = if badge_bold {
        Span::bold(&badge_text, badge_fg)
    } else {
        Span::new(&badge_text, badge_fg)
    };
    if let Some(bg) = badge_bg {
        badge_span = badge_span.with_bg(bg);
    }

    let full_hint = "  hex · =dec · % · h# · Enter · Esc ";
    let compact_hint = "  Enter · Esc ";
    let minimal_hint = " ";

    let remaining = right.saturating_sub(input_x);
    let badge_w = badge_text.chars().count();
    let min_input_w = 10usize;

    let hint = if goto.input.trim().is_empty() {
        if remaining >= min_input_w + 2 + badge_w + compact_hint.chars().count() {
            compact_hint
        } else {
            minimal_hint
        }
    } else if remaining >= min_input_w + 2 + badge_w + full_hint.chars().count() {
        full_hint
    } else if remaining >= min_input_w + 2 + badge_w + compact_hint.chars().count() {
        compact_hint
    } else {
        minimal_hint
    };

    let right_spans = [
        Span::new(" ", FG_PRIMARY),
        badge_span,
        Span::new(hint, FG_MUTED),
    ];
    let right_w = spans_width(&right_spans);
    let (input_end, draw_right) = if remaining > right_w + 3 {
        (right - right_w, true)
    } else if remaining > badge_w + 3 {
        (right - (badge_w + 2), false)
    } else {
        (right, false)
    };

    let input_w = input_end.saturating_sub(input_x);
    if input_w > 0 {
        let field_style = Style::new(FG_PRIMARY, BG_SURFACE);
        canvas.fill_rect(Rect::new(input_x, y, input_w, 1), field_style);

        let chars: Vec<char> = goto.input.chars().collect();
        let cursor_idx = goto.input[..goto.input_pos.min(goto.input.len())]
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
            badge_span,
            Span::new(" ", FG_PRIMARY),
        ];
        canvas.put_spans(input_end, y, right, &fallback, BG_STATUS_BAR);
    }
}

fn paint_status_bar(canvas: &mut Canvas, viewer: &Viewer, layout: &Layout) {
    match viewer.overlay() {
        Overlay::Goto(goto) => {
            paint_goto_bar(canvas, goto, layout);
            return;
        }
        Overlay::SearchEdit(edit) => {
            paint_search_edit_bar(canvas, viewer, edit.input_pos, layout.status);
            return;
        }
        Overlay::None | Overlay::Help => {}
    }
    if viewer.search().active {
        paint_active_search_bar(canvas, viewer, layout.status);
        return;
    }

    let badge = Span::bold(" ◆ bindelta ", FG_WHITE).with_bg(BG_BRAND_PILL);
    let wide_hint = Span::new(
        "  ↑/↓ row · ←/→ byte · / find · : goto · s swap · e LE/BE · d diff · n/p hunk · ? help · q quit",
        FG_MUTED,
    );
    let full_hint = Span::new(
        "  ↑/↓ row · ←/→ byte · / find · : goto · s swap · n/p hunk · ? help · q quit",
        FG_MUTED,
    );
    let medium_hint = Span::new(
        "  ↑/↓ · ←/→ · / find · : goto · s swap · n/p · ? help · q quit",
        FG_MUTED,
    );
    let compact_hint = Span::new("  ↑↓ · / find · : goto · ? help · q quit", FG_MUTED);

    let wide = [badge, wide_hint];
    let full = [badge, full_hint];
    let medium = [badge, medium_hint];
    let compact = [badge, compact_hint];
    let minimal = [badge];

    let chosen: &[Span<'_>] = if spans_width(&wide) <= layout.status.w {
        &wide
    } else if spans_width(&full) <= layout.status.w {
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

fn paint_help_modal(canvas: &mut Canvas, layout: &Layout) {
    if layout.width == 0 || layout.height == 0 {
        return;
    }

    canvas.dim_all();

    let desired_w = 76usize;
    let desired_h = 16usize;
    let modal_w = if layout.width >= desired_w + 2 {
        desired_w
    } else if layout.width >= 6 {
        layout.width - 2
    } else {
        layout.width
    };
    let modal_h = if layout.height >= desired_h + 2 {
        desired_h
    } else if layout.height >= 6 {
        layout.height - 2
    } else {
        layout.height
    };

    let modal_x = layout.width.saturating_sub(modal_w) / 2;
    let modal_y = layout.height.saturating_sub(modal_h) / 2;
    let modal = Rect::new(modal_x, modal_y, modal_w, modal_h);

    let title_left = [
        Span::bold("BINDELTA", FG_SKY),
        Span::new(" · ", FG_MUTED),
        Span::bold("KEYBINDINGS & LEGEND", FG_VIOLET),
    ];

    canvas.draw_box(
        modal,
        &BoxSpec {
            title_left: &title_left,
            title_right: &[],
            bottom_left: &[],
            bottom_right: &[],
            border_fg: FG_BORDER_ACCENT,
            surface_bg: BG_SURFACE,
            scrollbar: None,
        },
    );

    let inner = modal.inner();
    if inner.is_empty() {
        return;
    }

    let footer_text = "Press ? or Esc or click to close";
    let footer_y = inner.bottom() - 1;
    let content_h = inner.h.saturating_sub(1);
    let col2_x = inner.x + 33;
    let two_cols = inner.w >= 66;

    let key_rows: [(&str, &str, &str, &str); 7] = [
        (
            "↑/↓  j/k",
            "Move row",
            "/  Ctrl+F",
            "Find STR/HEX (^X, [/] match)",
        ),
        (
            "←/→  h/l",
            "Move byte",
            ":  Ctrl+G",
            "Go to offset (0x/=dec/%/h#)",
        ),
        ("PgUp/Dn", "Page (Ctrl+U/D)", "s", "Swap left/right panes"),
        (
            "g / G",
            "Start / End of file",
            "e",
            "Toggle endianness (LE/BE)",
        ),
        ("n / p", "Next / Prev hunk", "d", "Toggle diff-only view"),
        ("Click", "Byte / ⇄ / [LE]", "?", "Toggle help & legend"),
        ("Wheel", "Scroll viewport", "q / Esc", "Quit / close prompt"),
    ];

    let mut y = inner.y;
    let content_bottom = inner.y + content_h;

    if y < content_bottom {
        canvas.put_spans(
            inner.x + 1,
            y,
            inner.right(),
            &[Span::bold("NAVIGATION", FG_SKY)],
            BG_SURFACE,
        );
        if two_cols && col2_x < inner.right() {
            canvas.put_spans(
                col2_x,
                y,
                inner.right(),
                &[Span::bold("SEARCH, VIEW & ACTIONS", FG_VIOLET)],
                BG_SURFACE,
            );
        }
        y += 1;
    }

    for (k1, d1, k2, d2) in key_rows {
        if y >= content_bottom {
            break;
        }
        let left_limit = if two_cols {
            col2_x.min(inner.right())
        } else {
            inner.right()
        };
        let k1_padded = format!("{k1:<10}");
        canvas.put_spans(
            inner.x + 1,
            y,
            left_limit,
            &[
                Span::bold(&k1_padded, FG_MOD),
                Span::new(" ", FG_PRIMARY),
                Span::new(d1, FG_PRIMARY),
            ],
            BG_SURFACE,
        );
        if two_cols && col2_x < inner.right() {
            let k2_padded = format!("{k2:<10}");
            canvas.put_spans(
                col2_x,
                y,
                inner.right(),
                &[
                    Span::bold(&k2_padded, FG_SKY),
                    Span::new(" ", FG_PRIMARY),
                    Span::new(d2, FG_PRIMARY),
                ],
                BG_SURFACE,
            );
        }
        y += 1;
    }

    if y < content_bottom {
        let div_style = Style::new(FG_BORDER, BG_SURFACE);
        for x in inner.x..inner.right() {
            canvas.set(x, y, '─', div_style);
        }
        y += 1;
    }

    if y < content_bottom {
        canvas.put_spans(
            inner.x + 1,
            y,
            inner.right(),
            &[Span::bold("COLOR LEGEND", FG_SKY)],
            BG_SURFACE,
        );
        y += 1;
    }

    if y < content_bottom {
        let row1 = [
            Span::bold(" MOD ", FG_MOD).with_bg(BG_ELEVATED),
            Span::new(" Modified  ", FG_MUTED),
            Span::bold(" STR ", FG_SKY).with_bg(BG_ELEVATED),
            Span::new(" String  ", FG_MUTED),
            Span::bold(" ADD ", FG_GREEN).with_bg(BG_RIGHT_TINT),
            Span::new(" Added  ", FG_MUTED),
            Span::bold(" DEL ", FG_LEFT).with_bg(BG_LEFT_TINT),
            Span::new(" Deleted", FG_MUTED),
        ];
        canvas.put_spans(inner.x + 1, y, inner.right(), &row1, BG_SURFACE);
        y += 1;
    }

    if y < content_bottom {
        let row2 = [
            Span::bold(" ACTIVE MATCH ", FG_WHITE).with_bg(BG_MATCH_ACTIVE),
            Span::new(" Current  ", FG_MUTED),
            Span::bold(" MATCH ", FG_VIOLET).with_bg(BG_MATCH),
            Span::new(" Other  ", FG_MUTED),
            Span::bold(" CURSOR ", FG_DARK).with_bg(BG_CURSOR_DIFF),
            Span::new(" Diff ", FG_MUTED),
            Span::bold(" CURSOR ", FG_DARK).with_bg(BG_CURSOR_EQ),
            Span::new(" Equal", FG_MUTED),
        ];
        canvas.put_spans(inner.x + 1, y, inner.right(), &row2, BG_SURFACE);
    }

    canvas.put_spans_centered(
        Rect::new(inner.x, footer_y, inner.w, 1),
        &[Span::new(footer_text, FG_MUTED)],
        BG_SURFACE,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn truncate_plain_borrows_when_fitting_and_truncates_with_ellipsis() {
        assert!(matches!(
            truncate_plain("short.bin", 9),
            Cow::Borrowed("short.bin")
        ));
        assert!(matches!(
            truncate_plain("short.bin", 20),
            Cow::Borrowed("short.bin")
        ));
        assert!(matches!(
            truncate_plain("long_file.bin", 0),
            Cow::Borrowed("")
        ));
        assert!(matches!(
            truncate_plain("long_file.bin", 1),
            Cow::Borrowed(".")
        ));
        assert_eq!(
            truncate_plain("firmware_v1.bin", 6),
            Cow::Owned::<str>("firmw…".to_string())
        );
    }

    #[test]
    fn format_offset_buf_formats_stack_hex_without_allocating() {
        let mut buf = [0u8; 8];
        assert_eq!(format_offset_buf(0x0042, 4, &mut buf), "0042");
        assert_eq!(format_offset_buf(0x12_3456, 6, &mut buf), "123456");
        assert_eq!(format_offset_buf(0xDEAD_BEEF, 8, &mut buf), "DEADBEEF");
    }
}
