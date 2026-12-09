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
            table.seed_program_names()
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
            gc_flags: crate::gc::GC_FLAG_MARKED
                | crate::gc::GC_FLAG_PINNED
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
