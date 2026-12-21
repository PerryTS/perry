//! The [[Prototype]] as a fact of the shape.
//!
//! A ShapeId's `proto_id` already names its receivers' prototype: two objects
//! share a ShapeId only if they share a prototype (`shapes::object_proto_id`).
//! This module adds the way back from that identity to the object, so a
//! receiver needs no per-instance record of its prototype: its ShapeId names
//! the identity, and the identity's WORD is the receiver's [[Prototype]].
//!
//! * Which identities have a word: [`proto_id_carries_word`]. These are a
//!   recorded prototype's serial, `MIXED` (class | serial, which uses the
//!   serial's word) and `UNIQUE` (a prototype with no serial, one identity per
//!   link), and CLASS (a declared or synthetic class holder). Null, the
//!   default and per-object identities answer by themselves.
//!   CLASS words also represent unbuilt declared holders as `undefined`; a
//!   negative probe admits only the empty word.
//! * One word per IDENTITY, not per shape record: every shape of one
//!   prototype names the same word. The
//!   words live in stable pages (an address never moves). The pages are
//!   addressed directly by `ShapeRecord.proto_cell`, so a record's prototype
//!   read is one load. The prototype funnel
//!   (`shapes::transition_object_shape_prototype`) writes the word before any
//!   shape names the identity.
//! * Who reads it: a function constructor's instance, the receiver the funnel
//!   links without a meta record. A receiver that has a meta record anyway
//!   (link flags, a per-object identity) keeps the same bits in it, which is
//!   the cheaper read.
//! * GC: the word is a traced edge of its CARRIERS, like the record's keys
//!   word (`gc_shape_prototype_edge_slot`), so a prototype lives exactly while
//!   something reaches it.
//!   - In a full trace only the first carrier of each identity emits the edge
//!     ([`identity_edge_slot`]): that visit marks the prototype.
//!   - A minor never traces an old carrier, so [`scan_shape_prototype_words_mut`]
//!     roots every word that names a young object (the young log).
//!   - Rewrite passes repair every word through forwarding.
//!   - [`prune_dead_shape_prototypes`] clears a word whose prototype died.
//! * Workers: serial identities are not seeded. CLASS records carry class
//!   ids only, and each agent publishes its own identity word.

use std::cell::Cell;

use super::{PROTO_ID_CLASS, PROTO_ID_DEFAULT, PROTO_ID_MIXED, PROTO_ID_NULL, PROTO_ID_PER_OBJECT};
use crate::codegen_abi::LayoutWord;

/// The tag bits of a prototype identity (`shapes::PROTO_ID_*`).
const PROTO_ID_TAG_MASK: u64 = 3 << 62;
/// The serial bits of a `MIXED` identity (`shapes::PROTO_ID_MIXED_SERIAL_BITS`).
const MIXED_SERIAL_MASK: u64 = (1 << 30) - 1;
const PAGE_SHIFT: usize = 10;
const PAGE_LEN: usize = 1 << PAGE_SHIFT;
const PAGE_MASK: usize = PAGE_LEN - 1;

/// One page of identity words, with the full-trace epoch each word's edge
/// was last emitted in (`identity_edge_slot`): the perry-abi row, because a
/// program's static proto pages are laid out by the driver (R-PROTO-STATIC).
type PageData = perry_abi::PerryProtoWordPageV1;
const _: () = assert!(PAGE_LEN == perry_abi::PROTO_WORD_PAGE_LEN);

/// A page of the directory: a heap page this agent allocated (freed with its
/// [`ProtoWords`]), or one of the program's static pages the primary agent
/// adopted (R-PROTO-STATIC: never freed). One word, so a directory entry
/// (`Option<Page>`) stays one word.
struct Page(std::ptr::NonNull<PageData>);

impl Page {
    fn heap() -> Page {
        Page(std::ptr::NonNull::from(Box::leak(Box::new(PageData {
            words: [0; PAGE_LEN],
            emitted: [0; PAGE_LEN],
        }))))
    }
}

impl std::ops::Deref for Page {
    type Target = PageData;
    fn deref(&self) -> &PageData {
        // SAFETY: a live page (heap or static) for the directory's life.
        unsafe { self.0.as_ref() }
    }
}

impl std::ops::DerefMut for Page {
    fn deref_mut(&mut self) -> &mut PageData {
        // SAFETY: as in `deref`; the owning `ProtoWords` is borrowed mutably.
        unsafe { self.0.as_mut() }
    }
}

/// Does identity `proto_id` name its prototype through a word? False for an
/// identity that answers by itself: the realm's default, a per-object one,
/// and null.
#[inline]
pub(crate) fn proto_id_carries_word(proto_id: u64) -> bool {
    proto_id != PROTO_ID_DEFAULT
        && proto_id != PROTO_ID_NULL
        && proto_id != PROTO_ID_PER_OBJECT
        && proto_id != super::PROTO_ID_RECORD_HELD
}

/// The (band, index) of identity `proto_id`'s word: band 0 is indexed by
/// prototype serial (a plain serial identity and a `MIXED` one share it — one
/// object), band 1 by `UNIQUE` number, and bands 2–5 by the existing class-id
/// bands (dense compiled, runtime builtin, synthetic and native ids).
#[inline]
fn word_key(proto_id: u64) -> Option<(usize, usize)> {
    if !proto_id_carries_word(proto_id) {
        return None;
    }
    Some(match proto_id & PROTO_ID_TAG_MASK {
        0 => (0, proto_id as usize),
        PROTO_ID_MIXED => (0, (proto_id & MIXED_SERIAL_MASK) as usize),
        PROTO_ID_CLASS => {
            let (band, offset) = crate::object::class_value::class_value_band(proto_id as u32)?;
            (2 + band, offset as usize)
        }
        _ => (1, (proto_id & !PROTO_ID_TAG_MASK) as usize),
    })
}

/// The agent's published page directory, one per band: read with no
/// `state()` fetch, as `shapes_store::AGENT_SHAPE_DIR_TLS` is.
struct WordDir {
    pages: Cell<*mut Option<Page>>,
    len: Cell<usize>,
}

impl WordDir {
    const fn empty() -> Self {
        WordDir {
            pages: Cell::new(std::ptr::null_mut()),
            len: Cell::new(0),
        }
    }
}

///
/// Named only by [`agent_word_dir`] and [`agent_word_dir_hot_addr`].
#[thread_local]
static AGENT_WORD_DIR_TLS: [WordDir; 6] = [const { WordDir::empty() }; 6];

/// THIS thread's identity-word directory ([`AGENT_WORD_DIR_TLS`]), without a
/// TLV call on Darwin ([`crate::native_tls_addr`]).
#[inline(always)]
fn agent_word_dir() -> &'static [WordDir; 6] {
    let addr = crate::native_tls_addr!(AGENT_WORD_DIR_TLS, [WordDir; 6], |hot| hot.agent_word_dir);
    // SAFETY: this thread's const-initialised, non-dropping static (or the
    // cache's copy of its address), valid for the thread's life.
    unsafe { &*addr }
}

/// [`AGENT_WORD_DIR_TLS`]'s address on this thread, for `HotTls::fill`.
pub(crate) fn agent_word_dir_hot_addr() -> *mut u8 {
    std::ptr::addr_of!(AGENT_WORD_DIR_TLS) as *mut u8
}

/// The current full trace, counted from 1 (`note_full_trace_begin`). A word
/// whose edge was emitted in this trace is not emitted again: the first
/// carrier marked the prototype, and every later visit would only re-test it.
#[thread_local]
static FULL_TRACE_EPOCH: Cell<u32> = Cell::new(0);

/// A full trace begins (`gc::full_trace::begin_full_trace`).
pub(crate) fn note_full_trace_begin() {
    FULL_TRACE_EPOCH.set(FULL_TRACE_EPOCH.get().wrapping_add(1).max(1));
}

/// Identity -> [[Prototype]] words, per agent (owned by the agent's shape
/// slab). Pages are allocated on first use and never move or shrink.
/// R-PROTO-STATIC: the primary agent's pages of compiled class ids are the
/// program's static pages (`adopt_static_pages`), which it never frees.
#[derive(Default)]
pub(crate) struct ProtoWords {
    bands: [Vec<Option<Page>>; 6],
    /// Word addresses that named a nursery object when written or last
    /// visited: the minor's complete candidate set.
    young: Vec<*mut u64>,
    agent: bool,
    /// The adopted static pages' address range (empty: none).
    static_pages: std::ops::Range<usize>,
}

impl Drop for ProtoWords {
    fn drop(&mut self) {
        let statics = self.static_pages.clone();
        for pages in &mut self.bands {
            for page in pages.drain(..).flatten() {
                let addr = page.0.as_ptr() as usize;
                if !statics.contains(&addr) {
                    // SAFETY: a heap page `Page::heap` leaked, dropped once here.
                    drop(unsafe { Box::from_raw(page.0.as_ptr()) });
                }
            }
        }
    }
}

#[inline]
fn bits_minor_collectible(bits: u64) -> bool {
    let value = crate::value::JSValue::from_bits(bits);
    value.is_pointer()
        && crate::gc::young_log::addr_is_minor_collectible(value.as_pointer::<u8>() as usize)
}

impl ProtoWords {
    /// This is the agent slab's: publish its directory.
    pub(super) fn make_agent(&mut self) {
        self.agent = true;
        self.publish();
    }

    fn publish(&mut self) {
        if !self.agent {
            return;
        }
        for (band, dir) in agent_word_dir().iter().enumerate() {
            dir.pages.set(self.bands[band].as_mut_ptr());
            dir.len.set(self.bands[band].len());
        }
    }

    pub(super) fn unpublish(&self) {
        if !self.agent {
            return;
        }
        for dir in agent_word_dir() {
            dir.pages.set(std::ptr::null_mut());
            dir.len.set(0);
        }
    }

    /// Drop every word (a test resetting the shape table).
    #[cfg(test)]
    pub(super) fn reset(&mut self) {
        let agent = self.agent;
        *self = ProtoWords::default();
        self.agent = agent;
        self.publish();
    }

    /// R-PROTO-STATIC: keep the identity words of compiled class ids
    /// `0 .. count * PAGE_LEN` in the `count` zero-filled static pages at
    /// `pages` (the program's, laid out by the driver): a band descriptor
    /// row's prototype cell is then a link-time address and
    /// [`Self::identity_slot_ensure`] allocates nothing for those ids. False,
    /// with nothing changed, when any of those pages is already allocated
    /// (its words would be lost) or the pages were adopted before.
    ///
    /// # Safety
    /// `pages` is `count` writable, zero-filled pages that live for the
    /// process and that no other agent adopts.
    pub(crate) unsafe fn adopt_static_pages(&mut self, pages: *mut PageData, count: usize) -> bool {
        let Some((band, 1)) = word_key(PROTO_ID_CLASS | 1) else {
            return false;
        };
        if count == 0 || pages.is_null() || !self.static_pages.is_empty() {
            return false;
        }
        let dir = &mut self.bands[band];
        if dir.iter().take(count).any(Option::is_some) {
            return false;
        }
        if dir.len() < count {
            dir.resize_with(count, || None);
        }
        for (i, entry) in dir.iter_mut().take(count).enumerate() {
            *entry = Some(Page(std::ptr::NonNull::new_unchecked(pages.add(i))));
        }
        let start = pages as usize;
        self.static_pages = start..start + count * std::mem::size_of::<PageData>();
        self.publish();
        true
    }

    pub(super) fn identity_slot_ensure(&mut self, proto_id: u64) -> Option<*mut u64> {
        let (band, index) = word_key(proto_id)?;
        Some(self.slot_ensure(band, index))
    }

    fn slot_ensure(&mut self, band: usize, index: usize) -> *mut u64 {
        let page = index >> PAGE_SHIFT;
        let pages = &mut self.bands[band];
        if page >= pages.len() {
            pages.resize_with(page + 1, || None);
            self.publish();
        }
        let page = self.bands[band][page].get_or_insert_with(Page::heap);
        &mut page.words[index & PAGE_MASK]
    }

    /// Visit every word that holds a heap reference.
    /// [`Self::for_each_word`] with each word's (band, index): band 2..6
    /// index the class-id bands ([`word_key`]).
    fn for_each_word_keyed(&mut self, mut f: impl FnMut(usize, usize, *mut u64)) {
        for (band, pages) in self.bands.iter_mut().enumerate() {
            for (p, page) in pages.iter_mut().enumerate() {
                let Some(page) = page else { continue };
                for (i, word) in page.words.iter_mut().enumerate() {
                    if crate::value::JSValue::from_bits(*word).is_pointer() {
                        f(band, (p << PAGE_SHIFT) | i, word);
                    }
                }
            }
        }
    }

    fn for_each_word(&mut self, mut f: impl FnMut(*mut u64)) {
        for pages in &mut self.bands {
            for page in pages.iter_mut().flatten() {
                for word in page.words.iter_mut() {
                    if crate::value::JSValue::from_bits(*word).is_pointer() {
                        f(word);
                    }
                }
            }
        }
    }
}

/// R-PROTO-STATIC: this agent keeps its compiled class identity words in the
/// program's static proto pages (`ProtoWords::adopt_static_pages`). True when
/// adopted.
///
/// # Safety
/// Called once, by the primary agent that claimed the program's band, before
/// any class identity word of those pages is written.
pub(crate) unsafe fn adopt_program_proto_pages(pages: &perry_abi::PerryProtoPagesV1) -> bool {
    let table = &crate::state::state().shapes;
    let words = &mut table.slab_mut().protos;
    words.adopt_static_pages(pages.pages, pages.page_count as usize)
}

#[cfg(test)]
pub(crate) fn clear_class_identity_words() {
    let table = &crate::state::state().shapes;
    let words = unsafe { &mut table.slab_mut().protos };
    for pages in &mut words.bands[2..] {
        for page in pages.iter_mut().flatten() {
            page.words.fill(0);
        }
    }
}

/// This thread's identity-word directory, as an opaque address for
/// [`identity_word_slot_in`] (the unknown-receiver probe reads it through
/// the agent's shape directory instead of a thread-local access).
pub(crate) fn agent_word_dir_addr() -> *const u8 {
    agent_word_dir().as_ptr() as *const u8
}

/// [`identity_word_slot`] through the directory at `word_dir`
/// ([`agent_word_dir_addr`] of this thread).
///
/// # Safety
/// `word_dir` is this thread's [`agent_word_dir_addr`].
#[inline]
pub(crate) unsafe fn identity_word_slot_in(word_dir: *const u8, proto_id: u64) -> Option<*mut u64> {
    let (band, index) = word_key(proto_id)?;
    let dir = &*(word_dir as *const WordDir).add(band);
    let page = index >> PAGE_SHIFT;
    if page >= dir.len.get() {
        return None;
    }
    (*dir.pages.get().add(page))
        .as_ref()
        .map(|page| &page.words[index & PAGE_MASK] as *const u64 as *mut u64)
}

/// The address of identity `proto_id`'s word in this agent, if it was ever
/// written. Two loads; no `state()` fetch.
#[inline]
pub(crate) fn identity_word_slot(proto_id: u64) -> Option<*mut u64> {
    let (band, index) = word_key(proto_id)?;
    let dir = &agent_word_dir()[band];
    let page = index >> PAGE_SHIFT;
    if page >= dir.len.get() {
        return None;
    }
    // SAFETY: the published directory is the agent's own page vector, current
    // as of its last growth; a present page is a stable boxed array.
    unsafe {
        (*dir.pages.get().add(page))
            .as_ref()
            .map(|page| &page.words[index & PAGE_MASK] as *const u64 as *mut u64)
    }
}

/// The GC edge of identity `proto_id`'s word for a carrier being traced: the
/// word's address when it holds a heap reference. In a FULL trace (`dedupe`)
/// only the first carrier emits it — that visit marks the prototype, and the
/// trace's rewrite needs no carrier at all (`scan_shape_prototype_words_mut`
/// repairs every word) — so the thousands of instances of one constructor
/// do not each re-test one marked object. A minor emits it for every carrier.
#[inline]
pub(crate) fn identity_edge_slot(proto_id: u64, dedupe: bool) -> Option<*mut u64> {
    let (band, index) = word_key(proto_id)?;
    let dir = &agent_word_dir()[band];
    let page = index >> PAGE_SHIFT;
    if page >= dir.len.get() {
        return None;
    }
    // SAFETY: the published directory is the agent's own page vector; a
    // present page is a stable boxed page, and the collector owns the agent.
    unsafe {
        let page: *mut PageData = &mut **(*dir.pages.get().add(page)).as_mut()?;
        let index = index & PAGE_MASK;
        let word = &mut (*page).words[index];
        if !crate::value::JSValue::from_bits(*word).is_pointer() {
            return None;
        }
        if dedupe {
            let epoch = FULL_TRACE_EPOCH.get();
            if (*page).emitted[index] == epoch {
                return None;
            }
            (*page).emitted[index] = epoch;
        }
        Some(word)
    }
}

/// The [[Prototype]] bits identity `proto_id` names, or 0.
#[inline]
pub(crate) fn identity_prototype_word(proto_id: u64) -> u64 {
    // SAFETY: a published word slot of this agent.
    identity_word_slot(proto_id).map_or(0, |slot| unsafe { *slot })
}

/// The prototype word of shape `id`: the receiver's [[Prototype]] bits when
/// the shape's identity names an object, else 0.
#[inline]
pub(crate) fn shape_prototype_word(id: LayoutWord) -> u64 {
    // SAFETY: `agent_record` never returns null; an absent id reads the
    // shared empty record, whose identity is the default.
    unsafe { (*super::shapes_store::ShapeSlab::agent_record_for_word(id)).prototype_word() }
}

impl super::shapes_store::ShapeRecord {
    /// This record borrows the stable identity word owned by its agent slab.
    #[inline(always)]
    pub(crate) fn prototype_word(&self) -> u64 {
        if self.proto_cell == 0 {
            0
        } else {
            // SAFETY: insertion resolves the cell in this record's own slab;
            // its boxed page outlives every live record in that slab.
            unsafe { *(self.proto_cell as usize as *const u64) }
        }
    }
}

/// Make identity `proto_id` name `bits`, before any shape names it (the
/// prototype funnel). Serial identities name one object for their lifetime.
/// CLASS identities also publish an unbuilt holder or replace a constructor's
/// holder, while prune clears words whose objects died;
/// sites compare their live identity word before trusting a recorded chain.
pub(crate) fn write_identity_word(proto_id: u64, bits: u64) {
    let Some((band, index)) = word_key(proto_id) else {
        return;
    };
    let table = &crate::state::state().shapes;
    // SAFETY: one agent, one thread; no slab reference is held across this.
    let words = unsafe { &mut table.slab_mut().protos };
    let slot = words.slot_ensure(band, index);
    // SAFETY: a stable word of this agent's pages.
    unsafe {
        // A full mark reaches the old holder through this word only when it
        // traces a carrier (`gc_shape_prototype_edge_slot`): a replacement
        // while the mark is open logs the word it drops (SATB).
        crate::gc::satb_pre_store(slot as *const u64);
        // GC_STORE_AUDIT(ROOT): identity word, scanned by
        // scan_shape_prototype_words_mut and traced through its carriers.
        *slot = bits;
    }
    if bits_minor_collectible(bits) {
        words.young.push(slot);
    }
}

/// The identity words outside the per-carrier edge.
///
/// Marking: a receiver the collector traces emits its identity's word itself
/// (`gc_shape_prototype_edge_slot`), so a full mark roots nothing here and a
/// prototype whose last carrier died is collectable. A minor never traces an
/// OLD carrier, so it roots every word naming a young object — the young log
/// is the complete set.
///
/// Rewriting: every word is repaired through forwarding.
pub(crate) fn scan_shape_prototype_words_mut(visitor: &mut crate::gc::RuntimeRootVisitor<'_>) {
    let table = &crate::state::state().shapes;
    // SAFETY: the collector runs on the owning agent with the mutator
    // stopped; no other slab reference is live.
    let words = unsafe { &mut table.slab_mut().protos };
    if visitor.young_scope() {
        let mut log = std::mem::take(&mut words.young);
        log.sort_unstable();
        log.dedup();
        let mut young = Vec::with_capacity(log.len());
        for slot in log {
            // SAFETY: a stable word of this agent's pages.
            unsafe {
                if !bits_minor_collectible(*slot) {
                    continue;
                }
                visitor.visit_nanbox_u64_slot(&mut *slot);
                if bits_minor_collectible(*slot) {
                    young.push(slot);
                }
            }
        }
        words.young = young;
        unsafe {
            // A node word is its prototype or a desc key: a string atom or a symbol.
            crate::object::layout_probe::chain_glue::for_each_node_word(|slot| {
                if crate::gc::young_log::bits_are_minor_collectible(*slot) {
                    visitor.visit_nanbox_u64_slot(&mut *slot);
                }
            });
        }
    } else if visitor.is_metadata_rewrite_phase() {
        unsafe {
            crate::object::layout_probe::chain_glue::for_each_node_word(|slot| {
                visitor.visit_nanbox_u64_slot(&mut *slot);
            });
        }
        let mut young = Vec::new();
        words.for_each_word(|slot| {
            // SAFETY: a stable word of this agent's pages.
            unsafe {
                visitor.visit_nanbox_u64_slot(&mut *slot);
                if bits_minor_collectible(*slot) {
                    young.push(slot);
                }
            }
        });
        words.young = young;
    }
}

/// Does a minor root the identity word at `slot`? True when the word does not
/// name a minor-collectible object (nothing for a minor to do), or when it is in
/// the young log `scan_shape_prototype_words_mut` roots from. The static scan
/// plan relies on it to skip the per-carrier prototype visit in a minor
/// (`gc::static_scan`), and its debug cross-check asserts it per object.
#[cfg(any(test, debug_assertions))]
pub(crate) fn prototype_word_rooted_by_minor(slot: *mut u64) -> bool {
    let table = &crate::state::state().shapes;
    // SAFETY: one agent, one thread; no slab reference is held across this.
    let words = &table.slab().protos;
    !bits_minor_collectible(unsafe { *slot }) || words.young.contains(&slot)
}

/// Post-trace prune: clear a word whose prototype died. No live receiver can
/// carry its identity (a carrier traces the word), so nothing reads it again,
/// and every shape record of that identity retires with it
/// ([`super::retire_shapes_of_dead_prototypes`]).
pub(crate) fn prune_dead_shape_prototypes(is_dead_owner: &dyn Fn(usize) -> bool) {
    // The birth word below reads CLASS_DECLARATIONS (gc review of P3).
    #[cfg(debug_assertions)]
    crate::object::class_registry::declarations::debug_assert_declarations_readable();
    let table = &crate::state::state().shapes;
    // The cells this prune clears: a record names its identity's cell by
    // address (`ShapeRecord::proto_cell`).
    let mut dead_cells: Vec<u64> = Vec::new();
    {
        // SAFETY: one agent, one thread; no slab reference is held across this.
        let words = unsafe { &mut table.slab_mut().protos };
        words.for_each_word_keyed(|band, index, slot| {
            // SAFETY: a stable word of this agent's pages.
            unsafe {
                let value = crate::value::JSValue::from_bits(*slot);
                if is_dead_owner(value.as_pointer::<u8>() as usize) {
                    // R-CLASS-DECL-IMAGE: a class word goes back to its birth
                    // word (an unbuilt holder for a surfaced declaration);
                    // every other identity's to the empty word.
                    *slot = if band >= 2 {
                        crate::object::class_registry::declarations::class_identity_birth_word(
                            crate::object::class_value::class_id_in_band(band - 2, index as u32),
                        )
                    } else {
                        0
                    };
                    dead_cells.push(slot as usize as u64);
                }
            }
        });
        // A cleared word holds no pointer (0 or the unbuilt holder).
        words
            .young
            .retain(|&slot| crate::value::JSValue::from_bits(unsafe { *slot }).is_pointer());
    }
    unsafe { crate::object::layout_probe::chain_glue::prune(is_dead_owner) };
    super::retire_shapes_of_dead_prototypes(dead_cells);
}

#[cfg(test)]
#[path = "shapes_prototype_tests.rs"]
mod tests;

#[cfg(test)]
mod static_page_tests {
    use super::*;

    fn leaked_pages(count: usize) -> *mut PageData {
        let pages: Vec<PageData> = (0..count)
            .map(|_| PageData {
                words: [0; PAGE_LEN],
                emitted: [0; PAGE_LEN],
            })
            .collect();
        Box::leak(pages.into_boxed_slice()).as_mut_ptr()
    }

    /// R-PROTO-STATIC: adopted static pages hold the compiled class identity
    /// words: `identity_slot_ensure` answers the static address (the one a
    /// band row names) and allocates no page; dropping the words frees no
    /// static page.
    #[test]
    fn adopted_static_pages_hold_compiled_class_words() {
        let pages = leaked_pages(2);
        let mut words = ProtoWords::default();
        assert!(unsafe { words.adopt_static_pages(pages, 2) });
        let id = PROTO_ID_CLASS | (PAGE_LEN as u64 + 5);
        let slot = words
            .identity_slot_ensure(id)
            .expect("a class identity has a word");
        assert_eq!(slot, unsafe { &raw mut (*pages.add(1)).words[5] });
        let (band, _) = word_key(id).unwrap();
        assert_eq!(words.bands[band].len(), 2, "no page past the static ones");
        // A class id past the static pages gets a heap page.
        let far = PROTO_ID_CLASS | (2 * PAGE_LEN as u64 + 1);
        let heap = words.identity_slot_ensure(far).unwrap() as usize;
        assert!(!words.static_pages.contains(&heap));
        assert!(
            !unsafe { words.adopt_static_pages(pages, 2) },
            "adopted once"
        );
        drop(words);
        // The static page is still the process's.
        unsafe { (*pages.add(1)).words[5] = 1 };
    }

    /// Twin: a page already allocated is never replaced by a static page
    /// (its words would be lost).
    #[test]
    fn an_allocated_page_refuses_the_static_pages() {
        let pages = leaked_pages(1);
        let mut words = ProtoWords::default();
        let slot = words.identity_slot_ensure(PROTO_ID_CLASS | 3).unwrap();
        unsafe { *slot = 0x77 };
        assert!(!unsafe { words.adopt_static_pages(pages, 1) });
        assert_eq!(words.identity_slot_ensure(PROTO_ID_CLASS | 3), Some(slot));
        assert_eq!(unsafe { *slot }, 0x77);
    }
}
