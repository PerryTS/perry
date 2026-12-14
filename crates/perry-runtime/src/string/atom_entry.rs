//! Canonical property names. Only host-owned program names have agent lifetime.
//! Capture that fact at publication, while the string is known live. Tracing
//! must never inspect a weak entry's payload to decide whether to retain it.
#[cfg(feature = "external-gc")]
use super::is_program_atom;
use super::StringHeader;

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub(super) struct AtomEntry {
    pub(super) hash: u64,
    pub(super) string_ptr: usize,
    #[cfg(feature = "external-gc")]
    pub(super) native_program_root: bool,
}

/// SEEDEXT1: the entry's size and alignment. The runtime archive exports
/// them (`codegen_abi::ATOM_ENTRY_LAYOUT_SYMBOL`): the driver lays the
/// program's atom slot array out in this layout, whatever the build adds to
/// the entry, and birth claims that array only when its rows have it
/// (`intern_birth.rs` `claim_image_slots`).
pub(super) const ATOM_ENTRY_LAYOUT: [u32; 2] = [
    std::mem::size_of::<AtomEntry>() as u32,
    std::mem::align_of::<AtomEntry>() as u32,
];

/// [`ATOM_ENTRY_LAYOUT`] under its exported name, read by the driver from
/// the archive (never by the runtime).
#[cfg(not(target_family = "wasm"))]
#[used]
#[unsafe(export_name = "perry_atom_entry_layout")]
static EXPORTED_ATOM_ENTRY_LAYOUT: [u32; 2] = ATOM_ENTRY_LAYOUT;

impl AtomEntry {
    #[inline]
    pub(super) fn new(hash: u64, atom: *const StringHeader) -> Self {
        let mut entry = Self {
            hash,
            ..Self::default()
        };
        entry.set_atom(atom);
        entry
    }

    #[inline]
    pub(super) fn set_atom(&mut self, atom: *const StringHeader) {
        // GC_STORE_AUDIT(ROOT): Weak metadata custody, not a strong root: the weak intern table's entry; the collector prunes dead entries before sweep and repairs moved addresses in its metadata rewrite phase (see intern.rs).
        self.string_ptr = atom as usize;
        #[cfg(feature = "external-gc")]
        {
            self.native_program_root =
                crate::gc::host_owns_payload(atom as usize) && unsafe { is_program_atom(atom) };
        }
    }
}
