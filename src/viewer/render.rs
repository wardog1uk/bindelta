use crate::diff::{ByteRelation, HunkKind};

use super::Viewer;
use super::ansi::{
    BG_BRAND_PILL, BG_CANVAS, BG_CURSOR_DIFF, BG_CURSOR_EQ, BG_ELEVATED, BG_LEFT_TINT,
    BG_RIGHT_TINT, BG_STATUS_BAR, BG_SURFACE, BOLD, FG_BORDER, FG_BORDER_ACCENT, FG_BORDER_EMERALD,
    FG_BORDER_ROSE, FG_DIM, FG_GREEN, FG_LEFT, FG_MOD, FG_MUTED, FG_PRIMARY, FG_RIGHT, FG_SKY,
    FG_VIOLET, RESET, fit_line_bg, pad_center_bg, visible_len,
};
use super::layout::Layout;

/// Render the full terminal frame for `viewer` as individual width-padded ANSI lines.
pub(super) fn render_lines(viewer: &Viewer) -> Vec<String> {
    let layout = viewer.layout();
    if layout.width == 0 || layout.height == 0 {
        return Vec::new();
    }

    let mut lines = Vec::with_capacity(layout.height);
    if layout.kpi_h > 0 {
        lines.extend(render_summary_card(viewer, &layout));
    }
    if layout.main_h > 0 {
        lines.extend(render_dual_panes(viewer, &layout));
    }
    if layout.insp_h > 0 {
        lines.extend(render_inspector_card(viewer, &layout));
    }

    while lines.len() < layout.view_height {
        lines.push(fit_line_bg("", layout.width, BG_CANVAS));
    }
    lines.truncate(layout.view_height);

    if layout.height > 1 {
        lines.push(fit_line_bg(
            &render_status_bar(layout.width),
            layout.width,
            BG_STATUS_BAR,
        ));
    }
    lines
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

fn render_border_row(
    corner_l: &str,
    corner_r: &str,
    left_label: &str,
    right_label: &str,
    border_fg: &str,
    surface_bg: &str,
    width: usize,
) -> String {
    let inner_w = width - 2;
    let left_part = if left_label.is_empty() {
        String::new()
    } else {
        format!("{border_fg}─{RESET} {left_label} ")
    };
    let mut right_part = if right_label.is_empty() {
        String::new()
    } else {
        format!(" {right_label} {border_fg}─{RESET}")
    };
    let lw = visible_len(&left_part);
    let mut rw = visible_len(&right_part);
    if lw + rw > inner_w {
        right_part.clear();
        rw = 0;
    }
    let inner = if lw > inner_w {
        fit_line_bg(&left_part, inner_w, surface_bg)
    } else {
        let dashes = inner_w - lw - rw;
        format!(
            "{left_part}{border_fg}{}{RESET}{right_part}",
            "─".repeat(dashes)
        )
    };
    let line = format!("{border_fg}{corner_l}{RESET}{inner}{border_fg}{corner_r}{RESET}");
    fit_line_bg(&line, width, surface_bg)
}

#[allow(clippy::too_many_arguments)]
fn render_box(
    title_left: &str,
    title_right: &str,
    bottom_left: &str,
    bottom_right: &str,
    border_fg: &str,
    surface_bg: &str,
    content: &[String],
    width: usize,
    height: usize,
    scrollbar: Option<(usize, usize, usize)>,
) -> Vec<String> {
    if height == 0 || width == 0 {
        return vec![String::new(); height];
    }
    if width < 4 || height < 2 {
        return vec![fit_line_bg("", width, surface_bg); height];
    }

    let inner_w = width - 2;
    let mut out = Vec::with_capacity(height);

    out.push(render_border_row(
        "╭",
        "╮",
        title_left,
        title_right,
        border_fg,
        surface_bg,
        width,
    ));

    let body_h = height - 2;
    let (has_sb, thumb_pos, thumb_h) = match scrollbar {
        Some((total, visible, offset)) if total > visible && visible > 0 && body_h > 0 => {
            let th = ((visible * body_h) / total).max(1).min(body_h);
            let max_scroll = total.saturating_sub(visible).max(1);
            let tp = (offset.min(max_scroll) * body_h.saturating_sub(th)) / max_scroll;
            (true, tp, th)
        }
        _ => (false, 0, 0),
    };

    for r in 0..body_h {
        let body_raw = content.get(r).map(String::as_str).unwrap_or("");
        let body_fit = fit_line_bg(body_raw, inner_w, surface_bg);
        let right_edge = if has_sb && r >= thumb_pos && r < thumb_pos + thumb_h {
            format!("{FG_SKY}┃{RESET}")
        } else {
            format!("{border_fg}│{RESET}")
        };
        let row = format!("{border_fg}│{RESET}{body_fit}{right_edge}");
        out.push(fit_line_bg(&row, width, surface_bg));
    }

    out.push(render_border_row(
        "╰",
        "╯",
        bottom_left,
        bottom_right,
        border_fg,
        surface_bg,
        width,
    ));

    out
}

fn hstack(
    panes: &[Vec<String>],
    widths: &[usize],
    height: usize,
    gap: usize,
    canvas_bg: &str,
) -> Vec<String> {
    let mut out = Vec::with_capacity(height);
    let gap_str = if gap > 0 {
        format!("{canvas_bg}{}{RESET}", " ".repeat(gap))
    } else {
        String::new()
    };
    for r in 0..height {
        let mut row = String::new();
        for (idx, pane) in panes.iter().enumerate() {
            if idx > 0 && gap > 0 {
                row.push_str(&gap_str);
            }
            let w = widths.get(idx).copied().unwrap_or(0);
            let cell = pane.get(r).map(String::as_str).unwrap_or("");
            row.push_str(&fit_line_bg(cell, w, canvas_bg));
        }
        out.push(row);
    }
    out
}

fn is_printable_ascii(b: u8) -> bool {
    (0x20..=0x7E).contains(&b)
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

fn hunk_color(kind: HunkKind) -> &'static str {
    match kind {
        HunkKind::Mod => FG_MOD,
        HunkKind::Str => FG_SKY,
        HunkKind::Add => FG_GREEN,
        HunkKind::Del => FG_LEFT,
    }
}

fn format_hex_byte(
    byte: Option<u8>,
    rel: ByteRelation,
    is_cursor: bool,
    is_left_side: bool,
) -> String {
    match byte {
        None => {
            if is_cursor {
                format!("{BG_CURSOR_DIFF}--{RESET}")
            } else {
                format!("{FG_DIM}  {RESET}")
            }
        }
        Some(b) => {
            if is_cursor {
                let bg = if rel == ByteRelation::Equal {
                    BG_CURSOR_EQ
                } else {
                    BG_CURSOR_DIFF
                };
                format!("{bg}{b:02X}{RESET}")
            } else {
                match rel {
                    ByteRelation::Equal => {
                        if b == 0 {
                            format!("{FG_DIM}00{RESET}")
                        } else {
                            format!("{FG_PRIMARY}{b:02X}{RESET}")
                        }
                    }
                    ByteRelation::Modified => {
                        if is_left_side {
                            format!("{BG_LEFT_TINT}{FG_LEFT}{BOLD}{b:02X}{RESET}")
                        } else {
                            format!("{BG_RIGHT_TINT}{FG_GREEN}{BOLD}{b:02X}{RESET}")
                        }
                    }
                    ByteRelation::Added => {
                        format!("{BG_RIGHT_TINT}{FG_GREEN}{BOLD}{b:02X}{RESET}")
                    }
                    ByteRelation::Deleted => {
                        format!("{BG_LEFT_TINT}{FG_LEFT}{BOLD}{b:02X}{RESET}")
                    }
                }
            }
        }
    }
}

fn format_ascii_byte(
    byte: Option<u8>,
    rel: ByteRelation,
    is_cursor: bool,
    is_left_side: bool,
) -> String {
    match byte {
        None => {
            if is_cursor {
                format!("{BG_CURSOR_DIFF} {RESET}")
            } else {
                " ".to_string()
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
                format!("{bg}{ch}{RESET}")
            } else {
                match rel {
                    ByteRelation::Equal => {
                        if is_printable_ascii(b) {
                            format!("{FG_PRIMARY}{ch}{RESET}")
                        } else {
                            format!("{FG_DIM}.{RESET}")
                        }
                    }
                    ByteRelation::Modified => {
                        if is_left_side {
                            format!("{BG_LEFT_TINT}{FG_LEFT}{BOLD}{ch}{RESET}")
                        } else {
                            format!("{BG_RIGHT_TINT}{FG_GREEN}{BOLD}{ch}{RESET}")
                        }
                    }
                    ByteRelation::Added => format!("{BG_RIGHT_TINT}{FG_GREEN}{BOLD}{ch}{RESET}"),
                    ByteRelation::Deleted => format!("{BG_LEFT_TINT}{FG_LEFT}{BOLD}{ch}{RESET}"),
                }
            }
        }
    }
}

fn render_progress_bar(pct: f64, width: usize) -> String {
    if width == 0 {
        return String::new();
    }
    let filled = ((pct / 100.0) * width as f64).round() as usize;
    let filled = filled.min(width);
    let empty = width - filled;
    format!(
        "{FG_RIGHT}{}{FG_DIM}{}{RESET}",
        "█".repeat(filled),
        "░".repeat(empty)
    )
}

fn format_hex_header_row(layout: &Layout) -> String {
    let lead = " ".repeat(layout.pad);
    let off_pad = " ".repeat(layout.offset_digits);
    let sep = " ".repeat(layout.asc_sep);
    if layout.stride == 16 {
        format!(
            "{FG_MUTED}{lead}{off_pad} 00 01 02 03 04 05 06 07  08 09 0A 0B 0C 0D 0E 0F{sep}ASCII{lead}{RESET}"
        )
    } else {
        format!("{FG_MUTED}{lead}{off_pad} 00 01 02 03 04 05 06 07{sep}ASCII{lead}{RESET}")
    }
}

fn format_compact_hex_line(viewer: &Viewer, layout: &Layout, base: usize, is_left: bool) -> String {
    let diff = viewer.diff();
    let cursor = viewer.cursor();
    let bytes = if is_left {
        &diff.left.bytes
    } else {
        &diff.right.bytes
    };

    let mut hex = String::new();
    let mut asc = String::new();
    for i in 0..layout.stride {
        if i == 8 && layout.stride == 16 {
            hex.push(' ');
        }
        if i > 0 {
            hex.push(' ');
        }
        let off = base + i;
        let rel = diff.relation_at(off);
        let is_cur = off == cursor;
        let b = bytes.get(off).copied();
        hex.push_str(&format_hex_byte(b, rel, is_cur, is_left));
        asc.push_str(&format_ascii_byte(b, rel, is_cur, is_left));
    }

    let cursor_in_row = cursor >= base && cursor < base + layout.stride;
    let row_diff = diff.row_has_diff(base, layout.stride);
    let off_str = format_offset(base, layout.offset_digits);
    let off_styled = if cursor_in_row {
        format!("{FG_SKY}{BOLD}{off_str}{RESET}")
    } else if row_diff {
        format!("{FG_MOD}{off_str}{RESET}")
    } else {
        format!("{FG_MUTED}{off_str}{RESET}")
    };

    let lead = " ".repeat(layout.pad);
    let sep = " ".repeat(layout.asc_sep);
    let row_bg = if cursor_in_row { BG_ELEVATED } else { "" };
    format!("{row_bg}{lead}{off_styled}{row_bg} {hex}{row_bg}{sep}{asc}{row_bg}{lead}")
}

fn render_summary_card(viewer: &Viewer, layout: &Layout) -> Vec<String> {
    let diff = viewer.diff();
    let active_hunk = viewer.active_hunk_index().map(|i| &diff.hunks[i]);
    let delta_str = format_size_delta(diff.size_delta);
    let title_right = if diff.hunks.is_empty() {
        format!("{FG_GREEN}Identical{RESET} {FG_MUTED}·{RESET} {FG_MOD}{delta_str}{RESET}")
    } else if let Some(h) = active_hunk {
        format!(
            "{}#{} {}{RESET} {FG_MUTED}·{RESET} {FG_MOD}{delta_str}{RESET}",
            hunk_color(h.kind),
            h.id,
            hunk_tag(h.kind)
        )
    } else {
        format!("{FG_MOD}{delta_str}{RESET}")
    };

    let inner_w = layout.width.saturating_sub(2);
    let sep = if layout.width >= 96 { "  " } else { " " };
    let left_part = format!(" {FG_SKY}{BOLD}{:.1}%{RESET}", diff.identical_pct);
    let right_part = format!(
        "{FG_MOD}{}B Δ{RESET}{sep}{FG_BORDER}│{RESET}{sep}{FG_MOD}MOD:{}{RESET}{sep}{FG_SKY}STR:{}{RESET}{sep}{FG_GREEN}ADD:{}{RESET}{sep}{FG_LEFT}DEL:{}{RESET} ",
        diff.total_changed_bytes,
        diff.counts.modified,
        diff.counts.string,
        diff.counts.added,
        diff.counts.deleted
    );
    let fixed_w = visible_len(&left_part) + visible_len(&right_part);
    let bar_w = inner_w.saturating_sub(fixed_w + 2);
    let summary_line = if bar_w > 0 {
        format!(
            "{left_part} {} {right_part}",
            render_progress_bar(diff.identical_pct, bar_w)
        )
    } else {
        format!("{left_part} {right_part}")
    };

    render_box(
        &format!(
            "{FG_SKY}{BOLD}SIMILARITY{RESET} {FG_MUTED}&{RESET} {FG_VIOLET}{BOLD}HUNKS ({}){RESET}",
            diff.hunks.len()
        ),
        &title_right,
        "",
        "",
        FG_BORDER_ACCENT,
        BG_SURFACE,
        &[summary_line],
        layout.width,
        layout.kpi_h,
        None,
    )
}

fn render_dual_panes(viewer: &Viewer, layout: &Layout) -> Vec<String> {
    let diff = viewer.diff();
    let cursor = viewer.cursor();
    let scroll_row = viewer.scroll_row();
    let max_len = diff.max_len();
    let lead = " ".repeat(layout.pad);

    let mut left_content = Vec::with_capacity(layout.body_rows + 1);
    let mut right_content = Vec::with_capacity(layout.body_rows + 1);
    let mut gutter_col = Vec::with_capacity(layout.main_h);

    left_content.push(format_hex_header_row(layout));
    right_content.push(format_hex_header_row(layout));

    let gutter_cell = |sym: &str| -> String {
        if layout.gutter_w >= 3 {
            format!(" {sym} ")
        } else {
            sym.to_string()
        }
    };

    gutter_col.push(fit_line_bg(" ", layout.gutter_w, BG_CANVAS));
    gutter_col.push(fit_line_bg(
        &gutter_cell(&format!("{FG_MUTED}│{RESET}")),
        layout.gutter_w,
        BG_CANVAS,
    ));

    for r in 0..layout.body_rows {
        let row_idx = scroll_row + r;
        if max_len == 0 {
            if r == 0 {
                left_content.push(format!("{lead}{FG_DIM}<empty>{RESET}"));
                right_content.push(format!("{lead}{FG_DIM}<empty>{RESET}"));
            } else {
                left_content.push(format!("{lead}{FG_DIM}~{RESET}"));
                right_content.push(format!("{lead}{FG_DIM}~{RESET}"));
            }
            gutter_col.push(fit_line_bg(
                &gutter_cell(&format!("{FG_DIM}·{RESET}")),
                layout.gutter_w,
                BG_CANVAS,
            ));
            continue;
        }
        if row_idx >= layout.total_rows {
            left_content.push(format!("{lead}{FG_DIM}~{RESET}"));
            right_content.push(format!("{lead}{FG_DIM}~{RESET}"));
            gutter_col.push(fit_line_bg(
                &gutter_cell(&format!("{FG_DIM}·{RESET}")),
                layout.gutter_w,
                BG_CANVAS,
            ));
            continue;
        }

        let base = row_idx * layout.stride;
        let row_diff = diff.row_has_diff(base, layout.stride);
        let cursor_in_row = cursor >= base && cursor < base + layout.stride;

        if base < diff.left.bytes.len() {
            left_content.push(format_compact_hex_line(viewer, layout, base, true));
        } else if r == 0 && diff.left.bytes.is_empty() {
            left_content.push(format!("{lead}{FG_DIM}<empty>{RESET}"));
        } else {
            left_content.push(format!("{lead}{FG_DIM}<EOF>{RESET}"));
        }

        if base < diff.right.bytes.len() {
            right_content.push(format_compact_hex_line(viewer, layout, base, false));
        } else if r == 0 && diff.right.bytes.is_empty() {
            right_content.push(format!("{lead}{FG_DIM}<empty>{RESET}"));
        } else {
            right_content.push(format!("{lead}{FG_DIM}<EOF>{RESET}"));
        }

        let g_sym = if cursor_in_row && row_diff {
            format!("{FG_MOD}{BOLD}≠{RESET}")
        } else if cursor_in_row {
            format!("{FG_SKY}{BOLD}▶{RESET}")
        } else if row_diff {
            format!("{FG_MOD}≠{RESET}")
        } else {
            format!("{FG_DIM}·{RESET}")
        };
        gutter_col.push(fit_line_bg(
            &gutter_cell(&g_sym),
            layout.gutter_w,
            BG_CANVAS,
        ));
    }

    while gutter_col.len() < layout.main_h {
        gutter_col.push(fit_line_bg(" ", layout.gutter_w, BG_CANVAS));
    }

    let inner_w = layout.pane_w.saturating_sub(2);
    let left_size_str = format!("{}B", diff.left.bytes.len());
    let right_size_str = format!("{}B", diff.right.bytes.len());
    let left_name_max = inner_w
        .saturating_sub("LEFT · ".len() + left_size_str.len() + 7)
        .max(6);
    let right_name_max = inner_w
        .saturating_sub("RIGHT · ".len() + right_size_str.len() + 7)
        .max(6);

    let cur_row_label = if layout.total_rows == 0 {
        "row 0/0".to_string()
    } else {
        format!("row {}/{}", cursor / layout.stride + 1, layout.total_rows)
    };

    let sb = Some((layout.total_rows, layout.body_rows, scroll_row));
    let left_box = render_box(
        &format!(
            "{FG_LEFT}{BOLD}LEFT · {}{RESET}",
            truncate_plain(&diff.left.name, left_name_max)
        ),
        &format!("{FG_MUTED}{left_size_str}{RESET}"),
        &format!(
            "{FG_MUTED}H={:.2} · #{:08X}{RESET}",
            diff.left.entropy, diff.left.hash
        ),
        &format!("{FG_MUTED}{}B/row{RESET}", layout.stride),
        FG_BORDER_ROSE,
        BG_SURFACE,
        &left_content,
        layout.pane_w,
        layout.main_h,
        sb,
    );
    let right_box = render_box(
        &format!(
            "{FG_RIGHT}{BOLD}RIGHT · {}{RESET}",
            truncate_plain(&diff.right.name, right_name_max)
        ),
        &format!("{FG_MUTED}{right_size_str}{RESET}"),
        &format!(
            "{FG_MUTED}H={:.2} · #{:08X}{RESET}",
            diff.right.entropy, diff.right.hash
        ),
        &format!("{FG_MUTED}{cur_row_label}{RESET}"),
        FG_BORDER_EMERALD,
        BG_SURFACE,
        &right_content,
        layout.pane_w,
        layout.main_h,
        sb,
    );

    let paired = hstack(
        &[left_box, gutter_col, right_box],
        &[layout.pane_w, layout.gutter_w, layout.pane_w],
        layout.main_h,
        0,
        BG_CANVAS,
    );
    paired
        .into_iter()
        .map(|row| pad_center_bg(&row, layout.width, BG_CANVAS))
        .collect()
}

fn render_inspector_card(viewer: &Viewer, layout: &Layout) -> Vec<String> {
    let diff = viewer.diff();
    let max_len = diff.max_len();
    let insp = diff.inspect(viewer.cursor());

    let l_txt = insp.left.map_or("--".to_string(), |b| {
        if layout.width >= 134 {
            format!("0x{b:02X} ({b:08b} '{}')", ascii_char(b))
        } else {
            format!("0x{b:02X} '{}'", ascii_char(b))
        }
    });
    let r_txt = insp.right.map_or("--".to_string(), |b| {
        if layout.width >= 134 {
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
    let hunk_info = if diff.hunks.is_empty() {
        "Identical files".to_string()
    } else {
        insp.hunk_index
            .map(|i| format!("Hunk #{}/{}", i + 1, diff.hunks.len()))
            .unwrap_or_else(|| "Equal region".to_string())
    };

    let off = insp.offset;
    let off_hex = format_offset(off, layout.offset_digits);
    let insp_line = if max_len == 0 {
        format!(" {FG_DIM}Both files are empty (0 bytes){RESET}")
    } else if layout.width >= 104 {
        format!(
            " {FG_SKY}{BOLD}@0x{off_hex}{RESET} {FG_MUTED}({off}){RESET} {FG_BORDER}│{RESET} {FG_LEFT}L:{l_txt}{RESET} {FG_MOD}→{RESET} {FG_RIGHT}R:{r_txt}{RESET} {FG_BORDER}│{RESET} {FG_MOD}{xor_txt}{RESET} {FG_BORDER}│{RESET} {FG_MUTED}{u16_info} · {u32_info}{RESET}"
        )
    } else {
        format!(
            " {FG_SKY}{BOLD}@0x{off_hex}{RESET} {FG_BORDER}│{RESET} {FG_LEFT}L:{l_txt}{RESET} {FG_MOD}→{RESET} {FG_RIGHT}R:{r_txt}{RESET} {FG_BORDER}│{RESET} {FG_MOD}{xor_txt}{RESET} {FG_BORDER}│{RESET} {FG_MUTED}{u16_info}{RESET}"
        )
    };

    render_box(
        &format!("{FG_SKY}{BOLD}CURSOR INSPECTOR{RESET}"),
        &format!("{FG_VIOLET}{hunk_info}{RESET}"),
        "",
        "",
        FG_BORDER_ACCENT,
        BG_SURFACE,
        &[insp_line],
        layout.width,
        layout.insp_h,
        None,
    )
}

fn render_status_bar(width: usize) -> String {
    let badge = format!("{BG_BRAND_PILL} ◆ bindelta {RESET}");
    let full_hint =
        format!("{FG_MUTED}  ↑/↓ row · ←/→ byte · PgUp/Dn · g/G · n/p hunk · q quit{RESET}");
    let compact_hint = format!("{FG_MUTED}  ↑↓ row · ←→ byte · n/p hunk · q quit{RESET}");
    let combined = if visible_len(&badge) + visible_len(&full_hint) <= width {
        format!("{badge}{full_hint}")
    } else if visible_len(&badge) + visible_len(&compact_hint) <= width {
        format!("{badge}{compact_hint}")
    } else {
        badge
    };
    pad_center_bg(&combined, width, BG_STATUS_BAR)
}
