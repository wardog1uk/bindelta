use std::collections::{HashMap, VecDeque};

/// Role of a contiguous segment in an [`Alignment`] between two binary files.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SegmentKind {
    /// Both files advance 1:1 (paired bytes may be equal or modified).
    Paired,
    /// Left has a gap (`None`); right advances by `len` bytes (`Added`).
    InsertRight,
    /// Left advances by `len` bytes; right has a gap (`None`) (`Deleted`).
    DeleteLeft,
}

/// Contiguous run in the unified aligned coordinate space (`0..aligned_len`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct AlignedSegment {
    pub aligned_start: usize,
    pub len: usize,
    pub left_start: usize,
    pub right_start: usize,
    pub kind: SegmentKind,
}

impl AlignedSegment {
    #[inline]
    pub(crate) const fn aligned_end(&self) -> usize {
        self.aligned_start + self.len
    }

    #[inline]
    pub(crate) const fn left_len(&self) -> usize {
        match self.kind {
            SegmentKind::Paired | SegmentKind::DeleteLeft => self.len,
            SegmentKind::InsertRight => 0,
        }
    }

    #[inline]
    pub(crate) const fn right_len(&self) -> usize {
        match self.kind {
            SegmentKind::Paired | SegmentKind::InsertRight => self.len,
            SegmentKind::DeleteLeft => 0,
        }
    }

    #[inline]
    pub(crate) const fn left_end(&self) -> usize {
        self.left_start + self.left_len()
    }

    #[inline]
    pub(crate) const fn right_end(&self) -> usize {
        self.right_start + self.right_len()
    }

    /// Whether an unmatched side in this segment represents an interior alignment gap
    /// rather than bytes appended/deleted past EOF.
    #[inline]
    pub(crate) const fn is_interior_gap(&self, left_len: usize, right_len: usize) -> bool {
        match self.kind {
            SegmentKind::Paired => false,
            SegmentKind::InsertRight => self.left_start < left_len,
            SegmentKind::DeleteLeft => self.right_start < right_len,
        }
    }
}

/// Compact run-length coordinate mapping between two binary byte slices.
///
/// Strict offset-to-offset mode is represented as an identity alignment with at most
/// two segments (`Paired` + optional EOF tail), while aligned mode inserts `InsertRight`
/// and `DeleteLeft` gap segments to resynchronize shifted matching blocks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Alignment {
    segments: Vec<AlignedSegment>,
    aligned_len: usize,
    left_len: usize,
    right_len: usize,
    identity: bool,
}

impl Alignment {
    /// Construct an O(1) strict offset-to-offset alignment for files of lengths
    /// `left_len` and `right_len`.
    pub(crate) fn offset(left_len: usize, right_len: usize) -> Self {
        let common = left_len.min(right_len);
        let mut segments = Vec::with_capacity(2);
        if common > 0 {
            segments.push(AlignedSegment {
                aligned_start: 0,
                len: common,
                left_start: 0,
                right_start: 0,
                kind: SegmentKind::Paired,
            });
        }
        if right_len > common {
            segments.push(AlignedSegment {
                aligned_start: common,
                len: right_len - common,
                left_start: common,
                right_start: common,
                kind: SegmentKind::InsertRight,
            });
        } else if left_len > common {
            segments.push(AlignedSegment {
                aligned_start: common,
                len: left_len - common,
                left_start: common,
                right_start: common,
                kind: SegmentKind::DeleteLeft,
            });
        }

        Self {
            segments,
            aligned_len: left_len.max(right_len),
            left_len,
            right_len,
            identity: true,
        }
    }

    /// Compute a sequence-aligned coordinate mapping between `left` and `right`
    /// using the 3-stage hybrid engine (prefix/suffix trim -> winnowing-minimizer
    /// seed-and-extend + collinear chaining -> bounded linear-space Myers with
    /// affine-gap substitution cleanup).
    pub(crate) fn compute(left: &[u8], right: &[u8]) -> Self {
        let mut builder = SegmentBuilder::new();
        align_region(left, right, 0, &mut builder);
        builder.finish(left.len(), right.len())
    }

    #[inline]
    pub(crate) fn segments(&self) -> &[AlignedSegment] {
        &self.segments
    }

    #[inline]
    pub(crate) const fn aligned_len(&self) -> usize {
        self.aligned_len
    }

    #[cfg(test)]
    #[inline]
    pub(crate) const fn left_len(&self) -> usize {
        self.left_len
    }

    #[cfg(test)]
    #[inline]
    pub(crate) const fn right_len(&self) -> usize {
        self.right_len
    }

    #[inline]
    pub(crate) const fn is_identity(&self) -> bool {
        self.identity
    }

    /// Locate the segment index covering `pos`, or `None` if `pos >= self.aligned_len`.
    #[inline]
    pub(crate) fn segment_index_at(&self, pos: usize) -> Option<usize> {
        if pos >= self.aligned_len {
            return None;
        }
        let idx = self.segments.partition_point(|s| s.aligned_end() <= pos);
        (idx < self.segments.len()).then_some(idx)
    }

    /// Locate the segment covering `pos`, or `None` if `pos >= self.aligned_len`.
    #[inline]
    pub(crate) fn segment_at(&self, pos: usize) -> Option<&AlignedSegment> {
        self.segment_index_at(pos).map(|idx| &self.segments[idx])
    }

    /// Map unified aligned coordinate `pos` to `(left_offset, right_offset)`.
    #[inline]
    pub(crate) fn map_pos(&self, pos: usize) -> (Option<usize>, Option<usize>) {
        if pos >= self.aligned_len {
            return (None, None);
        }
        if self.identity {
            return (
                (pos < self.left_len).then_some(pos),
                (pos < self.right_len).then_some(pos),
            );
        }
        let Some(seg) = self.segment_at(pos) else {
            return (None, None);
        };
        let delta = pos - seg.aligned_start;
        match seg.kind {
            SegmentKind::Paired => (Some(seg.left_start + delta), Some(seg.right_start + delta)),
            SegmentKind::InsertRight => (None, Some(seg.right_start + delta)),
            SegmentKind::DeleteLeft => (Some(seg.left_start + delta), None),
        }
    }

    /// Map a raw byte offset in the left file to its unified aligned coordinate in O(log S).
    #[inline]
    pub(crate) fn aligned_pos_for_left(&self, left_off: usize) -> Option<usize> {
        if left_off >= self.left_len {
            return None;
        }
        if self.identity {
            return Some(left_off);
        }
        let idx = self.segments.partition_point(|s| s.left_end() <= left_off);
        let seg = self.segments.get(idx)?;
        debug_assert!(
            seg.left_len() > 0 && left_off >= seg.left_start && left_off < seg.left_end()
        );
        Some(seg.aligned_start + (left_off - seg.left_start))
    }

    /// Map a raw byte offset in the right file to its unified aligned coordinate in O(log S).
    #[inline]
    pub(crate) fn aligned_pos_for_right(&self, right_off: usize) -> Option<usize> {
        if right_off >= self.right_len {
            return None;
        }
        if self.identity {
            return Some(right_off);
        }
        let idx = self
            .segments
            .partition_point(|s| s.right_end() <= right_off);
        let seg = self.segments.get(idx)?;
        debug_assert!(
            seg.right_len() > 0 && right_off >= seg.right_start && right_off < seg.right_end()
        );
        Some(seg.aligned_start + (right_off - seg.right_start))
    }

    /// Swap left and right coordinates in place in O(S) without recomputing alignment.
    pub(crate) fn swap_sides(&mut self) {
        std::mem::swap(&mut self.left_len, &mut self.right_len);
        for seg in &mut self.segments {
            std::mem::swap(&mut seg.left_start, &mut seg.right_start);
            seg.kind = match seg.kind {
                SegmentKind::Paired => SegmentKind::Paired,
                SegmentKind::InsertRight => SegmentKind::DeleteLeft,
                SegmentKind::DeleteLeft => SegmentKind::InsertRight,
            };
        }
    }
}

/// Coalescing builder guaranteeing contiguous `aligned_start`, `len > 0`, and full
/// left/right coverage invariants.
struct SegmentBuilder {
    segments: Vec<AlignedSegment>,
    aligned_pos: usize,
    left_pos: usize,
    right_pos: usize,
}

impl SegmentBuilder {
    fn new() -> Self {
        Self {
            segments: Vec::new(),
            aligned_pos: 0,
            left_pos: 0,
            right_pos: 0,
        }
    }

    #[inline]
    fn push(&mut self, kind: SegmentKind, len: usize) {
        if len == 0 {
            return;
        }
        if let Some(last) = self.segments.last_mut()
            && last.kind == kind
        {
            last.len += len;
        } else {
            self.segments.push(AlignedSegment {
                aligned_start: self.aligned_pos,
                len,
                left_start: self.left_pos,
                right_start: self.right_pos,
                kind,
            });
        }
        self.aligned_pos += len;
        match kind {
            SegmentKind::Paired => {
                self.left_pos += len;
                self.right_pos += len;
            }
            SegmentKind::InsertRight => {
                self.right_pos += len;
            }
            SegmentKind::DeleteLeft => {
                self.left_pos += len;
            }
        }
    }

    /// Pair `min(dl, dr)` bytes side-by-side and emit the remaining length delta as
    /// `InsertRight` or `DeleteLeft`.
    #[inline]
    fn push_paired_and_tail(&mut self, dl: usize, dr: usize) {
        let common = dl.min(dr);
        if common > 0 {
            self.push(SegmentKind::Paired, common);
        }
        if dr > common {
            self.push(SegmentKind::InsertRight, dr - common);
        } else if dl > common {
            self.push(SegmentKind::DeleteLeft, dl - common);
        }
    }

    fn finish(self, left_len: usize, right_len: usize) -> Alignment {
        debug_assert_eq!(self.left_pos, left_len);
        debug_assert_eq!(self.right_pos, right_len);

        let identity = self.segments.iter().all(|s| match s.kind {
            SegmentKind::Paired => {
                s.aligned_start == s.left_start && s.aligned_start == s.right_start
            }
            SegmentKind::InsertRight => {
                s.left_start == left_len && s.aligned_start == s.right_start
            }
            SegmentKind::DeleteLeft => {
                s.right_start == right_len && s.aligned_start == s.left_start
            }
        });

        Alignment {
            segments: self.segments,
            aligned_len: self.aligned_pos,
            left_len,
            right_len,
            identity,
        }
    }
}

// ---------------------------------------------------------------------------
// Stage 0: Fast u64 word-chunked common prefix & suffix trimming
// ---------------------------------------------------------------------------

#[inline]
fn common_prefix(a: &[u8], b: &[u8]) -> usize {
    let n = a.len().min(b.len());
    let a = &a[..n];
    let b = &b[..n];

    let (a_blocks, a_rem) = a.as_chunks::<64>();
    let (b_blocks, b_rem) = b.as_chunks::<64>();
    let mut off = 0usize;

    for (ab, bb) in a_blocks.iter().zip(b_blocks.iter()) {
        if ab != bb {
            let (aw, _) = ab.as_chunks::<8>();
            let (bw, _) = bb.as_chunks::<8>();
            for (i, (lw, rw)) in aw.iter().zip(bw.iter()).enumerate() {
                let xor = u64::from_le_bytes(*lw) ^ u64::from_le_bytes(*rw);
                if xor != 0 {
                    return off + i * 8 + (xor.trailing_zeros() >> 3) as usize;
                }
            }
        }
        off += 64;
    }

    let (a_words, a_tail) = a_rem.as_chunks::<8>();
    let (b_words, b_tail) = b_rem.as_chunks::<8>();
    for (lw, rw) in a_words.iter().zip(b_words.iter()) {
        let xor = u64::from_le_bytes(*lw) ^ u64::from_le_bytes(*rw);
        if xor != 0 {
            return off + (xor.trailing_zeros() >> 3) as usize;
        }
        off += 8;
    }

    for (i, (&x, &y)) in a_tail.iter().zip(b_tail.iter()).enumerate() {
        if x != y {
            return off + i;
        }
    }
    n
}

#[inline]
fn common_suffix(a: &[u8], b: &[u8]) -> usize {
    let n = a.len().min(b.len());
    let a = &a[a.len() - n..];
    let b = &b[b.len() - n..];

    let mut matched = 0usize;
    let mut pos = n;

    while pos >= 8 {
        pos -= 8;
        let lw = u64::from_le_bytes(a[pos..pos + 8].try_into().unwrap());
        let rw = u64::from_le_bytes(b[pos..pos + 8].try_into().unwrap());
        let xor = lw ^ rw;
        if xor != 0 {
            return matched + (xor.leading_zeros() >> 3) as usize;
        }
        matched += 8;
    }

    while pos > 0 {
        pos -= 1;
        if a[pos] != b[pos] {
            return matched;
        }
        matched += 1;
    }
    n
}

// ---------------------------------------------------------------------------
// Hybrid alignment dispatcher
// ---------------------------------------------------------------------------

const MYERS_DIRECT_LIMIT: usize = 4096;
const MAX_INDEXED_SEEDS: usize = 131_072;
const MAX_SEED_OCCURRENCES: usize = 8;
const MAX_MYERS_D: usize = 1024;
const MAX_RECURSION_DEPTH: usize = 5;
const MAX_ANCHORS: usize = 65_536;

fn align_region(left: &[u8], right: &[u8], depth: usize, out: &mut SegmentBuilder) {
    // Stage 0: Fast common prefix & suffix trimming.
    let prefix = common_prefix(left, right);
    if prefix > 0 {
        out.push(SegmentKind::Paired, prefix);
    }

    let l_after = &left[prefix..];
    let r_after = &right[prefix..];
    let suffix = common_suffix(l_after, r_after);

    let l_mid = &l_after[..l_after.len() - suffix];
    let r_mid = &r_after[..r_after.len() - suffix];

    if l_mid.is_empty() || r_mid.is_empty() {
        out.push_paired_and_tail(l_mid.len(), r_mid.len());
    } else if l_mid.len() + r_mid.len() <= MYERS_DIRECT_LIMIT {
        // Stage 2: Exact bounded linear-space Myers + binary affine-gap cleanup.
        align_small_myers(l_mid, r_mid, out);
    } else if depth >= MAX_RECURSION_DEPTH {
        out.push_paired_and_tail(l_mid.len(), r_mid.len());
    } else {
        // Stage 1: Winnowing-minimizer seed-and-extend + O(A log A) collinear chaining.
        let (k, min_anchor) = choose_seed_params(l_mid.len(), r_mid.len(), depth);
        let chain = find_anchor_chain(l_mid, r_mid, k, min_anchor);
        if chain.is_empty() {
            // Try one finer seed pass before falling back when starting coarse.
            if k > 8 && l_mid.len().max(r_mid.len()) <= 262_144 {
                let fine_chain = find_anchor_chain(l_mid, r_mid, 8, 8);
                if !fine_chain.is_empty() {
                    emit_chained_anchors(l_mid, r_mid, &fine_chain, depth + 1, out);
                } else {
                    out.push_paired_and_tail(l_mid.len(), r_mid.len());
                }
            } else {
                out.push_paired_and_tail(l_mid.len(), r_mid.len());
            }
        } else {
            emit_chained_anchors(l_mid, r_mid, &chain, depth + 1, out);
        }
    }

    if suffix > 0 {
        out.push(SegmentKind::Paired, suffix);
    }
}

fn choose_seed_params(l_len: usize, r_len: usize, depth: usize) -> (usize, usize) {
    let max_len = l_len.max(r_len);
    if depth == 0 && max_len > 65_536 {
        (16, 16)
    } else if max_len > 8_192 || depth <= 1 {
        (8, 8)
    } else {
        (4, 6)
    }
}

fn emit_chained_anchors(
    l_mid: &[u8],
    r_mid: &[u8],
    chain: &[Anchor],
    next_depth: usize,
    out: &mut SegmentBuilder,
) {
    let mut l_cur = 0usize;
    let mut r_cur = 0usize;

    for anchor in chain {
        debug_assert!(anchor.l_start >= l_cur && anchor.r_start >= r_cur);
        debug_assert_eq!(
            &l_mid[anchor.l_start..anchor.l_end()],
            &r_mid[anchor.r_start..anchor.r_end()]
        );

        let gap_l = &l_mid[l_cur..anchor.l_start];
        let gap_r = &r_mid[r_cur..anchor.r_start];
        if !gap_l.is_empty() || !gap_r.is_empty() {
            align_region(gap_l, gap_r, next_depth, out);
        }

        out.push(SegmentKind::Paired, anchor.len);
        l_cur = anchor.l_end();
        r_cur = anchor.r_end();
    }

    let tail_l = &l_mid[l_cur..];
    let tail_r = &r_mid[r_cur..];
    if !tail_l.is_empty() || !tail_r.is_empty() {
        align_region(tail_l, tail_r, next_depth, out);
    }
}

// ---------------------------------------------------------------------------
// Stage 1: Winnowing-minimizer seed-and-extend + O(A log A) collinear chaining
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Anchor {
    l_start: usize,
    r_start: usize,
    len: usize,
}

impl Anchor {
    #[inline]
    const fn l_end(&self) -> usize {
        self.l_start + self.len
    }

    #[inline]
    const fn r_end(&self) -> usize {
        self.r_start + self.len
    }

    #[inline]
    const fn diag(&self) -> isize {
        self.r_start as isize - self.l_start as isize
    }
}

#[inline(always)]
fn splitmix64(mut x: u64) -> u64 {
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^ (x >> 31)
}

#[inline(always)]
fn hash_kgram(data: &[u8], pos: usize, k: usize) -> u64 {
    match k {
        16 => {
            let a = u64::from_le_bytes(data[pos..pos + 8].try_into().unwrap());
            let b = u64::from_le_bytes(data[pos + 8..pos + 16].try_into().unwrap());
            splitmix64(a ^ splitmix64(b).rotate_left(17))
        }
        8 => splitmix64(u64::from_le_bytes(data[pos..pos + 8].try_into().unwrap())),
        4 => splitmix64(u64::from(u32::from_le_bytes(
            data[pos..pos + 4].try_into().unwrap(),
        ))),
        _ => unreachable!("unsupported k-gram size"),
    }
}

/// Extract deterministic winnowing minimizers `(hash, pos)` from `data`.
///
/// When `window <= 1`, emits every k-gram. When `window > 1`, guarantees that any exact
/// matching block of length `>= window + k - 1` produces at least one identical shared
/// minimizer while bounding emission rate to `<= ~2N / window` even on constant runs.
fn extract_minimizers(data: &[u8], k: usize, window: usize) -> Vec<(u64, u32)> {
    if data.len() < k {
        return Vec::new();
    }
    let count = data.len() - k + 1;

    if window <= 1 {
        let mut out = Vec::with_capacity(count);
        for i in 0..count {
            out.push((hash_kgram(data, i, k), i as u32));
        }
        return out;
    }

    let est = (count / window).saturating_mul(2).max(16);
    let mut out = Vec::with_capacity(est);
    let mut deque: VecDeque<(u64, u32)> = VecDeque::with_capacity(window + 1);
    let mut active_min: Option<(u64, u32)> = None;

    for i in 0..count {
        let h = hash_kgram(data, i, k);
        let pos = i as u32;

        while let Some(&(bh, _)) = deque.back() {
            if bh >= h {
                deque.pop_back();
            } else {
                break;
            }
        }
        deque.push_back((h, pos));

        let min_valid = i.saturating_add(1).saturating_sub(window) as u32;
        while let Some(&(_, fp)) = deque.front() {
            if fp < min_valid {
                deque.pop_front();
            } else {
                break;
            }
        }

        if i + 1 >= window {
            let &(front_h, front_p) = deque.front().unwrap();
            let keep_active = active_min.is_some_and(|(mh, mp)| mp >= min_valid && front_h >= mh);
            if !keep_active {
                active_min = Some((front_h, front_p));
                out.push((front_h, front_p));
            }
        }
    }

    out
}

const EMPTY_SLOT: u32 = u32::MAX;

#[derive(Clone, Copy)]
struct SeedBucket {
    hash: u64,
    head: u32,
    count: u16,
}

/// Zero-dependency flat open-addressed seed index capping repetitive k-grams at
/// `MAX_SEED_OCCURRENCES` to eliminate quadratic blowups on padding blocks.
struct SeedTable {
    buckets: Vec<SeedBucket>,
    mask: usize,
    occ_pos: Vec<u32>,
    occ_next: Vec<u32>,
}

impl SeedTable {
    fn build(seeds: &[(u64, u32)]) -> Self {
        let cap = (seeds.len().saturating_mul(2)).next_power_of_two().max(16);
        let mask = cap - 1;
        let mut buckets = vec![
            SeedBucket {
                hash: 0,
                head: EMPTY_SLOT,
                count: 0,
            };
            cap
        ];
        let mut occ_pos = Vec::with_capacity(seeds.len());
        let mut occ_next = Vec::with_capacity(seeds.len());

        for &(hash, pos) in seeds {
            let mut slot = (hash as usize) & mask;
            loop {
                let b = &mut buckets[slot];
                if b.count == 0 {
                    let idx = occ_pos.len() as u32;
                    occ_pos.push(pos);
                    occ_next.push(EMPTY_SLOT);
                    b.hash = hash;
                    b.head = idx;
                    b.count = 1;
                    break;
                }
                if b.hash == hash {
                    if (b.count as usize) < MAX_SEED_OCCURRENCES {
                        let idx = occ_pos.len() as u32;
                        occ_pos.push(pos);
                        occ_next.push(b.head);
                        b.head = idx;
                        b.count += 1;
                    } else if (b.count as usize) == MAX_SEED_OCCURRENCES {
                        // Mark as overly repetitive; lookup will ignore it.
                        b.count = (MAX_SEED_OCCURRENCES + 1) as u16;
                    }
                    break;
                }
                slot = (slot + 1) & mask;
            }
        }

        Self {
            buckets,
            mask,
            occ_pos,
            occ_next,
        }
    }

    #[inline]
    fn find_head(&self, hash: u64) -> Option<u32> {
        let mut slot = (hash as usize) & self.mask;
        loop {
            let b = self.buckets[slot];
            if b.count == 0 {
                return None;
            }
            if b.hash == hash {
                return ((b.count as usize) <= MAX_SEED_OCCURRENCES).then_some(b.head);
            }
            slot = (slot + 1) & self.mask;
        }
    }
}

fn find_anchor_chain(left: &[u8], right: &[u8], k: usize, min_anchor: usize) -> Vec<Anchor> {
    if left.len() < k || right.len() < k {
        return Vec::new();
    }

    let max_len = left.len().max(right.len());
    let window = (max_len / MAX_INDEXED_SEEDS).max(1);

    let l_seeds = extract_minimizers(left, k, window);
    let r_seeds = extract_minimizers(right, k, window);
    if l_seeds.is_empty() || r_seeds.is_empty() {
        return Vec::new();
    }

    let table = SeedTable::build(&l_seeds);
    let mut diag_max_l_end: HashMap<isize, usize> = HashMap::new();
    let mut anchors: Vec<Anchor> = Vec::new();

    for &(r_hash, r_pos_u32) in &r_seeds {
        let r_pos = r_pos_u32 as usize;
        let Some(mut cur) = table.find_head(r_hash) else {
            continue;
        };

        while cur != EMPTY_SLOT {
            let l_pos = table.occ_pos[cur as usize] as usize;
            cur = table.occ_next[cur as usize];

            let diag = r_pos as isize - l_pos as isize;
            if diag_max_l_end
                .get(&diag)
                .is_some_and(|&covered| covered > l_pos)
            {
                continue;
            }

            if left[l_pos..l_pos + k] != right[r_pos..r_pos + k] {
                continue;
            }

            let back = common_suffix(&left[..l_pos], &right[..r_pos]);
            let fwd = common_prefix(&left[l_pos + k..], &right[r_pos + k..]);
            let l_start = l_pos - back;
            let r_start = r_pos - back;
            let len = back + k + fwd;
            let l_end = l_start + len;

            diag_max_l_end
                .entry(diag)
                .and_modify(|e| {
                    if l_end > *e {
                        *e = l_end;
                    }
                })
                .or_insert(l_end);

            if len >= min_anchor {
                anchors.push(Anchor {
                    l_start,
                    r_start,
                    len,
                });
            }
        }
    }

    chain_anchors(anchors)
}

/// Fenwick tree supporting O(log N) prefix maximum queries over coordinate-compressed
/// `r_end` values for global collinear anchor chaining.
struct MaxFenwick {
    tree: Vec<(i64, usize)>,
}

impl MaxFenwick {
    fn new(n: usize) -> Self {
        Self {
            tree: vec![(i64::MIN, usize::MAX); n + 1],
        }
    }

    #[inline]
    fn update(&mut self, mut idx: usize, val: (i64, usize)) {
        idx += 1;
        while idx < self.tree.len() {
            if val.0 > self.tree[idx].0 {
                self.tree[idx] = val;
            }
            idx += idx.isolate_lowest_one();
        }
    }

    #[inline]
    fn query(&self, mut idx: usize) -> (i64, usize) {
        idx += 1;
        let mut best = (i64::MIN, usize::MAX);
        while idx > 0 {
            if self.tree[idx].0 > best.0 {
                best = self.tree[idx];
            }
            idx &= idx - 1;
        }
        best
    }
}

fn chain_anchors(mut anchors: Vec<Anchor>) -> Vec<Anchor> {
    if anchors.is_empty() {
        return anchors;
    }

    // Keep the longest anchors if an adversarial input produced an excessive candidate set.
    if anchors.len() > MAX_ANCHORS {
        anchors.select_nth_unstable_by(MAX_ANCHORS, |a, b| b.len.cmp(&a.len));
        anchors.truncate(MAX_ANCHORS);
    }

    // Sort by (l_start, r_start, longest first) and deduplicate exact starts.
    anchors.sort_unstable_by(|a, b| {
        a.l_start
            .cmp(&b.l_start)
            .then_with(|| a.r_start.cmp(&b.r_start))
            .then_with(|| b.len.cmp(&a.len))
    });
    anchors.dedup_by(|b, a| a.l_start == b.l_start && a.r_start == b.r_start);

    let n = anchors.len();
    const MATCH_WEIGHT: i64 = 16;
    const SHIFT_PENALTY: i64 = MATCH_WEIGHT * 3;
    const LOCAL_LOOKBACK: usize = 32;

    // Coordinate-compress all `r_end` values for O(log A) global non-overlapping queries.
    let mut r_coords: Vec<usize> = anchors.iter().map(Anchor::r_end).collect();
    r_coords.sort_unstable();
    r_coords.dedup();

    // Order indices by `l_end` so we release anchors into the Fenwick tree once `l_end <= cur.l_start`.
    let mut by_l_end: Vec<usize> = (0..n).collect();
    by_l_end.sort_unstable_by_key(|&i| anchors[i].l_end());

    let mut bit = MaxFenwick::new(r_coords.len());
    let mut diag_best: HashMap<isize, usize> = HashMap::new();
    let mut dp_score = vec![0i64; n];
    let mut parent = vec![usize::MAX; n];
    let mut trim_left = vec![0usize; n];
    let mut release_ptr = 0usize;

    let mut best_overall = 0usize;

    for i in 0..n {
        let cur = anchors[i];

        while release_ptr < n {
            let j = by_l_end[release_ptr];
            if anchors[j].l_end() > cur.l_start {
                break;
            }
            if let Ok(r_idx) = r_coords.binary_search(&anchors[j].r_end()) {
                bit.update(r_idx, (dp_score[j], j));
            }
            release_ptr += 1;
        }

        let mut best_s = cur.len as i64 * MATCH_WEIGHT;
        let mut best_p = usize::MAX;
        let mut best_ov = 0usize;

        // 1) Global best strictly non-overlapping predecessor via Fenwick tree.
        let r_rank = r_coords.partition_point(|&v| v <= cur.r_start);
        if r_rank > 0 {
            let (cand_base, j) = bit.query(r_rank - 1);
            if j != usize::MAX {
                let pen = if anchors[j].diag() == cur.diag() {
                    0
                } else {
                    SHIFT_PENALTY
                };
                let score = cand_base + cur.len as i64 * MATCH_WEIGHT - pen;
                if score > best_s {
                    best_s = score;
                    best_p = j;
                    best_ov = 0;
                }
            }
        }

        // 2) Best predecessor on the exact same diagonal (zero shift penalty).
        if let Some(&j) = diag_best.get(&cur.diag()) {
            let prev = anchors[j];
            if prev.l_end() <= cur.l_start && prev.r_end() <= cur.r_start {
                let score = dp_score[j] + cur.len as i64 * MATCH_WEIGHT;
                if score > best_s {
                    best_s = score;
                    best_p = j;
                    best_ov = 0;
                }
            }
        }

        // 3) Bounded local lookback allowing small trimmable repeat-boundary overlaps.
        let look_start = i.saturating_sub(LOCAL_LOOKBACK);
        for j in look_start..i {
            let prev = anchors[j];
            if prev.l_start >= cur.l_start || prev.r_start >= cur.r_start {
                continue;
            }
            let ov_l = prev.l_end().saturating_sub(cur.l_start);
            let ov_r = prev.r_end().saturating_sub(cur.r_start);
            let ov = ov_l.max(ov_r);
            if ov >= cur.len {
                continue;
            }
            let added = cur.len - ov;
            let pen = if prev.diag() == cur.diag() {
                0
            } else {
                SHIFT_PENALTY
            };
            let score = dp_score[j] + added as i64 * MATCH_WEIGHT - pen;
            if score > best_s {
                best_s = score;
                best_p = j;
                best_ov = ov;
            }
        }

        dp_score[i] = best_s;
        parent[i] = best_p;
        trim_left[i] = best_ov;

        diag_best
            .entry(cur.diag())
            .and_modify(|prev_idx| {
                if best_s > dp_score[*prev_idx] {
                    *prev_idx = i;
                }
            })
            .or_insert(i);

        if best_s > dp_score[best_overall] {
            best_overall = i;
        }
    }

    let mut chain = Vec::new();
    let mut cur = best_overall;
    while cur != usize::MAX {
        let mut a = anchors[cur];
        let ov = trim_left[cur];
        if ov > 0 {
            a.l_start += ov;
            a.r_start += ov;
            a.len -= ov;
        }
        if a.len > 0 {
            chain.push(a);
        }
        cur = parent[cur];
    }
    chain.reverse();
    chain
}

// ---------------------------------------------------------------------------
// Stage 2: Bounded linear-space Myers diff + binary affine-gap cleanup
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EditOp {
    Equal(usize),
    Delete(usize),
    Insert(usize),
}

fn push_op(ops: &mut Vec<EditOp>, op: EditOp) {
    match op {
        EditOp::Equal(0) | EditOp::Delete(0) | EditOp::Insert(0) => return,
        _ => {}
    }
    match (ops.last_mut(), op) {
        (Some(EditOp::Equal(a)), EditOp::Equal(b)) => *a += b,
        (Some(EditOp::Delete(a)), EditOp::Delete(b)) => *a += b,
        (Some(EditOp::Insert(a)), EditOp::Insert(b)) => *a += b,
        _ => ops.push(op),
    }
}

struct MyersScratch {
    vf: Vec<usize>,
    vb: Vec<usize>,
}

impl MyersScratch {
    fn new(max_d: usize) -> Self {
        let len = 2 * max_d + 3;
        Self {
            vf: vec![0; len],
            vb: vec![0; len],
        }
    }
}

/// Find the middle snake `(x0, y0, x1, y1)` of a shortest edit script between `a` and `b`
/// using Myers (1986) linear-space bidirectional search, bounded by `max_d`.
fn find_middle_snake(
    a: &[u8],
    b: &[u8],
    max_d: usize,
    scratch: &mut MyersScratch,
) -> Option<(usize, usize, usize, usize)> {
    let n = a.len();
    let m = b.len();
    let delta = n as isize - m as isize;
    let odd = (delta & 1) != 0;
    let max_steps = (n + m).div_ceil(2).min(max_d);
    let offset = (max_steps + 1) as isize;

    let vf = &mut scratch.vf;
    let vb = &mut scratch.vb;
    vf[offset as usize] = 0;
    vb[offset as usize] = 0;

    for d in 0..=max_steps {
        let d_i = d as isize;

        // Forward pass
        let mut k = -d_i;
        while k <= d_i {
            let k_idx = (k + offset) as usize;
            let mut x = if d == 0 {
                0
            } else if k == -d_i || (k != d_i && vf[k_idx - 1] < vf[k_idx + 1]) {
                vf[k_idx + 1]
            } else {
                vf[k_idx - 1] + 1
            };
            let mut y = (x as isize - k) as usize;
            let (x0, y0) = (x, y);

            while x < n && y < m && a[x] == b[y] {
                x += 1;
                y += 1;
            }
            vf[k_idx] = x;

            if odd && d > 0 {
                let c = delta - k;
                if c > -d_i && c < d_i {
                    let u = vb[(c + offset) as usize];
                    if x + u >= n {
                        return Some((x0, y0, x, y));
                    }
                }
            }

            k += 2;
        }

        // Reverse pass (u = n - x, v = m - y, c = u - v)
        let mut c = -d_i;
        while c <= d_i {
            let c_idx = (c + offset) as usize;
            let mut u = if d == 0 {
                0
            } else if c == -d_i || (c != d_i && vb[c_idx - 1] < vb[c_idx + 1]) {
                vb[c_idx + 1]
            } else {
                vb[c_idx - 1] + 1
            };
            let mut v = (u as isize - c) as usize;
            let (u0, v0) = (u, v);

            while u < n && v < m && a[n - 1 - u] == b[m - 1 - v] {
                u += 1;
                v += 1;
            }
            vb[c_idx] = u;

            if !odd {
                let k = delta - c;
                if k >= -d_i && k <= d_i {
                    let x_fwd = vf[(k + offset) as usize];
                    if x_fwd + u >= n {
                        return Some((n - u, m - v, n - u0, m - v0));
                    }
                }
            }

            c += 2;
        }
    }

    None
}

fn myers_rec(a: &[u8], b: &[u8], scratch: &mut MyersScratch, ops: &mut Vec<EditOp>) {
    let prefix = common_prefix(a, b);
    if prefix > 0 {
        push_op(ops, EditOp::Equal(prefix));
    }
    let a = &a[prefix..];
    let b = &b[prefix..];
    let suffix = common_suffix(a, b);
    let a_mid = &a[..a.len() - suffix];
    let b_mid = &b[..b.len() - suffix];

    if a_mid.is_empty() {
        push_op(ops, EditOp::Insert(b_mid.len()));
    } else if b_mid.is_empty() {
        push_op(ops, EditOp::Delete(a_mid.len()));
    } else if a_mid.len() == 1 && b_mid.len() == 1 {
        push_op(ops, EditOp::Delete(1));
        push_op(ops, EditOp::Insert(1));
    } else {
        let max_d = MAX_MYERS_D.min((a_mid.len() + b_mid.len()).div_ceil(2));
        match find_middle_snake(a_mid, b_mid, max_d, scratch) {
            Some((x0, y0, x1, y1))
                if !((x0 == 0 && y0 == 0 && x1 == 0 && y1 == 0)
                    || (x0 == a_mid.len()
                        && y0 == b_mid.len()
                        && x1 == a_mid.len()
                        && y1 == b_mid.len())) =>
            {
                myers_rec(&a_mid[..x0], &b_mid[..y0], scratch, ops);
                if x1 > x0 {
                    push_op(ops, EditOp::Equal(x1 - x0));
                }
                myers_rec(&a_mid[x1..], &b_mid[y1..], scratch, ops);
            }
            _ => {
                // Exceeded edit-distance budget: pair directly and emit tail.
                push_op(ops, EditOp::Delete(a_mid.len()));
                push_op(ops, EditOp::Insert(b_mid.len()));
            }
        }
    }

    if suffix > 0 {
        push_op(ops, EditOp::Equal(suffix));
    }
}

/// Affine-gap cost of a single non-equal edit block containing `del` left bytes and
/// `ins` right bytes (paired side-by-side into `min(del, ins)` substitutions plus one
/// gap of length `|del - ins|`).
#[inline]
const fn edit_block_cost(del: usize, ins: usize) -> usize {
    const SUBST_COST: usize = 2;
    const GAP_EXT: usize = 2;
    const GAP_OPEN: usize = 5;

    let paired = if del < ins { del } else { ins };
    let gap = del.abs_diff(ins);
    paired * SUBST_COST + if gap > 0 { GAP_OPEN + gap * GAP_EXT } else { 0 }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Token {
    Equal(usize),
    Diff { del: usize, ins: usize },
}

fn align_small_myers(left: &[u8], right: &[u8], out: &mut SegmentBuilder) {
    let max_d = MAX_MYERS_D.min((left.len() + right.len()).div_ceil(2));
    let mut scratch = MyersScratch::new(max_d);
    let mut ops = Vec::new();
    myers_rec(left, right, &mut scratch, &mut ops);

    // Collapse consecutive Delete/Insert ops into unified Diff blocks.
    let mut tokens: Vec<Token> = Vec::with_capacity(ops.len());
    for op in ops {
        match op {
            EditOp::Equal(n) => {
                if let Some(Token::Equal(prev)) = tokens.last_mut() {
                    *prev += n;
                } else {
                    tokens.push(Token::Equal(n));
                }
            }
            EditOp::Delete(n) => {
                if let Some(Token::Diff { del, .. }) = tokens.last_mut() {
                    *del += n;
                } else {
                    tokens.push(Token::Diff { del: n, ins: 0 });
                }
            }
            EditOp::Insert(n) => {
                if let Some(Token::Diff { ins, .. }) = tokens.last_mut() {
                    *ins += n;
                } else {
                    tokens.push(Token::Diff { del: 0, ins: n });
                }
            }
        }
    }

    // Pass A: Suppress spurious off-diagonal micro-matches (< 4 bytes) surrounded by
    // edits whenever dissolving them lowers or equals the affine-gap cost.
    const MIN_INTERNAL_MATCH: usize = 4;
    let mut cleaned: Vec<Token> = Vec::with_capacity(tokens.len());
    for tok in tokens {
        cleaned.push(tok);
        while cleaned.len() >= 3 {
            let n = cleaned.len();
            let (
                Token::Diff { del: d1, ins: i1 },
                Token::Equal(m),
                Token::Diff { del: d2, ins: i2 },
            ) = (cleaned[n - 3], cleaned[n - 2], cleaned[n - 1])
            else {
                break;
            };
            if m >= MIN_INTERNAL_MATCH {
                break;
            }
            let cost_keep = edit_block_cost(d1, i1) + edit_block_cost(d2, i2);
            let cost_dissolve = edit_block_cost(d1 + m + d2, i1 + m + i2);
            if cost_dissolve <= cost_keep {
                cleaned.truncate(n - 3);
                cleaned.push(Token::Diff {
                    del: d1 + m + d2,
                    ins: i1 + m + i2,
                });
            } else {
                break;
            }
        }
    }

    // Pass B: Emit Paired + excess InsertRight/DeleteLeft segments.
    for tok in cleaned {
        match tok {
            Token::Equal(n) => out.push(SegmentKind::Paired, n),
            Token::Diff { del, ins } => out.push_paired_and_tail(del, ins),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Verify every structural invariant on `alignment` for `(left, right)`:
    /// - contiguous `aligned_start` covering `0..aligned_len`
    /// - every segment has `len > 0` and no adjacent segments share `SegmentKind`
    /// - reconstructing `left` and `right` via segments matches original bytes 100%
    /// - `map_pos`, `aligned_pos_for_left`, and `aligned_pos_for_right` are exact inverses
    fn assert_alignment_invariants(left: &[u8], right: &[u8], alignment: &Alignment) {
        assert_eq!(alignment.left_len(), left.len());
        assert_eq!(alignment.right_len(), right.len());

        let mut expected_aligned = 0usize;
        let mut recon_left = Vec::with_capacity(left.len());
        let mut recon_right = Vec::with_capacity(right.len());

        for (idx, seg) in alignment.segments().iter().enumerate() {
            assert!(seg.len > 0, "segment {idx} has zero length");
            assert_eq!(seg.aligned_start, expected_aligned);
            if idx > 0 {
                assert_ne!(
                    alignment.segments()[idx - 1].kind,
                    seg.kind,
                    "adjacent uncoalesced segments at {idx}"
                );
            }
            assert_eq!(seg.left_start, recon_left.len());
            assert_eq!(seg.right_start, recon_right.len());

            match seg.kind {
                SegmentKind::Paired => {
                    recon_left.extend_from_slice(&left[seg.left_start..seg.left_end()]);
                    recon_right.extend_from_slice(&right[seg.right_start..seg.right_end()]);
                }
                SegmentKind::InsertRight => {
                    recon_right.extend_from_slice(&right[seg.right_start..seg.right_end()]);
                }
                SegmentKind::DeleteLeft => {
                    recon_left.extend_from_slice(&left[seg.left_start..seg.left_end()]);
                }
            }
            expected_aligned += seg.len;
        }

        assert_eq!(expected_aligned, alignment.aligned_len());
        assert_eq!(recon_left, left);
        assert_eq!(recon_right, right);

        // Exhaustive coordinate-mapping inverse check for reasonably sized inputs.
        if alignment.aligned_len() <= 8192 {
            for pos in 0..alignment.aligned_len() {
                let (lo, ro) = alignment.map_pos(pos);
                assert!(lo.is_some() || ro.is_some());
                if let Some(l) = lo {
                    assert_eq!(alignment.aligned_pos_for_left(l), Some(pos));
                }
                if let Some(r) = ro {
                    assert_eq!(alignment.aligned_pos_for_right(r), Some(pos));
                }
            }
            assert_eq!(alignment.map_pos(alignment.aligned_len()), (None, None));
            assert_eq!(alignment.aligned_pos_for_left(left.len()), None);
            assert_eq!(alignment.aligned_pos_for_right(right.len()), None);
        }
    }

    fn count_equal_slots(left: &[u8], right: &[u8], alignment: &Alignment) -> usize {
        let mut eq = 0usize;
        for seg in alignment.segments() {
            if seg.kind == SegmentKind::Paired {
                let ls = &left[seg.left_start..seg.left_end()];
                let rs = &right[seg.right_start..seg.right_end()];
                eq += ls.iter().zip(rs.iter()).filter(|(a, b)| a == b).count();
            }
        }
        eq
    }

    fn make_pseudo_random(len: usize, seed: u64) -> Vec<u8> {
        let mut state = seed;
        let mut out = Vec::with_capacity(len);
        for _ in 0..len {
            state = splitmix64(state.wrapping_add(0x9E37_79B9_7F4A_7C15));
            out.push((state & 0xFF) as u8);
        }
        out
    }

    #[test]
    fn empty_and_single_sided_inputs_preserve_invariants() {
        for (l, r) in [
            (Vec::new(), Vec::new()),
            (Vec::new(), vec![1, 2, 3]),
            (vec![4, 5, 6, 7], Vec::new()),
            (vec![0xAA], vec![0xAA]),
            (vec![0xAA], vec![0xBB]),
        ] {
            let off = Alignment::offset(l.len(), r.len());
            assert_alignment_invariants(&l, &r, &off);
            assert!(off.is_identity());

            let aligned = Alignment::compute(&l, &r);
            assert_alignment_invariants(&l, &r, &aligned);
        }
    }

    #[test]
    fn single_insertion_or_deletion_realigns_without_cascading_diffs() {
        let orig = make_pseudo_random(4096, 1);

        // Insert 5 bytes near the start
        let mut inserted = Vec::with_capacity(orig.len() + 5);
        inserted.extend_from_slice(&orig[..16]);
        inserted.extend_from_slice(&[0xDE, 0xAD, 0xBE, 0xEF, 0x42]);
        inserted.extend_from_slice(&orig[16..]);

        let al = Alignment::compute(&orig, &inserted);
        assert_alignment_invariants(&orig, &inserted, &al);
        assert_eq!(count_equal_slots(&orig, &inserted, &al), orig.len());
        assert_eq!(al.segments().len(), 3);
        assert_eq!(al.segments()[0].kind, SegmentKind::Paired);
        assert_eq!(al.segments()[1].kind, SegmentKind::InsertRight);
        assert_eq!(al.segments()[1].len, 5);
        assert!(al.segments()[1].is_interior_gap(orig.len(), inserted.len()));
        assert_eq!(al.segments()[2].kind, SegmentKind::Paired);

        // Delete 7 bytes from the middle
        let mut deleted = Vec::with_capacity(orig.len() - 7);
        deleted.extend_from_slice(&orig[..1000]);
        deleted.extend_from_slice(&orig[1007..]);

        let al_del = Alignment::compute(&orig, &deleted);
        assert_alignment_invariants(&orig, &deleted, &al_del);
        assert_eq!(count_equal_slots(&orig, &deleted, &al_del), deleted.len());
        assert_eq!(al_del.segments().len(), 3);
        assert_eq!(al_del.segments()[1].kind, SegmentKind::DeleteLeft);
        assert_eq!(al_del.segments()[1].len, 7);
    }

    #[test]
    fn multiple_scattered_insertions_deletions_and_net_zero_shift() {
        let orig = make_pseudo_random(3000, 42);
        let mut modified = Vec::new();
        modified.extend_from_slice(&orig[..200]);
        modified.extend_from_slice(b"INSERTED!"); // +9
        modified.extend_from_slice(&orig[200..900]);
        // delete 12 bytes at 900..912
        modified.extend_from_slice(&orig[912..1800]);
        modified.extend_from_slice(&[0x11, 0x22, 0x33]); // +3 (net size_delta == 0!)
        modified.extend_from_slice(&orig[1800..]);

        assert_eq!(orig.len(), modified.len());

        let al = Alignment::compute(&orig, &modified);
        assert_alignment_invariants(&orig, &modified, &al);
        assert_eq!(count_equal_slots(&orig, &modified, &al), orig.len() - 12);
    }

    #[test]
    fn modified_equal_length_struct_with_coincidental_zeros_stays_paired() {
        let left = vec![
            0x01, 0x02, 0x03, 0x04, // matching prefix
            0x10, 0x20, 0x00, 0x30, 0x40, 0x00, 0x50, 0x60, // modified 8-byte block
            0xA1, 0xA2, 0xA3, 0xA4, // matching suffix
        ];
        let right = vec![
            0x01, 0x02, 0x03, 0x04, // matching prefix
            0x99, 0x00, 0x88, 0x77, 0x66, 0x55, 0x00,
            0x44, // different 8-byte block with stray 0x00s
            0xA1, 0xA2, 0xA3, 0xA4, // matching suffix
        ];

        let al = Alignment::compute(&left, &right);
        assert_alignment_invariants(&left, &right, &al);
        // Must stay a single Paired segment with zero spurious 1-byte gaps.
        assert_eq!(al.segments().len(), 1);
        assert_eq!(al.segments()[0].kind, SegmentKind::Paired);
        assert_eq!(al.aligned_len(), left.len());
    }

    #[test]
    fn large_multi_shift_binary_realigns_via_winnowing_anchor_chain() {
        // 512 KiB file (> 128 KiB threshold so winnowing minimizers engage!)
        let orig = make_pseudo_random(512 * 1024, 99);
        let mut modified = Vec::with_capacity(orig.len() + 200);
        modified.extend_from_slice(&orig[..40_000]);
        modified.extend_from_slice(&[0xAA; 37]); // +37 bytes
        modified.extend_from_slice(&orig[40_000..200_000]);
        // delete 53 bytes
        modified.extend_from_slice(&orig[200_053..380_000]);
        modified.extend_from_slice(&[0xBB; 128]); // +128 bytes
        modified.extend_from_slice(&orig[380_000..]);

        let al = Alignment::compute(&orig, &modified);
        assert_alignment_invariants(&orig, &modified, &al);

        let eq = count_equal_slots(&orig, &modified, &al);
        assert_eq!(eq, orig.len() - 53);
    }

    #[test]
    fn large_repetitive_zero_regions_and_unrelated_random_files_finish_cleanly() {
        // Repetitive 0x00 padding with scattered edits
        let mut l_rep = vec![0u8; 160_000];
        for i in (0..160_000).step_by(40_000) {
            l_rep[i..i + 32].copy_from_slice(&make_pseudo_random(32, i as u64 + 7));
        }
        let mut r_rep = Vec::new();
        r_rep.extend_from_slice(&l_rep[..20_000]);
        r_rep.extend_from_slice(b"PATCH_HEADER_01");
        r_rep.extend_from_slice(&l_rep[20_000..90_000]);
        r_rep.extend_from_slice(&l_rep[90_020..]);

        let al_rep = Alignment::compute(&l_rep, &r_rep);
        assert_alignment_invariants(&l_rep, &r_rep, &al_rep);
        assert!(count_equal_slots(&l_rep, &r_rep, &al_rep) >= l_rep.len() - 64);

        // Completely unrelated high-entropy random files of different lengths
        let rand_a = make_pseudo_random(200_000, 111);
        let rand_b = make_pseudo_random(200_123, 222);
        let al_rand = Alignment::compute(&rand_a, &rand_b);
        assert_alignment_invariants(&rand_a, &rand_b, &al_rand);
    }

    #[test]
    fn swap_sides_mirrors_segments_and_coordinates() {
        let orig = make_pseudo_random(1024, 55);
        let mut modified = Vec::new();
        modified.extend_from_slice(&orig[..100]);
        modified.extend_from_slice(b"ABCD");
        modified.extend_from_slice(&orig[100..500]);
        modified.extend_from_slice(&orig[506..]);

        let al = Alignment::compute(&orig, &modified);
        let mut swapped = al.clone();
        swapped.swap_sides();
        assert_alignment_invariants(&modified, &orig, &swapped);

        for pos in 0..al.aligned_len() {
            let (l, r) = al.map_pos(pos);
            let (sl, sr) = swapped.map_pos(pos);
            assert_eq!((l, r), (sr, sl));
        }
    }
}
