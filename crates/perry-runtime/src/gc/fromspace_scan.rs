//! Whole-heap from-space scan (#7035).
//!
//! # Why this exists
//!
//! `PERRY_GC_VERIFY_EVACUATION` walks the same surfaces the *rewrite pass*
//! walks — `visit_shadow_stack_root_slots`, `visit_global_root_slots`, and the
//! registered side-table scanners. Both derive from one enumeration, so the
//! verifier can only check that the rewrite pass agreed with itself: a holder
//! the rewrite pass never knew about is invisible to the verifier too. On the
//! #7022 reproducer the verifier reports clean while the program dies of malloc
//! heap corruption, which is exactly that blind spot.
//!
//! This pass takes the opposite approach and asks a question that does not
//! depend on any root enumeration:
//!
//! > After the rewrite pass, does any live object OUTSIDE from-space still
//! > contain a word that decodes to a from-space address?
//!
//! It answers it by walking the whole heap — the arena census (`Address`-order
//! `ArenaObjectCursor`, covering Eden / both survivor semispaces / old / long-
//! lived) plus the malloc-tracked registry — and decoding every payload word
//! through `decode_root_word`, the same decoder the mark and rewrite paths
//! share (#6910). Objects that are themselves in from-space are skipped: they
//! are about to be reclaimed, and a dead object legitimately still points at
//! its dead peers. So are owners carrying `GC_FLAG_FORWARDED` — a relocation
//! stub is dead for the same reason, one step further on, and unlike a
//! from-space object it can sit in old-gen where the space check does not reach
//! it. Both skips are counted (`fwd_owners_skipped=`) so a suppressed
//! population can never read as a fixed one.
//!
//! A word whose target carries `GC_FLAG_FORWARDED` is an unambiguous **missing
//! rewrite**: the object moved this cycle and this reference was not updated.
//! A word pointing at a non-forwarded from-space object is a **dangling**
//! reference — the target was not evacuated at all, so it is about to be
//! recycled underneath this holder.
//!
//! # Cost and placement
//!
//! O(live heap) per collection, so it is strictly a debug instrument behind
//! `PERRY_GC_FROMSPACE_SCAN=1`. It must run after the rewrite pass and
//! **before** `copying_reset_from_spaces_and_flip`, while from-space is still
//! intact and page-registered — the same window the evacuation verifier uses.
//!
//! `PERRY_GC_FROMSPACE_SCAN_ABORT=1` additionally aborts on the first offender
//! so a debugger/crash report captures the offending cycle rather than the
//! downstream corruption.

// Without the `gc-instruments` feature this instrument's entry predicate is a
// constant "off" (inlined, so every caller's guarded branch folds away and the
// instrument links nothing); the rest of the module stays compiled so it
// cannot rot, hence the allow.
#![cfg_attr(not(perry_gc_instruments), allow(dead_code, unused_imports))]

use super::*;

/// One offending word found by the scan.
#[derive(Clone, Copy)]
pub(crate) struct FromSpaceRef {
    /// Header of the object that CONTAINS the stale word.
    pub(super) owner_header: usize,
    pub(super) owner_obj_type: u8,
    pub(super) owner_space: crate::arena::HeapSpace,
    /// Byte offset of the stale word within the owner's payload.
    pub(super) slot_offset: usize,
    /// The from-space address the word decodes to.
    pub(super) target: usize,
    pub(super) target_space: crate::arena::HeapSpace,
    /// True when the target carries `GC_FLAG_FORWARDED` — i.e. it MOVED and
    /// this reference was simply not rewritten.
    pub(super) target_forwarded: bool,
    /// The TARGET's `obj_type`, read off its (still intact, pre-flip) header.
    /// The single most useful field when triaging a `value is not a function`:
    /// `4` is a closure, `2` an object. Reported as `0xFF` when the target is
    /// too low in memory to carry a header.
    pub(super) target_obj_type: u8,
    /// True when the word was NaN-boxed, false when it was a bare address.
    pub(super) nanboxed: bool,
    /// Remembered-set coverage of THIS SLOT's page, the decisive split:
    /// `ever_dirty == false` -> a store path skipped the write barrier;
    /// `ever_dirty && !dirty_now` -> the edge was recorded and then LOST.
    pub(super) slot_dirty_now: bool,
    pub(super) slot_ever_dirty: bool,
    /// Owner's raw `gc_flags`, reported uninterpreted. NOTE: during a minor,
    /// old-gen parents are NOT marked even when their slots are scanned through
    /// the remembered set, so `GC_FLAG_MARKED` here does not mean "was scanned".
    pub(super) owner_flags: u8,
}

#[derive(Default)]
pub(crate) struct FromSpaceScanReport {
    pub(crate) objects_scanned: usize,
    pub(crate) words_scanned: usize,
    /// Words inside an array's unused capacity, excluded from the scan: no
    /// collector walk can ever rewrite them, so they can only manufacture
    /// false MISSING-REWRITEs (see the bound in `scan_object`). Counted so
    /// the exclusion is visible in the report, not a silent shrink.
    pub(crate) array_slack_words_skipped: usize,
    /// Words past a string's `byte_len` or past a buffer's `capacity`,
    /// excluded for the same reason as array slack: the object's own length
    /// field says they are not part of its value, nothing reads them before
    /// writing them, and they hold the previous occupant's bytes. Counted so
    /// the exclusion is visible in the report.
    pub(crate) leaf_slack_words_skipped: usize,
    /// Owners skipped because they are themselves FORWARDED (dead relocation
    /// stubs). Reported so the filter can never be mistaken for a fix.
    pub(crate) forwarded_owners_skipped: usize,
    pub(crate) missing_rewrites: usize,
    pub(crate) dangling: usize,
    /// Offending slots whose page was NEVER dirtied -> a store path skipped the
    /// write barrier entirely.
    pub(crate) never_dirty: usize,
    /// Offending slots whose page was dirtied at some point but is not dirty
    /// now -> the edge was recorded and then lost by a clear/restore gap.
    pub(crate) lost_dirty: usize,
    /// Offending slots whose page IS currently dirty -> the remembered set had
    /// it and the scan still missed the slot.
    pub(crate) dirty_but_missed: usize,
    /// Offending slots whose page was NOT in this cycle's dirty snapshot, so
    /// the in-cycle remembered-set scan never looked at them.
    pub(crate) not_in_snapshot: usize,
    /// Offending slots whose page WAS in the snapshot -- the scan looked at the
    /// page and still did not rewrite the slot.
    pub(crate) in_snapshot: usize,
    pub(crate) distinct_owners: crate::fast_hash::PtrHashSet<usize>,
    pub(crate) samples: Vec<FromSpaceRef>,
}

const MAX_SAMPLES: usize = 32;

fn truthy(raw: Option<&str>) -> bool {
    matches!(raw, Some("1") | Some("on") | Some("true"))
}

/// Resolve both scan knobs together.
///
/// **ABORT IMPLIES SCAN** (#7154 tooling). `PERRY_GC_FROMSPACE_SCAN_ABORT=1` on
/// its own used to be completely inert: `run_fromspace_scan` returned at the
/// `fromspace_scan_enabled()` gate, the scan never ran, there was nothing to
/// abort, and the run reported success. A knob that reads as "abort on the
/// first offender" and silently does nothing is exactly the class of defect the
/// GC knob kill-policy exists for — and exactly what an investigator reaching
/// for the abort switch mid-hunt would be misled by.
///
/// Pure so it is testable without mutating the process environment (the live
/// readers cache in a `OnceLock`).
pub(super) fn resolve_scan_knobs(scan: Option<&str>, abort: Option<&str>) -> (bool, bool) {
    let abort = truthy(abort);
    (truthy(scan) || abort, abort)
}

#[cfg(not(perry_gc_instruments))]
#[inline(always)]
pub(super) fn fromspace_scan_enabled() -> bool {
    false
}

#[cfg(perry_gc_instruments)]
pub(super) fn fromspace_scan_enabled() -> bool {
    use std::sync::OnceLock;
    static CACHED: OnceLock<bool> = OnceLock::new();
    *crate::once_init::get_or_init(&CACHED, || {
        resolve_scan_knobs(
            std::env::var("PERRY_GC_FROMSPACE_SCAN").ok().as_deref(),
            std::env::var("PERRY_GC_FROMSPACE_SCAN_ABORT")
                .ok()
                .as_deref(),
        )
        .0
    })
}

fn fromspace_scan_abort() -> bool {
    use std::sync::OnceLock;
    static CACHED: OnceLock<bool> = OnceLock::new();
    *crate::once_init::get_or_init(&CACHED, || {
        resolve_scan_knobs(
            std::env::var("PERRY_GC_FROMSPACE_SCAN").ok().as_deref(),
            std::env::var("PERRY_GC_FROMSPACE_SCAN_ABORT")
                .ok()
                .as_deref(),
        )
        .1
    })
}

/// Is `space` a from-space for the copying minor that just ran? Eden always is;
/// so is whichever survivor semispace was active going INTO the cycle (the
/// flip happens later, inside `copying_reset_from_spaces_and_flip`).
#[inline]
pub(super) fn is_from_space(space: crate::arena::HeapSpace) -> bool {
    space == crate::arena::HeapSpace::NurseryEden || space == crate::arena::active_survivor_space()
}

/// Scan one object's payload for from-space references.
///
/// # Safety
/// `header` must point at a live, walkable `GcHeader` whose `size` field covers
/// the allocation, which is what both the arena cursor and the malloc registry
/// guarantee.
unsafe fn scan_object(header: *mut GcHeader, report: &mut FromSpaceScanReport) {
    let total = (*header).size as usize;
    if total <= GC_HEADER_SIZE {
        return;
    }
    let user = (header as *mut u8).add(GC_HEADER_SIZE);
    let owner_space = crate::arena::classify_heap_space(user as usize);
    // A from-space object is about to be reclaimed; it may legitimately still
    // reference its dead peers. Only holders that SURVIVE the cycle matter.
    if is_from_space(owner_space) {
        return;
    }
    // ...and a FORWARDED owner is the same thing one step further on: it has
    // been superseded by its relocated copy, so it is dead by definition, and
    // its payload legitimately still names pre-move addresses. Old-gen defrag
    // and array growth both leave such stubs OUTSIDE from-space, where the
    // check above does not reach them, so every one of them was reported as an
    // offender. Measured on a Perry-compiled zod workload they were the single
    // largest population in the residue — all at `2^k - 1` element indices of
    // repeatedly-grown arrays (the last element written before each capacity
    // doubling), i.e. pure noise that buried the genuine holders underneath.
    //
    // COUNTED, not silently dropped: a filter that shrinks the offender count
    // without saying so reads exactly like progress, which is the failure mode
    // this instrument exists to prevent (#6942 / #7024).
    if (*header).gc_flags & GC_FLAG_FORWARDED != 0 {
        report.forwarded_owners_skipped += 1;
        return;
    }
    report.objects_scanned += 1;

    let mut payload_words = (total - GC_HEADER_SIZE) / 8;
    // #7803 identification postmortem: an ARRAY's payload past
    // `ArrayHeader + length*8` is unused capacity, and on an old-gen HOLE
    // REUSE it still holds the previous occupant's bytes — the dump that
    // settled this showed a dead StringHeader ("StringDecoder") and a stale
    // survivor pointer sitting in the slack of a live 8-element array.
    // Marking, rewriting and the dirty scan all stop at `length` (the
    // element range is length-keyed), so a word past it is invisible to
    // every collector walk BY DESIGN and can never be rewritten. Scanning
    // it manufactures a deterministic MISSING-REWRITE that reads exactly
    // like the defect this instrument hunts — it cost this hunt a full
    // false root cause before the owner dump exposed it. Bound the scan by
    // the same length the collector uses; the bound is counted so a
    // shrinking scan cannot silently read as a cleaner heap.
    if crate::gc_type_is_array!((*header).obj_type) {
        let arr = user as *const crate::array::ArrayHeader;
        let live_words = std::mem::size_of::<crate::array::ArrayHeader>() / 8
            + crate::array::array_front_offset(arr)
            + (*arr).length as usize;
        if live_words < payload_words {
            report.array_slack_words_skipped += payload_words - live_words;
            payload_words = live_words;
        }
    }
    // The same bound for the two byte-carrying leaves, from their own length
    // fields. A string's bytes past `byte_len` are the in-place append's room
    // (`js_string_append` allocates twice the length) and a buffer's bytes
    // past `capacity` are allocation padding. Both are written before they
    // are ever read, so until then they hold whatever the previous occupant
    // of the memory left there. Measured on main: tsc's 107 KB `src +=`
    // string carried 628 such words past `byte_len` (decoded as 489 dangling
    // and 139 missing rewrites), and fastify's 123-byte response buffers
    // carried one word straddling their last 3 bytes and 5 padding bytes.
    // Only whole words inside the declared bytes are scanned; a word that
    // runs past them cannot be a stored reference.
    let declared_bytes = match (*header).obj_type {
        crate::gc::GC_TYPE_STRING => Some(
            std::mem::size_of::<crate::string::StringHeader>()
                + (*(user as *const crate::string::StringHeader)).byte_len as usize,
        ),
        t if crate::gc::is_buffer_family_type(t) => Some(crate::buffer::buffer_payload_size(
            crate::buffer::store::capacity(user as usize) as usize,
        )),
        _ => None,
    };
    if let Some(bytes) = declared_bytes {
        let live_words = bytes / 8;
        if live_words < payload_words {
            report.leaf_slack_words_skipped += payload_words - live_words;
            payload_words = live_words;
        }
    }
    let words = user as *const u64;
    for i in 0..payload_words {
        let bits = *words.add(i);
        report.words_scanned += 1;
        let Some(word) = super::root_words::decode_root_word(bits) else {
            continue;
        };
        let target = word.addr();
        let target_space = crate::arena::classify_heap_space(target);
        if !is_from_space(target_space) || crate::arena::is_large_storage(target) {
            continue;
        }
        // The target is in from-space. Did it move (missing rewrite) or was it
        // never evacuated (dangling)?
        let (target_forwarded, target_obj_type) = if target >= GC_HEADER_SIZE {
            let th = (target - GC_HEADER_SIZE) as *const GcHeader;
            ((*th).gc_flags & GC_FLAG_FORWARDED != 0, (*th).obj_type)
        } else {
            (false, 0xFF)
        };
        if target_forwarded {
            report.missing_rewrites += 1;
        } else {
            report.dangling += 1;
        }
        report.distinct_owners.insert(header as usize);
        let slot_addr = words.add(i) as usize;
        let dirty_now = super::barrier::dirty_now_for_addr(slot_addr);
        let ever_dirty = super::barrier::ever_dirty_for_addr(slot_addr);
        if SNAPSHOT_PAGES.with(|c| {
            c.borrow()
                .contains(&crate::arena::generation_page_for_addr(slot_addr))
        }) {
            report.in_snapshot += 1;
        } else {
            report.not_in_snapshot += 1;
        }
        if !ever_dirty {
            report.never_dirty += 1;
        } else if !dirty_now {
            report.lost_dirty += 1;
        } else {
            report.dirty_but_missed += 1;
        }
        if report.samples.len() < MAX_SAMPLES {
            report.samples.push(FromSpaceRef {
                owner_header: header as usize,
                owner_obj_type: (*header).obj_type,
                owner_space,
                slot_offset: i * 8,
                target,
                target_space,
                target_forwarded,
                target_obj_type,
                nanboxed: matches!(word, super::root_words::RootWord::Nanboxed { .. }),
                slot_dirty_now: super::barrier::dirty_now_for_addr(words.add(i) as usize),
                slot_ever_dirty: super::barrier::ever_dirty_for_addr(words.add(i) as usize),
                owner_flags: crate::gc::mark_state::flags(header),
            });
        }
        if fromspace_scan_abort() {
            report_and_abort(report);
        }
    }
}

/// Walk the whole heap and report every surviving reference into from-space.
pub(crate) fn scan_heap_for_fromspace_refs() -> FromSpaceScanReport {
    let mut report = FromSpaceScanReport::default();

    // --- arena census (Eden / survivors / old / longlived) ------------------
    let mut builder =
        crate::arena::ArenaObjectCursorBuilder::new(crate::arena::ArenaWalkOrder::Address);
    let mut cursor = loop {
        let mut budget = usize::MAX;
        if let Some(cursor) = builder.step(&mut budget) {
            break cursor;
        }
    };
    loop {
        let mut budget = usize::MAX;
        match cursor.next_budgeted(&mut budget) {
            Some((header_ptr, _block_idx)) => unsafe {
                scan_object(header_ptr as *mut GcHeader, &mut report);
            },
            None => {
                if cursor.is_finished() {
                    break;
                }
            }
        }
    }

    // --- malloc-tracked objects --------------------------------------------
    let malloc_headers: Vec<*mut GcHeader> =
        MALLOC_STATE.with(|s| s.borrow().objects.iter().copied().collect());
    for header in malloc_headers {
        if header.is_null() {
            continue;
        }
        unsafe {
            scan_object(header, &mut report);
        }
    }

    report
}

/// Best-effort payload dump around the stale slot so the offending owner
/// identifies ITSELF (which array/object shape, what tags surround the slot).
/// The heap is intact when this runs (pre-abort, post-scan), so the read is
/// safe; classification only, no dereference of the classified words.
fn payload_preview(r: &FromSpaceRef) -> String {
    let payload = (r.owner_header + GC_HEADER_SIZE) as *const u64;
    let stale_word = r.slot_offset / 8;
    let words = stale_word.saturating_add(3).min(24);
    let mut out = String::new();
    // Owner and target headers, and for an array owner its length/capacity.
    // "Which array is this, and what did it point at?" is what turns an
    // offending address into a code path — and it is what showed the bulk of
    // this instrument's offenders to be dead old-gen residue (an unmarked old
    // object holding pre-move words no minor must rewrite) rather than live
    // misses, after those counts had already produced one wrong root cause.
    // SAFETY: the heap is intact here — post-rewrite, pre-flip — and both
    // headers come from addresses the scan already walked.
    unsafe {
        let owner = r.owner_header as *const GcHeader;
        out.push_str(&format!(
            "\n    owner_hdr: obj_type={} size={} flags={:#x}",
            (*owner).obj_type,
            (*owner).size,
            (*owner).gc_flags
        ));
        if crate::gc_type_is_array!((*owner).obj_type) {
            let arr = (r.owner_header + GC_HEADER_SIZE) as *const crate::array::ArrayHeader;
            out.push_str(&format!(
                " array_len={} capacity={}",
                (*arr).length,
                (*arr).capacity
            ));
        }
        let target = (r.target - GC_HEADER_SIZE) as *const GcHeader;
        out.push_str(&format!(
            "\n    target_hdr: obj_type={} size={} flags={:#x}",
            (*target).obj_type,
            (*target).size,
            (*target).gc_flags
        ));
    }
    out.push_str("\n    payload:");
    for i in 0..words {
        let w = unsafe { payload.add(i).read() };
        let kind = match w >> 48 {
            0x7ffc => "tag",
            0x7ffd => "ptr",
            0x7ffe => "i32",
            0x7fff => "str",
            0x7ffa => "big",
            0 => {
                if crate::value::addr_class::is_plausible_heap_addr(w as usize) {
                    "BARE-ADDR"
                } else {
                    "small"
                }
            }
            _ => "f64",
        };
        let marker = if i == stale_word { ">>" } else { "" };
        out.push_str(&format!(" {marker}[{i}]{w:#x}({kind})"));
    }
    out
}

fn describe(r: &FromSpaceRef) -> String {
    format!(
        "  owner={:#x} type={} space={:?} +{} {} -> {:#x} (type={} {:?}) {} [slot dirty_now={} ever_dirty={} owner_flags={:#x} marked={}]",
        r.owner_header,
        r.owner_obj_type,
        r.owner_space,
        r.slot_offset,
        if r.nanboxed { "nanbox" } else { "bare" },
        r.target,
        r.target_obj_type,
        r.target_space,
        if r.target_forwarded {
            "MISSING-REWRITE (target moved)"
        } else {
            "DANGLING (target not evacuated)"
        },
        r.slot_dirty_now,
        r.slot_ever_dirty,
        r.owner_flags,
        r.owner_flags & GC_FLAG_MARKED != 0
    ) + payload_preview(r).as_str()
}

/// #7803 identification dump: the offender line names the owner's GC type
/// and slot offset, which for an array does not say WHICH array. Dump its
/// header words and the first payload words with a per-word classification
/// so the abort identifies the structure semantically — one run instead of
/// a watchpoint hunt (mmap ASLR defeats address-pinned watchpoints here).
unsafe fn dump_owner(r: &FromSpaceRef) {
    let header = r.owner_header as *const GcHeader;
    let user = (r.owner_header as *const u8).add(GC_HEADER_SIZE);
    let total = (*header).size as usize;
    let payload_words = ((total - GC_HEADER_SIZE) / 8).min(24);
    eprintln!(
        "[gc-fromspace-scan abort] owner dump: obj_type={} size={} first_u32={} second_u32={}",
        (*header).obj_type,
        total,
        *(user as *const u32),
        *(user.add(4) as *const u32),
    );
    let words = user as *const u64;
    for i in 0..payload_words {
        let bits = *words.add(i);
        let decoded = super::root_words::decode_root_word(bits);
        let class = match decoded {
            Some(w) => format!(
                "heap({:?}{})",
                crate::arena::classify_heap_space(w.addr()),
                match w {
                    super::root_words::RootWord::Nanboxed { .. } => ", boxed",
                    super::root_words::RootWord::Bare { .. } => ", bare",
                }
            ),
            None => "-".to_string(),
        };
        eprintln!(
            "[gc-fromspace-scan abort]   +{:<4} {:#018x} f64={:<24} {}{}",
            i * 8,
            bits,
            format!("{:e}", f64::from_bits(bits)),
            class,
            if i * 8 == r.slot_offset {
                "   <-- OFFENDER"
            } else {
                ""
            },
        );
    }
}

fn report_and_abort(report: &FromSpaceScanReport) -> ! {
    emit_report(report, "abort");
    for sample in &report.samples {
        unsafe { dump_owner(sample) };
    }
    // The scan runs inside the collector, so this backtrace names the
    // COLLECTION, not the mutator store that created the stale slot — which is
    // exactly the limitation `PERRY_GC_PROTECT_FROMSPACE` exists to remove
    // (there the fault happens at the stale *use*, with the holder live). Still
    // printed: it pins which collector phase and trigger observed the offender,
    // and it is free on a path that is about to abort.
    eprintln!(
        "[gc-fromspace-scan abort] collector backtrace:\n{}",
        std::backtrace::Backtrace::force_capture()
    );
    panic!(
        "gc from-space scan: {} missing rewrite(s), {} dangling reference(s) survived the rewrite pass",
        report.missing_rewrites, report.dangling
    );
}

pub(super) fn emit_report(report: &FromSpaceScanReport, phase: &str) {
    eprintln!(
        "[gc-fromspace-scan {}] objects={} words={} array_slack_skipped={} leaf_slack_skipped={} fwd_owners_skipped={} missing_rewrites={} dangling={} owners={} | never_dirty={} lost_dirty={} dirty_but_missed={}",
        phase,
        report.objects_scanned,
        report.words_scanned,
        report.array_slack_words_skipped,
        report.leaf_slack_words_skipped,
        report.forwarded_owners_skipped,
        report.missing_rewrites,
        report.dangling,
        report.distinct_owners.len(),
        report.never_dirty,
        report.lost_dirty,
        report.dirty_but_missed
    );
    eprintln!(
        "[gc-fromspace-scan {}]   in_snapshot={} not_in_snapshot={}",
        phase, report.in_snapshot, report.not_in_snapshot
    );
    for sample in &report.samples {
        eprintln!("{}", describe(sample));
    }
}

/// Entry point called from the copying minor, after the rewrite pass and before
/// `copying_reset_from_spaces_and_flip`.
pub(super) fn run_fromspace_scan(snapshot: &super::RememberedDirtySnapshot) {
    if !fromspace_scan_enabled() {
        return;
    }
    SNAPSHOT_PAGES.with(|c| {
        let _ = snapshot;
        *c.borrow_mut() = {
            let mut pages = crate::fast_hash::new_ptr_hash_set();
            crate::gc::barrier::for_each_remembered_slot(|slot| {
                pages.insert(crate::arena::generation_page_for_addr(slot as usize));
            });
            pages
        };
    });
    let report = scan_heap_for_fromspace_refs();
    if report.missing_rewrites > 0 || report.dangling > 0 {
        emit_report(&report, "OFFENDERS");
    } else {
        emit_report(&report, "clean");
    }
}

thread_local! {
    static SNAPSHOT_PAGES: std::cell::RefCell<crate::fast_hash::PtrHashSet<usize>> =
        std::cell::RefCell::new(crate::fast_hash::new_ptr_hash_set());
}
