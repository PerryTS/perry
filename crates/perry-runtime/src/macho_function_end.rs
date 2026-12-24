//! Where a function of a loaded Mach-O image ends.
//!
//! The name registry holds starts only, and compact unwind may join
//! neighbouring functions. `LC_FUNCTION_STARTS` lists the start of every
//! function the linker placed, so the one after `start` is where it ends.

use std::ffi::c_void;

const MH_MAGIC_64: u32 = 0xfeed_facf;
const LC_SEGMENT_64: u32 = 0x19;
const LC_FUNCTION_STARTS: u32 = 0x26;

/// The start of the function after the one that starts at `start`. `None` when
/// no image lists `start`, and for the last function of an image.
pub(crate) fn function_end(start: usize) -> Option<usize> {
    let mut info: libc::Dl_info = unsafe { std::mem::zeroed() };
    // SAFETY: `dladdr` only reads the address and fills `info`.
    if unsafe { libc::dladdr(start as *const c_void, &mut info) } == 0 {
        return None;
    }
    let base = info.dli_fbase as usize;
    // SAFETY: dyld keeps the header, its load commands and `__LINKEDIT` of a
    // loaded image mapped.
    let deltas = unsafe { function_starts(base) }?;
    next_start(deltas, start.checked_sub(base)?).map(|end| base + end)
}

/// The ULEB128 deltas of `LC_FUNCTION_STARTS`, the first one from the header.
unsafe fn function_starts<'a>(base: usize) -> Option<&'a [u8]> {
    let u32_at = |at: usize| unsafe { (at as *const u32).read_unaligned() };
    let u64_at = |at: usize| unsafe { (at as *const u64).read_unaligned() } as usize;
    if u32_at(base) != MH_MAGIC_64 {
        return None;
    }
    let (mut text, mut linkedit, mut starts) = (None, None, None);
    let mut command = base + 32;
    for _ in 0..u32_at(base + 16) {
        match u32_at(command) {
            LC_SEGMENT_64 => {
                let name = unsafe { *((command + 8) as *const [u8; 16]) };
                if name.starts_with(b"__TEXT\0") {
                    text = Some(u64_at(command + 24));
                } else if name.starts_with(b"__LINKEDIT\0") {
                    // vmaddr, fileoff, filesize
                    linkedit = Some((
                        u64_at(command + 24),
                        u64_at(command + 40),
                        u64_at(command + 48),
                    ));
                }
            }
            LC_FUNCTION_STARTS => {
                starts = Some((u32_at(command + 8) as usize, u32_at(command + 12) as usize));
            }
            _ => {}
        }
        command += u32_at(command + 4) as usize;
    }
    let (vmaddr, fileoff, filesize) = linkedit?;
    let (dataoff, len) = starts?;
    let into = dataoff.checked_sub(fileoff)?;
    if into.checked_add(len)? > filesize {
        return None;
    }
    let data = base + vmaddr.checked_sub(text?)? + into;
    Some(unsafe { std::slice::from_raw_parts(data as *const u8, len) })
}

fn next_start(deltas: &[u8], start: usize) -> Option<usize> {
    let (mut at, mut delta, mut shift, mut found) = (0usize, 0usize, 0u32, false);
    for &byte in deltas {
        delta |= ((byte & 0x7f) as usize).checked_shl(shift)?;
        shift += 7;
        if byte & 0x80 != 0 {
            continue;
        }
        if delta == 0 {
            return None; // padding after the list
        }
        at += delta;
        if found {
            return Some(at);
        }
        if at > start {
            return None;
        }
        found = at == start;
        (delta, shift) = (0, 0);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_next_start_is_the_end_of_a_listed_function() {
        // 0x100, 0x180, 0x190, padding
        let deltas = [0x80, 0x02, 0x80, 0x01, 0x10, 0, 0];
        assert_eq!(next_start(&deltas, 0x100), Some(0x180));
        assert_eq!(next_start(&deltas, 0x180), Some(0x190));
        assert_eq!(next_start(&deltas, 0x190), None, "the last one");
        assert_eq!(next_start(&deltas, 0x110), None, "not a start");
    }

    #[test]
    fn a_function_of_this_image_has_an_end() {
        let start = function_end as *const () as usize;
        let end = function_end(start).expect("this image lists its functions");
        assert!(end > start && end - start < 64 * 1024);
        assert_eq!(function_end(start + 4), None);
        assert_eq!(function_end(0x1000), None, "no image");
    }
}
