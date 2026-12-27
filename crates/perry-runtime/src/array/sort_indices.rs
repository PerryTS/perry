//! Stable sort of pointer-free words: an index permutation for Arrays (the
//! caller keeps the source values rooted), the raw numbers or 64-bit lanes
//! themselves for TypedArrays.
//!
//! The structure is the standard library's driftsort: natural runs are found
//! and merged in powersort order, and stretches without long runs are sorted
//! by a stable quicksort. A partition compares every word with the same
//! pivot, so its comparator calls do not wait for each other; a merge step
//! cannot start its call before the previous answer is known.
//!
//! Below V8's minimum run length (64) both entries take V8's own steps
//! instead: binary insertion after the first natural run for Arrays (from the
//! second word on for `sort` of at most seven), a top-down merge sort for
//! TypedArrays. Their comparator calls, with their
//! arguments, are then the ones Node makes, so a comparator with no
//! consistent order gives Node's result there.
//!
//! Unlike slice::sort_by, inconsistent comparators cannot cause a panic or
//! lose elements: every step that moves words places each of them exactly
//! once whatever `le` answers, and every recursion shrinks its slice. The
//! caller also owns scratch so JS throws cannot leak Vecs.

/// Slices up to this length are sorted by `small_sort`.
const SMALL_SORT: usize = 32;
/// Merge steps between two checks for the end of a run or for one run winning
/// every step.
const BLOCK: usize = 8;

#[derive(Clone, Copy)]
struct Run {
    len: usize,
    sorted: bool,
}

/// A word the sort may keep in a register or a private buffer while user code
/// runs. The collector neither scans nor rewrites those places, so implement
/// this only for types that never hold a GC pointer or a boxed JS value.
pub(super) trait SortWord: Copy + Default {
    /// Typed-array kind whose pointer-free cell stores this word.
    const KIND: u8;
}
impl SortWord for u32 {
    const KIND: u8 = crate::typedarray_hook_slots::KIND_UINT32;
}
impl SortWord for u64 {
    const KIND: u8 = crate::typedarray_hook_slots::KIND_BIGUINT64;
}
/// Plain numbers read from a typed array, never a NaN-boxed reference.
impl SortWord for f64 {
    const KIND: u8 = crate::typedarray_hook_slots::KIND_FLOAT64;
}

/// Below this length both sorts take V8's steps exactly, comparator calls
/// and their arguments included, so a comparator with no consistent order
/// gives Node's result. It is V8's minimum run length: TimSort sorts a
/// shorter array as one run.
const SHORT: usize = 64;

/// TypedArray sort with caller-provided, equally-sized scratch. `le(a, b)`
/// compares the two words, treating equality as true. The result is a
/// permutation of the input even for inconsistent `le`, and no index or
/// assertion below depends on what `le` answers.
pub(super) fn sort_words<T: SortWord>(
    order: &mut [T],
    scratch: &mut [T],
    mut le: impl FnMut(T, T) -> bool,
) {
    let len = order.len();
    assert!(len <= u32::MAX as usize && scratch.len() >= len);
    let scratch = &mut scratch[..len];
    if len < SHORT {
        // V8 sorts a TypedArray with a comparator by a top-down merge sort
        // over two copies of the input.
        scratch.copy_from_slice(order);
        top_down_merge_sort(scratch, order, &mut le);
        return;
    }
    drift(order, scratch, len <= 2 * SMALL_SORT, &mut le);
}

/// Array sort of index words. `order(a, b)` is the comparator's answer for
/// (a, b) as a number, NaN already read as 0. Short slices of at most
/// `insertion_only_up_to` words skip the natural run. The result is a
/// permutation whatever `order` answers.
pub(super) fn sort_array_words<T: SortWord>(
    words: &mut [T],
    scratch: &mut [T],
    insertion_only_up_to: usize,
    mut order: impl FnMut(T, T) -> f64,
) {
    let len = words.len();
    assert!(len <= u32::MAX as usize && scratch.len() >= len);
    if len < SHORT {
        short_timsort(words, insertion_only_up_to, &mut order);
        return;
    }
    drift(
        words,
        &mut scratch[..len],
        len <= 2 * SMALL_SORT,
        &mut |a, b| order(a, b) <= 0.0,
    );
}

/// V8's Array sort below its minimum run length: count the natural run at the
/// start, reversing a strictly descending one, then insert every later word by
/// binary search, comparing it as the first argument. Up to
/// `insertion_only_up_to` words the run is skipped and insertion starts at the
/// second word.
fn short_timsort<T: SortWord>(
    v: &mut [T],
    insertion_only_up_to: usize,
    order: &mut impl FnMut(T, T) -> f64,
) {
    let len = v.len();
    if len < 2 {
        return;
    }
    let mut run = 1;
    if len > insertion_only_up_to {
        run = 2;
        let descending = order(v[1], v[0]) < 0.0;
        while run < len {
            let o = order(v[run], v[run - 1]);
            if descending == (o >= 0.0) {
                break;
            }
            run += 1;
        }
        if descending {
            v[..run].reverse();
        }
    }
    for start in run..len {
        let pivot = v[start];
        let (mut left, mut right) = (0, start);
        while left < right {
            let mid = left + (right - left) / 2;
            if order(pivot, v[mid]) < 0.0 {
                right = mid;
            } else {
                left = mid + 1;
            }
        }
        // GC_STORE_AUDIT(POINTER_FREE): see stable_partition.
        v.copy_within(left..start, left + 1);
        v[left] = pivot;
    }
}

/// V8's TypedArray merge sort: `source` and `target` hold the same words;
/// the sorted words end in `target`. Each half is sorted into `source` with
/// the roles swapped, then merged into `target`, the left word winning when
/// `le(left, right)`.
fn top_down_merge_sort<T: SortWord>(
    source: &mut [T],
    target: &mut [T],
    le: &mut impl FnMut(T, T) -> bool,
) {
    let len = target.len();
    if len < 2 {
        return;
    }
    let mid = len / 2;
    if mid > 1 {
        top_down_merge_sort(&mut target[..mid], &mut source[..mid], le);
    }
    if len - mid > 1 {
        top_down_merge_sort(&mut target[mid..], &mut source[mid..], le);
    }
    let (mut l, mut r) = (0, mid);
    for slot in target.iter_mut() {
        let take_left = l < mid && (r >= len || le(source[l], source[r]));
        // GC_STORE_AUDIT(POINTER_FREE): see stable_partition.
        *slot = if take_left { source[l] } else { source[r] };
        l += usize::from(take_left);
        r += usize::from(!take_left);
    }
}

/// Find natural runs of at least `min_good` words and merge runs in powersort
/// order. Without `eager`, stretches without such runs are collected into one
/// unsorted run and quicksorted only when a merge needs them sorted.
fn drift<T: SortWord>(
    v: &mut [T],
    scratch: &mut [T],
    eager: bool,
    le: &mut impl FnMut(T, T) -> bool,
) {
    let len = v.len();
    if len < 2 {
        return;
    }
    // Powersort node depth of the boundary between two runs: the first bit
    // in which the scaled midpoints of the runs differ.
    let scale = ((1u64 << 62) + len as u64 - 1) / len as u64;
    let depth = |left: usize, mid: usize, right: usize| {
        let x = (left + mid) as u64;
        let y = (mid + right) as u64;
        ((scale * x) ^ (scale * y)).leading_zeros() as u8
    };
    let min_good = if len <= 64 * 64 {
        (len - len / 2).min(64)
    } else {
        // 2^(ceil(log2 n) / 2), then one Newton step towards sqrt(n).
        let shift = (1 + (len | 1).ilog2()) / 2;
        ((1 << shift) + (len >> shift)) / 2
    };
    // Depths on the stack strictly increase and are below 64, so 66 entries
    // hold every stack whatever the run lengths are.
    let mut runs = [Run {
        len: 0,
        sorted: true,
    }; 66];
    let mut depths = [0u8; 66];
    let mut pending = 0;
    let mut prev = Run {
        len: 0,
        sorted: true,
    };
    let mut scan = 0;
    loop {
        let (next, next_depth) = if scan < len {
            let run = create_run(&mut v[scan..], scratch, min_good, eager, le);
            (run, depth(scan - prev.len, scan, scan + run.len))
        } else {
            (
                Run {
                    len: 0,
                    sorted: true,
                },
                0,
            )
        };
        while pending > 1 && depths[pending - 1] >= next_depth {
            let left = runs[pending - 1];
            let start = scan - left.len - prev.len;
            prev = logical_merge(&mut v[start..scan], scratch, left, prev, le);
            pending -= 1;
        }
        runs[pending] = prev;
        depths[pending] = next_depth;
        pending += 1;
        if scan >= len {
            break;
        }
        scan += next.len;
        prev = next;
    }
    if !prev.sorted {
        quicksort(v, scratch, 2 * (len | 1).ilog2(), None, le);
    }
}

fn create_run<T: SortWord>(
    v: &mut [T],
    scratch: &mut [T],
    min_good: usize,
    eager: bool,
    le: &mut impl FnMut(T, T) -> bool,
) -> Run {
    let len = v.len();
    if len >= min_good {
        let mut end = 2;
        let ascending = le(v[0], v[1]);
        while end < len && le(v[end - 1], v[end]) == ascending {
            end += 1;
        }
        if end >= min_good {
            // Strictly descending only: reversing equal elements would break
            // stability. NaN comparator results are equal upstream.
            if !ascending {
                v[..end].reverse();
            }
            return Run {
                len: end,
                sorted: true,
            };
        }
    }
    if eager {
        let n = len.min(SMALL_SORT);
        small_sort(&mut v[..n], scratch, le);
        Run {
            len: n,
            sorted: true,
        }
    } else {
        Run {
            len: min_good.min(len),
            sorted: false,
        }
    }
}

/// Two adjacent runs become one. Two unsorted runs stay unsorted; otherwise
/// both are sorted and merged.
fn logical_merge<T: SortWord>(
    v: &mut [T],
    scratch: &mut [T],
    left: Run,
    right: Run,
    le: &mut impl FnMut(T, T) -> bool,
) -> Run {
    let len = v.len();
    if !left.sorted && !right.sorted {
        return Run { len, sorted: false };
    }
    let (l, r) = v.split_at_mut(left.len);
    if !left.sorted {
        quicksort(l, scratch, 2 * (l.len() | 1).ilog2(), None, le);
    }
    if !right.sorted {
        quicksort(r, scratch, 2 * (r.len() | 1).ilog2(), None, le);
    }
    merge(v, scratch, left.len, le);
    Run { len, sorted: true }
}

/// Stable quicksort. `ancestor` is the pivot of the closest partition this
/// slice lies right of: when the new pivot is not above it, the slice is split
/// into words equal to the pivot, which are done, and the rest.
fn quicksort<T: SortWord>(
    mut v: &mut [T],
    scratch: &mut [T],
    mut limit: u32,
    mut ancestor: Option<T>,
    le: &mut impl FnMut(T, T) -> bool,
) {
    loop {
        let len = v.len();
        if len <= SMALL_SORT {
            small_sort(v, scratch, le);
            return;
        }
        if limit == 0 {
            // Bad pivots: a merge sort bounds the remaining work.
            drift(v, scratch, true, le);
            return;
        }
        limit -= 1;
        let pivot_pos = choose_pivot(v, le);
        let pivot = v[pivot_pos];
        let mut equal = matches!(ancestor, Some(a) if le(pivot, a));
        let mut left_len = 0;
        if !equal {
            // The pivot goes right, so the left part is shorter than v.
            left_len = stable_partition(v, scratch, pivot_pos, false, &mut |w| !le(pivot, w));
            equal = left_len == 0;
        }
        if equal {
            // The pivot goes left, so at least one word is done.
            let done = stable_partition(v, scratch, pivot_pos, true, &mut |w| le(w, pivot));
            v = &mut std::mem::take(&mut v)[done..];
            ancestor = None;
            continue;
        }
        let (l, r) = std::mem::take(&mut v).split_at_mut(left_len);
        quicksort(r, scratch, limit, Some(pivot), le);
        v = l;
    }
}

/// Pseudo-median of three, recursively of nine and more for long slices.
fn choose_pivot<T: SortWord>(v: &[T], le: &mut impl FnMut(T, T) -> bool) -> usize {
    fn median3<T: SortWord>(
        v: &[T],
        a: usize,
        b: usize,
        c: usize,
        le: &mut impl FnMut(T, T) -> bool,
    ) -> usize {
        let x = !le(v[b], v[a]);
        let y = !le(v[c], v[a]);
        if x == y {
            let z = !le(v[c], v[b]);
            if z ^ x { c } else { b }
        } else {
            a
        }
    }
    fn rec<T: SortWord>(
        v: &[T],
        a: usize,
        b: usize,
        c: usize,
        n: usize,
        le: &mut impl FnMut(T, T) -> bool,
    ) -> usize {
        let (mut a, mut b, mut c) = (a, b, c);
        if n * 8 >= 64 {
            let n8 = n / 8;
            a = rec(v, a, a + n8 * 4, a + n8 * 7, n8, le);
            b = rec(v, b, b + n8 * 4, b + n8 * 7, n8, le);
            c = rec(v, c, c + n8 * 4, c + n8 * 7, n8, le);
        }
        median3(v, a, b, c, le)
    }
    let n8 = v.len() / 8;
    if v.len() < 64 {
        median3(v, 0, n8 * 4, n8 * 7, le)
    } else {
        rec(v, 0, n8 * 4, n8 * 7, n8, le)
    }
}

/// Stable partition through scratch: the words for which `goes_left` holds
/// keep their order at the front, the others at the back. The pivot word is
/// not compared with itself. Returns the length of the front part. Each word
/// is stored once, to the next free slot of its side, whatever the answers.
fn stable_partition<T: SortWord>(
    v: &mut [T],
    scratch: &mut [T],
    pivot_pos: usize,
    pivot_goes_left: bool,
    goes_left: &mut impl FnMut(T) -> bool,
) -> usize {
    let len = v.len();
    assert!(pivot_pos < len && scratch.len() >= len);
    let src = v.as_mut_ptr();
    let dst = scratch.as_mut_ptr();
    let mut left = 0;
    // left <= i < len, so both candidate slots are below len.
    let mut place = |i: usize, w: T, l: bool| unsafe {
        let slot = std::hint::select_unpredictable(l, left, len - 1 - i + left);
        // GC_STORE_AUDIT(POINTER_FREE): SortWord admits only u32 source indices, raw u64 lanes and plain f64 numbers. All copies stay inside order/scratch; no GC pointers/JSValues enter these buffers.
        *dst.add(slot) = w;
        left += usize::from(l);
    };
    for i in 0..pivot_pos {
        let w = unsafe { *src.add(i) };
        place(i, w, goes_left(w));
    }
    place(pivot_pos, unsafe { *src.add(pivot_pos) }, pivot_goes_left);
    for i in pivot_pos + 1..len {
        let w = unsafe { *src.add(i) };
        place(i, w, goes_left(w));
    }
    // The front part is in order; the back part was written backwards.
    unsafe {
        // GC_STORE_AUDIT(POINTER_FREE): see above.
        std::ptr::copy_nonoverlapping(dst, src, left);
        for j in 0..len - left {
            *src.add(left + j) = *dst.add(len - 1 - j);
        }
    }
    left
}

/// Sort up to SMALL_SORT words: sorting networks of four or eight words
/// seed the two halves in scratch, insertion extends them, and one merge
/// writes the result back. Every step places each word exactly once.
fn small_sort<T: SortWord>(v: &mut [T], scratch: &mut [T], le: &mut impl FnMut(T, T) -> bool) {
    let len = v.len();
    assert!(len <= SMALL_SORT && scratch.len() >= len);
    if len < 8 {
        insertion_sort(v, le);
        return;
    }
    let src = v.as_mut_ptr();
    let dst = scratch.as_mut_ptr();
    let half = len / 2;
    // half >= 4, and half >= 8 when len >= 16.
    unsafe {
        let seeded = if len >= 16 {
            sort8(src, dst, le);
            sort8(src.add(half), dst.add(half), le);
            8
        } else {
            sort4(src, dst, le);
            sort4(src.add(half), dst.add(half), le);
            4
        };
        for (offset, n) in [(0, half), (half, len - half)] {
            let part = std::slice::from_raw_parts_mut(dst.add(offset), n);
            for i in seeded..n {
                // GC_STORE_AUDIT(POINTER_FREE): see stable_partition.
                part[i] = *src.add(offset + i);
                insert_tail(&mut part[..=i], le);
            }
        }
        merge_into(std::slice::from_raw_parts(dst, len), half, src, le);
    }
}

/// Plain insertion sort, for slices below eight words.
fn insertion_sort<T: SortWord>(v: &mut [T], le: &mut impl FnMut(T, T) -> bool) {
    for i in 1..v.len() {
        insert_tail(&mut v[..=i], le);
    }
}

/// Move the last word of `v` left past the words greater than it.
fn insert_tail<T: SortWord>(v: &mut [T], le: &mut impl FnMut(T, T) -> bool) {
    let mut i = v.len() - 1;
    let key = v[i];
    while i > 0 && !le(v[i - 1], key) {
        v[i] = v[i - 1];
        i -= 1;
    }
    v[i] = key;
}

/// Stable sort of the four words at `src` into `dst` by a network of five
/// comparisons. Each output is a different input whatever the answers.
unsafe fn sort4<T: SortWord>(src: *const T, dst: *mut T, le: &mut impl FnMut(T, T) -> bool) {
    // Selecting addresses rather than words keeps the choices in integer
    // registers, where they compile to conditional moves.
    use std::hint::select_unpredictable as pick;
    unsafe {
        let c1 = !le(*src, *src.add(1));
        let c2 = !le(*src.add(2), *src.add(3));
        let a = src.add(usize::from(c1));
        let b = src.add(usize::from(!c1));
        let c = src.add(2 + usize::from(c2));
        let d = src.add(2 + usize::from(!c2));
        let c3 = !le(*a, *c);
        let c4 = !le(*b, *d);
        let min = pick(c3, c, a);
        let max = pick(c4, b, d);
        let unknown_left = pick(c3, a, pick(c4, c, b));
        let unknown_right = pick(c4, d, pick(c3, b, c));
        let c5 = !le(*unknown_left, *unknown_right);
        let lo = pick(c5, unknown_right, unknown_left);
        let hi = pick(c5, unknown_left, unknown_right);
        // GC_STORE_AUDIT(POINTER_FREE): see stable_partition.
        *dst = *min;
        *dst.add(1) = *lo;
        *dst.add(2) = *hi;
        *dst.add(3) = *max;
    }
}

/// Two four-word networks and a merge.
unsafe fn sort8<T: SortWord>(src: *const T, dst: *mut T, le: &mut impl FnMut(T, T) -> bool) {
    let mut tmp = [T::default(); 8];
    unsafe {
        sort4(src, tmp.as_mut_ptr(), le);
        sort4(src.add(4), tmp.as_mut_ptr().add(4), le);
        merge_into(&tmp, 4, dst, le);
    }
}

/// Merge the sorted runs `src[..mid]` and `src[mid..]` into `dst`, which does
/// not overlap `src`, the left run winning ties. Each step stores one word
/// and advances one cursor.
unsafe fn merge_into<T: SortWord>(
    src: &[T],
    mid: usize,
    dst: *mut T,
    le: &mut impl FnMut(T, T) -> bool,
) {
    let len = src.len();
    let (mut l, mut r, mut d) = (0, mid, 0);
    while l < mid && r < len {
        let left_wins = le(src[l], src[r]);
        // GC_STORE_AUDIT(POINTER_FREE): see stable_partition.
        unsafe { *dst.add(d) = src[std::hint::select_unpredictable(left_wins, l, r)] };
        l += usize::from(left_wins);
        r += usize::from(!left_wins);
        d += 1;
    }
    // d = l + r - mid, so the rest of either run fills [d, len).
    let (from, n) = if l < mid { (l, mid - l) } else { (r, len - r) };
    // GC_STORE_AUDIT(POINTER_FREE): see stable_partition.
    unsafe { std::ptr::copy_nonoverlapping(src.as_ptr().add(from), dst.add(d), n) };
}

/// Merge the sorted runs `v[..mid]` and `v[mid..]`, the left run winning ties.
fn merge<T: SortWord>(
    v: &mut [T],
    scratch: &mut [T],
    mid: usize,
    le: &mut impl FnMut(T, T) -> bool,
) {
    let end = v.len();
    assert!(0 < mid && mid < end && scratch.len() >= mid);
    if le(v[mid - 1], v[mid]) {
        return;
    }
    // Every pointer below that is written through comes from `base`.
    let base = v.as_mut_ptr();
    let save = scratch.as_mut_ptr();
    // Only the left run needs a snapshot. While it has unconsumed values,
    // dest < right, so forward stores cannot overwrite the right run's next
    // unread word. Once the left run is empty, the right tail is in place.
    unsafe {
        // GC_STORE_AUDIT(POINTER_FREE): see stable_partition.
        std::ptr::copy_nonoverlapping(base, save, mid);
    }
    // left walks the snapshot of [0, mid), right walks [mid, end), and
    // dest = (left words taken) + (right words taken), so dest is below right
    // by exactly the number of left words not yet taken. Every step takes one
    // word from one side and the loop stops when a side is empty, so the
    // result is a permutation whatever `le` answers. The comparator receives
    // copies and cannot reach the cursors or the privately borrowed buffers.
    unsafe {
        let mut left = save.cast_const();
        let left_end = left.add(mid);
        let mut right = base.add(mid);
        let right_end = base.add(end);
        let mut dest = base;
        while left != left_end && right != right_end {
            let left_rest = left_end.offset_from_unsigned(left);
            let right_rest = right_end.offset_from_unsigned(right);
            // Neither side can run out within a block, so a step needs no end
            // check. It has no branch on the answer either: on random data
            // that branch would be mispredicted every other time.
            let block = left_rest.min(right_rest).min(BLOCK);
            // Minus the number of left words not yet taken.
            let mut below_end = left_rest.wrapping_neg();
            for _ in 0..block {
                let l = left_end.wrapping_add(below_end);
                let left_wins = le(*l, *right);
                let next = std::hint::select_unpredictable(left_wins, l, right.cast_const());
                // GC_STORE_AUDIT(POINTER_FREE): see stable_partition.
                *right.wrapping_add(below_end) = *next;
                below_end = below_end.wrapping_add(usize::from(left_wins));
                right = right.add(usize::from(!left_wins));
            }
            let taken = left_rest - below_end.wrapping_neg();
            left = left.add(taken);
            dest = dest.add(block);
            // When one run wins a whole block, find its next words with
            // exponential then binary search. This helps clustered and
            // duplicate-heavy data without imposing a binary search on each
            // random-data comparison.
            if block < BLOCK || left == left_end || right == right_end {
                continue;
            }
            if taken == BLOCK {
                let rest = std::slice::from_raw_parts(left, left_end.offset_from_unsigned(left));
                let r = *right;
                let take = gallop_prefix(rest, |item| le(item, r));
                // take <= rest.len(), so dest + take <= right.
                // GC_STORE_AUDIT(POINTER_FREE): see stable_partition.
                std::ptr::copy_nonoverlapping(left, dest, take);
                left = left.add(take);
                dest = dest.add(take);
            } else if taken == 0 {
                let rest = std::slice::from_raw_parts(right, right_end.offset_from_unsigned(right));
                // Strictly less on the right: ties stay behind the left run.
                let l = *left;
                let take = gallop_prefix(rest, |item| !le(l, item));
                // Source and destination can overlap; copy is a memmove.
                // GC_STORE_AUDIT(POINTER_FREE): see stable_partition.
                std::ptr::copy(right, dest, take);
                right = right.add(take);
                dest = dest.add(take);
            }
        }
        // Either the left run is empty, and this copies nothing, or the right
        // run is and the remaining left words end exactly at `end`. The two
        // buffers are separate mutable slices, so they do not overlap.
        // GC_STORE_AUDIT(POINTER_FREE): see stable_partition.
        std::ptr::copy_nonoverlapping(left, dest, left_end.offset_from_unsigned(left));
    }
}

fn gallop_prefix<T: Copy>(values: &[T], mut belongs: impl FnMut(T) -> bool) -> usize {
    let (mut lo, mut probe) = (0, 0usize);
    while probe < values.len() && belongs(values[probe]) {
        lo = probe + 1;
        probe = probe.saturating_mul(2).saturating_add(1);
    }
    let mut hi = probe.min(values.len());
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        // lo < hi <= values.len() implies lo <= mid < values.len().
        if belongs(unsafe { *values.get_unchecked(mid) }) {
            lo = mid + 1;
        } else {
            hi = mid;
        }
    }
    lo
}

#[cfg(test)]
mod tests {
    use super::{sort_array_words, sort_words};

    /// Both entries must give the stable order; returns the TypedArray entry's
    /// comparator calls.
    fn check(values: &[i32]) -> usize {
        let mut actual: Vec<u32> = (0..values.len() as u32).collect();
        let mut expected = actual.clone();
        expected.sort_by_key(|&i| values[i as usize]);
        let mut array = actual.clone();
        let mut calls = 0;
        sort_words(&mut actual, &mut vec![0; values.len()], |a, b| {
            calls += 1;
            values[a as usize] <= values[b as usize]
        });
        assert_eq!(actual, expected, "stable order for length {}", values.len());
        sort_array_words(&mut array, &mut vec![0; values.len()], 7, |a, b| {
            f64::from(values[a as usize]) - f64::from(values[b as usize])
        });
        assert_eq!(
            array,
            expected,
            "stable Array order for length {}",
            values.len()
        );
        calls
    }

    #[test]
    fn short_arrays_take_v8_steps() {
        // V8 (Node 26) call sequences for [30, 1, 52, 23, 74, 45, 16, 67]
        // and for five ascending words, recorded from node.
        let v = [30, 1, 52, 23, 74, 45, 16, 67];
        let mut words: Vec<u32> = (0..8).collect();
        let mut seen = Vec::new();
        sort_array_words(&mut words, &mut [0; 8], 7, |a, b| {
            seen.push((v[a as usize], v[b as usize]));
            f64::from(v[a as usize] - v[b as usize])
        });
        let want = [
            (1, 30),
            (52, 1),
            (52, 30),
            (23, 30),
            (23, 1),
            (74, 30),
            (74, 52),
            (45, 30),
            (45, 74),
            (45, 52),
            (16, 45),
            (16, 23),
            (16, 1),
            (67, 30),
            (67, 52),
            (67, 74),
        ];
        assert_eq!(seen, want);
        let mut words: Vec<u32> = (0..5).collect();
        let mut seen = Vec::new();
        sort_array_words(&mut words, &mut [0; 5], 7, |a, b| {
            seen.push((a, b));
            -1.0
        });
        assert_eq!(
            seen,
            [
                (1, 0),
                (2, 0),
                (2, 1),
                (3, 1),
                (3, 2),
                (4, 1),
                (4, 2),
                (4, 3)
            ]
        );
        assert_eq!(words, [4, 3, 2, 1, 0]);
        // toSorted counts the run at any length: one descending run here.
        let mut words: Vec<u32> = (0..5).collect();
        let mut seen = Vec::new();
        sort_array_words(&mut words, &mut [0; 5], 1, |a, b| {
            seen.push((a, b));
            -1.0
        });
        assert_eq!(seen, [(1, 0), (2, 1), (3, 2), (4, 3)]);
        assert_eq!(words, [4, 3, 2, 1, 0]);
    }

    #[test]
    fn array_entry_keeps_every_word_for_any_answers() {
        let mut state = 11u32;
        for n in (0..=140).chain([1000, 4097]) {
            for mode in 0..4 {
                let mut words: Vec<u32> = (0..n).collect();
                let mut calls = 0usize;
                sort_array_words(
                    &mut words,
                    &mut vec![0; n as usize],
                    mode as usize * 3,
                    |a, b| {
                        calls += 1;
                        state = state.wrapping_mul(1664525).wrapping_add(1013904223);
                        match mode {
                            0 => f64::from((state >> 30) as i32 - 2),
                            1 => 1.0,
                            2 => -1.0,
                            _ => f64::from((a * 7 + b * 3) % 5) - 2.0,
                        }
                    },
                );
                assert!(calls <= 64 + n as usize * 64, "{calls} calls for {n}");
                words.sort_unstable();
                assert_eq!(words, (0..n).collect::<Vec<_>>(), "length {n} mode {mode}");
            }
        }
    }

    #[test]
    fn stable_across_distributions_and_run_boundaries() {
        let mut state = 289u32;
        for n in [0, 1, 2, 3, 7, 31, 32, 33, 63, 64, 65, 127, 1023, 4096] {
            let random: Vec<i32> = (0..n)
                .map(|_| {
                    state = state.wrapping_mul(1664525).wrapping_add(1013904223);
                    (state >> 16) as i32
                })
                .collect();
            check(&random);
            check(&(0..n).map(|i| i as i32).collect::<Vec<_>>());
            check(&(0..n).map(|i| -(i as i32)).collect::<Vec<_>>());
            check(&vec![1; n]);
            check(&random.iter().map(|x| x % 7).collect::<Vec<_>>());
            check(&(0..n).map(|i| -((i / 3) as i32)).collect::<Vec<_>>());
            check(&(0..n).map(|i| (i % 73) as i32).collect::<Vec<_>>());
            check(&(0..n).map(|i| i.min(n - i) as i32).collect::<Vec<_>>());
        }
    }

    #[test]
    fn exhaustive_duplicate_permutations_are_stable() {
        for n in 0..=8 {
            for mut encoded in 0..3usize.pow(n) {
                let mut values = vec![0; n as usize];
                for value in &mut values {
                    *value = (encoded % 3) as i32;
                    encoded /= 3;
                }
                check(&values);
            }
        }
    }

    #[test]
    fn linear_comparisons_for_natural_runs() {
        for n in [64, 1000, 100_000] {
            assert_eq!(check(&(0..n).collect::<Vec<_>>()), (n - 1) as usize);
            assert_eq!(check(&(0..n).rev().collect::<Vec<_>>()), (n - 1) as usize);
            assert_eq!(check(&vec![0; n as usize]), (n - 1) as usize);
        }
    }

    #[test]
    fn inconsistent_comparators_preserve_every_index_and_terminate() {
        for n in [3, 33, 1024, 10000] {
            for mode in 0..4 {
                let mut order: Vec<u32> = (0..n).collect();
                let mut calls = 0usize;
                sort_words(&mut order, &mut vec![0; n as usize], |a, b| {
                    calls += 1;
                    assert!(calls < n as usize * 100);
                    match mode {
                        0 => true,
                        1 => false,
                        2 => calls % 2 == 0,
                        _ => (a + 1) % 3 == b % 3,
                    }
                });
                order.sort_unstable();
                assert_eq!(order, (0..n).collect::<Vec<_>>());
            }
        }
    }

    #[test]
    fn random_answers_preserve_every_word_at_every_size() {
        // Sizes cover the insertion and network small sorts, both sides of
        // the eager limit, and quicksort with merges of unsorted runs.
        let mut state = 7u32;
        let sizes = (0..=140).chain([1000, 4097, 100_000]);
        for n in sizes {
            for mode in 0..3 {
                let mut order: Vec<u32> = (0..n).collect();
                let mut scratch = vec![0; n as usize];
                let mut calls = 0usize;
                sort_words(&mut order, &mut scratch, |a, b| {
                    calls += 1;
                    state = state.wrapping_mul(1664525).wrapping_add(1013904223);
                    match mode {
                        0 => state >> 31 == 0,
                        // Consistent on most pairs, random on a few.
                        1 => {
                            if state % 16 == 0 {
                                state & 32 == 0
                            } else {
                                a <= b
                            }
                        }
                        _ => (a ^ b) & 1 == 0,
                    }
                });
                assert!(calls <= 64 + n as usize * 64, "{calls} calls for {n}");
                order.sort_unstable();
                assert_eq!(order, (0..n).collect::<Vec<_>>(), "length {n} mode {mode}");
            }
        }
    }

    #[test]
    fn duplicate_heavy_and_sawtooth_inputs_stay_stable() {
        let mut state = 3u32;
        for n in [100, 1000, 70_000] {
            let few: Vec<i32> = (0..n)
                .map(|_| {
                    state = state.wrapping_mul(1664525).wrapping_add(1013904223);
                    (state >> 30) as i32
                })
                .collect();
            check(&few);
            check(&(0..n).map(|i| (i % 257) as i32).collect::<Vec<_>>());
            check(
                &(0..n)
                    .map(|i| ((i * 7919) % 1000) as i32)
                    .collect::<Vec<_>>(),
            );
        }
    }

    #[test]
    fn number_words_sort_in_place_like_the_std_stable_sort() {
        let mut state = 41u32;
        for n in [2usize, 33, 64, 65, 2000] {
            let values: Vec<f64> = (0..n)
                .map(|_| {
                    state = state.wrapping_mul(1664525).wrapping_add(1013904223);
                    f64::from((state >> 16) % 500) * if state & 1 == 0 { -0.5 } else { 0.5 }
                })
                .collect();
            let mut actual = values.clone();
            sort_words(&mut actual, &mut vec![0.0; n], |a, b| a <= b);
            let mut expected = values;
            expected.sort_by(|a, b| a.partial_cmp(b).unwrap());
            // Bits, so that the relative order of -0 and +0 counts.
            let bits = |v: &[f64]| v.iter().map(|x| x.to_bits()).collect::<Vec<_>>();
            assert_eq!(bits(&actual), bits(&expected), "length {n}");
        }
    }

    #[test]
    fn uneven_runs_keep_merges_balanced() {
        // Alternating lengths with nested near-Fibonacci groups stress both
        // the top and the lower run-stack collapse inequalities.
        let lengths = [
            161, 97, 63, 33, 31, 65, 129, 4097, 2049, 1025, 513, 257, 129, 65, 33,
        ];
        let mut values = Vec::new();
        for round in 0..20 {
            for &len in &lengths {
                let base = -((values.len() + round * 13) as i32);
                values.extend((0..len).map(|i| base + i as i32));
            }
        }
        assert!(check(&values) < values.len() * 30);
    }

    #[test]
    fn large_disjoint_runs_skip_blocks_without_losing_stability() {
        let values: Vec<i32> = (50_000..100_000).chain(0..50_000).collect();
        assert!(check(&values) < values.len() + 100);
        let duplicates: Vec<i32> = values.iter().map(|x| x / 100).collect();
        assert!(check(&duplicates) < duplicates.len() + 100);
    }

    #[test]
    fn merges_leave_both_slice_guards_untouched() {
        const GUARD: u32 = 0xfedc_ba98;
        for n in [0, 1, 31, 32, 33, 65, 129, 1024] {
            for mode in 0..4 {
                let mut order = vec![GUARD; n + 34];
                let mut scratch = vec![GUARD; n + 34];
                for (i, word) in order[17..17 + n].iter_mut().enumerate() {
                    *word = i as u32;
                }
                let mut calls = 0;
                sort_words(&mut order[17..17 + n], &mut scratch[17..17 + n], |a, b| {
                    calls += 1;
                    match mode {
                        0 => a >= b,
                        1 => true,
                        2 => false,
                        _ => calls % 2 == 0,
                    }
                });
                assert!(
                    order[..17]
                        .iter()
                        .chain(&order[17 + n..])
                        .all(|x| *x == GUARD)
                );
                assert!(
                    scratch[..17]
                        .iter()
                        .chain(&scratch[17 + n..])
                        .all(|x| *x == GUARD)
                );
                order[17..17 + n].sort_unstable();
                assert_eq!(order[17..17 + n], (0..n as u32).collect::<Vec<_>>());
            }
        }
    }

    #[test]
    fn gallop_boundaries() {
        for n in 0..128 {
            let values: Vec<u32> = (0..n).collect();
            for boundary in 0..=n {
                assert_eq!(
                    super::gallop_prefix(&values, |x| x < boundary),
                    boundary as usize
                );
            }
        }
    }
}
