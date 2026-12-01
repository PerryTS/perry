//! The in-place `__unwind_info` lookups against the flat index the walker
//! built before them (`parse_unwind_info`, kept here as the oracle): equal
//! answers for every function of synthetic and real sections.

use super::UnwindInfo;

type Flat = (Vec<(u64, u32)>, Vec<(u64, u64)>, Vec<u64>);

/// The former walker index: `__unwind_info` flattened into sorted
/// (function, encoding) and (function, LSDA) arrays plus the personality
/// slots; all three empty when any range is invalid.
fn parse_unwind_info(ui: &[u8], image_base: u64) -> Flat {
    fn read_u16(bytes: &[u8], offset: usize) -> Option<u16> {
        let end = offset.checked_add(2)?;
        Some(u16::from_le_bytes(bytes.get(offset..end)?.try_into().ok()?))
    }

    fn read_u32(bytes: &[u8], offset: usize) -> Option<u32> {
        let end = offset.checked_add(4)?;
        Some(u32::from_le_bytes(bytes.get(offset..end)?.try_into().ok()?))
    }

    fn table_range(
        bytes_len: usize,
        offset: usize,
        count: usize,
        width: usize,
    ) -> Option<std::ops::Range<usize>> {
        let byte_len = count.checked_mul(width)?;
        let end = offset.checked_add(byte_len)?;
        (end <= bytes_len).then_some(offset..end)
    }

    // Every offset and count below comes from an untrusted Mach-O section.
    // Parse transactionally: any invalid range discards all three indexes
    // rather than publishing a valid-looking prefix from malformed metadata.
    (|| -> Option<Flat> {
        if ui.len() < 28 || read_u32(ui, 0)? != 1 {
            return None;
        }
        let common_off = read_u32(ui, 4)? as usize;
        let common_count = read_u32(ui, 8)? as usize;
        let personality_off = read_u32(ui, 12)? as usize;
        let personality_count = read_u32(ui, 16)? as usize;
        let index_off = read_u32(ui, 20)? as usize;
        let index_count = read_u32(ui, 24)? as usize;

        let common_range = table_range(ui.len(), common_off, common_count, 4)?;
        let mut common = Vec::with_capacity(common_count);
        for offset in common_range.step_by(4) {
            common.push(read_u32(ui, offset)?);
        }

        let personality_range = table_range(ui.len(), personality_off, personality_count, 4)?;
        let mut personalities = Vec::with_capacity(personality_count);
        // Each entry is an image-relative address of a GOT slot. The slot is
        // rebound by dyld and contains the callable personality address.
        for offset in personality_range.step_by(4) {
            personalities.push(image_base.checked_add(read_u32(ui, offset)? as u64)?);
        }

        table_range(ui.len(), index_off, index_count, 12)?;
        let mut funcs = Vec::new();
        let mut lsdas = Vec::new();
        for i in 0..index_count.saturating_sub(1) {
            let entry = index_off.checked_add(i.checked_mul(12)?)?;
            let next_entry = index_off.checked_add((i + 1).checked_mul(12)?)?;
            let page_off = read_u32(ui, entry.checked_add(4)?)? as usize;
            let lsda_start = read_u32(ui, entry.checked_add(8)?)? as usize;
            let lsda_end = read_u32(ui, next_entry.checked_add(8)?)? as usize;
            let lsda_len = lsda_end.checked_sub(lsda_start)?;
            if lsda_len % 8 != 0 {
                return None;
            }
            let lsda_range = table_range(ui.len(), lsda_start, lsda_len / 8, 8)?;
            for offset in lsda_range.step_by(8) {
                lsdas.push((
                    image_base.checked_add(read_u32(ui, offset)? as u64)?,
                    image_base.checked_add(read_u32(ui, offset.checked_add(4)?)? as u64)?,
                ));
            }

            if page_off == 0 {
                continue;
            }
            let kind = read_u32(ui, page_off)?;
            match kind {
                2 => {
                    table_range(ui.len(), page_off, 1, 8)?;
                    let entries_field = page_off.checked_add(4)?;
                    let count_field = page_off.checked_add(6)?;
                    let entries_offset =
                        page_off.checked_add(read_u16(ui, entries_field)? as usize)?;
                    let count = read_u16(ui, count_field)? as usize;
                    let entries = table_range(ui.len(), entries_offset, count, 8)?;
                    for offset in entries.step_by(8) {
                        funcs.push((
                            image_base.checked_add(read_u32(ui, offset)? as u64)?,
                            read_u32(ui, offset.checked_add(4)?)?,
                        ));
                    }
                }
                3 => {
                    table_range(ui.len(), page_off, 1, 12)?;
                    let fn_base = read_u32(ui, entry)? as u64;
                    let entries_field = page_off.checked_add(4)?;
                    let entry_count_field = page_off.checked_add(6)?;
                    let encodings_field = page_off.checked_add(8)?;
                    let encoding_count_field = page_off.checked_add(10)?;
                    let entries_offset =
                        page_off.checked_add(read_u16(ui, entries_field)? as usize)?;
                    let entry_count = read_u16(ui, entry_count_field)? as usize;
                    let encodings_offset =
                        page_off.checked_add(read_u16(ui, encodings_field)? as usize)?;
                    let encoding_count = read_u16(ui, encoding_count_field)? as usize;
                    let entries = table_range(ui.len(), entries_offset, entry_count, 4)?;
                    let encodings = table_range(ui.len(), encodings_offset, encoding_count, 4)?;
                    for offset in entries.step_by(4) {
                        let raw = read_u32(ui, offset)?;
                        let idx = (raw >> 24) as usize;
                        let enc = if idx < common.len() {
                            common[idx]
                        } else {
                            let local_idx = idx.checked_sub(common.len())?;
                            if local_idx >= encoding_count {
                                return None;
                            }
                            read_u32(ui, encodings.start.checked_add(local_idx.checked_mul(4)?)?)?
                        };
                        let function_offset = fn_base.checked_add((raw & 0x00FF_FFFF) as u64)?;
                        funcs.push((image_base.checked_add(function_offset)?, enc));
                    }
                }
                _ => return None,
            }
        }
        crate::cold_sort::sort_by_u64_key(&mut funcs, |entry| entry.0);
        crate::cold_sort::sort_by_u64_key(&mut lsdas, |entry| entry.0);
        Some((funcs, lsdas, personalities))
    })()
    .unwrap_or_default()
}

/// Assert that every lookup the walker makes answers as the flat index
/// did: the covering function and encoding around every function start,
/// each function's LSDA, and every personality index. Returns (functions,
/// functions with an LSDA).
fn check(bytes: &[u8], base: u64) -> (usize, usize) {
    let (funcs, lsdas, personalities): Flat = parse_unwind_info(bytes, base);
    let info = UnwindInfo::new(bytes, base);
    assert_eq!(
        info.is_some(),
        !funcs.is_empty(),
        "section accepted iff the flat index is non-empty"
    );
    let Some(info) = info else {
        return (0, 0);
    };
    let flat_function = |pc: u64| {
        let pos = funcs.partition_point(|e| e.0 <= pc);
        pos.checked_sub(1).map(|p| funcs[p])
    };
    let flat_lsda = |function: u64| {
        let pos = lsdas.partition_point(|e| e.0 <= function);
        let (f, lsda) = lsdas[pos.checked_sub(1)?];
        (f == function).then_some(lsda)
    };
    let mut with_lsda = 0;
    for (n, &(start, _)) in funcs.iter().enumerate() {
        let next = funcs.get(n + 1).map_or(start + 64, |e| e.0);
        let mid = start + (next - start) / 2;
        for pc in [
            start.wrapping_sub(1),
            start,
            start + 1,
            mid,
            next.saturating_sub(1),
        ] {
            assert_eq!(
                info.function_for(pc),
                flat_function(pc),
                "function_for({pc:#x})"
            );
        }
        let lsda = info.lsda_for(start);
        assert_eq!(lsda, flat_lsda(start), "lsda_for({start:#x})");
        with_lsda += usize::from(lsda.is_some());
    }
    for index in 0..personalities.len() + 2 {
        let flat = index
            .checked_sub(1)
            .and_then(|i| personalities.get(i).copied());
        assert_eq!(
            info.personality_slot(index),
            flat,
            "personality_slot({index})"
        );
    }
    (funcs.len(), with_lsda)
}

fn put_u16(bytes: &mut [u8], offset: usize, value: u16) {
    bytes[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
}

fn put_u32(bytes: &mut [u8], offset: usize, value: u32) {
    bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
}

fn regular_page() -> Vec<u8> {
    let mut bytes = vec![0; 68];
    put_u32(&mut bytes, 0, 1);
    put_u32(&mut bytes, 4, 28); // common encodings, empty
    put_u32(&mut bytes, 12, 28); // personalities, empty
    put_u32(&mut bytes, 20, 28); // two first-level entries
    put_u32(&mut bytes, 24, 2);
    put_u32(&mut bytes, 32, 52); // regular second-level page
    put_u32(&mut bytes, 36, 52); // empty LSDA range
    put_u32(&mut bytes, 48, 52);
    put_u32(&mut bytes, 52, 2); // regular page kind
    put_u16(&mut bytes, 56, 8); // entries start after header
    put_u16(&mut bytes, 58, 1);
    put_u32(&mut bytes, 60, 0x10);
    put_u32(&mut bytes, 64, 0x0400_0000);
    bytes
}

const FRAME_PERSONALITY_1: u32 = 0x0400_0000 | (1 << 28);
const DWARF_LOCAL: u32 = 0x0300_0123;

/// A regular page (0x100, 0x110) and a compressed page (0x200 common,
/// 0x240 local, 0x280 common), one LSDA in each first-level entry, one
/// personality slot.
fn two_pages() -> Vec<u8> {
    let mut b = vec![0; 148];
    put_u32(&mut b, 0, 1);
    put_u32(&mut b, 4, 28); // common encodings: 1
    put_u32(&mut b, 8, 1);
    put_u32(&mut b, 12, 32); // personalities: 1
    put_u32(&mut b, 16, 1);
    put_u32(&mut b, 20, 36); // first level: 2 + sentinel
    put_u32(&mut b, 24, 3);
    put_u32(&mut b, 28, FRAME_PERSONALITY_1);
    put_u32(&mut b, 32, 0x8000);
    for (i, (function, page, lsda)) in [(0x100, 96, 72), (0x200, 120, 80), (0x300, 0, 88)]
        .into_iter()
        .enumerate()
    {
        put_u32(&mut b, 36 + i * 12, function);
        put_u32(&mut b, 40 + i * 12, page);
        put_u32(&mut b, 44 + i * 12, lsda);
    }
    put_u32(&mut b, 72, 0x110); // LSDA arrays
    put_u32(&mut b, 76, 0x9000);
    put_u32(&mut b, 80, 0x240);
    put_u32(&mut b, 84, 0x9100);
    put_u32(&mut b, 96, 2); // regular page
    put_u16(&mut b, 100, 8);
    put_u16(&mut b, 102, 2);
    put_u32(&mut b, 104, 0x100);
    put_u32(&mut b, 108, 0x0200_0000);
    put_u32(&mut b, 112, 0x110);
    put_u32(&mut b, 116, FRAME_PERSONALITY_1);
    put_u32(&mut b, 120, 3); // compressed page
    put_u16(&mut b, 124, 12);
    put_u16(&mut b, 126, 3);
    put_u16(&mut b, 128, 24);
    put_u16(&mut b, 130, 1);
    put_u32(&mut b, 132, 0x00);
    put_u32(&mut b, 136, (1 << 24) | 0x40);
    put_u32(&mut b, 140, 0x80);
    put_u32(&mut b, 144, DWARF_LOCAL);
    b
}

#[test]
fn regular_page_lookups() {
    let bytes = regular_page();
    assert_eq!(check(&bytes, 0x1000), (1, 0));
    let info = UnwindInfo::new(&bytes, 0x1000).unwrap();
    assert_eq!(info.function_for(0x1018), Some((0x1010, 0x0400_0000)));
    assert_eq!(info.function_for(0x100f), None);
}

#[test]
fn regular_and_compressed_pages_with_lsdas() {
    let bytes = two_pages();
    assert_eq!(check(&bytes, 0x1000), (5, 2));
    let info = UnwindInfo::new(&bytes, 0x1000).unwrap();
    assert_eq!(info.function_for(0x10ff), None);
    assert_eq!(info.function_for(0x1105), Some((0x1100, 0x0200_0000)));
    assert_eq!(info.function_for(0x1250), Some((0x1240, DWARF_LOCAL)));
    assert_eq!(
        info.function_for(0x1290),
        Some((0x1280, FRAME_PERSONALITY_1))
    );
    assert_eq!(info.lsda_for(0x1110), Some(0xa000));
    assert_eq!(info.lsda_for(0x1240), Some(0xa100));
    assert_eq!(info.lsda_for(0x1100), None);
    assert_eq!(info.personality_slot(1), Some(0x9000));
    assert_eq!(info.personality_slot(0), None);
    assert_eq!(info.personality_slot(2), None);
}

/// A pc before its page's first entry belongs to the previous page's last
/// function, as in the flat index.
#[test]
fn pc_before_a_pages_first_entry_reads_the_previous_page() {
    let mut bytes = two_pages();
    put_u32(&mut bytes, 132, 0x10);
    check(&bytes, 0x1000);
    let info = UnwindInfo::new(&bytes, 0x1000).unwrap();
    assert_eq!(
        info.function_for(0x1205),
        Some((0x1110, FRAME_PERSONALITY_1))
    );
}

/// An encoding index past the page's local array declines that function
/// alone (the flat index dropped the whole section).
#[test]
fn bad_compressed_encoding_index_declines_its_function() {
    let mut bytes = two_pages();
    put_u32(&mut bytes, 140, (5 << 24) | 0x80);
    let info = UnwindInfo::new(&bytes, 0x1000).unwrap();
    assert_eq!(info.function_for(0x1290), None);
    assert_eq!(info.function_for(0x1250), Some((0x1240, DWARF_LOCAL)));
}

#[test]
fn rejects_overflowing_header_table_ranges() {
    let mut bytes = vec![0; 28];
    put_u32(&mut bytes, 0, 1);
    put_u32(&mut bytes, 4, u32::MAX);
    put_u32(&mut bytes, 8, u32::MAX);
    assert!(UnwindInfo::new(&bytes, 0).is_none());
    check(&bytes, 0);
}

#[test]
fn rejects_out_of_bounds_first_level_index() {
    let mut bytes = vec![0; 40];
    put_u32(&mut bytes, 0, 1);
    put_u32(&mut bytes, 4, 28);
    put_u32(&mut bytes, 12, 28);
    put_u32(&mut bytes, 20, 28);
    put_u32(&mut bytes, 24, 2);
    assert!(UnwindInfo::new(&bytes, 0).is_none());
    check(&bytes, 0);
}

#[test]
fn rejects_out_of_bounds_lsda_and_page_ranges() {
    let mut bad_lsda = regular_page();
    put_u32(&mut bad_lsda, 36, 80);
    put_u32(&mut bad_lsda, 48, 88);
    assert!(UnwindInfo::new(&bad_lsda, 0).is_none());
    check(&bad_lsda, 0);

    let mut bad_page = regular_page();
    put_u16(&mut bad_page, 58, 2);
    assert!(UnwindInfo::new(&bad_page, 0).is_none());
    check(&bad_page, 0);
}

/// Real arm64 sections (`__TEXT,__unwind_info` extracted from Mach-O
/// files: C++, Rust with LSDAs, Chromium) in the directory
/// `PERRY_UNWIND_INFO_SAMPLES`, one raw section per `*.ui` file.
#[test]
#[ignore = "needs PERRY_UNWIND_INFO_SAMPLES"]
fn sample_sections_match_the_flat_index() {
    let dir = std::env::var("PERRY_UNWIND_INFO_SAMPLES").expect("PERRY_UNWIND_INFO_SAMPLES");
    let mut sections = 0;
    for entry in std::fs::read_dir(dir).expect("samples dir") {
        let path = entry.expect("entry").path();
        if path.extension().is_none_or(|e| e != "ui") {
            continue;
        }
        let bytes = std::fs::read(&path).expect("read sample");
        let (functions, with_lsda) = check(&bytes, 0x1_0000_0000);
        eprintln!(
            "{}: {functions} functions, {with_lsda} with an LSDA",
            path.display()
        );
        assert!(functions > 0, "{} parsed to nothing", path.display());
        sections += 1;
    }
    assert!(sections > 0, "no *.ui samples");
}

/// Every image loaded into this test process: the sections the walker
/// reads on macOS.
#[cfg(target_os = "macos")]
#[test]
fn loaded_images_match_the_flat_index() {
    use core::ffi::{c_char, c_ulong};
    unsafe extern "C" {
        fn _dyld_image_count() -> u32;
        fn _dyld_get_image_header(idx: u32) -> *const libc::c_void;
        fn getsectiondata(
            mhp: *const libc::c_void,
            segname: *const c_char,
            sectname: *const c_char,
            size: *mut c_ulong,
        ) -> *mut u8;
    }
    let (mut images, mut functions) = (0, 0);
    for i in 0..unsafe { _dyld_image_count() } {
        let hdr = unsafe { _dyld_get_image_header(i) };
        if hdr.is_null() {
            continue;
        }
        let mut size: c_ulong = 0;
        let ui = unsafe {
            getsectiondata(
                hdr,
                c"__TEXT".as_ptr(),
                c"__unwind_info".as_ptr(),
                &mut size,
            )
        };
        if ui.is_null() || size == 0 {
            continue;
        }
        let bytes = unsafe { core::slice::from_raw_parts(ui as *const u8, size as usize) };
        functions += check(bytes, hdr as u64).0;
        images += 1;
    }
    assert!(
        images > 0 && functions > 0,
        "no __unwind_info in any loaded image"
    );
}
