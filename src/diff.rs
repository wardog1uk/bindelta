use std::fs;
use std::io;
use std::path::Path;

use crate::align::{Alignment, SegmentKind};

/// Loaded binary file with precomputed display and integrity metadata.
#[derive(Debug, Clone)]
pub struct FileData {
    pub name: String,
    pub bytes: Vec<u8>,
    pub entropy: f64,
    pub hash: u32,
}

impl FileData {
    /// Construct a [`FileData`] from an in-memory buffer and display name.
    pub fn from_bytes(name: impl Into<String>, bytes: Vec<u8>) -> Self {
        let (entropy, hash) = entropy_and_fnv1a_32(&bytes);
        Self {
            name: name.into(),
            bytes,
            entropy,
            hash,
        }
    }

    /// Read a binary file from disk and compute its metadata.
    pub fn from_path(path: &Path) -> io::Result<Self> {
        let bytes = fs::read(path)?;
        let name = path
            .file_name()
            .and_then(|s| s.to_str())
            .map(ToString::to_string)
            .unwrap_or_else(|| path.display().to_string());
        Ok(Self::from_bytes(name, bytes))
    }
}

/// Relationship between the left and right file at a given byte offset.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ByteRelation {
    Equal,
    Modified,
    Added,
    Deleted,
}

/// High-level classification of a contiguous difference hunk.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HunkKind {
    Mod,
    Str,
    Add,
    Del,
}

/// A grouped region of differing bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Hunk {
    pub id: usize,
    pub start: usize,
    pub end: usize,
    pub kind: HunkKind,
    pub changed_bytes: usize,
}

/// Which file(s) in a [`DiffReport`] to search.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum SearchScope {
    #[default]
    Both,
    Left,
    Right,
}

impl SearchScope {
    /// Advance to the next search scope (`Both -> Left -> Right -> Both`).
    pub const fn next(self) -> Self {
        match self {
            Self::Both => Self::Left,
            Self::Left => Self::Right,
            Self::Right => Self::Both,
        }
    }

    /// Step to the previous search scope (`Both -> Right -> Left -> Both`).
    pub const fn prev(self) -> Self {
        match self {
            Self::Both => Self::Right,
            Self::Left => Self::Both,
            Self::Right => Self::Left,
        }
    }

    /// Short display label for the search bar.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Both => "BOTH",
            Self::Left => "LEFT",
            Self::Right => "RIGHT",
        }
    }

    /// Flip left/right orientation (`Left <-> Right`, keeping `Both` unchanged).
    pub const fn swap(self) -> Self {
        match self {
            Self::Both => Self::Both,
            Self::Left => Self::Right,
            Self::Right => Self::Left,
        }
    }
}

/// Which file side(s) matched a search query at a given offset.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MatchSide {
    Left,
    Right,
    Both,
}

impl MatchSide {
    /// Compact side badge for match status display.
    pub const fn tag(self) -> &'static str {
        match self {
            Self::Left => "L",
            Self::Right => "R",
            Self::Both => "L+R",
        }
    }

    /// Flip left/right orientation (`Left <-> Right`, keeping `Both` unchanged).
    pub const fn swap(self) -> Self {
        match self {
            Self::Left => Self::Right,
            Self::Right => Self::Left,
            Self::Both => Self::Both,
        }
    }
}

/// Comparison strategy used to build a [`DiffReport`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum DiffMode {
    /// Strict byte-offset-to-byte-offset comparison (default).
    #[default]
    Offset,
    /// Sequence-aligned comparison that realigns shifted matching blocks.
    Aligned,
}

impl DiffMode {
    /// Flip between strict offset comparison and sequence-aligned comparison.
    pub const fn toggle(self) -> Self {
        match self {
            Self::Offset => Self::Aligned,
            Self::Aligned => Self::Offset,
        }
    }

    /// Whether sequence alignment is active.
    pub const fn is_aligned(self) -> bool {
        matches!(self, Self::Aligned)
    }
}

/// Resolved single-slot comparison entry used for zero-allocation row rendering.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AlignedSlot {
    pub pos: usize,
    pub left_offset: Option<usize>,
    pub right_offset: Option<usize>,
    pub left: Option<u8>,
    pub right: Option<u8>,
    pub relation: ByteRelation,
    /// Whether an unmatched side at this slot is an interior alignment gap rather than EOF.
    pub is_gap: bool,
}

/// A byte-offset match of a search query within a [`DiffReport`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SearchMatch {
    /// Position in the active view coordinate space (equals file offset in `Offset` mode,
    /// or aligned slot index in `Aligned` mode).
    pub offset: usize,
    /// Starting byte offset in the left file when this match covers the left side.
    pub left_offset: Option<usize>,
    /// Starting byte offset in the right file when this match covers the right side.
    pub right_offset: Option<usize>,
    pub side: MatchSide,
}

impl SearchMatch {
    /// Swap left and right file offsets and flip `MatchSide`.
    pub const fn swap_sides(self) -> Self {
        Self {
            offset: self.offset,
            left_offset: self.right_offset,
            right_offset: self.left_offset,
            side: self.side.swap(),
        }
    }
}

/// A single byte element in a parsed hexadecimal search pattern.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HexPatternByte {
    Exact(u8),
    Any,
}

/// Parse a hexadecimal byte pattern with optional whitespace, `0x` prefixes, `:` or `-`
/// separators, and `??` or `**` byte wildcards.
pub fn parse_hex_pattern(input: &str) -> Result<Vec<HexPatternByte>, String> {
    let mut pattern = Vec::new();

    for token in input.split(|c: char| c.is_ascii_whitespace() || c == ':' || c == '-') {
        if token.is_empty() {
            continue;
        }
        let rest = if let Some(stripped) = token
            .strip_prefix("0x")
            .or_else(|| token.strip_prefix("0X"))
        {
            if stripped.is_empty() {
                return Err("missing hex digits after 0x prefix".to_string());
            }
            stripped
        } else {
            token
        };

        if !rest.is_ascii() {
            return Err(format!("invalid non-ASCII character in '{token}'"));
        }
        let bytes = rest.as_bytes();
        if !bytes.len().is_multiple_of(2) {
            return Err(format!("odd number of hex digits in '{token}'"));
        }

        let (pairs, _) = bytes.as_chunks::<2>();
        for &[hi, lo] in pairs {
            if (hi == b'?' && lo == b'?') || (hi == b'*' && lo == b'*') {
                pattern.push(HexPatternByte::Any);
            } else if let (Some(h), Some(l)) = (hex_nibble(hi), hex_nibble(lo)) {
                pattern.push(HexPatternByte::Exact((h << 4) | l));
            } else {
                return Err(format!("invalid hex byte '{}{}'", hi as char, lo as char));
            }
        }
    }

    if pattern.is_empty() {
        return Err("empty hex pattern".to_string());
    }

    Ok(pattern)
}

#[inline(always)]
fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// Per-kind hunk totals.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct HunkCounts {
    pub modified: usize,
    pub string: usize,
    pub added: usize,
    pub deleted: usize,
}

/// Byte order used for multi-byte integer decoding in an [`OffsetInspection`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Endianness {
    #[default]
    Little,
    Big,
}

impl Endianness {
    /// Flip between little-endian and big-endian byte order.
    pub const fn toggle(self) -> Self {
        match self {
            Self::Little => Self::Big,
            Self::Big => Self::Little,
        }
    }
}

/// Byte-level comparison snapshot at a single position in a [`DiffReport`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OffsetInspection {
    /// Position in the active coordinate space (file offset in `Offset` mode,
    /// or aligned slot index in `Aligned` mode).
    pub offset: usize,
    /// Byte offset in the left file, or `None` at an insertion gap or past left EOF.
    pub left_offset: Option<usize>,
    /// Byte offset in the right file, or `None` at a deletion gap or past right EOF.
    pub right_offset: Option<usize>,
    /// Whether an unmatched side represents an interior alignment gap rather than EOF.
    pub is_alignment_gap: bool,
    pub left: Option<u8>,
    pub right: Option<u8>,
    pub relation: ByteRelation,
    pub xor: Option<u8>,
    pub diff_bits: Option<u32>,
    bytes_2: Option<([u8; 2], [u8; 2])>,
    bytes_4: Option<([u8; 4], [u8; 4])>,
    pub hunk: Option<Hunk>,
}

impl OffsetInspection {
    /// Signed offset shift (`right_offset - left_offset`) when both sides are present.
    pub const fn shift(&self) -> Option<isize> {
        match (self.left_offset, self.right_offset) {
            (Some(l), Some(r)) => Some(r as isize - l as isize),
            _ => None,
        }
    }

    /// Paired unsigned 16-bit integer values at this offset decoded using `endian`.
    pub const fn u16(&self, endian: Endianness) -> Option<(u16, u16)> {
        match (self.bytes_2, endian) {
            (Some((l, r)), Endianness::Little) => {
                Some((u16::from_le_bytes(l), u16::from_le_bytes(r)))
            }
            (Some((l, r)), Endianness::Big) => Some((u16::from_be_bytes(l), u16::from_be_bytes(r))),
            (None, _) => None,
        }
    }

    /// Paired signed 16-bit integer values at this offset decoded using `endian`.
    pub const fn i16(&self, endian: Endianness) -> Option<(i16, i16)> {
        match (self.bytes_2, endian) {
            (Some((l, r)), Endianness::Little) => {
                Some((i16::from_le_bytes(l), i16::from_le_bytes(r)))
            }
            (Some((l, r)), Endianness::Big) => Some((i16::from_be_bytes(l), i16::from_be_bytes(r))),
            (None, _) => None,
        }
    }

    /// Paired unsigned 32-bit integer values at this offset decoded using `endian`.
    pub const fn u32(&self, endian: Endianness) -> Option<(u32, u32)> {
        match (self.bytes_4, endian) {
            (Some((l, r)), Endianness::Little) => {
                Some((u32::from_le_bytes(l), u32::from_le_bytes(r)))
            }
            (Some((l, r)), Endianness::Big) => Some((u32::from_be_bytes(l), u32::from_be_bytes(r))),
            (None, _) => None,
        }
    }
}

/// Full comparison report between two binary files.
#[derive(Debug, Clone)]
pub struct DiffReport {
    pub left: FileData,
    pub right: FileData,
    mode: DiffMode,
    alignment: Alignment,
    hunks: Vec<Hunk>,
    pub counts: HunkCounts,
    pub total_changed_bytes: usize,
    pub identical_pct: f64,
    pub size_delta: isize,
}

impl DiffReport {
    /// Compute a [`DiffReport`] comparing `left` and `right` in strict offset mode.
    #[cfg(test)]
    pub fn compute(left: FileData, right: FileData) -> Self {
        Self::compute_with_mode(left, right, DiffMode::Offset)
    }

    /// Compute a [`DiffReport`] comparing `left` and `right` using `mode`.
    pub fn compute_with_mode(left: FileData, right: FileData, mode: DiffMode) -> Self {
        let alignment = build_alignment(&left.bytes, &right.bytes, mode);
        let (hunks, counts, total_changed_bytes, identical_pct) =
            build_hunks(&left.bytes, &right.bytes, &alignment, mode);
        let size_delta = right.bytes.len() as isize - left.bytes.len() as isize;

        Self {
            left,
            right,
            mode,
            alignment,
            hunks,
            counts,
            total_changed_bytes,
            identical_pct,
            size_delta,
        }
    }

    /// Active comparison mode (`Offset` or `Aligned`).
    pub const fn mode(&self) -> DiffMode {
        self.mode
    }

    /// Switch comparison mode in place, recomputing alignment and hunks without re-reading
    /// or re-hashing file bytes.
    pub fn set_mode(&mut self, mode: DiffMode) {
        if self.mode == mode {
            return;
        }
        self.mode = mode;
        self.alignment = build_alignment(&self.left.bytes, &self.right.bytes, mode);
        let (hunks, counts, total_changed_bytes, identical_pct) =
            build_hunks(&self.left.bytes, &self.right.bytes, &self.alignment, mode);
        self.hunks = hunks;
        self.counts = counts;
        self.total_changed_bytes = total_changed_bytes;
        self.identical_pct = identical_pct;
    }

    /// Total number of slots in the active coordinate space (`max_len()` in `Offset` mode,
    /// or aligned slot count including gaps in `Aligned` mode).
    pub const fn aligned_len(&self) -> usize {
        self.alignment.aligned_len()
    }

    /// Maximum byte length across both files.
    #[cfg(test)]
    pub fn max_len(&self) -> usize {
        self.left.bytes.len().max(self.right.bytes.len())
    }

    /// Map a raw byte offset in the left file to its position in the active coordinate space.
    pub fn aligned_pos_for_left(&self, left_off: usize) -> Option<usize> {
        self.alignment.aligned_pos_for_left(left_off)
    }

    /// Map a raw byte offset in the right file to its position in the active coordinate space.
    pub fn aligned_pos_for_right(&self, right_off: usize) -> Option<usize> {
        self.alignment.aligned_pos_for_right(right_off)
    }

    /// Populate up to `out.len()` consecutive slots starting at `base` in a single
    /// segment lookup, returning the number of valid slots written.
    pub fn fill_row_slots(&self, base: usize, out: &mut [AlignedSlot]) -> usize {
        let aligned_len = self.alignment.aligned_len();
        if base >= aligned_len || out.is_empty() {
            return 0;
        }
        let count = out.len().min(aligned_len - base);
        let left_bytes = &self.left.bytes;
        let right_bytes = &self.right.bytes;

        if self.alignment.is_identity() {
            for (i, slot) in out[..count].iter_mut().enumerate() {
                let pos = base + i;
                let left = left_bytes.get(pos).copied();
                let right = right_bytes.get(pos).copied();
                let relation = byte_relation(left, right);
                *slot = AlignedSlot {
                    pos,
                    left_offset: left.map(|_| pos),
                    right_offset: right.map(|_| pos),
                    left,
                    right,
                    relation,
                    is_gap: false,
                };
            }
            return count;
        }

        let segments = self.alignment.segments();
        let mut seg_idx = self
            .alignment
            .segment_index_at(base)
            .unwrap_or(segments.len());
        let left_len = left_bytes.len();
        let right_len = right_bytes.len();

        for (i, slot) in out[..count].iter_mut().enumerate() {
            let pos = base + i;
            while seg_idx < segments.len() && pos >= segments[seg_idx].aligned_end() {
                seg_idx += 1;
            }
            let seg = segments[seg_idx];
            let delta = pos - seg.aligned_start;
            let (left_offset, right_offset) = match seg.kind {
                SegmentKind::Paired => {
                    (Some(seg.left_start + delta), Some(seg.right_start + delta))
                }
                SegmentKind::InsertRight => (None, Some(seg.right_start + delta)),
                SegmentKind::DeleteLeft => (Some(seg.left_start + delta), None),
            };
            let left = left_offset.and_then(|o| left_bytes.get(o).copied());
            let right = right_offset.and_then(|o| right_bytes.get(o).copied());
            let relation = byte_relation(left, right);
            let is_gap = seg.is_interior_gap(left_len, right_len);

            *slot = AlignedSlot {
                pos,
                left_offset,
                right_offset,
                left,
                right,
                relation,
                is_gap,
            };
        }

        count
    }

    /// Swap the left and right files in place, flipping directional metadata
    /// (`size_delta`, `Add`/`Del` hunk kinds, added/deleted counts, and alignment coordinates).
    pub fn swap_sides(&mut self) {
        std::mem::swap(&mut self.left, &mut self.right);
        self.alignment.swap_sides();
        self.size_delta = -self.size_delta;
        std::mem::swap(&mut self.counts.added, &mut self.counts.deleted);
        for hunk in &mut self.hunks {
            hunk.kind = match hunk.kind {
                HunkKind::Add => HunkKind::Del,
                HunkKind::Del => HunkKind::Add,
                other => other,
            };
        }
    }

    /// Byte-level relationship at `offset` in the active coordinate space.
    #[cfg(test)]
    pub fn relation_at(&self, offset: usize) -> ByteRelation {
        let (lo, ro) = self.alignment.map_pos(offset);
        let left = lo.and_then(|o| self.left.bytes.get(o).copied());
        let right = ro.and_then(|o| self.right.bytes.get(o).copied());
        byte_relation(left, right)
    }

    /// Whether any slot in `row_start..row_start + row_width` differs.
    pub fn row_has_diff(&self, row_start: usize, row_width: usize) -> bool {
        let end = row_start
            .saturating_add(row_width)
            .min(self.alignment.aligned_len());
        if row_start >= end {
            return false;
        }
        if self.alignment.is_identity() {
            return match (
                self.left.bytes.get(row_start..end),
                self.right.bytes.get(row_start..end),
            ) {
                (Some(l), Some(r)) => l != r,
                _ => true,
            };
        }

        let segments = self.alignment.segments();
        let Some(mut idx) = self.alignment.segment_index_at(row_start) else {
            return false;
        };
        let mut pos = row_start;
        while pos < end && idx < segments.len() {
            let seg = segments[idx];
            let seg_end = seg.aligned_end().min(end);
            match seg.kind {
                SegmentKind::InsertRight | SegmentKind::DeleteLeft => return true,
                SegmentKind::Paired => {
                    let off = pos - seg.aligned_start;
                    let len = seg_end - pos;
                    let ls = &self.left.bytes[seg.left_start + off..seg.left_start + off + len];
                    let rs = &self.right.bytes[seg.right_start + off..seg.right_start + off + len];
                    if ls != rs {
                        return true;
                    }
                }
            }
            pos = seg_end;
            idx += 1;
        }
        false
    }

    /// Spatial diff overview mapping `0..aligned_len` into `buckets` columns.
    ///
    /// Returns an empty vector if `buckets == 0`, or all `None` if both files are empty
    /// or identical. For buckets touched by multiple hunks, picks the `HunkKind` with the
    /// largest overlap in that bucket, breaking ties by `Mod > Str > Add > Del`.
    pub fn diff_minimap(&self, buckets: usize) -> Vec<Option<HunkKind>> {
        if buckets == 0 {
            return Vec::new();
        }
        let max_len = self.aligned_len();
        let mut map = vec![None; buckets];
        if max_len == 0 || self.hunks.is_empty() {
            return map;
        }

        let max_len_u128 = max_len as u128;
        let buckets_u128 = buckets as u128;
        let mut cur_bucket: Option<usize> = None;
        let mut cur_weights = [0u128; 4];

        let flush_bucket = |map: &mut [Option<HunkKind>], b: usize, weights: &[u128; 4]| {
            const KINDS: [HunkKind; 4] =
                [HunkKind::Mod, HunkKind::Str, HunkKind::Add, HunkKind::Del];
            let mut best_idx = 0;
            let mut best_weight = weights[0];
            for (i, &w) in weights.iter().enumerate().skip(1) {
                if w > best_weight {
                    best_weight = w;
                    best_idx = i;
                }
            }
            if best_weight > 0 {
                map[b] = Some(KINDS[best_idx]);
            }
        };

        for h in &self.hunks {
            let h_start_scaled = h.start as u128 * buckets_u128;
            let h_end_scaled = h.end as u128 * buckets_u128;
            let first_b = (h_start_scaled / max_len_u128) as usize;
            let last_b = ((h_end_scaled - 1) / max_len_u128) as usize;
            let kind_idx = hunk_kind_index(h.kind);

            // Accumulate first bucket
            if cur_bucket != Some(first_b) {
                if let Some(prev_b) = cur_bucket {
                    flush_bucket(&mut map, prev_b, &cur_weights);
                }
                cur_bucket = Some(first_b);
                cur_weights = [0u128; 4];
            }
            let b0_start = first_b as u128 * max_len_u128;
            let b0_end = (first_b + 1) as u128 * max_len_u128;
            cur_weights[kind_idx] += b0_end.min(h_end_scaled) - b0_start.max(h_start_scaled);

            if last_b > first_b {
                // Interior buckets are completely covered by this hunk alone.
                for slot in &mut map[(first_b + 1)..last_b] {
                    *slot = Some(h.kind);
                }
                // Flush first_b now since we advance past it to last_b.
                flush_bucket(&mut map, first_b, &cur_weights);
                cur_bucket = Some(last_b);
                cur_weights = [0u128; 4];
                let bl_start = last_b as u128 * max_len_u128;
                let bl_end = (last_b + 1) as u128 * max_len_u128;
                cur_weights[kind_idx] += bl_end.min(h_end_scaled) - bl_start.max(h_start_scaled);
            }
        }

        if let Some(prev_b) = cur_bucket {
            flush_bucket(&mut map, prev_b, &cur_weights);
        }

        map
    }

    /// Sorted, deduplicated list of row indices (`offset / stride`) containing at least one
    /// differing byte. Returns an empty vector if `stride == 0` or there are no hunks.
    pub fn diff_rows(&self, stride: usize) -> Vec<usize> {
        if stride == 0 || self.hunks.is_empty() {
            return Vec::new();
        }
        let mut rows = Vec::new();
        for h in &self.hunks {
            let first_row = h.start / stride;
            let last_row = (h.end - 1) / stride;
            let start_row = match rows.last() {
                Some(&prev) => first_row.max(prev + 1),
                None => first_row,
            };
            if start_row > last_row {
                continue;
            }
            if stride >= 8 {
                // Hunk merge gap is <= 8 (at most 7 consecutive equal bytes), so every row
                // of width >= 8 overlapping [h.start, h.end) is guaranteed to have a diff byte.
                rows.extend(start_row..=last_row);
            } else {
                for r in start_row..=last_row {
                    if r == first_row || r == last_row || self.row_has_diff(r * stride, stride) {
                        rows.push(r);
                    }
                }
            }
        }
        rows
    }

    /// Total number of grouped **Hunk**s in this **Diff Report**.
    pub fn hunk_count(&self) -> usize {
        self.hunks.len()
    }

    /// Start offset of the 1-based **Hunk** `number`, or `None` if `number` is `0` or out of range.
    pub fn hunk_start(&self, number: usize) -> Option<usize> {
        number
            .checked_sub(1)
            .and_then(|idx| self.hunks.get(idx))
            .map(|h| h.start)
    }

    /// Start offset of the first **Hunk**, or `None` when both files are identical.
    pub fn first_hunk_start(&self) -> Option<usize> {
        self.hunks.first().map(|h| h.start)
    }

    /// Start offset of the next **Hunk** strictly after `offset`, wrapping around to the first.
    pub fn next_hunk_start(&self, offset: usize) -> Option<usize> {
        if self.hunks.is_empty() {
            return None;
        }
        let idx = self.hunks.partition_point(|h| h.start <= offset);
        let target = if idx < self.hunks.len() { idx } else { 0 };
        Some(self.hunks[target].start)
    }

    /// Start offset of the previous **Hunk** before `offset` (or before the hunk containing
    /// `offset`), wrapping around to the last.
    pub fn prev_hunk_start(&self, offset: usize) -> Option<usize> {
        if self.hunks.is_empty() {
            return None;
        }
        let idx = self.hunks.partition_point(|h| h.end <= offset);
        let target = if idx > 0 {
            idx - 1
        } else {
            self.hunks.len() - 1
        };
        Some(self.hunks[target].start)
    }

    /// Inspect byte values, XOR/bit delta, multi-byte integer views, and containing **Hunk** at `offset`.
    pub fn inspect(&self, offset: usize) -> OffsetInspection {
        let seg = self.alignment.segment_at(offset);
        let (left_offset, right_offset) = self.alignment.map_pos(offset);
        let is_alignment_gap =
            seg.is_some_and(|s| s.is_interior_gap(self.left.bytes.len(), self.right.bytes.len()));
        let left = left_offset.and_then(|o| self.left.bytes.get(o).copied());
        let right = right_offset.and_then(|o| self.right.bytes.get(o).copied());
        let relation = byte_relation(left, right);
        let xor = match (left, right) {
            (Some(a), Some(b)) => Some(a ^ b),
            _ => None,
        };
        let diff_bits = xor.map(u8::count_ones);
        let bytes_2 = left_offset
            .and_then(|o| read_array::<2>(&self.left.bytes, o))
            .zip(right_offset.and_then(|o| read_array::<2>(&self.right.bytes, o)));
        let bytes_4 = left_offset
            .and_then(|o| read_array::<4>(&self.left.bytes, o))
            .zip(right_offset.and_then(|o| read_array::<4>(&self.right.bytes, o)));
        let hunk = self.hunk_at(offset);

        OffsetInspection {
            offset,
            left_offset,
            right_offset,
            is_alignment_gap,
            left,
            right,
            relation,
            xor,
            diff_bits,
            bytes_2,
            bytes_4,
            hunk,
        }
    }

    fn hunk_at(&self, offset: usize) -> Option<Hunk> {
        let idx = self.hunks.partition_point(|h| h.end <= offset);
        self.hunks.get(idx).copied().filter(|h| offset >= h.start)
    }

    fn search_scope(
        &self,
        scope: SearchScope,
        mut find_in: impl FnMut(&[u8]) -> Vec<usize>,
    ) -> Vec<SearchMatch> {
        match scope {
            SearchScope::Left => find_in(&self.left.bytes)
                .into_iter()
                .filter_map(|file_off| {
                    let pos = self.alignment.aligned_pos_for_left(file_off)?;
                    Some(SearchMatch {
                        offset: pos,
                        left_offset: Some(file_off),
                        right_offset: None,
                        side: MatchSide::Left,
                    })
                })
                .collect(),
            SearchScope::Right => find_in(&self.right.bytes)
                .into_iter()
                .filter_map(|file_off| {
                    let pos = self.alignment.aligned_pos_for_right(file_off)?;
                    Some(SearchMatch {
                        offset: pos,
                        left_offset: None,
                        right_offset: Some(file_off),
                        side: MatchSide::Right,
                    })
                })
                .collect(),
            SearchScope::Both => {
                let left: Vec<(usize, usize)> = find_in(&self.left.bytes)
                    .into_iter()
                    .filter_map(|file_off| {
                        self.alignment
                            .aligned_pos_for_left(file_off)
                            .map(|pos| (pos, file_off))
                    })
                    .collect();
                let right: Vec<(usize, usize)> = find_in(&self.right.bytes)
                    .into_iter()
                    .filter_map(|file_off| {
                        self.alignment
                            .aligned_pos_for_right(file_off)
                            .map(|pos| (pos, file_off))
                    })
                    .collect();
                merge_search_matches(&left, &right)
            }
        }
    }

    /// Find all non-overlapping occurrences of `needle` (as UTF-8 bytes) across the
    /// file(s) selected by `scope`, sorted by byte offset.
    pub fn find_string(&self, needle: &str, scope: SearchScope) -> Vec<SearchMatch> {
        self.find_bytes(needle.as_bytes(), scope)
    }

    /// Find all non-overlapping occurrences of `needle` across the file(s) selected
    /// by `scope`, sorted by byte offset.
    pub fn find_bytes(&self, needle: &[u8], scope: SearchScope) -> Vec<SearchMatch> {
        if needle.is_empty() {
            return Vec::new();
        }
        self.search_scope(scope, |haystack| find_non_overlapping(haystack, needle))
    }

    /// Find all non-overlapping occurrences of a hex pattern (which may include `Any`
    /// wildcard bytes) across the file(s) selected by `scope`, sorted by byte offset.
    pub fn find_hex_pattern(
        &self,
        pattern: &[HexPatternByte],
        scope: SearchScope,
    ) -> Vec<SearchMatch> {
        if pattern.is_empty() {
            return Vec::new();
        }
        if pattern
            .iter()
            .all(|b| matches!(b, HexPatternByte::Exact(_)))
        {
            let mut exact = Vec::with_capacity(pattern.len());
            for &b in pattern {
                if let HexPatternByte::Exact(v) = b {
                    exact.push(v);
                }
            }
            return self.find_bytes(&exact, scope);
        }

        self.search_scope(scope, |haystack| {
            find_pattern_non_overlapping(haystack, pattern)
        })
    }
}

const LO_U64: u64 = 0x0101_0101_0101_0101;
const HI_U64: u64 = 0x8080_8080_8080_8080;

#[inline(always)]
fn has_zero_byte(v: u64) -> u64 {
    v.wrapping_sub(LO_U64) & !v & HI_U64
}

#[inline(always)]
fn read_u64_le_at(buf: &[u8], off: usize) -> u64 {
    let bytes: [u8; 8] = buf[off..off + 8].try_into().unwrap();
    u64::from_le_bytes(bytes)
}

#[inline(always)]
fn any_byte_match_32(a: &[u8; 32], target: u8) -> bool {
    let mut hit = 0u8;
    for &x in a {
        hit |= u8::from(x == target);
    }
    hit != 0
}

#[inline(always)]
fn any_pair_match_32(a: &[u8; 32], b: &[u8; 32], first: u8, second: u8) -> bool {
    let mut hit = 0u8;
    for k in 0..32 {
        hit |= u8::from((a[k] == first) & (b[k] == second));
    }
    hit != 0
}

trait AnchorFilter {
    fn prefilter_32(&self, haystack: &[u8], base: usize) -> bool;
    fn mask_8(&self, haystack: &[u8], base: usize) -> u64;
    fn matches_scalar(&self, haystack: &[u8], pos: usize) -> bool;
}

struct SingleAnchor {
    idx: usize,
    byte: u8,
    splat: u64,
}

impl SingleAnchor {
    #[inline(always)]
    fn new(idx: usize, byte: u8) -> Self {
        Self {
            idx,
            byte,
            splat: u64::from(byte) * LO_U64,
        }
    }
}

impl AnchorFilter for SingleAnchor {
    #[inline(always)]
    fn prefilter_32(&self, haystack: &[u8], base: usize) -> bool {
        let a: &[u8; 32] = haystack[base + self.idx..base + self.idx + 32]
            .try_into()
            .unwrap();
        any_byte_match_32(a, self.byte)
    }

    #[inline(always)]
    fn mask_8(&self, haystack: &[u8], base: usize) -> u64 {
        let w = read_u64_le_at(haystack, base + self.idx);
        has_zero_byte(w ^ self.splat)
    }

    #[inline(always)]
    fn matches_scalar(&self, haystack: &[u8], pos: usize) -> bool {
        haystack[pos + self.idx] == self.byte
    }
}

struct DualAnchor {
    idx1: usize,
    b1: u8,
    splat1: u64,
    idx2: usize,
    b2: u8,
    splat2: u64,
}

impl DualAnchor {
    #[inline(always)]
    fn new(idx1: usize, b1: u8, idx2: usize, b2: u8) -> Self {
        Self {
            idx1,
            b1,
            splat1: u64::from(b1) * LO_U64,
            idx2,
            b2,
            splat2: u64::from(b2) * LO_U64,
        }
    }
}

impl AnchorFilter for DualAnchor {
    #[inline(always)]
    fn prefilter_32(&self, haystack: &[u8], base: usize) -> bool {
        let a: &[u8; 32] = haystack[base + self.idx1..base + self.idx1 + 32]
            .try_into()
            .unwrap();
        let b: &[u8; 32] = haystack[base + self.idx2..base + self.idx2 + 32]
            .try_into()
            .unwrap();
        any_pair_match_32(a, b, self.b1, self.b2)
    }

    #[inline(always)]
    fn mask_8(&self, haystack: &[u8], base: usize) -> u64 {
        let w1 = read_u64_le_at(haystack, base + self.idx1);
        let w2 = read_u64_le_at(haystack, base + self.idx2);
        has_zero_byte(w1 ^ self.splat1) & has_zero_byte(w2 ^ self.splat2)
    }

    #[inline(always)]
    fn matches_scalar(&self, haystack: &[u8], pos: usize) -> bool {
        haystack[pos + self.idx1] == self.b1 && haystack[pos + self.idx2] == self.b2
    }
}

#[inline(always)]
fn scan_non_overlapping<F: AnchorFilter>(
    haystack: &[u8],
    step: usize,
    filter: F,
    mut verify: impl FnMut(usize) -> bool,
) -> Vec<usize> {
    let mut matches = Vec::new();
    if step == 0 || step > haystack.len() {
        return matches;
    }

    let limit = haystack.len() - step;
    let mut i = 0usize;

    if let Some(blk_max) = limit.checked_sub(31) {
        while i <= blk_max {
            if !filter.prefilter_32(haystack, i) {
                i += 32;
                continue;
            }
            let block_end = i + 32;
            let mut next_allowed = i;
            let mut jumped = false;
            for w_off in (0..32).step_by(8) {
                let word_base = i + w_off;
                let word_end = word_base + 8;
                if word_end <= next_allowed {
                    continue;
                }
                let mut mask = filter.mask_8(haystack, word_base);
                while mask != 0 {
                    let lane = (mask.trailing_zeros() >> 3) as usize;
                    mask &= mask - 1;
                    let pos = word_base + lane;
                    if pos < next_allowed {
                        continue;
                    }
                    if verify(pos) {
                        matches.push(pos);
                        let next = pos + step;
                        if next >= block_end {
                            i = next;
                            jumped = true;
                            break;
                        }
                        next_allowed = next;
                        if next >= word_end {
                            break;
                        }
                    }
                }
                if jumped {
                    break;
                }
            }
            if !jumped {
                i = block_end;
            }
        }
    }

    if let Some(swar_max) = limit.checked_sub(7) {
        while i <= swar_max {
            let word_end = i + 8;
            let mut mask = filter.mask_8(haystack, i);
            let mut next_allowed = i;
            let mut jumped = false;
            while mask != 0 {
                let lane = (mask.trailing_zeros() >> 3) as usize;
                mask &= mask - 1;
                let pos = i + lane;
                if pos < next_allowed {
                    continue;
                }
                if verify(pos) {
                    matches.push(pos);
                    let next = pos + step;
                    if next >= word_end {
                        i = next;
                        jumped = true;
                        break;
                    }
                    next_allowed = next;
                }
            }
            if !jumped {
                i = word_end;
            }
        }
    }

    while i <= limit {
        if filter.matches_scalar(haystack, i) && verify(i) {
            matches.push(i);
            i += step;
        } else {
            i += 1;
        }
    }

    matches
}

fn find_non_overlapping(haystack: &[u8], needle: &[u8]) -> Vec<usize> {
    let nlen = needle.len();
    if nlen == 0 || nlen > haystack.len() {
        return Vec::new();
    }

    let first = needle[0];
    if nlen == 1 {
        return scan_non_overlapping(haystack, 1, SingleAnchor::new(0, first), |pos| {
            haystack[pos] == first
        });
    }

    let anchor2 = if needle[nlen - 1] != first {
        nlen - 1
    } else {
        needle
            .iter()
            .enumerate()
            .skip(1)
            .find(|&(_, &b)| b != first)
            .map_or(nlen - 1, |(idx, _)| idx)
    };
    let filter = DualAnchor::new(0, first, anchor2, needle[anchor2]);
    scan_non_overlapping(haystack, nlen, filter, |pos| {
        &haystack[pos..pos + nlen] == needle
    })
}

fn find_pattern_non_overlapping(haystack: &[u8], pattern: &[HexPatternByte]) -> Vec<usize> {
    let plen = pattern.len();
    if plen == 0 || plen > haystack.len() {
        return Vec::new();
    }

    let mut exacts: Vec<(usize, u8)> = Vec::new();
    for (idx, &b) in pattern.iter().enumerate() {
        if let HexPatternByte::Exact(v) = b {
            exacts.push((idx, v));
        }
    }

    // All wildcards: every non-overlapping stride matches.
    if exacts.is_empty() {
        return (0..=haystack.len() - plen).step_by(plen).collect();
    }

    let (idx1, b1) = exacts[0];
    if exacts.len() == 1 {
        return scan_non_overlapping(haystack, plen, SingleAnchor::new(idx1, b1), |pos| {
            haystack[pos + idx1] == b1
        });
    }

    // Pick a second anchor (preferring a distinct byte value from b1).
    let (idx2, b2) = exacts
        .iter()
        .skip(1)
        .copied()
        .find(|&(_, b)| b != b1)
        .unwrap_or(*exacts.last().unwrap());
    let filter = DualAnchor::new(idx1, b1, idx2, b2);
    scan_non_overlapping(haystack, plen, filter, |pos| {
        exacts.iter().all(|&(off, val)| haystack[pos + off] == val)
    })
}

fn merge_search_matches(left: &[(usize, usize)], right: &[(usize, usize)]) -> Vec<SearchMatch> {
    let mut out = Vec::with_capacity(left.len().max(right.len()));
    let (mut i, mut j) = (0, 0);
    while i < left.len() && j < right.len() {
        let (l_pos, l_off) = left[i];
        let (r_pos, r_off) = right[j];
        match l_pos.cmp(&r_pos) {
            std::cmp::Ordering::Less => {
                out.push(SearchMatch {
                    offset: l_pos,
                    left_offset: Some(l_off),
                    right_offset: None,
                    side: MatchSide::Left,
                });
                i += 1;
            }
            std::cmp::Ordering::Greater => {
                out.push(SearchMatch {
                    offset: r_pos,
                    left_offset: None,
                    right_offset: Some(r_off),
                    side: MatchSide::Right,
                });
                j += 1;
            }
            std::cmp::Ordering::Equal => {
                out.push(SearchMatch {
                    offset: l_pos,
                    left_offset: Some(l_off),
                    right_offset: Some(r_off),
                    side: MatchSide::Both,
                });
                i += 1;
                j += 1;
            }
        }
    }
    for &(offset, l_off) in &left[i..] {
        out.push(SearchMatch {
            offset,
            left_offset: Some(l_off),
            right_offset: None,
            side: MatchSide::Left,
        });
    }
    for &(offset, r_off) in &right[j..] {
        out.push(SearchMatch {
            offset,
            left_offset: None,
            right_offset: Some(r_off),
            side: MatchSide::Right,
        });
    }
    out
}

#[inline(always)]
const fn byte_relation(left: Option<u8>, right: Option<u8>) -> ByteRelation {
    match (left, right) {
        (Some(a), Some(b)) if a == b => ByteRelation::Equal,
        (Some(_), Some(_)) => ByteRelation::Modified,
        (None, Some(_)) => ByteRelation::Added,
        (Some(_), None) => ByteRelation::Deleted,
        (None, None) => ByteRelation::Equal,
    }
}

fn build_alignment(left: &[u8], right: &[u8], mode: DiffMode) -> Alignment {
    match mode {
        DiffMode::Offset => Alignment::offset(left.len(), right.len()),
        DiffMode::Aligned => Alignment::compute(left, right),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SpanCategory {
    PairedDiff,
    Add,
    Del,
}

fn build_hunks(
    left: &[u8],
    right: &[u8],
    alignment: &Alignment,
    mode: DiffMode,
) -> (Vec<Hunk>, HunkCounts, usize, f64) {
    let mut builder = HunkBuilder::new(mode);

    for seg in alignment.segments() {
        match seg.kind {
            SegmentKind::Paired => {
                let l_slice = &left[seg.left_start..seg.left_end()];
                let r_slice = &right[seg.right_start..seg.right_end()];
                let (l_blocks, l_block_rem) = l_slice.as_chunks::<64>();
                let (r_blocks, r_block_rem) = r_slice.as_chunks::<64>();
                let mut rel = 0usize;

                for (lb, rb) in l_blocks.iter().zip(r_blocks.iter()) {
                    if lb != rb {
                        let (l_words, _) = lb.as_chunks::<8>();
                        let (r_words, _) = rb.as_chunks::<8>();
                        for (i, (lw, rw)) in l_words.iter().zip(r_words.iter()).enumerate() {
                            let xor = u64::from_le_bytes(*lw) ^ u64::from_le_bytes(*rw);
                            if xor != 0 {
                                let base = seg.aligned_start + rel + i * 8;
                                let first_off = base + (xor.trailing_zeros() >> 3) as usize;
                                let last_off = base + 7 - (xor.leading_zeros() >> 3) as usize;
                                let diff_count = count_nonzero_bytes_u64(xor);
                                builder.push_span(
                                    left,
                                    right,
                                    alignment,
                                    first_off,
                                    last_off,
                                    diff_count,
                                    SpanCategory::PairedDiff,
                                );
                            }
                        }
                    }
                    rel += 64;
                }

                let (l_words, l_tail) = l_block_rem.as_chunks::<8>();
                let (r_words, r_tail) = r_block_rem.as_chunks::<8>();
                for (lw, rw) in l_words.iter().zip(r_words.iter()) {
                    let xor = u64::from_le_bytes(*lw) ^ u64::from_le_bytes(*rw);
                    if xor != 0 {
                        let base = seg.aligned_start + rel;
                        let first_off = base + (xor.trailing_zeros() >> 3) as usize;
                        let last_off = base + 7 - (xor.leading_zeros() >> 3) as usize;
                        let diff_count = count_nonzero_bytes_u64(xor);
                        builder.push_span(
                            left,
                            right,
                            alignment,
                            first_off,
                            last_off,
                            diff_count,
                            SpanCategory::PairedDiff,
                        );
                    }
                    rel += 8;
                }

                for (i, (&a, &b)) in l_tail.iter().zip(r_tail.iter()).enumerate() {
                    if a != b {
                        let off = seg.aligned_start + rel + i;
                        builder.push_span(
                            left,
                            right,
                            alignment,
                            off,
                            off,
                            1,
                            SpanCategory::PairedDiff,
                        );
                    }
                }
            }
            SegmentKind::InsertRight => {
                builder.push_span(
                    left,
                    right,
                    alignment,
                    seg.aligned_start,
                    seg.aligned_end() - 1,
                    seg.len,
                    SpanCategory::Add,
                );
            }
            SegmentKind::DeleteLeft => {
                builder.push_span(
                    left,
                    right,
                    alignment,
                    seg.aligned_start,
                    seg.aligned_end() - 1,
                    seg.len,
                    SpanCategory::Del,
                );
            }
        }
    }

    let (hunks, counts, total_changed_bytes) = builder.finish(left, right, alignment);
    let total_slots = alignment.aligned_len();
    let identical_pct = if total_slots == 0 {
        100.0
    } else {
        ((total_slots - total_changed_bytes) as f64 / total_slots as f64) * 100.0
    };
    (hunks, counts, total_changed_bytes, identical_pct)
}

#[inline(always)]
fn hunk_kind_index(kind: HunkKind) -> usize {
    match kind {
        HunkKind::Mod => 0,
        HunkKind::Str => 1,
        HunkKind::Add => 2,
        HunkKind::Del => 3,
    }
}

#[inline(always)]
fn count_nonzero_bytes_u64(xor: u64) -> usize {
    let lo7 = xor & 0x7F7F_7F7F_7F7F_7F7F;
    let non_zero_hi = ((lo7 + 0x7F7F_7F7F_7F7F_7F7F) | xor) & HI_U64;
    non_zero_hi.count_ones() as usize
}

struct HunkBuilder {
    mode: DiffMode,
    hunks: Vec<Hunk>,
    counts: HunkCounts,
    total_changed_bytes: usize,
    active: Option<(usize, usize, usize, SpanCategory)>,
}

impl HunkBuilder {
    fn new(mode: DiffMode) -> Self {
        Self {
            mode,
            hunks: Vec::new(),
            counts: HunkCounts::default(),
            total_changed_bytes: 0,
            active: None,
        }
    }

    #[allow(clippy::too_many_arguments)]
    #[inline(always)]
    fn push_span(
        &mut self,
        left: &[u8],
        right: &[u8],
        alignment: &Alignment,
        first_off: usize,
        last_off: usize,
        diff_count: usize,
        cat: SpanCategory,
    ) {
        if let Some((start, prev, changed, active_cat)) = self.active {
            let compatible = !self.mode.is_aligned() || active_cat == cat;
            if compatible && first_off - prev <= 8 {
                self.active = Some((start, last_off, changed + diff_count, active_cat));
                return;
            }
            self.emit(left, right, alignment, start, prev + 1, changed, active_cat);
        }
        self.active = Some((first_off, last_off, diff_count, cat));
    }

    #[allow(clippy::too_many_arguments)]
    #[inline(never)]
    fn emit(
        &mut self,
        left: &[u8],
        right: &[u8],
        alignment: &Alignment,
        start: usize,
        end: usize,
        changed_bytes: usize,
        cat: SpanCategory,
    ) {
        let hunk = classify_hunk(
            self.hunks.len() + 1,
            left,
            right,
            alignment,
            self.mode,
            cat,
            start,
            end,
            changed_bytes,
        );
        self.total_changed_bytes += changed_bytes;
        match hunk.kind {
            HunkKind::Mod => self.counts.modified += 1,
            HunkKind::Str => self.counts.string += 1,
            HunkKind::Add => self.counts.added += 1,
            HunkKind::Del => self.counts.deleted += 1,
        }
        self.hunks.push(hunk);
    }

    fn finish(
        mut self,
        left: &[u8],
        right: &[u8],
        alignment: &Alignment,
    ) -> (Vec<Hunk>, HunkCounts, usize) {
        if let Some((start, prev, changed, active_cat)) = self.active.take() {
            self.emit(left, right, alignment, start, prev + 1, changed, active_cat);
        }
        (self.hunks, self.counts, self.total_changed_bytes)
    }
}

fn is_printable_pair_span(l_slice: &[u8], r_slice: &[u8], needed: usize) -> bool {
    let mut printable = 0usize;
    let mut remaining = l_slice.len().min(r_slice.len());
    if remaining < needed {
        return false;
    }
    for (lc, rc) in l_slice.chunks(4096).zip(r_slice.chunks(4096)) {
        let mut chunk_printable = 0u32;
        for (&a, &b) in lc.iter().zip(rc.iter()) {
            let both_printable = (a.wrapping_sub(0x20) < 0x5F) & (b.wrapping_sub(0x20) < 0x5F);
            chunk_printable += u32::from(both_printable);
        }
        printable += chunk_printable as usize;
        remaining -= lc.len();
        if printable >= needed {
            return true;
        }
        if printable + remaining < needed {
            return false;
        }
    }
    false
}

#[allow(clippy::too_many_arguments)]
fn classify_hunk(
    id: usize,
    left: &[u8],
    right: &[u8],
    alignment: &Alignment,
    mode: DiffMode,
    cat: SpanCategory,
    start: usize,
    end: usize,
    changed_bytes: usize,
) -> Hunk {
    let total_in_span = end - start;
    let kind = if mode.is_aligned() {
        match cat {
            SpanCategory::Add => HunkKind::Add,
            SpanCategory::Del => HunkKind::Del,
            SpanCategory::PairedDiff => {
                if total_in_span < 4 {
                    HunkKind::Mod
                } else {
                    let needed = total_in_span.div_ceil(2);
                    let mut printable = 0usize;
                    let mut pos = start;
                    if let Some(mut idx) = alignment.segment_index_at(start) {
                        let segments = alignment.segments();
                        while pos < end && idx < segments.len() {
                            let seg = segments[idx];
                            let seg_end = seg.aligned_end().min(end);
                            if seg.kind == SegmentKind::Paired {
                                let off = pos - seg.aligned_start;
                                let len = seg_end - pos;
                                let l_slice =
                                    &left[seg.left_start + off..seg.left_start + off + len];
                                let r_slice =
                                    &right[seg.right_start + off..seg.right_start + off + len];
                                for (&a, &b) in l_slice.iter().zip(r_slice.iter()) {
                                    let both_printable = (a.wrapping_sub(0x20) < 0x5F)
                                        & (b.wrapping_sub(0x20) < 0x5F);
                                    printable += usize::from(both_printable);
                                }
                                if printable >= needed {
                                    break;
                                }
                            }
                            pos = seg_end;
                            idx += 1;
                        }
                    }
                    if printable >= needed {
                        HunkKind::Str
                    } else {
                        HunkKind::Mod
                    }
                }
            }
        }
    } else if start >= left.len() {
        HunkKind::Add
    } else if start >= right.len() {
        HunkKind::Del
    } else if total_in_span < 4 {
        HunkKind::Mod
    } else {
        let overlap_end = end.min(left.len().min(right.len()));
        let needed = total_in_span.div_ceil(2);
        if is_printable_pair_span(
            &left[start..overlap_end],
            &right[start..overlap_end],
            needed,
        ) {
            HunkKind::Str
        } else {
            HunkKind::Mod
        }
    };

    Hunk {
        id,
        start,
        end,
        kind,
        changed_bytes,
    }
}

/// Compute Shannon entropy in bits per byte (`0.0..=8.0`) and 32-bit FNV-1a digest
/// in a single memory pass using a 4-way unrolled byte histogram to avoid store-to-load stalls.
fn entropy_and_fnv1a_32(data: &[u8]) -> (f64, u32) {
    const FNV_OFFSET: u32 = 0x811C_9DC5;
    const FNV_PRIME: u32 = 0x0100_0193;

    if data.is_empty() {
        return (0.0, FNV_OFFSET);
    }

    let mut c0 = [0usize; 256];
    let mut c1 = [0usize; 256];
    let mut c2 = [0usize; 256];
    let mut c3 = [0usize; 256];
    let mut h = FNV_OFFSET;

    let (chunks, rem) = data.as_chunks::<8>();
    for &[b0, b1, b2, b3, b4, b5, b6, b7] in chunks {
        c0[b0 as usize] += 1;
        c1[b1 as usize] += 1;
        c2[b2 as usize] += 1;
        c3[b3 as usize] += 1;
        c0[b4 as usize] += 1;
        c1[b5 as usize] += 1;
        c2[b6 as usize] += 1;
        c3[b7 as usize] += 1;

        h = (h ^ u32::from(b0)).wrapping_mul(FNV_PRIME);
        h = (h ^ u32::from(b1)).wrapping_mul(FNV_PRIME);
        h = (h ^ u32::from(b2)).wrapping_mul(FNV_PRIME);
        h = (h ^ u32::from(b3)).wrapping_mul(FNV_PRIME);
        h = (h ^ u32::from(b4)).wrapping_mul(FNV_PRIME);
        h = (h ^ u32::from(b5)).wrapping_mul(FNV_PRIME);
        h = (h ^ u32::from(b6)).wrapping_mul(FNV_PRIME);
        h = (h ^ u32::from(b7)).wrapping_mul(FNV_PRIME);
    }

    for &b in rem {
        c0[b as usize] += 1;
        h = (h ^ u32::from(b)).wrapping_mul(FNV_PRIME);
    }

    let len = data.len() as f64;
    let mut entropy = 0.0;
    for i in 0..256 {
        let c = c0[i] + c1[i] + c2[i] + c3[i];
        if c > 0 {
            let p = c as f64 / len;
            entropy -= p * p.log2();
        }
    }
    (entropy, h)
}

fn read_array<const N: usize>(buf: &[u8], offset: usize) -> Option<[u8; N]> {
    let end = offset.checked_add(N)?;
    buf.get(offset..end)?.try_into().ok()
}

pub fn is_printable_ascii(b: u8) -> bool {
    (0x20..=0x7E).contains(&b)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identical_files_produce_zero_hunks() {
        let a = FileData::from_bytes("a.bin", vec![1, 2, 3, 4]);
        let b = FileData::from_bytes("b.bin", vec![1, 2, 3, 4]);
        let report = DiffReport::compute(a, b);
        assert!(report.hunks.is_empty());
        assert_eq!(report.total_changed_bytes, 0);
        assert_eq!(report.size_delta, 0);
        assert!((report.identical_pct - 100.0).abs() < f64::EPSILON);
    }

    #[test]
    fn handles_empty_files_safely() {
        let empty_l = FileData::from_bytes("l.bin", Vec::new());
        let empty_r = FileData::from_bytes("r.bin", Vec::new());
        let both_empty = DiffReport::compute(empty_l, empty_r);
        assert_eq!(both_empty.max_len(), 0);
        assert!(both_empty.hunks.is_empty());
        assert!((both_empty.identical_pct - 100.0).abs() < f64::EPSILON);

        let left_empty = DiffReport::compute(
            FileData::from_bytes("l.bin", Vec::new()),
            FileData::from_bytes("r.bin", vec![0xAA, 0xBB]),
        );
        assert_eq!(left_empty.hunks.len(), 1);
        assert_eq!(left_empty.hunks[0].kind, HunkKind::Add);
        assert_eq!(left_empty.size_delta, 2);

        let right_empty = DiffReport::compute(
            FileData::from_bytes("l.bin", vec![0xAA, 0xBB, 0xCC]),
            FileData::from_bytes("r.bin", Vec::new()),
        );
        assert_eq!(right_empty.hunks.len(), 1);
        assert_eq!(right_empty.hunks[0].kind, HunkKind::Del);
        assert_eq!(right_empty.size_delta, -3);
    }

    #[test]
    fn classifies_mod_str_add_and_del_hunks() {
        let mut left = vec![0u8; 64];
        left[16..28].copy_from_slice(b"version 1.0!");
        let mut right = left.clone();

        // Single-byte mod at 0x02
        right[2] = 0xFF;
        // String change at 0x18..0x1C ("1.0!" -> "2.4?") -> span of 4 printable bytes
        right[24..28].copy_from_slice(b"2.4?");
        // Appended bytes at 0x40..0x44
        right.extend_from_slice(&[0xDE, 0xAD, 0xBE, 0xEF]);

        let report = DiffReport::compute(
            FileData::from_bytes("l.bin", left.clone()),
            FileData::from_bytes("r.bin", right),
        );

        assert_eq!(report.hunks.len(), 3);
        assert_eq!(report.hunks[0].kind, HunkKind::Mod);
        assert_eq!(report.hunks[0].start, 2);
        assert_eq!(report.hunks[1].kind, HunkKind::Str);
        assert_eq!(report.hunks[2].kind, HunkKind::Add);
        assert_eq!(report.counts.modified, 1);
        assert_eq!(report.counts.string, 1);
        assert_eq!(report.counts.added, 1);
        assert_eq!(report.counts.deleted, 0);

        // Truncated right file classifies EOF removal as Del
        let del_report = DiffReport::compute(
            FileData::from_bytes("l.bin", left.clone()),
            FileData::from_bytes("r.bin", left[..48].to_vec()),
        );
        assert_eq!(del_report.hunks.len(), 1);
        assert_eq!(del_report.hunks[0].kind, HunkKind::Del);
        assert_eq!(del_report.counts.deleted, 1);
    }

    #[test]
    fn merges_nearby_diffs_and_splits_distant_ones() {
        let left = vec![0u8; 40];
        let mut right = left.clone();
        // Gap of 8 (10 - 2 == 8) merges into one hunk
        right[2] = 1;
        right[10] = 1;
        // Gap of 10 (20 - 10 == 10 > 8) splits into a second hunk
        right[20] = 1;

        let report = DiffReport::compute(
            FileData::from_bytes("l.bin", left),
            FileData::from_bytes("r.bin", right),
        );
        assert_eq!(report.hunks.len(), 2);
        assert_eq!(report.hunks[0].start, 2);
        assert_eq!(report.hunks[0].end, 11);
        assert_eq!(report.hunks[0].changed_bytes, 2);
        assert_eq!(report.hunks[1].start, 20);
        assert_eq!(report.hunks[1].end, 21);
    }

    #[test]
    fn file_metadata_computes_entropy_and_hash() {
        let empty = FileData::from_bytes("empty", Vec::new());
        assert!((empty.entropy - 0.0).abs() < f64::EPSILON);

        let constant = FileData::from_bytes("const", vec![0x42; 64]);
        assert!((constant.entropy - 0.0).abs() < f64::EPSILON);

        let uniform = FileData::from_bytes("uniform", (0..=255).collect());
        assert!((uniform.entropy - 8.0).abs() < 1e-9);

        let a = FileData::from_bytes("a", b"bindelta".to_vec());
        let a2 = FileData::from_bytes("a2", b"bindelta".to_vec());
        let b = FileData::from_bytes("b", b"bindeltb".to_vec());
        assert_eq!(a.hash, a2.hash);
        assert_ne!(a.hash, b.hash);
    }

    #[test]
    fn inspect_reports_bytes_xor_integers_hunks_and_eof_edges() {
        let left = vec![0x01, 0x02, 0x03, 0x04, 0x10, 0x20];
        let right = vec![0x01, 0x02, 0xFF, 0x04, 0x10, 0x20, 0xAA];
        let report = DiffReport::compute(
            FileData::from_bytes("l.bin", left),
            FileData::from_bytes("r.bin", right),
        );

        // Endianness defaults to Little and toggles cleanly
        assert_eq!(Endianness::default(), Endianness::Little);
        assert_eq!(Endianness::Little.toggle(), Endianness::Big);
        assert_eq!(Endianness::Big.toggle(), Endianness::Little);

        // Equal byte with full LE and BE integer views
        let eq = report.inspect(0);
        assert_eq!(eq.left, Some(0x01));
        assert_eq!(eq.right, Some(0x01));
        assert_eq!(eq.relation, ByteRelation::Equal);
        assert_eq!(eq.xor, Some(0x00));
        assert_eq!(eq.diff_bits, Some(0));
        assert_eq!(eq.u16(Endianness::Little), Some((0x0201, 0x0201)));
        assert_eq!(eq.i16(Endianness::Little), Some((0x0201, 0x0201)));
        assert_eq!(eq.u32(Endianness::Little), Some((0x0403_0201, 0x04FF_0201)));
        assert_eq!(eq.u16(Endianness::Big), Some((0x0102, 0x0102)));
        assert_eq!(eq.i16(Endianness::Big), Some((0x0102, 0x0102)));
        assert_eq!(eq.u32(Endianness::Big), Some((0x0102_0304, 0x0102_FF04)));
        assert_eq!(eq.hunk, None);

        // Signed negative i16 in little-endian ([0x02, 0xFF] -> 0xFF02 = -254)
        let neg_le = report.inspect(1);
        assert_eq!(neg_le.u16(Endianness::Little), Some((0x0302, 0xFF02)));
        assert_eq!(neg_le.i16(Endianness::Little), Some((770, -254)));
        assert_eq!(neg_le.u16(Endianness::Big), Some((0x0203, 0x02FF)));
        assert_eq!(neg_le.i16(Endianness::Big), Some((515, 767)));

        // Modified byte inside hunk #1 (0x03 ^ 0xFF = 0xFC -> 6 differing bits)
        // Signed negative i16 in big-endian ([0xFF, 0x04] -> 0xFF04 = -252)
        let modified = report.inspect(2);
        assert_eq!(modified.relation, ByteRelation::Modified);
        assert_eq!(modified.xor, Some(0xFC));
        assert_eq!(modified.diff_bits, Some(6));
        assert_eq!(modified.u16(Endianness::Little), Some((0x0403, 0x04FF)));
        assert_eq!(modified.i16(Endianness::Little), Some((0x0403, 0x04FF)));
        assert_eq!(
            modified.u32(Endianness::Little),
            Some((0x2010_0403, 0x2010_04FF))
        );
        assert_eq!(modified.u16(Endianness::Big), Some((0x0304, 0xFF04)));
        assert_eq!(modified.i16(Endianness::Big), Some((0x0304, -252)));
        assert_eq!(
            modified.u32(Endianness::Big),
            Some((0x0304_1020, 0xFF04_1020))
        );
        assert_eq!(
            modified.hunk.map(|h| (h.id, h.kind)),
            Some((1, HunkKind::Mod))
        );

        // Near EOF of shorter file: u16/i16 valid, u32 None
        let near_eof = report.inspect(4);
        assert_eq!(near_eof.u16(Endianness::Little), Some((0x2010, 0x2010)));
        assert_eq!(near_eof.u16(Endianness::Big), Some((0x1020, 0x1020)));
        assert_eq!(near_eof.i16(Endianness::Big), Some((0x1020, 0x1020)));
        assert_eq!(near_eof.u32(Endianness::Little), None);
        assert_eq!(near_eof.u32(Endianness::Big), None);

        // Added byte past left EOF
        let added = report.inspect(6);
        assert_eq!(added.left, None);
        assert_eq!(added.right, Some(0xAA));
        assert_eq!(added.relation, ByteRelation::Added);
        assert_eq!(added.xor, None);
        assert_eq!(added.diff_bits, None);
        assert_eq!(added.u16(Endianness::Little), None);
        assert_eq!(added.i16(Endianness::Little), None);
        assert_eq!(added.u32(Endianness::Little), None);
        assert_eq!(added.u16(Endianness::Big), None);
        assert_eq!(added.i16(Endianness::Big), None);
        assert_eq!(added.u32(Endianness::Big), None);
        assert_eq!(added.hunk.map(|h| h.id), Some(1));

        // Deleted byte past right EOF
        let del_report = DiffReport::compute(
            FileData::from_bytes("l.bin", vec![0x11, 0x22]),
            FileData::from_bytes("r.bin", vec![0x11]),
        );
        let deleted = del_report.inspect(1);
        assert_eq!(deleted.left, Some(0x22));
        assert_eq!(deleted.right, None);
        assert_eq!(deleted.relation, ByteRelation::Deleted);
        assert_eq!(deleted.xor, None);
        assert_eq!(
            deleted.hunk.map(|h| (h.id, h.kind)),
            Some((1, HunkKind::Del))
        );

        // Empty files inspect safely without underflow
        let empty_report = DiffReport::compute(
            FileData::from_bytes("a.bin", Vec::new()),
            FileData::from_bytes("b.bin", Vec::new()),
        );
        let empty = empty_report.inspect(0);
        assert_eq!(empty.left, None);
        assert_eq!(empty.right, None);
        assert_eq!(empty.relation, ByteRelation::Equal);
        assert_eq!(empty.xor, None);
        assert_eq!(empty.hunk, None);
    }

    #[test]
    fn hunk_traversal_searches_and_wraps_across_all_positions() {
        let identical = DiffReport::compute(
            FileData::from_bytes("a.bin", vec![0u8; 32]),
            FileData::from_bytes("b.bin", vec![0u8; 32]),
        );
        assert_eq!(identical.hunk_count(), 0);
        assert_eq!(identical.hunk_start(0), None);
        assert_eq!(identical.hunk_start(1), None);
        assert_eq!(identical.first_hunk_start(), None);
        assert_eq!(identical.next_hunk_start(0), None);
        assert_eq!(identical.prev_hunk_start(0), None);

        let left = vec![0u8; 128];
        let mut right = left.clone();
        // Hunk #1: 10..15, Hunk #2: 40..43, Hunk #3: 90..91
        right[10] = 1;
        right[14] = 1;
        right[40] = 2;
        right[42] = 2;
        right[90] = 3;

        let report = DiffReport::compute(
            FileData::from_bytes("a.bin", left),
            FileData::from_bytes("b.bin", right),
        );
        assert_eq!(report.hunk_count(), 3);
        assert_eq!(report.hunk_start(0), None);
        assert_eq!(report.hunk_start(1), Some(10));
        assert_eq!(report.hunk_start(2), Some(40));
        assert_eq!(report.hunk_start(3), Some(90));
        assert_eq!(report.hunk_start(4), None);
        assert_eq!(report.hunk_start(usize::MAX), None);
        assert_eq!(report.first_hunk_start(), Some(10));

        // Forward traversal: before first, at start, inside hunk, between hunks, at/after last
        assert_eq!(report.next_hunk_start(0), Some(10));
        assert_eq!(report.next_hunk_start(10), Some(40));
        assert_eq!(report.next_hunk_start(12), Some(40));
        assert_eq!(report.next_hunk_start(25), Some(40));
        assert_eq!(report.next_hunk_start(40), Some(90));
        assert_eq!(report.next_hunk_start(90), Some(10));
        assert_eq!(report.next_hunk_start(120), Some(10));

        // Backward traversal: before first, at/inside first, between hunks, inside second, after last
        assert_eq!(report.prev_hunk_start(0), Some(90));
        assert_eq!(report.prev_hunk_start(10), Some(90));
        assert_eq!(report.prev_hunk_start(14), Some(90));
        assert_eq!(report.prev_hunk_start(15), Some(10));
        assert_eq!(report.prev_hunk_start(39), Some(10));
        assert_eq!(report.prev_hunk_start(40), Some(10));
        assert_eq!(report.prev_hunk_start(42), Some(10));
        assert_eq!(report.prev_hunk_start(43), Some(40));
        assert_eq!(report.prev_hunk_start(90), Some(40));
        assert_eq!(report.prev_hunk_start(91), Some(90));
        assert_eq!(report.prev_hunk_start(127), Some(90));
    }

    #[test]
    fn find_string_matches_across_scopes_merges_sides_and_handles_edge_cases() {
        let left = b"alpha hello_world aaaa \xC3\xA9".to_vec();
        let right = b"beta  hello_world  aaaa foo".to_vec();
        let report = DiffReport::compute(
            FileData::from_bytes("l.bin", left),
            FileData::from_bytes("r.bin", right),
        );

        // Empty query and missing needle yield no matches.
        assert!(report.find_string("", SearchScope::Both).is_empty());
        assert!(report.find_string("missing", SearchScope::Both).is_empty());
        assert!(
            report
                .find_string(
                    "string_longer_than_both_files_combined_12345",
                    SearchScope::Both
                )
                .is_empty()
        );

        // Left-only and right-only matches respect scope filtering.
        let sm = |offset, side| SearchMatch {
            offset,
            left_offset: (side != MatchSide::Right).then_some(offset),
            right_offset: (side != MatchSide::Left).then_some(offset),
            side,
        };
        assert_eq!(
            report.find_string("alpha", SearchScope::Both),
            vec![sm(0, MatchSide::Left)]
        );
        assert_eq!(
            report.find_string("alpha", SearchScope::Left),
            vec![sm(0, MatchSide::Left)]
        );
        assert!(report.find_string("alpha", SearchScope::Right).is_empty());

        assert_eq!(
            report.find_string("foo", SearchScope::Both),
            vec![sm(24, MatchSide::Right)]
        );
        assert!(report.find_string("foo", SearchScope::Left).is_empty());

        // Same offset in both files merges into MatchSide::Both.
        assert_eq!(
            report.find_string("hello", SearchScope::Both),
            vec![sm(6, MatchSide::Both)]
        );

        // Non-overlapping repeated substring shifted by 1 byte between left (18, 20) and right (19, 21).
        assert_eq!(
            report.find_string("aa", SearchScope::Both),
            vec![
                sm(18, MatchSide::Left),
                sm(19, MatchSide::Right),
                sm(20, MatchSide::Left),
                sm(21, MatchSide::Right),
            ]
        );

        // Case-sensitive and UTF-8 bytes match accurately.
        assert!(report.find_string("HELLO", SearchScope::Both).is_empty());
        assert_eq!(
            report.find_string("é", SearchScope::Both),
            vec![sm(23, MatchSide::Left)]
        );

        // Scope cycling wraps cleanly in both directions.
        assert_eq!(SearchScope::Both.next(), SearchScope::Left);
        assert_eq!(SearchScope::Left.next(), SearchScope::Right);
        assert_eq!(SearchScope::Right.next(), SearchScope::Both);
        assert_eq!(SearchScope::Both.prev(), SearchScope::Right);
        assert_eq!(SearchScope::Right.prev(), SearchScope::Left);
        assert_eq!(SearchScope::Left.prev(), SearchScope::Both);

        // Orientation swap helpers flip Left <-> Right while keeping Both intact.
        assert_eq!(SearchScope::Both.swap(), SearchScope::Both);
        assert_eq!(SearchScope::Left.swap(), SearchScope::Right);
        assert_eq!(SearchScope::Right.swap(), SearchScope::Left);
        assert_eq!(MatchSide::Left.swap(), MatchSide::Right);
        assert_eq!(MatchSide::Right.swap(), MatchSide::Left);
        assert_eq!(MatchSide::Both.swap(), MatchSide::Both);
    }

    #[test]
    fn swap_sides_matches_recomputed_reversed_report_and_is_an_involution() {
        let mut left_bytes = vec![0u8; 64];
        left_bytes[16..28].copy_from_slice(b"version 1.0!");
        let mut right_bytes = left_bytes.clone();
        // MOD hunk at 2
        right_bytes[2] = 0xFF;
        // STR hunk at 24..28
        right_bytes[24..28].copy_from_slice(b"2.4?");
        // Mixed MOD+EOF-crossing hunk (modified at 62, appended at 64..66)
        right_bytes[62] = 0x77;
        right_bytes.extend_from_slice(&[0xAA, 0xBB]);
        // Separate pure ADD hunk after gap > 8 (indices 75..79)
        right_bytes.resize(79, 0x00);
        right_bytes[75..79].copy_from_slice(&[0xDE, 0xAD, 0xBE, 0xEF]);

        let cases = vec![
            (
                FileData::from_bytes("orig.bin", left_bytes),
                FileData::from_bytes("mod.bin", right_bytes),
            ),
            (
                FileData::from_bytes("empty.bin", Vec::new()),
                FileData::from_bytes("nonempty.bin", vec![1, 2, 3]),
            ),
            (
                FileData::from_bytes("same_a.bin", vec![9; 16]),
                FileData::from_bytes("same_b.bin", vec![9; 16]),
            ),
            (
                FileData::from_bytes("e1.bin", Vec::new()),
                FileData::from_bytes("e2.bin", Vec::new()),
            ),
        ];

        for (left, right) in cases {
            let original = DiffReport::compute(left.clone(), right.clone());
            let expected_reversed = DiffReport::compute(right, left);

            let mut swapped = original.clone();
            swapped.swap_sides();

            assert_eq!(swapped.left.name, expected_reversed.left.name);
            assert_eq!(swapped.right.name, expected_reversed.right.name);
            assert_eq!(swapped.left.bytes, expected_reversed.left.bytes);
            assert_eq!(swapped.right.bytes, expected_reversed.right.bytes);
            assert_eq!(swapped.left.hash, expected_reversed.left.hash);
            assert_eq!(swapped.right.hash, expected_reversed.right.hash);
            assert_eq!(swapped.hunks, expected_reversed.hunks);
            assert_eq!(swapped.counts, expected_reversed.counts);
            assert_eq!(
                swapped.total_changed_bytes,
                expected_reversed.total_changed_bytes
            );
            assert!((swapped.identical_pct - expected_reversed.identical_pct).abs() < f64::EPSILON);
            assert_eq!(swapped.size_delta, expected_reversed.size_delta);

            for off in 0..=swapped.max_len() {
                assert_eq!(swapped.inspect(off), expected_reversed.inspect(off));
            }

            // Swapping a second time restores the exact original report.
            swapped.swap_sides();
            assert_eq!(swapped.left.name, original.left.name);
            assert_eq!(swapped.right.name, original.right.name);
            assert_eq!(swapped.hunks, original.hunks);
            assert_eq!(swapped.counts, original.counts);
            assert_eq!(swapped.size_delta, original.size_delta);
        }
    }

    /// Naive reference implementation of the original byte-by-byte diff algorithm.
    fn naive_compute(left: &[u8], right: &[u8]) -> (Vec<Hunk>, HunkCounts, usize, f64, isize) {
        let max_len = left.len().max(right.len());
        let mut diff_offsets = Vec::new();
        for i in 0..max_len {
            let differ = match (left.get(i), right.get(i)) {
                (Some(a), Some(b)) => a != b,
                (None, None) => false,
                _ => true,
            };
            if differ {
                diff_offsets.push(i);
            }
        }
        let total_changed_bytes = diff_offsets.len();
        let identical_pct = if max_len == 0 {
            100.0
        } else {
            ((max_len - total_changed_bytes) as f64 / max_len as f64) * 100.0
        };
        let size_delta = right.len() as isize - left.len() as isize;

        let classify = |id: usize, start: usize, end: usize, changed_bytes: usize| -> Hunk {
            let mut has_add = false;
            let mut has_del = false;
            let mut printable = 0usize;
            let mut total_in_span = 0usize;
            for i in start..end {
                total_in_span += 1;
                match (left.get(i), right.get(i)) {
                    (None, Some(_)) => has_add = true,
                    (Some(_), None) => has_del = true,
                    (Some(&a), Some(&b)) => {
                        if is_printable_ascii(a) && is_printable_ascii(b) {
                            printable += 1;
                        }
                    }
                    (None, None) => {}
                }
            }
            let kind = if start >= left.len() && has_add {
                HunkKind::Add
            } else if start >= right.len() && has_del {
                HunkKind::Del
            } else if total_in_span >= 4 && printable * 2 >= total_in_span {
                HunkKind::Str
            } else {
                HunkKind::Mod
            };
            Hunk {
                id,
                start,
                end,
                kind,
                changed_bytes,
            }
        };

        let mut hunks = Vec::new();
        if let Some(&first) = diff_offsets.first() {
            let mut start = first;
            let mut prev = first;
            let mut count = 1usize;
            for &off in &diff_offsets[1..] {
                if off - prev <= 8 {
                    prev = off;
                    count += 1;
                } else {
                    hunks.push(classify(hunks.len() + 1, start, prev + 1, count));
                    start = off;
                    prev = off;
                    count = 1;
                }
            }
            hunks.push(classify(hunks.len() + 1, start, prev + 1, count));
        }

        let mut counts = HunkCounts::default();
        for h in &hunks {
            match h.kind {
                HunkKind::Mod => counts.modified += 1,
                HunkKind::Str => counts.string += 1,
                HunkKind::Add => counts.added += 1,
                HunkKind::Del => counts.deleted += 1,
            }
        }
        (
            hunks,
            counts,
            total_changed_bytes,
            identical_pct,
            size_delta,
        )
    }

    fn assert_matches_naive(left: &[u8], right: &[u8]) {
        let (exp_hunks, exp_counts, exp_changed, exp_pct, exp_delta) = naive_compute(left, right);
        let report = DiffReport::compute(
            FileData::from_bytes("l", left.to_vec()),
            FileData::from_bytes("r", right.to_vec()),
        );
        assert_eq!(report.hunks, exp_hunks);
        assert_eq!(report.counts, exp_counts);
        assert_eq!(report.total_changed_bytes, exp_changed);
        assert_eq!(report.identical_pct.to_bits(), exp_pct.to_bits());
        assert_eq!(report.size_delta, exp_delta);

        // Verify row_has_diff matches per-byte relation_at across multiple widths
        let max_len = report.max_len();
        for width in [0, 1, 4, 7, 8, 16] {
            for start in (0..=max_len + 2).step_by(width.max(1)) {
                let end = start.saturating_add(width).min(max_len);
                let expected = (start..end).any(|i| report.relation_at(i) != ByteRelation::Equal);
                assert_eq!(report.row_has_diff(start, width), expected);
            }
        }
    }

    #[test]
    fn optimized_compute_matches_naive_reference_on_tricky_boundaries() {
        // Empty and single-sided files of various sizes (aligned & unaligned)
        assert_matches_naive(&[], &[]);
        for len in [1, 2, 7, 8, 9, 63, 64, 65, 130] {
            assert_matches_naive(&[], &vec![0xAA; len]);
            assert_matches_naive(&vec![0xBB; len], &[]);
            assert_matches_naive(&vec![0x42; len], &vec![0x42; len]);
        }

        // Gap = 8 boundary (merges) vs gap = 9 (splits) across 8-byte and 64-byte word edges
        for &(a, b) in &[
            (0, 8),
            (0, 9),
            (7, 15),
            (7, 16),
            (56, 64),
            (56, 65),
            (63, 71),
            (63, 72),
            (62, 70),
            (62, 71),
        ] {
            let left = vec![0u8; 96];
            let mut right = left.clone();
            right[a] = 0x80;
            right[b] = 0xFF;
            assert_matches_naive(&left, &right);
        }

        // Hunk starting before common_len and crossing into Add/Del tail within gap <= 8 vs > 8
        for common_len in [8usize, 15, 64, 70] {
            for delta in 1..=10 {
                if delta > common_len {
                    continue;
                }
                let diff_pos = common_len - delta;
                let left = vec![b'A'; common_len];
                let mut right = left.clone();
                right[diff_pos] = b'Z';
                right.extend_from_slice(&[0x01, 0x02, 0x03, 0x04, 0x05]);
                assert_matches_naive(&left, &right);
                // Reversed tests Del tail crossing
                assert_matches_naive(&right, &left);
            }
        }

        // Every bit pattern in an 8-byte word (verifies SWAR count_nonzero_bytes_u64 carry safety)
        for mask in 0u16..256 {
            let left = [0u8; 16];
            let mut right = [0u8; 16];
            for bit in 0..8 {
                if (mask & (1 << bit)) != 0 {
                    right[bit] = if bit % 2 == 0 { 0x01 } else { 0x80 };
                    right[8 + bit] = 0xFF;
                }
            }
            assert_matches_naive(&left, &right);
        }

        // Deterministic pseudo-random fuzzing across diverse lengths, densities, and ASCII/binary
        let mut seed = 0x1234_5678_9ABC_DEF0u64;
        let mut next_u64 = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };

        for case in 0..160 {
            let l_len = (next_u64() as usize) % 260;
            let r_len = if case % 3 == 0 {
                l_len
            } else {
                (next_u64() as usize) % 260
            };
            let ascii_mode = case % 4 == 0;
            let mut left = vec![0u8; l_len];
            for b in &mut left {
                *b = if ascii_mode {
                    b' ' + (next_u64() as u8 % 95)
                } else {
                    next_u64() as u8
                };
            }
            let mut right = vec![0u8; r_len];
            let common = l_len.min(r_len);
            right[..common].copy_from_slice(&left[..common]);
            for b in &mut right[common..] {
                *b = next_u64() as u8;
            }
            let density = match case % 5 {
                0 => 0,
                1 => 2,
                2 => 10,
                3 => 50,
                _ => 100,
            };
            for b in &mut right[..common] {
                if (next_u64() % 100) < density {
                    *b ^= 1 | ((next_u64() as u8) & 0x7E);
                }
            }
            assert_matches_naive(&left, &right);
        }
    }

    #[test]
    fn fused_metadata_matches_naive_entropy_and_fnv1a_bit_for_bit() {
        let naive_entropy = |data: &[u8]| -> f64 {
            if data.is_empty() {
                return 0.0;
            }
            let mut counts = [0usize; 256];
            for &b in data {
                counts[b as usize] += 1;
            }
            let len = data.len() as f64;
            let mut entropy = 0.0;
            for &c in &counts {
                if c > 0 {
                    let p = c as f64 / len;
                    entropy -= p * p.log2();
                }
            }
            entropy
        };
        let naive_fnv1a = |data: &[u8]| -> u32 {
            let mut h: u32 = 0x811C_9DC5;
            for &b in data {
                h ^= u32::from(b);
                h = h.wrapping_mul(0x0100_0193);
            }
            h
        };

        let mut samples: Vec<Vec<u8>> = vec![
            Vec::new(),
            vec![0],
            vec![0xFF; 7],
            vec![0x00; 8],
            vec![0x55; 65],
            (0..=255).collect(),
        ];
        let mut s = 0xCAFE_BABEu64;
        for len in [1, 3, 7, 8, 9, 15, 16, 17, 63, 64, 257, 1024] {
            let mut buf = vec![0u8; len];
            for b in &mut buf {
                s = s.wrapping_mul(6364136223846793005).wrapping_add(1);
                *b = (s >> 32) as u8;
            }
            samples.push(buf);
        }

        for buf in samples {
            let fd = FileData::from_bytes("t", buf.clone());
            assert_eq!(fd.hash, naive_fnv1a(&buf));
            assert_eq!(fd.entropy.to_bits(), naive_entropy(&buf).to_bits());
        }
    }

    #[test]
    fn find_non_overlapping_matches_naive_across_swar_and_borrow_traps() {
        let naive_find = |haystack: &[u8], needle: &[u8]| -> Vec<usize> {
            let mut out = Vec::new();
            let nlen = needle.len();
            if nlen == 0 || nlen > haystack.len() {
                return out;
            }
            let limit = haystack.len() - nlen;
            let mut i = 0;
            while i <= limit {
                if &haystack[i..i + nlen] == needle {
                    out.push(i);
                    i += nlen;
                } else {
                    i += 1;
                }
            }
            out
        };

        // Borrow-trap sequences for Mycroft SWAR: 0x00 immediately followed by 0x01
        let trap: Vec<u8> = (0..128)
            .map(|i| match i % 5 {
                0 => 0x00,
                1 => 0x01,
                2 => 0x01,
                3 => 0xFF,
                _ => 0x00,
            })
            .collect();
        for needle in [
            &[0x00][..],
            &[0x01][..],
            &[0xFF][..],
            &[0x00, 0x01][..],
            &[0x01, 0x01][..],
            &[0x00, 0x01, 0x01][..],
            &[0x00, 0x01, 0x01, 0xFF, 0x00][..],
        ] {
            assert_eq!(
                find_non_overlapping(&trap, needle),
                naive_find(&trap, needle)
            );
        }

        // Repeated-byte non-overlapping transitions across 32-byte, 8-byte, and scalar regions
        for len in 0..80 {
            let hay = vec![b'a'; len];
            for nlen in 1..=9 {
                let needle = vec![b'a'; nlen];
                assert_eq!(
                    find_non_overlapping(&hay, &needle),
                    naive_find(&hay, &needle)
                );
            }
        }

        // Boundary matches right at 0, 31, 32, and EOF
        let mut hay = vec![0x11u8; 100];
        let pat = b"XYZ!";
        for &pos in &[0, 30, 31, 32, 63, 64, 96] {
            hay[pos..pos + 4].copy_from_slice(pat);
        }
        assert_eq!(find_non_overlapping(&hay, pat), naive_find(&hay, pat));
    }

    #[test]
    fn parse_hex_pattern_accepts_valid_formats_and_rejects_invalid_inputs() {
        use HexPatternByte::{Any, Exact};

        assert_eq!(
            parse_hex_pattern("DE AD BE EF"),
            Ok(vec![Exact(0xDE), Exact(0xAD), Exact(0xBE), Exact(0xEF)])
        );
        assert_eq!(
            parse_hex_pattern("deadbeef"),
            Ok(vec![Exact(0xDE), Exact(0xAD), Exact(0xBE), Exact(0xEF)])
        );
        assert_eq!(
            parse_hex_pattern("0xDE 0xAD 0XBE 0xef"),
            Ok(vec![Exact(0xDE), Exact(0xAD), Exact(0xBE), Exact(0xEF)])
        );
        assert_eq!(
            parse_hex_pattern("0xdeadbeef"),
            Ok(vec![Exact(0xDE), Exact(0xAD), Exact(0xBE), Exact(0xEF)])
        );
        assert_eq!(
            parse_hex_pattern("DE:AD-BE:EF"),
            Ok(vec![Exact(0xDE), Exact(0xAD), Exact(0xBE), Exact(0xEF)])
        );
        assert_eq!(
            parse_hex_pattern("  \t 0x00 ?? ** 0xFF \n "),
            Ok(vec![Exact(0x00), Any, Any, Exact(0xFF)])
        );
        assert_eq!(
            parse_hex_pattern("DE??BE**"),
            Ok(vec![Exact(0xDE), Any, Exact(0xBE), Any])
        );
        assert_eq!(parse_hex_pattern("??"), Ok(vec![Any]));
        assert_eq!(parse_hex_pattern("**"), Ok(vec![Any]));

        // Invalid inputs must return concise errors
        for bad in [
            "", "   ", "::-", "0x", "0X", "DE 0x AD", "A", "123", "0xA", "A B", "???", "?A", "A?",
            "*F", "?*", "GG", "12,34", "éé",
        ] {
            let err = parse_hex_pattern(bad).expect_err(&format!("expected error for '{bad}'"));
            assert!(!err.is_empty());
        }
    }

    #[test]
    fn find_hex_pattern_supports_exact_wildcards_scopes_and_matches_naive() {
        use HexPatternByte::{Any, Exact};

        let naive_pattern_find = |haystack: &[u8], pattern: &[HexPatternByte]| -> Vec<usize> {
            let mut out = Vec::new();
            let plen = pattern.len();
            if plen == 0 || plen > haystack.len() {
                return out;
            }
            let limit = haystack.len() - plen;
            let mut i = 0;
            while i <= limit {
                let ok = pattern.iter().enumerate().all(|(k, &p)| match p {
                    Exact(b) => haystack[i + k] == b,
                    Any => true,
                });
                if ok {
                    out.push(i);
                    i += plen;
                } else {
                    i += 1;
                }
            }
            out
        };

        let mut left = vec![0x00u8; 100];
        let mut right = vec![0x00u8; 100];
        // Plant borrow traps and pattern hits across 32-byte/8-byte/tail boundaries
        for i in 0..100 {
            left[i] = if i % 4 == 1 { 0x01 } else { 0x00 };
            right[i] = left[i];
        }
        // Left-only hit at 3
        left[3..7].copy_from_slice(&[0xDE, 0x11, 0xBE, 0x22]);
        // Both hit at 31 (straddling 32-byte boundary)
        left[31..35].copy_from_slice(&[0xDE, 0x99, 0xBE, 0x88]);
        right[31..35].copy_from_slice(&[0xDE, 0x77, 0xBE, 0x66]);
        // Right-only hit at 96 (EOF boundary)
        right[96..100].copy_from_slice(&[0xDE, 0xAA, 0xBE, 0xBB]);

        let report = DiffReport::compute(
            FileData::from_bytes("l", left.clone()),
            FileData::from_bytes("r", right.clone()),
        );

        // Empty pattern
        assert!(report.find_hex_pattern(&[], SearchScope::Both).is_empty());

        let sm = |offset, side| SearchMatch {
            offset,
            left_offset: (side != MatchSide::Right).then_some(offset),
            right_offset: (side != MatchSide::Left).then_some(offset),
            side,
        };

        // Multi-anchor wildcard pattern: DE ?? BE ??
        let pat = parse_hex_pattern("DE ?? BE **").unwrap();
        assert_eq!(
            report.find_hex_pattern(&pat, SearchScope::Both),
            vec![
                sm(3, MatchSide::Left),
                sm(31, MatchSide::Both),
                sm(96, MatchSide::Right),
            ]
        );
        assert_eq!(
            report.find_hex_pattern(&pat, SearchScope::Left),
            vec![sm(3, MatchSide::Left), sm(31, MatchSide::Left)]
        );
        assert_eq!(
            report.find_hex_pattern(&pat, SearchScope::Right),
            vec![sm(31, MatchSide::Right), sm(96, MatchSide::Right)]
        );

        // Single-anchor wildcard pattern (?? 0xDE ??)
        let single_anchor = parse_hex_pattern("?? DE ??").unwrap();
        assert_eq!(
            find_pattern_non_overlapping(&left, &single_anchor),
            naive_pattern_find(&left, &single_anchor)
        );
        assert_eq!(
            find_pattern_non_overlapping(&right, &single_anchor),
            naive_pattern_find(&right, &single_anchor)
        );

        // Identical multi-anchor wildcard pattern (0x00 ?? 0x00)
        let same_anchor = vec![Exact(0x00), Any, Exact(0x00)];
        assert_eq!(
            find_pattern_non_overlapping(&left, &same_anchor),
            naive_pattern_find(&left, &same_anchor)
        );

        // All-exact pattern delegates to fast exact path
        let exact_pat = parse_hex_pattern("DE 11 BE 22").unwrap();
        assert_eq!(
            report.find_hex_pattern(&exact_pat, SearchScope::Both),
            vec![sm(3, MatchSide::Left)]
        );

        // All-wildcard pattern matches non-overlapping strides
        let short_report = DiffReport::compute(
            FileData::from_bytes("l", vec![1, 2, 3, 4, 5]),
            FileData::from_bytes("r", vec![9, 8, 7]),
        );
        assert_eq!(
            short_report.find_hex_pattern(&[Any, Any], SearchScope::Both),
            vec![sm(0, MatchSide::Both), sm(2, MatchSide::Left)]
        );

        // Non-overlapping wildcard verification: ?? BB ?? on [AA, BB, AA, BB, AA] -> [0]
        let ov = vec![0xAA, 0xBB, 0xAA, 0xBB, 0xAA];
        let ov_pat = vec![Any, Exact(0xBB), Any];
        assert_eq!(find_pattern_non_overlapping(&ov, &ov_pat), vec![0]);

        // Empty haystack returns no matches for all pattern shapes
        assert!(find_pattern_non_overlapping(&[], &pat).is_empty());
        assert!(find_pattern_non_overlapping(&[], &single_anchor).is_empty());
        assert!(find_pattern_non_overlapping(&[], &[Any]).is_empty());

        // Dense overlapping candidates across 32-byte, 8-byte, and tail boundaries
        // exercising intra-block advances, cross-word skips, and block-jumping steps.
        let dense: Vec<u8> = (0..115)
            .map(|i| match i % 3 {
                0 => 0x00,
                1 => 0x01,
                _ => 0x00,
            })
            .collect();
        let dense_patterns = vec![
            vec![Any, Exact(0x01)],
            vec![Any, Exact(0x01), Any],
            vec![Any, Exact(0x00), Any, Any, Any, Any, Any, Any, Any, Any],
            vec![Exact(0x00), Any, Exact(0x00)],
            vec![Exact(0x00), Exact(0x01), Any, Exact(0x00)],
            vec![Exact(0x00), Any, Any, Any, Exact(0x01), Any, Any, Any, Any],
        ];
        for p in &dense_patterns {
            assert_eq!(
                find_pattern_non_overlapping(&dense, p),
                naive_pattern_find(&dense, p),
                "pattern={p:?}"
            );
        }
        // Long step (> 32) jumps cleanly past entire 32-byte blocks
        let mut long_pat = vec![Any; 35];
        long_pat[0] = Exact(0x00);
        long_pat[34] = Exact(0x01);
        assert_eq!(
            find_pattern_non_overlapping(&dense, &long_pat),
            naive_pattern_find(&dense, &long_pat)
        );
    }

    #[test]
    fn diff_minimap_covers_empty_identical_scaling_dominance_and_tie_breaks() {
        // Empty files & zero buckets
        let empty = DiffReport::compute(
            FileData::from_bytes("a", Vec::new()),
            FileData::from_bytes("b", Vec::new()),
        );
        assert!(empty.diff_minimap(0).is_empty());
        assert_eq!(empty.diff_minimap(8), vec![None; 8]);

        // Identical files
        let ident = DiffReport::compute(
            FileData::from_bytes("a", vec![1; 64]),
            FileData::from_bytes("b", vec![1; 64]),
        );
        assert!(ident.diff_minimap(0).is_empty());
        assert_eq!(ident.diff_minimap(10), vec![None; 10]);

        // max_len < buckets: 4 bytes mapped into 16 buckets, byte 0 modified -> buckets 0..4
        let small = DiffReport::compute(
            FileData::from_bytes("a", vec![0, 1, 2, 3]),
            FileData::from_bytes("b", vec![9, 1, 2, 3]),
        );
        let small_map = small.diff_minimap(16);
        assert_eq!(small_map.len(), 16);
        assert_eq!(&small_map[..4], &[Some(HunkKind::Mod); 4]);
        assert_eq!(&small_map[4..], &[None; 12]);

        // Separate buckets for Mod, Str, Add
        let mut left = vec![0u8; 100];
        left[40..50].copy_from_slice(b"hello_text");
        let mut right = left.clone();
        right[2] = 0xFF; // Mod in bucket 0 (0..12)
        right[40..48].copy_from_slice(b"WORLD_TX"); // Str in bucket 3..4
        right.extend_from_slice(&[0xAA; 20]); // Add at 100..120 -> buckets 8..10 (120 bytes / 12)
        let rep = DiffReport::compute(
            FileData::from_bytes("a", left),
            FileData::from_bytes("b", right),
        );
        let map = rep.diff_minimap(10);
        assert_eq!(map.len(), 10);
        assert_eq!(map[0], Some(HunkKind::Mod));
        assert_eq!(map[3], Some(HunkKind::Str));
        assert_eq!(map[8], Some(HunkKind::Add));
        assert_eq!(map[9], Some(HunkKind::Add));
        assert_eq!(map[1], None);

        // Equal overlap in the same bucket tie-breaks Mod > Str
        let mut l2 = vec![0u8; 100];
        l2[20..24].copy_from_slice(b"aaaa");
        let mut r2 = l2.clone();
        r2[0..4].copy_from_slice(&[1, 2, 3, 4]); // 4-byte Mod in bucket 0
        r2[20..24].copy_from_slice(b"bbbb"); // 4-byte Str in bucket 0
        let rep_tie =
            DiffReport::compute(FileData::from_bytes("a", l2), FileData::from_bytes("b", r2));
        assert_eq!(rep_tie.diff_minimap(1), vec![Some(HunkKind::Mod)]);

        // Larger overlap in the same bucket wins (10-byte Str beats 1-byte Mod)
        let mut l3 = vec![0u8; 100];
        l3[20..30].copy_from_slice(b"aaaaaaaaaa");
        let mut r3 = l3.clone();
        r3[0] = 0xFF; // 1-byte Mod
        r3[20..30].copy_from_slice(b"bbbbbbbbbb"); // 10-byte Str
        let rep_dom =
            DiffReport::compute(FileData::from_bytes("a", l3), FileData::from_bytes("b", r3));
        assert_eq!(rep_dom.diff_minimap(1), vec![Some(HunkKind::Str)]);
    }

    #[test]
    fn diff_rows_matches_row_has_diff_across_all_strides_including_sub_8() {
        let empty = DiffReport::compute(
            FileData::from_bytes("a", Vec::new()),
            FileData::from_bytes("b", Vec::new()),
        );
        assert!(empty.diff_rows(16).is_empty());
        assert!(empty.diff_rows(0).is_empty());

        let ident = DiffReport::compute(
            FileData::from_bytes("a", vec![7; 64]),
            FileData::from_bytes("b", vec![7; 64]),
        );
        assert!(ident.diff_rows(16).is_empty());

        // Single hunk spanning 0..9 with gap=8: bytes 4..8 (row 1 at stride=4) have NO diff!
        let left = vec![0u8; 32];
        let mut right = left.clone();
        right[0] = 1;
        right[8] = 1;
        let gap_rep = DiffReport::compute(
            FileData::from_bytes("a", left),
            FileData::from_bytes("b", right),
        );
        assert_eq!(gap_rep.hunk_count(), 1);
        assert_eq!(gap_rep.diff_rows(0), Vec::<usize>::new());
        assert_eq!(gap_rep.diff_rows(4), vec![0, 2]);
        assert_eq!(gap_rep.diff_rows(8), vec![0, 1]);
        assert_eq!(gap_rep.diff_rows(16), vec![0]);

        // Multi-hunk + EOF tail report checked exhaustively across strides 1..=32
        let l = vec![0u8; 80];
        let mut r = l.clone();
        r[1] = 1;
        r[7] = 1;
        r[20] = 1;
        r[21] = 1;
        r[63] = 1;
        r.extend_from_slice(&[9, 9, 9, 9, 9]);
        let rep = DiffReport::compute(FileData::from_bytes("a", l), FileData::from_bytes("b", r));
        for stride in [1, 2, 3, 4, 5, 7, 8, 12, 16, 32, 128] {
            let total_rows = rep.max_len().div_ceil(stride);
            let expected: Vec<usize> = (0..total_rows)
                .filter(|&row| rep.row_has_diff(row * stride, stride))
                .collect();
            assert_eq!(rep.diff_rows(stride), expected, "stride={stride}");
        }
    }

    #[test]
    fn aligned_mode_prevents_cascading_diffs_and_exposes_split_offsets_and_search() {
        let mut left = Vec::new();
        for i in 0..256u16 {
            left.push(((i * 37 + 13) & 0xFF) as u8);
        }
        left[120..126].copy_from_slice(b"MARKER");

        // Insert 4 bytes at offset 16 (interior ADD) and delete 3 bytes at offset 200 (interior DEL)
        let mut right = Vec::new();
        right.extend_from_slice(&left[..16]);
        right.extend_from_slice(&[0xDE, 0xAD, 0xBE, 0xEF]);
        right.extend_from_slice(&left[16..200]);
        right.extend_from_slice(&left[203..]);

        let mut report = DiffReport::compute(
            FileData::from_bytes("orig.bin", left.clone()),
            FileData::from_bytes("mod.bin", right.clone()),
        );
        // Offset mode suffers cascading diffs from offset 16 onward.
        assert_eq!(report.mode(), DiffMode::Offset);
        assert!(report.total_changed_bytes > 200);
        assert!(report.identical_pct < 25.0);

        // Switching to Aligned mode recovers all unchanged blocks and emits interior ADD + DEL hunks.
        report.set_mode(DiffMode::Aligned);
        assert_eq!(report.mode(), DiffMode::Aligned);
        assert_eq!(report.total_changed_bytes, 7);
        assert_eq!(report.counts.added, 1);
        assert_eq!(report.counts.deleted, 1);
        assert_eq!(report.counts.modified, 0);
        assert!(report.identical_pct > 97.0);
        assert_eq!(report.size_delta, 1);
        assert_eq!(report.aligned_len(), 260); // 256 left + 4 inserted

        // Inspect interior insertion gap at aligned pos 16.
        let ins = report.inspect(16);
        assert_eq!(ins.left_offset, None);
        assert_eq!(ins.right_offset, Some(16));
        assert!(ins.is_alignment_gap);
        assert_eq!(ins.relation, ByteRelation::Added);
        assert_eq!(ins.shift(), None);

        // Inspect shifted matching region ("MARKER" at left=120, right=124 -> aligned=124).
        let shifted_pos = report.aligned_pos_for_left(120).unwrap();
        assert_eq!(shifted_pos, 124);
        assert_eq!(report.aligned_pos_for_right(124), Some(124));
        let shifted = report.inspect(shifted_pos);
        assert_eq!(shifted.left_offset, Some(120));
        assert_eq!(shifted.right_offset, Some(124));
        assert_eq!(shifted.shift(), Some(4));
        assert_eq!(shifted.relation, ByteRelation::Equal);
        assert_eq!(
            shifted.u16(Endianness::Little).map(|(a, b)| a == b),
            Some(true)
        );
        assert_eq!(
            shifted.u32(Endianness::Little).map(|(a, b)| a == b),
            Some(true)
        );

        // Search merges shifted identical occurrences into a single MatchSide::Both entry!
        let matches = report.find_string("MARKER", SearchScope::Both);
        assert_eq!(
            matches,
            vec![SearchMatch {
                offset: 124,
                left_offset: Some(120),
                right_offset: Some(124),
                side: MatchSide::Both,
            }]
        );

        // Swap sides flips ADD <-> DEL and mirrors split offsets cleanly.
        let mut swapped = report.clone();
        swapped.swap_sides();
        assert_eq!(swapped.counts.added, 1);
        assert_eq!(swapped.counts.deleted, 1);
        assert_eq!(swapped.size_delta, -1);
        let sw_ins = swapped.inspect(16);
        assert_eq!(sw_ins.left_offset, Some(16));
        assert_eq!(sw_ins.right_offset, None);
        assert!(sw_ins.is_alignment_gap);
        assert_eq!(sw_ins.relation, ByteRelation::Deleted);
        let sw_shift = swapped.inspect(124);
        assert_eq!(sw_shift.left_offset, Some(124));
        assert_eq!(sw_shift.right_offset, Some(120));
        assert_eq!(sw_shift.shift(), Some(-4));

        // Round-trip back to Offset mode matches fresh computation.
        report.set_mode(DiffMode::Offset);
        let fresh = DiffReport::compute(
            FileData::from_bytes("orig.bin", left),
            FileData::from_bytes("mod.bin", right),
        );
        assert_eq!(report.total_changed_bytes, fresh.total_changed_bytes);
        assert_eq!(report.hunks, fresh.hunks);
    }

    #[test]
    fn fill_row_slots_matches_inspect_across_aligned_gaps_and_eof() {
        let left = b"0123456789ABCDEF0123456789ABCDEF".to_vec();
        let mut right = b"01234567".to_vec();
        right.extend_from_slice(b"XXXX");
        right.extend_from_slice(&left[8..]);

        let report = DiffReport::compute_with_mode(
            FileData::from_bytes("l", left),
            FileData::from_bytes("r", right),
            DiffMode::Aligned,
        );
        let mut buf = [AlignedSlot {
            pos: 0,
            left_offset: None,
            right_offset: None,
            left: None,
            right: None,
            relation: ByteRelation::Equal,
            is_gap: false,
        }; 16];

        let mut base = 0;
        while base < report.aligned_len() {
            let count = report.fill_row_slots(base, &mut buf);
            assert!(count > 0 && count <= 16);
            for slot in &buf[..count] {
                let insp = report.inspect(slot.pos);
                assert_eq!(slot.left_offset, insp.left_offset);
                assert_eq!(slot.right_offset, insp.right_offset);
                assert_eq!(slot.left, insp.left);
                assert_eq!(slot.right, insp.right);
                assert_eq!(slot.relation, insp.relation);
                assert_eq!(slot.is_gap, insp.is_alignment_gap);
            }
            base += 16;
        }
        assert_eq!(report.fill_row_slots(report.aligned_len(), &mut buf), 0);
    }
}
