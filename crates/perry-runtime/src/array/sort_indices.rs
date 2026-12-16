//! Stable natural merge sort of pointer-free words: an index permutation for
//! Arrays (the caller keeps the source values rooted), the raw numbers or
//! 64-bit lanes themselves for TypedArrays.
//! Unlike slice::sort_by, inconsistent comparators cannot cause a panic or
//! lose elements. The caller also owns scratch so JS throws cannot leak Vecs.

const MIN_RUN: usize = 32;
/// Merge steps between two checks for the end of a run or for one run winning
/// every step.
const BLOCK: usize = 8;

#[derive(Clone, Copy, Default)]
struct Run {
    start: usize,
    len: usize,
}

/// A word the merge may keep in a register or a private buffer while user code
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

/// Sort `order` with caller-provided, equally-sized scratch. `le(a, b)`
/// compares the two words (or the source values they index), treating equality
/// as true. The result is a permutation of the input even for inconsistent
/// `le`, and no index or assertion below depends on what `le` answers.
pub(super) fn sort_words<T: SortWord>(
    order: &mut [T],
    scratch: &mut [T],
    mut le: impl FnMut(T, T) -> bool,
) {
    let len = order.len();
    assert!(len <= u32::MAX as usize && scratch.len() >= len);
    // The collapse invariant makes pending lengths grow at least as fast as
    // Fibonacci numbers. 64 entries suffice for every u32-sized JS array.
    let mut runs = [Run::default(); 64];
    let mut pending = 0;
    let mut start = 0;
    while start < len {
        let mut end = start + 1;
        if end < len {
            let ascending = le(order[start], order[end]);
            end += 1;
            while end < len && le(unsafe { *order.get_unchecked(end - 1) }, order[end]) == ascending
            {
                end += 1;
            }
            if !ascending {
                // Strictly descending only: reversing equal elements would
                // break stability. NaN comparator results are equal upstream.
                // start < end <= len follows from the guarded run scan.
                unsafe {
                    std::slice::from_raw_parts_mut(order.as_mut_ptr().add(start), end - start)
                        .reverse();
                }
            }
        }
        let run_end = end.max(start.saturating_add(MIN_RUN).min(len));
        // Extend short runs with binary insertion. An index can stay in a
        // register across a callback, as can a number; a heap value could not.
        for i in end..run_end {
            // i < run_end <= len; binary search keeps start <= lo <= hi <= i.
            let key = unsafe { *order.get_unchecked(i) };
            let (mut lo, mut hi) = (start, i);
            while lo < hi {
                let mid = lo + (hi - lo) / 2;
                let after = le(unsafe { *order.get_unchecked(mid) }, key);
                lo = std::hint::select_unpredictable(after, mid + 1, lo);
                hi = std::hint::select_unpredictable(after, hi, mid);
            }
            // The shifted range ends at i + 1 <= len and can overlap.
            unsafe {
                let order_ptr = order.as_mut_ptr();
                // GC_STORE_AUDIT(POINTER_FREE): SortWord admits only u32 source indices, raw u64 lanes and plain f64 numbers. All five copies stay inside order/scratch; no GC pointers/JSValues enter these buffers.
                std::ptr::copy(order_ptr.add(lo), order_ptr.add(lo + 1), i - lo);
                *order_ptr.add(lo) = key;
            }
        }
        runs[pending] = Run {
            start,
            len: run_end - start,
        };
        pending += 1;
        start = run_end;

        // Restore BOTH three-run inequalities, including the one below the
        // top triple. Checking only the top triple can overflow a run stack
        // on adversarial run-length sequences.
        while pending > 1 {
            let mut i = pending - 2;
            if (i > 0 && runs[i - 1].len <= runs[i].len + runs[i + 1].len)
                || (i > 1 && runs[i - 2].len <= runs[i - 1].len + runs[i].len)
            {
                if runs[i - 1].len < runs[i + 1].len {
                    i -= 1;
                }
            } else if runs[i].len > runs[i + 1].len {
                break;
            }
            merge_at(order, scratch, &mut runs, &mut pending, i, &mut le);
        }
    }
    while pending > 1 {
        let mut i = pending - 2;
        if i > 0 && runs[i - 1].len < runs[i + 1].len {
            i -= 1;
        }
        merge_at(order, scratch, &mut runs, &mut pending, i, &mut le);
    }
}

fn merge_at<T: SortWord>(
    order: &mut [T],
    scratch: &mut [T],
    runs: &mut [Run],
    pending: &mut usize,
    i: usize,
    le: &mut impl FnMut(T, T) -> bool,
) {
    let start = runs[i].start;
    let mid = start + runs[i].len;
    let end = mid + runs[i + 1].len;
    runs[i].len += runs[i + 1].len;
    runs.copy_within(i + 2..*pending, i + 1);
    *pending -= 1;
    // Nonempty adjacent runs prove 0 < mid < end <= order.len().
    if le(unsafe { *order.get_unchecked(mid - 1) }, unsafe {
        *order.get_unchecked(mid)
    }) {
        return;
    }
    // Only the left run needs a snapshot. While it has unconsumed values,
    // dest < right, so forward stores cannot overwrite the right run's next
    // unread index. Once the left run is empty, the right tail is in place.
    // The pending runs are adjacent nonempty partitions of the entry
    // buffers. Their integer cursors cannot be mutated by the comparator.
    unsafe {
        // GC_STORE_AUDIT(POINTER_FREE): SortWord admits only u32 source indices, raw u64 lanes and plain f64 numbers. All five copies stay inside order/scratch; no GC pointers/JSValues enter these buffers.
        std::ptr::copy_nonoverlapping(
            order.as_ptr().add(start),
            scratch.as_mut_ptr().add(start),
            mid - start,
        );
    }
    // left walks the snapshot of [start, mid), right walks [mid, end), and
    // dest = start + (left words taken) + (right words taken), so dest is
    // below right by exactly the number of left words not yet taken. Every
    // step takes one word from one side and the loop stops when a side is
    // empty, so the result is a permutation whatever `le` answers. The
    // comparator receives copies and cannot reach the cursors or the
    // privately borrowed buffers.
    unsafe {
        let mut left = scratch.as_ptr().add(start);
        let left_end = scratch.as_ptr().add(mid);
        let mut right = order.as_ptr().add(mid);
        let right_end = order.as_ptr().add(end);
        let mut dest = order.as_mut_ptr().add(start);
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
                // The left run wins ties, which preserves the order of
                // equivalent source values.
                let left_wins = le(*l, *right);
                let next = std::hint::select_unpredictable(left_wins, l, right);
                *right.wrapping_add(below_end).cast_mut() = *next;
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
                let take = gallop_prefix(rest, |item| le(item, *right));
                // take <= rest.len(), so dest + take <= right.
                // GC_STORE_AUDIT(POINTER_FREE): SortWord admits only u32 source indices, raw u64 lanes and plain f64 numbers. All five copies stay inside order/scratch; no GC pointers/JSValues enter these buffers.
                std::ptr::copy_nonoverlapping(left, dest, take);
                left = left.add(take);
                dest = dest.add(take);
            } else if taken == 0 {
                let rest = std::slice::from_raw_parts(right, right_end.offset_from_unsigned(right));
                // Strictly less on the right: ties stay behind the left run.
                let take = gallop_prefix(rest, |item| !le(*left, item));
                // Source and destination can overlap; copy is a memmove.
                // GC_STORE_AUDIT(POINTER_FREE): SortWord admits only u32 source indices, raw u64 lanes and plain f64 numbers. All five copies stay inside order/scratch; no GC pointers/JSValues enter these buffers.
                std::ptr::copy(right, dest, take);
                right = right.add(take);
                dest = dest.add(take);
            }
        }
        // Either the left run is empty, and this copies nothing, or the right
        // run is and the remaining left words end exactly at `end`. The two
        // buffers are separate mutable slices, so they do not overlap.
        // GC_STORE_AUDIT(POINTER_FREE): SortWord admits only u32 source indices, raw u64 lanes and plain f64 numbers. All five copies stay inside order/scratch; no GC pointers/JSValues enter these buffers.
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
    use super::sort_words;

    fn check(values: &[i32]) -> usize {
        let mut actual: Vec<u32> = (0..values.len() as u32).collect();
        let mut expected = actual.clone();
        expected.sort_by_key(|&i| values[i as usize]);
        let mut calls = 0;
        sort_words(&mut actual, &mut vec![0; values.len()], |a, b| {
            calls += 1;
            values[a as usize] <= values[b as usize]
        });
        assert_eq!(actual, expected, "stable order for length {}", values.len());
        calls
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
        for n in [33, 1000, 100_000] {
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
                assert!(order[..17]
                    .iter()
                    .chain(&order[17 + n..])
                    .all(|x| *x == GUARD));
                assert!(scratch[..17]
                    .iter()
                    .chain(&scratch[17 + n..])
                    .all(|x| *x == GUARD));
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
