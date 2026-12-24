//! The identity the linker gave the running compiler.
//!
//! ELF: the GNU build-id note. GNU ld, gold, lld and mold compute it over the
//! bytes of the linked output (`sha1`, `md5`, `xxhash`) or draw it at random
//! per link (`uuid`), so two different compilers have two ids; `strip` keeps
//! it. Mach-O: `LC_UUID`, which ld64, ld-prime and lld derive from the linked
//! content. Both are read from the loaded image: no file is opened, and the
//! answer is about the code that runs even if the file was replaced since.
//!
//! An id shorter than 16 bytes is not taken: `--build-id=0x..` puts any
//! chosen value there.

const MIN_ID_BYTES: usize = 16;

/// `None` when this image carries no such id (Windows, a link without one).
pub(super) fn linker_build_id() -> Option<Vec<u8>> {
    image::id().filter(|id| id.len() >= MIN_ID_BYTES && id.iter().any(|&b| b != 0))
}

/// The descriptor of the `NT_GNU_BUILD_ID` note in an ELF note segment.
#[cfg_attr(not(any(target_os = "linux", target_os = "android")), allow(dead_code))]
fn gnu_build_id(mut notes: &[u8], align: usize) -> Option<&[u8]> {
    const NT_GNU_BUILD_ID: u32 = 3;
    let align = align.max(4);
    let word = |b: &[u8], at: usize| {
        Some(u32::from_ne_bytes(b.get(at..at + 4)?.try_into().ok()?) as usize)
    };
    while notes.len() >= 12 {
        let (name_len, desc_len) = (word(notes, 0)?, word(notes, 4)?);
        let kind = word(notes, 8)?;
        let desc_at = 12usize
            .checked_add(name_len)?
            .checked_next_multiple_of(align)?;
        let end = desc_at.checked_add(desc_len)?;
        if kind == NT_GNU_BUILD_ID as usize && notes.get(12..12 + name_len)? == b"GNU\0" {
            return notes.get(desc_at..end);
        }
        notes = notes.get(end.checked_next_multiple_of(align)?..)?;
    }
    None
}

#[cfg(any(target_os = "linux", target_os = "android"))]
mod image {
    pub(super) fn id() -> Option<Vec<u8>> {
        /// The first object `dl_iterate_phdr` reports is the executable.
        unsafe extern "C" fn first(
            info: *mut libc::dl_phdr_info,
            _size: libc::size_t,
            out: *mut libc::c_void,
        ) -> libc::c_int {
            // SAFETY: the loader passes a live `info`, whose program headers
            // and loaded note segments stay mapped for the process's life;
            // `out` is the `Option` below.
            unsafe {
                let info = &*info;
                let headers = std::slice::from_raw_parts(info.dlpi_phdr, info.dlpi_phnum as usize);
                for h in headers.iter().filter(|h| h.p_type == libc::PT_NOTE) {
                    let at = (info.dlpi_addr as usize).wrapping_add(h.p_vaddr as usize);
                    let notes = std::slice::from_raw_parts(at as *const u8, h.p_memsz as usize);
                    if let Some(id) = super::gnu_build_id(notes, h.p_align as usize) {
                        *out.cast::<Option<Vec<u8>>>() = Some(id.to_vec());
                        break;
                    }
                }
            }
            1
        }
        let mut out: Option<Vec<u8>> = None;
        // SAFETY: `first` matches the callback type and writes only `out`.
        unsafe { libc::dl_iterate_phdr(Some(first), (&raw mut out).cast()) };
        out
    }
}

#[cfg(target_os = "macos")]
mod image {
    unsafe extern "C" {
        static _mh_execute_header: u8;
    }

    pub(super) fn id() -> Option<Vec<u8>> {
        const HEADER_BYTES: usize = 32;
        const COMMAND_COUNT_AT: usize = 16;
        const LC_UUID: u32 = 0x1b;
        // SAFETY: the linker defines the symbol at the executable's 64-bit
        // Mach-O header, which its load commands follow in mapped memory.
        unsafe {
            let base = &raw const _mh_execute_header;
            let word = |at: usize| base.add(at).cast::<u32>().read_unaligned();
            let mut at = HEADER_BYTES;
            for _ in 0..word(COMMAND_COUNT_AT) {
                if word(at) == LC_UUID {
                    return Some(std::slice::from_raw_parts(base.add(at + 8), 16).to_vec());
                }
                at += word(at + 4) as usize;
            }
        }
        None
    }
}

#[cfg(not(any(target_os = "linux", target_os = "android", target_os = "macos")))]
mod image {
    pub(super) fn id() -> Option<Vec<u8>> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn note(kind: u32, name: &[u8], desc: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        for n in [name.len() as u32, desc.len() as u32, kind] {
            out.extend(n.to_ne_bytes());
        }
        for part in [name, desc] {
            out.extend(part);
            out.resize(out.len().next_multiple_of(4), 0);
        }
        out
    }

    #[test]
    fn the_build_id_note_is_found_behind_other_notes() {
        let mut notes = note(1, b"GNU\0", &[9; 16]);
        notes.extend(note(3, b"Go\0\0", &[8; 20]));
        assert_eq!(gnu_build_id(&notes, 4), None);
        notes.extend(note(3, b"GNU\0", &[7; 20]));
        assert_eq!(gnu_build_id(&notes, 4), Some(&[7u8; 20][..]));
        // A truncated segment has no id, and is not read past its end.
        assert_eq!(gnu_build_id(&notes[..notes.len() - 8], 4), None);
    }
}
