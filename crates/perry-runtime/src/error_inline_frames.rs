//! R-INLINE-FRAMES: the frames inlining removed, for `.stack` rendering.
//!
//! The compiler inlines a body that can record frames only where each call in
//! it that can build an `Error` names its inline chain: the functions inlined
//! at that call, innermost first. At emission
//! (`perry-codegen/src/inprocess/inline_frames.cpp`) every such call gets one
//! record per inlined frame in a read-only section of the image:
//!
//!   i32 return address - address of this word
//!   i32 function entry - address of this word
//!
//! Only this file reads the section, and only for a `.stack`. Nothing is
//! registered, sorted or built at run time; an image without records renders
//! physical frames only.
//! - ELF (`perry_inl`): the section is link-ordered to the functions, so its
//!   records ascend by return address (innermost frame first among equal
//!   ones): a binary search between the linker's `__start_perry_inl` and
//!   `__stop_perry_inl`.
//! - Mach-O (`__TEXT,__perry_inl`) and COFF (`.pinl$m`): the linker promises
//!   no order across objects, so the lookup reads the section from start to
//!   end. A function's records are contiguous and in emission order, so the
//!   frames of one return address still come innermost first.

const RECORD: usize = 8;

fn target(at: usize) -> usize {
    let word = unsafe { (at as *const i32).read_unaligned() };
    at.wrapping_add(word as isize as usize)
}

/// The image's records: `(first, count)`.
#[cfg(target_os = "linux")]
fn records() -> (usize, usize) {
    unsafe extern "C" {
        // Weak: an image none of whose units inlined a body has no section.
        #[linkage = "extern_weak"]
        #[link_name = "__start_perry_inl"]
        static START: *const u8;
        #[linkage = "extern_weak"]
        #[link_name = "__stop_perry_inl"]
        static STOP: *const u8;
    }
    let (start, stop) = unsafe { (START as usize, STOP as usize) };
    if start == 0 || stop <= start {
        return (0, 0);
    }
    (start, (stop - start) / RECORD)
}

/// Mach-O: the linker defines the bounds of a section by name. The empty
/// record below is this file's own contribution, so the section and its
/// bounds exist in every image ([`scan`] skips it).
#[cfg(target_vendor = "apple")]
fn records() -> (usize, usize) {
    #[used]
    #[unsafe(link_section = "__TEXT,__perry_inl,regular,live_support")]
    static NO_RECORD: [u32; 2] = [0; 2];
    unsafe extern "C" {
        #[link_name = "\u{1}section$start$__TEXT$__perry_inl"]
        static START: u8;
        #[link_name = "\u{1}section$end$__TEXT$__perry_inl"]
        static STOP: u8;
    }
    let (start, stop) = (&raw const START as usize, &raw const STOP as usize);
    if stop <= start {
        return (0, 0);
    }
    (start, (stop - start) / RECORD)
}

/// COFF: the linker sorts the contributions to `.pinl` by the part of the
/// name after `$` and merges them, so the units' records (`.pinl$m`) lie
/// between these two empty records.
#[cfg(windows)]
fn records() -> (usize, usize) {
    #[used]
    #[unsafe(link_section = ".pinl$a")]
    static START: [u32; 2] = [0; 2];
    #[used]
    #[unsafe(link_section = ".pinl$z")]
    static STOP: [u32; 2] = [0; 2];
    let (start, stop) = (&raw const START as usize, &raw const STOP as usize);
    if stop <= start {
        return (0, 0);
    }
    (start, (stop - start) / RECORD)
}

#[cfg(not(any(target_os = "linux", target_vendor = "apple", windows)))]
fn records() -> (usize, usize) {
    (0, 0)
}

/// The functions inlined at the call `pc` returns from, among `count`
/// records at `first` that ascend by return address, innermost first.
#[cfg_attr(not(any(target_os = "linux", test)), allow(dead_code))]
fn search(first: usize, count: usize, pc: usize, mut visit: impl FnMut(usize)) {
    let (mut lo, mut hi) = (0usize, count);
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        if target(first + mid * RECORD) < pc {
            lo = mid + 1;
        } else {
            hi = mid;
        }
    }
    while lo < count && target(first + lo * RECORD) == pc {
        visit(target(first + lo * RECORD + 4));
        lo += 1;
    }
}

/// [`search`] for records in no order: every record is read. An all-zero
/// record is fill (a real one cannot name its own address as a return
/// address). `late` is how far behind the return address a record's label
/// may lie: 1 on Win64, where the printer can put a one-byte `nop` behind a
/// call before the label (a call is at least two bytes long, so no other
/// return address lies one byte away), 0 elsewhere.
#[cfg_attr(target_os = "linux", allow(dead_code))]
fn scan(first: usize, count: usize, pc: usize, late: usize, mut visit: impl FnMut(usize)) {
    for at in (0..count).map(|i| first + i * RECORD) {
        let word = unsafe { (at as *const [i32; 2]).read_unaligned() };
        if word == [0, 0] {
            continue;
        }
        let key = target(at);
        if key == pc || key == pc.wrapping_add(late) {
            visit(target(at + 4));
        }
    }
}

/// Whether a function whose entry lies in `named` is inlined at the call `pc`
/// returns from. The physical function may have no name of its own (an
/// anonymous callback) and still hold the frame of a function that has.
#[cfg(all(target_arch = "x86_64", target_os = "linux"))]
pub(super) fn holds_a_named_frame(pc: usize, _start: usize, named: std::ops::Range<usize>) -> bool {
    let mut hit = false;
    inlined_at(pc, |entry| hit |= named.contains(&entry));
    hit
}

/// The functions inlined at the call `pc` returns from, innermost first, as
/// their entry addresses (named like a physical frame of that function).
pub(super) fn inlined_at(pc: usize, visit: impl FnMut(usize)) {
    let (first, count) = records();
    if count == 0 || pc == 0 {
        return;
    }
    #[cfg(target_os = "linux")]
    search(first, count, pc, visit);
    #[cfg(not(target_os = "linux"))]
    scan(
        first,
        count,
        pc,
        cfg!(all(windows, target_arch = "x86_64")) as usize,
        visit,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Records for (return address, function) pairs, as the linker lays them
    /// out: self-relative words.
    fn table(base: usize, pairs: &[(usize, usize)]) -> Vec<i32> {
        let mut words = Vec::new();
        for (i, (ra, function)) in pairs.iter().enumerate() {
            let at = base + i * RECORD;
            words.push(ra.wrapping_sub(at) as i32);
            words.push(function.wrapping_sub(at + 4) as i32);
        }
        words
    }

    #[test]
    fn a_return_address_finds_its_frames_innermost_first() {
        let pairs = [
            (0x1000, 0x40),
            (0x1010, 0x50),
            (0x1010, 0x60),
            (0x1010, 0x70),
            (0x2000, 0x80),
        ];
        let mut words = vec![0i32; pairs.len() * 2];
        let base = words.as_ptr() as usize;
        // Addresses near the table, so the differences fit 32 bits.
        let near: Vec<(usize, usize)> = pairs.iter().map(|(r, f)| (base + r, base + f)).collect();
        words.copy_from_slice(&table(base, &near));
        let found = |pc: usize| {
            let mut out = Vec::new();
            search(base, pairs.len(), base + pc, |f| out.push(f - base));
            out
        };
        assert_eq!(found(0x1000), vec![0x40]);
        assert_eq!(found(0x1010), vec![0x50, 0x60, 0x70]);
        assert_eq!(found(0x2000), vec![0x80]);
        // A return address without a record has no inlined frame.
        assert_eq!(found(0x1008), Vec::<usize>::new());
        assert_eq!(found(0x0fff), Vec::<usize>::new());
        assert_eq!(found(0x2001), Vec::<usize>::new());
    }

    #[test]
    fn records_in_no_order_are_all_read() {
        // Two objects' records, the later function first; fill between.
        let pairs = [
            (0x2000, 0x80),
            (0x2010, 0x90),
            (0x2010, 0xa0),
            (0, 0),
            (0x1000, 0x40),
            (0x1011, 0x50),
        ];
        let mut words = vec![0i32; pairs.len() * 2];
        let base = words.as_ptr() as usize;
        let near: Vec<(usize, usize)> = pairs.iter().map(|(r, f)| (base + r, base + f)).collect();
        words.copy_from_slice(&table(base, &near));
        // The fill record is all zero.
        words[6] = 0;
        words[7] = 0;
        let found = |pc: usize, late: usize| {
            let mut out = Vec::new();
            scan(base, pairs.len(), base + pc, late, |f| out.push(f - base));
            out
        };
        assert_eq!(found(0x2000, 0), vec![0x80]);
        assert_eq!(found(0x2010, 0), vec![0x90, 0xa0]);
        assert_eq!(found(0x1000, 0), vec![0x40]);
        assert_eq!(found(0x1008, 0), Vec::<usize>::new());
        // A label one byte behind its return address (Win64 only).
        assert_eq!(found(0x1010, 0), Vec::<usize>::new());
        assert_eq!(found(0x1010, 1), vec![0x50]);
        assert_eq!(found(0x1000, 1), vec![0x40]);
    }
}
