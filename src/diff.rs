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

impl HunkKind {
    /// Short 3-letter uppercase badge label.
    pub fn tag(self) -> &'static str {
        match self {
            HunkKind::Mod => "MOD",
            HunkKind::Str => "STR",
            HunkKind::Add => "ADD",
            HunkKind::Del => "DEL",
        }
    }
}

/// A grouped region of differing bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hunk {
    pub id: usize,
    pub start: usize,
    pub end: usize,
    pub kind: HunkKind,
    pub changed_bytes: usize,
}

/// Per-kind hunk totals.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct HunkCounts {
    pub modified: usize,
    pub string: usize,
    pub added: usize,
    pub deleted: usize,
}

/// Full comparison report between two binary files.
#[derive(Debug, Clone)]
pub struct DiffReport {
    pub left: FileData,
    pub right: FileData,
    pub hunks: Vec<Hunk>,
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

    /// Hex digit width required to render offsets cleanly (`4`, `6`, or `8`).
    pub fn offset_digits(&self) -> usize {
        let max_off = self.max_len().saturating_sub(1);
        if max_off <= 0xFFFF {
            4
        } else if max_off <= 0xFF_FFFF {
            6
        } else {
            8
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

    /// Find the hunk containing `offset`, if any.
    pub fn hunk_at(&self, offset: usize) -> Option<&Hunk> {
        self.hunks
            .iter()
            .find(|h| offset >= h.start && offset < h.end)
    }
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
pub fn shannon_entropy(data: &[u8]) -> f64 {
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
pub fn fnv1a_32(data: &[u8]) -> u32 {
    let mut h: u32 = 0x811C_9DC5;
    for &b in data {
        h ^= u32::from(b);
        h = h.wrapping_mul(0x0100_0193);
    }
    h
}

/// Read an unsigned little-endian 16-bit integer starting at `offset`.
pub fn read_u16_le(buf: &[u8], offset: usize) -> Option<u16> {
    let end = offset.checked_add(2)?;
    let slice = buf.get(offset..end)?;
    Some(u16::from_le_bytes([slice[0], slice[1]]))
}

/// Read an unsigned little-endian 32-bit integer starting at `offset`.
pub fn read_u32_le(buf: &[u8], offset: usize) -> Option<u32> {
    let end = offset.checked_add(4)?;
    let slice = buf.get(offset..end)?;
    Some(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

/// Whether `b` is a printable ASCII character (`0x20..=0x7E`).
pub fn is_printable_ascii(b: u8) -> bool {
    (0x20..=0x7E).contains(&b)
}

/// Printable ASCII representation of `b`, or `'.'` otherwise.
pub fn ascii_char(b: u8) -> char {
    if is_printable_ascii(b) {
        b as char
    } else {
        '.'
    }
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
        assert_eq!(both_empty.offset_digits(), 4);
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
    fn entropy_and_hash_behave_as_expected() {
        assert!((shannon_entropy(&[]) - 0.0).abs() < f64::EPSILON);
        assert!((shannon_entropy(&[0x42; 64]) - 0.0).abs() < f64::EPSILON);
        let uniform: Vec<u8> = (0..=255).collect();
        assert!((shannon_entropy(&uniform) - 8.0).abs() < 1e-9);

        assert_eq!(fnv1a_32(b"bindelta"), fnv1a_32(b"bindelta"));
        assert_ne!(fnv1a_32(b"bindelta"), fnv1a_32(b"bindeltb"));
    }
}
