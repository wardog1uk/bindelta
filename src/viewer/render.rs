use std::borrow::Cow;

use crate::diff::{
    AlignedSlot, ByteRelation, Endianness, HunkKind, OffsetInspection, SearchScope,
    is_printable_ascii,
};

use super::canvas::{
    BG_BRAND_PILL, BG_CANVAS, BG_CURSOR_DIFF, BG_CURSOR_EQ, BG_ELEVATED, BG_LEFT_TINT, BG_MATCH,
    BG_MATCH_ACTIVE, BG_RIGHT_TINT, BG_STATUS_BAR, BG_SURFACE, BoxSpec, Canvas, Color, FG_BORDER,
    FG_BORDER_ACCENT, FG_BORDER_EMERALD, FG_BORDER_ROSE, FG_DARK, FG_DIM, FG_GREEN, FG_LEFT,
    FG_MOD, FG_MUTED, FG_PRIMARY, FG_RIGHT, FG_SKY, FG_VIOLET, FG_WHITE, Span, Style, spans_width,
};
use super::layout::{
    INSPECTOR_TITLE_LEFT, INSPECTOR_TITLE_SEP, InspectorTitleMode, Layout, PaneLayout, Rect,
    SEARCH_BRAND_LABEL, SearchBarLayout, SummaryBarText,
};
use super::prompt::LinePrompt;
use super::rows::DisplayRow;
use super::{
    GotoPrompt, KEYBINDINGS, KeybindingDoc, KeybindingSection, MatchHighlight, Overlay, SearchMode,
    Viewer,
};

const HEX_DIGITS: &[u8; 16] = b"0123456789ABCDEF";

/// Clear `out` and render the full terminal frame for `viewer` into it as a `\n`-joined
/// exact-width ANSI string, reusing `out`'s buffer allocation.
pub(super) fn render_frame_into(viewer: &Viewer, out: &mut String) {
    let layout = viewer.layout();
    if layout.width == 0 || layout.height == 0 {
        out.clear();
        return;
    }

    let mut canvas = Canvas::new(layout.width, layout.height, BG_CANVAS);
    let insp = viewer.diff().inspect(viewer.cursor());

    if !layout.summary.outer.is_empty() {
        paint_summary_card(&mut canvas, viewer, layout, &insp);
    }
    if !layout.left_pane.outer.is_empty() {
        paint_dual_panes(&mut canvas, viewer, layout);
    }
    if !layout.inspector.outer.is_empty() {
        paint_inspector_card(&mut canvas, viewer, layout, &insp);
    }
    if !layout.status.is_empty() {
        paint_status_bar(&mut canvas, viewer, layout);
    }
    if matches!(viewer.overlay(), Overlay::Help) {
        paint_help_modal(&mut canvas, layout);
    }

    canvas.write_frame(out);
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

pub(super) const fn endian_badge(endian: Endianness) -> &'static str {
    match endian {
        Endianness::Little => "[LE]",
        Endianness::Big => "[BE]",
    }
}

fn endian_suffix(endian: Endianness) -> &'static str {
    match endian {
        Endianness::Little => "le",
        Endianness::Big => "be",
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

    let mut title_left_buf = [Span::new("", FG_PRIMARY); 7];
    let mut title_left_len = 3;
    title_left_buf[0] = Span::bold("SIMILARITY", FG_SKY);
    title_left_buf[1] = Span::new(" & ", FG_MUTED);
    title_left_buf[2] = Span::bold(&hunks_label, FG_VIOLET);
    if diff.mode().is_aligned() {
        title_left_buf[title_left_len] = Span::new(" ", FG_PRIMARY);
        title_left_buf[title_left_len + 1] = Span::bold("[ALIGN]", FG_RIGHT).with_bg(BG_ELEVATED);
        title_left_len += 2;
    }
    if viewer.is_diff_only() {
        title_left_buf[title_left_len] = Span::new(" ", FG_PRIMARY);
        title_left_buf[title_left_len + 1] = Span::bold("[DIFF ONLY]", FG_MOD).with_bg(BG_ELEVATED);
        title_left_len += 2;
    }
    let title_left = &title_left_buf[..title_left_len];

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
        layout.summary.outer,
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

    let bar = layout.summary;
    let inner = bar.inner;
    if inner.is_empty() {
        return;
    }

    let text = SummaryBarText::from_diff(diff);
    let sep = bar.sep();
    let left_spans = [Span::bold(&text.pct, FG_SKY)];
    let right_spans = [
        Span::new(&text.changed, FG_MOD),
        Span::new(sep, FG_PRIMARY),
        Span::new("│", FG_BORDER),
        Span::new(sep, FG_PRIMARY),
        Span::new(&text.modified, FG_MOD),
        Span::new(sep, FG_PRIMARY),
        Span::new(&text.string, FG_SKY),
        Span::new(sep, FG_PRIMARY),
        Span::new(&text.added, FG_GREEN),
        Span::new(sep, FG_PRIMARY),
        Span::new(&text.deleted, FG_LEFT),
        Span::new(" ", FG_PRIMARY),
    ];
    debug_assert_eq!(spans_width(&left_spans), bar.left_w);
    debug_assert_eq!(spans_width(&right_spans), bar.right_w);

    let y = inner.y;
    canvas.put_spans(inner.x, y, inner.right(), &left_spans, BG_SURFACE);

    if !bar.minimap.is_empty() {
        let max_len = diff.aligned_len();
        let buckets = diff.diff_minimap(bar.minimap.w);
        let cursor_bucket = bar.minimap_cursor_bucket(viewer.cursor(), max_len);
        let identical_style = Style::new(FG_RIGHT, BG_SURFACE);
        let empty_style = Style::new(FG_DIM, BG_SURFACE);
        let cursor_diff_style = Style::new(FG_WHITE, BG_SURFACE).bold();
        let cursor_eq_style = Style::new(FG_SKY, BG_SURFACE).bold();
        let is_identical = diff.hunk_count() == 0;

        for (i, &bucket) in buckets.iter().enumerate() {
            let x = bar.minimap.x + i;
            if x >= bar.minimap.right() {
                break;
            }
            let (ch, style) = if cursor_bucket == Some(i) {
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
            canvas.set(x, bar.minimap.y, ch, style);
        }
    }

    canvas.put_spans(bar.right_x, y, inner.right(), &right_spans, BG_SURFACE);
}

fn paint_hex_header(canvas: &mut Canvas, pane: PaneLayout) {
    if pane.inner.is_empty() {
        return;
    }
    let y = pane.header_y();
    let limit = pane.inner.right();
    let style = Style::new(FG_MUTED, BG_SURFACE);
    let cols = if pane.stride == 16 {
        "00 01 02 03 04 05 06 07  08 09 0A 0B 0C 0D 0E 0F"
    } else {
        "00 01 02 03 04 05 06 07"
    };
    canvas.put_str(pane.hex_x, y, limit, cols, style);
    canvas.put_str(pane.ascii_x, y, limit, "ASCII", style);
}

#[allow(clippy::too_many_arguments)]
fn paint_hex_row(
    canvas: &mut Canvas,
    pane: PaneLayout,
    y: usize,
    viewer: &Viewer,
    layout: &Layout,
    slots: &[AlignedSlot],
    row_addr: Option<usize>,
    is_left: bool,
    row_diff: bool,
    cursor_in_row: bool,
    active_match_idx: Option<usize>,
) {
    let inner = pane.inner;
    let cursor = viewer.cursor();
    let search = viewer.search();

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
    if let Some(addr) = row_addr {
        canvas.put_hex_u32(
            pane.offset_x,
            y,
            limit,
            addr,
            layout.offset_digits,
            off_style,
        );
    } else {
        let gap_addr_style = if cursor_in_row {
            Style::new(FG_MUTED, row_bg)
        } else {
            Style::new(FG_DIM, row_bg)
        };
        for d in 0..layout.offset_digits {
            let x = pane.offset_x + d;
            if x >= limit {
                break;
            }
            canvas.set(x, y, '·', gap_addr_style);
        }
    }

    for (i, &slot) in slots.iter().enumerate() {
        let x = pane.hex_byte_x(i);
        if x >= limit {
            break;
        }
        let is_cur = slot.pos == cursor;
        let (byte, file_off) = if is_left {
            (slot.left, slot.left_offset)
        } else {
            (slot.right, slot.right_offset)
        };
        let match_hl = search.match_highlight_at(file_off, is_left, active_match_idx);
        let style = hex_byte_style(byte, slot.relation, is_cur, is_left, match_hl, row_bg);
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
            None if slot.is_gap => {
                canvas.set(x, y, '·', style);
                if x + 1 < limit {
                    canvas.set(x + 1, y, '·', style);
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

    for (i, &slot) in slots.iter().enumerate() {
        let x = pane.ascii_byte_x(i);
        if x >= limit {
            break;
        }
        let is_cur = slot.pos == cursor;
        let (byte, file_off) = if is_left {
            (slot.left, slot.left_offset)
        } else {
            (slot.right, slot.right_offset)
        };
        let match_hl = search.match_highlight_at(file_off, is_left, active_match_idx);
        let (ch, style) = if byte.is_none() && !is_cur && slot.is_gap {
            ('·', Style::new(FG_DIM, row_bg))
        } else {
            ascii_byte_style(byte, slot.relation, is_cur, is_left, match_hl, row_bg)
        };
        canvas.set(x, y, ch, style);
    }
}

fn paint_dual_panes(canvas: &mut Canvas, viewer: &Viewer, layout: &Layout) {
    let diff = viewer.diff();
    let cursor = viewer.cursor();
    let scroll_row = viewer.scroll_row();
    let max_len = diff.aligned_len();

    let left_pane = layout.left_pane;
    let right_pane = layout.right_pane;
    let gutter = layout.gutter;
    let inner_w = left_pane.outer.w.saturating_sub(2);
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
    let rows = viewer.rows();
    let diff_only = rows.is_diff_only();
    let sb_total_rows = rows.display_len(layout.total_rows);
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
        left_pane.outer,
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
        right_pane.outer,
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

    if let Some((swap_x, swap_y)) = gutter.swap_icon {
        canvas.set(swap_x, swap_y, '⇄', Style::new(FG_SKY, BG_CANVAS));
    }
    if let Some((div_x, div_y)) = gutter.header_divider {
        canvas.set(div_x, div_y, '│', Style::new(FG_MUTED, BG_CANVAS));
    }

    let left_inner = left_pane.inner;
    let right_inner = right_pane.inner;

    paint_hex_header(canvas, left_pane);
    paint_hex_header(canvas, right_pane);

    let dim_surface = Style::new(FG_DIM, BG_SURFACE);
    let dim_gutter = Style::new(FG_DIM, BG_CANVAS);
    let active_match_idx = viewer.search().active_match_index(cursor, diff);
    let mut slot_buf = [AlignedSlot {
        pos: 0,
        left_offset: None,
        right_offset: None,
        left: None,
        right: None,
        relation: ByteRelation::Equal,
        is_gap: false,
    }; 16];

    let paint_placeholder_row = |canvas: &mut Canvas, y: usize, label: &str| {
        if !left_inner.is_empty() {
            canvas.put_str(
                left_pane.offset_x,
                y,
                left_inner.right(),
                label,
                dim_surface,
            );
        }
        if !right_inner.is_empty() {
            canvas.put_str(
                right_pane.offset_x,
                y,
                right_inner.right(),
                label,
                dim_surface,
            );
        }
        if !gutter.outer.is_empty() {
            canvas.set(gutter.center_x, y, '·', dim_gutter);
        }
    };

    for r in 0..layout.body_rows {
        let row_idx = scroll_row + r;
        let y = layout.data_row_y(r);

        if max_len == 0 || !rows.has_data_rows(layout.total_rows) {
            let label = if r == 0 {
                if max_len == 0 {
                    "<empty>"
                } else {
                    "<no differences (d for full)>"
                }
            } else {
                "~"
            };
            paint_placeholder_row(canvas, y, label);
            continue;
        }

        let file_row_idx = match rows.display_row_at(row_idx, layout.total_rows) {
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
                if !gutter.outer.is_empty() {
                    canvas.set(gutter.center_x, y, '⋮', dim_gutter);
                }
                continue;
            }
            None => {
                paint_placeholder_row(canvas, y, "~");
                continue;
            }
        };

        let base = file_row_idx * layout.stride;
        let slot_count = diff.fill_row_slots(base, &mut slot_buf[..layout.stride]);
        let row_slots = &slot_buf[..slot_count];
        let row_diff = row_slots.iter().any(|s| s.relation != ByteRelation::Equal);
        let cursor_in_row = cursor >= base && cursor < base + layout.stride;

        if !left_inner.is_empty() {
            let left_addr = row_slots.iter().find_map(|s| s.left_offset);
            let left_has_gap = row_slots
                .iter()
                .any(|s| s.left_offset.is_none() && s.is_gap);
            if left_addr.is_some() || left_has_gap {
                paint_hex_row(
                    canvas,
                    left_pane,
                    y,
                    viewer,
                    layout,
                    row_slots,
                    left_addr,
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
                    left_pane.offset_x,
                    y,
                    left_inner.right(),
                    placeholder,
                    dim_surface,
                );
            }
        }

        if !right_inner.is_empty() {
            let right_addr = row_slots.iter().find_map(|s| s.right_offset);
            let right_has_gap = row_slots
                .iter()
                .any(|s| s.right_offset.is_none() && s.is_gap);
            if right_addr.is_some() || right_has_gap {
                paint_hex_row(
                    canvas,
                    right_pane,
                    y,
                    viewer,
                    layout,
                    row_slots,
                    right_addr,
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
                    right_pane.offset_x,
                    y,
                    right_inner.right(),
                    placeholder,
                    dim_surface,
                );
            }
        }

        if !gutter.outer.is_empty() {
            let (g_ch, g_style) = if cursor_in_row && row_diff {
                ('≠', Style::new(FG_MOD, BG_CANVAS).bold())
            } else if cursor_in_row {
                ('▶', Style::new(FG_SKY, BG_CANVAS).bold())
            } else if row_diff {
                ('≠', Style::new(FG_MOD, BG_CANVAS))
            } else {
                ('·', dim_gutter)
            };
            canvas.set(gutter.center_x, y, g_ch, g_style);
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
    let max_len = diff.aligned_len();
    let hunk_count = diff.hunk_count();
    let endian = viewer.endianness();
    let endian_suffix = endian_suffix(endian);
    let endian_badge = endian_badge(endian);
    let inspector = layout.inspector;

    let l_txt = insp.left.map_or("--".to_string(), |b| {
        if inspector.wide_bits {
            format!("0x{b:02X} ({b:08b} '{}')", ascii_char(b))
        } else {
            format!("0x{b:02X} '{}'", ascii_char(b))
        }
    });
    let r_txt = insp.right.map_or("--".to_string(), |b| {
        if inspector.wide_bits {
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
        (_, _, ByteRelation::Added) => {
            if insp.is_alignment_gap {
                "INS+ADD".to_string()
            } else {
                "EOF+ADD".to_string()
            }
        }
        (_, _, ByteRelation::Deleted) => {
            if insp.is_alignment_gap {
                "GAP-DEL".to_string()
            } else {
                "EOF-DEL".to_string()
            }
        }
        _ => "-".to_string(),
    };
    let u16_info = match insp.u16(endian) {
        Some((a, b)) => format!("u16{endian_suffix}:{a}→{b}"),
        None => format!("u16{endian_suffix}:-"),
    };
    let u32_info = match insp.u32(endian) {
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

    let title_left = [Span::bold(INSPECTOR_TITLE_LEFT, FG_SKY)];
    let endian_span = Span::bold(endian_badge, FG_SKY).with_bg(BG_ELEVATED);
    let full_title_right = [
        Span::new(&hunk_info, FG_VIOLET),
        Span::new(INSPECTOR_TITLE_SEP, FG_MUTED),
        endian_span,
    ];
    let compact_title_right = [endian_span];

    let title_right: &[Span<'_>] = match inspector.title_mode(hunk_info.chars().count()) {
        InspectorTitleMode::Full => &full_title_right,
        InspectorTitleMode::Compact => &compact_title_right,
        InspectorTitleMode::None => &[],
    };

    canvas.draw_box(
        inspector.outer,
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

    let inner = inspector.inner;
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
    let mut off_buf2 = [0u8; 8];
    let (off_label, dec_label) =
        if !diff.mode().is_aligned() || insp.left_offset == insp.right_offset {
            let off_hex = format_offset_buf(off, layout.offset_digits, &mut off_buf);
            (format!("@0x{off_hex}"), format!(" ({off})"))
        } else {
            match (insp.left_offset, insp.right_offset) {
                (Some(l), Some(r)) => {
                    let l_hex = format_offset_buf(l, layout.offset_digits, &mut off_buf);
                    let r_hex = format_offset_buf(r, layout.offset_digits, &mut off_buf2);
                    let delta = insp.shift().unwrap_or(0);
                    if inspector.show_u32 {
                        (format!("L@0x{l_hex} R@0x{r_hex}"), format!(" ({delta:+})"))
                    } else {
                        (format!("@0x{l_hex}/0x{r_hex}"), String::new())
                    }
                }
                (None, Some(r)) => {
                    let r_hex = format_offset_buf(r, layout.offset_digits, &mut off_buf);
                    (format!("L:-- R@0x{r_hex}"), format!(" ({r})"))
                }
                (Some(l), None) => {
                    let l_hex = format_offset_buf(l, layout.offset_digits, &mut off_buf);
                    (format!("L@0x{l_hex} R:--"), format!(" ({l})"))
                }
                (None, None) => {
                    let off_hex = format_offset_buf(off, layout.offset_digits, &mut off_buf);
                    (format!("@0x{off_hex}"), format!(" ({off})"))
                }
            }
        };
    let left_label = format!("L:{l_txt}");
    let right_label = format!("R:{r_txt}");
    let int_label = if inspector.show_u32 {
        format!("{u16_info} · {u32_info}")
    } else {
        u16_info
    };

    if inspector.show_u32 {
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
        let i16_label = insp.i16(endian).map(|(sa, sb)| {
            if sa == sb {
                format!("i16{endian_suffix}:{sa}")
            } else {
                format!("i16{endian_suffix}:{sa}→{sb}")
            }
        });

        if inspector.wide_extra {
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
    if search.input.is_empty() {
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
    if let Some(idx) = search.active_match_index(viewer.cursor(), viewer.diff()) {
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

fn paint_search_pills(
    canvas: &mut Canvas,
    bar: SearchBarLayout,
    scope: SearchScope,
    mode: SearchMode,
) {
    if !bar.brand.is_empty() {
        canvas.put_str(
            bar.brand.x,
            bar.brand.y,
            bar.brand.right(),
            SEARCH_BRAND_LABEL,
            Style::new(FG_WHITE, BG_BRAND_PILL).bold(),
        );
    }
    if !bar.scope_pill.is_empty() {
        let scope_text = format!("[{}]", scope.label());
        canvas.put_str(
            bar.scope_pill.x,
            bar.scope_pill.y,
            bar.scope_pill.right(),
            &scope_text,
            Style::new(scope_color(scope), BG_ELEVATED).bold(),
        );
    }
    if !bar.mode_pill.is_empty() {
        let mode_text = format!("[{}]", mode.label());
        canvas.put_str(
            bar.mode_pill.x,
            bar.mode_pill.y,
            bar.mode_pill.right(),
            &mode_text,
            Style::new(mode_color(mode), BG_ELEVATED).bold(),
        );
    }
}

struct PromptBarSpec<'a> {
    status: Rect,
    input_x: usize,
    prompt: &'a LinePrompt,
    badge: Span<'a>,
    min_input_w: usize,
    full_hint: Option<&'a str>,
    compact_hint: &'a str,
}

/// Shared horizontally-scrolling input field and right-aligned badge/hint painter
/// used by both the Search edit bar and the Go-to-Offset bar.
fn paint_prompt_input_and_tail(canvas: &mut Canvas, spec: PromptBarSpec<'_>) {
    let y = spec.status.y;
    let right = spec.status.right();
    if spec.input_x >= right {
        return;
    }

    let remaining = right.saturating_sub(spec.input_x);
    let badge_w = spec.badge.text.chars().count();
    let hint = if let Some(full) = spec.full_hint
        && remaining >= spec.min_input_w + 2 + badge_w + full.chars().count()
    {
        full
    } else if remaining >= spec.min_input_w + 2 + badge_w + spec.compact_hint.chars().count() {
        spec.compact_hint
    } else {
        " "
    };

    let right_spans = [
        Span::new(" ", FG_PRIMARY),
        spec.badge,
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

    let input_w = input_end.saturating_sub(spec.input_x);
    if input_w > 0 {
        let field_style = Style::new(FG_PRIMARY, BG_SURFACE);
        canvas.fill_rect(Rect::new(spec.input_x, y, input_w, 1), field_style);

        let chars: Vec<char> = spec.prompt.as_str().chars().collect();
        let cursor_idx = spec.prompt.cursor_char_index();
        let scroll_chars = if cursor_idx >= input_w {
            cursor_idx + 1 - input_w
        } else {
            0
        };
        let cursor_style = Style::new(FG_DARK, FG_SKY).bold();

        for col in 0..input_w {
            let ci = scroll_chars + col;
            let x = spec.input_x + col;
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
            spec.badge,
            Span::new(" ", FG_PRIMARY),
        ];
        canvas.put_spans(input_end, y, right, &fallback, BG_STATUS_BAR);
    }
}

fn paint_search_edit_bar(canvas: &mut Canvas, viewer: &Viewer, layout: &Layout) {
    let status = layout.status;
    let search = viewer.search();
    canvas.fill_rect(status, Style::new(FG_PRIMARY, BG_STATUS_BAR));

    let bar = layout.search_bar(search.scope, search.mode);
    paint_search_pills(canvas, bar, search.scope, search.mode);

    let (counter_text, counter_fg, counter_bold) = format_match_counter(viewer);
    let counter_span = if counter_bold {
        Span::bold(&counter_text, counter_fg)
    } else {
        Span::new(&counter_text, counter_fg)
    };

    paint_prompt_input_and_tail(
        canvas,
        PromptBarSpec {
            status,
            input_x: bar.edit_input_x,
            prompt: &search.input,
            badge: counter_span,
            min_input_w: 12,
            full_hint: Some("  Tab scope · ^X hex/str · ↑↓ match · Enter · Esc "),
            compact_hint: "  Tab · ^X · ↑↓ · Esc ",
        },
    );
}

fn paint_active_search_bar(canvas: &mut Canvas, viewer: &Viewer, layout: &Layout) {
    let status = layout.status;
    let search = viewer.search();
    canvas.fill_rect(status, Style::new(FG_PRIMARY, BG_STATUS_BAR));

    let y = status.y;
    let right = status.right();
    let bar = layout.search_bar(search.scope, search.mode);
    paint_search_pills(canvas, bar, search.scope, search.mode);
    canvas.put_str(
        bar.committed_prefix_x,
        y,
        right,
        " /",
        Style::new(FG_MUTED, BG_STATUS_BAR),
    );
    let query_x = bar.committed_query_x;
    if query_x >= right {
        return;
    }

    let (counter_text, counter_fg, counter_bold) = format_match_counter(viewer);
    let counter_span = if counter_bold {
        Span::bold(&counter_text, counter_fg)
    } else {
        Span::new(&counter_text, counter_fg)
    };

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
    let query_display = truncate_plain(search.query(), query_budget.max(1));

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

    paint_prompt_input_and_tail(
        canvas,
        PromptBarSpec {
            status,
            input_x,
            prompt: &goto.input,
            badge: badge_span,
            min_input_w: 10,
            full_hint: (!goto.input.as_str().trim().is_empty())
                .then_some("  hex · =dec · % · h# · Enter · Esc "),
            compact_hint: "  Enter · Esc ",
        },
    );
}

fn paint_status_bar(canvas: &mut Canvas, viewer: &Viewer, layout: &Layout) {
    match viewer.overlay() {
        Overlay::Goto(goto) => {
            paint_goto_bar(canvas, goto, layout);
            return;
        }
        Overlay::SearchEdit { .. } => {
            paint_search_edit_bar(canvas, viewer, layout);
            return;
        }
        Overlay::None | Overlay::Help => {}
    }
    if viewer.search().active {
        paint_active_search_bar(canvas, viewer, layout);
        return;
    }

    let badge = Span::bold(" ◆ bindelta ", FG_WHITE).with_bg(BG_BRAND_PILL);
    let wide_hint = Span::new(
        "  ↑/↓ row · ←/→ byte · / find · : goto · a align · s swap · e LE/BE · d diff · n/p hunk · ? help · q quit",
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

    let nav_keys: Vec<&KeybindingDoc> = KEYBINDINGS
        .iter()
        .filter(|k| k.section == KeybindingSection::Navigation)
        .collect();
    let action_keys: Vec<&KeybindingDoc> = KEYBINDINGS
        .iter()
        .filter(|k| k.section == KeybindingSection::Actions)
        .collect();

    let nav_key_w = nav_keys
        .iter()
        .map(|k| k.modal_keys.chars().count())
        .max()
        .unwrap_or(0);
    let action_key_w = action_keys
        .iter()
        .map(|k| k.modal_keys.chars().count())
        .max()
        .unwrap_or(0);
    let nav_col_w = nav_keys
        .iter()
        .map(|k| nav_key_w + 1 + k.modal_desc.chars().count())
        .max()
        .unwrap_or(0)
        .max("NAVIGATION".len());
    let action_col_w = action_keys
        .iter()
        .map(|k| action_key_w + 1 + k.modal_desc.chars().count())
        .max()
        .unwrap_or(0)
        .max("SEARCH, VIEW & ACTIONS".len());

    // Inner width needed for two side-by-side columns with 1-cell outer margins and a 1-cell gap.
    let col2_offset = 1 + nav_col_w + 1;
    let min_two_col_inner_w = col2_offset + action_col_w + 1;
    let desired_w = min_two_col_inner_w + 2;
    let two_col_rows = nav_keys.len().max(action_keys.len());
    // Header + key rows + divider + legend header + 2 legend rows + blank gap + footer + 2 borders.
    let desired_h = two_col_rows + 9;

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
    let col2_x = inner.x + col2_offset;
    let two_cols = inner.w >= min_two_col_inner_w;
    let row_count = if two_cols {
        two_col_rows
    } else {
        nav_keys.len()
    };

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

    let paint_key_entry = |canvas: &mut Canvas,
                           x: usize,
                           y: usize,
                           limit: usize,
                           key_w: usize,
                           key_fg: Color,
                           entry: &KeybindingDoc| {
        let padded = format!("{:<key_w$}", entry.modal_keys);
        canvas.put_spans(
            x,
            y,
            limit,
            &[
                Span::bold(&padded, key_fg),
                Span::new(" ", FG_PRIMARY),
                Span::new(entry.modal_desc, FG_PRIMARY),
            ],
            BG_SURFACE,
        );
    };

    for idx in 0..row_count {
        if y >= content_bottom {
            break;
        }
        let left_limit = if two_cols {
            col2_x.saturating_sub(1).min(inner.right())
        } else {
            inner.right()
        };
        if let Some(entry) = nav_keys.get(idx) {
            paint_key_entry(canvas, inner.x + 1, y, left_limit, nav_key_w, FG_MOD, entry);
        }
        if two_cols
            && col2_x < inner.right()
            && let Some(entry) = action_keys.get(idx)
        {
            paint_key_entry(
                canvas,
                col2_x,
                y,
                inner.right(),
                action_key_w,
                FG_SKY,
                entry,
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
