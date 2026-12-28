//! The agent's atom table is born holding the program's names.
//!
//! Codegen bakes an image string in as THE key of its spelling wherever a key
//! is named statically: layout descriptor key lists, static seeds, literal
//! handles. That is sound only if the image string is this agent's atom of
//! its spelling, whatever ran first. A host that links a staticlib runs
//! before the module and creates property names of its own (a DOM binding
//! defines `id`, `title`, ...): were the table empty then, the host's heap
//! string would become the atom and the program's image a second key for the
//! same name. So the table never exists without the program's names: they
//! are its first entries, at the first touch, before any caller can add one.

use super::*;

impl AtomTable {
    /// The agent's table: the program's names, then published in the agent's
    /// directory. Fills its own slots (Rust heap only, no GC allocation, no
    /// re-entry into `ATOMS`, which is being initialised by this call).
    pub(super) fn born() -> Self {
        let mut table = Self::new();
        // On wasm start-up lists the runtime's atoms (`object_value_doors`)
        // late: the static seed fills the table there ([`agent_atoms_born`]).
        #[cfg(not(target_family = "wasm"))]
        // SAFETY: every string seeded is an immutable, immortal image string.
        unsafe {
            match program_atom_image() {
                Some(image) => table.seed_from_image(image, &IMAGE_SLOTS_CLAIMED),
                None => table.seed_program_names(),
            }
        };
        crate::object::shapes::publish_agent_atoms(table.probe_addr());
        table
    }

    /// The runtime's one-character strings, the atoms section (the
    /// runtime's own image strings and the program's key atoms), then the
    /// key records: one per short image string codegen emitted (the
    /// program's literals, realm values and layout keys). The first image of
    /// a spelling is its atom; the linker folds equal images under one symbol
    /// anyway.
    pub(super) unsafe fn seed_program_names(&mut self) {
        use crate::object::layout_desc::{atom_bytes, image_atoms};
        use crate::object::runtime_layouts::{PERRY_ASCII_CHARS, atom_hash};
        let keys = key_records();
        self.reserve(PERRY_ASCII_CHARS.0.len() + image_atoms().count() + keys.len());
        for (byte, &string) in PERRY_ASCII_CHARS.0.iter().enumerate() {
            let text = [byte as u8];
            self.seed_if_absent(&text, atom_hash(&text), string);
        }
        self.seed_empty_string();
        for atom in image_atoms() {
            if let Some(bytes) = atom_bytes(atom)
                && !bytes.is_empty()
                && bytes.len() <= INTERN_MAX_BYTE_LEN as usize
            {
                self.seed_if_absent(bytes, (*atom).hash, (*atom).string);
            }
        }
        // Codegen writes a key record only for a string of 1..=64 bytes
        // (`string_pool/image.rs`); zero words are the sentinel, COFF's
        // markers and padding.
        for &string in keys.iter().filter(|s| !s.is_null()) {
            let bytes =
                std::slice::from_raw_parts(string_data(string), (*string).byte_len as usize);
            self.seed_if_absent(bytes, property_atom_hash(string), string);
        }
    }

    /// R-SEED-IMAGE P2: the same names, with the program's key atoms taken
    /// from the driver's image. The table is empty and the one-character
    /// strings and the image's spellings are all distinct, so they are placed
    /// without a probe. The key records are walked only when the section
    /// holds a record the image does not cover: every program object is in
    /// the link, so a section of exactly `key_records` records is the image's
    /// own.
    ///
    /// SEEDLINK S1: the first agent (`claimed` was clear) takes the driver's
    /// slot array (zero-initialised by the loader) as its table's storage and
    /// writes the one-character strings and the entries at the slots the
    /// driver placed them in (`slot_of`): nothing is zero-filled, hashed or
    /// probed. Every other agent places them into a table of its own.
    ///
    /// R-ATOM-PLACED: the runtime's own atoms are the image's too: rows
    /// naming their records, written at their slots after the entries (a
    /// worker places them like the entries). When the image says its rows
    /// are complete, birth walks no atoms section; otherwise it seeds the
    /// section's records after them as before.
    pub(super) unsafe fn seed_from_image(
        &mut self,
        image: &crate::codegen_abi::PerryAtomImageV5,
        claimed: &std::sync::atomic::AtomicBool,
    ) {
        use crate::object::layout_desc::{StaticAtom, atom_bytes, image_atoms};
        use crate::object::runtime_layouts::{PERRY_ASCII_CHARS, atom_hash};
        let keys = key_records();
        let runtime = image.runtime_atoms();
        let complete = image.runtime_complete != 0;
        if let Some(slots) = claim_image_slots(image, claimed) {
            // The runtime atoms seeded below normally fit (the capacity bounds
            // them); a table that does not fit grows to the heap on the way.
            let slot_of = std::slice::from_raw_parts(
                image.slot_of,
                PERRY_ASCII_CHARS.0.len() + image.count as usize + runtime.len(),
            );
            let (ascii_slots, rest) = slot_of.split_at(PERRY_ASCII_CHARS.0.len());
            let (entry_slots, runtime_slots) = rest.split_at(image.count as usize);
            for ((byte, &string), &slot) in PERRY_ASCII_CHARS.0.iter().enumerate().zip(ascii_slots)
            {
                // GC_STORE_AUDIT(ROOT): as `place_new`: an immutable, non-moving image string; no GC allocation.
                slots[slot as usize] = AtomEntry::new(atom_hash(&[byte as u8]), string);
            }
            for (entry, &slot) in image.entries().iter().zip(entry_slots) {
                // GC_STORE_AUDIT(ROOT): as `place_new`: an immutable, non-moving image string; no GC allocation.
                slots[slot as usize] = AtomEntry::new(entry.hash, entry.string.cast());
            }
            for (&record, &slot) in runtime.iter().zip(runtime_slots) {
                let record = record.cast::<StaticAtom>();
                debug_assert!(atom_bytes(record).is_some_and(|b| b.len() > 1));
                // GC_STORE_AUDIT(ROOT): as `place_new`: an immutable, non-moving image string; no GC allocation.
                slots[slot as usize] = AtomEntry::new((*record).hash, (*record).string);
            }
            self.slots = AtomSlots::Image(slots);
            self.len = slot_of.len();
            self.sync_probe();
        } else {
            let walked = if complete {
                0
            } else {
                image_atoms().count() + keys.len()
            };
            self.reserve(PERRY_ASCII_CHARS.0.len() + image.count as usize + runtime.len() + walked);
            for (byte, &string) in PERRY_ASCII_CHARS.0.iter().enumerate() {
                self.place_new(atom_hash(&[byte as u8]), string);
            }
            for entry in image.entries() {
                self.place_new(entry.hash, entry.string.cast());
            }
            for &record in runtime {
                let record = record.cast::<StaticAtom>();
                debug_assert!(atom_bytes(record).is_some_and(|b| b.len() > 1));
                self.place_new((*record).hash, (*record).string);
            }
        }
        if !complete {
            for atom in image_atoms() {
                if let Some(bytes) = atom_bytes(atom)
                    && !bytes.is_empty()
                    && bytes.len() <= INTERN_MAX_BYTE_LEN as usize
                {
                    self.seed_if_absent(bytes, (*atom).hash, (*atom).string);
                }
            }
        }
        // A section of the records the driver counted plus its null words
        // is the image's own (every record it saw is kept); any other length
        // is counted as before.
        if keys.len() != image.key_records as usize + crate::codegen_abi::KEY_SECTION_NULL_WORDS
            && keys.iter().filter(|s| !s.is_null()).count() != image.key_records as usize
        {
            for &string in keys.iter().filter(|s| !s.is_null()) {
                let bytes =
                    std::slice::from_raw_parts(string_data(string), (*string).byte_len as usize);
                self.seed_if_absent(bytes, property_atom_hash(string), string);
            }
        }
        // The image's names are 1..=64 bytes: the empty text is absent and
        // placed without a probe.
        self.insert(
            crate::object::runtime_layouts::atom_hash(&[]),
            crate::object::runtime_layouts::empty_string_atom(),
        );
        if image.verify != 0 {
            self.verify_against_computed();
        }
    }

    /// The empty text's atom: the runtime's `""` image, which the program
    /// literal `""` folds with. Codegen writes no key record for a 0-byte
    /// string and the driver's image does not place one, so both birth paths
    /// add it (the image path without a probe). Without it the first computed `""` key minted a heap
    /// atom while the literal `""` (an image, taken as its own atom) named a
    /// second key for the same text.
    unsafe fn seed_empty_string(&mut self) {
        use crate::object::runtime_layouts::{atom_hash, empty_string_atom};
        self.seed_if_absent(&[], atom_hash(&[]), empty_string_atom());
    }

    /// A name the caller proved absent from the table (born empty, distinct
    /// spellings): its slot, without a probe.
    fn place_new(&mut self, hash: u64, atom: *const StringHeader) {
        // GC_STORE_AUDIT(ROOT): as `seed_if_absent`: an immutable, non-moving image string; no GC allocation.
        self.place(AtomEntry::new(hash, atom));
        self.len += 1;
    }

    /// The image birth's table holds the same atoms as the table the sections
    /// compute: the same count, and every spelling names the same string under
    /// the same hash in both. Slots may differ (placement order).
    pub(super) unsafe fn same_atoms_as(&self, other: &Self) -> Result<(), AtomsDiffer<'_>> {
        if self.len != other.len {
            return Err(AtomsDiffer::Count {
                image: self.len,
                computed: other.len,
            });
        }
        for entry in other.slots.iter().filter(|e| e.string_ptr != 0) {
            let string = entry.string_ptr as *const StringHeader;
            let bytes =
                std::slice::from_raw_parts(string_data(string), (*string).byte_len as usize);
            // The lookup compares the stored hash before the bytes, so a hit
            // is the same spelling under the same hash.
            let found = self.lookup(bytes, entry.hash);
            if found != Some(string) {
                return Err(AtomsDiffer::Atom {
                    bytes,
                    hash: entry.hash,
                    image: found,
                    computed: string,
                });
            }
        }
        Ok(())
    }

    #[cold]
    #[inline(never)]
    unsafe fn verify_against_computed(&self) {
        let mut computed = Self::new();
        computed.seed_program_names();
        // Through `raw_stderr`, not `eprintln!`: the atom table's first touch
        // runs this under GC-leaf helpers (a layout probe's `derive`).
        if let Err(difference) = self.same_atoms_as(&computed) {
            let mut line = crate::raw_stderr::Line::new();
            line.str("Perry internal error: the atom image differs from the sections: ");
            difference.report(&mut line);
            line.emit();
            std::process::abort();
        }
        crate::raw_stderr::Line::new()
            .str("perry-seed-image: atoms verified (")
            .dec(self.len as u64)
            .str(" atoms, ")
            .dec(self.slots.len() as u64)
            .str(" slots, ")
            .str(if self.slots.is_image() {
                "image"
            } else {
                "heap"
            })
            .str(" storage)")
            .emit();
    }
}

/// The first way an image birth's atom table differs from the computed one
/// ([`AtomTable::same_atoms_as`]).
#[derive(Debug)]
pub(super) enum AtomsDiffer<'a> {
    Count {
        image: usize,
        computed: usize,
    },
    Atom {
        bytes: &'a [u8],
        hash: u64,
        image: Option<*const StringHeader>,
        computed: *const StringHeader,
    },
}

impl AtomsDiffer<'_> {
    /// The difference onto a diagnostic line that formats nothing through
    /// `core::fmt`.
    fn report(&self, line: &mut crate::raw_stderr::Line) {
        match *self {
            AtomsDiffer::Count { image, computed } => {
                line.str("atom count ")
                    .dec(image as u64)
                    .str(" != computed ")
                    .dec(computed as u64);
            }
            AtomsDiffer::Atom {
                bytes,
                hash,
                image,
                computed,
            } => {
                line.str("atom \"")
                    .str(std::str::from_utf8(bytes).unwrap_or("<not UTF-8>"))
                    .str("\" (hash ")
                    .hex(hash)
                    .str("): image ");
                match image {
                    Some(p) => line.hex(p as u64),
                    None => line.str("none"),
                };
                line.str(", computed ").hex(computed as u64);
            }
        }
    }
}

/// Set by the agent that took the image's slot array: one owner, ever, the
/// primary agent (`claim_image_slots`). A worker (or any later agent) places the image's entries into its own table.
static IMAGE_SLOTS_CLAIMED: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// The image's slot array, if it has one, its rows have this runtime's entry
/// layout and `claimed` was clear (it is set now). The driver lays the rows
/// out as the runtime archive it read says (`slot_bytes`, `slot_align`; the
/// external-gc entry also carries its program-root tag): an image laid out
/// for another archive's entry is placed into a table of its own. Only the
/// claiming agent ever reads or writes the array afterwards.
fn claim_image_slots(
    image: &crate::codegen_abi::PerryAtomImageV5,
    claimed: &std::sync::atomic::AtomicBool,
) -> Option<&'static mut [AtomEntry]> {
    if image.slots.is_null()
        || image.slot_of.is_null()
        || !(image.slot_count as usize).is_power_of_two()
        || [image.slot_bytes, image.slot_align] != ATOM_ENTRY_LAYOUT
        || !image.slots.cast::<AtomEntry>().is_aligned()
        // Only the primary agent places its table in the image: a worker
        // (any agent but the primary, whoever creates it and whenever it is
        // born) always copies, so the array never holds a second heap's atoms.
        // The check is by agent, not by thread: no cheap id of the thread
        // that owns the primary heap exists to assert on (the primary is
        // implicit, `CURRENT_AGENT` unset, and a pump thread resolves to it
        // too; native_handle MAIN_THREAD_ID is first-caller-wins). `claimed`
        // keeps the claim to one agent birth whichever thread runs it.
        || crate::agent::current_agent() != crate::agent::PRIMARY_AGENT
    {
        return None;
    }
    if claimed.swap(true, std::sync::atomic::Ordering::AcqRel) {
        return None;
    }
    // SAFETY: the driver's writable, zeroed `perry_atom_slots` array of
    // `slot_count` rows in `AtomEntry`'s layout (checked above; a zeroed
    // entry is an empty slot); claimed exactly once.
    Some(unsafe {
        std::slice::from_raw_parts_mut(image.slots.cast::<AtomEntry>(), image.slot_count as usize)
    })
}

/// The program's atom image: the driver's seed unit defines it, a runtime
/// without a program (or an image compiled before it) has this empty one.
#[cfg(not(target_family = "wasm"))]
#[used(linker)]
#[linkage = "weak"]
#[unsafe(export_name = "perry_program_atom_image")]
static PROGRAM_ATOM_IMAGE: crate::codegen_abi::PerryAtomImageV5 =
    crate::codegen_abi::PerryAtomImageV5::EMPTY;

/// The image birth takes, if the program has one. Read through the address
/// (the definition is weak: the program's replaces it at link time).
#[cfg(not(target_family = "wasm"))]
fn program_atom_image() -> Option<&'static crate::codegen_abi::PerryAtomImageV5> {
    let image = std::hint::black_box(std::ptr::addr_of!(PROGRAM_ATOM_IMAGE));
    // SAFETY: the linker's definition of the symbol: an immutable image.
    let image = unsafe { &*image };
    (image.key_records != 0).then_some(image)
}

/// R-COLOUR-CONST: the program's colouring as the driver decided it, when
/// its atom image carries one (`layout_probe::seed_colours` takes it), and
/// whether the image asks birth to check it against the computed one.
pub(crate) fn program_colour_image()
-> Option<(&'static crate::codegen_abi::PerryColourImageV1, bool)> {
    #[cfg(not(target_family = "wasm"))]
    {
        let image = program_atom_image()?;
        // SAFETY: null or the driver's immutable `@perry_colour_image`.
        unsafe { image.colours.as_ref() }.map(|colours| (colours, image.verify != 0))
    }
    #[cfg(target_family = "wasm")]
    {
        None
    }
}

/// The `perry_keys` section: one pointer per key-capable image string.
fn key_records() -> &'static [*const StringHeader] {
    let (start, end) = key_bounds();
    let count = end.saturating_sub(start) / std::mem::size_of::<usize>();
    // SAFETY: the linker-defined bounds of an immutable, pointer-aligned
    // section of pointer-sized records.
    unsafe { std::slice::from_raw_parts(start as *const *const StringHeader, count) }
}

/// Always create the section (a program without literals, Rust tests).
/// COFF keeps read-only and writable inputs apart even under one name: the
/// storage matches the emitted records (`layout_desc::atom_storage`).
#[cfg(not(target_os = "windows"))]
#[used(linker)]
#[cfg_attr(target_vendor = "apple", unsafe(link_section = "__DATA,__perry_keys"))]
#[cfg_attr(not(target_vendor = "apple"), unsafe(link_section = "perry_keys"))]
static mut KEY_SECTION_SENTINEL: usize = 0;
#[cfg(target_os = "windows")]
#[used(linker)]
#[unsafe(link_section = ".perrykey$a")]
static KEY_START: usize = 0;
#[cfg(target_os = "windows")]
#[used(linker)]
#[unsafe(link_section = ".perrykey$z")]
static KEY_END: usize = 0;

/// (start, end) of the `perry_keys` section.
fn key_bounds() -> (usize, usize) {
    #[cfg(target_os = "windows")]
    {
        (
            std::ptr::addr_of!(KEY_START) as usize,
            std::ptr::addr_of!(KEY_END) as usize,
        )
    }
    #[cfg(target_vendor = "apple")]
    {
        std::hint::black_box(std::ptr::addr_of!(KEY_SECTION_SENTINEL) as usize);
        unsafe extern "C" {
            #[link_name = "\u{1}section$start$__DATA$__perry_keys"]
            static START: u8;
            #[link_name = "\u{1}section$end$__DATA$__perry_keys"]
            static END: u8;
        }
        (
            std::ptr::addr_of!(START) as usize,
            std::ptr::addr_of!(END) as usize,
        )
    }
    #[cfg(not(any(target_vendor = "apple", target_os = "windows")))]
    {
        std::hint::black_box(std::ptr::addr_of!(KEY_SECTION_SENTINEL) as usize);
        unsafe extern "C" {
            static __start_perry_keys: u8;
            static __stop_perry_keys: u8;
        }
        (
            std::ptr::addr_of!(__start_perry_keys) as usize,
            std::ptr::addr_of!(__stop_perry_keys) as usize,
        )
    }
}

/// Give this agent its atom table now, holding the program's names: born
/// with them, or on wasm filled here (the static seed runs after start-up
/// lists the runtime's atoms and before any program code).
pub(crate) fn agent_atoms_born() {
    let _ = ATOMS.try_with(|_table| {
        #[cfg(target_family = "wasm")]
        // SAFETY: every string seeded is an immutable, immortal image string.
        unsafe {
            (*_table.get()).seed_program_names()
        };
    });
}

#[cfg(all(test, not(target_family = "wasm")))]
mod tests {
    use super::*;
    use crate::gc::GcHeader;

    /// A program literal image as codegen emits it (`string_pool/image.rs`),
    /// with its key record and no atoms-section record.
    #[repr(C)]
    struct Literal {
        gc: GcHeader,
        string: StringHeader,
        bytes: [u8; 16],
        hash: u64,
    }

    const TEXT: &[u8; 15] = b"mem2-host-first";

    #[used]
    #[cfg_attr(
        target_vendor = "apple",
        unsafe(link_section = "__TEXT,__perry_strings")
    )]
    #[cfg_attr(target_os = "windows", unsafe(link_section = ".perrystr$m"))]
    #[cfg_attr(
        not(any(target_vendor = "apple", target_os = "windows")),
        unsafe(link_section = "perry_strings")
    )]
    static LITERAL: Literal = Literal {
        gc: GcHeader {
            obj_type: crate::gc::GC_TYPE_STRING,
            gc_flags: crate::value::addr_class::realm::IMAGE_CELL_FLAGS
                | crate::gc::GC_FLAG_INTERNED,
            _reserved: STRING_IMAGE_MARKER,
            size: image_string_gc_size(15) as u32,
        },
        string: StringHeader {
            utf16_len: 15,
            byte_len: 15,
            capacity: 15,
            refcount: 0,
            flags: 4 | IMAGE_ATOM_FLAGS,
        },
        bytes: *b"mem2-host-first\0",
        hash: crate::object::runtime_layouts::atom_hash(TEXT),
    };

    /// The literal's key record (`string_pool/image.rs` `key_record`); the
    /// pointer is read through the `perry_keys` section, never by name.
    #[allow(dead_code)]
    struct KeyRecord(*const StringHeader);
    // SAFETY: an immutable pointer to an immutable image string.
    unsafe impl Sync for KeyRecord {}
    #[used]
    #[cfg_attr(target_vendor = "apple", unsafe(link_section = "__DATA,__perry_keys"))]
    #[cfg_attr(target_os = "windows", unsafe(link_section = ".perrykey$m"))]
    #[cfg_attr(
        not(any(target_vendor = "apple", target_os = "windows")),
        unsafe(link_section = "perry_keys")
    )]
    static KEY: KeyRecord = KeyRecord(&LITERAL.string);

    /// A host installs its heap on an agent whose table was born holding the
    /// program's names, and a host reset gives the table back its birth
    /// vocabulary: the image string stays THE atom of its spelling, and only
    /// names the host added are dropped.
    #[cfg(feature = "external-gc")]
    #[test]
    fn host_install_and_reset_keep_the_image_vocabulary() {
        std::thread::spawn(|| unsafe {
            let image = &LITERAL.string as *const StringHeader;
            let hash = crate::object::runtime_layouts::atom_hash(TEXT);
            assert!(native_program_atom_directory_is_empty());
            let bytes = b"mem2-host-only-key";
            js_string_pool_atom(
                bytes.as_ptr(),
                bytes.len() as u32,
                crate::object::runtime_layouts::atom_hash(bytes),
                0,
            );
            assert!(!native_program_atom_directory_is_empty());
            reset_native_program_atom_directory();
            assert!(native_program_atom_directory_is_empty());
            assert_eq!(atom_lookup(TEXT, hash), Some(image));
            assert_eq!(
                atom_lookup(bytes, crate::object::runtime_layouts::atom_hash(bytes)),
                None
            );
            let host = crate::string::js_string_from_bytes(TEXT.as_ptr(), 15);
            assert_eq!(property_atom(host), image);
        })
        .join()
        .unwrap();
    }

    /// The driver's image of this binary's key records (`static_seeds.rs`
    /// with `stubs::atom_image_ll`): one entry per spelling longer than one
    /// byte, its image string and stored hash; `key_records` = `covered`.
    /// `runtime_bound` Some(n): with the driver's slot array for n runtime
    /// atoms (`codegen_abi::atom_slot_capacity`, `atom_slot_indices`): zeroed
    /// storage in this runtime's entry layout and the slot of each row.
    fn image_of_key_records(
        covered: usize,
        runtime_bound: Option<usize>,
    ) -> &'static crate::codegen_abi::PerryAtomImageV5 {
        image_laid_out(covered, runtime_bound, ATOM_ENTRY_LAYOUT, RuntimeRows::None)
    }

    /// The runtime atom rows of a test image (R-ATOM-PLACED).
    #[derive(Clone, Copy, PartialEq)]
    enum RuntimeRows {
        /// None: birth walks the atoms section.
        None,
        /// The driver's: every string record's spelling beyond the one-byte
        /// ones and the entries, its first record, complete.
        All,
        /// Sabotage: `All` without its last row, still marked complete.
        AllButOne,
    }

    /// The rows the driver names for this binary: the first `perry_atoms`
    /// string record of each spelling (the definition the linker keeps for
    /// its name) the one-character strings and `entries` do not hold.
    fn runtime_rows_of(entries: &std::collections::BTreeSet<&[u8]>) -> Vec<(u64, u64)> {
        let mut seen = std::collections::BTreeSet::new();
        let mut rows = Vec::new();
        for atom in crate::object::layout_desc::image_atoms() {
            // SAFETY: a record of the linked atoms section.
            let Some(bytes) = (unsafe { crate::object::layout_desc::atom_bytes(atom) }) else {
                continue;
            };
            if bytes.len() > 1
                && bytes.len() <= INTERN_MAX_BYTE_LEN as usize
                && !entries.contains(bytes)
                && seen.insert(bytes)
            {
                rows.push((unsafe { (*atom).hash }, atom as u64));
            }
        }
        rows
    }

    /// An image with the driver's runtime rows ([`RuntimeRows`]) and a slot
    /// array sized for exactly them.
    fn image_with_runtime_rows(rows: RuntimeRows) -> &'static crate::codegen_abi::PerryAtomImageV5 {
        let records = key_records().iter().filter(|s| !s.is_null()).count();
        image_laid_out(records, Some(0), ATOM_ENTRY_LAYOUT, rows)
    }

    /// The row layout of the other build's entry: the plain `{hash, string}`
    /// pair, or that pair with external-gc's program-root tag. An image laid
    /// out against the other build's archive.
    fn other_build_layout() -> [u32; 2] {
        let pair = std::mem::size_of::<crate::codegen_abi::PerryAtomImageEntryV1>() as u32;
        let size = if ATOM_ENTRY_LAYOUT[0] == pair {
            pair + ATOM_ENTRY_LAYOUT[1]
        } else {
            pair
        };
        assert_ne!(size, ATOM_ENTRY_LAYOUT[0]);
        [size, ATOM_ENTRY_LAYOUT[1]]
    }

    /// [`image_of_key_records`] with its slot rows laid out in `layout`
    /// (size, alignment), as the driver lays them for the archive it read.
    fn image_laid_out(
        covered: usize,
        runtime_bound: Option<usize>,
        layout: [u32; 2],
        runtime_rows: RuntimeRows,
    ) -> &'static crate::codegen_abi::PerryAtomImageV5 {
        let mut seen = std::collections::BTreeSet::new();
        let mut entries = Vec::new();
        let mut records = 0usize;
        for &string in key_records().iter().filter(|s| !s.is_null()) {
            records += 1;
            // SAFETY: a key record names an immutable image string.
            let bytes = unsafe {
                std::slice::from_raw_parts(string_data(string), (*string).byte_len as usize)
            };
            if bytes.len() > 1 && seen.insert(bytes) {
                entries.push((unsafe { property_atom_hash(string) }, string as u64));
            }
        }
        assert!(records >= 1, "the test binary holds key records");
        let mut rows = match runtime_rows {
            RuntimeRows::None => Vec::new(),
            RuntimeRows::All | RuntimeRows::AllButOne => runtime_rows_of(&seen),
        };
        if runtime_rows == RuntimeRows::AllButOne {
            rows.pop().expect("the test binary holds runtime atoms");
        }
        // Word 7: the colour image pointer (null: the agent computes it).
        const HEADER: usize = 8;
        let mut words = vec![0u64; HEADER + 2 * entries.len()];
        words[0] = entries.len() as u64 | ((covered.min(records) as u64) << 32);
        words[3] = rows.len() as u64 | (u64::from(runtime_rows != RuntimeRows::None) << 32);
        if let Some(bound) = runtime_bound {
            use crate::object::runtime_layouts::{PERRY_ASCII_CHARS, atom_hash};
            let hashes = (0..PERRY_ASCII_CHARS.0.len())
                .map(|b| atom_hash(&[b as u8]))
                .chain(entries.iter().map(|&(hash, _)| hash))
                .chain(rows.iter().map(|&(hash, _)| hash));
            let capacity = crate::codegen_abi::atom_slot_capacity(
                PERRY_ASCII_CHARS.0.len() + entries.len() + bound.max(rows.len()),
            );
            let slot_of = crate::codegen_abi::atom_slot_indices(hashes, capacity);
            assert_eq!(layout[0] % 8, 0, "rows of whole words");
            let slots = vec![0u64; capacity * layout[0] as usize / 8];
            words[1] = (capacity as u64) << 32;
            words[2] = u64::from(layout[0]) | (u64::from(layout[1]) << 32);
            words[4] = Box::leak(slots.into_boxed_slice()).as_mut_ptr() as u64;
            words[5] = Box::leak(slot_of.into_boxed_slice()).as_ptr() as u64;
        }
        if !rows.is_empty() {
            let records: Vec<u64> = rows.iter().map(|&(_, record)| record).collect();
            words[6] = Box::leak(records.into_boxed_slice()).as_ptr() as u64;
        }
        for (i, (hash, string)) in entries.into_iter().enumerate() {
            words[HEADER + 2 * i] = hash;
            words[HEADER + 1 + 2 * i] = string;
        }
        let words: &'static [u64] = Box::leak(words.into_boxed_slice());
        // SAFETY: a header of eight u32, the slot, slot-index, runtime row and
        // colour pointers, then `count` {u64, ptr} entries.
        unsafe { &*(words.as_ptr() as *const crate::codegen_abi::PerryAtomImageV5) }
    }

    /// Identity: a table born from the image holds exactly the atoms the
    /// table computed from the sections holds (count, spelling, string, hash),
    /// with the key walk skipped (the image covers every record) and with it
    /// run (a record the image does not count).
    #[test]
    fn image_birth_equals_computed_birth() {
        unsafe {
            let mut computed = AtomTable::new();
            computed.seed_program_names();
            let records = key_records().iter().filter(|s| !s.is_null()).count();
            for covered in [records, records.saturating_sub(1)] {
                let image = image_of_key_records(covered, None);
                let mut seeded = AtomTable::new();
                seeded.seed_from_image(image, &std::sync::atomic::AtomicBool::new(false));
                assert!(
                    !seeded.slots.is_image(),
                    "no slot array: a table of its own"
                );
                seeded.same_atoms_as(&computed).unwrap();
                computed.same_atoms_as(&seeded).unwrap();
                let image_string = &LITERAL.string as *const StringHeader;
                assert_eq!(
                    seeded.lookup(TEXT, crate::object::runtime_layouts::atom_hash(TEXT)),
                    Some(image_string)
                );
            }
        }
    }

    /// SEEDLINK S1: the first agent's table IS the driver's slot array (no
    /// placement, no growth) and holds exactly the computed atoms; a later
    /// agent finds the array claimed and births a table of its own with the
    /// same atoms. SEEDEXT1: so in every build (external-gc's entry carries
    /// its root tag: the rows are laid out in it). Twin: rows laid out for the
    /// other build's entry are never claimed; the first agent places a table
    /// of its own with the same atoms and the flag stays clear. With a bound
    /// below the runtime atoms the binary links (program run-time atoms past
    /// the archive bound alike), the claimed table grows to the heap and still
    /// holds every atom.
    #[test]
    fn claimed_image_slots_are_the_first_agents_table() {
        unsafe {
            let mut computed = AtomTable::new();
            computed.seed_program_names();
            let records = key_records().iter().filter(|s| !s.is_null()).count();
            let runtime = crate::object::layout_desc::image_atoms().count();
            let claimed = std::sync::atomic::AtomicBool::new(false);
            let image = image_of_key_records(records, Some(runtime));
            let slots = image.slots as usize;
            let mut first = AtomTable::new();
            first.seed_from_image(image, &claimed);
            assert!(
                first.slots.is_image(),
                "the first agent claims the slot array"
            );
            assert!(claimed.load(std::sync::atomic::Ordering::Relaxed));
            assert_eq!(first.slots.as_ptr() as usize, slots);
            assert_eq!(first.slots.len(), image.slot_count as usize);
            first.same_atoms_as(&computed).unwrap();
            computed.same_atoms_as(&first).unwrap();
            let mut worker = AtomTable::new();
            worker.seed_from_image(image, &claimed);
            assert!(
                !worker.slots.is_image(),
                "a later agent never touches the array"
            );
            worker.same_atoms_as(&computed).unwrap();

            let other = image_laid_out(
                records,
                Some(runtime),
                other_build_layout(),
                RuntimeRows::None,
            );
            let other_flag = std::sync::atomic::AtomicBool::new(false);
            let mut placed = AtomTable::new();
            placed.seed_from_image(other, &other_flag);
            assert!(
                !placed.slots.is_image(),
                "rows of another entry layout are never claimed"
            );
            assert!(!other_flag.load(std::sync::atomic::Ordering::Relaxed));
            placed.same_atoms_as(&computed).unwrap();
            computed.same_atoms_as(&placed).unwrap();

            let small = image_of_key_records(records, Some(0));
            let mut grown = AtomTable::new();
            grown.seed_from_image(small, &std::sync::atomic::AtomicBool::new(false));
            assert!(
                runtime == 0 || !grown.slots.is_image(),
                "past the bound the table moves to the heap"
            );
            grown.same_atoms_as(&computed).unwrap();
            computed.same_atoms_as(&grown).unwrap();
        }
    }

    /// R-ATOM-PLACED: with the driver's runtime rows the first agent writes
    /// every atom at the slot the driver placed it in and the worker places
    /// them into its own table: neither probes once (no atoms section walk,
    /// no key walk), and both hold exactly the computed atoms.
    #[test]
    fn primary_birth_places_runtime_atoms_without_probing() {
        unsafe {
            let mut computed = AtomTable::new();
            computed.seed_program_names();
            let image = image_with_runtime_rows(RuntimeRows::All);
            assert!(
                image.runtime_count > 0,
                "the test binary holds runtime atoms"
            );
            let claimed = std::sync::atomic::AtomicBool::new(false);
            SEED_PROBES.with(|probes| probes.set(0));
            let mut primary = AtomTable::new();
            primary.seed_from_image(image, &claimed);
            assert!(primary.slots.is_image(), "the rows fit the slot array");
            let mut worker = AtomTable::new();
            worker.seed_from_image(image, &claimed);
            assert!(!worker.slots.is_image());
            assert_eq!(
                SEED_PROBES.with(|probes| probes.get()),
                0,
                "no probing seed"
            );
            primary.same_atoms_as(&computed).unwrap();
            computed.same_atoms_as(&primary).unwrap();
            worker.same_atoms_as(&computed).unwrap();
            computed.same_atoms_as(&worker).unwrap();
            // Every runtime row is found where the table probes for it.
            for &record in image.runtime_atoms() {
                let record = record.cast::<crate::object::layout_desc::StaticAtom>();
                let bytes = crate::object::layout_desc::atom_bytes(record).unwrap();
                assert_eq!(
                    primary.lookup(bytes, (*record).hash),
                    Some((*record).string)
                );
            }
        }
    }

    /// What verify mode compares: the image's table, runtime rows included,
    /// holds exactly the atoms the sections compute.
    #[test]
    fn image_atoms_equal_computed_with_runtime_atoms() {
        unsafe {
            let mut computed = AtomTable::new();
            computed.seed_program_names();
            let mut seeded = AtomTable::new();
            seeded.seed_from_image(
                image_with_runtime_rows(RuntimeRows::All),
                &std::sync::atomic::AtomicBool::new(false),
            );
            seeded.same_atoms_as(&computed).unwrap();
            computed.same_atoms_as(&seeded).unwrap();
        }
    }

    /// Twin: an image that drops one runtime row but says it is complete
    /// births a table without that atom: the comparison verify mode makes
    /// goes red (verify aborts there).
    #[test]
    #[should_panic(expected = "Count { image")]
    fn twin_image_without_one_runtime_row_differs_from_computed() {
        unsafe {
            let mut computed = AtomTable::new();
            computed.seed_program_names();
            let mut seeded = AtomTable::new();
            seeded.seed_from_image(
                image_with_runtime_rows(RuntimeRows::AllButOne),
                &std::sync::atomic::AtomicBool::new(false),
            );
            seeded.same_atoms_as(&computed).unwrap();
        }
    }

    /// Entries of `table` whose string is neither an image string (an entry
    /// of `image_atoms`: the table computed from the sections) nor one of
    /// `own`, the strings the agent itself minted.
    fn foreign_entries(table: &[AtomEntry], image_atoms: &AtomTable, own: &[usize]) -> Vec<usize> {
        let image: std::collections::BTreeSet<usize> = image_atoms
            .slots
            .iter()
            .filter(|e| e.string_ptr != 0)
            .map(|e| e.string_ptr)
            .collect();
        table
            .iter()
            .filter(|e| e.string_ptr != 0)
            .map(|e| e.string_ptr)
            .filter(|p| !image.contains(p) && !own.contains(p))
            .collect()
    }

    /// A heap atom stand-in: a distinct leaked header (the table never reads
    /// through its entries' strings when placing).
    fn leaked_atom() -> usize {
        // SAFETY: an all-zero header is a valid empty string header.
        Box::leak(Box::new(unsafe { std::mem::zeroed::<StringHeader>() })) as *mut StringHeader
            as usize
    }

    /// The primary agent claims the slot array, interns run-time atoms into
    /// it and outgrows it (the claimed array keeps its heap atoms: growth
    /// abandons it without zeroing). A worker born afterwards places only
    /// from the image's read-only rows: every entry is an image string or
    /// one the worker minted itself, never a primary heap atom. In every
    /// build (SEEDEXT1).
    /// Returns (primary's atoms, worker table, its own atoms, computed, the
    /// claimed slot array as the primary abandoned it).
    unsafe fn primary_outgrows_then_worker_is_born() -> (
        Vec<usize>,
        AtomTable,
        Vec<usize>,
        AtomTable,
        &'static [AtomEntry],
    ) {
        let mut computed = AtomTable::new();
        computed.seed_program_names();
        let records = key_records().iter().filter(|s| !s.is_null()).count();
        let runtime = crate::object::layout_desc::image_atoms().count();
        let claimed = std::sync::atomic::AtomicBool::new(false);
        let image = image_of_key_records(records, Some(runtime + 8));
        let mut primary = AtomTable::new();
        primary.seed_from_image(image, &claimed);
        assert!(primary.slots.is_image());
        let mut primary_atoms = Vec::new();
        for i in 0..4u64 {
            let atom = leaked_atom();
            primary.insert(0x9e37_79b9_0000 + i * 977, atom as *const StringHeader);
            primary_atoms.push(atom);
        }
        assert!(
            primary.slots.is_image(),
            "the first run-time atoms fit the claimed array"
        );
        for i in 0..(image.slot_count as u64 * 2) {
            let atom = leaked_atom();
            primary.insert(0x1234_5678_0000 + i * 7919, atom as *const StringHeader);
            primary_atoms.push(atom);
        }
        assert!(!primary.slots.is_image(), "the primary resized to the heap");
        let abandoned =
            std::slice::from_raw_parts(image.slots as *const AtomEntry, image.slot_count as usize);
        let mut worker = AtomTable::new();
        worker.seed_from_image(image, &claimed);
        assert!(!worker.slots.is_image());
        let mut own = Vec::new();
        for i in 0..64u64 {
            let atom = leaked_atom();
            worker.insert(0x5555_0000 + i * 104729, atom as *const StringHeader);
            own.push(atom);
        }
        // Keep the primary alive (its Drop retracts nothing the test reads).
        Box::leak(Box::new(primary));
        (primary_atoms, worker, own, computed, abandoned)
    }

    /// SEEDLINK S1: a worker never reads the claimed slots.
    #[test]
    fn worker_table_holds_no_primary_heap_atom() {
        unsafe {
            let (primary_atoms, worker, own, computed, abandoned) =
                primary_outgrows_then_worker_is_born();
            assert!(
                abandoned
                    .iter()
                    .any(|e| primary_atoms.contains(&e.string_ptr)),
                "the abandoned array still holds the primary's heap atoms (not zeroed)"
            );
            let foreign = foreign_entries(&worker.slots, &computed, &own);
            assert!(
                foreign.is_empty(),
                "worker holds {} foreign atoms",
                foreign.len()
            );
            assert!(
                !worker
                    .slots
                    .iter()
                    .any(|e| primary_atoms.contains(&e.string_ptr))
            );
        }
    }

    /// Twin: a table placed from the claimed slots (what a worker must never
    /// do) holds the primary's heap atoms, so the same check goes red.
    #[test]
    #[should_panic(expected = "foreign atoms")]
    fn twin_table_placed_from_claimed_slots_holds_primary_heap_atoms() {
        unsafe {
            let (_primary_atoms, _worker, own, computed, abandoned) =
                primary_outgrows_then_worker_is_born();
            let foreign = foreign_entries(abandoned, &computed, &own);
            assert!(
                foreign.is_empty(),
                "twin holds {} foreign atoms",
                foreign.len()
            );
        }
    }

    /// An image without a slot array, one whose rows are laid out for
    /// another entry (the other build's archive), or one already claimed is
    /// never claimed (again), and the first two leave the flag clear. One in
    /// this runtime's entry layout is claimed, in every build.
    #[test]
    fn image_slots_are_claimed_once() {
        let records = key_records().iter().filter(|s| !s.is_null()).count();
        let flag = std::sync::atomic::AtomicBool::new(false);
        assert!(claim_image_slots(image_of_key_records(records, None), &flag).is_none());
        assert!(!flag.load(std::sync::atomic::Ordering::Relaxed));
        let other = image_laid_out(records, Some(8), other_build_layout(), RuntimeRows::None);
        assert!(claim_image_slots(other, &flag).is_none());
        assert!(!flag.load(std::sync::atomic::Ordering::Relaxed));
        let image = image_of_key_records(records, Some(8));
        assert!(claim_image_slots(image, &flag).is_some());
        assert!(flag.load(std::sync::atomic::Ordering::Relaxed));
        assert!(claim_image_slots(image, &flag).is_none());
    }

    /// SEEDEXT1: only the primary agent claims the slot array, whatever the
    /// birth order. A worker agent born first (an embedding host may start
    /// one before the primary's table exists) copies the rows into a table of
    /// its own, leaves the claim flag clear and the array untouched; the
    /// primary born afterwards still claims it. In every build, so with
    /// native-host-objects too.
    #[test]
    fn a_worker_born_first_copies_and_the_primary_still_claims() {
        unsafe {
            let mut computed = AtomTable::new();
            computed.seed_program_names();
            let records = key_records().iter().filter(|s| !s.is_null()).count();
            let runtime = crate::object::layout_desc::image_atoms().count();
            let image = image_of_key_records(records, Some(runtime));
            let image_addr = image as *const _ as usize;
            let claimed: &'static std::sync::atomic::AtomicBool =
                Box::leak(Box::new(std::sync::atomic::AtomicBool::new(false)));
            let worker_claimed = std::thread::spawn(move || {
                crate::agent::enter_agent_for_test(7);
                let image = &*(image_addr as *const crate::codegen_abi::PerryAtomImageV5);
                let mut worker = AtomTable::new();
                worker.seed_from_image(image, claimed);
                let on_image = worker.slots.is_image();
                let mut computed = AtomTable::new();
                computed.seed_program_names();
                let same = worker.same_atoms_as(&computed).is_ok();
                (on_image, same)
            })
            .join()
            .unwrap();
            assert!(
                !worker_claimed.0,
                "a worker never places its table in the image's array"
            );
            assert!(
                worker_claimed.1,
                "the worker's copied table holds the program's atoms"
            );
            assert!(
                !claimed.load(std::sync::atomic::Ordering::Relaxed),
                "the worker left the claim flag clear"
            );
            let mut primary = AtomTable::new();
            primary.seed_from_image(image, claimed);
            assert!(
                primary.slots.is_image(),
                "the primary still claims the slot array"
            );
            assert!(claimed.load(std::sync::atomic::Ordering::Relaxed));
            primary.same_atoms_as(&computed).unwrap();
        }
    }

    /// The runtime exports its entry layout under the name the driver reads.
    #[test]
    fn the_entry_layout_is_exported_under_the_abi_name() {
        assert_eq!(
            crate::codegen_abi::ATOM_ENTRY_LAYOUT_SYMBOL,
            "perry_atom_entry_layout"
        );
        assert_eq!(
            ATOM_ENTRY_LAYOUT,
            [
                std::mem::size_of::<AtomEntry>() as u32,
                std::mem::align_of::<AtomEntry>() as u32
            ]
        );
    }

    /// The runtime's own image is the empty weak one: no program image.
    #[test]
    fn a_binary_without_a_program_has_no_atom_image() {
        assert!(program_atom_image().is_none());
    }

    /// A host that creates a name's heap string as the agent's first act
    /// still gets the program's image string as the atom of that name.
    #[test]
    fn host_string_created_first_resolves_to_the_image_atom() {
        std::thread::spawn(|| unsafe {
            let image = &LITERAL.string as *const StringHeader;
            let host = crate::string::js_string_from_bytes(TEXT.as_ptr(), 15);
            assert_ne!(host as *const StringHeader, image);
            assert_eq!(property_atom(host), image);
            let hash = crate::object::runtime_layouts::atom_hash(TEXT);
            assert_eq!(
                js_string_pool_atom(TEXT.as_ptr(), 15, hash, 0) as *const _,
                image
            );
        })
        .join()
        .unwrap();
    }
}
