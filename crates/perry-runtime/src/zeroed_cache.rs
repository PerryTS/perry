//! Zero-allocated per-thread cache tables (#11507).
//!
//! The runtime's direct-mapped / open-addressed IC and plan caches are not built with
//! `vec![EMPTY; N].into_boxed_slice()`. For a struct element that
//! is an element-by-element fill: every page of every table is written at
//! thread start, whether or not the program ever probes it (~1.9 MiB per
//! thread, paid by hello-world and by every `perry/thread` worker).
//!
//! A zeroed allocation skips the element-by-element fill,
//! but NOT the writes: mimalloc zero-fills a
//! block it cannot prove fresh (a `memset` of the whole table at thread start,
//! measured on Linux and macOS), so every page is still mapped and dirty.
//! [`ZeroPages`] takes a fixed table straight from the OS instead, on its
//! first use: a thread that never probes it maps nothing, and a page it never
//! writes stays unmapped. Both only work if a zeroed entry IS the table's
//! empty slot, which is the contract [`ZeroEmpty`] states.

/// A cache entry whose all-zero bit pattern is both a valid value and the
/// owning table's empty (miss) encoding.
///
/// # Safety
/// Every field must be an integer, `bool`, or an array of those, so all-zero
/// bytes are a valid value; and the table must treat an all-zero entry
/// exactly as it treats a never-written slot. Each cache's module has a test
/// that a freshly created table reads as empty in every slot.
pub(crate) unsafe trait ZeroEmpty: Copy {}

/// A fixed `N`-entry table on fresh zero pages, mapped by its first use
/// ([`Self::get`]). A scan or prune of a table no one used has nothing to
/// visit ([`Self::mapped`]).
pub(crate) struct ZeroPages<T: ZeroEmpty, const N: usize> {
    table: std::cell::Cell<*mut [T; N]>,
}

impl<T: ZeroEmpty, const N: usize> ZeroPages<T, N> {
    const BYTES: usize = std::mem::size_of::<[T; N]>();

    pub(crate) const fn new() -> Self {
        ZeroPages {
            table: std::cell::Cell::new(std::ptr::null_mut()),
        }
    }

    /// The table, mapped now if this is its first use.
    #[inline(always)]
    pub(crate) fn get(&self) -> *mut [T; N] {
        let table = self.table.get();
        if table.is_null() {
            self.map()
        } else {
            table
        }
    }

    /// The table if it was ever used.
    #[inline]
    pub(crate) fn mapped(&self) -> Option<*mut [T; N]> {
        let table = self.table.get();
        (!table.is_null()).then_some(table)
    }

    #[cold]
    #[inline(never)]
    fn map(&self) -> *mut [T; N] {
        const { assert!(std::mem::align_of::<T>() <= 4096) };
        // SAFETY: `T: ZeroEmpty`: the zero pages are N valid, empty entries.
        let table = unsafe { map_zero_pages(Self::BYTES) }.cast::<[T; N]>();
        if table.is_null() {
            std::alloc::handle_alloc_error(page_layout(Self::BYTES));
        }
        self.table.set(table);
        table
    }
}

impl<T: ZeroEmpty, const N: usize> Drop for ZeroPages<T, N> {
    fn drop(&mut self) {
        if let Some(table) = self.mapped() {
            // SAFETY: mapped by `map` with this size; no reference outlives
            // the owning state.
            unsafe { unmap_zero_pages(table.cast(), Self::BYTES) };
        }
    }
}

fn page_layout(bytes: usize) -> std::alloc::Layout {
    std::alloc::Layout::from_size_align(bytes, 4096).expect("zero-page table layout")
}

#[cfg(unix)]
pub(crate) unsafe fn map_zero_pages(bytes: usize) -> *mut u8 {
    let p = libc::mmap(
        std::ptr::null_mut(),
        bytes,
        libc::PROT_READ | libc::PROT_WRITE,
        libc::MAP_PRIVATE | libc::MAP_ANONYMOUS,
        -1,
        0,
    );
    if p == libc::MAP_FAILED {
        std::ptr::null_mut()
    } else {
        p.cast()
    }
}
#[cfg(unix)]
pub(crate) unsafe fn unmap_zero_pages(at: *mut u8, bytes: usize) {
    libc::munmap(at.cast(), bytes);
}
#[cfg(windows)]
pub(crate) unsafe fn map_zero_pages(bytes: usize) -> *mut u8 {
    use windows_sys::Win32::System::Memory::*;
    VirtualAlloc(
        std::ptr::null(),
        bytes,
        MEM_RESERVE | MEM_COMMIT,
        PAGE_READWRITE,
    )
    .cast()
}
#[cfg(windows)]
pub(crate) unsafe fn unmap_zero_pages(at: *mut u8, _bytes: usize) {
    use windows_sys::Win32::System::Memory::*;
    VirtualFree(at.cast(), 0, MEM_RELEASE);
}
#[cfg(not(any(unix, windows)))]
pub(crate) unsafe fn map_zero_pages(bytes: usize) -> *mut u8 {
    std::alloc::alloc_zeroed(page_layout(bytes))
}
#[cfg(not(any(unix, windows)))]
pub(crate) unsafe fn unmap_zero_pages(at: *mut u8, bytes: usize) {
    std::alloc::dealloc(at, page_layout(bytes));
}

/// A hashed cache on [`ZeroPages`] whose slots are drawn from a live PREFIX of
/// the table that doubles as the cache fills, up to the full `N` entries.
///
/// A table of `N` zero pages costs nothing until it is written, but a hashed
/// cache scatters even a few hundred entries over every page it spans: the
/// Freehand TUI held 240 transition edges on 111 of the transition cache's 128
/// pages (444 KB) and ~300 interned strings on all 32 pages of the intern
/// table. Hashing into a prefix sized to the entries actually published keeps
/// the touched pages proportional to use. A program that fills the cache grows
/// it to the same `N` entries the fixed table had, so the steady state and the
/// miss rate of a large program do not change.
///
/// The live width is `2^bits` entries. It starts at [`Self::START_BITS`]
/// (about 8 KB of entries) and doubles once the inserts that filled an empty
/// slot since the last growth reach half of it. A growth empties the prefix
/// and hands every entry it held back to the owner, which re-files it under
/// the new width ([`Self::grow`]). Slots at or above the live width are never
/// written, so a scan of the whole table still sees exactly the live entries.
pub(crate) struct PrefixPages<T: ZeroEmpty, const N: usize> {
    pages: ZeroPages<T, N>,
    bits: std::cell::Cell<u32>,
    filled: std::cell::Cell<u32>,
}

impl<T: ZeroEmpty, const N: usize> PrefixPages<T, N> {
    /// log2 of the full table.
    pub(crate) const MAX_BITS: u32 = {
        assert!(N.is_power_of_two() && N >= 2);
        N.trailing_zeros()
    };
    /// log2 of the first live width: the entries of two pages, at least two
    /// (a two-way bucket is a pair), at most the whole table.
    pub(crate) const START_BITS: u32 = {
        let per_two_pages = 8192 / std::mem::size_of::<T>();
        let bits = if per_two_pages < 2 {
            1
        } else {
            per_two_pages.ilog2()
        };
        if bits < Self::MAX_BITS {
            bits
        } else {
            Self::MAX_BITS
        }
    };

    pub(crate) const fn new() -> Self {
        PrefixPages {
            pages: ZeroPages::new(),
            bits: std::cell::Cell::new(Self::START_BITS),
            filled: std::cell::Cell::new(0),
        }
    }

    /// The table, mapped on first use. Index it only below [`Self::live_len`].
    #[inline(always)]
    pub(crate) fn get(&self) -> *mut [T; N] {
        self.pages.get()
    }

    /// The table if this thread ever used it.
    #[inline]
    pub(crate) fn mapped(&self) -> Option<*mut [T; N]> {
        self.pages.mapped()
    }

    /// log2 of the live width: a slot is `hash >> (64 - bits)` or
    /// `hash & (live_len - 1)`.
    #[inline(always)]
    pub(crate) fn bits(&self) -> u32 {
        self.bits.get()
    }

    #[inline(always)]
    pub(crate) fn live_len(&self) -> usize {
        1usize << self.bits.get()
    }

    /// Record that an insert wrote into an EMPTY slot. True when the cache
    /// has reached half of its live width and the caller should [`Self::grow`]
    /// it after the insert. Overwrites of a live entry are not counted: they
    /// do not add load.
    #[inline(always)]
    pub(crate) fn note_filled(&self) -> bool {
        let filled = self.filled.get().saturating_add(1);
        self.filled.set(filled);
        (filled as usize) * 2 >= self.live_len() && self.bits.get() < Self::MAX_BITS
    }

    /// Double the live width. Every entry of the old prefix is copied out, the
    /// prefix is emptied, and each copy is passed to `refile`, which writes it
    /// at its slot under the new width (and counts it with
    /// [`Self::note_filled`]) or drops it. A pure cache may drop them all.
    #[cold]
    #[inline(never)]
    pub(crate) fn grow(&self, mut refile: impl FnMut(T)) {
        let bits = self.bits.get();
        if bits >= Self::MAX_BITS {
            return;
        }
        let table = self.get().cast::<T>();
        let live = 1usize << bits;
        // SAFETY: the table holds N >= live entries; all-zero is the empty
        // entry (`ZeroEmpty`), and slots at or above `live` were never written.
        let held: Vec<T> = unsafe { std::slice::from_raw_parts(table, live).to_vec() };
        unsafe { std::ptr::write_bytes(table, 0, live) };
        self.bits.set(bits + 1);
        self.filled.set(0);
        for entry in held {
            refile(entry);
        }
    }

    /// Empty the live prefix, keeping its width (a cache-wide invalidation).
    /// Writes only the pages the prefix spans, and nothing when the table was
    /// never mapped.
    pub(crate) fn clear(&self) {
        if let Some(table) = self.mapped() {
            unsafe { std::ptr::write_bytes(table.cast::<T>(), 0, self.live_len()) };
            self.filled.set(0);
        }
    }

    /// [`Self::clear`] for an owner that counts every insert into an empty
    /// slot with [`Self::note_filled`] and writes the table in no other way:
    /// with no insert counted since the last clear (or growth, which re-files
    /// through the same count) the prefix is already empty and is not written.
    pub(crate) fn clear_counted(&self) {
        if self.filled.get() != 0 {
            self.clear();
        }
    }
}

#[cfg(test)]
mod prefix_pages_tests {
    use super::*;

    #[derive(Clone, Copy)]
    struct Entry {
        key: u64,
        value: u64,
    }
    // SAFETY: integer fields; key 0 is the empty slot.
    unsafe impl ZeroEmpty for Entry {}

    type Table = PrefixPages<Entry, 1024>;

    fn slot(t: &Table, key: u64) -> usize {
        (key.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> (64 - t.bits())) as usize
    }

    fn file(t: &Table, e: Entry) -> bool {
        let s = slot(t, e.key);
        unsafe {
            let at = &mut (*t.get())[s];
            let empty = at.key == 0;
            *at = e;
            empty && t.note_filled()
        }
    }

    fn assert_nothing_above_width(t: &Table) {
        let live = t.live_len();
        unsafe {
            for (i, e) in (*t.get()).iter().enumerate().skip(live) {
                assert_eq!((e.key, e.value), (0, 0), "slot {i} >= live width {live}");
            }
        }
    }

    #[test]
    fn slots_at_or_above_the_width_stay_zero_across_grow_and_clear() {
        let t = Table::new();
        assert_eq!(t.bits(), Table::START_BITS);
        assert!(t.mapped().is_none(), "nothing mapped before first use");
        let mut grew = 0;
        for key in 1..=2000u64 {
            if file(
                &t,
                Entry {
                    key,
                    value: key * 3,
                },
            ) {
                grew += 1;
                t.grow(|old| {
                    if old.key != 0 {
                        file(&t, old);
                    }
                });
            }
            assert_nothing_above_width(&t);
        }
        assert!(grew > 0);
        assert_eq!(
            t.bits(),
            Table::MAX_BITS,
            "2000 keys fill the 1024-slot table to full width"
        );
        // Re-filed entries are found at their slot under the final width.
        let mut found = 0;
        for key in 1..=2000u64 {
            let e = unsafe { (*t.get())[slot(&t, key)] };
            if e.key == key {
                assert_eq!(e.value, key * 3);
                found += 1;
            }
        }
        assert!(found > 0);
        t.clear();
        assert_nothing_above_width(&t);
        unsafe {
            assert!(
                (*t.get()).iter().all(|e| e.key == 0),
                "clear empties the live prefix"
            );
        }
        // A full-width table does not grow further.
        assert!(!t.note_filled() || t.bits() < Table::MAX_BITS);
    }

    #[test]
    fn start_width_is_two_pages_of_entries() {
        assert_eq!(PrefixPages::<Entry, 16384>::START_BITS, 9); // 8192 / 16 = 512 entries
        assert_eq!(PrefixPages::<Entry, 64>::START_BITS, 6); // capped at the table
    }
}
