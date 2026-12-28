//! Copying eligibility checks for registered roots and dirty root slots.
use super::*;

impl CopiedMinorEligibility {
    pub(super) fn copy_only_root_preflight_reason(
        _ptrs: &CopyingPointerSet,
    ) -> (Option<CopiedMinorFallbackReason>, LegacyRootTraceStats) {
        let (registered_rust_scanners, registered_ffi_scanners) = copy_only_root_scanner_counts();
        let stats = LegacyRootTraceStats {
            #[cfg(any(perry_diagnostics, test))]
            registered_rust_scanners,
            #[cfg(any(perry_diagnostics, test))]
            registered_ffi_scanners,
            ..LegacyRootTraceStats::default()
        };
        let reason = (registered_rust_scanners > 0 || registered_ffi_scanners > 0)
            .then_some(CopiedMinorFallbackReason::CopyOnlyRoots);
        (reason, stats)
    }

    pub(super) fn mutable_root_preflight_reason<const DIAGNOSTICS: bool>(
        ptrs: &CopyingPointerSet,
    ) -> Option<CopiedMinorFallbackReason> {
        let mut checker =
            CopyingNurseryPreflight::new(ptrs, CopiedMinorFallbackReason::PinnedYoungRoot);
        visit_mutable_root_slots(|slot| unsafe {
            let bits = slot.read();
            if slot.pointer_word(bits).is_some() {
                checker.check_bits(bits);
            }
        });
        let scanners: Vec<MutableRootScannerEntry> =
            MUTABLE_ROOT_SCANNERS.with(|s| s.borrow().to_vec());
        {
            let mut visitor = RuntimeRootVisitor::for_copying_check(&mut checker);
            for entry in scanners {
                let (_, nanos) = if DIAGNOSTICS {
                    super::scanner_profile::record_scanner(|| {
                        (entry.scanner)(&mut visitor);
                    })
                } else {
                    (
                        (|| {
                            (entry.scanner)(&mut visitor);
                        })(),
                        0,
                    )
                };
                if DIAGNOSTICS {
                    super::scanner_profile::note_scanner(entry.name, nanos, 0, 0, 0)
                };
            }
            visit_ffi_mutable_registered_roots(&mut visitor);
        }
        checker.check_dirty_roots::<DIAGNOSTICS>();
        unsafe {
            checker.drain::<DIAGNOSTICS>();
        }
        checker.fallback_reason
    }

    pub(super) fn dirty_slot_preflight_reason<const DIAGNOSTICS: bool>(
        ptrs: &CopyingPointerSet,
    ) -> Option<CopiedMinorFallbackReason> {
        let snapshot = remembered_dirty_snapshot::<DIAGNOSTICS>();
        let mut dirty_checker =
            CopyingNurseryPreflight::new(ptrs, CopiedMinorFallbackReason::PinnedYoungDirtySlot);
        scan_remembered_dirty_slots_copying::<DIAGNOSTICS>(
            &snapshot,
            None,
            |slot, _header, _external, _stats| unsafe {
                dirty_checker.check_bits(slot.read());
            },
        );
        unsafe {
            if let Some(preflight) = crate::object_value_doors::object_door!(
                in crate::gc::object_support, IMAGE_PREFLIGHT,
                super::image_cells::preflight_image_roots
            ) {
                preflight(&mut dirty_checker);
            }
            dirty_checker.drain::<DIAGNOSTICS>();
        }
        dirty_checker.fallback_reason
    }
}
