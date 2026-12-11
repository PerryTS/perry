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
        // On wasm the image constructors that list the runtime's atoms run
        // late: the static seed fills the table there ([`agent_atoms_born`]).
        #[cfg(not(target_family = "wasm"))]
        // SAFETY: every string seeded is an immutable, immortal image string.
        unsafe {
            match program_atom_image() {
                Some(image) => table.seed_from_image(image),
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
        use crate::object::runtime_layouts::{atom_hash, PERRY_ASCII_CHARS};
        let keys = key_records();
        self.reserve(PERRY_ASCII_CHARS.0.len() + image_atoms().count() + keys.len());
        for (byte, &string) in PERRY_ASCII_CHARS.0.iter().enumerate() {
            let text = [byte as u8];
            self.seed_if_absent(&text, atom_hash(&text), string);
        }
        for atom in image_atoms() {
            if let Some(bytes) = atom_bytes(atom)
                && !bytes.is_empty()
                && bytes.len() <= INTERN_MAX_BYTE_LEN as usize
            {
                self.seed_if_absent(bytes, (*atom).hash, (*atom).string);
            }
        }
        // Codegen writes a key record only for a string of 1..=64 bytes
        // without lone surrogates (`string_pool/image.rs`); zero words are
        // the sentinel, COFF's markers and padding.
        for &string in keys.iter().filter(|s| !s.is_null()) {
            let bytes =
                std::slice::from_raw_parts(string_data(string), (*string).byte_len as usize);
            self.seed_if_absent(bytes, property_atom_hash(string), string);
        }
    }

    /// R-SEED-IMAGE P2: the same names, with the program's key atoms taken
    /// from the driver's image. The table is empty and the one-character
    /// strings and the image's spellings are all distinct, so they are placed
    /// without a probe; the atoms section (runtime atoms the program does not
    /// name) is seeded as before. The key records are walked only when the
    /// section holds a record the image does not cover: every program object
    /// is in the link, so a section of exactly `key_records` records is the
    /// image's own.
    pub(super) unsafe fn seed_from_image(&mut self, image: &crate::codegen_abi::PerryAtomImageV1) {
        use crate::object::layout_desc::{atom_bytes, image_atoms};
        use crate::object::runtime_layouts::{atom_hash, PERRY_ASCII_CHARS};
        let keys = key_records();
        self.reserve(PERRY_ASCII_CHARS.0.len() + image_atoms().count() + keys.len());
        for (byte, &string) in PERRY_ASCII_CHARS.0.iter().enumerate() {
            self.place_new(atom_hash(&[byte as u8]), string);
        }
        for entry in image.entries() {
            self.place_new(entry.hash, entry.string.cast());
        }
        for atom in image_atoms() {
            if let Some(bytes) = atom_bytes(atom)
                && !bytes.is_empty()
                && bytes.len() <= INTERN_MAX_BYTE_LEN as usize
            {
                self.seed_if_absent(bytes, (*atom).hash, (*atom).string);
            }
        }
        if keys.iter().filter(|s| !s.is_null()).count() != image.key_records as usize {
            for &string in keys.iter().filter(|s| !s.is_null()) {
                let bytes =
                    std::slice::from_raw_parts(string_data(string), (*string).byte_len as usize);
                self.seed_if_absent(bytes, property_atom_hash(string), string);
            }
        }
        if image.verify != 0 {
            self.verify_against_computed();
        }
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
    pub(super) unsafe fn same_atoms_as(&self, other: &Self) -> Result<(), String> {
        if self.len != other.len {
            return Err(format!("atom count {} != computed {}", self.len, other.len));
        }
        for entry in other.slots.iter().filter(|e| e.string_ptr != 0) {
            let string = entry.string_ptr as *const StringHeader;
            let bytes =
                std::slice::from_raw_parts(string_data(string), (*string).byte_len as usize);
            // The lookup compares the stored hash before the bytes, so a hit
            // is the same spelling under the same hash.
            let found = self.lookup(bytes, entry.hash);
            if found != Some(string) {
                return Err(format!(
                    "atom {:?} (hash {:#x}): image {found:?}, computed {string:?}",
                    String::from_utf8_lossy(bytes),
                    entry.hash
                ));
            }
        }
        Ok(())
    }

    #[cold]
    #[inline(never)]
    unsafe fn verify_against_computed(&self) {
        let mut computed = Self::new();
        computed.seed_program_names();
        if let Err(difference) = self.same_atoms_as(&computed) {
            eprintln!("Perry internal error: the atom image differs from the sections: {difference}");
            std::process::abort();
        }
        eprintln!("perry-seed-image: atoms verified ({} atoms)", self.len);
    }
}

/// The program's atom image: the driver's seed unit defines it, a runtime
/// without a program (or an image compiled before it) has this empty one.
#[cfg(not(target_family = "wasm"))]
#[used(linker)]
#[linkage = "weak"]
#[unsafe(export_name = "perry_program_atom_image")]
static PROGRAM_ATOM_IMAGE: crate::codegen_abi::PerryAtomImageV1 =
    crate::codegen_abi::PerryAtomImageV1::EMPTY;

/// The image birth takes, if the program has one. Read through the address
/// (the definition is weak: the program's replaces it at link time).
#[cfg(not(target_family = "wasm"))]
fn program_atom_image() -> Option<&'static crate::codegen_abi::PerryAtomImageV1> {
    // The external-gc build tags program atoms as roots per entry; it keeps
    // the computed birth.
    if cfg!(feature = "external-gc") {
        return None;
    }
    let image = std::hint::black_box(std::ptr::addr_of!(PROGRAM_ATOM_IMAGE));
    // SAFETY: the linker's definition of the symbol: an immutable image.
    let image = unsafe { &*image };
    (image.key_records != 0).then_some(image)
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
/// with them, or on wasm filled here (the static seed runs after the image
/// constructors and before any program code).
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
    fn image_of_key_records(covered: usize) -> &'static crate::codegen_abi::PerryAtomImageV1 {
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
        let mut words = vec![0u64; 2 + 2 * entries.len()];
        words[0] = entries.len() as u64 | ((covered.min(records) as u64) << 32);
        for (i, (hash, string)) in entries.into_iter().enumerate() {
            words[2 + 2 * i] = hash;
            words[3 + 2 * i] = string;
        }
        let words: &'static [u64] = Box::leak(words.into_boxed_slice());
        // SAFETY: a header of four u32 then `count` {u64, ptr} entries.
        unsafe { &*(words.as_ptr() as *const crate::codegen_abi::PerryAtomImageV1) }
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
                let image = image_of_key_records(covered);
                let mut seeded = AtomTable::new();
                seeded.seed_from_image(image);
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
