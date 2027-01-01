//! Executable literals/dispatch keys are emitted image data, outside these
//! tables. The remaining atom index serves runtime-created static key lists
//! and unloadable output; its pinned Longlived leaves have agent lifetime.
//! Dynamic reuse is weak and discarded before collections or string reallocations. Neither
//! index needs a scanner or young-entry log.

use super::*;

/// Intern table entry. Each slot holds one interned string.
#[derive(Clone, Copy)]
#[repr(C)]
pub(crate) struct InternEntry {
    pub(crate) hash: u64,         // FNV-1a content hash
    pub(crate) string_ptr: usize, // pointer to StringHeader (0 = empty slot)
}

// SAFETY: integer fields only; `string_ptr == 0` is the empty slot (#11507).
unsafe impl crate::zeroed_cache::ZeroEmpty for InternEntry {}

// Static dispatch keys now live in their image descriptors. The remaining
// table serves only short dynamic strings; collisions still compare bytes.
pub(crate) const INTERN_TABLE_SIZE: usize = 8192;

/// Maximum byte length for strings eligible for interning.
pub(crate) const INTERN_MAX_BYTE_LEN: u32 = 64;

// Per-thread intern table.
//
// Each thread (main + every `perry/thread` worker) has its own arena, so
// cached `StringHeader*` pointers MUST be per-thread — a string interned
// from worker A's arena is a use-after-free / cross-arena pointer when
// read from worker B. The previous design used a single process-wide
// `static mut`, which both raced under concurrent allocation and risked
// handing back foreign-arena pointers.
crate::perry_thread_local! {
    // arm64_32 fix: HEAP-allocate this table instead of inline TLS.
    // Oversized `#[thread_local]` storage overflows the ILP32 TLS layout and its
    // writes corrupt adjacent thread-locals. Boxing keeps only a pointer in TLS.
    // Off-TLS zero pages whose live prefix grows with the entries published
    // (`zeroed_cache::PrefixPages`): every collection empties the table, so
    // a fixed 8192-slot table had all of its pages written each time.
    static INTERN_TABLE: crate::zeroed_cache::PrefixPages<InternEntry, INTERN_TABLE_SIZE> =
        const { crate::zeroed_cache::PrefixPages::new() };
}

#[path = "atom_entry.rs"]
mod atom_entry;
use atom_entry::{ATOM_ENTRY_LAYOUT, AtomEntry};

/// Residual canonical index for runtime-created static keys and unloadable
/// output. Executable literals are linker-coalesced image objects and do not
/// enter this index. Runtime atoms are pinned Longlived leaves, bounded by
/// static key vocabulary rather than runtime data.
///
/// Image literals are immutable interned keys at birth. Runtime atoms retain
/// the existing learned eligibility, independently of their pinned lifetime.
/// Pointer mismatch always falls back to comparing bytes.
pub(crate) struct AtomTable {
    /// Open addressing, linear probe, power-of-two capacity; `string_ptr == 0`
    /// is an empty slot. Entries are never removed. Heap or image storage
    /// ([`AtomSlots`]): every reader and writer goes through the same slice.
    slots: AtomSlots,
    /// What lookups read: `slots`, or no slots while `hidden`.
    seen: *const [AtomEntry],
    /// This agent's full cycle is marking ([`hide_weak_names`]).
    hidden: bool,
    /// The sweep after a marking cycle is judging the names
    /// (`pheap::sweep::names`). Look-ups see no slots until it is done.
    judging: Option<Box<Judging>>,
    len: usize,
    /// What the keyed probe reads through the agent's directory
    /// (`shapes::agent_atoms`). Heap-held, so the address the directory names
    /// is fixed from the table's birth ([`AtomTable::born`]), before the table
    /// is moved into its thread-local.
    probe: Box<ProbeView>,
}

/// A table that is being judged: the slots before `next` are, and their live
/// entries are placed in `kept`, which has the table's capacity.
struct Judging {
    next: usize,
    kept: Vec<AtomEntry>,
    dead: usize,
}

/// `seen`'s buffer and `seen.len() - 1`: null and 0 when it has no slots.
/// Rewritten with it ([`AtomTable::sync_probe`]).
#[repr(C)]
struct ProbeView {
    slots: *const AtomEntry,
    mask: usize,
}

/// Where an [`AtomTable`]'s slots live. `Image`: the program's driver-laid
/// slot array (`perry_atom_slots`, writable data, `PerryAtomImageV5::slots`),
/// claimed by the first agent at birth (`intern_birth.rs`); `Heap`: a
/// Rust-heap buffer. Both are the same weak table: inserts write a slot in
/// place, the full's metadata rewrite and prune visit every slot of either,
/// and growth always moves the table to `Heap` (the image is abandoned, never
/// written again). Not a GC object, not a root.
enum AtomSlots {
    Heap(Vec<AtomEntry>),
    Image(&'static mut [AtomEntry]),
}

impl AtomSlots {
    #[allow(dead_code)]
    fn is_image(&self) -> bool {
        matches!(self, AtomSlots::Image(_))
    }
}

impl std::ops::Deref for AtomSlots {
    type Target = [AtomEntry];
    #[inline(always)]
    fn deref(&self) -> &[AtomEntry] {
        match self {
            AtomSlots::Heap(v) => v,
            AtomSlots::Image(s) => s,
        }
    }
}

impl std::ops::DerefMut for AtomSlots {
    #[inline(always)]
    fn deref_mut(&mut self) -> &mut [AtomEntry] {
        match self {
            AtomSlots::Heap(v) => v,
            AtomSlots::Image(s) => s,
        }
    }
}

impl Drop for AtomTable {
    fn drop(&mut self) {
        crate::object::shapes::retract_agent_atoms(self.probe_addr());
    }
}

#[cfg(test)]
thread_local! {
    /// Tests: how many probing seeds (`seed_if_absent`) this thread ran.
    pub(super) static SEED_PROBES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

impl AtomTable {
    fn new() -> Self {
        AtomTable {
            slots: AtomSlots::Heap(Vec::new()),
            seen: &[],
            hidden: false,
            judging: None,
            len: 0,
            probe: Box::new(ProbeView {
                slots: std::ptr::null(),
                mask: 0,
            }),
        }
    }

    /// The address the agent's directory names for this table.
    fn probe_addr(&self) -> *const u8 {
        &*self.probe as *const ProbeView as *const u8
    }

    /// First slot of `hash`. FNV-1a ends in a multiply, so its low bits depend
    /// only on the low bits of the input bytes and cluster for ASCII keys
    /// that differ in their last characters; fold the well-mixed high half in.
    /// The driver lays out the image slots by the same rule
    /// (`codegen_abi::atom_home`).
    #[inline(always)]
    fn home(hash: u64, mask: usize) -> usize {
        crate::codegen_abi::atom_home(hash, mask)
    }

    /// The atom for `bytes` (whose FNV-1a hash is `hash`), if any.
    ///
    /// # Safety
    /// Every tabled pointer is an immortal, non-moving string for this agent.
    #[inline(always)]
    unsafe fn lookup(&self, bytes: &[u8], hash: u64) -> Option<*const StringHeader> {
        self.lookup_from(0, bytes, hash)
    }

    /// [`Self::lookup`] for a string that may itself BE the atom (`from`, or
    /// 0): a tabled pointer equal to it answers without comparing bytes, which
    /// is the common case for a key a list already holds.
    ///
    /// # Safety
    /// As [`Self::lookup`].
    #[inline(always)]
    unsafe fn lookup_from(
        &self,
        from: usize,
        bytes: &[u8],
        hash: u64,
    ) -> Option<*const StringHeader> {
        // The builtin global names are image atoms that are never seeded:
        // their table is the global object's static layout.
        match self.lookup_in_table(from, bytes, hash) {
            Some(atom) => Some(atom),
            None => crate::object::runtime_layouts::builtin_global_atom(bytes, hash),
        }
    }

    /// The tabled atom for `bytes`, without the builtin-global answer. This is
    /// the registration probe: a name being registered is not asked whether it
    /// is a builtin global (that is a question of the lookup path, which still
    /// asks it by name).
    ///
    /// # Safety
    /// As [`Self::lookup`].
    #[inline(always)]
    unsafe fn lookup_in_table(
        &self,
        from: usize,
        bytes: &[u8],
        hash: u64,
    ) -> Option<*const StringHeader> {
        let slots = &*self.seen;
        if slots.is_empty() {
            return self.lookup_hidden(from, bytes, hash);
        }
        let mask = slots.len() - 1;
        let mut i = Self::home(hash, mask);
        loop {
            let entry = &slots[i];
            if entry.string_ptr == 0 {
                return None;
            }
            if entry.hash == hash {
                let existing = entry.string_ptr as *const StringHeader;
                if entry.string_ptr == from {
                    return Some(existing);
                }
                if (*existing).byte_len as usize == bytes.len()
                    && std::slice::from_raw_parts(string_data(existing), bytes.len()) == bytes
                {
                    return Some(existing);
                }
            }
            i = (i + 1) & mask;
        }
    }

    /// [`Self::lookup_in_table`] while `seen` has no slots. The table holds
    /// its names weakly, so one that nothing else references is white, and
    /// returning it makes a strong reference neither the SATB log nor
    /// allocate-black observes: shade it.
    ///
    /// # Safety
    /// As [`Self::lookup`].
    #[cold]
    #[inline(never)]
    unsafe fn lookup_hidden(
        &self,
        from: usize,
        bytes: &[u8],
        hash: u64,
    ) -> Option<*const StringHeader> {
        let atom = self.probe_from(from, bytes, hash).ok()?;
        #[cfg(test)]
        if self.slots.is_image()
            && image_storage_sabotaged(ImageStorageSabotage::HiddenLookupSkipsShade)
        {
            return Some(atom);
        }
        if !is_image_string(atom) {
            crate::gc::gc_weak_read_shade(crate::value::STRING_TAG | atom as u64);
        }
        Some(atom)
    }

    /// Seeding entry probe: return an atom or the vacant slot ending the probe.
    /// Read-only queries retain their Option return path; carrying a vacant
    /// slot through that path would add work to every successful key query.
    /// The slot is valid only until this table grows or is otherwise mutated.
    #[inline(always)]
    unsafe fn probe_from(
        &self,
        from: usize,
        bytes: &[u8],
        hash: u64,
    ) -> Result<*const StringHeader, usize> {
        if self.slots.is_empty() {
            return Err(0);
        }
        let mask = self.slots.len() - 1;
        let mut i = Self::home(hash, mask);
        loop {
            let entry = &self.slots[i];
            if entry.string_ptr == 0 {
                return Err(i);
            }
            if entry.hash == hash && !(self.judging.is_some() && Self::dead(entry.string_ptr)) {
                let existing = entry.string_ptr as *const StringHeader;
                if entry.string_ptr == from {
                    return Ok(existing);
                }
                if (*existing).byte_len as usize == bytes.len()
                    && std::slice::from_raw_parts(string_data(existing), bytes.len()) == bytes
                {
                    return Ok(existing);
                }
            }
            i = (i + 1) & mask;
        }
    }

    /// Static seeding has both the immutable bytes and their final pointer.
    /// Reuse the miss's vacant slot instead of repeating the hash probe.
    /// Growth invalidates that slot and uses the ordinary insertion path.
    unsafe fn seed_if_absent(&mut self, bytes: &[u8], hash: u64, atom: *const StringHeader) {
        #[cfg(test)]
        SEED_PROBES.with(|probes| probes.set(probes.get() + 1));
        let Err(vacant) = self.probe_from(atom as usize, bytes, hash) else {
            return;
        };
        if (self.len + 1) * 2 > self.slots.len() {
            self.insert(hash, atom);
        } else {
            // GC_STORE_AUDIT(ROOT): Same weak metadata custody as static seeding's ordinary insert: the caller supplies an immutable non-moving agent atom; no GC allocation occurs between probing and installing it.
            self.fill(vacant, AtomEntry::new(hash, atom));
        }
    }

    /// Table `atom` under `hash`. The caller has proved no atom exists for
    /// its text. Rust-heap only: never allocates on the GC heap.
    fn insert(&mut self, hash: u64, atom: *const StringHeader) {
        if (self.len + 1) * 2 > self.slots.len() {
            self.resize((self.slots.len() * 2).max(256));
        }
        let entry = AtomEntry::new(hash, atom);
        let vacant = Self::vacant(&self.slots, hash);
        self.fill(vacant, entry);
    }

    /// The new `entry` takes the vacant slot `i`. Behind the judge it goes into
    /// `kept` too: the judge does not come back.
    fn fill(&mut self, i: usize, entry: AtomEntry) {
        self.slots[i] = entry;
        self.len += 1;
        if let Some(judging) = self.judging.as_deref_mut()
            && i < judging.next
        {
            let i = Self::vacant(&judging.kept, entry.hash);
            judging.kept[i] = entry;
        }
    }

    /// The vacant slot that ends the probe of `hash` in `slots`.
    fn vacant(slots: &[AtomEntry], hash: u64) -> usize {
        let mask = slots.len() - 1;
        let mut i = Self::home(hash, mask);
        while slots[i].string_ptr != 0 {
            i = (i + 1) & mask;
        }
        i
    }

    /// The entry of the tabled string at `address`, to be replaced: one table.
    fn entry_of(&mut self, address: usize) -> Option<&mut AtomEntry> {
        self.judge(usize::MAX);
        self.slots.iter_mut().find(|e| e.string_ptr == address)
    }

    /// Only while the table is judged (`pheap::sweep::names`, the invariant).
    fn dead(address: usize) -> bool {
        use crate::pheap::{cmark, sweep};
        sweep::dead_in_unswept(address - crate::gc::GC_HEADER_SIZE)
            && !cmark::sabotaged(cmark::SAB_DEADNAMES)
    }

    /// Judge up to `n` more slots. True when none is left: the live entries are
    /// the table then, in the storage it has.
    fn judge(&mut self, n: usize) -> bool {
        let capacity = self.slots.len();
        let Some(judging) = self.judging.as_deref_mut() else {
            return true;
        };
        if judging.next == 0 {
            judging.kept = vec![AtomEntry::default(); capacity];
        }
        let end = judging.next.saturating_add(n).min(capacity);
        for &entry in &self.slots[judging.next..end] {
            if entry.string_ptr == 0 {
                continue;
            }
            if Self::dead(entry.string_ptr) {
                judging.dead += 1;
            } else {
                let i = Self::vacant(&judging.kept, entry.hash);
                judging.kept[i] = entry;
            }
        }
        judging.next = end;
        if end != capacity {
            return false;
        }
        if let Some(judging) = self.judging.take()
            && judging.dead != 0
        {
            self.len -= judging.dead;
            match &mut self.slots {
                AtomSlots::Heap(slots) => *slots = judging.kept,
                AtomSlots::Image(slots) => slots.copy_from_slice(&judging.kept),
            }
        }
        self.sync_probe();
        true
    }

    #[cfg(feature = "external-gc")]
    fn root_promoted_program_atom(&mut self, atom: *const StringHeader) {
        if let Some(entry) = self
            .slots
            .iter_mut()
            .find(|e| e.string_ptr == atom as usize)
        {
            entry.native_program_root = true;
        }
    }

    /// Room for `additional` more atoms without growing on the way.
    fn reserve(&mut self, additional: usize) {
        let cap = ((self.len + additional) * 2).next_power_of_two().max(256);
        if cap > self.slots.len() {
            self.resize(cap);
        }
    }

    fn resize(&mut self, cap: usize) {
        self.judge(usize::MAX);
        // A filled table, not a zeroed allocation: freed tables of earlier
        // growth are reused already mapped (a zeroed allocation took fresh
        // pages on every growth: +70 faults on fastify_inject).
        // Growth of image storage moves the table to the heap: the image
        // slots are abandoned and never written again.
        let old = std::mem::replace(
            &mut self.slots,
            AtomSlots::Heap(vec![AtomEntry::default(); cap]),
        );
        #[cfg(test)]
        if old.is_image() && image_storage_sabotaged(ImageStorageSabotage::GrowthDropsImageEntries)
        {
            self.len = 0;
            self.sync_probe();
            return;
        }
        self.replace_from(&old);
    }

    /// Re-place the live entries of `old` (the previous `slots`) into the
    /// fresh `slots`.
    fn replace_from(&mut self, old: &[AtomEntry]) {
        // A string's key word is `key_word_of_hash` of its text, and the
        // keyed probe takes an entry's home from that word alone.
        assert!(self.slots.len() as u64 <= 1 << 32);
        for &entry in old.iter().filter(|e| e.string_ptr != 0) {
            self.place(entry);
        }
        self.sync_probe();
    }

    /// Entries were removed (prune): re-place the survivors so every probe
    /// chain is unbroken, in the storage the table has. Heap storage takes a
    /// fresh buffer of the same capacity; image storage is re-placed in
    /// place (only its claiming agent ever touches it).
    fn rebuild_after_removal(&mut self) {
        let capacity = self.slots.len();
        match &mut self.slots {
            AtomSlots::Heap(_) => {
                let old = std::mem::replace(
                    &mut self.slots,
                    AtomSlots::Heap(vec![AtomEntry::default(); capacity]),
                );
                self.replace_from(&old);
            }
            AtomSlots::Image(slots) => {
                let live: Vec<AtomEntry> = slots
                    .iter()
                    .filter(|e| e.string_ptr != 0)
                    .copied()
                    .collect();
                slots.fill(AtomEntry::default());
                self.replace_from(&live);
            }
        }
    }

    fn place(&mut self, entry: AtomEntry) {
        let i = Self::vacant(&self.slots, entry.hash);
        self.slots[i] = entry;
    }

    /// `slots` or `hidden` changed: refresh what lookups and the probe read
    /// (the agent's table published the probe's view at its birth).
    fn sync_probe(&mut self) {
        // Derived from the buffer, not from `&self.slots`: the next insert
        // writes a slot in place, which ends any borrow of the slice.
        let seen: *const [AtomEntry] = match &mut self.slots {
            _ if self.hidden || self.judging.is_some() => &[],
            AtomSlots::Heap(v) => std::ptr::slice_from_raw_parts(v.as_mut_ptr(), v.len()),
            AtomSlots::Image(s) => &raw const **s,
        };
        self.seen = seen;
        (self.probe.slots, self.probe.mask) = match seen.len() {
            0 => (std::ptr::null(), 0),
            len => (seen.cast(), len - 1),
        };
    }
}

/// `StringHeader::refcount` values from here up are the string's KEY WORD:
/// [`key_word_of_hash`] of its text's FNV-1a hash (`key_bytes_hash`, the hash
/// the layouts and the atom index use). Below it the word is the ownership
/// hint (0 shared, 1 unique owner). The word is a pure function of the text:
/// it names no atom and no table position, so it is never stale, has nothing
/// to free and is the same in every agent and in a byte image of the string.
/// It is written only into a shared string (word 0), whose text never changes
/// (in-place append requires the word to be 1), and never for an index-like
/// text, so a key word also says "not an array index". A text whose word
/// would be 0 or 1 (2 of 2^32) is not recorded; it is hashed at every use.
pub(crate) const KEY_WORD_MIN: u32 = 2;

/// The key word of a text with FNV-1a hash `hash`: the 32 bits
/// [`AtomTable::home`] masks, so the word alone gives the entry's home, and
/// an entry whose own hash folds to the same word is the candidate (its text
/// is then compared; its full hash is the one the layouts want).
#[inline(always)]
pub(crate) fn key_word_of_hash(hash: u64) -> u32 {
    (hash ^ (hash >> 32)) as u32
}

/// The agent's atom index as the keyed probe reads it: the slot buffer and
/// its mask, from the agent's directory (one thread-pointer-relative load,
/// no lazy thread-local). Null before the agent's first atom and while its
/// full cycle marks ([`hide_weak_names`]).
#[inline(always)]
unsafe fn agent_index(atoms: *const u8) -> (*const AtomEntry, usize) {
    let t = atoms as *const ProbeView;
    if t.is_null() {
        return (std::ptr::null(), 0);
    }
    ((*t).slots, (*t).mask)
}

/// Are the `len` bytes at `a` and `b` equal? Word-wise, no call. Both are
/// string payloads, so the 8 bytes before each payload's end are inside the
/// allocation for every length (a `StringHeader` precedes the payload): a
/// text shorter than a word is compared in the top bytes of that word.
#[inline(always)]
unsafe fn text_eq(a: *const u8, b: *const u8, len: usize) -> bool {
    let word = |p: *const u8| std::ptr::read_unaligned(p as *const u64);
    if len < 8 {
        if len == 0 {
            return true;
        }
        return (word(a.add(len).sub(8)) ^ word(b.add(len).sub(8))) >> (64 - 8 * len) == 0;
    }
    let mut i = 0;
    while i + 8 < len {
        if word(a.add(i)) != word(b.add(i)) {
            return false;
        }
        i += 8;
    }
    word(a.add(len - 8)) == word(b.add(len - 8))
}

/// The property atom for the short string payload `data` of `len` bytes
/// (1..=5) with FNV-1a hash `hash`, or null: the entry's hash, then one word
/// compare against the atom's first payload word (a property atom keeps its
/// creation hash after its text, so that word is inside its allocation for
/// every length). Nothing is materialised.
///
/// # Safety
/// `data` holds exactly `len` text bytes from its low byte up, zero above.
#[inline(always)]
pub(crate) unsafe fn short_key_atom(
    atoms: *const u8,
    len: u32,
    data: u64,
    hash: u64,
) -> *const StringHeader {
    if agent_index(atoms).0.is_null() {
        return short_key_atom_hidden(len, data, hash);
    }
    let a = short_key_atom_indexed(atoms, len, data, hash);
    if !a.is_null() {
        return a;
    }
    short_key_atom_miss(len, data, hash)
}

/// [`short_key_atom`] while the index has no slots: the table's own lookup,
/// which shades the name it returns.
#[cold]
#[inline(never)]
unsafe fn short_key_atom_hidden(len: u32, data: u64, hash: u64) -> *const StringHeader {
    match atom_lookup(&data.to_le_bytes()[..len as usize], hash) {
        Some(a) if (*a).flags & PROPERTY_ATOM != 0 => a,
        _ => std::ptr::null(),
    }
}

/// [`short_key_atom`] from the agent's atom index alone: null when the index
/// has no property atom of the text. A leaf: no call.
///
/// # Safety
/// As [`short_key_atom`].
#[inline(always)]
pub(crate) unsafe fn short_key_atom_indexed(
    atoms: *const u8,
    len: u32,
    data: u64,
    hash: u64,
) -> *const StringHeader {
    let (slots, mask) = agent_index(atoms);
    if !slots.is_null() {
        let text_mask = (1u64 << (8 * len)) - 1;
        let mut i = AtomTable::home(hash, mask);
        loop {
            let entry = &*slots.add(i);
            if entry.string_ptr == 0 {
                break;
            }
            if entry.hash == hash {
                let a = entry.string_ptr as *const StringHeader;
                if (*a).flags & PROPERTY_ATOM != 0
                    && (*a).byte_len == len
                    && std::ptr::read_unaligned(string_data(a) as *const u64) & text_mask == data
                {
                    return a;
                }
            }
            i = (i + 1) & mask;
        }
    }
    std::ptr::null()
}

/// The never-seeded builtin global names (image atoms in the global
/// object's static layout), as [`AtomTable::lookup_from`] asks them.
#[cold]
#[inline(never)]
unsafe fn short_key_atom_miss(len: u32, data: u64, hash: u64) -> *const StringHeader {
    let bytes = data.to_le_bytes();
    match crate::object::runtime_layouts::builtin_global_atom(&bytes[..len as usize], hash) {
        Some(a) if (*a).flags & PROPERTY_ATOM != 0 => a,
        _ => std::ptr::null(),
    }
}

/// The property atom of heap string `key`'s text and the text's hash, from
/// `key`'s key word `word` (`>= KEY_WORD_MIN`): the word is the entry's home,
/// an entry whose hash folds to the word and whose text equals `key`'s is the
/// atom. `(null, _)` when no property atom has the text. A key that is
/// itself the atom never comes here (its flag answers before the word is
/// read), so there is no pointer-equal case to test.
///
/// # Safety
/// `key` is a live heap `StringHeader` whose `refcount` is `word`.
#[inline(always)]
pub(crate) unsafe fn key_word_atom(
    atoms: *const u8,
    key: *const StringHeader,
    word: u32,
) -> (*const StringHeader, u64) {
    let found = key_word_atom_indexed(atoms, key, word);
    if !found.0.is_null() {
        return found;
    }
    key_first_atom(key)
}

/// [`key_word_atom`] from the agent's atom index alone: `(null, 0)` when the
/// probe from the word's home reaches an empty slot. A leaf: no call. The
/// candidate is decided by its text (flag, length, bytes); the entry's hash
/// is only handed out, it is not compared (equal texts have equal hashes).
///
/// # Safety
/// As [`key_word_atom`].
#[inline(always)]
pub(crate) unsafe fn key_word_atom_indexed(
    atoms: *const u8,
    key: *const StringHeader,
    word: u32,
) -> (*const StringHeader, u64) {
    let (slots, mask) = agent_index(atoms);
    if !slots.is_null() {
        let len = (*key).byte_len;
        let mut i = word as usize & mask;
        loop {
            let entry = &*slots.add(i);
            if entry.string_ptr == 0 {
                break;
            }
            let a = entry.string_ptr as *const StringHeader;
            if (*a).flags & PROPERTY_ATOM != 0
                && (*a).byte_len == len
                && text_eq(string_data(a), string_data(key), len as usize)
            {
                return (a, entry.hash);
            }
            i = (i + 1) & mask;
        }
    }
    (std::ptr::null(), 0)
}

/// The property atom of plain heap string `key`'s text and the text's hash,
/// by its bytes; a shared `key` takes its key word here, so its next use as a
/// key is [`key_word_atom`]. `(null, hash)` when no property atom has the
/// text. Allocates nothing on the GC heap.
///
/// # Safety
/// `key` is a live heap `StringHeader` that is not a property atom and whose
/// text is not index-like.
#[cold]
#[inline(never)]
pub(crate) unsafe fn key_first_atom(key: *const StringHeader) -> (*const StringHeader, u64) {
    let bytes = std::slice::from_raw_parts(string_data(key), (*key).byte_len as usize);
    let hash = crate::object::key_bytes_hash(bytes.as_ptr(), bytes.len());
    let word = key_word_of_hash(hash);
    // A shared string's text is immutable, and an image string is not this
    // agent's to write. Nor is an empty string: `""` may be the headerless
    // static `PERRY_EMPTY_STRING`, and its atom is seeded at birth anyway.
    if word >= KEY_WORD_MIN
        && !bytes.is_empty()
        && (*key).refcount == 0
        && !super::is_image_string(key)
    {
        (*(key as *mut StringHeader)).refcount = word;
    }
    match atom_lookup(bytes, hash) {
        Some(a) if (*a).flags & PROPERTY_ATOM != 0 => (a, hash),
        _ => (std::ptr::null(), hash),
    }
}

crate::perry_thread_local! {
    /// Per agent, like the cache: an atom is a string in THIS agent's heap.
    /// Born holding the program's names ([`AtomTable::born`]).
    pub(crate) static ATOMS: std::cell::UnsafeCell<AtomTable> =
        std::cell::UnsafeCell::new(AtomTable::born());
}

#[path = "intern_birth.rs"]
mod birth;
pub(crate) use birth::{agent_atoms_born, program_colour_image};

/// The atom for `bytes`, without allocating. `None` when no atom exists — or
/// when the agent's table is already torn down.
#[inline]
pub(crate) fn atom_lookup(bytes: &[u8], hash: u64) -> Option<*const StringHeader> {
    atom_lookup_here(bytes, hash)
}

/// [`atom_lookup`] in the caller's body, for the intern entry's miss arm.
#[inline(always)]
fn atom_lookup_here(bytes: &[u8], hash: u64) -> Option<*const StringHeader> {
    ATOMS
        .try_with(|t| unsafe { (*t.get()).lookup(bytes, hash) })
        .ok()
        .flatten()
}

/// The atom with `key`'s text, if one exists. `hash` is the FNV-1a hash of
/// `key`'s bytes (`key_bytes_hash`). Allocation-free, GC-free. `None` for a text
/// of more than [`INTERN_MAX_BYTE_LEN`] bytes, which can have an atom too.
///
/// # Safety
/// `key` is a live heap `StringHeader`.
#[inline]
pub(crate) unsafe fn atom_for_key(
    key: *const StringHeader,
    hash: u64,
) -> Option<*const StringHeader> {
    if key.is_null() || (*key).byte_len > INTERN_MAX_BYTE_LEN {
        return None;
    }
    if is_image_string(key) {
        return Some(key);
    }
    let bytes = std::slice::from_raw_parts(string_data(key), (*key).byte_len as usize);
    ATOMS
        .try_with(|t| (*t.get()).lookup_from(key as usize, bytes, hash))
        .ok()
        .flatten()
}

/// Mint (or find) the atom for a pooled literal: the one string object this
/// agent uses for that text from now on. Called from `__perry_init_strings_*`
/// in place of `js_string_from_bytes` for pool entries that can be property
/// keys (any text but the empty one). `hash` is the pool's
/// precomputed FNV-1a hash of the bytes — the same function as every other
/// key hash here.
///
/// An image allocation: the atom is not interned and does not adopt the
/// weak intern cache's string (see
/// `AtomTable`: identity, never eligibility). A text of any length can be a
/// key, and the site that spells it compares its own string with the list's.
///
/// The minted atom is a program property atom, exactly as a literal image
/// registered by `js_string_register_property_atom` is (§3.5): it carries its
/// creation hash, so `property_atom` answers with it and a data key with the
/// same spelling (JSON.parse, a computed key) meets the program's literal at
/// one address. A tabled string that is not a property atom (legacy layout
/// seeding) is replaced by it, as registration replaces one.
///
/// `_is_wtf8` is part of the emitted call only: the bytes say it themselves.
#[unsafe(no_mangle)]
pub extern "C" fn js_string_pool_atom(
    bytes: *const u8,
    len: u32,
    hash: u64,
    _is_wtf8: i32,
) -> *mut StringHeader {
    if len == 0 {
        // The empty text's atom is the runtime image seeded at birth.
        return crate::object::runtime_layouts::empty_string_atom() as *mut StringHeader;
    }
    if bytes.is_null() {
        return image_string(bytes, len);
    }
    let input = unsafe { std::slice::from_raw_parts(bytes, len as usize) };
    let existing = atom_lookup(input, hash);
    if let Some(atom) = existing
        && unsafe { (*atom).flags } & PROPERTY_ATOM != 0
    {
        #[cfg(feature = "external-gc")]
        if crate::gc::host_owns_payload(atom as usize) && !unsafe { is_program_atom(atom) } {
            unsafe { (*(atom as *mut StringHeader)).flags |= PROGRAM_ATOM };
            ATOMS.with(|t| unsafe {
                let table = &mut *t.get();
                table.root_promoted_program_atom(atom);
            });
        }
        return atom as *mut StringHeader;
    }
    // Nothing is held across the allocation: `bytes` is read-only data in the
    // compiled image. Shared (`refcount = 0`) like every pool literal.
    let atom: *const StringHeader = program_atom_image(bytes, len, hash);
    let _ = ATOMS.try_with(|t| unsafe {
        let table = &mut *t.get();
        match existing.and_then(|old| {
            table
                .slots
                .iter_mut()
                .find(|entry| entry.string_ptr == old as usize)
        }) {
            // GC_STORE_AUDIT(ROOT): Weak metadata custody, not a strong root: ATOMS is agent TLS. program_atom_image creates pinned long-lived image string, then replaces only weak metadata address. scan_property_atoms registered gc/mod.rs1028 repairs addresses ONLY in metadata rewrite phase; dead_owner.rs249/274 prunes before sweep.
            Some(entry) => entry.set_atom(atom),
            None => table.insert(hash, atom),
        }
    });
    atom as *mut StringHeader
}

/// Test hook: an atom of `text` that no way of making one has tabled.
#[cfg(test)]
pub(crate) fn test_untabled_atom(text: &str) -> *const StringHeader {
    let hash = crate::object::key_bytes_hash(text.as_ptr(), text.len());
    program_atom_image(text.as_ptr(), text.len() as u32, hash)
}

/// An image string laid out as a property atom: the payload, its NUL, then
/// the creation hash at the next 8-byte boundary (`property_atom_hash`).
fn program_atom_image(bytes: *const u8, len: u32, hash: u64) -> *mut StringHeader {
    let header_size = std::mem::size_of::<StringHeader>();
    let hash_at = (header_size + len as usize + 1).div_ceil(8) * 8;
    let (string, data) = super::string_storage_alloc_longlived((hash_at + 8 - header_size) as u32);
    unsafe {
        let (units, flags) = super::raw_string_metadata(bytes, len);
        super::init_string_header(string, units, len, len, 0, flags);
        (*string).flags |= IMAGE_ATOM_FLAGS;
        std::ptr::copy_nonoverlapping(bytes, data, len as usize);
        // GC_STORE_AUDIT(POINTER_FREE): Writes byte0 string terminator into property atom payload; not a managed slot.
        data.add(len as usize).write(0);
        // GC_STORE_AUDIT(POINTER_FREE): Writes precomputed u64 string hash into trailing payload metadata; hash is consumed as integer, never traced as JSValue.
        std::ptr::write_unaligned(
            ((data.add(len as usize + 1) as usize + 7) & !7) as *mut u64,
            hash,
        );
        let header = (string as *mut u8).sub(crate::gc::GC_HEADER_SIZE) as *mut crate::gc::GcHeader;
        crate::gc::pin_object_non_young(header);
    }
    string
}

/// I2 birth funnel. Longlived is an existing image space: never reset and
/// never selected by old-page defrag or idle compaction. The leaf pin prevents
/// full sweep from invalidating the header, without a root or pin-summary walk.
fn image_string(bytes: *const u8, len: u32) -> *mut StringHeader {
    let string = js_string_from_bytes_longlived(bytes, len);
    unsafe {
        let header = (string as *mut u8).sub(crate::gc::GC_HEADER_SIZE) as *mut crate::gc::GcHeader;
        crate::gc::pin_object_non_young(header);
    }
    string
}

/// Test hook: evict `bytes` from the intern CACHE (a collision would).
#[cfg(test)]
pub(crate) fn test_evict_interned(bytes: &[u8]) {
    let hash = crate::object::key_bytes_hash(bytes.as_ptr(), bytes.len());
    with_intern_table(|table| unsafe {
        (*table)[intern_slot(hash)] = InternEntry {
            hash: 0,
            string_ptr: 0,
        };
    });
}

/// Discard weak addresses before any object can move or its storage be reused.
/// Called at collection scope entry and before a tracked string realloc.
/// Unrelated reallocations cannot invalidate a StringHeader address. No entry
/// keeps its string alive, and no heap-change scope may publish an entry.
///
/// A collection opens several heap-change scopes in a row and nothing is
/// published while one is open: the table is written only when an entry was
/// published since it was last emptied (`publish_intern_entry` is its one
/// writer of a non-empty entry, and counts each into an empty slot).
pub(crate) fn discard_weak_interns() {
    let _ = INTERN_TABLE.try_with(|c| c.clear_counted());
}

/// This agent's full cycle starts (`marking`) or ends its mark: the window in
/// which a name only a weak table holds may be white, from the snapshot to
/// the slice that prunes the tables and builds the sweep.
///
/// The atom index shows its lookups no slots, so each takes the miss arm it
/// already has, whose out-of-line probe shades the name it returns. The intern
/// cache starts empty: an entry published later names a string that was
/// reachable at the snapshot, born since, or shaded by that probe.
pub(crate) fn hide_weak_names(marking: bool) {
    if marking {
        discard_weak_interns();
    }
    let _ = ATOMS.try_with(|t| {
        // SAFETY: the agent's own table; no lookup is running in a GC slice.
        let table = unsafe { &mut *t.get() };
        table.hidden = marking;
        table.sync_probe();
    });
}

#[inline]
pub(crate) fn with_intern_table<R>(
    f: impl FnOnce(*mut [InternEntry; INTERN_TABLE_SIZE]) -> R,
) -> R {
    INTERN_TABLE.with(|c| f(c.get()))
}

/// The slot `hash` selects in the intern table's live prefix.
#[inline]
pub(crate) fn intern_slot(hash: u64) -> usize {
    INTERN_TABLE.with(|c| (hash as usize) & (c.live_len() - 1))
}

/// A heap change can move or free another object after a callback returns.
/// Never publish an address inside that window. Collection entry and string
/// realloc invalidation make ordinary lookups safe without checking the scope.
#[inline]
fn publish_intern_entry(hash: u64, key: *const StringHeader) {
    if crate::gc::heap_generation::heap_change_open() {
        return;
    }
    INTERN_TABLE.with(|c| unsafe {
        let entry = &mut (*c.get())[(hash as usize) & (c.live_len() - 1)];
        let filled_empty = entry.string_ptr == 0;
        *entry = InternEntry {
            hash,
            string_ptr: key as usize,
        };
        // A growth re-files every entry under the doubled width: an intern
        // must keep returning the canonical pointer it returned before the
        // growth, as it did before the table had a live width.
        if filled_empty && c.note_filled() {
            c.grow(|old| {
                if old.string_ptr != 0 {
                    let slot = &mut (*c.get())[(old.hash as usize) & (c.live_len() - 1)];
                    let empty = slot.string_ptr == 0;
                    *slot = old;
                    if empty {
                        c.note_filled();
                    }
                }
            });
        }
    });
}

/// Intern a property-name string. Returns the canonical pointer for
/// the given content. `hash` is the pre-computed FNV-1a hash.
#[unsafe(no_mangle)]
pub extern "C" fn js_string_intern(key: *const StringHeader, hash: u64) -> *const StringHeader {
    if key.is_null() || !is_valid_string_ptr(key) {
        return key;
    }
    unsafe {
        let byte_len = (*key).byte_len;
        if byte_len > INTERN_MAX_BYTE_LEN {
            return key;
        }

        // Executable image strings are shared immutable leaves. Their data
        // header already carries the eligibility appropriate to that site;
        // neither the weak table nor a mutator may write into the image.
        let gc_header =
            (key as *const u8).sub(crate::gc::GC_HEADER_SIZE) as *mut crate::gc::GcHeader;
        if (*gc_header)._reserved == STRING_IMAGE_MARKER {
            return key;
        }

        let slot = intern_slot(hash);
        let hit = with_intern_table(|table| {
            let entry = &(*table)[slot];
            if entry.string_ptr != 0 && entry.hash == hash {
                let existing = entry.string_ptr as *const StringHeader;
                if existing == key
                    || ((*existing).byte_len == byte_len
                        && intern_content_equals(key, existing, byte_len))
                {
                    return Some(existing);
                }
            }
            None
        });
        if let Some(existing) = hit {
            return existing;
        }

        let bytes = std::slice::from_raw_parts(string_data(key), byte_len as usize);
        if let Some(atom) = atom_lookup_here(bytes, hash) {
            publish_intern_entry(hash, atom);
            return atom;
        }

        // Miss or collision — insert (evict on collision)
        publish_intern_entry(hash, key);

        // Mark as interned in GcHeader
        let gc_header =
            (key as *const u8).sub(crate::gc::GC_HEADER_SIZE) as *mut crate::gc::GcHeader;
        (*gc_header).gc_flags |= crate::gc::GC_FLAG_INTERNED;

        // Force shared — never mutate interned strings in-place
        (*(key as *mut StringHeader)).refcount = 0;

        key
    }
}

/// Materialize an immutable AOT dispatch descriptor into the current thread's
/// intern table. The precomputed content hash selects the existing direct-
/// mapped slot without re-hashing; content comparison preserves correctness
/// across hash collisions while keeping the table's per-thread RSS unchanged.
pub(crate) fn intern_dispatch_bytes(
    static_dispatch_id: usize,
    bytes: *const u8,
    byte_len: usize,
    precomputed_hash: u64,
    is_wtf8: bool,
) -> *const StringHeader {
    if (bytes.is_null() && byte_len != 0) || byte_len > u32::MAX as usize {
        return std::ptr::null();
    }
    let input = if byte_len == 0 {
        &[][..]
    } else {
        unsafe { std::slice::from_raw_parts(bytes, byte_len) }
    };
    let hash = if static_dispatch_id != 0 {
        precomputed_hash
    } else {
        let mut hash = 0xcbf2_9ce4_8422_2325u64;
        for &byte in input {
            hash ^= byte as u64;
            hash = hash.wrapping_mul(0x0100_0000_01b3);
        }
        hash
    };
    intern_prehashed_bytes(bytes, byte_len, hash, is_wtf8)
}

/// One content probe with a hash already supplied by codegen or a caller.
/// Separating hashing from this body lets runtime literal callers fold FNV at
/// their call site, while using the existing weak intern table.
pub(super) fn intern_prehashed_bytes(
    bytes: *const u8,
    byte_len: usize,
    hash: u64,
    is_wtf8: bool,
) -> *const StringHeader {
    let input = if byte_len == 0 {
        &[][..]
    } else {
        unsafe { std::slice::from_raw_parts(bytes, byte_len) }
    };
    let slot = intern_slot(hash);

    let hit = with_intern_table(|table| unsafe {
        let entry = &mut (*table)[slot];
        if entry.string_ptr == 0 {
            return None;
        }
        let existing = entry.string_ptr as *const StringHeader;
        if entry.hash == hash
            && (*existing).byte_len as usize == byte_len
            && std::slice::from_raw_parts(
                (existing as *const u8).add(std::mem::size_of::<StringHeader>()),
                byte_len,
            ) == input
        {
            return Some(existing);
        }
        None
    });
    if let Some(existing) = hit {
        return existing;
    }

    if let Some(atom) = atom_lookup(input, hash) {
        publish_intern_entry(hash, atom);
        return atom;
    }

    let key = if is_wtf8 {
        js_string_from_wtf8_bytes(bytes, byte_len as u32)
    } else {
        js_string_from_bytes(bytes, byte_len as u32)
    };
    unsafe {
        let gc_header =
            (key as *const u8).sub(crate::gc::GC_HEADER_SIZE) as *mut crate::gc::GcHeader;
        (*gc_header).gc_flags |= crate::gc::GC_FLAG_INTERNED;
        (*key).refcount = 0;
    }
    publish_intern_entry(hash, key);
    key
}

/// Byte-level content comparison for intern table lookups.
#[inline(always)]
unsafe fn intern_content_equals(
    a: *const StringHeader,
    b: *const StringHeader,
    byte_len: u32,
) -> bool {
    let data_a = (a as *const u8).add(std::mem::size_of::<StringHeader>());
    let data_b = (b as *const u8).add(std::mem::size_of::<StringHeader>());
    std::slice::from_raw_parts(data_a, byte_len as usize)
        == std::slice::from_raw_parts(data_b, byte_len as usize)
}

/// Compute FNV-1a hash incrementally over concatenated content a||b
/// without allocating the result. Caller guarantees both pointers are
/// valid when their respective lengths are >0.
#[inline(always)]
pub(crate) unsafe fn fnv1a_concat(
    a: *const StringHeader,
    a_len: u32,
    b: *const StringHeader,
    b_len: u32,
) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    if a_len > 0 {
        let data = (a as *const u8).add(std::mem::size_of::<StringHeader>());
        for i in 0..a_len as usize {
            h ^= *data.add(i) as u64;
            h = h.wrapping_mul(0x100000001b3);
        }
    }
    if b_len > 0 {
        let data = (b as *const u8).add(std::mem::size_of::<StringHeader>());
        for i in 0..b_len as usize {
            h ^= *data.add(i) as u64;
            h = h.wrapping_mul(0x100000001b3);
        }
    }
    h
}

/// Check if concat(a, b) matches the content of an existing interned string.
/// Caller guarantees pointers are valid when their respective lengths are >0.
#[inline(always)]
pub(crate) unsafe fn concat_content_matches(
    a: *const StringHeader,
    a_len: u32,
    b: *const StringHeader,
    b_len: u32,
    existing: *const StringHeader,
) -> bool {
    let ex_data = (existing as *const u8).add(std::mem::size_of::<StringHeader>());
    if a_len > 0 {
        let a_data = (a as *const u8).add(std::mem::size_of::<StringHeader>());
        if std::slice::from_raw_parts(a_data, a_len as usize)
            != std::slice::from_raw_parts(ex_data, a_len as usize)
        {
            return false;
        }
    }
    if b_len > 0 {
        let b_data = (b as *const u8).add(std::mem::size_of::<StringHeader>());
        if std::slice::from_raw_parts(b_data, b_len as usize)
            != std::slice::from_raw_parts(ex_data.add(a_len as usize), b_len as usize)
        {
            return false;
        }
    }
    true
}

/// #11507: the table is zero-allocated rather than filled, so a thread's first
/// view of it must be an empty slot everywhere.
#[cfg(test)]
#[test]
fn fresh_thread_intern_table_reads_empty_everywhere() {
    std::thread::spawn(|| {
        with_intern_table(|table| unsafe {
            for entry in (*table).iter() {
                assert_eq!((entry.hash, entry.string_ptr), (0, 0));
            }
        });
    })
    .join()
    .unwrap();
}

/// Empty every slot so a test does not inherit another test's weak entries
/// on a reused thread.
#[cfg(test)]
pub(crate) fn test_clear_intern_table() {
    with_intern_table(|table| unsafe {
        for entry in (*table).iter_mut() {
            *entry = InternEntry {
                hash: 0,
                string_ptr: 0,
            };
        }
    });
}

/// The pointer the slot for `hash` currently names (0 when empty).
#[cfg(test)]
pub(crate) fn test_intern_slot_ptr(hash: u64) -> usize {
    with_intern_table(|table| unsafe { (*table)[intern_slot(hash)].string_ptr })
}

/// Initialise a raw string allocation (e.g. an old-generation one a test
/// allocated directly) with ASCII `bytes`.
///
/// # Safety
/// `ptr` must be a string allocation with room for `bytes`.
#[cfg(test)]
pub(crate) unsafe fn test_init_string_bytes(ptr: *mut StringHeader, bytes: &[u8]) {
    init_string_header(
        ptr,
        bytes.len() as u32,
        bytes.len() as u32,
        bytes.len() as u32,
        0,
        0,
    );
    std::ptr::copy_nonoverlapping(bytes.as_ptr(), string_data(ptr) as *mut u8, bytes.len());
}

/// Read-only intern-table probe: the canonical pointer for `bytes`, or `None`
/// when they are not currently tabled. Never inserts, never allocates, never
/// touches GC state — safe to call with unrooted raw pointers live.
pub(crate) fn intern_lookup_bytes(bytes: &[u8]) -> Option<*const StringHeader> {
    if bytes.is_empty() || bytes.len() > INTERN_MAX_BYTE_LEN as usize {
        return None;
    }
    let hash = crate::object::key_bytes_hash(bytes.as_ptr(), bytes.len());
    let slot = intern_slot(hash);
    with_intern_table(|table| unsafe {
        let entry = &(*table)[slot];
        if entry.string_ptr != 0 && entry.hash == hash {
            let existing = entry.string_ptr as *const StringHeader;
            if (*existing).byte_len as usize == bytes.len()
                && std::slice::from_raw_parts(super::string_data(existing), bytes.len()) == bytes
            {
                return Some(existing);
            }
        }
        None
    })
}

// Property atoms retain their creation hash after the byte payload. Plain
// strings carry no hash and keep the existing string ABI and allocation size.
const PROPERTY_ATOM: u32 = 1 << 3;
const PROGRAM_ATOM: u32 = 1 << 4;
/// The atom flags of every image string (codegen's literal images and the
/// runtime's layout key images, which share their symbols).
pub(crate) const IMAGE_ATOM_FLAGS: u32 = PROPERTY_ATOM | PROGRAM_ATOM;

/// Is `key` a property atom (the one atom of its text in this agent, its
/// creation hash stored after the payload)?
#[inline(always)]
pub(crate) unsafe fn is_property_atom(key: *const StringHeader) -> bool {
    (*key).flags & PROPERTY_ATOM != 0
}

/// Object model step 5 (case 2c): a coloured program atom carries its colour
/// in `flags` bits 16..24 (mask bit + 1; 0 = no colour) and 24..32 (the
/// colour slot), written once per agent by [`set_atom_colour`] before user
/// code runs. A record's colour masks are then one flags load per key at mint
/// (`object/layout_probe.rs`), not a table lookup.
const ATOM_COLOUR_SHIFT: u32 = 16;

/// The colour `(mask bit, slot)` of program atom `key`, if it has one.
///
/// # Safety
/// `key` is a live `StringHeader`.
#[inline(always)]
pub(crate) unsafe fn atom_colour(key: *const StringHeader) -> Option<(u32, u32)> {
    let f = (*key).flags;
    if f & IMAGE_ATOM_FLAGS != IMAGE_ATOM_FLAGS {
        return None;
    }
    let c = (f >> ATOM_COLOUR_SHIFT) & 0xFF;
    (c != 0).then(|| (c - 1, f >> (ATOM_COLOUR_SHIFT + 8)))
}

/// Give this agent's atom of `bytes` colour `(bit, slot)`; returns that atom.
/// A colour that does not fit (`bit >= 127`, `slot >= 256`) stays unset, so
/// those keys never enter a mask. One caller: the per-atom loop of
/// `layout_probe::seed_colours`.
#[inline]
pub(crate) unsafe fn set_atom_colour(
    bytes: &[u8],
    hash: u64,
    bit: u32,
    slot: u32,
) -> Option<*const StringHeader> {
    if bit >= 127 || slot >= 256 {
        return None;
    }
    let a = atom_lookup(bytes, hash)?;
    if !is_program_atom(a) {
        return None;
    }
    // An image atom is immutable data that codegen already coloured; only an
    // atom the runtime allocated for the text is written here.
    if atom_colour(a) != Some((bit, slot)) {
        if super::is_image_string(a) {
            return None;
        }
        let s = a as *mut StringHeader;
        (*s).flags = ((*s).flags & 0xFFFF)
            | ((bit + 1) << ATOM_COLOUR_SHIFT)
            | (slot << (ATOM_COLOUR_SHIFT + 8));
    }
    Some(a)
}

/// Is `key` a program atom (a property atom the compiled image or a pool
/// literal owns: immortal, the one atom of its text)?
#[inline(always)]
pub(crate) unsafe fn is_program_atom(key: *const StringHeader) -> bool {
    (*key).flags & IMAGE_ATOM_FLAGS == IMAGE_ATOM_FLAGS
}

pub(crate) unsafe fn property_atom_hash(key: *const StringHeader) -> u64 {
    debug_assert!((*key).flags & PROPERTY_ATOM != 0);
    std::ptr::read_unaligned(
        (((string_data(key).add((*key).byte_len as usize + 1) as usize) + 7) & !7) as *const u64,
    )
}

/// The atom of `key`'s spelling if one exists, without allocating or
/// inserting: a property atom answers from its stored hash and identity, a
/// plain string by hashing its bytes. `None` also when the only tabled string
/// is not a property atom: no object's ordered keys can then hold the spelling.
pub(crate) unsafe fn existing_property_atom(
    key: *const StringHeader,
) -> Option<*const StringHeader> {
    let bytes = std::slice::from_raw_parts(string_data(key), (*key).byte_len as usize);
    let existing = if (*key).flags & PROPERTY_ATOM != 0 {
        let hash = property_atom_hash(key);
        ATOMS
            .try_with(|t| (*t.get()).lookup_from(key as usize, bytes, hash))
            .ok()
            .flatten()?
    } else {
        atom_lookup(
            bytes,
            crate::object::key_bytes_hash(bytes.as_ptr(), bytes.len()),
        )?
    };
    ((*existing).flags & PROPERTY_ATOM != 0).then_some(existing)
}

pub(crate) unsafe fn property_atom(key: *const StringHeader) -> *const StringHeader {
    if (*key).flags & PROPERTY_ATOM != 0 {
        let hash = property_atom_hash(key);
        let bytes = std::slice::from_raw_parts(string_data(key), (*key).byte_len as usize);
        return ATOMS.with(|t| {
            let table = &mut *t.get();
            if let Some(existing) = table.lookup_from(key as usize, bytes, hash) {
                if (*existing).flags & PROPERTY_ATOM != 0 {
                    return existing;
                }
                if let Some(entry) = table.entry_of(existing as usize) {
                    // GC_STORE_AUDIT(ROOT): Weak metadata custody, not a strong root: ATOMS stores canonical PROPERTY_ATOM key as weak metadata, not a retention edge. gc/mod.rs1028 registers metadata-only address repair; dead_owner.rs249/274 prunes dead owners. Agent TLS bounds lifetime.
                    entry.set_atom(key);
                    return key;
                }
            }
            table.insert(hash, key);
            key
        });
    }
    let bytes = crate::string::OwnedStringBytes::copy_from_header(key);
    let hash = crate::object::key_bytes_hash(bytes.as_bytes().as_ptr(), bytes.as_bytes().len());
    if let Some(atom) = atom_lookup(bytes.as_bytes(), hash)
        && (*atom).flags & PROPERTY_ATOM != 0
    {
        return atom;
    }
    mint_property_atom(bytes.as_bytes(), hash, (*key).utf16_len, (*key).flags)
}

/// The property atom spelled by `bytes` (UTF-8 text, as a Node-API name
/// arrives): the existing atom when the text has one, otherwise one atom is
/// minted straight from the bytes. No intermediate string is allocated, so a
/// name that is already some shape's key costs one hash and one table probe.
///
/// # Safety
/// The returned atom is an unrooted heap pointer: the caller hands it to a
/// rooting consumer before anything else can allocate.
pub(crate) unsafe fn property_atom_from_bytes(bytes: &[u8]) -> *const StringHeader {
    let hash = crate::object::key_bytes_hash(bytes.as_ptr(), bytes.len());
    if let Some(atom) = atom_lookup(bytes, hash)
        && (*atom).flags & PROPERTY_ATOM != 0
    {
        return atom;
    }
    let (units, flags) = super::raw_string_metadata(bytes.as_ptr(), bytes.len() as u32);
    mint_property_atom(bytes, hash, units, flags)
}

/// The property atom of a key name spelled in runtime code (`"prototype"`,
/// `"constructor"`, a descriptor field, a builtin method name), for a single
/// lookup or definition by that name. A fresh string per call would be
/// allocated, scanned and dropped; the atom is found with one probe, and the
/// first use mints it. The `'static` bound keeps data-derived text (an index,
/// a user string) out: such text never becomes an atom here.
///
/// The result is an unrooted heap pointer, as `js_string_from_bytes`'s is.
#[inline]
pub(crate) fn static_key_atom(name: &'static [u8]) -> *mut StringHeader {
    // SAFETY: `name` is text of the runtime image; the caller treats the
    // result as it treated a fresh string.
    unsafe { property_atom_from_bytes(name) as *mut StringHeader }
}

/// Allocate the atom of `bytes` (no atom with this text exists) and publish it
/// in the agent's atom table, replacing a plain string entry of the same text.
///
/// The atom is born in the old generation: a name outlives the nursery, and a
/// table that names only old, image or pinned strings is one no minor can
/// move or kill, so the copying minor skips both of its passes over it
/// ([`scan_property_atoms`], [`prune_property_atoms`]); a full still
/// rewrites moved atoms and prunes dead ones.
unsafe fn mint_property_atom(
    bytes: &[u8],
    hash: u64,
    units: u32,
    flags: u32,
) -> *const StringHeader {
    let len = bytes.len();
    let atom = crate::arena::arena_alloc_gc_old_born_tenured(
        (std::mem::size_of::<StringHeader>() + len + 1).div_ceil(8) * 8 + 8,
        8,
        crate::gc::GC_TYPE_STRING,
    ) as *mut StringHeader;
    // GC_STORE_AUDIT(POINTER_FREE): StringHeader contains only utf16_len,byte_len,capacity,refcount,flags scalars; newly allocated atom header has no child pointer fields.
    atom.write(StringHeader {
        utf16_len: units,
        byte_len: len as u32,
        capacity: len as u32,
        refcount: 0,
        flags: flags | PROPERTY_ATOM,
    });
    std::ptr::copy_nonoverlapping(bytes.as_ptr(), string_data(atom) as *mut u8, len);
    // GC_STORE_AUDIT(POINTER_FREE): Writes byte0 string terminator into property atom payload; not a managed slot.
    (string_data(atom) as *mut u8).add(len).write(0);
    // GC_STORE_AUDIT(POINTER_FREE): Writes u64 key hash into trailing payload metadata; scalar data never traced as JSValue.
    std::ptr::write_unaligned(
        (((string_data(atom).add(len + 1) as usize) + 7) & !7) as *mut u64,
        hash,
    );
    let _ = ATOMS.try_with(|t| {
        let table = &mut *t.get();
        if let Some(existing) = table.lookup(bytes, hash)
            && let Some(entry) = table.entry_of(existing as usize)
        {
            // GC_STORE_AUDIT(ROOT): Weak metadata custody, not a strong root: Fresh atom replaces equivalent plain-string entry in agent-local weak ATOMS. Repair occurs only after trace and dead entries are pruned before sweep (intern.rs893-920, gc/mod.rs1028, dead_owner.rs249/274).
            entry.set_atom(atom);
            return;
        }
        table.insert(hash, atom);
    });
    atom
}

/// [`existing_property_atom`] for a string key VALUE: a heap string, or an
/// SSO immediate whose text is read from the value itself, so no heap copy
/// of the key is made. `None` for any other value and for a spelling no
/// property atom has.
///
/// # Safety
/// `bits` is a live key value.
#[inline]
pub(crate) unsafe fn existing_property_atom_of_value(bits: u64) -> Option<*const StringHeader> {
    let key = crate::JSValue::from_bits(bits);
    if key.is_string() {
        return existing_property_atom(key.as_string_ptr());
    }
    if !key.is_short_string() {
        return None;
    }
    let mut scratch = [0u8; crate::value::SHORT_STRING_MAX_LEN];
    let bytes = crate::string::js_string_key_bytes(key, &mut scratch)?;
    let atom = atom_lookup(
        bytes,
        crate::object::key_bytes_hash(bytes.as_ptr(), bytes.len()),
    )?;
    ((*atom).flags & PROPERTY_ATOM != 0).then_some(atom)
}

pub(crate) unsafe fn property_atom_from_value(bits: u64) -> u64 {
    // A spelling that already has its atom is answered from the value (an
    // SSO key needs no heap copy); only a new spelling mints one below.
    if let Some(atom) = existing_property_atom_of_value(bits) {
        return crate::JSValue::string_ptr(atom as *mut _).bits();
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let key = scope.root_nanbox_f64(f64::from_bits(bits));
    let header = crate::value::js_get_string_pointer_unified(key.get_nanbox_f64());
    crate::JSValue::string_ptr(property_atom(header as *const StringHeader) as *mut _).bits()
}

/// Called by literal initialization before module execution. The image itself
/// is the program atom; no copied literal or per-site identity is installed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_string_register_property_atom(key: *const StringHeader) {
    let hash = property_atom_hash(key);
    let _ = ATOMS.try_with(|t| {
        let table = &mut *t.get();
        let bytes = std::slice::from_raw_parts(string_data(key), (*key).byte_len as usize);
        let vacant = match table.probe_from(0, bytes, hash) {
            Ok(existing) => {
                if existing == key {
                    return;
                }
                if (*existing).flags & PROPERTY_ATOM != 0 {
                    #[cfg(feature = "external-gc")]
                    if crate::gc::host_owns_payload(existing as usize) {
                        (*(existing as *mut StringHeader)).flags |= PROGRAM_ATOM;
                        table.root_promoted_program_atom(existing);
                        return;
                    }
                    debug_assert!(
                        !is_program_atom(existing),
                        "a program atom already owns {:?} at a different address",
                        std::str::from_utf8(bytes)
                    );
                    // A live data atom already owns this spelling. Keep canonical
                    // equality until it dies; source-name membership is immutable.
                    if !is_image_string(existing) {
                        (*(existing as *mut StringHeader)).flags |= PROGRAM_ATOM;
                    }
                    return;
                }
                // Legacy layout seeding precedes pools and makes plain pinned
                // strings. They are not table keys: adopt the image atom here.
                if let Some(entry) = table.entry_of(existing as usize) {
                    // GC_STORE_AUDIT(ROOT): Weak metadata custody, not a strong root: Program-name seeding adopts immutable image atom only when existing canonical entry is not already a live data atom. Agent-local weak ATOMS participates in metadata repair and pre-sweep pruning, not marking.
                    entry.set_atom(key);
                    return;
                }
                usize::MAX
            }
            Err(vacant) => vacant,
        };
        // A miss reuses the probe's vacant slot instead of probing again.
        // Growth invalidates the slot and uses the ordinary insertion path.
        if vacant != usize::MAX && (table.len + 1) * 2 <= table.slots.len() {
            // GC_STORE_AUDIT(ROOT): Same weak metadata custody as the ordinary insert: key is an immutable image atom; no GC allocation occurs between the probe and installing it.
            table.fill(vacant, AtomEntry::new(hash, key));
            return;
        }
        table.insert(hash, key);
    });
}

/// Dynamic names are weak metadata. Host program names keep their canonical
/// address alive for aliases in the agent's immutable layout probes.
// Never inlined: the scanner table knows a scanner by its address, and a body this
// small would get one copy, with its own address, in every codegen unit.
#[inline(never)]
pub(crate) fn scan_property_atoms(visitor: &mut crate::gc::RuntimeRootVisitor<'_>) {
    #[cfg(feature = "external-gc")]
    if crate::gc::host_active() {
        let _ = ATOMS.try_with(|t| unsafe {
            for entry in (*t.get()).slots.iter_mut() {
                if entry.native_program_root {
                    visitor.visit_usize_slot(&mut entry.string_ptr);
                }
            }
        });
    }
    #[cfg(not(feature = "external-gc"))]
    let _ = visitor;
}

/// Installing a host heap on an agent that already owns atoms could import
/// standalone addresses into the host heap. The table is born holding the
/// program's immutable image names (`intern_birth`): those are no such address.
#[cfg(feature = "external-gc")]
pub(crate) fn native_program_atom_directory_is_empty() -> bool {
    ATOMS
        .try_with(|t| unsafe {
            (*t.get()).slots.iter().all(|e| {
                e.string_ptr == 0
                    || crate::value::addr_class::is_static_string_address(e.string_ptr)
            })
        })
        .unwrap_or(true)
}

/// Called only after the host heap finished and swept: no payload may be
/// dereferenced, including atoms the table still names. The slot buffer is
/// kept, so the published probe view stays valid. The table goes back to its
/// birth, holding the program's names: an image key stays THE atom of its
/// spelling, so a host that names a property again meets the image and not a
/// second, heap atom of the same text.
#[cfg(feature = "external-gc")]
pub(crate) fn reset_native_program_atom_directory() {
    let _ = ATOMS.try_with(|t| unsafe {
        let table = &mut *t.get();
        table.slots.fill(AtomEntry::default());
        table.len = 0;
        table.seed_program_names();
    });
    crate::object::layout_probe::reset_native_atom_colours();
}

/// The end of a marking cycle: the table is judged before a page is swept
/// (`pheap::sweep::names`). False: there is nothing to judge.
pub(crate) fn open_name_judging() -> bool {
    ATOMS
        .try_with(|t| {
            // SAFETY: the agent's own table; no lookup is running in a collection.
            let table = unsafe { &mut *t.get() };
            if table.len == 0 {
                return false;
            }
            table.judging = Some(Box::new(Judging {
                next: 0,
                kept: Vec::new(),
                dead: 0,
            }));
            table.sync_probe();
            true
        })
        .unwrap_or(false)
}
/// Judge up to `n` slots. True when the table names live cells only.
pub(crate) fn judge_names(n: usize) -> bool {
    // SAFETY: the agent's own table; an allocation runs inside no look-up.
    ATOMS
        .try_with(|t| unsafe { (*t.get()).judge(n) })
        .unwrap_or(true)
}
/// The heap goes away with its thread, and nothing asks for a name again.
pub(crate) fn forget_name_judging() {
    let _ = ATOMS.try_with(|t| {
        // SAFETY: as above.
        let table = unsafe { &mut *t.get() };
        table.judging = None;
        table.sync_probe();
    });
}

pub(crate) fn prune_property_atoms(is_dead: &dyn Fn(usize) -> bool) {
    let _ = ATOMS.try_with(|t| unsafe {
        let table = &mut *t.get();
        #[cfg(test)]
        if sweep_skips_image_storage() && table.slots.is_image() {
            return;
        }
        let mut removed = false;
        for entry in table.slots.iter_mut() {
            if entry.string_ptr != 0 && is_dead(entry.string_ptr) {
                // GC_STORE_AUDIT(POINTER_FREE): Weak atom pruning writes string_ptr=0 after is_dead; removes pointer rather than installing an edge.
                entry.string_ptr = 0;
                #[cfg(feature = "external-gc")]
                {
                    entry.native_program_root = false;
                }
                table.len -= 1;
                removed = true;
            }
        }
        if removed {
            table.rebuild_after_removal();
        }
    });
}

/// Sabotage twins of the image-storage GC tests, per thread.
#[cfg(test)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum ImageStorageSabotage {
    None,
    /// The full's atom passes (metadata rewrite and prune) skip image storage.
    SweepSkipsImage,
    /// Growth out of image storage drops the image's entries.
    GrowthDropsImageEntries,
    /// A lookup while the full marks does not shade a name in image storage.
    HiddenLookupSkipsShade,
}

#[cfg(test)]
thread_local! {
    static IMAGE_STORAGE_SABOTAGE: std::cell::Cell<ImageStorageSabotage> =
        const { std::cell::Cell::new(ImageStorageSabotage::None) };
}

#[cfg(test)]
fn image_storage_sabotaged(which: ImageStorageSabotage) -> bool {
    IMAGE_STORAGE_SABOTAGE.with(|c| c.get()) == which
}

#[cfg(test)]
fn sweep_skips_image_storage() -> bool {
    image_storage_sabotaged(ImageStorageSabotage::SweepSkipsImage)
}

#[cfg(test)]
pub(crate) fn sabotage_image_storage(which: ImageStorageSabotage) {
    IMAGE_STORAGE_SABOTAGE.with(|c| c.set(which));
}

/// Test hook: does this thread's table name `addr` in any slot?
#[cfg(test)]
pub(crate) fn test_atom_table_names(addr: usize) -> bool {
    ATOMS
        .try_with(|t| unsafe { (*t.get()).slots.iter().any(|e| e.string_ptr == addr) })
        .unwrap()
}

/// Test hook: this thread's table moves to image storage of `capacity`
/// slots (a leaked zeroed array standing in for `perry_atom_slots`), holding
/// the entries it holds, as a claimed image would.
#[cfg(test)]
pub(crate) fn test_move_atoms_to_image_storage(capacity: usize) {
    let _ = ATOMS.try_with(|t| unsafe {
        let table = &mut *t.get();
        assert!(capacity.is_power_of_two() && table.len * 2 <= capacity);
        let image: &'static mut [AtomEntry] =
            Box::leak(vec![AtomEntry::default(); capacity].into_boxed_slice());
        let old = std::mem::replace(&mut table.slots, AtomSlots::Image(image));
        table.replace_from(&old);
    });
}

/// Test hook: (image storage?, capacity, atom count) of this thread's table.
#[cfg(test)]
pub(crate) fn test_atom_storage() -> (bool, usize, usize) {
    ATOMS
        .try_with(|t| unsafe {
            let table = &*t.get();
            (table.slots.is_image(), table.slots.len(), table.len)
        })
        .unwrap()
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_string_register_property_atoms(
    keys: *const *const StringHeader,
    count: u32,
) {
    for i in 0..count as usize {
        js_string_register_property_atom(*keys.add(i));
    }
}

#[cfg(test)]
mod seed_probe_tests {
    use super::*;

    #[repr(C)]
    struct Atom {
        header: StringHeader,
        bytes: [u8; 32],
    }

    fn atom(bytes: &[u8]) -> Box<Atom> {
        let mut result = Box::new(Atom {
            header: StringHeader {
                utf16_len: bytes.len() as u32,
                byte_len: bytes.len() as u32,
                capacity: bytes.len() as u32,
                refcount: 0,
                flags: 0,
            },
            bytes: [0; 32],
        });
        result.bytes[..bytes.len()].copy_from_slice(bytes);
        result
    }

    #[test]
    fn static_seed_preserves_first_identity_through_collisions_and_growth() {
        // Deliberately collide every text, including equal-length names.
        let atoms: Vec<_> = (0..300)
            .map(|i| atom(format!("key-{i:03}").as_bytes()))
            .collect();
        let duplicate = atom(b"key-017");
        let mut table = AtomTable::new();
        let hash = 23;
        unsafe {
            for (i, key) in atoms.iter().enumerate() {
                let bytes = &key.bytes[..key.header.byte_len as usize];
                table.seed_if_absent(bytes, hash, &key.header);
                table.seed_if_absent(bytes, hash, &key.header);
                assert_eq!(table.len, i + 1);
            }
            let capacity = table.slots.len();
            table.seed_if_absent(b"key-017", hash, &duplicate.header);
            assert_eq!(table.len, atoms.len());
            assert_eq!(table.slots.len(), capacity);
            for key in &atoms {
                let bytes = &key.bytes[..key.header.byte_len as usize];
                assert_eq!(table.lookup(bytes, hash), Some(&key.header as *const _));
            }
            assert_eq!(table.lookup(b"missing", hash), None);
        }
    }

    #[test]
    fn static_seed_uses_reserved_capacity_without_changing_canonical_identity() {
        let first = atom(b"reserved");
        let duplicate = atom(b"reserved");
        let mut table = AtomTable::new();
        table.reserve(10);
        let capacity = table.slots.len();
        unsafe {
            table.seed_if_absent(b"reserved", 42, &first.header);
            table.seed_if_absent(b"reserved", 42, &duplicate.header);
            assert_eq!(
                table.lookup(b"reserved", 42),
                Some(&first.header as *const _)
            );
        }
        assert_eq!(table.len, 1);
        assert_eq!(table.slots.len(), capacity);
    }
}

#[cfg(test)]
#[path = "early_realm_atom_tests.rs"]
mod early_realm_atom_tests;

/// The intern table grows its live prefix, a discard empties it, and after a
/// re-intern of the same content no slot at or above the width holds anything.
#[cfg(test)]
#[test]
fn intern_prefix_grows_and_nothing_lives_above_the_width() {
    std::thread::spawn(|| {
        type Table = crate::zeroed_cache::PrefixPages<InternEntry, INTERN_TABLE_SIZE>;
        let names: Vec<String> = (0..3000).map(|i| format!("rss1_key_{i}")).collect();
        let intern_all = || {
            for n in &names {
                let h = crate::object::key_bytes_hash(n.as_ptr(), n.len());
                let s = intern_prehashed_bytes(n.as_ptr(), n.len(), h, false);
                assert!(!s.is_null());
            }
        };
        let above_width = || {
            INTERN_TABLE.with(|c| unsafe {
                let live = c.live_len();
                (*c.get())
                    .iter()
                    .skip(live)
                    .filter(|e| e.string_ptr != 0)
                    .count()
            })
        };
        intern_all();
        assert!(
            INTERN_TABLE.with(|c| c.bits()) > Table::START_BITS,
            "3000 names grow the table"
        );
        assert_eq!(above_width(), 0);
        discard_weak_interns();
        INTERN_TABLE.with(|c| unsafe {
            assert!(
                (*c.get()).iter().all(|e| e.string_ptr == 0),
                "discard empties every slot"
            );
        });
        intern_all();
        assert_eq!(above_width(), 0);
    })
    .join()
    .unwrap();
}
