//! R-COPY-BUMP (a, b): where a copying minor puts one copy, and its header.
//!
//! A copy is one header test, a bump, a word copy and a forwarding store
//! (MINORCOST1 design, section 3). This file is the bump and the header: the
//! survivor copy bumps the collector's [`crate::arena::SurvivorCursor`], the
//! promoted copy the promotion extent or the old arena's current block, and
//! the destination header is written once, as the source word with its flags
//! and age patched. The birth facts the general allocators record (cycle
//! birth colour, object-start bit, promoted page entry) are recorded here in
//! the same order. Everything else (a block change, an oversized or odd-sized
//! copy, no room in the old arena's current block) takes the old allocators
//! unchanged, so a copy lands at the address it always did.
use super::*;

impl<const PAR: bool> CopyingNurseryCollector<PAR> {
    /// Place one copy of `total` bytes (the source header's size) whose
    /// destination header is `word`; return the destination user pointer with
    /// that header written. `payload` is `total - GC_HEADER_SIZE`; `pinned`
    /// (only read when `promote`) is the promoted page's pinned accounting.
    #[inline(always)]
    pub(super) unsafe fn place_copy(
        &mut self,
        promote: bool,
        word: GcHeader,
        payload: usize,
        pinned: impl FnOnce() -> bool,
    ) -> *mut u8 {
        let (obj_type, total) = (word.obj_type, word.size as usize);
        let (gc_flags, reserved) = (word.gc_flags, word._reserved);
        let bumpable = total & 7 == 0 && total < crate::arena::COPY_BUMP_LARGE;
        #[cfg(test)]
        let bumpable = bumpable && !reference::old_allocators();
        if bumpable {
            let raw = if promote {
                match crate::gc::old_free_take_promoted(total) {
                    Some(user) => {
                        crate::arena::old_note_extent_copy(self.old_arena, total);
                        Some((user - GC_HEADER_SIZE) as *mut u8)
                    }
                    None => crate::arena::old_bump(self.old_arena, total),
                }
            } else {
                self.survivor_cursor.bump(total)
            };
            if let Some(raw) = raw {
                let header = raw as *mut GcHeader;
                header.write(word);
                super::barrier::gc_note_cycle_birth_of(header, crate::gc::gc_birth_extra_flags());
                crate::arena::record_arena_object_start(raw as usize, obj_type);
                if promote {
                    crate::arena::defer_promoted_old_object_page_registration(
                        raw as usize,
                        total,
                        pinned(),
                    );
                }
                return raw.add(GC_HEADER_SIZE);
            }
        }
        // The old allocators birth the header; the copy patches its flags and
        // age, as before R-COPY-BUMP.
        let user = if promote {
            crate::arena::arena_alloc_gc_promoted(payload, 8, obj_type, pinned())
        } else {
            self.survivor_cursor.slow(payload, obj_type)
        };
        let header = header_from_user_ptr(user);
        (*header)._reserved = reserved;
        (*header).gc_flags = gc_flags;
        user
    }
}

/// Copy a payload of `bytes` (a multiple of 8 when small): a small payload as
/// fixed-size moves, which compile to plain loads and stores, not a call.
#[inline(always)]
pub(super) unsafe fn copy_payload(src: *const u8, dst: *mut u8, bytes: usize) {
    use std::ptr::copy_nonoverlapping as copy;
    match bytes {
        0 => {}
        8 => copy(src, dst, 8),
        16 => copy(src, dst, 16),
        24 => copy(src, dst, 24),
        32 => copy(src, dst, 32),
        40 => copy(src, dst, 40),
        48 => copy(src, dst, 48),
        56 => copy(src, dst, 56),
        64 => copy(src, dst, 64),
        _ => copy(src, dst, bytes),
    }
}

/// The reference arm of `gc/tests/copy_cursor.rs`: every copy takes the old
/// allocators, as before R-COPY-BUMP.
#[cfg(test)]
pub(crate) mod reference {
    use std::cell::Cell;

    thread_local! {
        static OLD_ALLOCATORS: Cell<bool> = const { Cell::new(false) };
    }

    pub(crate) fn old_allocators() -> bool {
        OLD_ALLOCATORS.with(Cell::get)
    }

    pub(crate) fn set_old_allocators(on: bool) {
        OLD_ALLOCATORS.with(|c| c.set(on));
    }
}

/// Sabotage switch for the move-hook twin of `gc/tests/copy_cursor.rs`.
#[cfg(test)]
pub(crate) mod sabotage {
    use std::cell::Cell;

    thread_local! {
        static SKIP_MOVE_HOOK: Cell<bool> = const { Cell::new(false) };
    }

    pub(crate) fn skips_move_hook() -> bool {
        SKIP_MOVE_HOOK.with(Cell::get)
    }

    pub(crate) fn set_skip_move_hook(on: bool) {
        SKIP_MOVE_HOOK.with(|c| c.set(on));
    }
}
