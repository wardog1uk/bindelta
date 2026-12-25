use std::fs;
use std::io;
use std::path::Path;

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
        let entropy = shannon_entropy(&bytes);
        let hash = fnv1a_32(&bytes);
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
    /// Whether this match covers the requested pane (`true` for left, `false` for right).
    pub const fn matches_side(self, is_left: bool) -> bool {
        match self {
            Self::Left => is_left,
            Self::Right => !is_left,
            Self::Both => true,
        }
    }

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

/// A byte-offset match of a search query within a [`DiffReport`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SearchMatch {
    pub offset: usize,
    pub side: MatchSide,
}

/// Per-kind hunk totals.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct HunkCounts {
    pub modified: usize,
    pub string: usize,
    pub added: usize,
    pub deleted: usize,
}

/// Byte-level comparison snapshot at a single offset in a [`DiffReport`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OffsetInspection {
    pub offset: usize,
    pub left: Option<u8>,
    pub right: Option<u8>,
    pub relation: ByteRelation,
    pub xor: Option<u8>,
    pub diff_bits: Option<u32>,
    pub u16_le: Option<(u16, u16)>,
    pub u32_le: Option<(u32, u32)>,
    pub hunk: Option<Hunk>,
}

/// Full comparison report between two binary files.
#[derive(Debug, Clone)]
pub struct DiffReport {
    pub left: FileData,
    pub right: FileData,
    hunks: Vec<Hunk>,
    pub counts: HunkCounts,
    pub total_changed_bytes: usize,
    pub identical_pct: f64,
    pub size_delta: isize,
}

impl DiffReport {
    /// Compute a [`DiffReport`] comparing `left` and `right`.
    pub fn compute(left: FileData, right: FileData) -> Self {
        let max_len = left.bytes.len().max(right.bytes.len());
        let mut diff_offsets = Vec::new();
        for i in 0..max_len {
            let differ = match (left.bytes.get(i), right.bytes.get(i)) {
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
        let size_delta = right.bytes.len() as isize - left.bytes.len() as isize;

        let hunks = group_hunks(&left.bytes, &right.bytes, &diff_offsets);
        let mut counts = HunkCounts::default();
        for h in &hunks {
            match h.kind {
                HunkKind::Mod => counts.modified += 1,
                HunkKind::Str => counts.string += 1,
                HunkKind::Add => counts.added += 1,
                HunkKind::Del => counts.deleted += 1,
            }
        }

        Self {
            left,
            right,
            hunks,
            counts,
            total_changed_bytes,
            identical_pct,
            size_delta,
        }
    }

    /// Maximum byte length across both files.
    pub fn max_len(&self) -> usize {
        self.left.bytes.len().max(self.right.bytes.len())
    }

    /// Swap the left and right files in place, flipping directional metadata
    /// (`size_delta`, `Add`/`Del` hunk kinds, and added/deleted counts).
    pub fn swap_sides(&mut self) {
        std::mem::swap(&mut self.left, &mut self.right);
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

    /// Byte-level relationship at `offset`.
    pub fn relation_at(&self, offset: usize) -> ByteRelation {
        match (self.left.bytes.get(offset), self.right.bytes.get(offset)) {
            (Some(a), Some(b)) if a == b => ByteRelation::Equal,
            (Some(_), Some(_)) => ByteRelation::Modified,
            (None, Some(_)) => ByteRelation::Added,
            (Some(_), None) => ByteRelation::Deleted,
            (None, None) => ByteRelation::Equal,
        }
    }

    /// Whether any byte in `row_start..row_start + row_width` differs.
    pub fn row_has_diff(&self, row_start: usize, row_width: usize) -> bool {
        let end = row_start.saturating_add(row_width).min(self.max_len());
        (row_start..end).any(|i| self.relation_at(i) != ByteRelation::Equal)
    }

    /// Total number of grouped **Hunk**s in this **Diff Report**.
    pub fn hunk_count(&self) -> usize {
        self.hunks.len()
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

    /// Inspect byte values, XOR/bit delta, little-endian integer views, and containing **Hunk** at `offset`.
    pub fn inspect(&self, offset: usize) -> OffsetInspection {
        let left = self.left.bytes.get(offset).copied();
        let right = self.right.bytes.get(offset).copied();
        let relation = self.relation_at(offset);
        let xor = match (left, right) {
            (Some(a), Some(b)) => Some(a ^ b),
            _ => None,
        };
        let diff_bits = xor.map(u8::count_ones);
        let u16_le =
            read_u16_le(&self.left.bytes, offset).zip(read_u16_le(&self.right.bytes, offset));
        let u32_le =
            read_u32_le(&self.left.bytes, offset).zip(read_u32_le(&self.right.bytes, offset));
        let hunk = self.hunk_at(offset);

        OffsetInspection {
            offset,
            left,
            right,
            relation,
            xor,
            diff_bits,
            u16_le,
            u32_le,
            hunk,
        }
    }

    fn hunk_at(&self, offset: usize) -> Option<Hunk> {
        let idx = self.hunks.partition_point(|h| h.end <= offset);
        self.hunks.get(idx).copied().filter(|h| offset >= h.start)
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
        match scope {
            SearchScope::Left => find_non_overlapping(&self.left.bytes, needle)
                .into_iter()
                .map(|offset| SearchMatch {
                    offset,
                    side: MatchSide::Left,
                })
                .collect(),
            SearchScope::Right => find_non_overlapping(&self.right.bytes, needle)
                .into_iter()
                .map(|offset| SearchMatch {
                    offset,
                    side: MatchSide::Right,
                })
                .collect(),
            SearchScope::Both => {
                let left = find_non_overlapping(&self.left.bytes, needle);
                let right = find_non_overlapping(&self.right.bytes, needle);
                merge_search_matches(&left, &right)
            }
        }
    }
}

fn find_non_overlapping(haystack: &[u8], needle: &[u8]) -> Vec<usize> {
    let mut matches = Vec::new();
    let nlen = needle.len();
    if nlen == 0 || nlen > haystack.len() {
        return matches;
    }
    let first = needle[0];
    let limit = haystack.len() - nlen;
    let mut i = 0;
    while i <= limit {
        if haystack[i] == first && &haystack[i..i + nlen] == needle {
            matches.push(i);
            i += nlen;
        } else {
            i += 1;
        }
    }
    matches
}

fn merge_search_matches(left: &[usize], right: &[usize]) -> Vec<SearchMatch> {
    let mut out = Vec::with_capacity(left.len().max(right.len()));
    let (mut i, mut j) = (0, 0);
    while i < left.len() && j < right.len() {
        match left[i].cmp(&right[j]) {
            std::cmp::Ordering::Less => {
                out.push(SearchMatch {
                    offset: left[i],
                    side: MatchSide::Left,
                });
                i += 1;
            }
            std::cmp::Ordering::Greater => {
                out.push(SearchMatch {
                    offset: right[j],
                    side: MatchSide::Right,
                });
                j += 1;
            }
            std::cmp::Ordering::Equal => {
                out.push(SearchMatch {
                    offset: left[i],
                    side: MatchSide::Both,
                });
                i += 1;
                j += 1;
            }
        }
    }
    for &offset in &left[i..] {
        out.push(SearchMatch {
            offset,
            side: MatchSide::Left,
        });
    }
    for &offset in &right[j..] {
        out.push(SearchMatch {
            offset,
            side: MatchSide::Right,
        });
    }
    out
}

fn group_hunks(left: &[u8], right: &[u8], diff_offsets: &[usize]) -> Vec<Hunk> {
    let mut hunks = Vec::new();
    let Some(&first) = diff_offsets.first() else {
        return hunks;
    };

    let mut start = first;
    let mut prev = first;
    let mut count = 1usize;

    for &off in &diff_offsets[1..] {
        if off - prev <= 8 {
            prev = off;
            count += 1;
        } else {
            hunks.push(classify_hunk(
                hunks.len() + 1,
                left,
                right,
                start,
                prev + 1,
                count,
            ));
            start = off;
            prev = off;
            count = 1;
        }
    }
    hunks.push(classify_hunk(
        hunks.len() + 1,
        left,
        right,
        start,
        prev + 1,
        count,
    ));
    hunks
}

fn classify_hunk(
    id: usize,
    left: &[u8],
    right: &[u8],
    start: usize,
    end: usize,
    changed_bytes: usize,
) -> Hunk {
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
}

/// Shannon entropy in bits per byte (`0.0..=8.0`).
fn shannon_entropy(data: &[u8]) -> f64 {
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
}

/// Deterministic 32-bit FNV-1a digest.
fn fnv1a_32(data: &[u8]) -> u32 {
    let mut h: u32 = 0x811C_9DC5;
    for &b in data {
        h ^= u32::from(b);
        h = h.wrapping_mul(0x0100_0193);
    }
    h
}

fn read_u16_le(buf: &[u8], offset: usize) -> Option<u16> {
    let end = offset.checked_add(2)?;
    let slice = buf.get(offset..end)?;
    Some(u16::from_le_bytes([slice[0], slice[1]]))
}

fn read_u32_le(buf: &[u8], offset: usize) -> Option<u32> {
    let end = offset.checked_add(4)?;
    let slice = buf.get(offset..end)?;
    Some(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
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

        // Equal byte with full u16_le and u32_le views
        let eq = report.inspect(0);
        assert_eq!(eq.left, Some(0x01));
        assert_eq!(eq.right, Some(0x01));
        assert_eq!(eq.relation, ByteRelation::Equal);
        assert_eq!(eq.xor, Some(0x00));
        assert_eq!(eq.diff_bits, Some(0));
        assert_eq!(eq.u16_le, Some((0x0201, 0x0201)));
        assert_eq!(eq.u32_le, Some((0x0403_0201, 0x04FF_0201)));
        assert_eq!(eq.hunk, None);

        // Modified byte inside hunk #1 (0x03 ^ 0xFF = 0xFC -> 6 differing bits)
        let modified = report.inspect(2);
        assert_eq!(modified.relation, ByteRelation::Modified);
        assert_eq!(modified.xor, Some(0xFC));
        assert_eq!(modified.diff_bits, Some(6));
        assert_eq!(modified.u16_le, Some((0x0403, 0x04FF)));
        assert_eq!(modified.u32_le, Some((0x2010_0403, 0x2010_04FF)));
        assert_eq!(
            modified.hunk.map(|h| (h.id, h.kind)),
            Some((1, HunkKind::Mod))
        );

        // Near EOF of shorter file: u16_le valid, u32_le None
        let near_eof = report.inspect(4);
        assert_eq!(near_eof.u16_le, Some((0x2010, 0x2010)));
        assert_eq!(near_eof.u32_le, None);

        // Added byte past left EOF
        let added = report.inspect(6);
        assert_eq!(added.left, None);
        assert_eq!(added.right, Some(0xAA));
        assert_eq!(added.relation, ByteRelation::Added);
        assert_eq!(added.xor, None);
        assert_eq!(added.diff_bits, None);
        assert_eq!(added.u16_le, None);
        assert_eq!(added.u32_le, None);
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
        assert_eq!(
            report.find_string("alpha", SearchScope::Both),
            vec![SearchMatch {
                offset: 0,
                side: MatchSide::Left
            }]
        );
        assert_eq!(
            report.find_string("alpha", SearchScope::Left),
            vec![SearchMatch {
                offset: 0,
                side: MatchSide::Left
            }]
        );
        assert!(report.find_string("alpha", SearchScope::Right).is_empty());

        assert_eq!(
            report.find_string("foo", SearchScope::Both),
            vec![SearchMatch {
                offset: 24,
                side: MatchSide::Right
            }]
        );
        assert!(report.find_string("foo", SearchScope::Left).is_empty());

        // Same offset in both files merges into MatchSide::Both.
        assert_eq!(
            report.find_string("hello", SearchScope::Both),
            vec![SearchMatch {
                offset: 6,
                side: MatchSide::Both
            }]
        );

        // Non-overlapping repeated substring shifted by 1 byte between left (18, 20) and right (19, 21).
        assert_eq!(
            report.find_string("aa", SearchScope::Both),
            vec![
                SearchMatch {
                    offset: 18,
                    side: MatchSide::Left
                },
                SearchMatch {
                    offset: 19,
                    side: MatchSide::Right
                },
                SearchMatch {
                    offset: 20,
                    side: MatchSide::Left
                },
                SearchMatch {
                    offset: 21,
                    side: MatchSide::Right
                },
            ]
        );

        // Case-sensitive and UTF-8 bytes match accurately.
        assert!(report.find_string("HELLO", SearchScope::Both).is_empty());
        assert_eq!(
            report.find_string("é", SearchScope::Both),
            vec![SearchMatch {
                offset: 23,
                side: MatchSide::Left
            }]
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
}
