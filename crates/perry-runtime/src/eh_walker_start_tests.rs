use super::*;
use std::sync::atomic::Ordering;

#[test]
fn function_start_uses_direct_tables_and_real_gimli_for_unusual_encoding() {
    let _loader = crate::test_support::loaded_objects_test_lock();
    let pc = function_start_uses_direct_tables_and_real_gimli_for_unusual_encoding as *const ()
        as u64
        + 1;
    let walker = Walker::build().expect("walker");
    let mut image = walker
        .images
        .into_iter()
        .find(|image| (image.image.text_addr..image.image.text_end).contains(&pc))
        .expect("test image");
    let expected = gimli_function_start(&image, pc).expect("test FDE");
    let before = FUNCTION_START_GIMLI_FALLBACKS.load(Ordering::Relaxed);
    assert_eq!(
        direct_function_start(&image.image, pc),
        Some(Some(expected))
    );
    assert_eq!(image_function_start(&image, pc), Some(expected));
    assert_eq!(
        FUNCTION_START_GIMLI_FALLBACKS.load(Ordering::Relaxed),
        before
    );
    let function = hdr_function(&image.image.cfi_tables(), pc, &mut CieMemo::default())
        .unwrap()
        .unwrap();
    // Valid DWARF, deliberately outside the direct decoder's sdata4 table:
    // absolute 64-bit pointers and an unsigned 64-bit entry count.
    let mut header = vec![1, 0, 4, 4];
    header.extend_from_slice(&image.image.eh_frame_addr.to_le_bytes());
    header.extend_from_slice(&1_u64.to_le_bytes());
    header.extend_from_slice(&function.start.to_le_bytes());
    header.extend_from_slice(&function.address.to_le_bytes());
    let header = Box::leak(header.into_boxed_slice());
    image.image.hdr_addr = header.as_ptr() as u64;
    image.image.hdr_bytes = header;
    image.bases = image.bases.clone().set_eh_frame_hdr(image.image.hdr_addr);
    image.image.hdr = Some(
        gimli::EhFrameHdr::new(header, NativeEndian)
            .parse(&image.bases, 8)
            .expect("unusual header"),
    );
    assert_eq!(
        direct_function_start(&image.image, pc),
        None,
        "must decline the unusual encoding"
    );
    assert_eq!(image_function_start(&image, pc), Some(expected));
    assert_eq!(
        FUNCTION_START_GIMLI_FALLBACKS.load(Ordering::Relaxed),
        before + 1,
        "real gimli fallback must execute"
    );
    eprintln!(
        "direct lookup matched gimli; unusual 64-bit header executed exactly one real gimli fallback"
    );
}

// Two functions with FDEs and, between them, a leaf without one: what
// `perry_gc_effects::callsite_cfi` leaves of a leaf function. One section, so
// the linker keeps them adjacent.
core::arch::global_asm!(
    ".pushsection .text.perry_cfi_gap,\"ax\",@progbits",
    ".p2align 4",
    ".globl perry_cfi_gap_before",
    "perry_cfi_gap_before:",
    ".cfi_startproc",
    "nop",
    "ret",
    ".cfi_endproc",
    ".globl perry_cfi_gap_leaf",
    "perry_cfi_gap_leaf:",
    ".fill 8, 1, 0x90",
    "ret",
    ".globl perry_cfi_gap_after",
    "perry_cfi_gap_after:",
    ".cfi_startproc",
    "nop",
    "ret",
    ".cfi_endproc",
    ".popsection",
);

unsafe extern "C" {
    fn perry_cfi_gap_before();
    fn perry_cfi_gap_leaf();
    fn perry_cfi_gap_after();
}

/// No reader of the tables widens a function over a leaf that follows it.
#[cfg(target_env = "gnu")]
#[test]
fn a_dropped_leaf_belongs_to_no_function() {
    let _loader = crate::test_support::loaded_objects_test_lock();
    let before = perry_cfi_gap_before as *const () as u64;
    let leaf = perry_cfi_gap_leaf as *const () as u64;
    let after = perry_cfi_gap_after as *const () as u64;
    assert_eq!((leaf, after), (before + 2, leaf + 9));
    let walker = Walker::build().expect("walker");
    let image = walker.image_for(leaf).expect("test image");
    let tables = image.image.cfi_tables();
    let runtime = gc_cfi_object(leaf);
    let mut stack = [0u64; 8];
    stack[0] = 0x1234;
    let sp = stack.as_ptr() as u64;
    let step = |site: u64| {
        gc_cfi_step(
            site + 1,
            sp,
            0,
            sp,
            sp + 64,
            &runtime,
            &mut GcCfiScratch::default(),
        )
    };
    // The header alone does name the function before the leaf.
    let rel = leaf as i64 - tables.hdr_addr as i64;
    let (nearest, _) = hdr_search(tables.hdr, rel).unwrap().unwrap();
    assert_eq!((tables.hdr_addr as i64 + nearest) as u64, before);
    for (site, function) in [
        (before, Some((before, leaf))),
        (leaf - 1, Some((before, leaf))),
        (leaf, None),
        (leaf + 5, None),
        (after - 1, None),
        (after, Some((after, after + 2))),
        (after + 1, Some((after, after + 2))),
    ] {
        let start = function.map(|f| f.0);
        // `Error.stack`: the frame's function and its row.
        let direct = hdr_function(&tables, site, &mut CieMemo::default()).expect("readable");
        assert_eq!(direct.map(|f| (f.start, f.end)), function, "{site:#x}");
        assert_eq!(direct_function_start(&image.image, site), Some(start));
        assert_eq!(gimli_function_start(image, site), start);
        let row = direct_row(&image.image, site, &mut CieMemo::default()).unwrap();
        assert_eq!(row == Row::NoFde, function.is_none(), "{site:#x}");
        // The exception transport.
        assert_eq!(image.header_fde(site).is_ok(), function.is_some());
        assert_eq!(image.decode_site(site).row.is_some(), function.is_some());
        // The collector: its step and the ranges that end its walk.
        assert_eq!(cfi_function_extent(site), function);
        let caller = GcCfiStep::Caller {
            pc: 0x1234,
            rsp: sp + 8,
            rbp: 0,
        };
        let expected = function.map_or(GcCfiStep::Unreadable, |_| caller);
        assert_eq!(step(site), expected, "{site:#x}");
    }
}
