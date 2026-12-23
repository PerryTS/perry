//! Frame lookup: from an `ip` to the records that describe its frame, and the
//! cross-check that holds the lazy answer to the whole-section one.
//!
//! Its own file for the same reason `stack_maps_verify.rs` is: the parent is
//! at the repo's 2000-line cap, and pure code motion is the cheapest way to
//! stay under it.

use super::{
    lazy, EagerIndex, IndexMode, StackMapDerived, StackMapIndex, StackMapLocation, StackMapRecord,
};

impl StackMapIndex {
    pub(super) fn is_empty(&self) -> bool {
        self.functions.is_empty()
    }

    /// Whether the map itself names `function_address` as a function it has
    /// records for. Used by the verify walker's report, which runs on the
    /// failure path and must not dereference an address on the strength of the
    /// very data under suspicion.
    #[cfg(any(target_arch = "aarch64", test))]
    pub(super) fn vouches_for(&self, function_address: usize) -> bool {
        self.functions
            .binary_search_by_key(&function_address, |entry| entry.address)
            .is_ok()
    }

    /// The records describing the frame whose return address is `ip`.
    ///
    /// Under `PERRY_GC_STACK_MAP_CROSSCHECK=1` this also asks the v4 index the
    /// same question and aborts on any difference — see [`Self::cross_check`].
    pub(super) fn match_records(&self, ip: usize) -> Option<lazy::RecordMatch> {
        let matched = lazy::match_records(&self.functions, ip);
        if self.mode == IndexMode::CrossCheck {
            self.cross_check(ip, matched.as_ref());
        }
        matched
    }

    /// The map's frame size of the matched function: `None` when it is
    /// dynamic (a variable-sized or realigned frame) or the entries sharing
    /// the address disagree.
    #[cfg(all(target_arch = "x86_64", target_os = "linux", target_env = "gnu"))]
    pub(super) fn frame_size(&self, matched: &lazy::RecordMatch) -> Option<u32> {
        let mut entries = self.functions.get(matched.functions.clone())?.iter();
        let size = entries.next()?.stack_size;
        (size != u32::MAX && entries.all(|entry| entry.stack_size == size)).then_some(size)
    }

    pub(super) fn matched(&self, matched: &lazy::RecordMatch) -> lazy::MatchedRecords<'_> {
        lazy::MatchedRecords::new(&self.functions, matched)
    }

    /// Materialise a match, for the cross-check and the diagnostic dump only.
    /// The walkers never do this; they visit slot by slot.
    pub(super) fn materialise(
        &self,
        matched: Option<&lazy::RecordMatch>,
    ) -> Vec<(usize, Vec<StackMapLocation>, Vec<StackMapDerived>)> {
        let mut out = Vec::new();
        let Some(matched) = matched else {
            return out;
        };
        let mut records = self.matched(matched);
        while let Some(record) = records.next() {
            let mut roots = Vec::new();
            let mut iter = record.roots();
            while let Some(slot) = iter.next() {
                let Some(slot) = slot else { return out };
                roots.push(slot);
            }
            let mut derived = Vec::new();
            let mut bases = record.derived_base_indices();
            let Some(mut slots) = record.derived_slots() else {
                return out;
            };
            while let Some(base_index) = bases.next() {
                let (Some(base_index), Some(Some(slot))) = (base_index, slots.next()) else {
                    return out;
                };
                derived.push(StackMapDerived { base_index, slot });
            }
            out.push((record.function_address, roots, derived));
        }
        out
    }

    /// Ask the v4 index the same question and abort on any difference.
    ///
    /// The oracle uses the SAME rule as the lazy lookup: the owning function's
    /// records at exactly `ip`. What this checks is the part that is genuinely new: that
    /// starting a decode at a recorded per-function stream offset produces the
    /// same records, roots and derived slots as decoding the whole section.
    #[cold]
    pub(super) fn cross_check(&self, ip: usize, matched: Option<&lazy::RecordMatch>) {
        let Some(eager) = self.eager.as_ref() else {
            return;
        };
        let expected = eager.match_records_in_owning_function(ip);
        let expected: Vec<(usize, Vec<StackMapLocation>, Vec<StackMapDerived>)> = expected
            .iter()
            .map(|record| {
                (
                    record.function_address,
                    eager.locations(record).to_vec(),
                    eager.derived_locations(record).to_vec(),
                )
            })
            .collect();
        let mut expected = expected;
        let mut actual = self.materialise(matched);
        // Order-insensitive: the two indexes enumerate a multi-record match in
        // different orders (stream order versus pc order), and an abort from
        // the tool that exists to give confidence must mean a real difference.
        for side in [&mut actual, &mut expected] {
            for entry in side.iter_mut() {
                crate::cold_sort::sort_by(&mut entry.1, |a, b| a.cmp(b));
                crate::cold_sort::sort_by(&mut entry.2, |a, b| a.cmp(b));
            }
            crate::cold_sort::sort_by(side, |a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
        }
        if actual != expected {
            panic!(
                "perry: the lazy stack-map index disagrees with the whole-section index for \
                 ip {ip:#x}. lazy={actual:?} eager={expected:?}. One of them is describing the \
                 wrong words as live, and the collector would rewrite whichever it was given."
            );
        }
    }
}

impl EagerIndex {
    /// The v4 records whose pc is `ip`, in the function containing the call
    /// (`ip - 1`), by the rule `lazy::match_records` states.
    pub(super) fn match_records_in_owning_function(&self, ip: usize) -> &[StackMapRecord] {
        let Some(owning) = self
            .function_starts
            .partition_point(|start| *start < ip)
            .checked_sub(1)
            .map(|index| self.function_starts[index])
        else {
            return &[];
        };
        // The function holding `ip - 1`, as in `lazy::match_records`: `ip` is
        // a return address, and a call that ends a function returns to the
        // next function's first byte.
        //
        // `records` is sorted by PC. A function's records are nonetheless
        // CONTIGUOUS in it: every record's pc is a return address, so it lies
        // in `(address, next address]`, and those ranges are disjoint. The
        // upper end is inclusive, so the previous function's last record can
        // sit AT `owning` (its trailing call returns there); starting the run
        // after every pc `<= owning` skips it. Binary-searching
        // `function_address` would be searching a key this array is not
        // sorted on.
        let first = self.records.partition_point(|record| record.pc <= owning);
        let mut last = first;
        while self
            .records
            .get(last)
            .is_some_and(|record| record.function_address == owning)
        {
            last += 1;
        }
        let owned = &self.records[first..last];
        let from = owned.partition_point(|record| record.pc < ip);
        let to = owned.partition_point(|record| record.pc <= ip);
        &owned[from..to]
    }
}
