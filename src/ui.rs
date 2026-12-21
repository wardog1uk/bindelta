use crate::app::AppState;
use crate::diff::{ByteRelation, ascii_char, is_printable_ascii, read_u16_le, read_u32_le};

// 24-bit TrueColor Dark Slate Dashboard Palette
const RESET: &str = "\x1b[0m";
const BOLD: &str = "\x1b[1m";

const BG_CANVAS: &str = "\x1b[48;2;15;17;26m"; // #0F111A
const BG_SURFACE: &str = "\x1b[48;2;22;25;37m"; // #161925
const BG_ELEVATED: &str = "\x1b[48;2;31;36;55m"; // #1F2437
const BG_LEFT_TINT: &str = "\x1b[48;2;52;27;38m"; // #341B26
const BG_RIGHT_TINT: &str = "\x1b[48;2;25;48;38m"; // #193026
const BG_CURSOR_EQ: &str = "\x1b[48;2;125;207;255;38;2;15;17;26;1m";
const BG_CURSOR_DIFF: &str = "\x1b[48;2;247;198;99;38;2;15;17;26;1m";
const BG_STATUS_BAR: &str = "\x1b[48;2;11;13;20m"; // #0B0D14
const BG_BRAND_PILL: &str = "\x1b[48;2;59;91;219;38;2;255;255;255;1m";

const FG_PRIMARY: &str = "\x1b[38;2;228;232;245m"; // #E4E8F5
const FG_MUTED: &str = "\x1b[38;2;126;136;168m"; // #7E88A8
const FG_DIM: &str = "\x1b[38;2;75;84;114m"; // #4B5472
const FG_BORDER: &str = "\x1b[38;2;52;60;89m"; // #343C59
const FG_BORDER_ACCENT: &str = "\x1b[38;2;95;168;255m"; // #5FA8FF
const FG_BORDER_ROSE: &str = "\x1b[38;2;155;78;98m";
const FG_BORDER_EMERALD: &str = "\x1b[38;2;72;148;124m";
const FG_LEFT: &str = "\x1b[38;2;247;118;142m"; // #F7768E
const FG_RIGHT: &str = "\x1b[38;2;115;218;202m"; // #73DACA
const FG_GREEN: &str = "\x1b[38;2;158;206;106m"; // #9ECE6A
const FG_MOD: &str = "\x1b[38;2;224;175;104m"; // #E0AF68
const FG_SKY: &str = "\x1b[38;2;125;207;255m"; // #7DCFFF
const FG_VIOLET: &str = "\x1b[38;2;187;154;247m"; // #BB9AF7

/// Render the terminal frame as individual padded lines for `width` x `height`.
pub fn render_lines(state: &mut AppState, width: usize, height: usize) -> Vec<String> {
    if width == 0 || height == 0 {
        return Vec::new();
    }
    let view_height = height.saturating_sub(1).max(1);
    let mut lines = render_side_by_side(state, width, view_height);
    while lines.len() < view_height {
        lines.push(fit_line_bg("", width, BG_CANVAS));
    }
    lines.truncate(view_height);
    if height > 1 {
        lines.push(fit_line_bg(&render_status_bar(width), width, BG_STATUS_BAR));
    }
    lines
}

/// Render the complete terminal frame for `width` x `height`.
pub fn render_frame(state: &mut AppState, width: usize, height: usize) -> String {
    render_lines(state, width, height).join("\n")
}

/// Count visible 1-column characters while ignoring ANSI CSI escape sequences.
pub fn visible_len(s: &str) -> usize {
    let mut len = 0usize;
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c == '\x1b' {
            if chars.next() == Some('[') {
                for esc in chars.by_ref() {
                    if ('@'..='~').contains(&esc) {
                        break;
                    }
                }
            }
        } else {
            len += 1;
        }
    }
    len
}

/// Fit an ANSI-styled string to an exact visible width under `bg`,
/// restoring `bg` and `FG_PRIMARY` after any internal `\x1b[0m` reset.
pub fn fit_line_bg(s: &str, width: usize, bg: &str) -> String {
    if width == 0 {
        return String::new();
    }
    let mut out = String::with_capacity(s.len() + 48);
    if !bg.is_empty() {
        out.push_str(bg);
        out.push_str(FG_PRIMARY);
    }
    let mut vis = 0usize;
    let mut chars = s.chars().peekable();

    while let Some(c) = chars.next() {
        if c == '\x1b' {
            if chars.peek() == Some(&'[') {
                let mut seq = String::from("\x1b[");
                chars.next();
                for esc in chars.by_ref() {
                    seq.push(esc);
                    if ('@'..='~').contains(&esc) {
                        break;
                    }
                }
                out.push_str(&seq);
                if seq == RESET && !bg.is_empty() {
                    out.push_str(bg);
                    out.push_str(FG_PRIMARY);
                }
            } else {
                out.push(c);
            }
        } else {
            if vis >= width {
                break;
            }
            out.push(c);
            vis += 1;
        }
    }

    if vis < width {
        out.extend(std::iter::repeat_n(' ', width - vis));
    }
    out.push_str(RESET);
    out
}

fn pad_center_bg(s: &str, width: usize, bg: &str) -> String {
    let v = visible_len(s);
    if v >= width {
        return fit_line_bg(s, width, bg);
    }
    let left_pad = (width - v) / 2;
    let right_pad = width - v - left_pad;
    let combined = format!("{}{}{}", " ".repeat(left_pad), s, " ".repeat(right_pad));
    fit_line_bg(&combined, width, bg)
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

fn hunk_color(kind: crate::diff::HunkKind) -> &'static str {
    match kind {
        crate::diff::HunkKind::Mod => FG_MOD,
        crate::diff::HunkKind::Str => FG_SKY,
        crate::diff::HunkKind::Add => FG_GREEN,
        crate::diff::HunkKind::Del => FG_LEFT,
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

fn format_hex_header_row(off_digits: usize, stride: usize, pad: usize, asc_sep: usize) -> String {
    let lead = " ".repeat(pad);
    let off_pad = " ".repeat(off_digits);
    let sep = " ".repeat(asc_sep);
    if stride == 16 {
        format!(
            "{FG_MUTED}{lead}{off_pad} 00 01 02 03 04 05 06 07  08 09 0A 0B 0C 0D 0E 0F{sep}ASCII{lead}{RESET}"
        )
    } else {
        format!("{FG_MUTED}{lead}{off_pad} 00 01 02 03 04 05 06 07{sep}ASCII{lead}{RESET}")
    }
}

fn format_compact_hex_line(
    state: &AppState,
    base: usize,
    stride: usize,
    off_digits: usize,
    is_left: bool,
    pad: usize,
    asc_sep: usize,
) -> String {
    let bytes = if is_left {
        &state.diff.left.bytes
    } else {
        &state.diff.right.bytes
    };

    let mut hex = String::new();
    let mut asc = String::new();
    for i in 0..stride {
        if i == 8 && stride == 16 {
            hex.push(' ');
        }
        if i > 0 {
            hex.push(' ');
        }
        let off = base + i;
        let rel = state.diff.relation_at(off);
        let is_cur = off == state.cursor;
        let b = bytes.get(off).copied();
        hex.push_str(&format_hex_byte(b, rel, is_cur, is_left));
        asc.push_str(&format_ascii_byte(b, rel, is_cur, is_left));
    }

    let cursor_in_row = state.cursor >= base && state.cursor < base + stride;
    let row_diff = state.diff.row_has_diff(base, stride);
    let off_str = format_offset(base, off_digits);
    let off_styled = if cursor_in_row {
        format!("{FG_SKY}{BOLD}{off_str}{RESET}")
    } else if row_diff {
        format!("{FG_MOD}{off_str}{RESET}")
    } else {
        format!("{FG_MUTED}{off_str}{RESET}")
    };

    let lead = " ".repeat(pad);
    let sep = " ".repeat(asc_sep);
    let row_bg = if cursor_in_row { BG_ELEVATED } else { "" };
    format!("{row_bg}{lead}{off_styled}{row_bg} {hex}{row_bg}{sep}{asc}{row_bg}{lead}")
}

fn render_side_by_side(state: &mut AppState, width: usize, view_height: usize) -> Vec<String> {
    let mut lines = Vec::with_capacity(view_height);
    let stride = state.stride_for_width(width);
    let off_digits = state.diff.offset_digits();

    let kpi_h = if view_height >= 12 { 3usize } else { 0usize };
    let insp_h = if view_height >= 10 { 3usize } else { 0usize };
    let main_h = view_height.saturating_sub(kpi_h + insp_h);
    let body_rows = main_h.saturating_sub(3);
    state.clamp_scroll(stride, body_rows);

    let active_hunk = state.active_hunk_index().map(|i| &state.diff.hunks[i]);

    // 1. Top 2-card KPI strip (SIMILARITY + HUNKS)
    if kpi_h > 0 {
        let w0 = width.saturating_sub(1) / 2;
        let w1 = width.saturating_sub(1 + w0);
        let bar_w = w0.saturating_sub(21).clamp(6, 28);
        let card_sim = render_box(
            &format!("{FG_SKY}{BOLD}SIMILARITY{RESET}"),
            &format!(
                "{FG_MOD}{}{RESET}",
                format_size_delta(state.diff.size_delta)
            ),
            "",
            "",
            FG_BORDER_ACCENT,
            BG_SURFACE,
            &[format!(
                " {FG_SKY}{BOLD}{:.1}%{RESET} {} {FG_MOD}{}B Δ{RESET}",
                state.diff.identical_pct,
                render_progress_bar(state.diff.identical_pct, bar_w),
                state.diff.total_changed_bytes
            )],
            w0,
            kpi_h,
            None,
        );

        let hunk_badge = if state.diff.hunks.is_empty() {
            format!("{FG_GREEN}Identical{RESET}")
        } else {
            active_hunk
                .map(|h| format!("{}#{} {}{RESET}", hunk_color(h.kind), h.id, h.kind.tag()))
                .unwrap_or_default()
        };
        let sep = if w1 >= 44 { "  " } else { " " };
        let card_hunks = render_box(
            &format!("{FG_VIOLET}{BOLD}HUNKS ({}){RESET}", state.diff.hunks.len()),
            &hunk_badge,
            "",
            "",
            FG_BORDER,
            BG_SURFACE,
            &[format!(
                " {FG_MOD}MOD:{}{RESET}{sep}{FG_SKY}STR:{}{RESET}{sep}{FG_GREEN}ADD:{}{RESET}{sep}{FG_LEFT}DEL:{}{RESET}",
                state.diff.counts.modified,
                state.diff.counts.string,
                state.diff.counts.added,
                state.diff.counts.deleted
            )],
            w1,
            kpi_h,
            None,
        );

        lines.extend(hstack(
            &[card_sim, card_hunks],
            &[w0, w1],
            kpi_h,
            1,
            BG_CANVAS,
        ));
    }

    // 2. Main Side-by-Side Dual Panels + Center Diff Gutter (tight-fit & centered together)
    if main_h > 0 {
        let hex_w = if stride == 16 { 48usize } else { 23usize };
        let asc_w = stride;
        let comfy_box_w = (off_digits + 1 + hex_w + 2 + asc_w + 2) + 2;
        let comfy_total = comfy_box_w * 2 + 3;
        let tight_box_w = (off_digits + 1 + hex_w + 1 + asc_w) + 2;
        let tight_total = tight_box_w * 2 + 1;

        let (pane_w, gutter_w, pad, asc_sep) = if width >= comfy_total {
            (comfy_box_w, 3usize, 1usize, 2usize)
        } else if width >= tight_total {
            (tight_box_w, 1usize, 0usize, 1usize)
        } else {
            (width.saturating_sub(1) / 2, 1usize, 0usize, 1usize)
        };

        let max_len = state.diff.max_len();
        let total_rows = if max_len == 0 {
            0
        } else {
            max_len.div_ceil(stride)
        };
        let lead = " ".repeat(pad);

        let mut left_content = Vec::with_capacity(body_rows + 1);
        let mut right_content = Vec::with_capacity(body_rows + 1);
        let mut gutter_col = Vec::with_capacity(main_h);

        left_content.push(format_hex_header_row(off_digits, stride, pad, asc_sep));
        right_content.push(format_hex_header_row(off_digits, stride, pad, asc_sep));

        let gutter_cell = |sym: &str| -> String {
            if gutter_w >= 3 {
                format!(" {sym} ")
            } else {
                sym.to_string()
            }
        };

        gutter_col.push(fit_line_bg(" ", gutter_w, BG_CANVAS));
        gutter_col.push(fit_line_bg(
            &gutter_cell(&format!("{FG_MUTED}│{RESET}")),
            gutter_w,
            BG_CANVAS,
        ));

        for r in 0..body_rows {
            let row_idx = state.scroll_row + r;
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
                    gutter_w,
                    BG_CANVAS,
                ));
                continue;
            }
            if row_idx >= total_rows {
                left_content.push(format!("{lead}{FG_DIM}~{RESET}"));
                right_content.push(format!("{lead}{FG_DIM}~{RESET}"));
                gutter_col.push(fit_line_bg(
                    &gutter_cell(&format!("{FG_DIM}·{RESET}")),
                    gutter_w,
                    BG_CANVAS,
                ));
                continue;
            }
            let base = row_idx * stride;
            let row_diff = state.diff.row_has_diff(base, stride);
            let cursor_in_row = state.cursor >= base && state.cursor < base + stride;

            if base < state.diff.left.bytes.len() {
                left_content.push(format_compact_hex_line(
                    state, base, stride, off_digits, true, pad, asc_sep,
                ));
            } else if r == 0 && state.diff.left.bytes.is_empty() {
                left_content.push(format!("{lead}{FG_DIM}<empty>{RESET}"));
            } else {
                left_content.push(format!("{lead}{FG_DIM}<EOF>{RESET}"));
            }

            if base < state.diff.right.bytes.len() {
                right_content.push(format_compact_hex_line(
                    state, base, stride, off_digits, false, pad, asc_sep,
                ));
            } else if r == 0 && state.diff.right.bytes.is_empty() {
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
            gutter_col.push(fit_line_bg(&gutter_cell(&g_sym), gutter_w, BG_CANVAS));
        }
        while gutter_col.len() < main_h {
            gutter_col.push(fit_line_bg(" ", gutter_w, BG_CANVAS));
        }

        let inner_w = pane_w.saturating_sub(2);
        let left_size_str = format!("{}B", state.diff.left.bytes.len());
        let right_size_str = format!("{}B", state.diff.right.bytes.len());
        let left_name_max = inner_w
            .saturating_sub("LEFT · ".len() + left_size_str.len() + 7)
            .max(6);
        let right_name_max = inner_w
            .saturating_sub("RIGHT · ".len() + right_size_str.len() + 7)
            .max(6);

        let cur_row_label = if total_rows == 0 {
            "row 0/0".to_string()
        } else {
            format!("row {}/{}", state.cursor / stride + 1, total_rows)
        };

        let sb = Some((total_rows, body_rows, state.scroll_row));
        let left_box = render_box(
            &format!(
                "{FG_LEFT}{BOLD}LEFT · {}{RESET}",
                truncate_plain(&state.diff.left.name, left_name_max)
            ),
            &format!("{FG_MUTED}{left_size_str}{RESET}"),
            &format!(
                "{FG_MUTED}H={:.2} · #{:08X}{RESET}",
                state.diff.left.entropy, state.diff.left.hash
            ),
            &format!("{FG_MUTED}{stride}B/row{RESET}"),
            FG_BORDER_ROSE,
            BG_SURFACE,
            &left_content,
            pane_w,
            main_h,
            sb,
        );
        let right_box = render_box(
            &format!(
                "{FG_RIGHT}{BOLD}RIGHT · {}{RESET}",
                truncate_plain(&state.diff.right.name, right_name_max)
            ),
            &format!("{FG_MUTED}{right_size_str}{RESET}"),
            &format!(
                "{FG_MUTED}H={:.2} · #{:08X}{RESET}",
                state.diff.right.entropy, state.diff.right.hash
            ),
            &format!("{FG_MUTED}{cur_row_label}{RESET}"),
            FG_BORDER_EMERALD,
            BG_SURFACE,
            &right_content,
            pane_w,
            main_h,
            sb,
        );

        let paired = hstack(
            &[left_box, gutter_col, right_box],
            &[pane_w, gutter_w, pane_w],
            main_h,
            0,
            BG_CANVAS,
        );
        for row in paired {
            lines.push(pad_center_bg(&row, width, BG_CANVAS));
        }
    }

    // 3. Bottom Cursor Inspector Card
    if insp_h > 0 {
        let off = state.cursor;
        let max_len = state.diff.max_len();
        let (lb, rb) = if max_len == 0 {
            (None, None)
        } else {
            (
                state.diff.left.bytes.get(off).copied(),
                state.diff.right.bytes.get(off).copied(),
            )
        };
        let l_txt = lb.map_or("--".to_string(), |b| {
            if width >= 134 {
                format!("0x{b:02X} ({b:08b} '{}')", ascii_char(b))
            } else {
                format!("0x{b:02X} '{}'", ascii_char(b))
            }
        });
        let r_txt = rb.map_or("--".to_string(), |b| {
            if width >= 134 {
                format!("0x{b:02X} ({b:08b} '{}')", ascii_char(b))
            } else {
                format!("0x{b:02X} '{}'", ascii_char(b))
            }
        });
        let xor_txt = match (lb, rb) {
            (Some(a), Some(b)) => {
                let x = a ^ b;
                format!(
                    "XOR 0x{x:02X} ({} bit{})",
                    x.count_ones(),
                    if x.count_ones() == 1 { "" } else { "s" }
                )
            }
            (None, Some(_)) => "EOF+ADD".to_string(),
            (Some(_), None) => "EOF-DEL".to_string(),
            (None, None) => "-".to_string(),
        };
        let u16_info = match (
            read_u16_le(&state.diff.left.bytes, off),
            read_u16_le(&state.diff.right.bytes, off),
        ) {
            (Some(a), Some(b)) => format!("u16le:{a}→{b}"),
            _ => "u16le:-".to_string(),
        };
        let u32_info = match (
            read_u32_le(&state.diff.left.bytes, off),
            read_u32_le(&state.diff.right.bytes, off),
        ) {
            (Some(a), Some(b)) => format!("u32le:{a}→{b}"),
            _ => "u32le:-".to_string(),
        };
        let hunk_info = if state.diff.hunks.is_empty() {
            "Identical files".to_string()
        } else {
            state
                .active_hunk_index()
                .map(|i| format!("Hunk #{}/{}", i + 1, state.diff.hunks.len()))
                .unwrap_or_else(|| "Equal region".to_string())
        };

        let off_hex = format_offset(off, off_digits);
        let insp_line = if max_len == 0 {
            format!(" {FG_DIM}Both files are empty (0 bytes){RESET}")
        } else if width >= 104 {
            format!(
                " {FG_SKY}{BOLD}@0x{off_hex}{RESET} {FG_MUTED}({off}){RESET} {FG_BORDER}│{RESET} {FG_LEFT}L:{l_txt}{RESET} {FG_MOD}→{RESET} {FG_RIGHT}R:{r_txt}{RESET} {FG_BORDER}│{RESET} {FG_MOD}{xor_txt}{RESET} {FG_BORDER}│{RESET} {FG_MUTED}{u16_info} · {u32_info}{RESET}"
            )
        } else {
            format!(
                " {FG_SKY}{BOLD}@0x{off_hex}{RESET} {FG_BORDER}│{RESET} {FG_LEFT}L:{l_txt}{RESET} {FG_MOD}→{RESET} {FG_RIGHT}R:{r_txt}{RESET} {FG_BORDER}│{RESET} {FG_MOD}{xor_txt}{RESET} {FG_BORDER}│{RESET} {FG_MUTED}{u16_info}{RESET}"
            )
        };
        let insp_box = render_box(
            &format!("{FG_SKY}{BOLD}CURSOR INSPECTOR{RESET}"),
            &format!("{FG_VIOLET}{hunk_info}{RESET}"),
            "",
            "",
            FG_BORDER_ACCENT,
            BG_SURFACE,
            &[insp_line],
            width,
            insp_h,
            None,
        );
        lines.extend(insp_box);
    }

    lines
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diff::{DiffReport, FileData};

    fn strip_ansi(s: &str) -> String {
        let mut out = String::with_capacity(s.len());
        let mut chars = s.chars();
        while let Some(c) = chars.next() {
            if c == '\x1b' {
                if chars.next() == Some('[') {
                    for esc in chars.by_ref() {
                        if ('@'..='~').contains(&esc) {
                            break;
                        }
                    }
                }
            } else {
                out.push(c);
            }
        }
        out
    }

    #[test]
    fn visible_len_ignores_ansi_sequences() {
        let styled = format!("{FG_LEFT}{BOLD}hello{RESET} {FG_SKY}world{RESET}");
        assert_eq!(visible_len(&styled), 11);
    }

    #[test]
    fn fit_line_bg_restores_surface_after_reset_and_pads_exact_width() {
        let raw = format!("{FG_LEFT}abc{RESET}de");
        let fitted = fit_line_bg(&raw, 10, BG_SURFACE);
        assert_eq!(visible_len(&fitted), 10);
        assert!(fitted.starts_with(BG_SURFACE));
        assert!(fitted.contains(&format!("{RESET}{BG_SURFACE}{FG_PRIMARY}")));
        assert!(fitted.ends_with(RESET));
    }

    #[test]
    fn rendered_frames_match_exact_dimensions_across_sizes_and_edge_cases() {
        let normal = DiffReport::compute(
            FileData::from_bytes("firmware_v1.4.bin", vec![0x42; 320]),
            FileData::from_bytes("firmware_v1.5.bin", {
                let mut v = vec![0x42; 336];
                v[5] = 0x99;
                v
            }),
        );
        let identical = DiffReport::compute(
            FileData::from_bytes("same_a.bin", vec![1, 2, 3, 4]),
            FileData::from_bytes("same_b.bin", vec![1, 2, 3, 4]),
        );
        let empty = DiffReport::compute(
            FileData::from_bytes("empty_a.bin", Vec::new()),
            FileData::from_bytes("empty_b.bin", Vec::new()),
        );

        for report in [normal, identical, empty] {
            for &(w, h) in &[(80, 24), (120, 32), (148, 36), (170, 36)] {
                let mut state = AppState::new(report.clone());
                let frame = render_frame(&mut state, w, h);
                let lines: Vec<&str> = frame.split('\n').collect();
                assert_eq!(lines.len(), h, "height mismatch at {w}x{h}");
                for (idx, line) in lines.iter().enumerate() {
                    let plain = strip_ansi(line);
                    assert_eq!(
                        plain.chars().count(),
                        w,
                        "width mismatch on line {idx} at {w}x{h}: {plain:?}"
                    );
                }
            }
        }
    }
}
