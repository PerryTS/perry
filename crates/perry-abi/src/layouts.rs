//! Dense per-agent layout ABI v1. Identities and receiver words are distinct.
//!
//! A layout word is `TAG | shadow | band | kind | row field`. The 26-bit row
//! field is the record's physical row minus [`LAYOUT_ROW_BIAS`], and splits
//! into `GEN_BITS` generation bits above `26 - GEN_BITS` row bits
//! ([`WordSplit`]). The generation names which occupant of a recycled row a
//! word was minted for, so a word held across the row's retirement reads
//! absent instead of naming its successor. On a 32-bit target (wasm32: one
//! agent, a Region of `1 << 16` rows) the split is 10 generation + 16 row
//! bits; elsewhere it is 0 + 26 and nothing is ever recycled. Static rows
//! (images, intrinsics) and the function family words are never recycled;
//! compiled code names only those.
pub const LAYOUT_TAG: u32 = 0x8000_0000;
pub const LAYOUT_SHADOW_BIT: u32 = 0x4000_0000;
pub const LAYOUT_BAND_SHIFT: u32 = 28;
pub const LAYOUT_BAND_MASK: u32 = 0x3000_0000;
pub const LAYOUT_KIND_SHIFT: u32 = 26;
pub const LAYOUT_KIND_MASK: u32 = 0x0c00_0000;
/// The whole row field: generation bits above row bits.
pub const LAYOUT_ROW_MASK: u32 = 0x03ff_ffff;
pub const LAYOUT_ROW_LIMIT: u32 = 1 << 26;
/// The most static rows one layout image may have, reservation included, on a
/// target with 32-bit (`ilp32`) or 64-bit pointers. It is also the first
/// dynamic row of the process there: static rows lie below it whatever image
/// an agent runs. A 32-bit Region holds only `1 << 16` rows, static and
/// dynamic together: `1 << 15` static rows leave the other half to run time
/// (the Region floor, `2 *` this, is then the whole Region). The compiler
/// refuses a larger image for its target; the runtime asserts the same bound
/// when an agent starts.
pub const fn static_layout_rows_limit(ilp32: bool) -> u32 {
    if ilp32 { 1 << 15 } else { 1 << 20 }
}
/// A word's row bits are its physical row minus this, modulo the row limit
/// (see [`FUNCTION_LAYOUT_WORD`]).
pub const LAYOUT_ROW_BIAS: u32 = 10;
/// Generation bits of the row field on this target.
pub const LAYOUT_GEN_BITS: u32 = if cfg!(target_pointer_width = "32") {
    10
} else {
    0
};
/// Row bits of the row field on this target: the flat directory index of a
/// word, and the row space a Region can hold.
pub const LAYOUT_ROW_BITS: u32 = 26 - LAYOUT_GEN_BITS;
pub const LAYOUT_ROW_BITS_MASK: u32 = (1 << LAYOUT_ROW_BITS) - 1;
/// The generation bits of a word.
pub const LAYOUT_GEN_MASK: u32 = LAYOUT_ROW_MASK & !LAYOUT_ROW_BITS_MASK;
pub const LAYOUT_ORDINARY_END: u32 = 0x9000_0000;
pub const LAYOUT_SHADOWED_BASE: u32 = 0xc000_0000;
pub const LAYOUT_SHADOWED_END: u32 = 0xd000_0000;
/// The value of a word field in program data that `main` has not filled from
/// its word cell yet (debug builds only). It carries no [`LAYOUT_TAG`], so it
/// is no layout word.
pub const LAYOUT_WORD_UNFIXED: u32 = 0x7fff_dead;
const _: () = assert!(LAYOUT_WORD_UNFIXED & LAYOUT_TAG == 0);
/// Tag, band and row bits: a word masked with this and minus [`LAYOUT_TAG`]
/// is its flat directory index for an ordinary word, and past every bound
/// otherwise. It drops the shadow, kind and generation bits.
pub const LAYOUT_PROBE_INDEX_MASK: u32 = LAYOUT_TAG | LAYOUT_BAND_MASK | LAYOUT_ROW_BITS_MASK;
/// The compiled-visible word layout is unchanged by the generation split:
/// compiled code names only static words (generation 0), and reads a dynamic
/// word's row only on 64-bit targets, where the generation is empty and
/// [`LAYOUT_PROBE_INDEX_MASK`] is `0xb3ff_ffff`.
/// 7: an arrow that reads `this` is born without `CLOSURE_CAPTURES_THIS_FLAG`
/// and the runtime no longer exempts arrows from the rebind. Objects of an
/// older compiler still set the flag, so they must not bind to this runtime.
pub const LAYOUT_WORD_ABI_VERSION: u32 = 7;
const _: () = assert!(LAYOUT_PROBE_INDEX_MASK == 0xb3ff_ffff || LAYOUT_GEN_BITS != 0);
pub const LAYOUT_KIND_PLAIN: u32 = 0;
pub const LAYOUT_KIND_WORD: u32 = 1;
pub const LAYOUT_KIND_NULL: u32 = 2;
pub const LAYOUT_KIND_MIXED: u32 = 3;
pub const LAYOUT_BAND_ORDINARY: u32 = 0;
pub const LAYOUT_BAND_DICTIONARY: u32 = 1;
pub const LAYOUT_BAND_EXOTIC: u32 = 2;

#[repr(transparent)]
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub struct ShapeId(pub u32);
#[repr(transparent)]
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub struct LayoutWord(pub u32);
#[repr(transparent)]
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub struct LayoutRow(pub u32);
impl core::fmt::LowerHex for ShapeId {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        core::fmt::LowerHex::fmt(&self.0, f)
    }
}
impl core::fmt::LowerHex for LayoutWord {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        core::fmt::LowerHex::fmt(&self.0, f)
    }
}
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PublishedShape {
    pub identity: ShapeId,
    pub word: LayoutWord,
}
/// The generation/row split of the row field, for a generation of `GEN_BITS`
/// bits. [`TargetSplit`] is the target's own; tests name others.
pub struct WordSplit<const GEN_BITS: u32>;
impl<const GEN_BITS: u32> WordSplit<GEN_BITS> {
    pub const ROW_BITS: u32 = {
        assert!(GEN_BITS <= 12);
        26 - GEN_BITS
    };
    pub const ROW_BITS_MASK: u32 = (1 << Self::ROW_BITS) - 1;
    pub const GEN_MASK: u32 = LAYOUT_ROW_MASK & !Self::ROW_BITS_MASK;
    /// The newest generation a row can carry.
    pub const GEN_MAX: u32 = (1 << GEN_BITS) - 1;
    /// Rows a word of this split can name: a row is an index in the row bits.
    pub const ROW_CAPACITY: u32 = 1 << Self::ROW_BITS;
    pub const INDEX_MASK: u32 = LAYOUT_TAG | LAYOUT_BAND_MASK | Self::ROW_BITS_MASK;

    /// The word of `row` at `generation`. Capacity is checked: masking an
    /// overflowing row, or a generation past [`Self::GEN_MAX`], is forbidden.
    /// The function family rows (below [`LAYOUT_ROW_BIAS`]) wrap to the top
    /// row field values, which read as the newest generation of the highest
    /// row bits no minted row reaches, and take no other generation.
    pub const fn encode(
        row: LayoutRow,
        generation: u32,
        band: u32,
        kind: u32,
    ) -> Option<LayoutWord> {
        if row.0 >= Self::ROW_CAPACITY || band >= 3 || kind >= 4 || generation > Self::GEN_MAX {
            return None;
        }
        let field = if row.0 < LAYOUT_ROW_BIAS {
            if generation != 0 {
                return None;
            }
            row.0.wrapping_sub(LAYOUT_ROW_BIAS) & LAYOUT_ROW_MASK
        } else {
            generation << Self::ROW_BITS | (row.0 - LAYOUT_ROW_BIAS)
        };
        Some(LayoutWord(
            LAYOUT_TAG | band << LAYOUT_BAND_SHIFT | kind << LAYOUT_KIND_SHIFT | field,
        ))
    }
    /// The physical row, generation dropped.
    #[inline(always)]
    pub const fn row(word: LayoutWord) -> LayoutRow {
        LayoutRow(word.0.wrapping_add(LAYOUT_ROW_BIAS) & Self::ROW_BITS_MASK)
    }
    /// The row bits alone (generation dropped): the flat directory index of
    /// every word but the function family words, whose row bits are the top
    /// ten values.
    #[inline(always)]
    pub const fn row_bits(word: LayoutWord) -> u32 {
        word.0 & Self::ROW_BITS_MASK
    }
    #[inline(always)]
    pub const fn generation(word: LayoutWord) -> u32 {
        (word.0 & Self::GEN_MASK) >> Self::ROW_BITS
    }
    /// Do two words carry the same generation? With the row they name, the
    /// generation is the identity of a row's occupant; band, kind and shadow
    /// bits are facts of the occupant and are not compared.
    #[inline(always)]
    pub const fn same_generation(a: LayoutWord, b: LayoutWord) -> bool {
        (a.0 ^ b.0) & Self::GEN_MASK == 0
    }
    /// The generation a row occupied by `word` takes at its next occupant, or
    /// `None` when the row has no generation left (always, with no
    /// generation bits) and must never be handed out again.
    #[inline(always)]
    pub const fn next_generation(word: LayoutWord) -> Option<u32> {
        let generation = Self::generation(word);
        if generation < Self::GEN_MAX {
            Some(generation + 1)
        } else {
            None
        }
    }
}
/// The split of this target's words.
pub type TargetSplit = WordSplit<LAYOUT_GEN_BITS>;

impl LayoutWord {
    /// Encoding checks capacity; masking an overflowing row is forbidden.
    /// The word of a row's first occupant (generation 0).
    pub const fn new(row: LayoutRow, band: u32, kind: u32) -> Option<Self> {
        TargetSplit::encode(row, 0, band, kind)
    }
    /// The word of `row`'s occupant of `generation`.
    pub const fn with_generation(
        row: LayoutRow,
        generation: u32,
        band: u32,
        kind: u32,
    ) -> Option<Self> {
        TargetSplit::encode(row, generation, band, kind)
    }
    /// The physical row. The generation is not part of it.
    #[inline(always)]
    pub const fn row(self) -> LayoutRow {
        TargetSplit::row(self)
    }
    /// The row bits: the flat directory index (physical row minus
    /// [`LAYOUT_ROW_BIAS`]) of every word but the function family words,
    /// whose row bits are the top ten values. The generation is not part of
    /// them.
    #[inline(always)]
    pub const fn row_bits(self) -> u32 {
        TargetSplit::row_bits(self)
    }
    /// Which occupant of its row this word names (see [`WordSplit`]).
    #[inline(always)]
    pub const fn generation(self) -> u32 {
        TargetSplit::generation(self)
    }
    /// This word with the shadow bit set.
    #[inline(always)]
    pub const fn shadowed(self) -> Self {
        LayoutWord(self.0 | LAYOUT_SHADOW_BIT)
    }
    pub const fn unshadowed(self) -> Self {
        Self(self.0 & !LAYOUT_SHADOW_BIT)
    }
    pub const fn band(self) -> u32 {
        (self.0 & LAYOUT_BAND_MASK) >> LAYOUT_BAND_SHIFT
    }
    pub const fn kind(self) -> u32 {
        (self.0 & LAYOUT_KIND_MASK) >> LAYOUT_KIND_SHIFT
    }
    /// The index of this word's record in the flat directory (published from
    /// physical row [`LAYOUT_ROW_BIAS`], so the index is the row bits): `None`
    /// for other bands (the family words) and rows at or above the bound.
    /// Numerical admission only.
    #[inline(always)]
    pub const fn flat_index(self, flat_ids: usize) -> Option<usize> {
        let rel = (self.0 & LAYOUT_PROBE_INDEX_MASK).wrapping_sub(LAYOUT_TAG);
        if (rel as u64) < flat_ids as u64 {
            Some(rel as usize)
        } else {
            None
        }
    }
    /// Numerical admission only. A live carrier is still required before reading.
    pub const fn ordinary_row(self, published_rows: usize) -> Option<LayoutRow> {
        let rel = (self.0 & LAYOUT_PROBE_INDEX_MASK).wrapping_sub(LAYOUT_TAG);
        if (rel as u64) < published_rows as u64 {
            Some(LayoutRow(rel))
        } else {
            None
        }
    }
}
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PerryStaticLayoutRequestV1 {
    /// Process-wide identity reservation cell; runtime accesses atomically.
    pub shape_id: u32,
    /// Immutable compiler-authored static word. Never a presence test.
    pub layout_word: u32,
}
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PerryLayoutImageV1 {
    pub abi_version: u32,
    pub static_rows: u32,
    pub family_first: u32,
    pub family_count: u32,
    /// The program's table (WRT step 2, [`PerryProgramTableV1`]): its static
    /// literal seeds and its lazy descriptor span. Never null; the runtime's own
    /// image names an empty table.
    pub program: *const PerryProgramTableV1,
}
// The program table is immutable program data every agent reads.
unsafe impl Send for PerryLayoutImageV1 {}
unsafe impl Sync for PerryLayoutImageV1 {}
/// The runtime's exported [`PerryProgramTableV1::EMPTY`]: the program table an
/// image without static identities names (an image compiled with dynamic
/// layouts emits no seed unit, so several of them link into one executable
/// next to the image that owns the program rows).
pub const EMPTY_PROGRAM_TABLE_SYMBOL: &str = "perry_empty_program_table";

/// The one address of [`PerryProgramTableV1::EMPTY`] that
/// [`PerryLayoutImageV1::RUNTIME`] names. A repeated bind compares images
/// with `==`, program address included, and a `&CONST` promoted at two use
/// sites may get two addresses (Mach-O keeps them apart).
pub static EMPTY_PROGRAM_TABLE: PerryProgramTableV1 = PerryProgramTableV1::EMPTY;

impl PerryLayoutImageV1 {
    pub const RUNTIME: Self = Self {
        abi_version: LAYOUT_WORD_ABI_VERSION,
        static_rows: NATIVE_LAYOUT_ROWS,
        family_first: NATIVE_LAYOUT_ROWS,
        family_count: 0,
        program: &EMPTY_PROGRAM_TABLE,
    };
    /// The header's facts with its program table's span. Without a span the
    /// class families follow the native rows; a span lies in the static rows,
    /// apart from the families ([`PerryProgramTableV1::valid_span`]).
    ///
    /// # Safety
    /// `program` is null or names a program table.
    pub const unsafe fn valid(self) -> bool {
        unsafe {
            if self.abi_version != LAYOUT_WORD_ABI_VERSION || self.program.is_null() {
                return false;
            }
            let table = &*self.program;
            self.static_rows >= NATIVE_LAYOUT_ROWS
                && self.static_rows <= LAYOUT_ROW_LIMIT
                && if table.lazy_count == 0 {
                    self.family_first == NATIVE_LAYOUT_ROWS
                        && self.family_count <= self.static_rows - self.family_first
                } else {
                    table.valid_span(self)
                }
        }
    }
}

/// One static literal seed of the program (WRT step 2): the seed's facts plus
/// its canonical key list as image data. When every key is an image atom, `keys` names the atoms
/// (`PerryLayoutKey` records of the runtime, `key_count` of them) and `list`
/// is the user address of a canonical key list cell in `perry_realm` holding
/// their strings; the runtime links that cell into the agent's key-list trie
/// and publishes the record without allocating. Otherwise both are null and
/// the runtime mints the seed from its packed names.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct PerryStaticSeedV1 {
    pub rep: u64,
    pub request: *mut PerryStaticLayoutRequestV1,
    /// NUL-terminated key names, `packed_len` bytes.
    pub packed: *const u8,
    pub keys: *const u8,
    pub list: *const u8,
    pub constfn: *const ConstFnStaticEntry,
    pub packed_len: u32,
    pub key_count: u32,
    pub live: u32,
    pub constfn_count: u32,
    /// R-CLASS-ROW: 0 for a literal seed (the default prototype); else the
    /// class whose instances are born on this content: the record names
    /// `PROTO_ID_CLASS | class_id`. Only a class content may have no key
    /// (`key_count` 0: the birth before a constructor adds the fields) or no
    /// request (its key list is linked and its class's own mint publishes).
    pub class_id: u32,
    pub reserved: u32,
}
#[cfg(target_pointer_width = "64")]
const _: () = assert!(core::mem::size_of::<PerryStaticSeedV1>() == 72);
#[cfg(target_pointer_width = "32")]
const _: () = assert!(core::mem::size_of::<PerryStaticSeedV1>() == 56);

/// The exported name of the program's [`PerryAtomImageV5`]: the runtime
/// defines an empty one weakly, the driver's seed unit the program's.
pub const PROGRAM_ATOM_IMAGE_SYMBOL: &str = "perry_program_atom_image";

/// R-SEED-IMAGE P2: the program's key atoms as the agent's atom table takes
/// them at birth. One entry per spelling of a key record (`perry_keys`) the
/// program's objects define, except one-byte spellings (the runtime's
/// one-character strings are their atoms): its image string and the FNV-1a
/// hash of its bytes. Spellings are unique, so birth places them without a
/// probe. `key_records` counts every key record the driver saw (one-byte ones
/// included): a `perry_keys` section holding exactly that many records holds
/// no record the image does not cover. `verify` (`PERRY_SEED_IMAGE_VERIFY` at
/// compile time) makes birth also compute the table from the sections and
/// compare.
///
/// SEEDLINK S1: `slots` is the first agent's atom slot array
/// (`perry_atom_slots`): `slot_count` (a power of two, 0 = none) rows of the
/// linked runtime's atom table entry, zero-initialised storage (`.bss`: no
/// file bytes), and `slot_of` the slot of each row birth puts there, as
/// [`atom_slot_indices`] places them: the 128 one-character strings (byte
/// order), then the entries (entry order). The first agent claims the array,
/// writes each row at its slot (no hash, no probe) and keeps it as its
/// table's storage; every other agent places the entries into a table of its
/// own. Its capacity is [`atom_slot_capacity`] of the distinct atoms birth
/// tables (one-character strings, entries, and the other atom spellings the
/// link's objects and runtime archive define): a derived count, not a tuning
/// constant. A table that outgrows it moves to the Rust heap like any table
/// that grows.
///
/// SEEDEXT1 (V3): the driver never writes a row, so the rows' layout is the
/// runtime's alone: the runtime archive exports it
/// ([`ATOM_ENTRY_LAYOUT_SYMBOL`]), the driver sizes the array by it and
/// records it here (`slot_bytes`, `slot_align`), and birth claims the array
/// only when that is its own entry's layout.
///
/// R-ATOM-PLACED (V4): the driver also places the runtime's own atoms, the
/// atom spellings the `perry_atoms` records of the link's objects and runtime
/// archives define beyond the one-character strings and the entries. Each is
/// a row of `runtime_atoms`: the address of its record (`perry_atom_<hex of
/// the spelling>`, the definition the linker keeps for that name), whose hash
/// and image string birth tables; its slot follows the entries' in `slot_of`.
/// `runtime_complete` says those rows are every string atom record of the
/// link (the driver saw the whole link and named every record), so birth
/// walks no atoms section; otherwise birth seeds the section's records after
/// the rows as before.
///
/// R-COLOUR-CONST (V5): `colours`, when non-null, is the agent's colouring of
/// the program's coloured keys as the driver decided it
/// ([`PerryColourImageV1`]): every agent takes it as its own at seed instead
/// of computing it from the atoms section. Null: the agent computes it.
#[repr(C)]
pub struct PerryAtomImageV5 {
    pub count: u32,
    pub key_records: u32,
    pub verify: u32,
    pub slot_count: u32,
    /// The size and alignment of one row of `slots` (0 when `slots` is null).
    pub slot_bytes: u32,
    pub slot_align: u32,
    /// Rows of `runtime_atoms`.
    pub runtime_count: u32,
    /// 1 when `runtime_atoms` covers every string atom record the link holds.
    pub runtime_complete: u32,
    pub slots: *mut u8,
    /// `128 + count + runtime_count` slot indices when `slots` is non-null.
    pub slot_of: *const u32,
    /// `runtime_count` addresses of atom records (the runtime's `StaticAtom`).
    pub runtime_atoms: *const *const u8,
    /// The driver's colouring, or null.
    pub colours: *const PerryColourImageV1,
    pub entries: [PerryAtomImageEntryV1; 0],
}
#[cfg(target_pointer_width = "64")]
const _: () = assert!(core::mem::size_of::<PerryAtomImageV5>() == 64);

/// R-COLOUR-CONST: the colouring every agent of a program holds once seeded
/// (perry-runtime `object/layout_probe.rs`), by colour mask bit:
/// - `atoms[bit]`: the user address of the bit's agent atom, the image string
///   of the key's spelling (the string the atom image places for it), or null
///   for a bit no key holds here;
/// - `slots[bit]`: the colour slot plus one when that image string may not
///   carry the colour in its flags (a definition of its symbol without the
///   program's colour can win the link), 0 otherwise;
/// - `by_hash`: those flagless bits (plus one, 0 empty) indexed by the key
///   hash, as [`colour_index`] places them.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct PerryColourImageV1 {
    pub atoms: [*const u8; crate::facts::COLOUR_BITS as usize],
    pub slots: [u32; crate::facts::COLOUR_BITS as usize],
    pub by_hash: [u8; COLOUR_INDEX_SLOTS],
}
#[cfg(target_pointer_width = "64")]
const _: () = assert!(core::mem::size_of::<PerryColourImageV1>() == 1784);
// Immutable program data every agent reads.
unsafe impl Send for PerryColourImageV1 {}
unsafe impl Sync for PerryColourImageV1 {}

/// The slots of [`PerryColourImageV1::by_hash`].
pub const COLOUR_INDEX_SLOTS: usize = 256;

/// Place the flagless colour bits `rows` (`(key hash, bit)`, in the order the
/// seed inserts them) into a [`PerryColourImageV1::by_hash`] index: each at
/// `hash & 255` or the first empty slot after it, holding `bit + 1`. The
/// runtime's seed inserts by this rule; a full index takes no more.
pub fn colour_index(rows: impl IntoIterator<Item = (u64, u32)>) -> [u8; COLOUR_INDEX_SLOTS] {
    let mut index = [0u8; COLOUR_INDEX_SLOTS];
    for (hash, bit) in rows {
        let mut at = (hash as usize) & (COLOUR_INDEX_SLOTS - 1);
        for _ in 0..COLOUR_INDEX_SLOTS {
            if index[at] == 0 {
                index[at] = bit as u8 + 1;
                break;
            }
            at = (at + 1) & (COLOUR_INDEX_SLOTS - 1);
        }
    }
    index
}

/// The null words of a `perry_keys` section beside its key records: the
/// runtime's one sentinel record (it keeps the section in every link). A
/// section of `key_records + KEY_SECTION_NULL_WORDS` words holds exactly the
/// records the driver counted: every one it saw is kept (`used`), and the
/// sentinel is always there.
pub const KEY_SECTION_NULL_WORDS: usize = 1;

/// The bytes of one `perry_atoms` record (the runtime's `StaticAtom`, codegen's
/// `ATOM_TY`) on a 64-bit target: a `perry_atoms` section of a link input
/// holds its size over this many records.
pub const STATIC_ATOM_RECORD_BYTES: u64 = 24;

/// The exported name of the runtime's atom table entry layout: two `u32`,
/// the entry's size and alignment (perry-runtime `string/atom_entry.rs`). The
/// driver reads it from the runtime archive the program links and lays
/// [`PerryAtomImageV5::slots`] out in it.
pub const ATOM_ENTRY_LAYOUT_SYMBOL: &str = "perry_atom_entry_layout";

/// The atom table's first slot for `hash` under `mask` (capacity - 1).
/// FNV-1a ends in a multiply, so its low bits depend only on the low bits of
/// the input bytes and cluster for ASCII keys that differ in their last
/// characters; the well-mixed high half is folded in. The runtime's table and
/// the driver's slot image both place by this one rule.
#[inline(always)]
pub fn atom_home(hash: u64, mask: usize) -> usize {
    ((hash ^ (hash >> 32)) as usize) & mask
}

/// The capacity of an atom table that takes `atoms` distinct atoms without
/// growing: the runtime grows a table once `(len + 1) * 2` exceeds its
/// capacity, and starts at 256.
pub fn atom_slot_capacity(atoms: usize) -> usize {
    atoms.saturating_mul(2).next_power_of_two().max(256)
}

/// The slot of each of `hashes` placed in order into `capacity` (a power of
/// two, at most 2^32) slots, each at its [`atom_home`] or the first empty slot
/// after it, as the runtime's table places a new atom. The rows' spellings are
/// distinct and fewer than `capacity`.
pub fn atom_slot_indices(
    hashes: impl IntoIterator<Item = u64>,
    capacity: usize,
) -> alloc::vec::Vec<u32> {
    assert!(capacity.is_power_of_two() && capacity as u64 <= 1 << 32);
    let mask = capacity - 1;
    let mut filled = alloc::vec![false; capacity];
    let mut indices = alloc::vec::Vec::new();
    for hash in hashes {
        let mut i = atom_home(hash, mask);
        while filled[i] {
            i = (i + 1) & mask;
        }
        filled[i] = true;
        indices.push(i as u32);
    }
    indices
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct PerryAtomImageEntryV1 {
    pub hash: u64,
    /// The user address of an immutable, immortal image string.
    pub string: *const u8,
}

// Immutable program data every agent reads.
unsafe impl Send for PerryAtomImageV5 {}
unsafe impl Sync for PerryAtomImageV5 {}
impl PerryAtomImageV5 {
    /// The image of a program without one: no entries, nothing covered.
    pub const EMPTY: Self = Self {
        count: 0,
        key_records: 0,
        verify: 0,
        slot_count: 0,
        slot_bytes: 0,
        slot_align: 0,
        runtime_count: 0,
        runtime_complete: 0,
        slots: core::ptr::null_mut(),
        slot_of: core::ptr::null(),
        runtime_atoms: core::ptr::null(),
        colours: core::ptr::null(),
        entries: [],
    };

    /// # Safety
    /// `self` is an atom image: `count` entries follow the header.
    pub unsafe fn entries(&self) -> &[PerryAtomImageEntryV1] {
        unsafe { core::slice::from_raw_parts(self.entries.as_ptr(), self.count as usize) }
    }

    /// # Safety
    /// `self` is an atom image: `runtime_atoms` holds `runtime_count` rows.
    pub unsafe fn runtime_atoms(&self) -> &[*const u8] {
        if self.runtime_atoms.is_null() {
            return &[];
        }
        unsafe { core::slice::from_raw_parts(self.runtime_atoms, self.runtime_count as usize) }
    }
}

/// The exported name of the program's [`PerrySeedImageV1`]: the runtime
/// defines an empty one weakly, the driver's seed unit the program's.
pub const PROGRAM_SEED_IMAGE_SYMBOL: &str = "perry_program_seed_image";

/// [`PerrySeedImageEntryV2::node`] of a seed without an imaged list, and
/// [`PerryTrieNodeImageV2::parent`] of a node under the trie root.
pub const SEED_IMAGE_NO_NODE: u32 = u32::MAX;

/// [`PerrySeedImageEntryV2::flags`]: every key of the seed's list is a string
/// with no attributes whose spelling [`key_spelling_is_plain`] accepts, so
/// the list's key facts are the plain ones (no symbol, no `call`/`apply`/
/// `bind`, no element descriptor, enumerable, no index or internal name).
pub const SEED_KEYS_PLAIN: u32 = 1;

/// [`PerrySeedImageEntryV2::flags`] (SEEDLINK S3): the seed's record is born
/// from the row (its facts key and colour masks), not interned at birth. Set
/// for a plain literal seed (default prototype, optional ConstFn bodies, no private
/// key, brand or attribute) with [`SEED_KEYS_PLAIN`], or with
/// [`SEED_RECORD_INDEX_KEYS`].
pub const SEED_RECORD_IMAGED: u32 = 2;

/// [`PerrySeedImageEntryV2::flags`] (R-STATIC-BAND S4.4, R-RECORD-IMAGE): with
/// [`SEED_RECORD_IMAGED`], the band holds no exact-facts bucket or family
/// word of the record (a row past a node's or a bucket's band capacity, or a
/// [`SEED_RECORD_INDEX_KEYS`] row): birth indexes it itself, in seed order
/// among the seeds that are not born from the band.
pub const SEED_RECORD_UNBANDED: u32 = 4;

/// [`PerrySeedImageEntryV2::flags`] (R-STATIC-BAND S4.4): with
/// [`SEED_RECORD_IMAGED`] and [`SEED_RECORD_UNBANDED`], the list is not plain
/// only because some keys are canonical array indices
/// ([`canonical_array_index_bytes`]); every other key is plain. Its key-list
/// facts are the plain ones with the index-key enumeration bit.
pub const SEED_RECORD_INDEX_KEYS: u32 = 8;

/// The canonical array index a key spelling names (the decimal form of an
/// integer in `0..=2^32-2`, no leading zero, no sign), else `None`: the keys
/// `OrdinaryOwnPropertyKeys` enumerates first. One rule for the runtime's
/// enumeration and the driver's seed rows.
pub const fn canonical_array_index_bytes(bytes: &[u8]) -> Option<u32> {
    if bytes.is_empty() || bytes.len() > 10 || (bytes.len() > 1 && bytes[0] == b'0') {
        return None;
    }
    let mut index = 0u32;
    let mut i = 0;
    while i < bytes.len() {
        let digit = bytes[i].wrapping_sub(b'0');
        if digit > 9 {
            return None;
        }
        index = match index.checked_mul(10) {
            Some(v) => match v.checked_add(digit as u32) {
                Some(v) => v,
                None => return None,
            },
            None => return None,
        };
        i += 1;
    }
    if index == u32::MAX { None } else { Some(index) }
}

/// Does key enumeration decode a name that starts with `first` (an index or
/// an internal name can only start with a digit, `_` or `#`)? The runtime's
/// enumeration bits and the driver's plain-key rule both ask this.
#[inline(always)]
pub const fn key_name_needs_decoding(first: u8) -> bool {
    first.wrapping_sub(b'0') <= 9 || first == b'_' || first == b'#'
}

/// The keys of `%Function.prototype%` a record proves absent
/// (`RECORD_KEYS_NO_FUNCTION_METHODS` in the runtime).
pub const FUNCTION_METHOD_KEYS: [&[u8]; 3] = [b"call", b"apply", b"bind"];

/// Is `spelling` a key whose list facts are the plain ones: non-empty, not
/// decoded by enumeration ([`key_name_needs_decoding`]), and not a
/// [`FUNCTION_METHOD_KEYS`] name. Element descriptors need attributes, so a
/// key without attributes never has one.
pub fn key_spelling_is_plain(spelling: &[u8]) -> bool {
    match spelling.first() {
        None => false,
        Some(&first) => {
            !key_name_needs_decoding(first) && !FUNCTION_METHOD_KEYS.contains(&spelling)
        }
    }
}

/// R-SEED-IMAGE P3: the program's static seeds' key lists as the agent's
/// canonical trie takes them at birth, and the facts of those lists. One
/// entry per row of [`PerryProgramTableV1::seeds`] (`seed_count` equals the
/// table's `count`). Nodes are in first-use order: the order linking the
/// seeds one by one creates them. A node's length is its depth; its edge hash
/// is its atom's hash (a key without attributes). `verify`
/// (`PERRY_SEED_IMAGE_VERIFY` at compile time) makes birth also check the
/// image against the computed link and facts.
#[repr(C)]
pub struct PerrySeedImageV1 {
    pub seed_count: u32,
    pub node_count: u32,
    pub verify: u32,
    pub _pad: u32,
    pub seeds: *const PerrySeedImageEntryV2,
    pub nodes: *const PerryTrieNodeImageV2,
    /// R-CLASS-KEY-CELL B1: the user address of the seed unit's empty key
    /// list cell (an immutable image list of no keys), or null. The trie
    /// root publishes it in every agent, so a keys global of no keys holds
    /// it from the link on.
    pub empty_list: *const u8,
    /// R-STATIC-BAND S3 (R-FAMILY-CELLS): the user addresses of the function
    /// family records' two info key lists as immutable attributed image
    /// cells, [`FUNCTION_FAMILY_KEYS`] without and with `prototype`, or null.
    /// Every agent links them into its trie instead of building them.
    pub family_lists: [*const u8; 2],
}

/// R-STATIC-BAND S3: the function family records' info keys in list order,
/// with their attribute entries: `length` and `name` non-writable and
/// non-enumerable, a constructing family's `prototype` non-enumerable and
/// non-configurable. A family list is the first two keys, a constructing
/// family's all three. The runtime's family keys and the driver's family
/// cells both read this one table.
pub const FUNCTION_FAMILY_KEYS: [(&str, u8); 3] =
    [("length", 0x03), ("name", 0x03), ("prototype", 0x06)];

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct PerrySeedImageEntryV2 {
    /// The image ordinal of the seed's list node, or [`SEED_IMAGE_NO_NODE`].
    pub node: u32,
    pub flags: u32,
    /// [`SEED_RECORD_IMAGED`]: the record's exact-facts key, folded by the
    /// driver with [`crate::facts`] (list = node `ordinal + 1`, generation 0,
    /// no hole, `Ordinary`, default prototype, summary 0, the seed's rep).
    pub facts: u64,
    /// [`SEED_RECORD_IMAGED`]: the record's colour masks for the driver's key
    /// colouring ([`crate::facts::colour_position`]); birth keeps the bits
    /// the agent seeded on the image atoms.
    pub colour_mask: [u64; 2],
    pub colour_store_mask: [u64; 2],
}

const _: () = assert!(core::mem::size_of::<PerrySeedImageEntryV2>() == 48);

/// SEEDLINK S2: one node of the agent's canonical trie as birth starts it:
/// the trie's node row minus its bucket link. Image ordinal `i` is node id
/// `i + 1` (the root is 0): seeds are the first lists an agent links, so the
/// table holds only its root when birth copies the rows.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct PerryTrieNodeImageV2 {
    /// The image ordinal of the parent node, or [`SEED_IMAGE_NO_NODE`] for the
    /// trie root. Always below this node's ordinal.
    pub parent: u32,
    /// The node's depth: its list's length.
    pub len: u32,
    /// The appended key's edge hash: its atom's hash (a key without
    /// attributes, `edge_hash_with_entry(hash, 0)`).
    pub edge_hash: u64,
    /// The user address of the list cell of the first seed through this node.
    pub cell: *const u8,
}

// Immutable program data every agent reads.
unsafe impl Send for PerrySeedImageV1 {}
unsafe impl Sync for PerrySeedImageV1 {}
impl PerrySeedImageV1 {
    /// The image of a program without one: no seeds.
    pub const EMPTY: Self = Self {
        seed_count: 0,
        node_count: 0,
        verify: 0,
        _pad: 0,
        seeds: core::ptr::null(),
        nodes: core::ptr::null(),
        empty_list: core::ptr::null(),
        family_lists: [core::ptr::null(); 2],
    };

    /// # Safety
    /// `self` is a seed image: `seed_count` entries at `seeds`.
    pub unsafe fn seeds(&self) -> &[PerrySeedImageEntryV2] {
        if self.seeds.is_null() {
            return &[];
        }
        unsafe { core::slice::from_raw_parts(self.seeds, self.seed_count as usize) }
    }

    /// # Safety
    /// `self` is a seed image: `node_count` nodes at `nodes`.
    pub unsafe fn nodes(&self) -> &[PerryTrieNodeImageV2] {
        if self.nodes.is_null() {
            return &[];
        }
        unsafe { core::slice::from_raw_parts(self.nodes, self.node_count as usize) }
    }
}

/// R-STATIC-BAND: the program's static band symbol (writable data).
pub const PROGRAM_STATIC_BAND_SYMBOL: &str = "perry_program_static_band";

/// R-STATIC-BAND: band ABI version, folded into [`static_band_fingerprint`].
pub const STATIC_BAND_ABI: u64 = 10;

/// R-STATIC-BAND: the fingerprint of the band's row layouts ([size, align]
/// of the node and edge rows and the band ABI version). The driver writes
/// it into the header; the runtime adopts the band only when it equals its
/// own (the runtime asserts its storage types against these rows).
pub const fn static_band_fingerprint() -> u64 {
    let node = core::mem::size_of::<PerryBandNodeV1>() as u64
        | (core::mem::align_of::<PerryBandNodeV1>() as u64) << 8;
    let edge = core::mem::size_of::<PerryBandEdgeV1>() as u64
        | (core::mem::align_of::<PerryBandEdgeV1>() as u64) << 8;
    let facts = core::mem::size_of::<PerryBandFactsV1>() as u64
        | (core::mem::align_of::<PerryBandFactsV1>() as u64) << 8;
    let shapes = core::mem::size_of::<PerryBandNodeShapesV1>() as u64
        | (core::mem::align_of::<PerryBandNodeShapesV1>() as u64) << 8;
    // Two row sizes per 16-bit lane; the lanes never collide for rows
    // below 256 bytes.
    0x5342_0000_0000_0000
        ^ STATIC_BAND_ABI << 56
        ^ (node << 16 | edge)
        ^ (facts << 16 | shapes) << 32
}

/// R-STATIC-BAND: the open-addressed band tables (edge index, exact-facts
/// index) hold at most `cap * BAND_LOAD_NUM / BAND_LOAD_DEN` entries; the
/// driver sizes a table to the smallest power of two that holds its
/// entries at that load, the runtime grows a table past it.
pub const BAND_LOAD_NUM: usize = 1;
pub const BAND_LOAD_DEN: usize = 2;

/// The smallest power-of-two capacity (at least 16) holding `len` entries
/// at the band load.
pub const fn band_table_cap(len: usize) -> usize {
    let mut cap = 16;
    while len * BAND_LOAD_DEN > cap * BAND_LOAD_NUM {
        cap *= 2;
    }
    cap
}

/// R-STATIC-BAND S1: the program's static band, laid out by the driver in
/// the runtime's own storage types in WRITABLE data. The primary agent
/// adopts the arrays in place as its trie's node column and edge index
/// (image storage until a table outgrows its capacity, then the table moves
/// to the heap and the array is abandoned). Every other agent births its
/// trie from the read-only [`PerrySeedImageV1`] rows. Node row `0` is the
/// trie root; row `i + 1` is seed image node ordinal `i`.
#[repr(C)]
pub struct PerryStaticBandV1 {
    /// [`static_band_fingerprint`] of the driver's rows.
    pub fingerprint: u64,
    /// Node rows at `nodes`, the root included (image `node_count + 1`).
    pub node_count: u32,
    /// Edge slots at `edges` (a power of two, at least twice `edge_len`).
    pub edge_cap: u32,
    /// Occupied edge slots.
    pub edge_len: u32,
    /// Published nodes.
    pub published: u32,
    /// Keys of the published nodes (sum of their lengths).
    pub published_words: u64,
    pub nodes: *mut PerryBandNodeV1,
    pub edges: *mut PerryBandEdgeV1,
    /// The node-shape column: `node_count` rows beside `nodes`, same ids.
    pub node_shapes: *mut PerryBandNodeShapesV1,
    /// Exact-facts slots at `facts` (a power of two, [`band_table_cap`] of
    /// `facts_len`).
    pub facts_cap: u32,
    /// Occupied exact-facts slots (one bucket per distinct key).
    pub facts_len: u32,
    pub facts: *mut PerryBandFactsV1,
    /// R-STATIC-BAND S3 (R-DESC-ROW): node rows past the seed image's, at
    /// the end of `nodes` (`node_count` = image nodes + 1 + `desc_nodes`):
    /// the key lists of the startup descriptors that are band rows. Their
    /// `addr` is 0 in the data; adoption fills it from the rows' descriptors
    /// (each node with the image list of the first row through it).
    pub desc_nodes: u32,
    /// Descriptor rows at `desc_rows`.
    pub desc_row_count: u32,
    pub desc_rows: *const PerryBandDescRowV1,
    /// R-STATIC-BAND S4.1 (R-BAND-COMPLETE): nonzero when every descriptor
    /// the startup walk acts on is a descriptor row: each other descriptor
    /// of the walked section is one the walk leaves unchanged (an uncarried
    /// word, a module namespace, a runtime layout, a static identity its seed
    /// publishes). The primary agent that installed every row then skips the
    /// walk as a whole.
    pub complete: u32,
    /// R-STATIC-BAND S4.6: [`crate::builtin_records::BUILTIN_RECORD_COUNT`]
    /// when the driver wrote the built-in records' exact-facts buckets into
    /// `facts` (behind the seeds' words, as the runtime would re-enter them);
    /// 0 when it left them to the runtime.
    pub builtins: u32,
    /// R-KEYED-BUILTINS: the band node ids of the function family records'
    /// key lists `[length, name]` and `[length, name, prototype]` (attributed
    /// nodes past the descriptor rows' nodes), when `facts` buckets the
    /// family records under their KEYED facts on those nodes
    /// ([`crate::builtin_records::builtin_keyed_facts`]); `[0, 0]` when it
    /// buckets them keyless and the runtime re-keys them.
    pub family_nodes: [u32; 2],
    /// R-ROW-IMAGE: the static rows `row_first..row_first + row_count` as
    /// whole records (`crate::shape_record::PerryShapeRecordV1`, the
    /// runtime's record layout), present exactly at the banded plain seeds'
    /// rows (zero elsewhere): the primary that adopted the band copies them
    /// instead of stamping each seed's record. Null on a target whose records
    /// the driver does not write (32-bit pointers).
    pub row_first: u32,
    pub row_count: u32,
    pub rows: *const crate::shape_record::PerryShapeRecordV1,
    /// One bit per seed of the program's table (`seeds.div_ceil(64)` words):
    /// the seeds whose records `rows` holds.
    pub row_seeds: *const u64,
    /// R-ROW-IMAGE (desc rows): one record per descriptor row, parallel to
    /// `desc_rows` (`crate::shape_record::desc_seed_row`), present exactly
    /// where the row carries its record facts (`DESC_ROW_RECORD`): the
    /// primary copies it instead of deriving it. Null on a target whose
    /// records the driver does not write (32-bit pointers).
    pub desc_records: *const crate::shape_record::PerryShapeRecordV1,
}

/// R-STATIC-BAND S3 (R-DESC-ROW): one startup descriptor whose every input
/// is compile-time known: its key list is the band node `node`, and the
/// band nodes `first_new..end_new` are the ones its list added past the
/// nodes before it (their `addr` is the descriptor's image list). The
/// descriptor's identity is its section position (run time: one subtract).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct PerryBandDescRowV1 {
    /// The descriptor (`PerryLayoutDesc`); null when its object is not linked
    /// (an `extern_weak` reference): the band is then refused.
    pub desc: *const u8,
    pub node: u32,
    pub first_new: u32,
    pub end_new: u32,
    /// R-STATIC-BAND S4.4 (R-RECORD-IMAGE): [`DESC_ROW_RECORD`] with the
    /// record's attribute summary and list facts (`DESC_ROW_*`).
    pub flags: u32,
    /// [`DESC_ROW_RECORD`]: the list's enumeration bits (the runtime's
    /// `key_attrs::key_enum_bits` over its keys).
    pub enum_bits: u32,
    pub _pad: u32,
    /// [`DESC_ROW_RECORD`]: the record's exact-facts key ([`crate::facts`]:
    /// list = band node `node`, generation 0, no hole, `Ordinary`, the
    /// section-position prototype, the summary, the descriptor's rep, no
    /// integrity).
    pub facts: u64,
    /// [`DESC_ROW_RECORD`]: the record's colour masks for the driver's key
    /// colouring ([`crate::facts::colour_position`] at each key's storage
    /// slot); birth keeps the bits whose key is the agent's coloured atom.
    pub colour_mask: [u64; 2],
    pub colour_store_mask: [u64; 2],
    /// [`DESC_ROW_CLASS_PROTO`] (R-PROTO-STATIC): the class prototype's
    /// identity word, a link-time address in the program's static proto
    /// pages ([`PerryProtoPagesV1`]); null for the default prototype.
    pub proto_cell: *mut u64,
}

#[cfg(target_pointer_width = "64")]
const _: () = assert!(core::mem::size_of::<PerryBandDescRowV1>() == 80);
#[cfg(target_pointer_width = "32")]
const _: () = assert!(core::mem::size_of::<PerryBandDescRowV1>() == 80);

/// [`PerryBandDescRowV1::flags`]: the record's attribute summary byte.
pub const DESC_ROW_SUMMARY_MASK: u32 = 0xff;
/// The row carries its finished record facts (R-RECORD-IMAGE); without it the
/// runtime computes the record from the list, as before.
pub const DESC_ROW_RECORD: u32 = 1 << 8;
/// No string key is a [`FUNCTION_METHOD_KEYS`] name.
pub const DESC_ROW_NO_FUNCTION_METHOD: u32 = 1 << 9;
/// An attributed key is `length` or an array index.
pub const DESC_ROW_ELEMENT_DESCRIPTORS: u32 = 1 << 10;
/// The prototype is the descriptor's class prototype
/// (`facts::PROTO_ID_CLASS | class_id`), its identity word at `proto_cell`;
/// else the default prototype.
pub const DESC_ROW_CLASS_PROTO: u32 = 1 << 11;

/// R-PROTO-STATIC: the program's static proto pages symbol.
pub const PROGRAM_PROTO_PAGES_SYMBOL: &str = "perry_program_proto_pages";

/// R-PROTO-STATIC: identity words per proto page.
pub const PROTO_WORD_PAGE_LEN: usize = 1024;

/// R-PROTO-STATIC: one page of prototype identity words as the runtime stores
/// it (`shapes_prototype`): the words, then each word's last full-trace
/// epoch.
#[repr(C)]
pub struct PerryProtoWordPageV1 {
    pub words: [u64; PROTO_WORD_PAGE_LEN],
    pub emitted: [u32; PROTO_WORD_PAGE_LEN],
}

const _: () = assert!(core::mem::size_of::<PerryProtoWordPageV1>() == 12288);

/// R-PROTO-STATIC: the program's static (zero-filled, writable) proto pages
/// for compiled class ids: page `p` holds the identity words of class ids
/// `p * PROTO_WORD_PAGE_LEN ..`. The primary agent that claimed the band
/// keeps those identity words there; every other agent allocates its own.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct PerryProtoPagesV1 {
    pub page_count: u32,
    pub _pad: u32,
    pub pages: *mut PerryProtoWordPageV1,
}

// Claimed by one agent, once (with the band); every other agent never reads it.
unsafe impl Send for PerryProtoPagesV1 {}
unsafe impl Sync for PerryProtoPagesV1 {}

impl PerryProtoPagesV1 {
    /// A program without static proto pages.
    pub const EMPTY: Self = Self {
        page_count: 0,
        _pad: 0,
        pages: core::ptr::null_mut(),
    };
}

/// R-STATIC-BAND S3 (R-DESC-ROW): the prototype a startup descriptor whose
/// identity is its section position links to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SectionProtoLink {
    /// `%Object.prototype%`.
    Default,
    /// Its class family's class prototype.
    Class,
}

/// R-STATIC-BAND S3 (R-DESC-ROW): the one rule for which startup descriptor
/// installs at its section-position identity, read from its
/// `PerryLayoutDesc.proto` tag (3 or 0: `%Object.prototype%`, 1: null,
/// otherwise a prototype family) and whether it is a class family. `None`:
/// a null link or a prototype family (those draw or allocate their id).
/// The runtime's walk and band rows install by it; the driver emits a band
/// row only for a descriptor it accepts.
pub const fn section_proto_link(tag: usize, class_family: bool) -> Option<SectionProtoLink> {
    match tag {
        3 => Some(SectionProtoLink::Default),
        1 => None,
        _ if class_family => Some(SectionProtoLink::Class),
        0 => Some(SectionProtoLink::Default),
        _ => None,
    }
}

// The band is claimed by one agent, once (an atomic swap); every other agent
// never reads it.
unsafe impl Send for PerryStaticBandV1 {}
unsafe impl Sync for PerryStaticBandV1 {}

impl PerryStaticBandV1 {
    /// A program without a band.
    pub const EMPTY: Self = Self {
        fingerprint: 0,
        node_count: 0,
        edge_cap: 0,
        edge_len: 0,
        published: 0,
        published_words: 0,
        nodes: core::ptr::null_mut(),
        edges: core::ptr::null_mut(),
        node_shapes: core::ptr::null_mut(),
        facts_cap: 0,
        facts_len: 0,
        facts: core::ptr::null_mut(),
        desc_nodes: 0,
        desc_row_count: 0,
        desc_rows: core::ptr::null(),
        complete: 0,
        builtins: 0,
        family_nodes: [0, 0],
        row_first: 0,
        row_count: 0,
        rows: core::ptr::null(),
        row_seeds: core::ptr::null(),
        desc_records: core::ptr::null(),
    };

    /// # Safety
    /// `self` is a static band: `desc_row_count` rows at `desc_rows`.
    pub unsafe fn desc_rows(&self) -> &[PerryBandDescRowV1] {
        if self.desc_rows.is_null() {
            return &[];
        }
        unsafe { core::slice::from_raw_parts(self.desc_rows, self.desc_row_count as usize) }
    }

    /// The descriptor rows' records (R-ROW-IMAGE), one per row; `None` when
    /// the driver wrote none.
    ///
    /// # Safety
    /// `self` is a static band: `desc_row_count` records at `desc_records`.
    pub unsafe fn desc_records(&self) -> Option<&[crate::shape_record::PerryShapeRecordV1]> {
        if self.desc_records.is_null() || self.desc_rows.is_null() {
            return None;
        }
        Some(unsafe {
            core::slice::from_raw_parts(self.desc_records, self.desc_row_count as usize)
        })
    }
}

/// R-STATIC-BAND S1: one canonical trie node row, as the runtime stores it
/// (`canonical_keys::Node`, asserted field for field).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PerryBandNodeV1 {
    /// The list cell (user address) the node publishes or witnesses; 0 for
    /// the root.
    pub addr: *const u8,
    pub edge_hash: u64,
    /// Parent node id, [`crate::facts::NO_NODE`] for the root.
    pub parent: u32,
    /// Next node id in the `(parent, edge_hash)` bucket.
    pub next: u32,
    pub len: u32,
    pub backing_slots: u32,
    pub run: u32,
    pub published: u8,
    pub all_ptr: u8,
    pub image_plain: u8,
    pub _pad: u8,
}

/// R-STATIC-BAND S1: one slot of the trie's open-addressed edge index:
/// `(parent, edge_hash)` -> the bucket's first node, `head`
/// [`crate::facts::NO_NODE`] for an empty slot. Home slot
/// [`crate::facts::edge_slot_hash`] masked by the capacity, linear probe.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PerryBandEdgeV1 {
    pub edge_hash: u64,
    pub parent: u32,
    pub head: u32,
}

impl PerryBandEdgeV1 {
    pub const EMPTY: Self = Self {
        edge_hash: 0,
        parent: 0,
        head: crate::facts::NO_NODE,
    };
}

const _: () = assert!(core::mem::size_of::<PerryBandEdgeV1>() == 16);

/// R-STATIC-BAND S1: a list of layout words as the runtime stores it inline
/// (`shapes_store::IdList`, asserted): `len` words in `ids`. A band list is
/// always inline (`len <= 3`); `len == u32::MAX` is the runtime's spilled
/// form, never written by the driver.
#[repr(C, align(8))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PerryBandIdListV1 {
    pub len: u32,
    pub ids: [u32; 3],
}

impl PerryBandIdListV1 {
    pub const EMPTY: Self = Self {
        len: 0,
        ids: [0; 3],
    };
}

/// R-STATIC-BAND S1: one slot of the open-addressed exact-facts index: the
/// facts key -> the layout words indexed under it, first-wins order. Home
/// slot `key & (cap - 1)` (the key is a finished hash), linear probe; an
/// empty list is an empty slot.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PerryBandFactsV1 {
    pub key: u64,
    pub ids: PerryBandIdListV1,
}

/// R-STATIC-BAND S1: one row of the trie's node-shape column
/// (`canonical_keys::NodeShapes`, asserted): the node's backing owner and
/// its list's family of layout words; `index` (the runtime's boxed slot
/// index) is always null in the band.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PerryBandNodeShapesV1 {
    pub backing_owner: u32,
    pub _pad: u32,
    pub family: PerryBandIdListV1,
    pub index: *const u8,
}

const _: () = assert!(core::mem::size_of::<PerryBandIdListV1>() == 16);
const _: () = assert!(core::mem::size_of::<PerryBandFactsV1>() == 24);
const _: () = assert!(core::mem::size_of::<PerryBandNodeShapesV1>() == 32);

/// The program's table, named by [`PerryLayoutImageV1::program`]: `count`
/// static seeds follow the header. The header also names the program's lazy
/// descriptor span: contiguous static rows whose descriptor facts publish on
/// first use. The span indexes descriptor values directly, never pointers or
/// ids. Only the startup registrar and a row's first touch read it, so it
/// stays out of the agent's thread-local copy of the image header.
#[repr(C)]
pub struct PerryProgramTableV1 {
    pub count: u32,
    pub lazy_count: u32,
    pub lazy_first: u32,
    /// R-CLASS-DECL-IMAGE: the length of [`Self::declarations`] (one past
    /// the highest compiled class id below 2^16; 0 without compiled classes).
    pub class_decl_end: u32,
    /// Exclusive end of compiler-assigned prototype serials, reserved before births.
    pub prototype_serial_end: u64,
    /// `lazy_count` consecutive PerryLayoutDesc records, in row order.
    /// Runtime descriptor aliases and realm receivers name these same facts.
    pub lazy_layouts: *const u8,
    /// R-CLASS-DECL-IMAGE: `class_decl_end` addresses, indexed by class id,
    /// of the compiled classes' declaration constants (the runtime's
    /// `ClassDeclaration`); null where the id names no compiled class. Module
    /// init registers none of these declarations.
    pub declarations: *const *const u8,
    /// The ids (sorted) of the declarations above whose surface is an
    /// unbuilt holder: each agent writes the holder word of every listed id
    /// after its seeds.
    pub surfaced: *const u32,
    pub surfaced_count: u32,
    pub _pad: u32,
    pub seeds: [PerryStaticSeedV1; 0],
}
// Immutable program data every agent reads.
unsafe impl Send for PerryProgramTableV1 {}
unsafe impl Sync for PerryProgramTableV1 {}
impl PerryProgramTableV1 {
    /// The table of an image without a program: no seeds, no lazy span.
    pub const EMPTY: Self = Self {
        count: 0,
        lazy_count: 0,
        lazy_first: 0,
        class_decl_end: 0,
        prototype_serial_end: crate::intrinsic_serials::FIRST_DYNAMIC_PROTOTYPE_SERIAL,
        lazy_layouts: core::ptr::null(),
        declarations: core::ptr::null(),
        surfaced: core::ptr::null(),
        surfaced_count: 0,
        _pad: 0,
        seeds: [],
    };

    /// # Safety
    /// `self` is the program's table: `count` seeds follow the header.
    pub unsafe fn seeds(&self) -> &[PerryStaticSeedV1] {
        unsafe { core::slice::from_raw_parts(self.seeds.as_ptr(), self.count as usize) }
    }

    /// The span's facts under `image` (rows in u64, so no sum wraps): the
    /// span and the class families lie in the static rows and do not overlap.
    pub const fn valid_span(&self, image: PerryLayoutImageV1) -> bool {
        let rows = image.static_rows as u64;
        let (first, end) = (
            self.lazy_first as u64,
            self.lazy_first as u64 + self.lazy_count as u64,
        );
        let (family, family_end) = (
            image.family_first as u64,
            image.family_first as u64 + image.family_count as u64,
        );
        self.prototype_serial_end >= crate::intrinsic_serials::FIRST_DYNAMIC_PROTOTYPE_SERIAL
            && self.prototype_serial_end < (1 << 32)
            && !self.lazy_layouts.is_null()
            && first >= NATIVE_LAYOUT_ROWS as u64
            && end <= rows
            && family >= NATIVE_LAYOUT_ROWS as u64
            && family_end <= rows
            && (image.family_count == 0 || end <= family || first >= family_end)
    }
}

/// An arguments object on its birth layout (`ARGUMENTS` / `ARGUMENTS_STRICT`
/// birth word): byte offset of named slot 0 (`length`) from the user pointer,
/// right behind the object header.
pub const ARGUMENTS_LENGTH_OFFSET: usize = 16;
/// Byte offset of its first element: the three named slots (`length`,
/// `callee`, @@iterator) behind the header.
pub const ARGUMENTS_ELEMENTS_OFFSET: usize = ARGUMENTS_LENGTH_OFFSET + 3 * 8;

pub const SHAPE_RECORD_ID_OFFSET: usize = 120;
pub const SHAPE_RECORD_LAYOUT_WORD_OFFSET: usize = 124;
pub const SHAPE_RECORD_FAMILY_DESC_OFFSET: usize = 76;
pub const LAYOUT_DESC_WORD_OFFSET: usize = 12;
pub const LAYOUT_DESC_ID_OFFSET_LP64: usize = 72;
pub const LAYOUT_DESC_ID_OFFSET_ILP32: usize = 56;
pub const LAYOUT_DESC_SIZE_LP64: usize = 80;
pub const LAYOUT_DESC_SIZE_ILP32: usize = 64;
/// `PerryLayoutKey.off`: the key's absolute slot offset from the object (u16).
/// It follows `atom` (a pointer), `slot` (u32), `attrs` and `_pad` (u8 each).
pub const LAYOUT_KEY_OFF_OFFSET_LP64: usize = 14;
pub const LAYOUT_KEY_OFF_OFFSET_ILP32: usize = 10;
/// `PerryLayoutKey` is 16 bytes on LP64 (12 on ILP32).
pub const LAYOUT_KEY_SIZE_LP64: usize = 16;
pub const LAYOUT_KEY_SIZE_ILP32: usize = 12;
/// Offsets of the A1 precomputes (`gc_header_word`) appended after `image_keys`
/// (`i64` aligned to 8 on every target).
pub const LAYOUT_DESC_GC_HEADER_WORD_OFFSET_LP64: usize = 88;
pub const LAYOUT_DESC_GC_HEADER_WORD_OFFSET_ILP32: usize = 72;
/// The descriptor is padded to 128 bytes on LP64 (112 on ILP32): the runtime indexes the descriptor
/// sections by `(address - start) / size`, and every size but a power of two costs more
/// instructions than the old 88 did, which startup may not pay (exact Ir).
pub const LAYOUT_DESC_FULL_SIZE_LP64: usize = 128;
pub const LAYOUT_DESC_FULL_SIZE_ILP32: usize = 112;

/// Image metadata, never a closure or managed edge.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct ConstFnStaticEntry {
    pub slot: u32,
    pub info: *const crate::JsFunctionInfo,
}

/// All returned u32 values below are LayoutWords, never ShapeIds.
pub mod ffi {
    use super::{ConstFnStaticEntry, PerryLayoutImageV1, PerryStaticLayoutRequestV1};
    unsafe extern "C" {
        pub fn js_gc_init_with_layouts(image: *const PerryLayoutImageV1);
        pub fn js_object_layout_for_class_keys_static(
            keys: u64,
            key_count: u32,
            live: u32,
            class_id: u32,
            request: *mut PerryStaticLayoutRequestV1,
            rep: u64,
            node: u32,
        ) -> u32;
        pub fn js_object_final_layout_for_class_keys_static_private(
            keys: u64,
            key_count: u32,
            live: u32,
            class_id: u32,
            request: *mut PerryStaticLayoutRequestV1,
            rep: u64,
            private_packed: *const u8,
            private_len: u32,
            brands: *const u64,
            brand_count: u32,
        ) -> u32;
        pub fn js_object_final_layout_for_class_keys_static_constfn(
            keys: u64,
            key_count: u32,
            live: u32,
            class_id: u32,
            request: *mut PerryStaticLayoutRequestV1,
            rep: u64,
            entries: *const ConstFnStaticEntry,
            entry_count: u32,
        ) -> u32;
    }
}

/// The intrinsic function family records (closure header words) sit at
/// physical rows `0..FUNCTION_FAMILY_ROWS` of the row space, and a word's row
/// bits are its physical row minus [`LAYOUT_ROW_BIAS`] modulo the row limit
/// ([`LayoutWord::new`], [`LayoutWord::row`]). So every minted record's row
/// bits are below `LAYOUT_ROW_LIMIT - FUNCTION_FAMILY_ROWS` (the row space
/// never exceeds the limit), and the family words (dictionary band, kind 3,
/// the top row bits) are the last ten words below the exotic band:
/// `0x9fff_fff6..0xa000_0000`. The wrap fills the whole row field, so a
/// family word reads as the newest generation of the top ten row-bit values;
/// no minted word collides with it, because a minted row's row bits are at
/// most `ROW_CAPACITY - 1 - LAYOUT_ROW_BIAS` whatever its generation. Each
/// reader keeps one compare:
/// unshadowed ordinary (or the zero stand-in) `< LAYOUT_ORDINARY_END`;
/// ordinary or dictionary record `id - TAG < LAYOUT_RECORD_SPAN`;
/// exotic or function family `id - FUNCTION_LAYOUT_WORD < EXOTIC_END - it`.
/// Their kind bits carry no prototype fact: a closure's prototype is never
/// answered from its word (every kind reader admits only ordinary words).
pub const FUNCTION_LAYOUT_WORD: u32 = 0x9fff_fff6;
pub const ASYNC_FUNCTION_LAYOUT_WORD: u32 = FUNCTION_LAYOUT_WORD + 1;
/// Catalog rows of the intrinsic function family records.
pub const FUNCTION_FAMILY_ROWS: u32 = 10;
/// The family row of plain bodies that cannot construct (arrows, methods,
/// `FN_NON_CONSTRUCTOR` bodies, builtin non-constructors): `length` and
/// `name`, no `prototype`. Rows 0 (constructing plain functions), 2 and 3
/// (generators) list `prototype` as their third key.
pub const NON_CONSTRUCTOR_FAMILY_INDEX: u32 = 9;
/// End of the exotic band: the exotic and function family words are
/// `FUNCTION_LAYOUT_WORD..LAYOUT_EXOTIC_END`.
pub const LAYOUT_EXOTIC_END: u32 = 0xb000_0000;
/// Ordinary and dictionary record words: `LAYOUT_TAG..FUNCTION_LAYOUT_WORD`.
pub const LAYOUT_RECORD_SPAN: u32 = FUNCTION_LAYOUT_WORD - LAYOUT_TAG;
const _: () = assert!(LAYOUT_ROW_BIAS == FUNCTION_FAMILY_ROWS);
const _: () = assert!(
    match LayoutWord::new(LayoutRow(0), LAYOUT_BAND_DICTIONARY, LAYOUT_KIND_MIXED) {
        Some(w) => w.0 == FUNCTION_LAYOUT_WORD,
        None => false,
    }
);
const _: () = assert!(FUNCTION_LAYOUT_WORD + FUNCTION_FAMILY_ROWS == 0xa000_0000);
/// Is `word` the word of a function family record (a closure header)?
#[inline(always)]
pub const fn is_function_family_word(word: u32) -> bool {
    word.wrapping_sub(FUNCTION_LAYOUT_WORD) < FUNCTION_FAMILY_ROWS
}
/// Is `word` an exotic receiver word or a function family word? One range.
#[inline(always)]
pub const fn is_exotic_or_family_word(word: u32) -> bool {
    word.wrapping_sub(FUNCTION_LAYOUT_WORD) < LAYOUT_EXOTIC_END - FUNCTION_LAYOUT_WORD
}
/// Is `word` an ordinary record of an object whose `+8` is its ObjectMeta
/// (the ordinary band; the function family words are in the dictionary band).
#[inline(always)]
pub const fn is_ordinary_record_word(word: u32) -> bool {
    word.wrapping_sub(LAYOUT_TAG) < LAYOUT_ORDINARY_END - LAYOUT_TAG
}
/// Below `UNSHADOWED_WORD_END`: no shadow bit, no dictionary, family or
/// exotic word. A word below the tag (the zero startup stand-in) is admitted.
#[inline(always)]
pub const fn is_unshadowed_record_word(word: u32) -> bool {
    word < LAYOUT_ORDINARY_END
}
/// The function dictionary family record (physical row 4) in the exotic band.
pub const FUNCTION_DICTIONARY_LAYOUT_WORD: u32 = 0xa3ff_fffa;
/// The word of a function whose own keys or declared members may differ from
/// its family record (DESIGN_FR U3, option B): the family word one band up,
/// exotic band, kind 3, the same top row bits, the last ten words of the
/// exotic band (`0xafff_fff6..0xb000_0000`). No record is ever minted there
/// (minted rows are below `LAYOUT_ROW_LIMIT - FUNCTION_FAMILY_ROWS`, the
/// family identities are at `FUNCTION_SHAPE_BASE`), so the word names no
/// layout: every exact compare declines and `layout_id_of_word` returns it
/// unchanged, while [`is_exotic_or_family_word`] (the closure pre-check)
/// still admits it. The family row stays readable from the row bits.
pub const FUNCTION_DIFFERS_LAYOUT_WORD: u32 = FUNCTION_LAYOUT_WORD + (1 << LAYOUT_BAND_SHIFT);
/// Is `word` a function word that may differ from its family?
#[inline(always)]
pub const fn is_function_differs_word(word: u32) -> bool {
    word.wrapping_sub(FUNCTION_DIFFERS_LAYOUT_WORD) < FUNCTION_FAMILY_ROWS
}
/// The "may differ" word of the family word `family_word`.
#[inline(always)]
pub const fn function_differs_word(family_word: u32) -> u32 {
    FUNCTION_DIFFERS_LAYOUT_WORD + family_word.wrapping_sub(FUNCTION_LAYOUT_WORD)
}
const _: () = assert!(FUNCTION_DIFFERS_LAYOUT_WORD == 0xafff_fff6);
const _: () = assert!(FUNCTION_DIFFERS_LAYOUT_WORD + FUNCTION_FAMILY_ROWS == LAYOUT_EXOTIC_END);
const _: () = assert!(
    match LayoutWord::new(LayoutRow(0), LAYOUT_BAND_EXOTIC, LAYOUT_KIND_MIXED) {
        Some(w) => w.0 == FUNCTION_DIFFERS_LAYOUT_WORD,
        None => false,
    }
);
const _: () = assert!(
    is_exotic_or_family_word(FUNCTION_DIFFERS_LAYOUT_WORD)
        && is_exotic_or_family_word(LAYOUT_EXOTIC_END - 1)
        && !is_function_family_word(FUNCTION_DIFFERS_LAYOUT_WORD)
        && !is_ordinary_record_word(FUNCTION_DIFFERS_LAYOUT_WORD)
        && !is_unshadowed_record_word(FUNCTION_DIFFERS_LAYOUT_WORD)
        && FUNCTION_DIFFERS_LAYOUT_WORD < LAYOUT_SHADOWED_BASE
        && FUNCTION_DICTIONARY_LAYOUT_WORD < FUNCTION_DIFFERS_LAYOUT_WORD
);
/// The weak collection birth records: physical rows 10 and 11.
pub const WEAKMAP_BIRTH_LAYOUT_WORD: u32 = 0x8000_0000;
pub const WEAKSET_BIRTH_LAYOUT_WORD: u32 = 0x8000_0001;
const _: () = assert!(
    match LayoutWord::new(LayoutRow(4), LAYOUT_BAND_EXOTIC, LAYOUT_KIND_PLAIN) {
        Some(w) => w.0 == FUNCTION_DICTIONARY_LAYOUT_WORD,
        None => false,
    }
);
const _: () = assert!(
    match LayoutWord::new(LayoutRow(10), LAYOUT_BAND_ORDINARY, LAYOUT_KIND_PLAIN) {
        Some(w) => w.0 == WEAKMAP_BIRTH_LAYOUT_WORD,
        None => false,
    }
);
/// The declared layout of an ordinary object whose `[[Prototype]]` is
/// `Object.prototype` and whose layout names no key (`{}` and the keyless
/// ordinary births), seeded at agent creation like the weak collections
/// (`object::shapes::EMPTY_ORDINARY_BIRTH_LAYOUT`): the ordinary intern of
/// those facts finds it, so it is one word in every image and agent.
pub const EMPTY_ORDINARY_BIRTH_LAYOUT_WORD: u32 = match LayoutWord::new(
    LayoutRow(EMPTY_ORDINARY_LAYOUT_ROW),
    LAYOUT_BAND_ORDINARY,
    LAYOUT_KIND_PLAIN,
) {
    Some(w) => w.0,
    None => panic!("empty ordinary row outside the row space"),
};
/// [`EMPTY_ORDINARY_BIRTH_LAYOUT_WORD`] with its table installed (the shadow
/// bit): every own named key of an object on this word is in its table.
/// An exotic read mark, a native alias, a `[[Prototype]]` change or an
/// integrity level moves the object to another record, so a layout word
/// equal to it proves "ordinary, Object.prototype, keys in the table" in
/// one compare (the probe's table arm).
pub const EMPTY_ORDINARY_TABLE_WORD: u32 = EMPTY_ORDINARY_BIRTH_LAYOUT_WORD | LAYOUT_SHADOW_BIT;
pub const fn intrinsic_function_layout_word(index: u32) -> u32 {
    assert!(index < FUNCTION_FAMILY_ROWS);
    if index == 4 {
        FUNCTION_DICTIONARY_LAYOUT_WORD
    } else {
        FUNCTION_LAYOUT_WORD + index
    }
}

/// Inline slots shared by the realm's prototype declarations and named reads.
pub const OBJECT_PROTO_HAS_OWN_SLOT: u32 = 3;
pub const FUNCTION_PROTO_APPLY_SLOT: u32 = 5;
pub const FUNCTION_PROTO_BIND_SLOT: u32 = 6;
pub const FUNCTION_PROTO_CALL_SLOT: u32 = 7;

/// The inline slot of `prototype` in every builtin constructor's own-property
/// bag: `length`, `name`, then `prototype` (ECMA-262 lists them in that
/// order, and so does every engine's `Object.getOwnPropertyNames(C)`), then
/// the constructor's statics.
pub const CONSTRUCTOR_BAG_PROTOTYPE_SLOT: u32 = 2;

/// The declared slot of `key` in the realm's builtin constructors' own
/// bags: the bag-side counterpart of [`realm_own_member_slot`].
pub fn realm_constructor_member_slot(key: &str) -> Option<u32> {
    match key {
        "prototype" => Some(CONSTRUCTOR_BAG_PROTOTYPE_SLOT),
        _ => None,
    }
}

pub fn realm_own_member_slot(key: &str) -> Option<u32> {
    match key {
        "hasOwnProperty" => Some(OBJECT_PROTO_HAS_OWN_SLOT),
        "apply" => Some(FUNCTION_PROTO_APPLY_SLOT),
        "bind" => Some(FUNCTION_PROTO_BIND_SLOT),
        "call" => Some(FUNCTION_PROTO_CALL_SLOT),
        _ => None,
    }
}

/// Rows of [`NATIVE_LAYOUT_DESCRIPTORS`] that no runtime layout declares:
/// kept so that no other runtime word moves (DESIGN §3.2 item 3).
pub const NATIVE_LAYOUT_RESERVED: &[&str] = &["CJS_MODULE_RECORD", "RECORD_F28_0", "RECORD_F3_0"];

/// Union of native descriptor names across target/cfg variants, sorted.
/// Rows 0..9 are intrinsic functions; rows 9 and 10 are weak collections.
pub const NATIVE_LAYOUT_DESCRIPTORS: &[&str] = &[
    "ARGUMENTS",
    "ARGUMENTS_STRICT",
    "ARRAY_NAMED",
    "ARRAY_PROTOTYPE_NAMED",
    "BIGINT64_ARRAY_PROTOTYPE",
    "BIGUINT64_ARRAY_PROTOTYPE",
    // Reserved: no runtime birth and no declaration (DESIGN §3.2 item 3).
    // The row stays so that no other runtime word moves.
    "CJS_MODULE_RECORD",
    "DGRAM_RINFO",
    "DUPLEX",
    "DUPLEX_PROTOTYPE",
    "EE_ASYNC_RESOURCE_PROTO",
    "ERROR_PROTOTYPE",
    "EVENT_EMITTER",
    "EVENT_EMITTER_PROTOTYPE",
    "EVENT_TARGET_PROTOTYPE",
    "FLOAT16_ARRAY_PROTOTYPE",
    "FLOAT32_ARRAY_PROTOTYPE",
    "FLOAT64_ARRAY_PROTOTYPE",
    "FUNCTION_PROTOTYPE",
    "GLOBAL_OBJECT",
    "HTTP_SERVER",
    "IMMEDIATE",
    "INCOMING_MESSAGE",
    "INCOMING_MESSAGE_PROTOTYPE",
    "INT16_ARRAY_PROTOTYPE",
    "INT32_ARRAY_PROTOTYPE",
    "INT8_ARRAY_PROTOTYPE",
    "ITERATOR_RESULT",
    "ITERATOR_RESULT_DONE_FIRST",
    "LEGACY_STREAM",
    "MAP_PROTOTYPE",
    "NATIVE_CTOR_DUPLEX",
    "NATIVE_CTOR_EVENT_EMITTER",
    "NATIVE_CTOR_INCOMING_MESSAGE",
    "NATIVE_CTOR_OUTGOING_MESSAGE",
    "NATIVE_CTOR_PASSTHROUGH",
    "NATIVE_CTOR_READABLE",
    "NATIVE_CTOR_SERVER_RESPONSE",
    "NATIVE_CTOR_STREAM",
    "NATIVE_CTOR_TRANSFORM",
    "NATIVE_CTOR_WRITABLE",
    "OBJECT_PROTOTYPE",
    "OUTGOING_MESSAGE_PROTOTYPE",
    "PARSE_ARGS_RESULT",
    "PASSTHROUGH",
    "PASSTHROUGH_PROTOTYPE",
    "READABLE",
    "READABLE_PROTOTYPE",
    "READABLE_STATE",
    "READABLE_STATE_PROTO",
    "RECORD_F0_0",
    "RECORD_F13_0",
    "RECORD_F17_0",
    "RECORD_F20_0",
    "RECORD_F28_0",
    "RECORD_F29_0",
    "RECORD_F30_0",
    "RECORD_F31_0",
    "RECORD_F327_0",
    "RECORD_F328_0",
    "RECORD_F37_0",
    "RECORD_F3_0",
    "RECORD_F411_0",
    "RECORD_F412_0",
    "RECORD_F413_0",
    "RECORD_F414_0",
    "RECORD_F418_0",
    "RECORD_F426_0",
    "RECORD_F427_0",
    "RECORD_F429_0",
    "RECORD_F430_0",
    "RECORD_F434_0",
    "RECORD_F470_0",
    "RECORD_F471_0",
    "RECORD_F473_0",
    "RECORD_F483_0",
    "RECORD_F487_0",
    "RECORD_F568_0",
    "RECORD_F6_0",
    "RECORD_F7_0",
    "RECORD_PCHECKED031",
    "RECORD_Q435_0",
    "RECORD_Q436_0",
    "RECORD_Q439_0",
    "RECORD_Q440_0",
    "RECORD_Q441_0",
    "RECORD_Q443_0",
    "RECORD_Q448_0",
    "RECORD_Q449_0",
    "RECORD_Q450_0",
    "RECORD_Q451_0",
    "RECORD_Q452_0",
    "RECORD_Q453_0",
    "RECORD_Q454_0",
    "RECORD_Q455_0",
    "RECORD_Q456_0",
    "RECORD_Q457_0",
    "RECORD_Q458_0",
    "RECORD_Q459_0",
    "RECORD_Q460_0",
    "RECORD_Q461_0",
    "RECORD_Q462_0",
    "RECORD_Q463_0",
    "RECORD_Q464_0",
    "RECORD_Q465_0",
    "RECORD_Q466_0",
    "RECORD_Q467_0",
    "RECORD_Q468_0",
    "RECORD_Q468_1",
    "RECORD_Q468_2",
    "RECORD_Q468_3",
    "RECORD_U610",
    "RECORD_U613",
    "RECORD_V026",
    "REGEXP_PROTOTYPE",
    "REGEX_EXEC_INDICES_NAMED",
    "REGEX_EXEC_NAMED",
    "REGEX_INDICES_GROUPS_NAMED",
    "SERVER_RESPONSE",
    "SERVER_RESPONSE_PROTOTYPE",
    "SET_PROTOTYPE",
    "SPAWN_SYNC_RESULT",
    "SQLITE_COLUMN_METADATA",
    "STREAM_EVENTS_DUPLEX",
    "STREAM_EVENTS_OUTGOING",
    "STREAM_EVENTS_READABLE",
    "STREAM_EVENTS_WRITABLE",
    "STREAM_ONCE_WRAPPER",
    "STREAM_PROTOTYPE",
    "TEXT_DECODER_PROTOTYPE",
    "TIMEOUT",
    "TRANSFORM",
    "TRANSFORM_PROTOTYPE",
    "TYPED_ARRAY_PROTOTYPE",
    "UINT16_ARRAY_PROTOTYPE",
    "UINT32_ARRAY_PROTOTYPE",
    "UINT8_ARRAY_PROTOTYPE",
    "UINT8_CLAMPED_ARRAY_PROTOTYPE",
    "URL_COMPONENTS",
    "URL_SEARCH_PARAMS",
    "WRITABLE",
    "WRITABLE_PROTOTYPE",
    "WRITABLE_STATE",
    "WRITABLE_STATE_PROTO",
];
/// The row of [`EMPTY_ORDINARY_BIRTH_LAYOUT_WORD`]: the last native row, after
/// the descriptors, so no descriptor row moves.
pub const EMPTY_ORDINARY_LAYOUT_ROW: u32 =
    FUNCTION_FAMILY_ROWS + 2 + NATIVE_LAYOUT_DESCRIPTORS.len() as u32;
pub const NATIVE_LAYOUT_ROWS: u32 = EMPTY_ORDINARY_LAYOUT_ROW + 1;
/// Const lookup used only by native declaration initializers / compiler planning.
pub const fn native_layout_row(name: &str) -> LayoutRow {
    let mut i = 0;
    while i < NATIVE_LAYOUT_DESCRIPTORS.len() {
        let a = name.as_bytes();
        let b = NATIVE_LAYOUT_DESCRIPTORS[i].as_bytes();
        if a.len() == b.len() {
            let mut j = 0;
            while j < a.len() && a[j] == b[j] {
                j += 1;
            }
            if j == a.len() {
                return LayoutRow(FUNCTION_FAMILY_ROWS + 2 + i as u32);
            }
        }
        i += 1;
    }
    panic!("native layout absent from ABI catalog");
}
pub const fn native_layout_word(name: &str, kind: u32) -> u32 {
    match LayoutWord::new(native_layout_row(name), LAYOUT_BAND_ORDINARY, kind) {
        Some(word) => word.0,
        None => panic!("invalid native layout kind"),
    }
}
const _: () = {
    use core::mem::{align_of, offset_of, size_of};
    assert!(
        size_of::<ShapeId>() == 4 && size_of::<LayoutWord>() == 4 && size_of::<LayoutRow>() == 4
    );
    assert!(size_of::<PerryStaticLayoutRequestV1>() == 8);
    assert!(align_of::<PerryStaticLayoutRequestV1>() == 4);
    assert!(offset_of!(PerryStaticLayoutRequestV1, layout_word) == 4);
    assert!(
        size_of::<PerryLayoutImageV1>() == 16 + size_of::<usize>()
            && align_of::<PerryLayoutImageV1>() == size_of::<usize>()
    );
    assert!(offset_of!(PerryLayoutImageV1, static_rows) == 4);
    assert!(offset_of!(PerryLayoutImageV1, family_first) == 8);
    assert!(offset_of!(PerryLayoutImageV1, family_count) == 12);
    assert!(offset_of!(PerryLayoutImageV1, program) == 16);
    assert!(offset_of!(PerryProgramTableV1, lazy_count) == 4);
    assert!(offset_of!(PerryProgramTableV1, lazy_first) == 8);
    assert!(offset_of!(PerryProgramTableV1, prototype_serial_end) == 16);
    assert!(offset_of!(PerryProgramTableV1, lazy_layouts) == 24);
    assert!(offset_of!(PerryProgramTableV1, class_decl_end) == 12);
    // Pointer-sized fields: 32/40/48/56 on 64-bit, 28/32/36/48 on 32-bit.
    assert!(offset_of!(PerryProgramTableV1, declarations) == 24 + size_of::<usize>());
    assert!(offset_of!(PerryProgramTableV1, surfaced) == 24 + 2 * size_of::<usize>());
    assert!(offset_of!(PerryProgramTableV1, surfaced_count) == 24 + 3 * size_of::<usize>());
    assert!(
        offset_of!(PerryProgramTableV1, seeds) == (24 + 3 * size_of::<usize>() + 8).div_ceil(8) * 8
    );
};
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lazy_descriptor_span_is_checked_without_overflow() {
        let facts = core::ptr::without_provenance(4096);
        let table = |lazy_first, lazy_count, lazy_layouts| PerryProgramTableV1 {
            lazy_first,
            lazy_count,
            lazy_layouts,
            ..PerryProgramTableV1::EMPTY
        };
        let image =
            |program: &PerryProgramTableV1, family_first, family_count| PerryLayoutImageV1 {
                static_rows: NATIVE_LAYOUT_ROWS + 4,
                family_first,
                family_count,
                program,
                ..PerryLayoutImageV1::RUNTIME
            };
        let n = NATIVE_LAYOUT_ROWS;
        let span = table(n, 3, facts);
        unsafe {
            assert!(PerryLayoutImageV1::RUNTIME.valid());
            assert!(image(&span, n + 3, 1).valid());
            // A span after the families, as the unit-test runtime places it.
            assert!(image(&table(n + 1, 3, facts), n, 1).valid());
            assert!(!image(&span, n + 2, 1).valid());
            assert!(!image(&span, n + 3, 2).valid());
            assert!(!image(&table(n, 5, facts), n + 5, 0).valid());
            assert!(!image(&table(u32::MAX, 3, facts), n + 3, 1).valid());
            assert!(!image(&table(n, u32::MAX, facts), n + 3, 1).valid());
            assert!(!image(&table(n, 3, facts), u32::MAX, u32::MAX).valid());
            assert!(!image(&table(n, 3, core::ptr::null()), n + 3, 1).valid());
            // Without a span the families follow the native rows.
            let empty = PerryProgramTableV1::EMPTY;
            assert!(image(&empty, n, 4).valid());
            assert!(!image(&empty, n + 1, 0).valid());
            assert!(
                !PerryLayoutImageV1 {
                    program: core::ptr::null(),
                    ..PerryLayoutImageV1::RUNTIME
                }
                .valid()
            );
        }
    }

    #[test]
    fn word_encoding_and_receiver_admission() {
        for band in 0..3 {
            for kind in 0..4 {
                let w = LayoutWord::new(LayoutRow(17), band, kind).unwrap();
                assert_eq!(w.row(), LayoutRow(17));
                assert_eq!(w.band(), band);
                assert_eq!(w.kind(), kind);
                assert_eq!(
                    w.ordinary_row(9),
                    if band == 0 { Some(LayoutRow(7)) } else { None }
                );
                assert_eq!(w.flat_index(9), if band == 0 { Some(7) } else { None });
            }
        }
        for (row, band, kind, expected) in [
            (10, 0, 0, 0x80000000),
            (11, 0, 2, 0x88000001),
            (11, 0, 3, 0x8c000001),
            (11, 1, 1, 0x94000001),
            (0, 1, 3, 0x9ffffff6),
            (8, 1, 3, 0x9ffffffe),
            (9, 1, 3, 0x9fffffff),
            // The highest row this target's words can name.
            (
                TargetSplit::ROW_CAPACITY - 1,
                0,
                3,
                if cfg!(target_pointer_width = "32") {
                    0x8c00fff5
                } else {
                    0x8ffffff5
                },
            ),
        ] {
            assert_eq!(
                LayoutWord::new(LayoutRow(row), band, kind).unwrap().0,
                expected
            );
        }
        assert_eq!(LayoutWord(0xc0000000).ordinary_row(1), Some(LayoutRow(0)));
        assert_eq!(LayoutWord(0).ordinary_row(1), None);
        assert_eq!(
            LayoutWord(u32::MAX).ordinary_row(LAYOUT_ROW_LIMIT as usize),
            None
        );
        assert_eq!(LayoutWord::new(LayoutRow(LAYOUT_ROW_LIMIT), 0, 0), None);
        for row in 0..FUNCTION_FAMILY_ROWS {
            let w = LayoutWord(FUNCTION_LAYOUT_WORD + row);
            assert_eq!(w.row(), LayoutRow(row));
            assert!(is_function_family_word(w.0) && is_exotic_or_family_word(w.0));
            assert!(!is_ordinary_record_word(w.0) && !is_unshadowed_record_word(w.0));
            assert_eq!(w.flat_index(LAYOUT_ROW_LIMIT as usize), None);
        }
        let top = LayoutWord::new(LayoutRow(TargetSplit::ROW_CAPACITY - 1), 1, 3)
            .unwrap()
            .0;
        assert!(top < FUNCTION_LAYOUT_WORD && !is_exotic_or_family_word(top));
        assert!(top.wrapping_sub(LAYOUT_TAG) < LAYOUT_RECORD_SPAN);
        assert_eq!(LayoutWord::new(LayoutRow(0), 3, 0), None);
        assert_eq!(LayoutWord::new(LayoutRow(0), 0, 4), None);
    }
    #[test]
    fn catalog_is_sorted_and_image_is_bounded() {
        assert!(NATIVE_LAYOUT_DESCRIPTORS.windows(2).all(|w| w[0] < w[1]));
        assert_eq!(NATIVE_LAYOUT_ROWS, 157);
        assert!(unsafe { PerryLayoutImageV1::RUNTIME.valid() });
        for (i, name) in NATIVE_LAYOUT_DESCRIPTORS.iter().enumerate() {
            assert_eq!(
                native_layout_row(name).0,
                FUNCTION_FAMILY_ROWS + 2 + i as u32
            );
        }
    }

    #[test]
    fn image_bounds_admit_the_row_limit_and_32_bit_serials() {
        let empty = PerryProgramTableV1::EMPTY;
        let image = |program: &PerryProgramTableV1, static_rows| PerryLayoutImageV1 {
            static_rows,
            program,
            ..PerryLayoutImageV1::RUNTIME
        };
        unsafe {
            assert!(image(&empty, LAYOUT_ROW_LIMIT).valid());
            assert!(!image(&empty, LAYOUT_ROW_LIMIT + 1).valid());
            let span = |prototype_serial_end| PerryProgramTableV1 {
                lazy_first: NATIVE_LAYOUT_ROWS,
                lazy_count: 1,
                lazy_layouts: core::ptr::without_provenance(4096),
                prototype_serial_end,
                ..PerryProgramTableV1::EMPTY
            };
            assert!(image(&span(u32::MAX as u64), NATIVE_LAYOUT_ROWS + 1).valid());
            assert!(!image(&span(1 << 32), NATIVE_LAYOUT_ROWS + 1).valid());
        }
    }

    #[test]
    fn the_shadow_bit_toggles_without_touching_the_row_bits() {
        let word = LayoutWord::new(LayoutRow(17), LAYOUT_BAND_ORDINARY, LAYOUT_KIND_PLAIN).unwrap();
        let shadowed = word.shadowed();
        assert_eq!(shadowed.0, word.0 | LAYOUT_SHADOW_BIT);
        assert_eq!(shadowed.unshadowed(), word);
        assert_eq!((word.row_bits(), shadowed.row_bits()), (7, 7));
        assert_eq!(
            LayoutWord(FUNCTION_LAYOUT_WORD).row_bits(),
            TargetSplit::ROW_CAPACITY - FUNCTION_FAMILY_ROWS
        );
        assert!(is_unshadowed_record_word(word.0) && !is_unshadowed_record_word(shadowed.0));
        assert!(is_unshadowed_record_word(0) && is_unshadowed_record_word(LAYOUT_ORDINARY_END - 1));
        assert!(!is_unshadowed_record_word(LAYOUT_ORDINARY_END));
    }

    /// The word a split gives `row` at `generation` round-trips every field,
    /// whatever the split.
    fn split_round_trips<const G: u32>() {
        type S<const G: u32> = WordSplit<G>;
        for band in 0..3 {
            for kind in 0..4 {
                for row in [10, 11, 17, 1 << 14, S::<G>::ROW_CAPACITY - 1] {
                    for generation in [0, 1.min(S::<G>::GEN_MAX), S::<G>::GEN_MAX] {
                        let w = S::<G>::encode(LayoutRow(row), generation, band, kind).unwrap();
                        assert_eq!(S::<G>::row(w), LayoutRow(row));
                        assert_eq!(S::<G>::row_bits(w), row - LAYOUT_ROW_BIAS);
                        assert_eq!(S::<G>::generation(w), generation);
                        assert_eq!((w.band(), w.kind()), (band, kind));
                        // The shadow bit is no part of the occupant.
                        let shadowed = w.shadowed();
                        assert_eq!(S::<G>::row(shadowed), LayoutRow(row));
                        assert_eq!(S::<G>::generation(shadowed), generation);
                        assert!(S::<G>::same_generation(w, shadowed));
                        // The index mask keeps tag, band and row bits only.
                        assert_eq!(
                            (w.0 & S::<G>::INDEX_MASK).wrapping_sub(LAYOUT_TAG),
                            (band << LAYOUT_BAND_SHIFT) | (row - LAYOUT_ROW_BIAS)
                        );
                    }
                }
            }
        }
        // Capacity is checked, never masked.
        assert_eq!(
            S::<G>::encode(LayoutRow(S::<G>::ROW_CAPACITY), 0, 0, 0),
            None
        );
        assert_eq!(
            S::<G>::encode(LayoutRow(17), S::<G>::GEN_MAX + 1, 0, 0),
            None
        );
        assert_eq!(S::<G>::encode(LayoutRow(17), 0, 3, 0), None);
        assert_eq!(S::<G>::encode(LayoutRow(17), 0, 0, 4), None);
        // The function family keeps its words, and only its own generation.
        for row in 0..FUNCTION_FAMILY_ROWS {
            let w = S::<G>::encode(LayoutRow(row), 0, LAYOUT_BAND_DICTIONARY, LAYOUT_KIND_MIXED)
                .unwrap();
            assert_eq!(w.0, FUNCTION_LAYOUT_WORD + row);
            assert_eq!(S::<G>::row(w), LayoutRow(row));
            assert_eq!(S::<G>::generation(w), S::<G>::GEN_MAX);
            assert_eq!(
                S::<G>::encode(LayoutRow(row), 1, LAYOUT_BAND_DICTIONARY, LAYOUT_KIND_MIXED),
                None
            );
        }
        // No minted word is a family word: the highest row at the newest
        // generation stays ten values below the family's row bits, in every
        // band and kind.
        for band in 0..3 {
            for kind in 0..4 {
                let top = S::<G>::encode(
                    LayoutRow(S::<G>::ROW_CAPACITY - 1),
                    S::<G>::GEN_MAX,
                    band,
                    kind,
                )
                .unwrap();
                assert_eq!(
                    S::<G>::row_bits(top),
                    S::<G>::ROW_CAPACITY - 1 - LAYOUT_ROW_BIAS
                );
                assert!(!is_function_family_word(top.0) && !is_function_differs_word(top.0));
                assert_ne!(top.0, FUNCTION_DICTIONARY_LAYOUT_WORD);
            }
        }
        // A row's generations run out: the last one has no successor.
        let first = S::<G>::encode(LayoutRow(17), 0, 0, 0).unwrap();
        let last = S::<G>::encode(LayoutRow(17), S::<G>::GEN_MAX, 0, 0).unwrap();
        assert_eq!(S::<G>::next_generation(first), (G != 0).then_some(1));
        assert_eq!(S::<G>::next_generation(last), None);
    }

    #[test]
    fn the_generation_splits_the_row_field_for_every_width() {
        split_round_trips::<0>();
        split_round_trips::<4>();
        split_round_trips::<10>();
        assert_eq!(WordSplit::<0>::INDEX_MASK, 0xb3ff_ffff);
        assert_eq!(WordSplit::<10>::INDEX_MASK, 0xb000_ffff);
        assert_eq!(WordSplit::<10>::GEN_MASK, 0x03ff_0000);
        assert_eq!(WordSplit::<10>::ROW_CAPACITY, 1 << 16);
        assert_eq!(WordSplit::<0>::GEN_MASK, 0);
        assert_eq!(WordSplit::<0>::GEN_MAX, 0);
    }

    #[test]
    fn a_stale_generation_is_told_apart_from_its_successor_by_the_row_alone() {
        type S = WordSplit<10>;
        let old = S::encode(LayoutRow(40), 3, LAYOUT_BAND_ORDINARY, LAYOUT_KIND_PLAIN).unwrap();
        let new = S::encode(LayoutRow(40), 4, LAYOUT_BAND_ORDINARY, LAYOUT_KIND_PLAIN).unwrap();
        assert_ne!(old, new);
        assert_eq!(S::row(old), S::row(new));
        assert_eq!(S::row_bits(old), S::row_bits(new));
        assert!(!S::same_generation(old, new));
        assert_eq!(S::next_generation(old), Some(4));
        // Both name the same flat index: the unchecked receiver read cannot
        // tell them apart, the checked readers compare the generation.
        assert_eq!(
            (old.0 & S::INDEX_MASK).wrapping_sub(LAYOUT_TAG),
            (new.0 & S::INDEX_MASK).wrapping_sub(LAYOUT_TAG)
        );
    }

    #[test]
    fn this_targets_words_follow_its_split() {
        assert_eq!(TargetSplit::GEN_MASK, LAYOUT_GEN_MASK);
        assert_eq!(TargetSplit::ROW_BITS_MASK, LAYOUT_ROW_BITS_MASK);
        assert_eq!(TargetSplit::INDEX_MASK, LAYOUT_PROBE_INDEX_MASK);
        assert_eq!(LAYOUT_ROW_BITS + LAYOUT_GEN_BITS, 26);
        let w = LayoutWord::new(LayoutRow(17), LAYOUT_BAND_ORDINARY, LAYOUT_KIND_PLAIN).unwrap();
        assert_eq!(w.generation(), 0);
        assert_eq!(
            LayoutWord::with_generation(LayoutRow(17), 0, LAYOUT_BAND_ORDINARY, LAYOUT_KIND_PLAIN),
            Some(w)
        );
        assert_eq!(
            LayoutWord::with_generation(LayoutRow(17), 1, LAYOUT_BAND_ORDINARY, LAYOUT_KIND_PLAIN)
                .is_some(),
            LAYOUT_GEN_BITS != 0
        );
    }

    #[test]
    fn receiver_admission_excludes_its_bound() {
        let word = LayoutWord::new(LayoutRow(17), LAYOUT_BAND_ORDINARY, LAYOUT_KIND_PLAIN).unwrap();
        assert_eq!((word.flat_index(7), word.flat_index(8)), (None, Some(7)));
        assert_eq!(
            (word.ordinary_row(7), word.ordinary_row(8)),
            (None, Some(LayoutRow(7)))
        );
    }

    #[test]
    fn each_family_word_has_its_own_may_differ_word() {
        for row in 0..FUNCTION_FAMILY_ROWS {
            let family = FUNCTION_LAYOUT_WORD + row;
            let differs = function_differs_word(family);
            assert_eq!(differs, FUNCTION_DIFFERS_LAYOUT_WORD + row);
            assert!(is_function_differs_word(differs) && !is_function_differs_word(family));
            assert_eq!(
                LayoutWord(differs).row_bits(),
                LayoutWord(family).row_bits()
            );
        }
        assert!(!is_function_differs_word(LAYOUT_EXOTIC_END));
    }

    #[test]
    fn intrinsic_function_words_name_their_family_and_row_4_is_the_dictionary() {
        for index in 0..FUNCTION_FAMILY_ROWS {
            let expected = if index == 4 {
                FUNCTION_DICTIONARY_LAYOUT_WORD
            } else {
                FUNCTION_LAYOUT_WORD + index
            };
            assert_eq!(intrinsic_function_layout_word(index), expected);
        }
    }

    #[test]
    #[should_panic]
    fn an_intrinsic_function_word_past_the_family_rows_is_refused() {
        intrinsic_function_layout_word(FUNCTION_FAMILY_ROWS);
    }

    #[test]
    fn realm_member_slots_follow_the_declared_bags() {
        assert_eq!(
            realm_constructor_member_slot("prototype"),
            Some(CONSTRUCTOR_BAG_PROTOTYPE_SLOT)
        );
        assert_eq!(realm_constructor_member_slot("length"), None);
        for (key, slot) in [
            ("hasOwnProperty", OBJECT_PROTO_HAS_OWN_SLOT),
            ("apply", FUNCTION_PROTO_APPLY_SLOT),
            ("bind", FUNCTION_PROTO_BIND_SLOT),
            ("call", FUNCTION_PROTO_CALL_SLOT),
        ] {
            assert_eq!(realm_own_member_slot(key), Some(slot));
        }
        assert_eq!(realm_own_member_slot("toString"), None);
    }
}

/// OC3 001: static prototype birth word occupies the old declaration padding.
/// Nonzero exactly when birth_shape is nonzero; neither field proves publication.
pub const CLASS_DECL_BIRTH_LAYOUT_WORD_OFFSET_LP64: usize = 20;
pub const CLASS_DECL_BIRTH_LAYOUT_WORD_OFFSET_ILP32: usize = 16;
#[repr(C)]
pub struct PerryClassDeclarationPrefixV1 {
    pub members: *const core::ffi::c_void,
    pub member_count: u32,
    pub birth_shape: u32,
    pub flags: u32,
    pub birth_layout_word: u32,
}
const _: () = {
    assert!(
        core::mem::offset_of!(PerryClassDeclarationPrefixV1, birth_layout_word)
            == if cfg!(target_pointer_width = "64") {
                CLASS_DECL_BIRTH_LAYOUT_WORD_OFFSET_LP64
            } else {
                CLASS_DECL_BIRTH_LAYOUT_WORD_OFFSET_ILP32
            }
    );
};

/// `ClassMemberDecl::flags` (codegen's `{ ptr, ptr, ptr, i32, i32, i32, i8, i8,
/// i16 }`, the second `i8`): the member's name bytes are valid UTF-8. The
/// emitter sets it when it has proven the bytes (codegen: the emitted name has
/// no lone surrogate; a native class: a Rust `&'static str`), and registration
/// reads the name without validating it. Clear, the name is validated, and one
/// that is not UTF-8 (a WTF-8 name) names no member.
pub const CLASS_MEMBER_NAME_UTF8: u8 = 4;
/// `ClassMemberDecl.flags`: the member is keyed by a symbol the compiler knows
/// (a well-known symbol or `Symbol.for("lit")`); the name bytes are that
/// symbol's spelling (`@@__perry_wk_<name>` or a registry key without that
/// prefix), never a string key.
pub const CLASS_MEMBER_NAME_SYMBOL: u8 = 8;
/// `ClassMemberDecl.flags`: an accessor half of a class evaluated more than
/// once whose body reads its own evaluation (a captured variable, a private
/// name, `super`), so it is called through its function object.
pub const CLASS_MEMBER_AT_HOME: u8 = 16;
/// `ClassMemberDecl.flags`: the body reads the class's captured variables from
/// hidden fields of its receiver.
pub const CLASS_MEMBER_READS_CAPTURES: u8 = 32;
/// `ClassDeclaration.flags`: the methods read the class's captured variables
/// from hidden fields of the instance.
pub const CLASS_DECL_INSTANCE_CAPTURES: u32 = 128;
/// `ClassDeclaration.flags`: the class has a default derived constructor and
/// no instance element (field, private method or accessor, captured variable),
/// so constructing it runs only its superclass.
pub const CLASS_DECL_ONLY_SUPER: u32 = 256;
/// `ClassDeclaration.flags`, bits 16 to 23: the inline slots an instance of a
/// class with private or computed-key fields needs, whoever allocates it.
/// Compiled code reads such a field at its slot in the object. 0: no such
/// field in the class or its ancestors.
pub const CLASS_DECL_INLINE_WIDTH_SHIFT: u32 = 16;
/// The largest width those bits hold.
pub const CLASS_DECL_INLINE_WIDTH_MAX: u32 = 0xFF;

/// Explicit dynamic mints: all returns and finalizer carriers are LayoutWords.
pub mod dynamic_layout_ffi {
    unsafe extern "C" {
        pub fn js_object_layout_for_keys(keys: u64, count: u32) -> u32;
        pub fn js_object_layout_for_class_keys(
            keys: u64,
            count: u32,
            class_id: u32,
            rep: u64,
        ) -> u32;
        pub fn js_object_layout_for_class_keys_live(
            keys: u64,
            count: u32,
            live: u32,
            class_id: u32,
            rep: u64,
        ) -> u32;
    }
}

/// A layout's prototype identity. Runtime-created prototypes leave the image
/// pointer null; image families name their immutable template address directly.
/// The pointer is raw so Mach-O can carry it in an ordinary chained fixup.
#[repr(C)]
pub struct PerryProtoFamily {
    pub serial: u64,
    pub image_prototype: *const u8,
}

const _: () = {
    assert!(core::mem::offset_of!(PerryProtoFamily, serial) == 0);
    assert!(core::mem::offset_of!(PerryProtoFamily, image_prototype) == 8);
    assert!(core::mem::size_of::<PerryProtoFamily>() == 16);
};
