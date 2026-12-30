mod canvas;
mod layout;
mod prompt;
mod render;
mod rows;

#[cfg(test)]
pub(crate) use self::canvas::test_ansi;

use crate::diff::{DiffReport, Endianness, SearchMatch, SearchScope, parse_hex_pattern};

use self::layout::{ChromeContext, HitTarget, Layout, PaneSide};
use self::prompt::{LinePrompt, PromptEdit};
use self::rows::{RowGeometry, RowProjection};

const MOUSE_SCROLL_ROWS: isize = 3;

/// Grouping for documented interactive shortcuts in the **Viewer** help modal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum KeybindingSection {
    Navigation,
    Actions,
}

/// Single-source-of-truth keybinding entry rendered by both CLI `--help` usage
/// and the interactive **Viewer** help modal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct KeybindingDoc {
    pub section: KeybindingSection,
    pub cli_keys: &'static str,
    pub cli_desc: &'static str,
    pub modal_keys: &'static str,
    pub modal_desc: &'static str,
}

/// Complete documented shortcut list shared between CLI usage and the **Viewer** help modal.
pub(crate) const KEYBINDINGS: &[KeybindingDoc] = &[
    KeybindingDoc {
        section: KeybindingSection::Navigation,
        cli_keys: "↑/↓, k/j",
        cli_desc: "Move cursor by row",
        modal_keys: "↑/↓  k/j",
        modal_desc: "Move row",
    },
    KeybindingDoc {
        section: KeybindingSection::Navigation,
        cli_keys: "←/→, h/l",
        cli_desc: "Move cursor by 1 byte",
        modal_keys: "←/→  h/l",
        modal_desc: "Move byte",
    },
    KeybindingDoc {
        section: KeybindingSection::Navigation,
        cli_keys: "Click",
        cli_desc: "Select a byte, scrub diff map, swap ⇄, or toggle [LE]/[BE]",
        modal_keys: "Click",
        modal_desc: "Byte/diff map/⇄/[LE]",
    },
    KeybindingDoc {
        section: KeybindingSection::Navigation,
        cli_keys: "Scroll wheel",
        cli_desc: "Scroll viewport up or down",
        modal_keys: "Scroll wheel",
        modal_desc: "Scroll viewport",
    },
    KeybindingDoc {
        section: KeybindingSection::Navigation,
        cli_keys: "PgUp/PgDn, Ctrl+U/D",
        cli_desc: "Scroll by page",
        modal_keys: "PgUp/PgDn",
        modal_desc: "Page (Ctrl+U/D)",
    },
    KeybindingDoc {
        section: KeybindingSection::Navigation,
        cli_keys: "g/Home, G/End",
        cli_desc: "Jump to start or end of file",
        modal_keys: "g/Home G/End",
        modal_desc: "Start / End of file",
    },
    KeybindingDoc {
        section: KeybindingSection::Navigation,
        cli_keys: "n/Tab, p/Shift+Tab",
        cli_desc: "Jump to next or previous diff hunk",
        modal_keys: "Tab/Shift+Tab",
        modal_desc: "Next/Prev hunk (n/p)",
    },
    KeybindingDoc {
        section: KeybindingSection::Actions,
        cli_keys: ":, Ctrl+G",
        cli_desc: "Go to offset (0x hex, =dec, %, or h# hunk)",
        modal_keys: ":  Ctrl+G",
        modal_desc: "Go to (0x, =dec, %, h#)",
    },
    KeybindingDoc {
        section: KeybindingSection::Actions,
        cli_keys: "a",
        cli_desc: "Toggle byte alignment (shift handling)",
        modal_keys: "a",
        modal_desc: "Toggle byte alignment",
    },
    KeybindingDoc {
        section: KeybindingSection::Actions,
        cli_keys: "s, Click ⇄",
        cli_desc: "Swap left and right files",
        modal_keys: "s",
        modal_desc: "Swap left/right panes (⇄)",
    },
    KeybindingDoc {
        section: KeybindingSection::Actions,
        cli_keys: "e, Click [LE]/[BE]",
        cli_desc: "Toggle little-endian / big-endian inspector decoding",
        modal_keys: "e",
        modal_desc: "Toggle endianness (LE/BE)",
    },
    KeybindingDoc {
        section: KeybindingSection::Actions,
        cli_keys: "d",
        cli_desc: "Toggle diff-only folded view",
        modal_keys: "d",
        modal_desc: "Toggle diff-only view",
    },
    KeybindingDoc {
        section: KeybindingSection::Actions,
        cli_keys: "/, Ctrl+F",
        cli_desc: "Find string or hex (Tab: scope, Ctrl+X: STR/HEX, ↑/↓: match)",
        modal_keys: "/  Ctrl+F",
        modal_desc: "Find STR/HEX (Tab/^X/↑↓)",
    },
    KeybindingDoc {
        section: KeybindingSection::Actions,
        cli_keys: "] / [",
        cli_desc: "Jump to next or previous search match",
        modal_keys: "] / [",
        modal_desc: "Next / Prev search match",
    },
    KeybindingDoc {
        section: KeybindingSection::Actions,
        cli_keys: "?",
        cli_desc: "Toggle help & color legend overlay",
        modal_keys: "?",
        modal_desc: "Toggle help & legend",
    },
    KeybindingDoc {
        section: KeybindingSection::Actions,
        cli_keys: "q, Esc, Ctrl+C",
        cli_desc: "Close overlay / Clear search / Quit",
        modal_keys: "q/Esc/Ctrl+C",
        modal_desc: "Close/Clear search/Quit",
    },
];

/// Platform-normalized keystroke delivered across the **Viewer** input seam.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Char(char),
    Ctrl(char),
    Enter,
    Backspace,
    Delete,
    Escape,
    Tab,
    BackTab,
    Left,
    Right,
    Up,
    Down,
    PageUp,
    PageDown,
    Home,
    End,
}

/// Platform-normalized mouse action delivered across the **Viewer** input seam.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MouseEvent {
    /// Primary (left) button press at 0-based viewport cell `(col, row)`.
    LeftDown { col: usize, row: usize },
    /// Vertical scroll wheel up at 0-based viewport cell `(col, row)`.
    ScrollUp { col: usize, row: usize },
    /// Vertical scroll wheel down at 0-based viewport cell `(col, row)`.
    ScrollDown { col: usize, row: usize },
}

/// Outcome of delivering a normalized input event to a [`Viewer`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputOutcome {
    /// Input had no effect on viewer state.
    Unchanged,
    /// Viewer state changed and requires a redraw.
    Redraw,
    /// User requested exiting the interactive session.
    Exit,
}

impl InputOutcome {
    const fn from_changed(changed: bool) -> Self {
        if changed {
            Self::Redraw
        } else {
            Self::Unchanged
        }
    }
}

/// Internal diff-viewing navigation commands handled by a [`Viewer`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Navigation {
    MoveBytes(isize),
    MoveRows(isize),
    ScrollRows(isize),
    PageUp,
    PageDown,
    JumpStart,
    JumpEnd,
    NextHunk,
    PrevHunk,
    NextMatch,
    PrevMatch,
}

/// Interpretation of the interactive search query (`STR` UTF-8 text or `HEX` byte pattern).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum SearchMode {
    #[default]
    String,
    Hex,
}

impl SearchMode {
    /// Toggle between UTF-8 string search and wildcard hex byte search.
    const fn toggle(self) -> Self {
        match self {
            Self::String => Self::Hex,
            Self::Hex => Self::String,
        }
    }

    /// Short display label for the search bar mode pill (`"STR"` / `"HEX"`).
    pub(super) const fn label(self) -> &'static str {
        match self {
            Self::String => "STR",
            Self::Hex => "HEX",
        }
    }
}

/// Parsed target from an interactive go-to-offset expression.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GotoTarget {
    /// Clamped 0-based byte offset (left file in aligned mode, or shared offset in offset mode).
    Offset(usize),
    /// Explicit 0-based left-file byte offset (`l0x1A0`, `l=416`).
    LeftOffset(usize),
    /// Explicit 0-based right-file byte offset (`r0x1A0`, `r=416`).
    RightOffset(usize),
    /// Direct position in the active view coordinate space (used by `%`).
    AlignedPos(usize),
    /// 1-based hunk number (`1..=hunk_count`).
    Hunk(usize),
}

fn parse_unsigned_offset(s: &str, max_len: usize) -> Result<usize, &'static str> {
    let max_idx = max_len.saturating_sub(1);
    if let Some(dec_str) = s.strip_prefix('=').or_else(|| s.strip_prefix('#')) {
        if dec_str.is_empty() || !dec_str.bytes().all(|b| b.is_ascii_digit()) {
            return Err("Invalid decimal");
        }
        let off: usize = dec_str.parse().map_err(|_| "Offset too large")?;
        return Ok(off.min(max_idx));
    }

    let hex_str = s
        .strip_prefix("0x")
        .or_else(|| s.strip_prefix("0X"))
        .unwrap_or(s);
    if hex_str.is_empty() || !hex_str.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("Invalid offset");
    }
    let off = usize::from_str_radix(hex_str, 16).map_err(|_| "Offset too large")?;
    Ok(off.min(max_idx))
}

/// Parse a flexible go-to-offset expression:
/// - Hex by default or with `0x`/`0X` prefix (`1A0`, `0x1A0`, `ff`)
/// - Decimal with `=` or `#` prefix (`=256`, `#256`)
/// - Side-qualified left/right offset with `l`/`r` prefix (`l0x1A0`, `r=256`)
/// - Percentage of `aligned_len` with trailing `%` (`0%`..=`100%`, e.g. `50%`, `12.5%`)
/// - 1-based hunk number with `h`/`H` prefix (`h3`, `H3`)
///
/// Offset targets are clamped to the target range's maximum valid index.
fn parse_goto_target(
    input: &str,
    aligned_len: usize,
    left_len: usize,
    right_len: usize,
    hunk_count: usize,
) -> Result<GotoTarget, &'static str> {
    let s = input.trim();
    if s.is_empty() {
        return Err("Empty input");
    }

    let max_idx = aligned_len.saturating_sub(1);

    if let Some(pct_str) = s.strip_suffix('%') {
        if pct_str.is_empty() {
            return Err("Invalid percent");
        }
        let mut dots = 0usize;
        let mut digits = 0usize;
        for b in pct_str.bytes() {
            if b.is_ascii_digit() {
                digits += 1;
            } else if b == b'.' {
                dots += 1;
            } else {
                return Err("Invalid percent");
            }
        }
        if digits == 0 || dots > 1 {
            return Err("Invalid percent");
        }
        let pct: f64 = pct_str.parse().map_err(|_| "Invalid percent")?;
        if !pct.is_finite() || !(0.0..=100.0).contains(&pct) {
            return Err("Percent must be 0-100%");
        }
        let off = if aligned_len <= 1 {
            0
        } else {
            ((pct / 100.0) * max_idx as f64).round() as usize
        };
        return Ok(GotoTarget::AlignedPos(off.min(max_idx)));
    }

    if let Some(hunk_str) = s.strip_prefix('h').or_else(|| s.strip_prefix('H')) {
        if hunk_str.is_empty() || !hunk_str.bytes().all(|b| b.is_ascii_digit()) {
            return Err("Invalid hunk");
        }
        if hunk_count == 0 {
            return Err("No hunks");
        }
        let num: usize = hunk_str.parse().map_err(|_| "Hunk out of range")?;
        if num == 0 || num > hunk_count {
            return Err("Hunk out of range");
        }
        return Ok(GotoTarget::Hunk(num));
    }

    if let Some(rest) = s.strip_prefix('l').or_else(|| s.strip_prefix('L')) {
        let rest = rest.strip_prefix(':').unwrap_or(rest);
        if left_len == 0 {
            return Err("Left file empty");
        }
        return Ok(GotoTarget::LeftOffset(parse_unsigned_offset(
            rest, left_len,
        )?));
    }

    if let Some(rest) = s.strip_prefix('r').or_else(|| s.strip_prefix('R')) {
        let rest = rest.strip_prefix(':').unwrap_or(rest);
        if right_len == 0 {
            return Err("Right file empty");
        }
        return Ok(GotoTarget::RightOffset(parse_unsigned_offset(
            rest, right_len,
        )?));
    }

    Ok(GotoTarget::Offset(parse_unsigned_offset(s, aligned_len)?))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct ViewOrigin {
    cursor: usize,
    scroll_row: usize,
    diff_only: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct GotoPreview {
    pub offset: usize,
    pub hunk: Option<usize>,
}

#[derive(Debug, Clone)]
pub(super) struct GotoPrompt {
    pub(self) input: LinePrompt,
    pub preview: Option<GotoPreview>,
    pub error: Option<&'static str>,
    origin: ViewOrigin,
}

impl GotoPrompt {
    fn new(origin: ViewOrigin) -> Self {
        Self {
            input: LinePrompt::default(),
            preview: None,
            error: None,
            origin,
        }
    }
}

/// Mutually exclusive transient overlay state inside [`Viewer`].
#[derive(Debug, Clone, Default)]
pub(super) enum Overlay {
    #[default]
    None,
    Help,
    Goto(GotoPrompt),
    SearchEdit {
        origin: ViewOrigin,
    },
}

/// Search match highlight level for a rendered byte cell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum MatchHighlight {
    None,
    Other,
    Active,
}

#[derive(Debug, Clone, Default)]
pub(super) struct SearchState {
    pub active: bool,
    pub(self) input: LinePrompt,
    pub scope: SearchScope,
    pub mode: SearchMode,
    pub match_len: usize,
    pub invalid_hex: bool,
    pub matches: Vec<SearchMatch>,
    /// Sorted `(left_file_offset, match_idx)` pairs for O(log M) left-pane highlighting.
    left_index: Vec<(usize, usize)>,
    /// Sorted `(right_file_offset, match_idx)` pairs for O(log M) right-pane highlighting.
    right_index: Vec<(usize, usize)>,
}

impl SearchState {
    pub(super) fn query(&self) -> &str {
        self.input.as_str()
    }

    fn set_matches(&mut self, matches: Vec<SearchMatch>) {
        self.left_index.clear();
        self.right_index.clear();
        for (idx, m) in matches.iter().enumerate() {
            if let Some(lo) = m.left_offset {
                self.left_index.push((lo, idx));
            }
            if let Some(ro) = m.right_offset {
                self.right_index.push((ro, idx));
            }
        }
        self.matches = matches;
    }

    fn clear_matches(&mut self) {
        self.matches.clear();
        self.left_index.clear();
        self.right_index.clear();
    }

    fn swap_sides(&mut self) {
        self.scope = self.scope.swap();
        for m in &mut self.matches {
            *m = m.swap_sides();
        }
        std::mem::swap(&mut self.left_index, &mut self.right_index);
    }

    fn find_in_side_index(&self, file_off: usize, is_left: bool) -> Option<usize> {
        let index = if is_left {
            &self.left_index
        } else {
            &self.right_index
        };
        let pos = index.partition_point(|&(off, _)| off <= file_off);
        let prev = pos.checked_sub(1)?;
        let (start, match_idx) = index[prev];
        (start.saturating_add(self.match_len) > file_off).then_some(match_idx)
    }

    pub(super) fn active_match_index(&self, cursor: usize, diff: &DiffReport) -> Option<usize> {
        if !self.active || self.match_len == 0 || self.matches.is_empty() {
            return None;
        }
        if let Ok(idx) = self.matches.binary_search_by_key(&cursor, |m| m.offset) {
            return Some(idx);
        }
        let insp = diff.inspect(cursor);
        if let Some(lo) = insp.left_offset
            && let Some(idx) = self.find_in_side_index(lo, true)
        {
            return Some(idx);
        }
        if let Some(ro) = insp.right_offset
            && let Some(idx) = self.find_in_side_index(ro, false)
        {
            return Some(idx);
        }
        None
    }

    pub(super) fn match_highlight_at(
        &self,
        file_offset: Option<usize>,
        is_left: bool,
        active_idx: Option<usize>,
    ) -> MatchHighlight {
        if !self.active || self.match_len == 0 || self.matches.is_empty() {
            return MatchHighlight::None;
        }
        let Some(off) = file_offset else {
            return MatchHighlight::None;
        };
        match self.find_in_side_index(off, is_left) {
            Some(idx) if active_idx == Some(idx) => MatchHighlight::Active,
            Some(_) => MatchHighlight::Other,
            None => MatchHighlight::None,
        }
    }

    fn next_match_offset(&self, cursor: usize) -> Option<usize> {
        if self.matches.is_empty() {
            return None;
        }
        let idx = self.matches.partition_point(|m| m.offset <= cursor);
        let target = if idx < self.matches.len() { idx } else { 0 };
        Some(self.matches[target].offset)
    }

    fn prev_match_offset(&self, cursor: usize) -> Option<usize> {
        if self.matches.is_empty() {
            return None;
        }
        let idx = self.matches.partition_point(|m| m.offset < cursor);
        let target = if idx > 0 {
            idx - 1
        } else {
            self.matches.len() - 1
        };
        Some(self.matches[target].offset)
    }

    fn first_match_from(&self, origin: usize) -> Option<usize> {
        if self.matches.is_empty() {
            return None;
        }
        let idx = self.matches.partition_point(|m| m.offset < origin);
        let target = if idx < self.matches.len() { idx } else { 0 };
        Some(self.matches[target].offset)
    }
}

/// Diff presentation state for a pair of binary files, owning cursor position,
/// clamped scroll offset, modal overlays, search state, diff-only folding,
/// endianness, and viewport dimensions.
#[derive(Debug, Clone)]
pub struct Viewer {
    diff: DiffReport,
    layout: Layout,
    cursor: usize,
    scroll_row: usize,
    overlay: Overlay,
    search: SearchState,
    endianness: Endianness,
    rows: RowProjection,
}

impl Viewer {
    /// Initialize a [`Viewer`] sized to `(width, height)`, positioning the cursor on
    /// the first hunk (or `0` when identical/empty) and clamping scroll immediately.
    pub fn new(diff: DiffReport, width: usize, height: usize) -> Self {
        let cursor = diff.first_hunk_start().unwrap_or(0);
        let layout = Layout::compute(&diff, width, height);
        let mut viewer = Self {
            diff,
            layout,
            cursor,
            scroll_row: 0,
            overlay: Overlay::None,
            search: SearchState::default(),
            endianness: Endianness::default(),
            rows: RowProjection::default(),
        };
        viewer.clamp_scroll();
        viewer
    }

    /// Current byte offset under the cursor.
    pub fn cursor(&self) -> usize {
        self.cursor
    }

    /// Current viewport dimensions `(width, height)`.
    pub fn size(&self) -> (usize, usize) {
        (self.layout.width, self.layout.height)
    }

    /// Deliver a normalized keyboard event to the viewer, applying modal precedence
    /// (Help -> Go-to-Offset -> Search edit -> Normal mode) and returning whether
    /// the frame is unchanged, needs a redraw, or the session should exit.
    pub fn handle_key(&mut self, key: Key) -> InputOutcome {
        match self.overlay {
            Overlay::Help => self.handle_help_key(key),
            Overlay::Goto(_) => self.handle_goto_key(key),
            Overlay::SearchEdit { .. } => self.handle_search_key(key),
            Overlay::None => self.handle_normal_key(key),
        }
    }

    /// Deliver a normalized mouse event to the viewer, handling help dismissal,
    /// scroll-wheel suppression while Help is open, and viewport hit-testing.
    pub fn handle_mouse(&mut self, mouse: MouseEvent) -> InputOutcome {
        match mouse {
            MouseEvent::LeftDown { col, row } => InputOutcome::from_changed(self.click(col, row)),
            MouseEvent::ScrollUp { .. } => {
                if matches!(self.overlay, Overlay::Help) {
                    InputOutcome::Unchanged
                } else {
                    InputOutcome::from_changed(
                        self.navigate(Navigation::ScrollRows(-MOUSE_SCROLL_ROWS)),
                    )
                }
            }
            MouseEvent::ScrollDown { .. } => {
                if matches!(self.overlay, Overlay::Help) {
                    InputOutcome::Unchanged
                } else {
                    InputOutcome::from_changed(
                        self.navigate(Navigation::ScrollRows(MOUSE_SCROLL_ROWS)),
                    )
                }
            }
        }
    }

    /// Update viewport dimensions and re-clamp scroll.
    ///
    /// Ignores zero-width or zero-height transient sizes and returns `true` only when
    /// dimensions actually changed.
    pub fn resize(&mut self, width: usize, height: usize) -> bool {
        if width == 0 || height == 0 || (width, height) == self.size() {
            return false;
        }
        self.layout = Layout::compute(&self.diff, width, height);
        let geom = self.row_geometry();
        self.rows.sync_layout(&self.diff, geom);
        self.cursor = self.rows.snap_cursor(self.cursor, geom);
        self.clamp_scroll();
        true
    }

    /// Clear `out` and render a complete static ANSI frame for the current state and
    /// viewport into it, reusing `out`'s buffer capacity.
    ///
    /// Side-effect-free: never mutates scroll or carries interactive diff state.
    pub fn render_frame_into(&self, out: &mut String) {
        render::render_frame_into(self, out);
    }

    /// Render a complete static ANSI frame for the current state and viewport.
    ///
    /// Side-effect-free: never mutates scroll or carries interactive diff state.
    pub fn render_frame(&self) -> String {
        let mut out = String::new();
        self.render_frame_into(&mut out);
        out
    }

    pub(super) fn endianness(&self) -> Endianness {
        self.endianness
    }

    pub(super) fn is_diff_only(&self) -> bool {
        self.rows.is_diff_only()
    }

    fn rows(&self) -> &RowProjection {
        &self.rows
    }

    pub(super) fn overlay(&self) -> &Overlay {
        &self.overlay
    }

    fn row_geometry(&self) -> RowGeometry {
        RowGeometry::new(
            self.layout.stride,
            self.diff.aligned_len(),
            self.layout.total_rows,
            self.layout.body_rows,
        )
    }

    fn current_origin(&self) -> ViewOrigin {
        ViewOrigin {
            cursor: self.cursor,
            scroll_row: self.scroll_row,
            diff_only: self.rows.is_diff_only(),
        }
    }

    fn restore_origin(&mut self, origin: ViewOrigin) {
        let geom = self.row_geometry();
        self.rows.set_diff_only(origin.diff_only, &self.diff, geom);
        self.cursor = origin.cursor.min(self.diff.aligned_len().saturating_sub(1));
        self.cursor = self.rows.snap_cursor(self.cursor, geom);
        self.scroll_row = origin.scroll_row;
        self.clamp_scroll();
    }

    fn reset_search_results(&mut self) {
        self.search.active = false;
        self.search.input.clear();
        self.search.match_len = 0;
        self.search.invalid_hex = false;
        self.search.clear_matches();
    }

    /// Cleanly dismiss any open transient overlay, restoring saved cursor, scroll,
    /// and diff-only origin when cancelling an uncommitted prompt.
    fn dismiss_overlay(&mut self) {
        match std::mem::take(&mut self.overlay) {
            Overlay::None | Overlay::Help => {}
            Overlay::Goto(prompt) => {
                self.restore_origin(prompt.origin);
            }
            Overlay::SearchEdit { origin } => {
                self.reset_search_results();
                self.restore_origin(origin);
            }
        }
    }

    fn toggle_endianness(&mut self) -> bool {
        self.endianness = self.endianness.toggle();
        true
    }

    fn open_help(&mut self) -> bool {
        if matches!(self.overlay, Overlay::Help) {
            return false;
        }
        self.dismiss_overlay();
        self.overlay = Overlay::Help;
        true
    }

    fn toggle_diff_only(&mut self) -> bool {
        let enabled = !self.rows.is_diff_only();
        let geom = self.row_geometry();
        self.rows.set_diff_only(enabled, &self.diff, geom);
        if enabled {
            self.cursor = self.rows.snap_cursor(self.cursor, geom);
            self.scroll_row = 0;
        }
        self.clamp_scroll();
        true
    }

    fn open_goto(&mut self) -> bool {
        if matches!(self.overlay, Overlay::Goto(_)) {
            return false;
        }
        self.dismiss_overlay();
        self.overlay = Overlay::Goto(GotoPrompt::new(self.current_origin()));
        true
    }

    fn open_search(&mut self) -> bool {
        if matches!(self.overlay, Overlay::SearchEdit { .. }) {
            return false;
        }
        self.dismiss_overlay();
        let origin = self.current_origin();
        self.reset_search_results();
        self.search.active = true;
        self.overlay = Overlay::SearchEdit { origin };
        true
    }

    fn clear_search(&mut self) -> bool {
        if !self.search.active {
            return false;
        }
        self.reset_search_results();
        true
    }

    fn swap_sides(&mut self) -> bool {
        self.diff.swap_sides();
        self.refresh_layout();
        if self.search.active {
            self.search.swap_sides();
        }
        true
    }

    fn toggle_align(&mut self) -> bool {
        let insp = self.diff.inspect(self.cursor);
        let next_mode = self.diff.mode().toggle();
        self.diff.set_mode(next_mode);

        let aligned_len = self.diff.aligned_len();
        let mapped = insp
            .left_offset
            .and_then(|o| self.diff.aligned_pos_for_left(o))
            .or_else(|| {
                insp.right_offset
                    .and_then(|o| self.diff.aligned_pos_for_right(o))
            })
            .unwrap_or_else(|| self.diff.first_hunk_start().unwrap_or(0));
        self.cursor = mapped.min(aligned_len.saturating_sub(1));

        self.rows.invalidate();
        self.refresh_layout();
        let geom = self.row_geometry();
        self.rows.sync_layout(&self.diff, geom);

        if self.search.active {
            self.recompute_search_matches();
        }

        self.cursor = self.rows.snap_cursor(self.cursor, geom);
        self.clamp_scroll();
        true
    }

    fn handle_help_key(&mut self, key: Key) -> InputOutcome {
        match key {
            Key::Ctrl('c' | 'C') => InputOutcome::Exit,
            Key::Escape | Key::Enter | Key::Char('?' | 'q' | 'Q' | ' ') => {
                self.overlay = Overlay::None;
                InputOutcome::Redraw
            }
            _ => InputOutcome::Unchanged,
        }
    }

    fn handle_goto_key(&mut self, key: Key) -> InputOutcome {
        match key {
            Key::Ctrl('c' | 'C') => return InputOutcome::Exit,
            Key::Escape => {
                self.dismiss_overlay();
                return InputOutcome::Redraw;
            }
            Key::Enter => {
                if let Overlay::Goto(prompt) = std::mem::take(&mut self.overlay) {
                    if prompt.preview.is_none() {
                        self.restore_origin(prompt.origin);
                    }
                    return InputOutcome::Redraw;
                }
                return InputOutcome::Unchanged;
            }
            _ => {}
        }

        let Overlay::Goto(prompt) = &mut self.overlay else {
            return InputOutcome::Unchanged;
        };

        match prompt.input.handle_key(key) {
            PromptEdit::Ignored => InputOutcome::Unchanged,
            PromptEdit::CursorMoved => InputOutcome::Redraw,
            PromptEdit::TextChanged => {
                self.refresh_goto_preview();
                InputOutcome::Redraw
            }
        }
    }

    fn handle_search_key(&mut self, key: Key) -> InputOutcome {
        match key {
            Key::Ctrl('c' | 'C') => return InputOutcome::Exit,
            Key::Escape => {
                self.dismiss_overlay();
                return InputOutcome::Redraw;
            }
            Key::Enter => {
                self.overlay = Overlay::None;
                if self.search.input.is_empty() {
                    self.reset_search_results();
                }
                return InputOutcome::Redraw;
            }
            Key::Down | Key::Ctrl('n' | 'N') => {
                return InputOutcome::from_changed(self.navigate(Navigation::NextMatch));
            }
            Key::Up | Key::Ctrl('p' | 'P') => {
                return InputOutcome::from_changed(self.navigate(Navigation::PrevMatch));
            }
            _ => {}
        }

        let Overlay::SearchEdit { origin } = self.overlay else {
            return InputOutcome::Unchanged;
        };

        match self.search.input.handle_key(key) {
            PromptEdit::TextChanged => {
                self.refresh_search_matches(Some(origin));
                InputOutcome::Redraw
            }
            PromptEdit::CursorMoved => InputOutcome::Redraw,
            PromptEdit::Ignored => match key {
                Key::Tab => {
                    self.search.scope = self.search.scope.next();
                    self.refresh_search_matches(Some(origin));
                    InputOutcome::Redraw
                }
                Key::BackTab => {
                    self.search.scope = self.search.scope.prev();
                    self.refresh_search_matches(Some(origin));
                    InputOutcome::Redraw
                }
                Key::Ctrl('x' | 'X') => {
                    self.search.mode = self.search.mode.toggle();
                    self.refresh_search_matches(Some(origin));
                    InputOutcome::Redraw
                }
                _ => InputOutcome::Unchanged,
            },
        }
    }

    fn handle_normal_key(&mut self, key: Key) -> InputOutcome {
        match key {
            Key::Char('q' | 'Q') | Key::Ctrl('c' | 'C') => InputOutcome::Exit,
            Key::Escape => {
                if self.clear_search() {
                    InputOutcome::Redraw
                } else {
                    InputOutcome::Exit
                }
            }
            Key::Char('/') | Key::Ctrl('f' | 'F') => InputOutcome::from_changed(self.open_search()),
            Key::Char(':') | Key::Ctrl('g' | 'G') => InputOutcome::from_changed(self.open_goto()),
            Key::Char('a' | 'A') => InputOutcome::from_changed(self.toggle_align()),
            Key::Char('s' | 'S') => InputOutcome::from_changed(self.swap_sides()),
            Key::Char('e' | 'E') => InputOutcome::from_changed(self.toggle_endianness()),
            Key::Char('d' | 'D') => InputOutcome::from_changed(self.toggle_diff_only()),
            Key::Char('?') => InputOutcome::from_changed(self.open_help()),
            Key::Left | Key::Char('h' | 'H') => {
                InputOutcome::from_changed(self.navigate(Navigation::MoveBytes(-1)))
            }
            Key::Right | Key::Char('l' | 'L') => {
                InputOutcome::from_changed(self.navigate(Navigation::MoveBytes(1)))
            }
            Key::Up | Key::Char('k' | 'K') => {
                InputOutcome::from_changed(self.navigate(Navigation::MoveRows(-1)))
            }
            Key::Down | Key::Char('j' | 'J') => {
                InputOutcome::from_changed(self.navigate(Navigation::MoveRows(1)))
            }
            Key::PageUp | Key::Ctrl('u' | 'U') => {
                InputOutcome::from_changed(self.navigate(Navigation::PageUp))
            }
            Key::PageDown | Key::Ctrl('d' | 'D') => {
                InputOutcome::from_changed(self.navigate(Navigation::PageDown))
            }
            Key::Home | Key::Char('g') => {
                InputOutcome::from_changed(self.navigate(Navigation::JumpStart))
            }
            Key::End | Key::Char('G') => {
                InputOutcome::from_changed(self.navigate(Navigation::JumpEnd))
            }
            Key::Tab | Key::Char('n' | 'N') => {
                InputOutcome::from_changed(self.navigate(Navigation::NextHunk))
            }
            Key::BackTab | Key::Char('p' | 'P') => {
                InputOutcome::from_changed(self.navigate(Navigation::PrevHunk))
            }
            Key::Char(']') => InputOutcome::from_changed(self.navigate(Navigation::NextMatch)),
            Key::Char('[') => InputOutcome::from_changed(self.navigate(Navigation::PrevMatch)),
            _ => InputOutcome::Unchanged,
        }
    }

    fn navigate(&mut self, command: Navigation) -> bool {
        let prev = (self.cursor, self.scroll_row, self.rows.is_diff_only());
        let geom = self.row_geometry();

        match command {
            Navigation::MoveBytes(delta) => {
                self.cursor = self.rows.step_bytes(self.cursor, delta, geom);
            }
            Navigation::MoveRows(rows) => {
                self.cursor = self.rows.step_rows(self.cursor, rows, geom);
            }
            Navigation::ScrollRows(rows) => {
                let (new_scroll, new_cursor) =
                    self.rows
                        .scroll_viewport(self.scroll_row, self.cursor, rows, geom);
                self.scroll_row = new_scroll;
                self.cursor = new_cursor;
            }
            Navigation::PageUp => {
                let step = -(geom.body_rows.max(1) as isize);
                self.cursor = self.rows.step_rows(self.cursor, step, geom);
            }
            Navigation::PageDown => {
                let step = geom.body_rows.max(1) as isize;
                self.cursor = self.rows.step_rows(self.cursor, step, geom);
            }
            Navigation::JumpStart => {
                if let Some(off) = self.rows.first_offset(geom) {
                    self.cursor = off;
                }
            }
            Navigation::JumpEnd => {
                if let Some(off) = self.rows.last_offset(geom) {
                    self.cursor = off;
                }
            }
            Navigation::NextHunk => {
                if let Some(off) = self.diff.next_hunk_start(self.cursor) {
                    self.cursor = off;
                }
            }
            Navigation::PrevHunk => {
                if let Some(off) = self.diff.prev_hunk_start(self.cursor) {
                    self.cursor = off;
                }
            }
            Navigation::NextMatch => {
                if let Some(off) = self.search.next_match_offset(self.cursor) {
                    self.jump_cursor_to(off);
                }
            }
            Navigation::PrevMatch => {
                if let Some(off) = self.search.prev_match_offset(self.cursor) {
                    self.jump_cursor_to(off);
                }
            }
        }

        self.clamp_scroll();
        (self.cursor, self.scroll_row, self.rows.is_diff_only()) != prev
    }

    fn click(&mut self, col: usize, row: usize) -> bool {
        if matches!(self.overlay, Overlay::Help) {
            self.overlay = Overlay::None;
            return true;
        }

        let origin = match self.overlay {
            Overlay::SearchEdit { origin } => Some(origin),
            _ => None,
        };
        let ctx = ChromeContext {
            max_len: self.diff.aligned_len(),
            search_bar: (!matches!(self.overlay, Overlay::Goto(_)) && self.search.active)
                .then_some((self.search.scope, self.search.mode)),
        };

        match self.layout.hit_test(col, row, ctx) {
            Some(HitTarget::SearchScopePill) => {
                self.search.scope = self.search.scope.next();
                self.refresh_search_matches(origin);
                true
            }
            Some(HitTarget::SearchModePill) => {
                self.search.mode = self.search.mode.toggle();
                self.refresh_search_matches(origin);
                true
            }
            Some(HitTarget::SummaryMinimap { offset }) => {
                let prev = (self.cursor, self.rows.is_diff_only());
                self.jump_cursor_to(offset);
                (self.cursor, self.rows.is_diff_only()) != prev
            }
            Some(HitTarget::InspectorEndianBadge) => self.toggle_endianness(),
            Some(HitTarget::SwapSides) => self.swap_sides(),
            Some(HitTarget::PaneByte {
                side,
                vis_row,
                byte_col,
            }) => {
                let Some(offset) = self.resolve_pane_byte(side, vis_row, byte_col) else {
                    return false;
                };
                if offset == self.cursor {
                    return false;
                }
                self.cursor = offset;
                self.clamp_scroll();
                true
            }
            None => false,
        }
    }

    /// Resolve a pane byte cell `(side, vis_row, byte_col)` to its active coordinate-space
    /// position, accounting for diff-only folding, alignment gaps, and per-side EOF boundaries.
    fn resolve_pane_byte(&self, side: PaneSide, vis_row: usize, byte_col: usize) -> Option<usize> {
        let aligned_len = self.diff.aligned_len();
        if self.layout.body_rows == 0 || aligned_len == 0 {
            return None;
        }

        let file_row = self
            .rows
            .file_row_at_display(self.scroll_row + vis_row, self.layout.total_rows)?;
        let pos = file_row
            .checked_mul(self.layout.stride)?
            .checked_add(byte_col)?;
        if pos >= aligned_len {
            return None;
        }

        let insp = self.diff.inspect(pos);
        let has_byte = match side {
            PaneSide::Left => insp.left_offset.is_some(),
            PaneSide::Right => insp.right_offset.is_some(),
        };
        (has_byte || insp.is_alignment_gap).then_some(pos)
    }

    /// Resolve a 0-based viewport cell `(col, row)` to its byte offset if it lies on
    /// a rendered hex or ASCII byte in either pane.
    #[cfg(test)]
    fn byte_offset_at(&self, col: usize, row: usize) -> Option<usize> {
        let (side, vis_row, byte_col) = self.layout.pane_byte_at(col, row)?;
        self.resolve_pane_byte(side, vis_row, byte_col)
    }

    fn diff(&self) -> &DiffReport {
        &self.diff
    }

    fn scroll_row(&self) -> usize {
        self.scroll_row
    }

    pub(super) fn search(&self) -> &SearchState {
        &self.search
    }

    fn jump_cursor_to(&mut self, offset: usize) {
        self.cursor = offset.min(self.diff.aligned_len().saturating_sub(1));
        let geom = self.row_geometry();
        self.rows.exit_diff_only_if_hidden(self.cursor, geom);
        self.clamp_scroll();
    }

    fn refresh_goto_preview(&mut self) {
        let aligned_len = self.diff.aligned_len();
        let left_len = self.diff.left.bytes.len();
        let right_len = self.diff.right.bytes.len();
        let hunk_count = self.diff.hunk_count();
        let is_aligned = self.diff.mode().is_aligned();
        let Overlay::Goto(prompt) = &mut self.overlay else {
            return;
        };
        let origin = prompt.origin;

        if prompt.input.as_str().trim().is_empty() {
            prompt.preview = None;
            prompt.error = None;
            self.restore_origin(origin);
            return;
        }

        match parse_goto_target(
            prompt.input.as_str(),
            aligned_len,
            left_len,
            right_len,
            hunk_count,
        ) {
            Ok(GotoTarget::Offset(off)) => {
                let target_pos = if is_aligned {
                    self.diff
                        .aligned_pos_for_left(off)
                        .or_else(|| self.diff.aligned_pos_for_right(off))
                        .unwrap_or_else(|| aligned_len.saturating_sub(1))
                } else {
                    off
                };
                prompt.preview = Some(GotoPreview {
                    offset: off,
                    hunk: None,
                });
                prompt.error = None;
                self.jump_cursor_to(target_pos);
            }
            Ok(GotoTarget::LeftOffset(off)) => {
                let target_pos = self
                    .diff
                    .aligned_pos_for_left(off)
                    .unwrap_or_else(|| aligned_len.saturating_sub(1));
                prompt.preview = Some(GotoPreview {
                    offset: off,
                    hunk: None,
                });
                prompt.error = None;
                self.jump_cursor_to(target_pos);
            }
            Ok(GotoTarget::RightOffset(off)) => {
                let target_pos = self
                    .diff
                    .aligned_pos_for_right(off)
                    .unwrap_or_else(|| aligned_len.saturating_sub(1));
                prompt.preview = Some(GotoPreview {
                    offset: off,
                    hunk: None,
                });
                prompt.error = None;
                self.jump_cursor_to(target_pos);
            }
            Ok(GotoTarget::AlignedPos(pos)) => {
                prompt.preview = Some(GotoPreview {
                    offset: pos,
                    hunk: None,
                });
                prompt.error = None;
                self.jump_cursor_to(pos);
            }
            Ok(GotoTarget::Hunk(num)) => {
                if let Some(off) = self.diff.hunk_start(num) {
                    prompt.preview = Some(GotoPreview {
                        offset: off,
                        hunk: Some(num),
                    });
                    prompt.error = None;
                    self.jump_cursor_to(off);
                } else {
                    prompt.preview = None;
                    prompt.error = Some("Hunk out of range");
                    self.restore_origin(origin);
                }
            }
            Err(msg) => {
                prompt.preview = None;
                prompt.error = Some(msg);
                self.restore_origin(origin);
            }
        }
    }

    fn recompute_search_matches(&mut self) {
        if self.search.input.is_empty() {
            self.search.clear_matches();
            self.search.match_len = 0;
            self.search.invalid_hex = false;
            return;
        }

        let query = self.search.input.as_str();
        match self.search.mode {
            SearchMode::String => {
                self.search.invalid_hex = false;
                self.search.match_len = query.len();
                let matches = self.diff.find_string(query, self.search.scope);
                self.search.set_matches(matches);
            }
            SearchMode::Hex => match parse_hex_pattern(query) {
                Ok(pattern) => {
                    self.search.invalid_hex = false;
                    self.search.match_len = pattern.len();
                    let matches = self.diff.find_hex_pattern(&pattern, self.search.scope);
                    self.search.set_matches(matches);
                }
                Err(_) => {
                    self.search.invalid_hex = true;
                    self.search.match_len = 0;
                    self.search.clear_matches();
                }
            },
        }
    }

    fn refresh_search_matches(&mut self, origin: Option<ViewOrigin>) {
        self.recompute_search_matches();
        if self.search.input.is_empty() {
            if let Some(origin) = origin {
                self.restore_origin(origin);
                return;
            }
        } else {
            let anchor = origin.map_or(self.cursor, |o| o.cursor);
            if let Some(off) = self.search.first_match_from(anchor) {
                self.jump_cursor_to(off);
                return;
            } else if let Some(origin) = origin {
                self.restore_origin(origin);
                return;
            }
        }
        self.clamp_scroll();
    }

    fn layout(&self) -> &Layout {
        &self.layout
    }

    fn refresh_layout(&mut self) {
        self.layout = Layout::compute(&self.diff, self.layout.width, self.layout.height);
    }

    fn clamp_scroll(&mut self) {
        let geom = self.row_geometry();
        self.scroll_row = self.rows.clamp_scroll(self.scroll_row, self.cursor, geom);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diff::FileData;
    use crate::viewer::canvas::test_ansi::{parse_ansi_cells, strip_ansi};
    use crate::viewer::canvas::{
        BG_CURSOR_DIFF, BG_CURSOR_EQ, BG_ELEVATED, BG_LEFT_TINT, BG_MATCH, BG_MATCH_ACTIVE,
        BG_SURFACE, FG_GREEN, FG_LEFT, FG_SKY,
    };

    fn sample_report() -> DiffReport {
        let left = vec![0x41u8; 256];
        let mut right = left.clone();
        right[4] = 0xAA;
        right[64] = 0xBB;
        right[200] = 0xCC;
        DiffReport::compute(
            FileData::from_bytes("a.bin", left),
            FileData::from_bytes("b.bin", right),
        )
    }

    fn type_chars(viewer: &mut Viewer, text: &str) {
        for ch in text.chars() {
            assert_eq!(viewer.handle_key(Key::Char(ch)), InputOutcome::Redraw);
        }
    }

    fn click_at(viewer: &mut Viewer, col: usize, row: usize) -> InputOutcome {
        viewer.handle_mouse(MouseEvent::LeftDown { col, row })
    }

    #[test]
    fn empty_files_render_safely_and_ignore_navigation() {
        let report = DiffReport::compute(
            FileData::from_bytes("a.bin", Vec::new()),
            FileData::from_bytes("b.bin", Vec::new()),
        );
        let mut viewer = Viewer::new(report, 80, 24);
        assert_eq!(viewer.cursor(), 0);
        assert_eq!(viewer.handle_key(Key::Left), InputOutcome::Unchanged);
        assert_eq!(viewer.handle_key(Key::Right), InputOutcome::Unchanged);
        assert_eq!(viewer.handle_key(Key::PageDown), InputOutcome::Unchanged);
        assert_eq!(viewer.handle_key(Key::End), InputOutcome::Unchanged);
        assert_eq!(viewer.handle_key(Key::Tab), InputOutcome::Unchanged);
        assert_eq!(viewer.handle_key(Key::BackTab), InputOutcome::Unchanged);
        assert_eq!(viewer.cursor(), 0);

        let plain = strip_ansi(&viewer.render_frame());
        assert!(plain.contains("<empty>"));
        assert!(plain.contains("Both files are empty (0 bytes)"));
    }

    #[test]
    fn hunk_navigation_wraps_and_renders_inspector_details() {
        let mut viewer = Viewer::new(sample_report(), 140, 32);
        assert_eq!(viewer.cursor(), 4);

        let frame = strip_ansi(&viewer.render_frame());
        assert!(frame.contains("@0x0004 (4)"));
        assert!(frame.contains("L:0x41 (01000001 'A')"));
        assert!(frame.contains("R:0xAA (10101010 '.')"));
        assert!(frame.contains("XOR 0xEB (6 bits)"));
        assert!(frame.contains("Hunk #1/3"));
        assert!(frame.contains("u16le:"));
        assert!(frame.contains("u32le:"));

        assert_eq!(viewer.handle_key(Key::Tab), InputOutcome::Redraw);
        assert_eq!(viewer.cursor(), 64);

        assert_eq!(viewer.handle_key(Key::Char('n')), InputOutcome::Redraw);
        assert_eq!(viewer.cursor(), 200);

        // Wrap forward to first hunk
        assert_eq!(viewer.handle_key(Key::Char('N')), InputOutcome::Redraw);
        assert_eq!(viewer.cursor(), 4);

        // Wrap backward to last hunk
        assert_eq!(viewer.handle_key(Key::BackTab), InputOutcome::Redraw);
        assert_eq!(viewer.cursor(), 200);

        assert_eq!(viewer.handle_key(Key::Char('p')), InputOutcome::Redraw);
        assert_eq!(viewer.cursor(), 64);
    }

    #[test]
    fn normal_mode_keybindings_cover_navigation_and_exit() {
        let mut viewer = Viewer::new(sample_report(), 120, 24);
        let stride = viewer.layout().stride;
        assert_eq!(viewer.cursor(), 4);

        assert_eq!(viewer.handle_key(Key::Right), InputOutcome::Redraw);
        assert_eq!(viewer.cursor(), 5);
        assert_eq!(viewer.handle_key(Key::Char('l')), InputOutcome::Redraw);
        assert_eq!(viewer.cursor(), 6);
        assert_eq!(viewer.handle_key(Key::Char('L')), InputOutcome::Redraw);
        assert_eq!(viewer.cursor(), 7);
        assert_eq!(viewer.handle_key(Key::Left), InputOutcome::Redraw);
        assert_eq!(viewer.cursor(), 6);
        assert_eq!(viewer.handle_key(Key::Char('h')), InputOutcome::Redraw);
        assert_eq!(viewer.cursor(), 5);
        assert_eq!(viewer.handle_key(Key::Char('H')), InputOutcome::Redraw);
        assert_eq!(viewer.cursor(), 4);

        assert_eq!(viewer.handle_key(Key::Down), InputOutcome::Redraw);
        assert_eq!(viewer.cursor(), 4 + stride);
        assert_eq!(viewer.handle_key(Key::Char('j')), InputOutcome::Redraw);
        assert_eq!(viewer.cursor(), 4 + 2 * stride);
        assert_eq!(viewer.handle_key(Key::Up), InputOutcome::Redraw);
        assert_eq!(viewer.cursor(), 4 + stride);
        assert_eq!(viewer.handle_key(Key::Char('k')), InputOutcome::Redraw);
        assert_eq!(viewer.cursor(), 4);

        assert_eq!(viewer.handle_key(Key::Ctrl('d')), InputOutcome::Redraw);
        assert!(viewer.cursor() > 4);
        assert_eq!(viewer.handle_key(Key::Ctrl('u')), InputOutcome::Redraw);
        assert_eq!(viewer.cursor(), 4);

        assert_eq!(viewer.handle_key(Key::PageDown), InputOutcome::Redraw);
        assert!(viewer.cursor() > 4);
        assert_eq!(viewer.handle_key(Key::PageUp), InputOutcome::Redraw);
        assert_eq!(viewer.cursor(), 4);

        assert_eq!(viewer.handle_key(Key::End), InputOutcome::Redraw);
        assert_eq!(viewer.cursor(), 255);
        assert_eq!(viewer.handle_key(Key::Char('g')), InputOutcome::Redraw);
        assert_eq!(viewer.cursor(), 0);
        assert_eq!(viewer.handle_key(Key::Char('G')), InputOutcome::Redraw);
        assert_eq!(viewer.cursor(), 255);
        assert_eq!(viewer.handle_key(Key::Home), InputOutcome::Redraw);
        assert_eq!(viewer.cursor(), 0);

        // Unmapped keys leave viewer unchanged.
        assert_eq!(viewer.handle_key(Key::Char('~')), InputOutcome::Unchanged);
        assert_eq!(viewer.handle_key(Key::Enter), InputOutcome::Unchanged);

        // Exit bindings in normal mode without active search.
        assert_eq!(viewer.handle_key(Key::Char('q')), InputOutcome::Exit);
        assert_eq!(viewer.handle_key(Key::Char('Q')), InputOutcome::Exit);
        assert_eq!(viewer.handle_key(Key::Ctrl('c')), InputOutcome::Exit);
        assert_eq!(viewer.handle_key(Key::Ctrl('C')), InputOutcome::Exit);
        assert_eq!(viewer.handle_key(Key::Escape), InputOutcome::Exit);
    }

    #[test]
    fn distant_first_hunk_and_resizes_keep_cursor_visible() {
        let left = vec![0u8; 4096];
        let mut right = left.clone();
        right[2000] = 0xFF;
        let report = DiffReport::compute(
            FileData::from_bytes("a.bin", left),
            FileData::from_bytes("b.bin", right),
        );

        let mut viewer = Viewer::new(report, 120, 24);
        assert_eq!(viewer.cursor(), 2000);
        // Offset 0x07D0 (row containing byte 2000) must already be scrolled into view on new().
        let plain = strip_ansi(&viewer.render_frame());
        assert!(plain.contains("07D0"));
        assert!(plain.contains("@0x07D0"));

        // Transient zero resize and unchanged resize are no-ops.
        assert!(!viewer.resize(0, 24));
        assert!(!viewer.resize(120, 0));
        assert!(!viewer.resize(120, 24));
        assert_eq!(viewer.size(), (120, 24));

        // Shrinking and growing viewport keeps the cursor row visible and clamps upper scroll.
        assert!(viewer.resize(80, 14));
        assert!(strip_ansi(&viewer.render_frame()).contains("07D0"));

        assert_eq!(viewer.handle_key(Key::End), InputOutcome::Redraw);
        assert_eq!(viewer.cursor(), 4095);
        assert!(viewer.resize(120, 40));
        assert!(strip_ansi(&viewer.render_frame()).contains("@0x0FFF"));

        assert_eq!(viewer.handle_key(Key::PageUp), InputOutcome::Redraw);
        assert!(viewer.cursor() < 4095);
        assert_eq!(viewer.handle_key(Key::Home), InputOutcome::Redraw);
        assert_eq!(viewer.cursor(), 0);
        assert_eq!(viewer.handle_key(Key::Left), InputOutcome::Unchanged);
    }

    #[test]
    fn rendered_frames_match_exact_dimensions_across_sizes_and_narrow_thresholds() {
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

        let sizes = [
            (40, 6),   // collapses both summary (<12) and inspector (<10)
            (60, 11),  // inspector visible (>=10), summary collapsed (<12)
            (80, 24),  // 8B/row tight layout
            (120, 32), // standard layout
            (148, 36), // wide 16B/row layout
            (170, 36), // comfy 16B/row layout
        ];

        for report in [normal.clone(), identical, empty] {
            for &(w, h) in &sizes {
                let viewer = Viewer::new(report.clone(), w, h);
                let frame = viewer.render_frame();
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

        // Verify card collapse thresholds on short terminals.
        let short = strip_ansi(&Viewer::new(normal.clone(), 60, 6).render_frame());
        assert!(!short.contains("SIMILARITY"));
        assert!(!short.contains("CURSOR INSPECTOR"));

        let mid = strip_ansi(&Viewer::new(normal, 60, 11).render_frame());
        assert!(!mid.contains("SIMILARITY"));
        assert!(mid.contains("CURSOR INSPECTOR"));
    }

    #[test]
    fn summary_card_right_aligns_hunks_and_stretches_progress_bar() {
        let report = sample_report();

        let summary_body = |width: usize| -> String {
            let viewer = Viewer::new(report.clone(), width, 24);
            let frame = strip_ansi(&viewer.render_frame());
            frame.lines().nth(1).expect("summary body line").to_string()
        };

        let line_80 = summary_body(80);
        let line_140 = summary_body(140);

        assert_eq!(line_80.chars().count(), 80);
        assert_eq!(line_140.chars().count(), 140);

        // Hunks breakdown is flush to the right border with 1-column padding.
        assert!(
            line_80.ends_with("DEL:0 │"),
            "expected right-aligned hunks at 80 cols: {line_80:?}"
        );
        assert!(
            line_140.ends_with("DEL:0 │"),
            "expected right-aligned hunks at 140 cols: {line_140:?}"
        );

        let bar_chars =
            |line: &str| -> usize { line.chars().filter(|&c| c == '█' || c == '░').count() };
        let bar_80 = bar_chars(&line_80);
        let bar_140 = bar_chars(&line_140);
        assert!(
            bar_80 > 28,
            "expected bar to stretch beyond 28 cols: {bar_80}"
        );
        assert!(
            bar_140 > bar_80 + 40,
            "expected wider viewport to stretch bar proportionally: 80->{bar_80}, 140->{bar_140}"
        );

        // Very narrow viewport gracefully omits bar without double spacing or width mismatch.
        let line_38 = summary_body(38);
        assert_eq!(line_38.chars().count(), 38);
        assert_eq!(bar_chars(&line_38), 0);
        assert!(!line_38.contains("  "));
    }

    #[test]
    fn inspector_card_centers_contents_for_normal_and_empty_diffs() {
        let inspector_inner = |report: &DiffReport, width: usize| -> String {
            let viewer = Viewer::new(report.clone(), width, 24);
            let frame = strip_ansi(&viewer.render_frame());
            let lines: Vec<&str> = frame.lines().collect();
            // Bottom 4 lines: inspector top border, inspector body, inspector bottom border, status bar.
            let body = lines[lines.len() - 3];
            assert_eq!(body.chars().count(), width);
            let inner = body
                .strip_prefix('│')
                .and_then(|s| s.strip_suffix('│'))
                .expect("inspector borders");
            inner.to_string()
        };

        let assert_centered = |inner: &str| {
            let left_pad = inner.chars().take_while(|&c| c == ' ').count();
            let right_pad = inner.chars().rev().take_while(|&c| c == ' ').count();
            assert!(
                left_pad > 0 && right_pad > 0,
                "expected symmetric padding inside inspector: {inner:?}"
            );
            assert!(
                left_pad.abs_diff(right_pad) <= 1,
                "expected centered inspector contents (left={left_pad}, right={right_pad}): {inner:?}"
            );
        };

        let report = sample_report();
        for width in [90, 120, 160] {
            assert_centered(&inspector_inner(&report, width));
        }

        let empty = DiffReport::compute(
            FileData::from_bytes("a.bin", Vec::new()),
            FileData::from_bytes("b.bin", Vec::new()),
        );
        for width in [60, 120] {
            let inner = inspector_inner(&empty, width);
            assert!(inner.contains("Both files are empty (0 bytes)"));
            assert_centered(&inner);
        }
    }

    #[test]
    fn cursor_row_preserves_elevated_bg_while_keeping_diff_and_cursor_tints() {
        let mut left = vec![0x41u8; 64];
        let mut right = left.clone();
        left[2] = 0x11;
        right[2] = 0x22; // first hunk -> cursor starts at offset 2
        left[5] = 0x33;
        right[5] = 0x44; // second diff byte on the same cursor row

        let report = DiffReport::compute(
            FileData::from_bytes("a.bin", left),
            FileData::from_bytes("b.bin", right),
        );
        let viewer = Viewer::new(report, 120, 24);
        let frame = viewer.render_frame();
        let lines: Vec<&str> = frame.split('\n').collect();

        // Cursor row (offset 0000) and non-cursor row (offset 0008 or 0010).
        let cursor_line = lines
            .iter()
            .find(|l| strip_ansi(l).contains("0000 "))
            .expect("cursor hex row");
        let plain_cursor = strip_ansi(cursor_line);
        let cells = parse_ansi_cells(cursor_line);

        let offset_byte = plain_cursor.find("0000 ").expect("left offset column");
        let offset_col = plain_cursor[..offset_byte].chars().count();
        // Offset digits on cursor row sit on BG_ELEVATED.
        assert_eq!(cells[offset_col].bg, Some(BG_ELEVATED));
        // Byte 0 ("41", equal) on cursor row sits on BG_ELEVATED (not clobbered back to BG_SURFACE).
        let byte0_col = offset_col + 5;
        assert_eq!(cells[byte0_col].ch, '4');
        assert_eq!(cells[byte0_col].bg, Some(BG_ELEVATED));
        // Byte 2 ("11", active cursor on a diff) keeps BG_CURSOR_DIFF.
        let byte2_col = byte0_col + 6;
        assert_eq!(cells[byte2_col].ch, '1');
        assert_eq!(cells[byte2_col].bg, Some(BG_CURSOR_DIFF));
        // Byte 3 ("41", equal byte *after* cursor) still has BG_ELEVATED!
        let byte3_col = byte0_col + 9;
        assert_eq!(cells[byte3_col].ch, '4');
        assert_eq!(cells[byte3_col].bg, Some(BG_ELEVATED));
        // Byte 5 ("33", non-cursor diff on same row) keeps BG_LEFT_TINT.
        let byte5_col = byte0_col + 15;
        assert_eq!(cells[byte5_col].ch, '3');
        assert_eq!(cells[byte5_col].bg, Some(BG_LEFT_TINT));

        // Next hex row (non-cursor) uses BG_SURFACE on equal bytes.
        let next_line = lines
            .iter()
            .find(|l| {
                let p = strip_ansi(l);
                p.contains("0008 ") || p.contains("0010 ")
            })
            .expect("second hex row");
        let plain_next = strip_ansi(next_line);
        let next_cells = parse_ansi_cells(next_line);
        let next_off_byte = plain_next
            .find("0008 ")
            .or_else(|| plain_next.find("0010 "))
            .expect("second row offset");
        let next_off_col = plain_next[..next_off_byte].chars().count();
        assert_eq!(next_cells[next_off_col + 5].bg, Some(BG_SURFACE));
    }

    #[test]
    fn control_characters_in_filenames_are_sanitized_and_emit_minimal_resets() {
        let report = DiffReport::compute(
            FileData::from_bytes("evil\x1b[31m\n\r\tleft.bin", vec![0x41; 32]),
            FileData::from_bytes("clean\x07\x7fright.bin", vec![0x42; 32]),
        );
        let viewer = Viewer::new(report, 120, 24);
        let frame = viewer.render_frame();
        let lines: Vec<&str> = frame.split('\n').collect();
        assert_eq!(lines.len(), 24);

        for (idx, line) in lines.iter().enumerate() {
            let plain = strip_ansi(line);
            assert_eq!(
                plain.chars().count(),
                120,
                "width mismatch on line {idx}: {plain:?}"
            );
            assert!(
                !plain.chars().any(char::is_control),
                "unsanitized control char on line {idx}: {plain:?}"
            );
            // Single-pass SGR delta emitter terminates each row with exactly one RESET.
            assert_eq!(
                line.matches("\x1b[0m").count(),
                1,
                "expected single trailing RESET on line {idx}"
            );
            assert!(line.ends_with("\x1b[0m"));
        }

        let header = strip_ansi(lines[3]);
        assert!(header.contains("evil?[31m???left.bin"));
        assert!(header.contains("clean??right.bin"));
    }

    #[test]
    fn ultra_small_viewports_never_panic_and_match_exact_dimensions() {
        let report = sample_report();
        assert!(Viewer::new(report.clone(), 0, 0).render_frame().is_empty());
        assert!(Viewer::new(report.clone(), 0, 10).render_frame().is_empty());
        assert!(Viewer::new(report.clone(), 10, 0).render_frame().is_empty());

        for &(w, h) in &[(1, 1), (3, 1), (3, 3), (4, 2), (10, 4), (20, 8)] {
            let viewer = Viewer::new(report.clone(), w, h);
            let frame = viewer.render_frame();
            let lines: Vec<&str> = frame.split('\n').collect();
            assert_eq!(lines.len(), h, "height mismatch at {w}x{h}");
            for (idx, line) in lines.iter().enumerate() {
                assert_eq!(
                    strip_ansi(line).chars().count(),
                    w,
                    "width mismatch on line {idx} at {w}x{h}"
                );
            }
        }
    }

    #[test]
    fn clicking_rendered_hex_and_ascii_bytes_moves_cursor_accurately_across_layouts() {
        // Distinct bytes so every cell's rendered text can be cross-checked against hit-testing.
        let left: Vec<u8> = (0..512usize).map(|i| (i % 256) as u8).collect();
        let right: Vec<u8> = (0..512usize).map(|i| ((i + 1) % 256) as u8).collect();
        let report = DiffReport::compute(
            FileData::from_bytes("left.bin", left.clone()),
            FileData::from_bytes("right.bin", right.clone()),
        );

        // Cover narrow 8B/row, tight 8B/row, comfy 8B/row, tight 16B/row, and comfy 16B/row.
        for &(w, h) in &[(60, 20), (80, 24), (100, 24), (148, 28), (170, 28)] {
            let mut viewer = Viewer::new(report.clone(), w, h);
            // Scroll down so non-zero scroll_row is exercised too.
            assert_eq!(
                viewer.handle_mouse(MouseEvent::ScrollDown { col: 0, row: 0 }),
                InputOutcome::Redraw
            );
            let layout = *viewer.layout();
            let frame = strip_ansi(&viewer.render_frame());
            let grid: Vec<Vec<char>> = frame.lines().map(|l| l.chars().collect()).collect();

            for (pane, bytes) in [(layout.left_pane, &left), (layout.right_pane, &right)] {
                let inner = pane.inner;
                for vis_row in 0..layout.body_rows {
                    let y = layout.data_row_y(vis_row);
                    let base = (viewer.scroll_row() + vis_row) * layout.stride;
                    if base >= bytes.len() {
                        continue;
                    }

                    for byte_col in 0..layout.stride {
                        let expected_off = base + byte_col;
                        if expected_off >= bytes.len() {
                            continue;
                        }
                        let byte = bytes[expected_off];
                        let hex = format!("{byte:02X}");
                        let hi_x = pane.hex_byte_x(byte_col);
                        let lo_x = hi_x + 1;
                        let asc_x = pane.ascii_byte_x(byte_col);

                        if hi_x < inner.right() {
                            assert_eq!(grid[y][hi_x], hex.chars().next().unwrap());
                            assert_eq!(viewer.byte_offset_at(hi_x, y), Some(expected_off));
                            // Clicking moves cursor (or returns Unchanged if already selected).
                            let _ = click_at(&mut viewer, hi_x, y);
                            assert_eq!(viewer.cursor(), expected_off);
                            assert_eq!(
                                click_at(&mut viewer, hi_x, y),
                                InputOutcome::Unchanged,
                                "re-clicking cursor should not dirty"
                            );
                        }
                        if lo_x < inner.right() {
                            assert_eq!(grid[y][lo_x], hex.chars().nth(1).unwrap());
                            assert_eq!(viewer.byte_offset_at(lo_x, y), Some(expected_off));
                        }
                        if asc_x < inner.right() {
                            let expected_ch = if crate::diff::is_printable_ascii(byte) {
                                byte as char
                            } else {
                                '.'
                            };
                            assert_eq!(grid[y][asc_x], expected_ch);
                            assert_eq!(viewer.byte_offset_at(asc_x, y), Some(expected_off));
                        }
                    }

                    // Clicking inter-byte spaces, mid-gap, offset column, borders, and gutter yields None.
                    assert_eq!(viewer.byte_offset_at(pane.outer.x, y), None);
                    assert_eq!(viewer.byte_offset_at(pane.outer.right() - 1, y), None);
                    assert_eq!(viewer.byte_offset_at(pane.offset_x, y), None);
                    let space_after_0 = pane.hex_byte_x(0) + 2;
                    assert_eq!(viewer.byte_offset_at(space_after_0, y), None);
                    if layout.stride == 16 {
                        let mid_gap_1 = pane.hex_byte_x(7) + 2;
                        let mid_gap_2 = pane.hex_byte_x(7) + 3;
                        assert_eq!(viewer.byte_offset_at(mid_gap_1, y), None);
                        assert_eq!(viewer.byte_offset_at(mid_gap_2, y), None);
                    }
                }

                // Header row, top border, and bottom border are not clickable bytes.
                assert_eq!(
                    viewer.byte_offset_at(pane.hex_byte_x(0), pane.header_y()),
                    None
                );
                assert_eq!(
                    viewer.byte_offset_at(pane.hex_byte_x(0), pane.outer.y),
                    None
                );
                assert_eq!(
                    viewer.byte_offset_at(pane.hex_byte_x(0), pane.outer.bottom() - 1),
                    None
                );
            }

            // Summary, gutter, inspector, status bar, and out-of-bounds clicks are ignored.
            let prev = viewer.cursor();
            assert_eq!(click_at(&mut viewer, 5, 0), InputOutcome::Unchanged);
            assert_eq!(
                click_at(&mut viewer, layout.gutter.outer.x, layout.data_row_y(0)),
                InputOutcome::Unchanged
            );
            assert_eq!(click_at(&mut viewer, 5, h - 1), InputOutcome::Unchanged);
            assert_eq!(
                click_at(&mut viewer, w + 10, h + 10),
                InputOutcome::Unchanged
            );
            assert_eq!(viewer.cursor(), prev);
        }
    }

    #[test]
    fn clicking_respects_eof_boundaries_and_empty_files() {
        // Left has 10 bytes, right has 24 bytes (asymmetric EOF).
        let report = DiffReport::compute(
            FileData::from_bytes("short.bin", vec![0x41; 10]),
            FileData::from_bytes("long.bin", vec![0x42; 24]),
        );
        let mut viewer = Viewer::new(report, 160, 24);
        let layout = *viewer.layout();
        assert_eq!(layout.stride, 16);

        let left_pane = layout.left_pane;
        let right_pane = layout.right_pane;
        let row0_y = layout.data_row_y(0);
        let row1_y = layout.data_row_y(1);
        let row2_y = layout.data_row_y(2); // '~' past max_len

        // Offset 12 exists in right pane (row 0, col 12) but is past EOF in left pane.
        assert_eq!(
            click_at(&mut viewer, left_pane.hex_byte_x(12), row0_y),
            InputOutcome::Unchanged
        );
        assert_eq!(
            click_at(&mut viewer, right_pane.hex_byte_x(12), row0_y),
            InputOutcome::Redraw
        );
        assert_eq!(viewer.cursor(), 12);

        // Offset 18 is on row 1 (<EOF> in left pane, present in right pane).
        assert_eq!(
            click_at(&mut viewer, left_pane.hex_byte_x(2), row1_y),
            InputOutcome::Unchanged
        );
        assert_eq!(
            click_at(&mut viewer, right_pane.ascii_byte_x(2), row1_y),
            InputOutcome::Redraw
        );
        assert_eq!(viewer.cursor(), 18);

        // Trailing '~' row and past-EOF slots in right pane are ignored.
        assert_eq!(
            click_at(&mut viewer, right_pane.hex_byte_x(10), row1_y),
            InputOutcome::Unchanged
        );
        assert_eq!(
            click_at(&mut viewer, right_pane.hex_byte_x(0), row2_y),
            InputOutcome::Unchanged
        );

        // Empty files ignore clicks safely.
        let empty = DiffReport::compute(
            FileData::from_bytes("a.bin", Vec::new()),
            FileData::from_bytes("b.bin", Vec::new()),
        );
        let mut empty_viewer = Viewer::new(empty, 120, 24);
        assert_eq!(click_at(&mut empty_viewer, 20, 6), InputOutcome::Unchanged);
        assert_eq!(empty_viewer.cursor(), 0);
    }

    #[test]
    fn scroll_wheel_shifts_viewport_and_clamps_cursor_into_view() {
        let mut viewer = Viewer::new(sample_report(), 120, 20);
        // Cursor starts at offset 4 (row 0, col 4).
        let layout = *viewer.layout();
        assert_eq!(viewer.cursor(), 4);
        assert_eq!(viewer.scroll_row(), 0);

        // Scrolling up at top is a no-op.
        assert_eq!(
            viewer.handle_mouse(MouseEvent::ScrollUp { col: 0, row: 0 }),
            InputOutcome::Unchanged
        );

        // Scrolling down 3 rows shifts viewport and pulls cursor down to row 3, preserving col 4.
        assert_eq!(
            viewer.handle_mouse(MouseEvent::ScrollDown { col: 0, row: 0 }),
            InputOutcome::Redraw
        );
        assert_eq!(viewer.scroll_row(), 3);
        assert_eq!(viewer.cursor(), 3 * layout.stride + 4);

        // Move cursor further down into the viewport, then scroll down: cursor stays put.
        for _ in 0..4 {
            assert_eq!(viewer.handle_key(Key::Down), InputOutcome::Redraw);
        }
        let mid_cursor = viewer.cursor();
        assert_eq!(
            viewer.handle_mouse(MouseEvent::ScrollDown { col: 0, row: 0 }),
            InputOutcome::Redraw
        );
        assert_eq!(viewer.scroll_row(), 6);
        assert_eq!(viewer.cursor(), mid_cursor);

        // Scrolling past bottom clamps to max_scroll, and further downward scrolling is a no-op.
        let max_scroll = layout.total_rows.saturating_sub(layout.body_rows);
        while viewer.handle_mouse(MouseEvent::ScrollDown { col: 0, row: 0 }) == InputOutcome::Redraw
        {
        }
        assert_eq!(viewer.scroll_row(), max_scroll);
        assert_eq!(
            viewer.handle_mouse(MouseEvent::ScrollDown { col: 0, row: 0 }),
            InputOutcome::Unchanged
        );
    }

    #[test]
    fn string_search_jumps_edits_filters_scopes_and_restores_on_cancel() {
        let mut left = vec![0x20u8; 512];
        let mut right = left.clone();
        left[10..15].copy_from_slice(b"hello");
        right[240..245].copy_from_slice(b"hello");
        left[400..405].copy_from_slice(b"hello");
        right[400..405].copy_from_slice(b"hello");

        let report = DiffReport::compute(
            FileData::from_bytes("left.bin", left),
            FileData::from_bytes("right.bin", right),
        );
        let mut viewer = Viewer::new(report, 120, 24);
        assert_eq!(viewer.handle_key(Key::Home), InputOutcome::Redraw);
        assert_eq!(viewer.cursor(), 0);

        // Open search via '/' and type "helo", move left, insert 'l' -> "hello".
        assert_eq!(viewer.handle_key(Key::Char('/')), InputOutcome::Redraw);
        assert!(matches!(viewer.overlay(), Overlay::SearchEdit { .. }));
        assert!(viewer.search().active);
        type_chars(&mut viewer, "helo");
        assert_eq!(viewer.cursor(), 0); // "helo" not found -> stays at origin
        assert!(strip_ansi(&viewer.render_frame()).contains("No match"));

        assert_eq!(viewer.handle_key(Key::Left), InputOutcome::Redraw);
        assert_eq!(viewer.handle_key(Key::Char('l')), InputOutcome::Redraw);
        assert_eq!(viewer.cursor(), 10); // live jump to first match (Left)
        let editing_frame = strip_ansi(&viewer.render_frame());
        assert!(editing_frame.contains("[BOTH]"));
        assert!(editing_frame.contains("1/3 (L)"));

        // Step matches forward and backward with wrap-around (Down/Ctrl+N and Up/Ctrl+P).
        assert_eq!(viewer.handle_key(Key::Down), InputOutcome::Redraw);
        assert_eq!(viewer.cursor(), 240); // Right-only match (distant row scrolled into view)
        assert!(strip_ansi(&viewer.render_frame()).contains("2/3 (R)"));

        assert_eq!(viewer.handle_key(Key::Ctrl('n')), InputOutcome::Redraw);
        assert_eq!(viewer.cursor(), 400); // Both panes match
        assert!(strip_ansi(&viewer.render_frame()).contains("3/3 (L+R)"));

        assert_eq!(viewer.handle_key(Key::Down), InputOutcome::Redraw);
        assert_eq!(viewer.cursor(), 10); // wraps to first match

        assert_eq!(viewer.handle_key(Key::Ctrl('p')), InputOutcome::Redraw);
        assert_eq!(viewer.cursor(), 400); // wraps to last match

        // Switch scope to RIGHT only via BackTab -> matches are [240, 400].
        assert_eq!(viewer.handle_key(Key::BackTab), InputOutcome::Redraw);
        assert_eq!(viewer.cursor(), 240);
        let right_frame = strip_ansi(&viewer.render_frame());
        assert!(right_frame.contains("[RIGHT]"));
        assert!(right_frame.contains("1/2"));

        // Confirm search with Enter and step using normal-mode ']' / '['.
        assert_eq!(viewer.handle_key(Key::Enter), InputOutcome::Redraw);
        assert!(matches!(viewer.overlay(), Overlay::None));
        assert!(viewer.search().active);
        assert_eq!(viewer.cursor(), 240);
        assert_eq!(viewer.handle_key(Key::Char(']')), InputOutcome::Redraw);
        assert_eq!(viewer.cursor(), 400);
        assert_eq!(viewer.handle_key(Key::Char('[')), InputOutcome::Redraw);
        assert_eq!(viewer.cursor(), 240);

        // Clicking the scope badge in committed search bar cycles scope (RIGHT -> BOTH).
        let scope_pill = viewer
            .layout()
            .search_bar(viewer.search().scope, viewer.search().mode)
            .scope_pill;
        assert_eq!(
            click_at(&mut viewer, scope_pill.x + 1, scope_pill.y),
            InputOutcome::Redraw
        );
        assert!(strip_ansi(&viewer.render_frame()).contains("[BOTH]"));

        // Escape clears committed active search (does NOT exit), next Escape exits.
        assert_eq!(viewer.handle_key(Key::Escape), InputOutcome::Redraw);
        assert!(!viewer.search().active);
        assert_eq!(viewer.handle_key(Key::Escape), InputOutcome::Exit);

        // Start a new search via Ctrl+F from offset 240, switch to LEFT with Tab, type "hello",
        // then Escape cancels and restores cursor 240. Also verify typing 'q' inserts rather than quitting.
        assert_eq!(viewer.handle_key(Key::Ctrl('f')), InputOutcome::Redraw);
        assert_eq!(viewer.handle_key(Key::Char('q')), InputOutcome::Redraw);
        assert_eq!(viewer.handle_key(Key::Backspace), InputOutcome::Redraw);
        assert_eq!(viewer.handle_key(Key::Tab), InputOutcome::Redraw); // LEFT: [10, 400]
        type_chars(&mut viewer, "hello");
        assert_eq!(viewer.cursor(), 400); // first match >= origin 240
        assert_eq!(viewer.handle_key(Key::Escape), InputOutcome::Redraw);
        assert!(matches!(viewer.overlay(), Overlay::None));
        assert!(!viewer.search().active);
        assert_eq!(viewer.cursor(), 240);

        // Input editing helpers: Home, Delete, End, Backspace, Ctrl+U, control-char filter.
        assert_eq!(viewer.handle_key(Key::Char('/')), InputOutcome::Redraw);
        type_chars(&mut viewer, "abc");
        assert_eq!(viewer.handle_key(Key::Char('\n')), InputOutcome::Unchanged);
        assert_eq!(viewer.handle_key(Key::Home), InputOutcome::Redraw);
        assert_eq!(viewer.handle_key(Key::Left), InputOutcome::Unchanged);
        assert_eq!(viewer.handle_key(Key::Delete), InputOutcome::Redraw); // "bc"
        assert_eq!(viewer.handle_key(Key::End), InputOutcome::Redraw);
        assert_eq!(viewer.handle_key(Key::Right), InputOutcome::Unchanged);
        assert_eq!(viewer.handle_key(Key::Backspace), InputOutcome::Redraw); // "b"
        assert_eq!(viewer.handle_key(Key::Ctrl('u')), InputOutcome::Redraw); // ""
        assert_eq!(viewer.handle_key(Key::Ctrl('u')), InputOutcome::Unchanged);
        assert_eq!(viewer.handle_key(Key::Enter), InputOutcome::Redraw); // empty confirm clears active search
        assert!(!viewer.search().active);
    }

    #[test]
    fn search_highlights_only_matching_pane_and_preserves_cursor_and_frame_dimensions() {
        let mut left = vec![0x20u8; 64];
        let mut right = vec![0x20u8; 64];
        // "cat" at offset 2 in left only, and "cat" at offset 10 in both.
        left[2..5].copy_from_slice(b"cat");
        left[10..13].copy_from_slice(b"cat");
        right[10..13].copy_from_slice(b"cat");

        let report = DiffReport::compute(
            FileData::from_bytes("l.bin", left),
            FileData::from_bytes("r.bin", right),
        );
        let mut viewer = Viewer::new(report, 160, 24);
        assert_eq!(viewer.handle_key(Key::Char('/')), InputOutcome::Redraw);
        type_chars(&mut viewer, "cat");
        assert_eq!(viewer.cursor(), 2);

        let layout = *viewer.layout();
        let frame = viewer.render_frame();
        let lines: Vec<&str> = frame.split('\n').collect();
        let row_y = layout.data_row_y(0);
        let cells = parse_ansi_cells(lines[row_y]);

        let left_pane = layout.left_pane;
        let right_pane = layout.right_pane;

        // Active match at offset 2..5 exists only in LEFT pane:
        // byte 2 is cursor (diff -> BG_CURSOR_DIFF), byte 3 in left has BG_MATCH_ACTIVE,
        // byte 3 in right is NOT highlighted as a match.
        assert_eq!(cells[left_pane.hex_byte_x(2)].bg, Some(BG_CURSOR_DIFF));
        assert_eq!(cells[left_pane.hex_byte_x(3)].bg, Some(BG_MATCH_ACTIVE));
        assert_eq!(cells[left_pane.ascii_byte_x(3)].bg, Some(BG_MATCH_ACTIVE));
        assert_ne!(cells[right_pane.hex_byte_x(3)].bg, Some(BG_MATCH_ACTIVE));
        assert_ne!(cells[right_pane.hex_byte_x(3)].bg, Some(BG_MATCH));

        // Second match at offset 10..13 exists in BOTH panes -> BG_MATCH in both panes.
        assert_eq!(cells[left_pane.hex_byte_x(10)].bg, Some(BG_MATCH));
        assert_eq!(cells[right_pane.hex_byte_x(10)].bg, Some(BG_MATCH));

        // Jump to second match (equal bytes) -> cursor gets BG_CURSOR_EQ, rest gets BG_MATCH_ACTIVE in both.
        assert_eq!(viewer.handle_key(Key::Down), InputOutcome::Redraw);
        assert_eq!(viewer.cursor(), 10);
        let cells2 = parse_ansi_cells(viewer.render_frame().split('\n').nth(row_y).unwrap());
        assert_eq!(cells2[left_pane.hex_byte_x(10)].bg, Some(BG_CURSOR_EQ));
        assert_eq!(cells2[left_pane.hex_byte_x(11)].bg, Some(BG_MATCH_ACTIVE));
        assert_eq!(cells2[right_pane.hex_byte_x(11)].bg, Some(BG_MATCH_ACTIVE));

        // Verify exact frame dimensions across tiny and wide viewports in both editing and committed modes,
        // including a query longer than the input field.
        type_chars(&mut viewer, "0123456789abcdefghijklmnopqrstuvwxyz");
        for committed in [false, true] {
            if committed {
                assert_eq!(viewer.handle_key(Key::Enter), InputOutcome::Redraw);
            }
            for &(w, h) in &[(1, 1), (4, 2), (12, 4), (40, 6), (80, 24), (160, 24)] {
                viewer.resize(w, h);
                let out = viewer.render_frame();
                let out_lines: Vec<&str> = out.split('\n').collect();
                assert_eq!(out_lines.len(), h, "height mismatch at {w}x{h}");
                for (idx, line) in out_lines.iter().enumerate() {
                    assert_eq!(
                        strip_ansi(line).chars().count(),
                        w,
                        "width mismatch on line {idx} at {w}x{h}"
                    );
                }
            }
        }
    }

    #[test]
    fn swap_sides_flips_panes_summary_inspector_active_search_and_gutter_click() {
        let mut left = vec![0x20u8; 32];
        let mut right = vec![0x20u8; 36];
        left[2..5].copy_from_slice(b"cat");
        left[10..13].copy_from_slice(b"cat");
        right[10..13].copy_from_slice(b"cat");
        right[20..23].copy_from_slice(b"cat");
        right[32..36].copy_from_slice(&[0xDE, 0xAD, 0xBE, 0xEF]);

        let report = DiffReport::compute(
            FileData::from_bytes("orig.bin", left),
            FileData::from_bytes("mod.bin", right),
        );
        let mut viewer = Viewer::new(report, 160, 24);
        assert_eq!(viewer.cursor(), 2);

        let before_frame = viewer.render_frame();
        let before_plain = strip_ansi(&before_frame);
        assert!(before_plain.contains("LEFT · orig.bin"));
        assert!(before_plain.contains("RIGHT · mod.bin"));
        assert!(before_plain.contains("+4 B"));
        assert!(before_plain.contains("ADD:1"));
        assert!(before_plain.contains("DEL:0"));
        assert!(before_plain.contains("L:0x63 (01100011 'c') → R:0x20 (00100000 ' ')"));
        assert!(before_plain.contains("⇄"));

        // Clicking the swap control in the gutter header swaps sides without moving cursor.
        let layout = *viewer.layout();
        let (swap_x, swap_y) = layout.gutter.swap_icon.expect("swap control visible");
        assert_eq!(click_at(&mut viewer, swap_x, swap_y), InputOutcome::Redraw);
        assert_eq!(viewer.cursor(), 2);

        let after_plain = strip_ansi(&viewer.render_frame());
        assert!(after_plain.contains("LEFT · mod.bin"));
        assert!(after_plain.contains("RIGHT · orig.bin"));
        assert!(after_plain.contains("-4 B"));
        assert!(after_plain.contains("ADD:0"));
        assert!(after_plain.contains("DEL:1"));
        assert!(after_plain.contains("L:0x20 (00100000 ' ') → R:0x63 (01100011 'c')"));

        // Non-header gutter cells do not trigger a swap.
        assert_eq!(
            click_at(&mut viewer, swap_x, swap_y + 1),
            InputOutcome::Unchanged
        );
        assert_eq!(
            click_at(&mut viewer, swap_x, swap_y + 2),
            InputOutcome::Unchanged
        );

        // Typing 's' inside search inserts 's' rather than swapping sides.
        assert_eq!(viewer.handle_key(Key::Char('/')), InputOutcome::Redraw);
        assert_eq!(viewer.handle_key(Key::Char('s')), InputOutcome::Redraw);
        assert_eq!(viewer.handle_key(Key::Escape), InputOutcome::Redraw);
        assert!(strip_ansi(&viewer.render_frame()).contains("LEFT · mod.bin"));

        // Swapping back via 's' restores the exact original ANSI frame.
        assert_eq!(viewer.handle_key(Key::Char('s')), InputOutcome::Redraw);
        assert_eq!(viewer.render_frame(), before_frame);

        // Tail byte inspector flips between EOF+ADD and EOF-DEL via 'S' / 's'.
        assert_eq!(viewer.handle_key(Key::End), InputOutcome::Redraw);
        assert_eq!(viewer.cursor(), 35);
        assert!(strip_ansi(&viewer.render_frame()).contains("EOF+ADD"));
        assert_eq!(viewer.handle_key(Key::Char('S')), InputOutcome::Redraw);
        assert!(strip_ansi(&viewer.render_frame()).contains("EOF-DEL"));
        assert_eq!(viewer.handle_key(Key::Char('s')), InputOutcome::Redraw);

        // Active search with BOTH scope flips match sides and moves highlights to the opposite pane.
        assert_eq!(viewer.handle_key(Key::Home), InputOutcome::Redraw);
        assert_eq!(viewer.handle_key(Key::Char('/')), InputOutcome::Redraw);
        type_chars(&mut viewer, "cat");
        assert_eq!(viewer.handle_key(Key::Enter), InputOutcome::Redraw);
        assert_eq!(viewer.cursor(), 2);
        assert!(strip_ansi(&viewer.render_frame()).contains("1/3 (L)"));

        assert_eq!(viewer.handle_key(Key::Char('s')), InputOutcome::Redraw);
        assert_eq!(viewer.cursor(), 2);
        let swapped_search_frame = viewer.render_frame();
        assert!(strip_ansi(&swapped_search_frame).contains("1/3 (R)"));
        let row_y = layout.data_row_y(0);
        let cells = parse_ansi_cells(swapped_search_frame.split('\n').nth(row_y).unwrap());
        let left_pane = layout.left_pane;
        let right_pane = layout.right_pane;
        // Byte 3 of "cat" is now highlighted on the RIGHT pane instead of LEFT.
        assert_eq!(cells[right_pane.hex_byte_x(3)].bg, Some(BG_MATCH_ACTIVE));
        assert_ne!(cells[left_pane.hex_byte_x(3)].bg, Some(BG_MATCH_ACTIVE));
        assert_ne!(cells[left_pane.hex_byte_x(3)].bg, Some(BG_MATCH));

        // Active search with single-file scope flips LEFT <-> RIGHT to follow the swapped file.
        assert_eq!(viewer.handle_key(Key::Char('/')), InputOutcome::Redraw);
        assert_eq!(viewer.handle_key(Key::Tab), InputOutcome::Redraw); // LEFT (mod.bin: 10, 20)
        type_chars(&mut viewer, "cat");
        assert_eq!(viewer.handle_key(Key::Enter), InputOutcome::Redraw);
        assert_eq!(viewer.cursor(), 10);
        assert!(strip_ansi(&viewer.render_frame()).contains("[LEFT]"));
        assert!(strip_ansi(&viewer.render_frame()).contains("1/2"));

        assert_eq!(viewer.handle_key(Key::Char('s')), InputOutcome::Redraw);
        assert_eq!(viewer.cursor(), 10);
        let flipped_scope_plain = strip_ansi(&viewer.render_frame());
        assert!(flipped_scope_plain.contains("[RIGHT]"));
        assert!(flipped_scope_plain.contains("1/2"));

        // Tight 80-col layout (gutter_w == 1) also renders clickable `⇄`.
        assert_eq!(viewer.handle_key(Key::Escape), InputOutcome::Redraw);
        assert!(viewer.resize(80, 24));
        let tight_layout = *viewer.layout();
        let (tx, ty) = tight_layout.gutter.swap_icon.expect("tight swap control");
        assert!(strip_ansi(&viewer.render_frame()).contains("LEFT · orig.bin"));
        assert_eq!(click_at(&mut viewer, tx, ty), InputOutcome::Redraw);
        assert!(strip_ansi(&viewer.render_frame()).contains("LEFT · mod.bin"));
    }

    #[test]
    fn goto_parse_supports_hex_decimal_percent_hunk_and_clamping() {
        let parse = |s: &str, max_len: usize, hunks: usize| {
            parse_goto_target(s, max_len, max_len, max_len, hunks)
        };

        // Hex: bare and 0x/0X prefixed
        assert_eq!(parse("1A0", 1024, 3), Ok(GotoTarget::Offset(0x1A0)));
        assert_eq!(parse("0x1A0", 1024, 3), Ok(GotoTarget::Offset(0x1A0)));
        assert_eq!(parse("0Xff", 1024, 3), Ok(GotoTarget::Offset(0xFF)));
        assert_eq!(parse("  0040  ", 1024, 3), Ok(GotoTarget::Offset(0x40)));
        assert_eq!(parse("0", 1024, 3), Ok(GotoTarget::Offset(0)));

        // Decimal: = and # prefixes
        assert_eq!(parse("=256", 1024, 3), Ok(GotoTarget::Offset(256)));
        assert_eq!(parse("#256", 1024, 3), Ok(GotoTarget::Offset(256)));
        assert_eq!(parse("=0", 1024, 3), Ok(GotoTarget::Offset(0)));

        // Side-qualified left/right offsets
        assert_eq!(
            parse_goto_target("l0x40", 300, 100, 200, 3),
            Ok(GotoTarget::LeftOffset(0x40))
        );
        assert_eq!(
            parse_goto_target("L:=150", 300, 100, 200, 3),
            Ok(GotoTarget::LeftOffset(99))
        );
        assert_eq!(
            parse_goto_target("r0x80", 300, 100, 200, 3),
            Ok(GotoTarget::RightOffset(0x80))
        );
        assert_eq!(
            parse_goto_target("R:=150", 300, 100, 200, 3),
            Ok(GotoTarget::RightOffset(150))
        );
        assert_eq!(
            parse_goto_target("l0", 10, 0, 10, 1),
            Err("Left file empty")
        );
        assert_eq!(
            parse_goto_target("r0", 10, 10, 0, 1),
            Err("Right file empty")
        );

        // Percentage: 0%..=100% including fractional
        assert_eq!(parse("0%", 256, 3), Ok(GotoTarget::AlignedPos(0)));
        assert_eq!(parse("100%", 256, 3), Ok(GotoTarget::AlignedPos(255)));
        assert_eq!(parse("50%", 101, 3), Ok(GotoTarget::AlignedPos(50)));
        assert_eq!(parse("25.5%", 201, 3), Ok(GotoTarget::AlignedPos(51)));

        // Hunk number: 1-based h/H prefix
        assert_eq!(parse("h1", 1024, 3), Ok(GotoTarget::Hunk(1)));
        assert_eq!(parse("H3", 1024, 3), Ok(GotoTarget::Hunk(3)));

        // Clamping on small and empty files
        assert_eq!(parse("0xFFFF", 16, 1), Ok(GotoTarget::Offset(15)));
        assert_eq!(parse("=9999", 1, 0), Ok(GotoTarget::Offset(0)));
        assert_eq!(parse("0x10", 0, 0), Ok(GotoTarget::Offset(0)));
        assert_eq!(parse("50%", 0, 0), Ok(GotoTarget::AlignedPos(0)));
        assert_eq!(parse("100%", 1, 0), Ok(GotoTarget::AlignedPos(0)));

        // Invalid inputs
        for bad in [
            "",
            "   ",
            "0x",
            "=",
            "#",
            "%",
            ".%",
            "1.2.3%",
            "-5%",
            "101%",
            "h",
            "h0",
            "h4",
            "habc",
            "l",
            "r",
            "l:",
            "xyz",
            "+10",
            "-1",
            "=12a",
            "FFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF",
        ] {
            assert!(
                parse(bad, 1024, 3).is_err(),
                "expected invalid goto target for {bad:?}"
            );
        }
        assert_eq!(parse("h1", 1024, 0), Err("No hunks"));
    }

    #[test]
    fn goto_prompt_live_previews_restores_on_invalid_and_cancel_and_confirms() {
        let left = vec![0x41u8; 4096];
        let mut right = left.clone();
        right[4] = 0xAA;
        right[512] = 0xBB;
        right[2048] = 0xCC;
        let report = DiffReport::compute(
            FileData::from_bytes("a.bin", left),
            FileData::from_bytes("b.bin", right),
        );

        let mut viewer = Viewer::new(report, 120, 24);
        assert_eq!(viewer.handle_key(Key::Tab), InputOutcome::Redraw); // cursor -> 512 (hunk #2)
        let origin_cursor = viewer.cursor();
        let origin_scroll = viewer.scroll_row();
        assert_eq!(origin_cursor, 512);
        assert!(origin_scroll > 0);

        // Open goto prompt with ':'
        assert!(matches!(viewer.overlay(), Overlay::None));
        assert_eq!(viewer.handle_key(Key::Char(':')), InputOutcome::Redraw);
        assert!(matches!(viewer.overlay(), Overlay::Goto(_)));

        let empty_status = viewer
            .render_frame()
            .split('\n')
            .next_back()
            .unwrap()
            .to_string();
        assert!(strip_ansi(&empty_status).contains(" GOTO "));

        // Live preview hex jump -> 0x800 (2048) with green resolved offset in status bar
        type_chars(&mut viewer, "0x800");
        assert_eq!(viewer.cursor(), 2048);
        let status_line = viewer
            .render_frame()
            .split('\n')
            .next_back()
            .unwrap()
            .to_string();
        let plain_status = strip_ansi(&status_line);
        assert!(plain_status.contains("@0x0800 (2048)"));
        let status_cells = parse_ansi_cells(&status_line);
        let at_byte = plain_status.find("@0x0800").expect("resolved offset");
        let at_col = plain_status[..at_byte].chars().count();
        assert_eq!(status_cells[at_col].fg, Some(FG_GREEN));

        // Invalid suffix shows error badge and restores origin cursor and scroll
        assert_eq!(viewer.handle_key(Key::Char('z')), InputOutcome::Redraw);
        assert_eq!(viewer.cursor(), origin_cursor);
        assert_eq!(viewer.scroll_row(), origin_scroll);
        let err_line = viewer
            .render_frame()
            .split('\n')
            .next_back()
            .unwrap()
            .to_string();
        let plain_err = strip_ansi(&err_line);
        assert!(plain_err.contains("Invalid offset"));
        let err_cells = parse_ansi_cells(&err_line);
        let err_col = plain_err[..plain_err.find("Invalid offset").unwrap()]
            .chars()
            .count();
        assert_eq!(err_cells[err_col].fg, Some(FG_LEFT));

        // Backspace fixes input -> live preview returns to 2048
        assert_eq!(viewer.handle_key(Key::Backspace), InputOutcome::Redraw);
        assert_eq!(viewer.cursor(), 2048);

        // Hunk target jump ("h1" -> hunk #1 at 4)
        assert_eq!(viewer.handle_key(Key::Ctrl('u')), InputOutcome::Redraw);
        assert_eq!(viewer.cursor(), origin_cursor);
        type_chars(&mut viewer, "h1");
        assert_eq!(viewer.cursor(), 4);
        assert!(strip_ansi(&viewer.render_frame()).contains("H#1 @0x0004 (4)"));

        // Input editing operations and control-char filtering
        assert_eq!(viewer.handle_key(Key::Char('\n')), InputOutcome::Unchanged);
        assert_eq!(viewer.handle_key(Key::Tab), InputOutcome::Unchanged);
        assert_eq!(viewer.handle_key(Key::Home), InputOutcome::Redraw);
        assert_eq!(viewer.handle_key(Key::Left), InputOutcome::Unchanged);
        assert_eq!(viewer.handle_key(Key::Delete), InputOutcome::Redraw); // "1" -> hex 0x1
        assert_eq!(viewer.cursor(), 1);
        assert_eq!(viewer.handle_key(Key::End), InputOutcome::Redraw);
        assert_eq!(viewer.handle_key(Key::Right), InputOutcome::Unchanged);
        assert_eq!(viewer.handle_key(Key::Left), InputOutcome::Redraw);
        assert_eq!(viewer.handle_key(Key::Right), InputOutcome::Redraw);

        // Escape cancels and restores origin cursor and scroll
        assert_eq!(viewer.handle_key(Key::Escape), InputOutcome::Redraw);
        assert!(matches!(viewer.overlay(), Overlay::None));
        assert_eq!(viewer.cursor(), origin_cursor);
        assert_eq!(viewer.scroll_row(), origin_scroll);

        // Decimal target opened via Ctrl+G and confirmed with Enter keeps the jumped offset
        assert_eq!(viewer.handle_key(Key::Ctrl('g')), InputOutcome::Redraw);
        type_chars(&mut viewer, "=100");
        assert_eq!(viewer.cursor(), 100);
        assert_eq!(viewer.handle_key(Key::Enter), InputOutcome::Redraw);
        assert!(matches!(viewer.overlay(), Overlay::None));
        assert_eq!(viewer.cursor(), 100);

        // Percentage target confirmed with Enter
        assert_eq!(viewer.handle_key(Key::Char(':')), InputOutcome::Redraw);
        type_chars(&mut viewer, "100%");
        assert_eq!(viewer.cursor(), 4095);
        assert_eq!(viewer.handle_key(Key::Enter), InputOutcome::Redraw);
        assert_eq!(viewer.cursor(), 4095);

        // Confirm on invalid input closes and restores origin
        assert_eq!(viewer.handle_key(Key::Char(':')), InputOutcome::Redraw);
        type_chars(&mut viewer, "nope");
        assert_eq!(viewer.handle_key(Key::Enter), InputOutcome::Redraw);
        assert!(matches!(viewer.overlay(), Overlay::None));
        assert_eq!(viewer.cursor(), 4095);

        // Empty file clamps safely and exact frame dimensions hold across all sizes
        let empty = DiffReport::compute(
            FileData::from_bytes("a.bin", Vec::new()),
            FileData::from_bytes("b.bin", Vec::new()),
        );
        let mut empty_viewer = Viewer::new(empty, 80, 24);
        assert_eq!(
            empty_viewer.handle_key(Key::Char(':')),
            InputOutcome::Redraw
        );
        type_chars(&mut empty_viewer, "0xFF");
        assert_eq!(empty_viewer.cursor(), 0);
        assert!(strip_ansi(&empty_viewer.render_frame()).contains("@0x0000 (0)"));

        type_chars(&mut empty_viewer, "0123456789abcdef0123456789");
        for &(w, h) in &[(1, 1), (4, 2), (12, 4), (40, 6), (80, 24), (170, 36)] {
            empty_viewer.resize(w, h);
            let frame = empty_viewer.render_frame();
            let lines: Vec<&str> = frame.split('\n').collect();
            assert_eq!(lines.len(), h, "goto height mismatch at {w}x{h}");
            for (idx, line) in lines.iter().enumerate() {
                assert_eq!(
                    strip_ansi(line).chars().count(),
                    w,
                    "goto width mismatch on line {idx} at {w}x{h}"
                );
            }
        }
    }

    #[test]
    fn endianness_toggle_updates_inspector_decoding_badge_click_and_wide_bit_diff() {
        let left = vec![0x01, 0x02, 0x03, 0x04, 0xAA, 0xBB, 0xCC, 0xDD];
        let right = vec![0x11, 0x22, 0x33, 0x44, 0xAA, 0xBB, 0xCC, 0xDD];
        let report = DiffReport::compute(
            FileData::from_bytes("a.bin", left),
            FileData::from_bytes("b.bin", right),
        );

        let mut viewer = Viewer::new(report, 160, 24);
        assert_eq!(viewer.cursor(), 0);
        assert_eq!(viewer.endianness(), Endianness::Little);

        // Little-endian decoded values at offset 0:
        // u16le: 0x0201 (513) -> 0x2211 (8721)
        // u32le: 0x04030201 (67305985) -> 0x44332211 (1144201745)
        let le_plain = strip_ansi(&viewer.render_frame());
        assert!(le_plain.contains("[LE]"));
        assert!(le_plain.contains("u16le:513→8721"));
        assert!(le_plain.contains("u32le:67305985→1144201745"));
        // Wide terminal (>=156) displays visual 8-bit diff indicator for L != R (0x01 ^ 0x11 = 0x10 -> 1 bit)
        assert!(le_plain.contains("Δ ···●····"));

        // Toggle via 'e' -> Big-endian:
        // u16be: 0x0102 (258) -> 0x1122 (4386)
        // u32be: 0x01020304 (16909060) -> 0x11223344 (287454020)
        assert_eq!(viewer.handle_key(Key::Char('e')), InputOutcome::Redraw);
        assert_eq!(viewer.endianness(), Endianness::Big);
        let be_plain = strip_ansi(&viewer.render_frame());
        assert!(be_plain.contains("[BE]"));
        assert!(be_plain.contains("u16be:258→4386"));
        assert!(be_plain.contains("u32be:16909060→287454020"));
        assert!(!be_plain.contains("u16le:"));
        assert!(!be_plain.contains("u32le:"));

        // Verify [BE] badge rendered at exact hit-test coordinates and clicking toggles it
        let layout = *viewer.layout();
        let badge = layout.inspector.endian_badge;
        assert!(!badge.is_empty(), "endian badge visible");
        let insp_top = be_plain.lines().nth(badge.y).unwrap();
        let rendered_badge: String = insp_top.chars().skip(badge.x).take(badge.w).collect();
        assert_eq!(rendered_badge, "[BE]");

        // Clicking outside badge on inspector border does not toggle
        assert_eq!(
            click_at(&mut viewer, badge.x - 1, badge.y),
            InputOutcome::Unchanged
        );
        assert_eq!(
            click_at(&mut viewer, badge.right(), badge.y),
            InputOutcome::Unchanged
        );
        assert_eq!(viewer.endianness(), Endianness::Big);

        // Clicking inside badge toggles back to LE
        assert_eq!(
            click_at(&mut viewer, badge.x + 1, badge.y),
            InputOutcome::Redraw
        );
        assert_eq!(viewer.endianness(), Endianness::Little);
        assert!(strip_ansi(&viewer.render_frame()).contains("[LE]"));

        // Wide terminal on equal byte (offset 4) shows signed i16 preview and remains centered
        for _ in 0..4 {
            assert_eq!(viewer.handle_key(Key::Right), InputOutcome::Redraw);
        }
        let eq_plain = strip_ansi(&viewer.render_frame());
        assert!(eq_plain.contains("i16le:"));
        let lines: Vec<&str> = eq_plain.lines().collect();
        let body = lines[lines.len() - 3];
        let inner = body
            .strip_prefix('│')
            .and_then(|s| s.strip_suffix('│'))
            .unwrap();
        let lp = inner.chars().take_while(|&c| c == ' ').count();
        let rp = inner.chars().rev().take_while(|&c| c == ' ').count();
        assert!(lp > 0 && rp > 0 && lp.abs_diff(rp) <= 1);
    }

    #[test]
    fn help_modal_renders_dismisses_on_key_or_click_suppresses_scroll_and_keeps_dimensions() {
        let mut viewer = Viewer::new(sample_report(), 120, 32);
        assert!(matches!(viewer.overlay(), Overlay::None));

        assert_eq!(viewer.handle_key(Key::Char('?')), InputOutcome::Redraw);
        assert!(matches!(viewer.overlay(), Overlay::Help));

        for &(w, h) in &[(80, 24), (120, 32), (170, 36)] {
            viewer.resize(w, h);
            let plain = strip_ansi(&viewer.render_frame());
            assert!(plain.contains("BINDELTA · KEYBINDINGS & LEGEND"));
            assert!(plain.contains(":  Ctrl+G"));
            assert!(plain.contains("/  Ctrl+F"));
            assert!(plain.contains("Swap left/right panes"));
            assert!(plain.contains("Toggle endianness"));
            assert!(plain.contains("Toggle diff-only"));
            assert!(plain.contains("MOD"));
            assert!(plain.contains("STR"));
            assert!(plain.contains("ADD"));
            assert!(plain.contains("DEL"));
            assert!(plain.contains("ACTIVE MATCH"));
            assert!(plain.contains("MATCH"));
            assert!(plain.contains("CURSOR"));
            assert!(plain.contains("Press ? or Esc or click to close"));
        }

        // Scroll wheel and unrelated keys are suppressed while Help is open.
        let cursor_before = viewer.cursor();
        let scroll_before = viewer.scroll_row();
        assert_eq!(
            viewer.handle_mouse(MouseEvent::ScrollDown { col: 10, row: 10 }),
            InputOutcome::Unchanged
        );
        assert_eq!(
            viewer.handle_mouse(MouseEvent::ScrollUp { col: 10, row: 10 }),
            InputOutcome::Unchanged
        );
        for ignored in [
            Key::Down,
            Key::Char('j'),
            Key::Char('s'),
            Key::Char('e'),
            Key::Char('d'),
            Key::Char('/'),
            Key::Char(':'),
        ] {
            assert_eq!(viewer.handle_key(ignored), InputOutcome::Unchanged);
        }
        assert!(matches!(viewer.overlay(), Overlay::Help));
        assert_eq!(viewer.cursor(), cursor_before);
        assert_eq!(viewer.scroll_row(), scroll_before);

        // Clicking anywhere while Help is open dismisses it without moving cursor or swapping.
        let layout = *viewer.layout();
        let (swap_x, swap_y) = layout.gutter.swap_icon.unwrap();
        assert_eq!(click_at(&mut viewer, swap_x, swap_y), InputOutcome::Redraw);
        assert!(matches!(viewer.overlay(), Overlay::None));
        assert_eq!(viewer.cursor(), cursor_before);
        assert!(strip_ansi(&viewer.render_frame()).contains("LEFT · a.bin"));

        // Every Help dismissal key closes Help and returns Redraw.
        for dismiss_key in [
            Key::Escape,
            Key::Enter,
            Key::Char('?'),
            Key::Char('q'),
            Key::Char('Q'),
            Key::Char(' '),
        ] {
            assert_eq!(viewer.handle_key(Key::Char('?')), InputOutcome::Redraw);
            assert!(matches!(viewer.overlay(), Overlay::Help));
            assert_eq!(viewer.handle_key(dismiss_key), InputOutcome::Redraw);
            assert!(matches!(viewer.overlay(), Overlay::None));
        }

        // Exact frame dimensions across tiny-to-wide viewports while Help is open.
        assert_eq!(viewer.handle_key(Key::Char('?')), InputOutcome::Redraw);
        for &(w, h) in &[
            (1, 1),
            (3, 3),
            (4, 2),
            (10, 5),
            (40, 6),
            (60, 14),
            (80, 24),
            (120, 32),
            (170, 36),
        ] {
            viewer.resize(w, h);
            let frame = viewer.render_frame();
            let lines: Vec<&str> = frame.split('\n').collect();
            assert_eq!(lines.len(), h, "help modal height mismatch at {w}x{h}");
            for (idx, line) in lines.iter().enumerate() {
                assert_eq!(
                    strip_ansi(line).chars().count(),
                    w,
                    "help modal width mismatch on line {idx} at {w}x{h}"
                );
            }
        }
    }

    #[test]
    fn modal_precedence_escape_chain_ctrl_c_and_overlay_switching() {
        let mut left = vec![0x20u8; 256];
        left[0..2].copy_from_slice(&[0x99, 0x88]);
        let mut right = left.clone();
        left[16..20].copy_from_slice(b"mark");
        right[128..132].copy_from_slice(b"mark");

        let report = DiffReport::compute(
            FileData::from_bytes("a.bin", left),
            FileData::from_bytes("b.bin", right),
        );
        let mut viewer = Viewer::new(report, 120, 24);

        // Commit an active search for "mark".
        assert_eq!(viewer.handle_key(Key::Char('/')), InputOutcome::Redraw);
        type_chars(&mut viewer, "mark");
        assert_eq!(viewer.handle_key(Key::Enter), InputOutcome::Redraw);
        assert!(viewer.search().active);
        assert_eq!(viewer.cursor(), 16);

        // Help over committed search: Esc closes Help -> Esc clears search -> Esc exits.
        assert_eq!(viewer.handle_key(Key::Char('?')), InputOutcome::Redraw);
        assert!(matches!(viewer.overlay(), Overlay::Help));
        assert_eq!(viewer.handle_key(Key::Escape), InputOutcome::Redraw);
        assert!(matches!(viewer.overlay(), Overlay::None));
        assert!(viewer.search().active);
        assert_eq!(viewer.handle_key(Key::Escape), InputOutcome::Redraw);
        assert!(!viewer.search().active);
        assert_eq!(viewer.handle_key(Key::Escape), InputOutcome::Exit);

        // Goto over committed search: Esc cancels Goto & restores cursor, preserving committed search.
        assert_eq!(viewer.handle_key(Key::Char('/')), InputOutcome::Redraw);
        type_chars(&mut viewer, "mark");
        assert_eq!(viewer.handle_key(Key::Enter), InputOutcome::Redraw);
        assert_eq!(viewer.cursor(), 16);
        assert_eq!(viewer.handle_key(Key::Char(':')), InputOutcome::Redraw);
        type_chars(&mut viewer, "=200");
        assert_eq!(viewer.cursor(), 200);
        assert_eq!(viewer.handle_key(Key::Escape), InputOutcome::Redraw);
        assert!(matches!(viewer.overlay(), Overlay::None));
        assert_eq!(viewer.cursor(), 16);
        assert!(viewer.search().active);

        // Ctrl+C exits immediately from every overlay state.
        assert_eq!(viewer.handle_key(Key::Ctrl('c')), InputOutcome::Exit);
        assert_eq!(viewer.handle_key(Key::Char('?')), InputOutcome::Redraw);
        assert_eq!(viewer.handle_key(Key::Ctrl('c')), InputOutcome::Exit);
        assert_eq!(viewer.handle_key(Key::Ctrl('C')), InputOutcome::Exit);
        assert_eq!(viewer.handle_key(Key::Escape), InputOutcome::Redraw);

        assert_eq!(viewer.handle_key(Key::Char(':')), InputOutcome::Redraw);
        assert_eq!(viewer.handle_key(Key::Ctrl('c')), InputOutcome::Exit);
        assert_eq!(viewer.handle_key(Key::Escape), InputOutcome::Redraw);

        assert_eq!(viewer.handle_key(Key::Char('/')), InputOutcome::Redraw);
        assert_eq!(viewer.handle_key(Key::Ctrl('c')), InputOutcome::Exit);
        assert_eq!(viewer.handle_key(Key::Escape), InputOutcome::Redraw);

        // Direct overlay transitions cleanly restore prior transient prompt state.
        assert_eq!(viewer.handle_key(Key::Char('d')), InputOutcome::Redraw);
        assert!(viewer.is_diff_only());
        let origin_cursor = viewer.cursor();

        // Open Goto, preview an equal offset (exiting diff_only), then switch directly to Search:
        // Goto's origin (cursor + diff_only) must be restored before Search captures its origin.
        assert!(viewer.open_goto());
        assert_eq!(viewer.handle_key(Key::Char('0')), InputOutcome::Redraw);
        assert_eq!(viewer.cursor(), 0);
        assert!(!viewer.is_diff_only());
        assert!(viewer.open_search());
        assert!(matches!(viewer.overlay(), Overlay::SearchEdit { .. }));
        assert_eq!(viewer.cursor(), origin_cursor);
        assert!(viewer.is_diff_only());

        // Type a query that jumps to an equal byte, then switch directly to Help:
        // uncommitted Search must be cleared and its origin restored.
        assert_eq!(viewer.handle_key(Key::Ctrl('x')), InputOutcome::Redraw);
        type_chars(&mut viewer, "99 88");
        assert_eq!(viewer.cursor(), 0);
        assert!(!viewer.is_diff_only());
        assert!(viewer.open_help());
        assert!(matches!(viewer.overlay(), Overlay::Help));
        assert!(!viewer.search().active);
        assert_eq!(viewer.cursor(), origin_cursor);
        assert!(viewer.is_diff_only());

        // Switching from Help directly to Goto dismisses Help cleanly.
        assert!(viewer.open_goto());
        assert!(matches!(viewer.overlay(), Overlay::Goto(_)));
    }

    #[test]
    fn spatial_diff_minimap_renders_hotspots_and_supports_click_to_jump() {
        let mut left = vec![0x00u8; 1024];
        let mut right = left.clone();
        // MOD hunk near start, STR hunk near middle, ADD hunk at end.
        right[16] = 0xFF;
        left[500..508].copy_from_slice(b"version1");
        right[500..508].copy_from_slice(b"version2");
        right.extend_from_slice(&[0xAA; 64]);

        let report = DiffReport::compute(
            FileData::from_bytes("l.bin", left),
            FileData::from_bytes("r.bin", right),
        );
        let mut viewer = Viewer::new(report, 120, 24);
        let layout = *viewer.layout();
        let minimap = layout.summary.minimap;
        assert!(!minimap.is_empty(), "minimap visible at 120 cols");
        assert!(minimap.w > 20);

        let summary_y = minimap.y;
        let frame = viewer.render_frame();
        let summary_cells = parse_ansi_cells(frame.split('\n').nth(summary_y).unwrap());
        // Minimap contains color-coded hotspots (e.g. FG_GREEN for ADD at the right end).
        assert_eq!(summary_cells[minimap.right() - 1].ch, '█');
        assert_eq!(summary_cells[minimap.right() - 1].fg, Some(FG_GREEN));

        // Clicking near the middle of the minimap jumps cursor near half the file.
        let mid_col = minimap.x + minimap.w / 2;
        assert_eq!(
            click_at(&mut viewer, mid_col, summary_y),
            InputOutcome::Redraw
        );
        assert!(viewer.cursor() > 400 && viewer.cursor() < 700);

        // Clicking the rightmost cell jumps near EOF.
        assert_eq!(
            click_at(&mut viewer, minimap.right() - 1, summary_y),
            InputOutcome::Redraw
        );
        assert!(viewer.cursor() > 950);
    }

    #[test]
    fn hex_wildcard_search_toggles_mode_highlights_exact_byte_span_and_handles_invalid_hex() {
        let mut left = vec![0x00u8; 64];
        let mut right = vec![0x00u8; 64];
        left[4..8].copy_from_slice(&[0xDE, 0xAD, 0xBE, 0xEF]);
        right[20..24].copy_from_slice(&[0xDE, 0x42, 0xBE, 0xEF]);

        let report = DiffReport::compute(
            FileData::from_bytes("l.bin", left),
            FileData::from_bytes("r.bin", right),
        );
        let mut viewer = Viewer::new(report, 160, 24);
        assert_eq!(viewer.handle_key(Key::Char('/')), InputOutcome::Redraw);
        assert_eq!(viewer.handle_key(Key::Ctrl('x')), InputOutcome::Redraw); // STR -> HEX
        assert!(strip_ansi(&viewer.render_frame()).contains("[HEX]"));

        // Invalid partial hex shows "Invalid hex" without crashing.
        type_chars(&mut viewer, "DE A");
        assert!(strip_ansi(&viewer.render_frame()).contains("Invalid hex"));

        // Wildcard hex pattern "DE ?? BE EF" matches 4 bytes at offset 4 (L) and offset 20 (R).
        assert_eq!(viewer.handle_key(Key::Ctrl('u')), InputOutcome::Redraw);
        type_chars(&mut viewer, "DE ?? BE EF");
        assert_eq!(viewer.cursor(), 4);
        let frame = viewer.render_frame();
        let plain = strip_ansi(&frame);
        assert!(plain.contains("[HEX]"));
        assert!(plain.contains("1/2 (L)"));

        // Match highlight spans exactly 4 bytes (4..8), NOT 11 bytes (query.len()).
        let layout = *viewer.layout();
        let row_y = layout.data_row_y(0);
        let cells = parse_ansi_cells(frame.split('\n').nth(row_y).unwrap());
        let left_pane = layout.left_pane;
        assert_eq!(cells[left_pane.hex_byte_x(5)].bg, Some(BG_MATCH_ACTIVE));
        assert_eq!(cells[left_pane.hex_byte_x(7)].bg, Some(BG_MATCH_ACTIVE));
        assert_ne!(cells[left_pane.hex_byte_x(8)].bg, Some(BG_MATCH_ACTIVE));

        // Next match jumps to right-only match at 20.
        assert_eq!(viewer.handle_key(Key::Down), InputOutcome::Redraw);
        assert_eq!(viewer.cursor(), 20);
        assert!(strip_ansi(&viewer.render_frame()).contains("2/2 (R)"));

        // Clicking [HEX] pill toggles back to [STR].
        let mode_pill = layout
            .search_bar(viewer.search().scope, viewer.search().mode)
            .mode_pill;
        assert_eq!(
            click_at(&mut viewer, mode_pill.x + 1, mode_pill.y),
            InputOutcome::Redraw
        );
        assert!(strip_ansi(&viewer.render_frame()).contains("[STR]"));
    }

    #[test]
    fn diff_only_mode_folds_equal_rows_navigates_and_exits_on_equal_jump() {
        let mut left = vec![0x11u8; 512];
        left[4..6].copy_from_slice(&[0x99, 0x88]);
        let mut right = left.clone();
        // Diffs on row 2 (offset 32) and row 20 (offset 320) at 16B/row.
        right[33] = 0xAA;
        right[322] = 0xBB;

        let report = DiffReport::compute(
            FileData::from_bytes("l.bin", left),
            FileData::from_bytes("r.bin", right),
        );
        let mut viewer = Viewer::new(report, 160, 24);
        assert_eq!(viewer.cursor(), 33);
        assert!(!viewer.is_diff_only());

        assert_eq!(viewer.handle_key(Key::Char('d')), InputOutcome::Redraw);
        assert!(viewer.is_diff_only());
        let plain = strip_ansi(&viewer.render_frame());
        assert!(plain.contains("[DIFF ONLY]"));
        assert!(plain.contains("unchanged row"));
        assert!(plain.contains("0020"));
        assert!(plain.contains("0140"));

        // Moving down one row skips the fold divider straight to row 20 (offset 321), preserving col 1.
        assert_eq!(viewer.handle_key(Key::Down), InputOutcome::Redraw);
        assert_eq!(viewer.cursor(), 321);

        // Moving back up returns to row 2 (offset 33).
        assert_eq!(viewer.handle_key(Key::Up), InputOutcome::Redraw);
        assert_eq!(viewer.cursor(), 33);

        // Clicking a fold divider row is ignored; clicking a byte on diff row 20 selects it.
        let layout = *viewer.layout();
        let left_pane = layout.left_pane;
        let fold0_y = layout.data_row_y(0); // leading fold (rows 0..2)
        let row20_y = layout.data_row_y(3); // fold0, row2, fold(3..20), row20
        assert_eq!(
            click_at(&mut viewer, left_pane.hex_byte_x(0), fold0_y),
            InputOutcome::Unchanged
        );
        assert_eq!(
            click_at(&mut viewer, left_pane.hex_byte_x(2), row20_y),
            InputOutcome::Redraw
        );
        assert_eq!(viewer.cursor(), 322);

        // Jumping to an equal offset via go-to-offset automatically exits diff-only so it's visible.
        assert_eq!(viewer.handle_key(Key::Char(':')), InputOutcome::Redraw);
        type_chars(&mut viewer, "=0");
        assert_eq!(viewer.handle_key(Key::Enter), InputOutcome::Redraw);
        assert_eq!(viewer.cursor(), 0);
        assert!(!viewer.is_diff_only());

        // Identical files in diff-only mode render the friendly placeholder without panicking.
        let same = DiffReport::compute(
            FileData::from_bytes("a.bin", vec![1; 64]),
            FileData::from_bytes("b.bin", vec![1; 64]),
        );
        let mut same_viewer = Viewer::new(same, 120, 24);
        assert_eq!(same_viewer.handle_key(Key::Char('d')), InputOutcome::Redraw);
        assert!(strip_ansi(&same_viewer.render_frame()).contains("<no differences (d for full)>"));

        // Regression 1: canceling Goto or Search after live-previewing an equal offset restores diff_only.
        assert_eq!(viewer.handle_key(Key::Char('d')), InputOutcome::Redraw);
        assert!(viewer.is_diff_only());
        let orig_cursor = viewer.cursor();
        assert_eq!(viewer.handle_key(Key::Char(':')), InputOutcome::Redraw);
        assert_eq!(viewer.handle_key(Key::Char('0')), InputOutcome::Redraw); // equal offset -> live preview exits diff_only
        assert!(!viewer.is_diff_only());
        assert_eq!(viewer.handle_key(Key::Escape), InputOutcome::Redraw);
        assert!(viewer.is_diff_only());
        assert_eq!(viewer.cursor(), orig_cursor);

        assert_eq!(viewer.handle_key(Key::Char('/')), InputOutcome::Redraw);
        assert_eq!(viewer.handle_key(Key::Ctrl('x')), InputOutcome::Redraw); // HEX
        type_chars(&mut viewer, "99 88");
        assert_eq!(viewer.cursor(), 4);
        assert!(!viewer.is_diff_only()); // matched equal bytes at offset 4
        assert_eq!(viewer.handle_key(Key::Escape), InputOutcome::Redraw);
        assert!(viewer.is_diff_only());
        assert_eq!(viewer.cursor(), orig_cursor);

        // Regression 2: resizing stride 16 -> 8 in diff_only snaps cursor out of folded row.
        let l2 = vec![0x00u8; 64];
        let mut r2 = l2.clone();
        r2[12] = 0xFF; // in row 0 at stride 16, row 1 at stride 8 (row 0 becomes folded!)
        let mut v2 = Viewer::new(
            DiffReport::compute(
                FileData::from_bytes("a.bin", l2),
                FileData::from_bytes("b.bin", r2),
            ),
            160,
            24,
        );
        assert_eq!(v2.handle_key(Key::Char('d')), InputOutcome::Redraw);
        assert_eq!(v2.handle_key(Key::Home), InputOutcome::Redraw);
        assert_eq!(v2.cursor(), 0);
        assert!(v2.resize(80, 24)); // stride 16 -> 8; row 0 (0..8) is now folded
        assert_eq!(v2.cursor() / 8, 1); // snapped onto visible diff row 1

        // Regression 3: NextMatch / PrevMatch work from diff_only even on identical files.
        let mut same_search = Viewer::new(
            DiffReport::compute(
                FileData::from_bytes("a.bin", b"hello world hello".to_vec()),
                FileData::from_bytes("b.bin", b"hello world hello".to_vec()),
            ),
            120,
            24,
        );
        assert_eq!(same_search.handle_key(Key::Char('/')), InputOutcome::Redraw);
        type_chars(&mut same_search, "hello");
        assert_eq!(same_search.handle_key(Key::Enter), InputOutcome::Redraw);
        assert_eq!(same_search.handle_key(Key::Char('d')), InputOutcome::Redraw);
        assert!(same_search.is_diff_only());
        assert_eq!(same_search.handle_key(Key::Char(']')), InputOutcome::Redraw);
        assert_eq!(same_search.cursor(), 12);
        assert!(!same_search.is_diff_only());
    }

    #[test]
    fn chrome_geometry_matches_rendered_frame_across_narrow_standard_and_wide_viewports() {
        let mut left = vec![0x41u8; 512];
        let mut right = vec![0x41u8; 544];
        right[8] = 0xAA;
        left[240..248].copy_from_slice(b"version1");
        right[240..248].copy_from_slice(b"version2");
        right[512..544].fill(0xEE);

        let report = DiffReport::compute(
            FileData::from_bytes("left_fw.bin", left),
            FileData::from_bytes("right_fw.bin", right),
        );

        // Cover: badge-omitted (24), exact compact-badge threshold (28), minimap-omitted (38),
        // narrow 8B/row (60), tight 8B/row (80), wide-summary-sep threshold (96),
        // comfy 8B/row + wide gutter (120), tight 16B/row (148), comfy 16B/row (170).
        for &(w, h) in &[
            (24, 24),
            (28, 24),
            (38, 24),
            (60, 24),
            (80, 24),
            (96, 24),
            (120, 28),
            (148, 30),
            (170, 32),
        ] {
            let mut viewer = Viewer::new(report.clone(), w, h);
            let layout = *viewer.layout();
            let plain = strip_ansi(&viewer.render_frame());
            let grid: Vec<Vec<char>> = plain.lines().map(|l| l.chars().collect()).collect();

            // 1. Summary minimap bar alignment & edge clicks.
            let minimap = layout.summary.minimap;
            if !minimap.is_empty() {
                for (i, &ch) in grid[minimap.y][minimap.x..minimap.right()]
                    .iter()
                    .enumerate()
                {
                    let x = minimap.x + i;
                    assert!(
                        matches!(ch, '█' | '░'),
                        "expected minimap cell at ({x}, {}) for {w}x{h}, got {ch:?}",
                        minimap.y,
                    );
                }
                assert_eq!(grid[minimap.y][minimap.x - 1], ' ');
                assert_eq!(grid[minimap.y][minimap.right()], ' ');

                let cursor_before = viewer.cursor();
                assert!(!viewer.click(minimap.x - 1, minimap.y));
                assert!(!viewer.click(minimap.right(), minimap.y));
                assert_eq!(viewer.cursor(), cursor_before);

                assert!(viewer.click(minimap.right() - 1, minimap.y));
                assert!(viewer.cursor() > 400);
                assert!(viewer.click(minimap.x, minimap.y));
                assert!(viewer.cursor() < 100);
            } else if !layout.summary.inner.is_empty() {
                let body: String = grid[layout.summary.inner.y].iter().collect();
                assert!(
                    !body.contains('█') && !body.contains('░'),
                    "unexpected minimap glyph when minimap rect is empty at {w}x{h}: {body:?}"
                );
                let cursor_before = viewer.cursor();
                for x in layout.summary.inner.x..layout.summary.inner.right() {
                    assert!(!viewer.click(x, layout.summary.inner.y));
                }
                assert_eq!(viewer.cursor(), cursor_before);
            }

            // 2. Inspector endianness badge alignment & edge clicks.
            let badge = layout.inspector.endian_badge;
            if !badge.is_empty() {
                let rendered: String = grid[badge.y][badge.x..badge.right()].iter().collect();
                assert_eq!(
                    rendered,
                    render::endian_badge(viewer.endianness()),
                    "at {w}x{h}"
                );

                let before = viewer.endianness();
                assert!(!viewer.click(badge.x - 1, badge.y));
                assert!(!viewer.click(badge.right(), badge.y));
                assert_eq!(viewer.endianness(), before);

                assert!(viewer.click(badge.x, badge.y));
                assert_eq!(viewer.endianness(), before.toggle());
                assert!(viewer.click(badge.right() - 1, badge.y));
                assert_eq!(viewer.endianness(), before);
            } else if !layout.inspector.outer.is_empty() {
                let top: String = grid[layout.inspector.outer.y].iter().collect();
                assert!(!top.contains("[LE]") && !top.contains("[BE]"), "at {w}x{h}");
                let before = viewer.endianness();
                for x in 0..w {
                    assert!(!viewer.click(x, layout.inspector.outer.y));
                }
                assert_eq!(viewer.endianness(), before);
            }

            // 3. Swap control alignment & hit box.
            if let Some((sx, sy)) = layout.gutter.swap_icon {
                assert_eq!(grid[sy][sx], '⇄', "swap icon mismatch at {w}x{h}");
                let hit = layout.gutter.swap_hit;
                assert!(hit.contains(sx, sy));
                assert!(!viewer.click(hit.x.saturating_sub(1), sy));
                assert!(!viewer.click(hit.right(), sy));
                assert!(!viewer.click(sx, sy + 1));

                for hx in hit.x..hit.right() {
                    assert!(
                        viewer.click(hx, hit.y),
                        "swap hit failed at ({hx}, {})",
                        hit.y
                    );
                }
                // Restore original side order when swap_hit width is odd.
                if hit.w % 2 == 1 {
                    assert!(viewer.swap_sides());
                }
            }

            // 4. Dual-pane header & data row Y alignment.
            for pane in [layout.left_pane, layout.right_pane] {
                if pane.inner.is_empty() {
                    continue;
                }
                if pane.hex_x + 2 <= pane.inner.right() {
                    let hdr: String = grid[pane.header_y()][pane.hex_x..pane.hex_x + 2]
                        .iter()
                        .collect();
                    assert_eq!(hdr, "00", "hex header alignment mismatch at {w}x{h}");
                }
                if pane.ascii_x + 5 <= pane.inner.right() {
                    let asc: String = grid[pane.header_y()][pane.ascii_x..pane.ascii_x + 5]
                        .iter()
                        .collect();
                    assert_eq!(asc, "ASCII", "ASCII header alignment mismatch at {w}x{h}");
                }
                if !pane.data_rows.is_empty() {
                    assert_eq!(pane.data_rows.y, layout.data_row_y(0));
                }
            }
        }
    }

    #[test]
    fn collapsed_cards_and_borderless_panes_disable_hidden_chrome_hit_targets() {
        let report = sample_report();

        // Short viewport (80x6): both summary and inspector cards collapsed.
        let mut short = Viewer::new(report.clone(), 80, 6);
        let short_layout = *short.layout();
        assert!(short_layout.summary.outer.is_empty());
        assert!(short_layout.summary.minimap.is_empty());
        assert!(short_layout.inspector.outer.is_empty());
        assert!(short_layout.inspector.endian_badge.is_empty());
        assert_eq!(short_layout.left_pane.outer.y, 0);
        // Clicking row 0 on pane border does not trigger minimap or endian toggle;
        // clicking the gutter `⇄` on row 0 still swaps.
        let endian_before = short.endianness();
        assert!(!short.click(5, 0));
        assert!(!short.click(75, 4));
        assert_eq!(short.endianness(), endian_before);
        let (sx, sy) = short_layout.gutter.swap_icon.expect("swap visible on 80x6");
        assert_eq!(sy, 0);
        assert!(short.click(sx, sy));
        assert!(strip_ansi(&short.render_frame()).contains("LEFT · b.bin"));

        // Mid-height viewport (80x11): summary collapsed, inspector visible with clickable badge.
        let mut mid = Viewer::new(report.clone(), 80, 11);
        let mid_layout = *mid.layout();
        assert!(mid_layout.summary.outer.is_empty());
        assert!(mid_layout.summary.minimap.is_empty());
        assert!(!mid_layout.inspector.outer.is_empty());
        let badge = mid_layout.inspector.endian_badge;
        assert!(!badge.is_empty());
        let mid_plain = strip_ansi(&mid.render_frame());
        let insp_line: Vec<char> = mid_plain.lines().nth(badge.y).unwrap().chars().collect();
        let rendered_badge: String = insp_line[badge.x..badge.right()].iter().collect();
        assert_eq!(rendered_badge, "[LE]");
        assert!(mid.click(badge.x, badge.y));
        assert_eq!(mid.endianness(), Endianness::Big);

        // Ultra-narrow viewport (8x24): panes have width 3 (< 4), so no borders, swap control,
        // or clickable byte columns exist; at 6x24, pane interiors collapse completely.
        for w in [8usize, 6] {
            let mut tiny = Viewer::new(report.clone(), w, 24);
            let tiny_layout = *tiny.layout();
            assert!(tiny_layout.summary.minimap.is_empty());
            assert!(tiny_layout.inspector.endian_badge.is_empty());
            assert!(tiny_layout.gutter.swap_icon.is_none());
            assert!(tiny_layout.gutter.swap_hit.is_empty());
            if w == 6 {
                assert!(tiny_layout.left_pane.data_rows.is_empty());
            }
            for y in 0..24 {
                for x in 0..w {
                    assert!(!tiny.click(x, y));
                }
            }
        }
    }

    #[test]
    fn search_bar_pills_align_with_rendered_frames_and_clicks_across_widths_scopes_and_modes() {
        let mut left = vec![0x20u8; 128];
        let mut right = vec![0x20u8; 128];
        left[4..8].copy_from_slice(b"test");
        right[32..36].copy_from_slice(b"test");
        let report = DiffReport::compute(
            FileData::from_bytes("a.bin", left),
            FileData::from_bytes("b.bin", right),
        );

        // Test clipped narrow widths (10, 15, 19), standard (80), and wide (160).
        for &w in &[10usize, 15, 19, 80, 160] {
            for committed in [false, true] {
                let mut viewer = Viewer::new(report.clone(), w, 24);
                assert_eq!(viewer.handle_key(Key::Char('/')), InputOutcome::Redraw);
                type_chars(&mut viewer, "test");
                if committed {
                    assert_eq!(viewer.handle_key(Key::Enter), InputOutcome::Redraw);
                }

                // Cycle through all 3 scopes (BOTH=6, LEFT=6, RIGHT=7) and both modes (STR/HEX).
                for _ in 0..3 {
                    for _ in 0..2 {
                        let scope = viewer.search().scope;
                        let mode = viewer.search().mode;
                        let layout = *viewer.layout();
                        let bar = layout.search_bar(scope, mode);
                        let status_line: Vec<char> = strip_ansi(&viewer.render_frame())
                            .lines()
                            .nth(layout.status.y)
                            .unwrap()
                            .chars()
                            .collect();

                        // Verify brand pill matches rendered text.
                        let expected_brand: String = " FIND ".chars().take(bar.brand.w).collect();
                        let rendered_brand: String =
                            status_line[bar.brand.x..bar.brand.right()].iter().collect();
                        assert_eq!(
                            rendered_brand, expected_brand,
                            "width={w} committed={committed}"
                        );

                        // Verify scope pill matches rendered text and boundary clicks.
                        let full_scope = format!("[{}]", scope.label());
                        if !bar.scope_pill.is_empty() {
                            let expected_scope: String =
                                full_scope.chars().take(bar.scope_pill.w).collect();
                            let rendered_scope: String = status_line
                                [bar.scope_pill.x..bar.scope_pill.right()]
                                .iter()
                                .collect();
                            assert_eq!(
                                rendered_scope, expected_scope,
                                "width={w} committed={committed} scope={scope:?}"
                            );
                            // Gap before scope pill does not toggle.
                            assert!(!viewer.click(bar.scope_pill.x - 1, bar.scope_pill.y));
                            assert_eq!(viewer.search().scope, scope);
                            // Clicking inside scope pill cycles scope; cycle back to continue.
                            assert!(viewer.click(bar.scope_pill.right() - 1, bar.scope_pill.y));
                            assert_eq!(viewer.search().scope, scope.next());
                            assert!(viewer.click(bar.scope_pill.x, bar.scope_pill.y));
                            assert!(viewer.click(bar.scope_pill.x, bar.scope_pill.y));
                            assert_eq!(viewer.search().scope, scope);
                        }

                        // Verify mode pill matches rendered text and boundary clicks.
                        let full_mode = format!("[{}]", mode.label());
                        if !bar.mode_pill.is_empty() {
                            let expected_mode: String =
                                full_mode.chars().take(bar.mode_pill.w).collect();
                            let rendered_mode: String = status_line
                                [bar.mode_pill.x..bar.mode_pill.right()]
                                .iter()
                                .collect();
                            assert_eq!(
                                rendered_mode, expected_mode,
                                "width={w} committed={committed} scope={scope:?} mode={mode:?}"
                            );
                            // Space before mode pill does not toggle mode.
                            assert!(!viewer.click(bar.mode_pill.x - 1, bar.mode_pill.y));
                            assert_eq!(viewer.search().mode, mode);
                            // Space after mode pill (when in bounds) does not toggle mode.
                            if bar.mode_pill.right() < w {
                                assert!(!viewer.click(bar.mode_pill.right(), bar.mode_pill.y));
                                assert_eq!(viewer.search().mode, mode);
                            }
                            // Clicking right edge of mode pill toggles mode.
                            assert!(viewer.click(bar.mode_pill.right() - 1, bar.mode_pill.y));
                            assert_eq!(viewer.search().mode, mode.toggle());
                        } else {
                            // Mode pill clipped off-screen: toggle via key only when editing.
                            if !committed {
                                assert_eq!(viewer.handle_key(Key::Ctrl('x')), InputOutcome::Redraw);
                            }
                        }
                    }

                    // Advance scope for next outer iteration.
                    let bar = viewer
                        .layout()
                        .search_bar(viewer.search().scope, viewer.search().mode);
                    if !bar.scope_pill.is_empty() {
                        assert!(viewer.click(bar.scope_pill.x, bar.scope_pill.y));
                    }
                }

                // Opening Goto while search is committed suppresses search pill clicks.
                if committed && w >= 80 {
                    let scope_before = viewer.search().scope;
                    let mode_before = viewer.search().mode;
                    let bar = viewer.layout().search_bar(scope_before, mode_before);
                    assert_eq!(viewer.handle_key(Key::Char(':')), InputOutcome::Redraw);
                    assert!(!viewer.click(bar.scope_pill.x, bar.scope_pill.y));
                    assert!(!viewer.click(bar.mode_pill.x, bar.mode_pill.y));
                    assert_eq!(viewer.search().scope, scope_before);
                    assert_eq!(viewer.search().mode, mode_before);
                }
            }
        }
    }

    #[test]
    fn cached_layout_refreshes_on_resize_and_swap_while_render_frame_stays_pure() {
        let left = vec![0x10u8; 64];
        let mut right = vec![0x10u8; 96];
        right[4] = 0xFF;
        let report = DiffReport::compute(
            FileData::from_bytes("short.bin", left),
            FileData::from_bytes("long.bin", right),
        );

        let mut viewer = Viewer::new(report, 80, 24);
        assert_eq!(
            *viewer.layout(),
            Layout::compute(viewer.diff(), 80, 24),
            "initial cached layout matches compute()"
        );
        assert_eq!(viewer.layout().stride, 8);

        // render_frame(&self) is pure and repeatable without mutating state.
        let f1 = viewer.render_frame();
        let f2 = viewer.render_frame();
        assert_eq!(f1, f2);

        // Resize refreshes cached layout (stride 8 -> 16, wide gutter, inspector flags).
        assert!(viewer.resize(160, 32));
        assert_eq!(
            *viewer.layout(),
            Layout::compute(viewer.diff(), 160, 32),
            "cached layout refreshed after resize"
        );
        assert_eq!(viewer.layout().stride, 16);

        // Swap refreshes cached layout alongside swapped diff report.
        assert!(viewer.swap_sides());
        assert_eq!(
            *viewer.layout(),
            Layout::compute(viewer.diff(), 160, 32),
            "cached layout refreshed after swap"
        );
    }

    #[test]
    fn render_frame_into_reuses_caller_buffer_and_matches_render_frame() {
        let left = vec![0x41; 256];
        let mut right = left.clone();
        right[4] = 0x42;
        right[64] = 0x43;
        let report = DiffReport::compute(
            FileData::from_bytes("a.bin", left),
            FileData::from_bytes("b.bin", right),
        );
        let mut viewer = Viewer::new(report.clone(), 120, 32);

        let mut buf = String::from("stale previous frame data");
        viewer.render_frame_into(&mut buf);
        assert_eq!(buf, viewer.render_frame());

        let cap = buf.capacity();
        let ptr = buf.as_ptr();
        assert!(cap > 0);

        // Subsequent renders at the same viewport reuse the buffer without reallocating.
        assert_eq!(viewer.handle_key(Key::Right), InputOutcome::Redraw);
        viewer.render_frame_into(&mut buf);
        assert_eq!(buf, viewer.render_frame());
        assert_eq!(buf.capacity(), cap);
        assert_eq!(buf.as_ptr(), ptr);

        assert_eq!(viewer.handle_key(Key::Char('?')), InputOutcome::Redraw);
        viewer.render_frame_into(&mut buf);
        assert_eq!(buf, viewer.render_frame());
        assert_eq!(buf.capacity(), cap);
        assert_eq!(buf.as_ptr(), ptr);

        // Zero-sized viewport clears the buffer while preserving its capacity.
        let empty_viewport = Viewer::new(report, 0, 0);
        empty_viewport.render_frame_into(&mut buf);
        assert!(buf.is_empty());
        assert_eq!(buf, empty_viewport.render_frame());
        assert_eq!(buf.capacity(), cap);
        assert_eq!(buf.as_ptr(), ptr);
    }

    #[test]
    fn shared_prompts_handle_multibyte_utf8_editing_and_narrow_scrolling() {
        let left = vec![0x20u8; 256];
        let mut right = left.clone();
        let needle = "café→π";
        right[128..128 + needle.len()].copy_from_slice(needle.as_bytes());
        right[4] = 0xAA;

        let report = DiffReport::compute(
            FileData::from_bytes("a.bin", left),
            FileData::from_bytes("b.bin", right),
        );
        let mut viewer = Viewer::new(report, 80, 24);
        assert_eq!(viewer.cursor(), 4);

        // Multi-byte UTF-8 insert, left/right, mid-string insert, delete, backspace, home/end in Search.
        assert_eq!(viewer.handle_key(Key::Char('/')), InputOutcome::Redraw);
        type_chars(&mut viewer, "caf→π");
        // Move left twice past 'π' and '→', insert 'é' -> "café→π" matches at offset 128.
        assert_eq!(viewer.handle_key(Key::Left), InputOutcome::Redraw);
        assert_eq!(viewer.handle_key(Key::Left), InputOutcome::Redraw);
        assert_eq!(viewer.handle_key(Key::Char('é')), InputOutcome::Redraw);
        assert_eq!(viewer.search().query(), "café→π");
        assert_eq!(viewer.cursor(), 128);

        // Delete '→', undo by re-inserting, then Home + Delete + insert 'c', End + Backspace + 'π'.
        assert_eq!(viewer.handle_key(Key::Delete), InputOutcome::Redraw);
        assert_eq!(viewer.search().query(), "caféπ");
        assert_eq!(viewer.handle_key(Key::Char('→')), InputOutcome::Redraw);
        assert_eq!(viewer.handle_key(Key::Home), InputOutcome::Redraw);
        assert_eq!(viewer.handle_key(Key::Left), InputOutcome::Unchanged);
        assert_eq!(viewer.handle_key(Key::Delete), InputOutcome::Redraw);
        assert_eq!(viewer.handle_key(Key::Char('c')), InputOutcome::Redraw);
        assert_eq!(viewer.handle_key(Key::End), InputOutcome::Redraw);
        assert_eq!(viewer.handle_key(Key::Right), InputOutcome::Unchanged);
        assert_eq!(viewer.handle_key(Key::Backspace), InputOutcome::Redraw);
        assert_eq!(viewer.handle_key(Key::Char('π')), InputOutcome::Redraw);
        assert_eq!(viewer.search().query(), "café→π");
        assert_eq!(viewer.cursor(), 128);

        // Long query scrolls horizontally as cursor moves between End and Home in Search edit bar,
        // and renders a visible cursor cell with FG_SKY background.
        assert_eq!(viewer.handle_key(Key::Ctrl('u')), InputOutcome::Redraw);
        assert_eq!(viewer.handle_key(Key::Ctrl('u')), InputOutcome::Unchanged);
        viewer.resize(44, 24);
        type_chars(&mut viewer, "START_0123456789_MIDDLE_END");
        let end_frame = viewer.render_frame();
        let end_raw = end_frame.lines().last().unwrap();
        let end_line = strip_ansi(end_raw);
        assert!(end_line.contains("END"));
        assert!(!end_line.contains("START"));
        assert!(
            parse_ansi_cells(end_raw)
                .iter()
                .any(|c| c.bg == Some(FG_SKY) && c.ch == ' '),
            "expected visible cursor cell at end of scrolled Search query"
        );

        assert_eq!(viewer.handle_key(Key::Home), InputOutcome::Redraw);
        let home_frame = viewer.render_frame();
        let home_raw = home_frame.lines().last().unwrap();
        let home_line = strip_ansi(home_raw);
        assert!(home_line.contains("START"));
        assert!(!home_line.contains("END"));
        assert!(
            parse_ansi_cells(home_raw)
                .iter()
                .any(|c| c.bg == Some(FG_SKY) && c.ch == 'S'),
            "expected visible cursor cell on 'S' at Home of Search query"
        );

        // Verify right-aligned hint/badge truncation tiers in Search edit bar.
        viewer.resize(120, 24);
        assert!(strip_ansi(&viewer.render_frame()).contains("Tab scope"));
        viewer.resize(72, 24);
        let search_compact = strip_ansi(&viewer.render_frame());
        assert!(!search_compact.contains("Tab scope"));
        assert!(search_compact.contains("Tab · ^X"));
        viewer.resize(34, 24);
        let search_badge_only = strip_ansi(&viewer.render_frame());
        assert!(!search_badge_only.contains("Tab · ^X"));
        assert!(search_badge_only.contains("No match"));
        for &(w, h) in &[(1, 1), (4, 2), (10, 4), (20, 6), (34, 10)] {
            viewer.resize(w, h);
            let out = viewer.render_frame();
            let lines: Vec<&str> = out.split('\n').collect();
            assert_eq!(lines.len(), h, "search height mismatch at {w}x{h}");
            for (idx, line) in lines.iter().enumerate() {
                assert_eq!(
                    strip_ansi(line).chars().count(),
                    w,
                    "search width mismatch on line {idx} at {w}x{h}"
                );
            }
        }

        // Cancel Search restores original cursor (4) cleanly.
        assert_eq!(viewer.handle_key(Key::Escape), InputOutcome::Redraw);
        assert_eq!(viewer.cursor(), 4);

        // Multi-byte UTF-8 editing, horizontal scrolling, cursor cell, and truncation in Go-to-Offset.
        viewer.resize(44, 24);
        assert_eq!(viewer.handle_key(Key::Char(':')), InputOutcome::Redraw);
        type_chars(&mut viewer, "é");
        assert_eq!(viewer.handle_key(Key::Backspace), InputOutcome::Redraw);
        type_chars(&mut viewer, "00000000000000000000000000000080");
        let goto_frame = viewer.render_frame();
        let goto_raw = goto_frame.lines().last().unwrap();
        let goto_end_line = strip_ansi(goto_raw);
        assert!(goto_end_line.contains("80"));
        assert_eq!(viewer.cursor(), 0x80);
        assert!(
            parse_ansi_cells(goto_raw)
                .iter()
                .any(|c| c.bg == Some(FG_SKY) && c.ch == ' '),
            "expected visible cursor cell at end of Goto input"
        );

        // Verify right-aligned hint/badge truncation tiers in Go-to-Offset bar.
        viewer.resize(120, 24);
        assert!(strip_ansi(&viewer.render_frame()).contains("hex · =dec · % · h# · Enter · Esc"));
        viewer.resize(48, 24);
        let goto_compact = strip_ansi(&viewer.render_frame());
        assert!(!goto_compact.contains("hex · =dec · % · h# · Enter · Esc"));
        assert!(goto_compact.contains("Enter · Esc"));
        viewer.resize(28, 24);
        let goto_badge_only = strip_ansi(&viewer.render_frame());
        assert!(!goto_badge_only.contains("Enter · Esc"));
        assert!(goto_badge_only.contains("@0x0080"));

        // Narrow terminal widths never panic and always emit exact frame dimensions for Go-to-Offset.
        for &(w, h) in &[(1, 1), (4, 2), (10, 4), (20, 6), (28, 10)] {
            viewer.resize(w, h);
            let out = viewer.render_frame();
            let lines: Vec<&str> = out.split('\n').collect();
            assert_eq!(lines.len(), h, "goto height mismatch at {w}x{h}");
            for (idx, line) in lines.iter().enumerate() {
                assert_eq!(
                    strip_ansi(line).chars().count(),
                    w,
                    "goto width mismatch on line {idx} at {w}x{h}"
                );
            }
        }

        // Cancel Goto restores original cursor.
        assert_eq!(viewer.handle_key(Key::Escape), InputOutcome::Redraw);
        assert_eq!(viewer.cursor(), 4);
    }

    #[test]
    fn cancelling_search_or_goto_restores_cursor_scroll_and_diff_only_origin() {
        let mut left = vec![0x11u8; 4096];
        left[32..37].copy_from_slice(b"equal");
        let mut right = left.clone();
        // Place 25 differing rows separated by unchanged rows so diff-only view scrolls past 0,
        // while "equal" lives on equal row 2 (offset 32).
        for i in 0..25usize {
            let row = i * 4 + 4; // rows 4, 8, ..., 100
            right[row * 16] = 0xAA;
        }

        let report = DiffReport::compute(
            FileData::from_bytes("a.bin", left),
            FileData::from_bytes("b.bin", right),
        );
        let mut viewer = Viewer::new(report, 160, 20);
        // Enter diff-only mode and jump to the last differing row so scroll_row > 0.
        assert_eq!(viewer.handle_key(Key::Char('d')), InputOutcome::Redraw);
        assert_eq!(viewer.handle_key(Key::End), InputOutcome::Redraw);
        assert!(viewer.is_diff_only());
        let origin_cursor = viewer.cursor();
        let origin_scroll = viewer.scroll_row();
        assert!(origin_scroll > 0, "expected scrolled diff-only origin");

        // Search for "equal" jumps onto equal row 2 (scroll_row -> 0, exits diff-only);
        // Escape restores cursor, non-zero scroll_row, and diff_only.
        assert_eq!(viewer.handle_key(Key::Char('/')), InputOutcome::Redraw);
        type_chars(&mut viewer, "equal");
        assert_eq!(viewer.cursor(), 32);
        assert_ne!(viewer.scroll_row(), origin_scroll);
        assert!(!viewer.is_diff_only());
        assert_eq!(viewer.handle_key(Key::Escape), InputOutcome::Redraw);
        assert_eq!(viewer.cursor(), origin_cursor);
        assert_eq!(viewer.scroll_row(), origin_scroll);
        assert!(viewer.is_diff_only());

        // Goto "=32" also jumps to row 2 (scroll_row -> 0, exits diff-only);
        // Escape restores cursor, non-zero scroll_row, and diff_only.
        assert_eq!(viewer.handle_key(Key::Char(':')), InputOutcome::Redraw);
        type_chars(&mut viewer, "=32");
        assert_eq!(viewer.cursor(), 32);
        assert_ne!(viewer.scroll_row(), origin_scroll);
        assert!(!viewer.is_diff_only());
        assert_eq!(viewer.handle_key(Key::Escape), InputOutcome::Redraw);
        assert_eq!(viewer.cursor(), origin_cursor);
        assert_eq!(viewer.scroll_row(), origin_scroll);
        assert!(viewer.is_diff_only());

        // If a stride-changing resize (16 -> 8) folds the origin's half-row while Goto is open,
        // cancelling snaps the restored cursor onto a visible differing row rather than stranding it.
        // Move cursor to the second half of the differing 16-byte row (origin_cursor + 10 is equal).
        assert_eq!(viewer.handle_key(Key::Home), InputOutcome::Redraw);
        for _ in 0..10 {
            assert_eq!(viewer.handle_key(Key::Right), InputOutcome::Redraw);
        }
        assert_eq!(viewer.cursor(), 4 * 16 + 10);
        assert_eq!(viewer.handle_key(Key::Char(':')), InputOutcome::Redraw);
        assert!(viewer.resize(80, 20)); // stride 16 -> 8; 8-byte row 9 (offsets 72..80) is unchanged
        assert_eq!(viewer.handle_key(Key::Escape), InputOutcome::Redraw);
        assert!(viewer.is_diff_only());
        assert!(
            viewer
                .rows()
                .display_index_of(viewer.cursor() / 8, viewer.layout().total_rows)
                .is_some(),
            "restored cursor after stride resize must sit on a visible differing row"
        );
    }

    #[test]
    fn row_projection_unifies_byte_stepping_page_scroll_and_wheel_across_folds() {
        let left = vec![0x10u8; 4096]; // 256 rows at stride 16
        let mut right = left.clone();
        // Create 20 separated differing rows: rows 2, 6, 10, ..., 78.
        for i in 0..20usize {
            let row = 2 + i * 4;
            right[row * 16 + 3] = 0xAA;
        }

        let report = DiffReport::compute(
            FileData::from_bytes("a.bin", left),
            FileData::from_bytes("b.bin", right),
        );
        let mut viewer = Viewer::new(report, 160, 20);
        assert_eq!(viewer.cursor(), 2 * 16 + 3);

        // Enter diff-only mode: cursor stays on row 2 col 3.
        assert_eq!(viewer.handle_key(Key::Char('d')), InputOutcome::Redraw);
        assert!(viewer.is_diff_only());
        assert_eq!(viewer.cursor(), 2 * 16 + 3);

        // Byte stepping across fold boundary: move to start of row 2 (col 0), left clamps at row 2 col 0.
        for _ in 0..3 {
            assert_eq!(viewer.handle_key(Key::Left), InputOutcome::Redraw);
        }
        assert_eq!(viewer.cursor(), 2 * 16);
        assert_eq!(viewer.handle_key(Key::Left), InputOutcome::Unchanged);

        // Move to end of row 2 (col 15), one more Right jumps across fold to row 6 col 0,
        // and Left jumps right back across the fold to row 2 col 15.
        for _ in 0..15 {
            assert_eq!(viewer.handle_key(Key::Right), InputOutcome::Redraw);
        }
        assert_eq!(viewer.cursor(), 2 * 16 + 15);
        assert_eq!(viewer.handle_key(Key::Right), InputOutcome::Redraw);
        assert_eq!(viewer.cursor(), 6 * 16);
        assert_eq!(viewer.handle_key(Key::Left), InputOutcome::Redraw);
        assert_eq!(viewer.cursor(), 2 * 16 + 15);

        // PageDown preserves byte column (col 15) across folds; PageUp returns to row 2 col 15.
        assert_eq!(viewer.handle_key(Key::PageDown), InputOutcome::Redraw);
        assert_eq!(viewer.cursor() % 16, 15);
        assert!(viewer.cursor() / 16 > 6);
        assert_eq!(viewer.handle_key(Key::PageUp), InputOutcome::Redraw);
        assert_eq!(viewer.cursor(), 2 * 16 + 15);

        // Scroll wheel shifts folded display rows and pulls cursor into view preserving col 15.
        let scroll_before = viewer.scroll_row();
        for _ in 0..5 {
            assert_eq!(
                viewer.handle_mouse(MouseEvent::ScrollDown { col: 10, row: 10 }),
                InputOutcome::Redraw
            );
        }
        assert!(viewer.scroll_row() > scroll_before);
        assert_eq!(viewer.cursor() % 16, 15);
        assert!(viewer.cursor() / 16 > 2);

        // Scroll wheel up reaches display row 0 (leading fold divider) cleanly.
        for _ in 0..6 {
            let _ = viewer.handle_mouse(MouseEvent::ScrollUp { col: 10, row: 10 });
        }
        assert_eq!(viewer.scroll_row(), 0);

        // Home and End jump to first and last differing row boundaries.
        assert_eq!(viewer.handle_key(Key::End), InputOutcome::Redraw);
        assert_eq!(viewer.cursor(), 78 * 16 + 15);
        assert_eq!(viewer.handle_key(Key::Home), InputOutcome::Redraw);
        assert_eq!(viewer.cursor(), 2 * 16);
    }

    #[test]
    fn identical_files_in_diff_only_mode_ignore_navigation_and_scroll_cleanly() {
        let data = vec![0x55u8; 256];
        let report = DiffReport::compute(
            FileData::from_bytes("a.bin", data.clone()),
            FileData::from_bytes("b.bin", data),
        );
        let mut viewer = Viewer::new(report, 120, 24);
        assert_eq!(viewer.handle_key(Key::Char('d')), InputOutcome::Redraw);
        assert!(viewer.is_diff_only());

        for key in [
            Key::Left,
            Key::Right,
            Key::Up,
            Key::Down,
            Key::PageUp,
            Key::PageDown,
            Key::Home,
            Key::End,
            Key::Tab,
            Key::BackTab,
        ] {
            assert_eq!(viewer.handle_key(key), InputOutcome::Unchanged);
        }
        assert_eq!(
            viewer.handle_mouse(MouseEvent::ScrollDown { col: 5, row: 5 }),
            InputOutcome::Unchanged
        );
        assert_eq!(
            viewer.handle_mouse(MouseEvent::ScrollUp { col: 5, row: 5 }),
            InputOutcome::Unchanged
        );
        assert!(strip_ansi(&viewer.render_frame()).contains("<no differences (d for full)>"));
    }

    #[test]
    fn live_align_toggle_preserves_cursor_invalidates_diff_only_and_renders_gaps_and_shifts() {
        let mut orig = Vec::new();
        for i in 0..160u8 {
            orig.push(i.wrapping_mul(29).wrapping_add(5));
        }
        orig[96..102].copy_from_slice(b"NEEDLE");

        // Insert 20 bytes at offset 16 (spans an entire 16-byte gap row in Left!)
        let mut shifted = Vec::new();
        shifted.extend_from_slice(&orig[..16]);
        shifted.extend_from_slice(&[0xEE; 20]);
        shifted.extend_from_slice(&orig[16..]);

        let report = DiffReport::compute(
            FileData::from_bytes("orig.bin", orig.clone()),
            FileData::from_bytes("shifted.bin", shifted.clone()),
        );
        let mut viewer = Viewer::new(report, 150, 32);

        // Start in strict offset mode; move cursor to left offset 96 ("NEEDLE").
        assert!(!viewer.diff().mode().is_aligned());
        assert_eq!(viewer.handle_key(Key::Char(':')), InputOutcome::Redraw);
        type_chars(&mut viewer, "0x60");
        assert_eq!(viewer.handle_key(Key::Enter), InputOutcome::Redraw);
        assert_eq!(viewer.cursor(), 96);

        // Enable diff-only mode before toggling alignment to verify cache invalidation.
        assert_eq!(viewer.handle_key(Key::Char('d')), InputOutcome::Redraw);
        assert!(viewer.is_diff_only());

        // Start a search for "NEEDLE" across both files before toggling alignment.
        assert_eq!(viewer.handle_key(Key::Char('/')), InputOutcome::Redraw);
        type_chars(&mut viewer, "NEEDLE");
        assert_eq!(viewer.handle_key(Key::Enter), InputOutcome::Redraw);
        // In offset mode, left=96 and right=116 are separate matches.
        assert_eq!(viewer.search().matches.len(), 2);

        // Press 'a' to toggle into Aligned mode!
        assert_eq!(viewer.handle_key(Key::Char('a')), InputOutcome::Redraw);
        assert!(viewer.diff().mode().is_aligned());
        // Search matches merge into 1 Both match at aligned pos 116!
        assert_eq!(viewer.search().matches.len(), 1);
        assert_eq!(viewer.search().matches[0].offset, 116);

        let aligned_frame = strip_ansi(&viewer.render_frame());
        assert!(aligned_frame.contains("[ALIGN]"));
        assert!(aligned_frame.contains("ADD:1"));
        assert!(aligned_frame.contains("MOD:0"));

        // Exit diff-only mode, jump to shifted "NEEDLE" via goto `l0x60` and inspect shift (+20).
        assert_eq!(viewer.handle_key(Key::Char('d')), InputOutcome::Redraw);
        assert_eq!(viewer.handle_key(Key::Char(':')), InputOutcome::Redraw);
        type_chars(&mut viewer, "l0x60");
        assert_eq!(viewer.handle_key(Key::Enter), InputOutcome::Redraw);
        assert_eq!(viewer.cursor(), 116);

        let shifted_frame = strip_ansi(&viewer.render_frame());
        assert!(shifted_frame.contains("L@0x0060 R@0x0074 (+20)"));

        // Jump to hunk #1 (the 20-byte interior insertion at aligned pos 16..36):
        // Row 1 (pos 16..32) is an ALL-GAP row in the left pane -> renders `····` address & `··` cells!
        assert_eq!(viewer.handle_key(Key::Tab), InputOutcome::Redraw);
        assert_eq!(viewer.cursor(), 16);
        let gap_frame = strip_ansi(&viewer.render_frame());
        assert!(gap_frame.contains("L:-- R@0x0010"));
        assert!(gap_frame.contains("INS+ADD"));
        assert!(gap_frame.contains("····"));
        assert!(gap_frame.contains("··"));

        // Clicking an interior gap cell in the left pane moves the cursor to that aligned slot.
        let left_pane = viewer.layout().left_pane;
        let gap_vis_row = 1 - viewer.scroll_row();
        let click_x = left_pane.hex_byte_x(3);
        let click_y = viewer.layout().data_row_y(gap_vis_row);
        assert_eq!(
            click_at(&mut viewer, click_x, click_y),
            InputOutcome::Redraw
        );
        assert_eq!(viewer.cursor(), 19);

        // Press 's' to swap sides in aligned mode -> gap becomes GAP-DEL on right.
        assert_eq!(viewer.handle_key(Key::Char('s')), InputOutcome::Redraw);
        let swapped_frame = strip_ansi(&viewer.render_frame());
        assert!(swapped_frame.contains("DEL:1"));
        assert!(swapped_frame.contains("GAP-DEL"));

        // Press 'a' again to return to Offset mode cleanly.
        assert_eq!(viewer.handle_key(Key::Char('a')), InputOutcome::Redraw);
        assert!(!viewer.diff().mode().is_aligned());
        assert!(!strip_ansi(&viewer.render_frame()).contains("[ALIGN]"));
    }
}
