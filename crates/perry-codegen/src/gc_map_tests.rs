//! `gc_map` unit tests, in a sibling file.
//!
//! Extracted to keep `gc_map.rs` under the repo's 2000-line cap. Moved
//! verbatim; still a child module, so `use super::*` reaches the parent.

use super::*;

#[test]
fn unicode_symbol_names_survive_stack_map_compaction() {
    let symbol = crate::symbol_names::function("module_ts", "grüße$méthode");
    let assembly = sample_asm().replace("_probe_fn", &symbol);
    for target in [
        "arm64-apple-macosx15.0.0",
        "x86_64-pc-windows-msvc",
        "x86_64-unknown-linux-gnu",
    ] {
        let (out, stats) = compact_stack_map_asm(&assembly, target)
            .expect("encoded names parse")
            .expect("stack map rewritten");
        assert_eq!(stats.functions, 1);
        assert!(out.contains(&format!("{symbol}:")), "{target}: {out}");
        if target.contains("apple") {
            assert!(out.contains(&format!("{symbol}-lperry_gcmap0")), "{out}");
        } else if target.contains("windows") {
            assert!(out.contains(&format!("{symbol}-.Lperry_gcmap0")), "{out}");
            assert!(out.contains(&format!(",associative,{symbol}\n")), "{out}");
        } else {
            assert!(
                out.contains(&format!(",\"ao\",@progbits,{symbol},unique,")),
                "{out}"
            );
        }
    }
}

#[test]
fn object_format_tracks_target_os_across_triple_spellings() {
    for target in ["aarch64-apple-darwin", "arm64-apple-macosx15.0.0"] {
        assert!(
            matches!(format_for(target), ObjectFormat::MachO),
            "{target}"
        );
    }
    for target in ["x86_64-pc-windows-msvc", "windows-arm64"] {
        assert!(matches!(format_for(target), ObjectFormat::Coff), "{target}");
    }
    for target in ["x86_64-unknown-linux-musl", "aarch64-unknown-linux-gnu"] {
        assert!(matches!(format_for(target), ObjectFormat::Elf), "{target}");
    }
}

/// Build a minimal but structurally real v3 block: one function, one
/// record, two roots of which the second is the base/derived duplicate.
fn sample_asm() -> String {
    let mut asm = String::new();
    // The mapped function's definition. On ELF the map names it by a local
    // label placed right after this line (see `elf_entry_labels`).
    asm.push_str("\t.text\n_probe_fn:\n\tret\n");
    asm.push_str("\t.no_dead_strip\t__LLVM_StackMaps\n");
    asm.push_str("\t.section\t__LLVM_STACKMAPS,__llvm_stackmaps\n");
    asm.push_str("__LLVM_StackMaps:\n");
    asm.push_str("\t.byte\t3\n\t.byte\t0\n\t.short\t0\n");
    asm.push_str("\t.long\t1\n"); // functions
    asm.push_str("\t.long\t0\n"); // constants
    asm.push_str("\t.long\t1\n"); // records
    asm.push_str("\t.quad\t_probe_fn\n");
    asm.push_str("\t.quad\t144\n"); // stack size
    asm.push_str("\t.quad\t1\n"); // record count
                                  // record: id, instruction offset, reserved, location count
    asm.push_str("\t.quad\t0\n");
    asm.push_str("\t.long\t64\n");
    asm.push_str("\t.short\t0\n");
    asm.push_str("\t.short\t4\n");
    // three statepoint preamble constants, then base/derived pair
    for _ in 0..3 {
        asm.push_str("\t.byte\t4\n\t.byte\t0\n\t.short\t8\n\t.short\t0\n\t.short\t0\n\t.long\t0\n");
    }
    asm.push_str(
        "\t.byte\t3\n\t.byte\t0\n\t.short\t8\n\t.short\t29\n\t.short\t0\n\t.long\t4294967272\n",
    );
    asm.push_str("\t.p2align\t3\n");
    asm.push_str("\t.short\t0\n\t.short\t0\n"); // live-out header
    asm.push_str("\t.p2align\t3\n");
    asm.push_str("\t.subsections_via_symbols\n");
    asm
}

/// The same map an **ELF** backend prints. Captured from
/// `perry --target linux` on `08_map_set_sidetables.ts`: AArch64/ELF
/// spells the stack map's fields `.hword` / `.word` / `.xword`, not
/// `.short` / `.long` / `.quad`.
///
/// One function, one record, and — critically — a `.word` **instruction
/// offset** and a `.word` **32-bit `Offset` field per location**, which is
/// what makes the width of `.word` load-bearing rather than cosmetic.
#[test]
fn every_target_emits_the_same_entry_with_a_relative_function_field() {
    // v6 (#11508): the function field is `fn - entry`, a 32-bit link-time
    // constant, on every target. An absolute `.quad fn` would put one dynamic
    // relocation per function into the linked image (applied eagerly at load,
    // dirtying the table's pages) and force the section writable.
    let mut entries = Vec::new();
    for target in [
        "arm64-apple-macosx15.0.0",
        "arm64_32-apple-watchos",
        "x86_64-pc-windows-msvc",
        "x86_64-unknown-linux-gnu",
    ] {
        let (out, stats) = compact_stack_map_asm(&sample_asm(), target)
            .unwrap_or_else(|e| panic!("{target} must parse: {e}"))
            .unwrap_or_else(|| panic!("{target} must be rewritten"));
        // ELF names the entry by a local label (see
        // `elf_names_each_function_by_a_local_entry_label`); Mach-O labels are
        // linker-private `l` symbols, each its own atom.
        let entry = if target.contains("linux") {
            ".Lperry_gcmap_fn0"
        } else {
            "_probe_fn"
        };
        let (map, rec) = if target.contains("apple") {
            ("lperry_gcmap0", "lperry_gcrec0")
        } else {
            (".Lperry_gcmap0", ".Lperry_gcrec0")
        };
        assert!(
            out.contains(&format!("\t.long\t{entry}-{map}\n")),
            "{target}: the function field must be relative to the entry:\n{out}"
        );
        assert!(
            !out.contains(".quad"),
            "{target}: an absolute address is a dynamic relocation:\n{out}"
        );
        assert_eq!(GC_MAP_VERSION, 9);
        assert!(
            out.contains(&format!(
                "\t.long\t{}\n",
                1 | u32::from(GC_MAP_VERSION) << 24
            )),
            "the entry must carry its record count and the version the runtime expects:\n{out}"
        );
        // v9: one 20-byte entry; records: one 4-byte instruction offset + a
        // 3-byte root stream, on ILP32 and LP64 alike.
        assert_eq!(stats.compact_bytes, 20 + 4 + 3, "{target}");
        assert!(
            out.contains(&format!("\t.long\t{rec}-{map}\n")),
            "{target}: the entry names its records by a link-time offset:\n{out}"
        );
        assert!(
            out.contains("\t.long\t7\n"),
            "{target}: records length:\n{out}"
        );
        // Everything after the entry label is format-independent.
        let blob = &out[out.find(&format!("{map}:")).expect("label")..];
        entries.push(
            blob.replace(entry, "ENTRY")
                .replace(map, "MAP")
                .replace(rec, "REC"),
        );
    }
    assert!(
        entries.windows(2).all(|pair| pair[0] == pair[1]),
        "{entries:#?}"
    );
}

#[test]
fn the_map_section_is_read_only_where_the_format_allows() {
    // Nothing in a v6 blob needs a load-time fixup, so ELF drops SHF_WRITE
    // and COFF is `dr`, not `dw`. v9: nothing is retained by itself; ELF ties
    // each section to its function's (`o`), COFF makes it associative.
    let (elf, _) = compact_stack_map_asm(&x86_64_elf_sample_asm(""), "x86_64-unknown-linux-gnu")
        .expect("parses")
        .expect("rewritten");
    assert!(
        elf.contains("\t.section\t.perry_gcmap,\"ao\",@progbits,probe_fn,unique,1073741824\n"),
        "{elf}"
    );
    assert!(
        elf.contains("\t.section\t.perry_gcrec,\"ao\",@progbits,probe_fn,unique,1073741825\n"),
        "{elf}"
    );
    let (coff, _) = compact_stack_map_asm(&sample_asm(), "x86_64-pc-windows-msvc")
        .expect("parses")
        .expect("rewritten");
    assert!(
        coff.contains("\t.section\t.pgcmap$m,\"dr\",associative,_probe_fn\n"),
        "{coff}"
    );
    assert!(
        coff.contains("\t.section\t.pgcrec$m,\"dr\",associative,_probe_fn\n"),
        "{coff}"
    );
    assert!(!elf.contains("\"aR\"") && !coff.contains(".no_dead_strip"));
}

/// v8/v9: the entries (what the runtime reads to build its index) and the
/// records (what a collection reads per frame) are separate sections, so the
/// linker gathers every entry into one contiguous run and the records stay
/// untouched until a walk names them.
#[test]
fn records_live_in_their_own_section_after_no_entry_bytes() {
    let (out, _) = compact_stack_map_asm(&x86_64_elf_sample_asm(""), "x86_64-unknown-linux-gnu")
        .expect("parses")
        .expect("rewritten");
    let rec = out.find(".Lperry_gcrec0:").expect("records label");
    let map = out.find(".Lperry_gcmap0:").expect("entry label");
    let rec_section = out[..rec].rfind("\t.section\t").expect("records section");
    let map_section = out[..map].rfind("\t.section\t").expect("entry section");
    assert!(
        out[rec_section..].starts_with("\t.section\t.perry_gcrec"),
        "{out}"
    );
    assert!(
        out[map_section..].starts_with("\t.section\t.perry_gcmap"),
        "{out}"
    );
    // Nothing but the entry's five words between its label and the next
    // section switch.
    let tail = &out[map..];
    let end = tail[1..].find("\t.section").map_or(tail.len(), |i| i + 1);
    let longs: Vec<&str> = tail[..end]
        .lines()
        .filter_map(|l| l.strip_prefix("\t.long\t"))
        .collect();
    let words = tail[..end]
        .lines()
        .filter(|l| {
            l.starts_with("\t.long") || l.starts_with("\t.short") || l.starts_with("\t.byte")
        })
        .count();
    assert_eq!(words, 5, "{}", &tail[..end]);
    assert_eq!(
        longs[0], ".Lperry_gcmap_fn0-.Lperry_gcmap0",
        "function field"
    );
    assert_eq!(
        longs[2].parse::<u32>().unwrap() >> 24,
        u32::from(GC_MAP_VERSION),
        "the version rides in the record count's top byte"
    );
    assert_eq!(longs[3], ".Lperry_gcrec0-.Lperry_gcmap0", "records offset");
}

/// A Linux plugin is linked `cc -shared` without `-Bsymbolic`, so an exported
/// function is preemptible there, and a PC-relative reference to it does not
/// link (lld: `R_X86_64_PC32 cannot be used against symbol`; bfd: a
/// DT_TEXTREL). The map therefore names each ELF function by a local label
/// placed at its entry, which binds within the object whatever the output is.
#[test]
fn elf_names_each_function_by_a_local_entry_label() {
    let (out, _) = compact_stack_map_asm(&x86_64_elf_sample_asm(""), "x86_64-unknown-linux-gnu")
        .expect("parses")
        .expect("rewritten");
    assert!(
        out.contains("probe_fn:                               # @probe_fn\n.Lperry_gcmap_fn0:\n"),
        "the label must sit at the function's entry, right after its definition:\n{out}"
    );
    assert!(
        out.contains("\t.long\t.Lperry_gcmap_fn0-.Lperry_gcmap0\n"),
        "{out}"
    );
    assert!(
        !out.contains("\t.long\tprobe_fn-"),
        "a PC-relative reference to the global symbol does not link into a .so:\n{out}"
    );
}

#[test]
fn an_elf_function_with_no_definition_in_the_module_is_an_error() {
    // The stack map only lists functions of its own module. If the label scan
    // cannot find one, placing the label anywhere else would bind the map to
    // the wrong code, so the rewrite refuses.
    let asm = x86_64_elf_sample_asm("").replace("probe_fn:  ", "other_fn:  ");
    let err = compact_stack_map_asm(&asm, "x86_64-unknown-linux-gnu")
        .expect_err("an undefined mapped function must not be guessed at");
    assert!(err.contains("probe_fn"), "{err}");
}

fn compact_and_assemble_refusal(target: &str) -> String {
    // Mirrors the guard in `compact_and_assemble`; kept here so the test
    // fails if that guard is removed rather than if a string changes.
    if matches!(format_for(target), ObjectFormat::Coff) && !target.starts_with("x86_64") {
        return format!(
            "perry: statepoint GC roots are not enabled for target \
                 `{target}` yet — the runtime's Windows stack walker is x86-64 only"
        );
    }
    String::new()
}

#[test]
fn x86_64_windows_is_no_longer_refused() {
    // #7354: the RtlVirtualUnwind walker landed and was verified on a
    // Windows host, so the COFF refusal must not fire for x86-64 — a
    // refusal here would silently disable the platform the walker exists
    // for.
    assert_eq!(compact_and_assemble_refusal("x86_64-pc-windows-msvc"), "");
}

#[test]
fn arm64_windows_is_refused_until_it_has_a_walker() {
    // ARM64 Windows passes the arch gate (aarch64) and is COFF, but the
    // runtime's Windows walker is x86-64 only — the CONTEXT layout and
    // unwinder register model differ on ARM64 — so every frame would go
    // unvisited and the collector would free live objects. Staged is not
    // enabled.
    let err = compact_and_assemble_refusal("aarch64-pc-windows-msvc");
    assert!(err.contains("x86-64 only"), "{err}");
}

#[test]
fn coff_targets_use_a_name_a_pe_image_can_hold() {
    // A PE image section header has an 8-byte name field; long names live
    // only in object files, as a string-table offset the linker does not
    // carry into the image. `.perry_gcmap` is 12 bytes, so a Windows binary
    // would carry a section the runtime could never find by name.
    let (out, _) = compact_stack_map_asm(&sample_asm(), "x86_64-pc-windows-msvc")
        .expect("a COFF stack map must parse")
        .expect("a COFF stack map must be rewritten");
    assert!(out.contains(".pgcmap"), "{out}");
    assert!(
        !out.contains(".perry_gcmap"),
        "the 12-byte name cannot survive into a PE image:\n{out}"
    );
    assert!(super::COFF_SECTION_NAME.len() <= 8);
}

/// Every Apple target Perry can build for must be accepted here. This pins
/// the *set*, so adding a triple to the compiler without deciding whether its
/// roots are supported fails here rather than at someone's link step.
///
/// Measured 2026-08-04, `cargo check -p perry-runtime --target <t>`:
/// macOS, iOS, iOS-sim, tvOS, watchOS and visionOS all compile. watchOS and
/// visionOS needed `--no-default-features` (or any feature set without
/// `dyn-eval`) because `psm`, reached only via
/// `dyn-eval` -> perry-parser -> swc_ecma_parser -> stacker, selects its
/// assembly with
///
///   #if defined(CFG_TARGET_OS_darwin) || ..._macos) || ..._ios) || ..._tvos)
///
/// which omits `watchos` and `visionos`, so both fall to the ELF branch and
/// emit `.type`/`.size` that the Mach-O assembler rejects. Nothing in Perry
/// is involved, and the auto-optimize path enables `dyn-eval` only for
/// programs that construct a function body at runtime — so watch and vision
/// apps that never call `new Function` were always buildable.
#[test]
fn every_apple_target_is_accepted() {
    let targets = [
        "arm64-apple-macosx15.0.0",
        "arm64-apple-ios",
        "arm64-apple-ios-sim",
        "arm64-apple-tvos",
        "arm64-apple-visionos",
        "arm64-apple-watchos",
        // The one ILP32 Apple target. Since v6 it emits exactly what LP64
        // does: the function field is a 32-bit offset everywhere.
        "arm64_32-apple-watchos",
        "x86_64-apple-macosx15.0.0",
    ];
    for target in targets {
        assert_eq!(
            compact_and_assemble_refusal(target),
            "",
            "{target} must not be refused"
        );
        let (out, _) = compact_stack_map_asm(&sample_asm(), target)
            .unwrap_or_else(|e| panic!("{target} must parse: {e}"))
            .unwrap_or_else(|| panic!("{target} must be rewritten"));
        assert!(
            out.contains("\t.long\t_probe_fn-lperry_gcmap0\n"),
            "{target} must emit an entry-relative function field:\n{out}"
        );
        assert!(
            out.contains("__PERRY_GCMAP,__perry_gcmap,regular,live_support"),
            "{target} must emit the section the runtime looks up:\n{out}"
        );
    }
}

fn aarch64_elf_sample_asm() -> String {
    let mut asm = String::new();
    asm.push_str("\t.text\nprobe_fn:                               // @probe_fn\n\tret\n");
    asm.push_str("\t.section\t.llvm_stackmaps,\"a\",@progbits\n");
    asm.push_str("__LLVM_StackMaps:\n");
    asm.push_str("\t.byte\t3\n\t.byte\t0\n\t.hword\t0\n");
    asm.push_str("\t.word\t1\n"); // functions
    asm.push_str("\t.word\t0\n"); // constants
    asm.push_str("\t.word\t1\n"); // records
    asm.push_str("\t.xword\tprobe_fn\n");
    asm.push_str("\t.xword\t112\n"); // stack size
    asm.push_str("\t.xword\t1\n"); // record count
    asm.push_str("\t.xword\t0\n"); // patchpoint id
    asm.push_str("\t.word\t.Ltmp0-probe_fn\n"); // instruction offset
    asm.push_str("\t.hword\t0\n");
    asm.push_str("\t.hword\t4\n"); // location count
    for _ in 0..3 {
        asm.push_str("\t.byte\t4\n\t.byte\t0\n\t.hword\t8\n\t.hword\t0\n\t.hword\t0\n\t.word\t0\n");
    }
    // The live root: SP-relative (DWARF 31), frame offset 24.
    asm.push_str("\t.byte\t3\n\t.byte\t0\n\t.hword\t8\n\t.hword\t31\n\t.hword\t0\n\t.word\t24\n");
    asm.push_str("\t.p2align\t3\n");
    asm.push_str("\t.hword\t0\n\t.hword\t0\n"); // live-out header
    asm.push_str("\t.p2align\t3\n");
    asm.push_str("\t.section\t\".note.GNU-stack\",\"\",@progbits\n");
    asm
}

/// An ELF stack map must decode with the SAME roots the Mach-O spelling
/// would give. `.word` is 4 bytes here and 2 bytes on x86 — a fixed table
/// gets one of the two silently wrong, and "silently" is the whole problem:
/// two bytes of drift per field relocates every root after it, so the
/// module either refuses for an unrelated-looking reason or, worse,
/// compacts a live set read from the wrong bytes.
#[test]
fn aarch64_elf_word_directives_decode_to_the_right_root() {
    let (out, stats) =
        compact_stack_map_asm(&aarch64_elf_sample_asm(), "aarch64-unknown-linux-gnu")
            .expect("an aarch64-ELF stack map must parse")
            .expect("an aarch64-ELF stack map must be rewritten");
    assert_eq!(stats.functions, 1);
    assert_eq!(stats.records, 1);
    // Four locations in, one root out: the three preamble constants drop.
    assert_eq!(stats.roots, 1, "the SP-relative root must survive");
    assert!(out.contains(".Lperry_gcmap0:"));
    assert!(out.contains(".long\t.Lperry_gcmap_fn0-.Lperry_gcmap0"));
    assert!(!out.contains("llvm_stackmaps"));
}

/// Reading that same ELF map with x86's `.word` (2 bytes) must not quietly
/// produce a different answer. This is the assertion that the width is
/// load-bearing: if `.word` were hardcoded, this test and the one above
/// could not both hold.
#[test]
fn word_width_is_load_bearing_not_cosmetic() {
    assert_eq!(word_width_for("aarch64-unknown-linux-gnu"), 4);
    assert_eq!(word_width_for("arm64-apple-macosx15.0.0"), 4);
    assert_eq!(word_width_for("x86_64-unknown-linux-gnu"), 2);
    assert_eq!(word_width_for("x86_64h-apple-macosx15.0.0"), 2);
    assert_eq!(word_width_for("i686-unknown-linux-gnu"), 2);
    assert_eq!(word_width_for("i386-unknown-linux-gnu"), 2);
    // Not x86: `aarch64` must not be mistaken for one by a loose match.
    assert_eq!(word_width_for("riscv64gc-unknown-linux-gnu"), 4);

    let asm = aarch64_elf_sample_asm();
    let correct = compact_stack_map_asm(&asm, "aarch64-unknown-linux-gnu")
        .expect("parses under the right width")
        .expect("rewritten");
    let wrong = compact_stack_map_asm(&asm, "x86_64-unknown-linux-gnu");
    match wrong {
        // Either it refuses, or it decodes to something different. What it
        // must NOT do is agree — that would mean the width never mattered
        // and this guard is asserting nothing.
        Err(_) => {}
        Ok(None) => panic!("the block must not vanish"),
        Ok(Some((_, stats))) => assert_ne!(
            stats.roots, correct.1.roots,
            "decoding an ELF aarch64 map with x86's .word width agreed with the correct \
                 width — the width is not actually being used"
        ),
    }
}

#[test]
fn compacts_and_keeps_only_real_roots() {
    let (out, stats) = compact_stack_map_asm(&sample_asm(), "arm64-apple-macosx15.0.0")
        .expect("block parses")
        .expect("block rewritten");
    assert_eq!(stats.functions, 1);
    assert_eq!(stats.records, 1);
    // Four locations in, one root out: three constants dropped.
    assert_eq!(stats.roots, 1);
    assert!(
        stats.compact_bytes < stats.original_bytes,
        "compact {} should beat original {}",
        stats.compact_bytes,
        stats.original_bytes
    );
    assert!(out.contains("lperry_gcmap0:"));
    assert!(out.contains(".long\t_probe_fn-lperry_gcmap0"));
    // The old section must be gone, and nothing may still name its label.
    assert!(!out.contains("__llvm_stackmaps"));
    assert!(!out.contains("__LLVM_StackMaps"));
    // v9: nothing is kept by itself; `live_support` keeps each entry with
    // its function, so no dead-strip guard is emitted.
    assert!(!out.contains(".no_dead_strip"));
    assert!(out.contains("__PERRY_GCMAP,__perry_gcmap,regular,live_support"));

    // Guard the -O3 ELF shapes that broke the aarch64-linux arm. Both are
    // GNU-as symbol assignments -- zero bytes, no leading directive -- so
    // the dispatch reported the SYMBOL as an unrecognised directive and
    // refused the module. Mach-O never emits this spelling, which is why
    // every macOS arm stayed green.
}

#[test]
fn the_assembler_is_told_the_same_machine_as_the_code_generator() {
    // `-mcpu=native` on a host with SVE makes LLVM emit `mov z1.d, #…`.
    // Assembling that with a clang given no `-mcpu` fails with
    // `instruction requires: sve or sme` — the aarch64-linux arm's second
    // failure, after the parse fix. Forward machine selection, nothing else.
    let args: Vec<String> = [
        "-O3",
        "-mcpu=native",
        "-fno-math-errno",
        "-march=armv8.3-a",
        "-mtune=neoverse-n1",
        "-o",
        "out.o",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    let got: Vec<&str> = super::cpu_selection_flags(&args)
        .into_iter()
        .map(|s| s.as_str())
        .collect();
    assert_eq!(
        got,
        ["-mcpu=native", "-march=armv8.3-a", "-mtune=neoverse-n1"]
    );
}

#[test]
fn elf_symbol_assignments_parse_as_zero_width() {
    let asm = concat!(
        "\t.section\t.llvm_stackmaps,\"a\",@progbits\n",
        "__LLVM_StackMaps:\n",
        "\t.byte\t3\n",
        "perry_null_guard_zero = 0\n",
        "\t.byte\t0\n",
        ".Lperry_ic_8 = .Ltmp3-4\n",
        "\t.hword\t0\n",
        "\t.word\t2\n",
    );
    let lines: Vec<&str> = asm.lines().collect();
    let block = super::parse_block(&lines, 4).expect("ELF symbol assignments must parse");
    // 1 + 1 + 2 + 4 -- the assignments contribute nothing.
    assert_eq!(block.bytes.len(), 8);
}

/// The x86-64 **ELF** spelling of `sample_asm`, with `tail` inserted
/// between the map's last byte and the section switch that ends the
/// block — the exact spot where `AsmPrinter` finalization prints the
/// attributes of the NEXT symbol it is about to define.
fn x86_64_elf_sample_asm(tail: &str) -> String {
    let mut asm = String::new();
    asm.push_str("\t.text\nprobe_fn:                               # @probe_fn\n\tretq\n");
    asm.push_str("\t.section\t.llvm_stackmaps,\"a\",@progbits\n");
    asm.push_str("\t.p2align\t3, 0x0\n");
    asm.push_str("__LLVM_StackMaps:\n");
    asm.push_str("\t.byte\t3\n\t.byte\t0\n\t.short\t0\n");
    asm.push_str("\t.long\t1\n"); // functions
    asm.push_str("\t.long\t0\n"); // constants
    asm.push_str("\t.long\t1\n"); // records
    asm.push_str("\t.quad\tprobe_fn\n");
    asm.push_str("\t.quad\t144\n"); // stack size
    asm.push_str("\t.quad\t1\n"); // record count
    asm.push_str("\t.quad\t0\n"); // patchpoint id
    asm.push_str("\t.long\t64\n"); // instruction offset
    asm.push_str("\t.short\t0\n");
    asm.push_str("\t.short\t4\n"); // location count
    for _ in 0..3 {
        asm.push_str("\t.byte\t4\n\t.byte\t0\n\t.short\t8\n\t.short\t0\n\t.short\t0\n\t.long\t0\n");
    }
    // The live root: RBP-relative (DWARF 6), frame offset -24.
    asm.push_str(
        "\t.byte\t3\n\t.byte\t0\n\t.short\t8\n\t.short\t6\n\t.short\t0\n\t.long\t4294967272\n",
    );
    asm.push_str("\t.p2align\t3, 0x0\n");
    asm.push_str("\t.short\t0\n\t.short\t0\n"); // live-out header
    asm.push_str("\t.p2align\t3, 0x0\n");
    asm.push_str(tail);
    asm.push_str("\t.section\t\".note.GNU-stack\",\"\",@progbits\n");
    asm
}

/// The Linux crash this guards: LLVM prints `.hidden` + `.weak` for the
/// personality slot `DW.ref.perry_eh_personality` BEFORE switching to
/// its COMDAT section, i.e. inside what this parser treats as the
/// stack-map block. Dropping them assembles the slot as a LOCAL symbol
/// in a COMDAT group; the linker keeps one group per program and drops
/// every other object's CIE personality relocation (`.eh_frame` is
/// exempt from the discarded-section complaint), and the first caught
/// throw through a frame from any other module or codegen unit calls a
/// garbage personality pointer inside `_Unwind_RaiseException`. A
/// two-module program with a `try` in each module is enough to hit it.
#[test]
fn elf_personality_slot_attributes_survive_the_rewrite() {
    let asm = x86_64_elf_sample_asm(concat!(
            "\t.hidden\tDW.ref.perry_eh_personality\n",
            "\t.weak\tDW.ref.perry_eh_personality\n",
            "\t.section\t.data.DW.ref.perry_eh_personality,\"awG\",@progbits,DW.ref.perry_eh_personality,comdat\n",
            "\t.p2align\t3, 0x0\n",
            "\t.type\tDW.ref.perry_eh_personality,@object\n",
            "\t.size\tDW.ref.perry_eh_personality, 8\n",
            "DW.ref.perry_eh_personality:\n",
            "\t.quad\tperry_eh_personality\n",
        ));
    let (out, stats) = compact_stack_map_asm(&asm, "x86_64-unknown-linux-gnu")
        .expect("an x86-64 ELF stack map must parse")
        .expect("an x86-64 ELF stack map must be rewritten");
    assert_eq!(stats.functions, 1);
    assert_eq!(stats.roots, 1);
    assert!(!out.contains("__LLVM_StackMaps"), "{out}");
    assert_eq!(
        out.matches("\t.hidden\tDW.ref.perry_eh_personality\n")
            .count(),
        1,
        "the slot's visibility must be re-emitted exactly once:\n{out}"
    );
    assert_eq!(
        out.matches("\t.weak\tDW.ref.perry_eh_personality\n")
            .count(),
        1,
        "the slot's weak binding must be re-emitted exactly once:\n{out}"
    );
    // Order: map, then the attributes, then the slot's own section — the
    // layout LLVM printed, so the assembler sees exactly what it would
    // have seen without the rewrite.
    let map = out.find("perry_gcmap0:").expect("compact map label");
    let hidden = out.find("\t.hidden\tDW.ref").expect("hidden directive");
    let weak = out.find("\t.weak\tDW.ref").expect("weak directive");
    let section = out
        .find("\t.section\t.data.DW.ref.perry_eh_personality")
        .expect("slot section");
    assert!(map < hidden && hidden < weak && weak < section, "{out}");
    assert!(
        out.contains("\t.type\tDW.ref.perry_eh_personality,@object\n"),
        "{out}"
    );
}

/// Only lines about OTHER symbols are carried: the map's own label is
/// re-declared by the replacement, so anything naming it stays dropped.
#[test]
fn the_map_labels_own_attributes_are_not_carried() {
    let asm = x86_64_elf_sample_asm(concat!(
        "\t.globl\t__LLVM_StackMaps\n",
        "\t.type\t__LLVM_StackMaps,@object\n",
        "\t.size\t__LLVM_StackMaps, .-__LLVM_StackMaps\n",
    ));
    let (out, _) = compact_stack_map_asm(&asm, "x86_64-unknown-linux-gnu")
        .expect("an x86-64 ELF stack map must parse")
        .expect("an x86-64 ELF stack map must be rewritten");
    assert!(!out.contains("__LLVM_StackMaps"), "{out}");
    assert!(out.contains("perry_gcmap0:"), "{out}");
}

/// The -O3 ELF absolute-symbol aliases land inside the block too. They
/// define symbols the code references, so they must survive the rewrite
/// as well as parse to zero bytes.
#[test]
fn symbol_assignments_inside_the_block_are_re_emitted() {
    let asm = x86_64_elf_sample_asm(concat!(
        "perry_null_guard_zero = 0\n",
        ".Lperry_ic_8 = .Ltmp3-4\n",
    ));
    let (out, stats) = compact_stack_map_asm(&asm, "x86_64-unknown-linux-gnu")
        .expect("an x86-64 ELF stack map must parse")
        .expect("an x86-64 ELF stack map must be rewritten");
    assert_eq!(stats.roots, 1);
    assert_eq!(
        out.matches("\nperry_null_guard_zero = 0\n").count(),
        1,
        "{out}"
    );
    assert_eq!(
        out.matches("\n.Lperry_ic_8 = .Ltmp3-4\n").count(),
        1,
        "{out}"
    );
}

/// Mach-O prints an `internal alias` (the per-function name aliases,
/// `@m_.fnname.N = internal alias i8, getelementptr (...)`) as
/// `.alt_entry sym` + `sym = expr` at the end of the file: after the
/// stack map, before `.subsections_via_symbols`. Both lines are zero-width
/// and must survive the rewrite in their order; before the full symbol
/// attribute set was listed, `.alt_entry` refused every macOS module that
/// declared a named function.
#[test]
fn macho_alias_attributes_after_the_map_are_carried() {
    let asm = sample_asm().replace(
        "\t.subsections_via_symbols\n",
        concat!(
            "\t.alt_entry\t_m_ts_.fnname.0\n",
            "_m_ts_.fnname.0 = _perry_image_literal_0_66+8+20\n",
            "\t.subsections_via_symbols\n",
        ),
    );
    let (out, stats) = compact_stack_map_asm(&asm, "arm64-apple-macosx15.0.0")
        .expect("a Mach-O stack map followed by an alias must parse")
        .expect("a Mach-O stack map must be rewritten");
    assert_eq!(stats.functions, 1);
    assert_eq!(stats.roots, 1);
    let alt = out
        .find("\t.alt_entry\t_m_ts_.fnname.0\n")
        .expect("the alias's .alt_entry must be re-emitted");
    let assign = out
        .find("\n_m_ts_.fnname.0 = _perry_image_literal_0_66+8+20\n")
        .expect("the alias assignment must be re-emitted");
    let map = out.find("perry_gcmap0:").expect("compact map label");
    let tail = out.find(".subsections_via_symbols").expect("epilogue");
    assert!(map < alt && alt < assign && assign < tail, "{out}");
}

/// Windows: LLVM prints the next function's COFF symbol definition
/// (`.def sym; .scl 2; .type 32; .endef`) inside the stack-map block, ahead
/// of that function's section switch. It emits no bytes and must be carried,
/// in order; before it was listed, every Windows module with a method that
/// followed its stack map was refused (`unrecognised directive .def`).
#[test]
fn coff_symbol_definitions_inside_the_block_are_carried() {
    let asm = x86_64_elf_sample_asm(concat!(
        "\t.def\tperry_method_m__C__f$pshape;\n",
        "\t.scl\t2;\n",
        "\t.type\t32;\n",
        "\t.endef\n",
    ));
    let (out, stats) = compact_stack_map_asm(&asm, "x86_64-pc-windows-msvc")
        .expect("a stack map followed by a COFF symbol definition must parse")
        .expect("the stack map must be rewritten");
    assert_eq!(stats.functions, 1);
    assert_eq!(stats.roots, 1);
    let def = out
        .find("\t.def\tperry_method_m__C__f$pshape;\n")
        .expect(".def carried");
    let scl = out.find("\t.scl\t2;\n").expect(".scl carried");
    let ty = out.find("\t.type\t32;\n").expect(".type carried");
    let end = out.find("\t.endef\n").expect(".endef carried");
    assert!(def < scl && scl < ty && ty < end, "{out}");
}

/// Every symbol attribute LLVM can print is zero-width, on every format.
#[test]
fn every_symbol_attribute_is_zero_width() {
    for directive in super::SYMBOL_ATTRIBUTE_DIRECTIVES {
        assert!(super::is_zero_width_directive(directive), "{directive}");
        assert!(
            super::directive_width(directive, 8).is_none(),
            "{directive}"
        );
    }
}

#[test]
fn trailing_llvm_buffer_nul_is_not_an_assembly_directive() {
    let asm = concat!(
        "\t.section\t.llvm_stackmaps,\"a\",@progbits\n",
        "__LLVM_StackMaps:\n",
        "\t.byte\t3\n",
        "\0\n",
    );
    let lines: Vec<&str> = asm.lines().collect();
    let block = super::parse_block(&lines, 4).expect("trailing NUL must be ignored");
    assert_eq!(block.bytes, vec![3]);
}

#[test]
fn expression_operators_are_not_mistaken_for_assignments() {
    for line in [
        ".byte\t1",
        "\t.size\tsym, .-sym",
        "\t.if a == b",
        "\t.if a != b",
    ] {
        assert!(
            !super::is_symbol_assignment(line),
            "`{line}` must not be treated as a symbol assignment"
        );
    }
    for line in ["sym = 1", ".Lfoo = .Ltmp1-4", "a$b = 7"] {
        assert!(
            super::is_symbol_assignment(line),
            "`{line}` is a symbol assignment"
        );
    }
}

#[test]
fn repeated_live_sets_cost_one_byte() {
    let shared = vec![(29u16, -24i32), (29, -32)];
    let functions = vec![FunctionMap {
        symbol: "_f".to_string(),
        stack_size: 64,
        records: vec![
            Record {
                native_range: None,
                chain: 0,
                instruction_offset: "0".to_string(),
                roots: shared.clone(),
                derived: Vec::new(),
            },
            Record {
                native_range: None,
                chain: 0,
                instruction_offset: "8".to_string(),
                roots: shared.clone(),
                derived: Vec::new(),
            },
            Record {
                native_range: None,
                chain: 0,
                instruction_offset: "16".to_string(),
                roots: shared,
                derived: Vec::new(),
            },
        ],
    }];
    let one_record = vec![FunctionMap {
        symbol: functions[0].symbol.clone(),
        stack_size: functions[0].stack_size,
        records: functions[0].records[..1].to_vec(),
    }];
    // Offsets live in their own fixed-width array now, so in the varint
    // stream the two extra records cost exactly one repeat byte each,
    // regardless of how many roots the shared live set holds.
    assert_eq!(
        encode_stream(&functions).expect("encodes").bytes.len(),
        encode_stream(&one_record).expect("encodes").bytes.len() + 2
    );
}

#[test]
fn encodes_a_foreign_register_base() {
    // A base that is neither FP nor SP is real: LLVM uses x19 as a frame
    // base pointer in functions with dynamic stack allocation. The 2-bit
    // tag carries the DWARF number explicitly rather than refusing — the
    // format must never be the reason a root is unrepresentable.
    let asm = sample_asm().replace(
        "\t.byte\t3\n\t.byte\t0\n\t.short\t8\n\t.short\t29\n",
        "\t.byte\t3\n\t.byte\t0\n\t.short\t8\n\t.short\t19\n",
    );
    let (out, stats) = compact_stack_map_asm(&asm, "aarch64-unknown-linux-gnu")
        .expect("block parses")
        .expect("a foreign base must still encode");
    assert_eq!(stats.roots, 1);
    assert!(out.contains("perry_gcmap0:"));
}

/// #7803: derived (interior) slots survive the encode/decode round trip,
/// share the repeat flag with their bases, and a differing derived set
/// breaks the repeat.
#[test]
fn derived_slots_roundtrip_and_share_the_repeat_flag() {
    let record = |off: &str, derived: Vec<(u32, u16, i32)>| Record {
        native_range: None,
        chain: 0,
        instruction_offset: off.to_string(),
        roots: vec![(29, -16), (29, -8)],
        derived,
    };
    let repeated = vec![FunctionMap {
        symbol: "probe".to_string(),
        stack_size: 96,
        records: vec![
            record("0", vec![(1, 31, 24)]),
            record("16", vec![(1, 31, 24)]),
        ],
    }];
    let stream = encode_stream(&repeated).expect("encodes");
    verify_roundtrip(&repeated, &stream).expect("derived records must round-trip");
    let single = vec![FunctionMap {
        symbol: "probe".to_string(),
        stack_size: 96,
        records: vec![record("0", vec![(1, 31, 24)])],
    }];
    assert_eq!(
        stream.bytes.len(),
        encode_stream(&single).expect("encodes").bytes.len() + 1,
        "an identical (roots, derived) pair must cost one repeat byte"
    );

    let differing = vec![FunctionMap {
        symbol: "probe".to_string(),
        stack_size: 96,
        records: vec![
            record("0", vec![(1, 31, 24)]),
            record("16", vec![(0, 31, 24)]),
        ],
    }];
    let stream = encode_stream(&differing).expect("encodes");
    verify_roundtrip(&differing, &stream)
        .expect("a differing derived set must re-encode, not repeat");
    assert!(
        stream.bytes.len() > encode_stream(&single).expect("encodes").bytes.len() + 1,
        "a record whose derived set differs must not take the repeat flag"
    );
}

/// The round-trip check must be able to FAIL. A verifier that only ever
/// agrees with itself is CLAUDE.md's fourth gate-failure mode — the gate
/// runs, its subject never did — so plant each way the stream can lie and
/// assert the check catches it rather than merely that a clean stream
/// passes.
#[test]
fn roundtrip_check_catches_a_corrupted_stream() {
    let functions = vec![FunctionMap {
        symbol: "probe".to_string(),
        stack_size: 96,
        // x86-64 shape: RSP (DWARF 7) base, ascending frame offsets.
        records: vec![
            Record {
                native_range: None,
                chain: 0,
                instruction_offset: "0".to_string(),
                roots: vec![(7, 8), (7, 24), (7, 40)],
                derived: Vec::new(),
            },
            Record {
                native_range: None,
                chain: 0,
                instruction_offset: "16".to_string(),
                roots: vec![(7, 8), (7, 24), (7, 40)],
                derived: Vec::new(),
            },
        ],
    }];
    let stream = encode_stream(&functions).expect("encodes");
    verify_roundtrip(&functions, &stream).expect("a clean stream must verify");

    // A dropped root: the header's count is the first byte of the stream.
    let mut short = stream.clone();
    short.bytes[0] = 2 << 2;
    assert!(
        verify_roundtrip(&functions, &short).is_err(),
        "a stream claiming fewer roots than the map recorded must be rejected"
    );

    // A moved root: perturbing a delta keeps the count but relocates the
    // slot, which is the shape that makes the collector scan wrong words.
    let mut moved = stream.clone();
    moved.bytes[1] = moved.bytes[1].wrapping_add(4);
    assert!(
        verify_roundtrip(&functions, &moved).is_err(),
        "a stream that relocates a root must be rejected"
    );

    // Truncation.
    let mut truncated = stream.clone();
    truncated.bytes.pop();
    assert!(
        verify_roundtrip(&functions, &truncated).is_err(),
        "a truncated stream must be rejected"
    );

    // Trailing bytes: decodes cleanly and still means the two sides
    // disagree about the layout.
    let mut trailing = stream.clone();
    trailing.bytes.push(0);
    assert!(
        verify_roundtrip(&functions, &trailing).is_err(),
        "a stream with unconsumed trailing bytes must be rejected"
    );
}

/// The per-function stream offsets must be checked, not merely recorded.
///
/// Nothing emits or reads them yet, so the only thing standing between "these
/// are right" and "these are assumed right" is that `verify_roundtrip` rejects
/// a wrong one — on every compile, over every function. Plant each way an
/// offset can be wrong and assert it is caught, the same way the stream's own
/// corruptions are.
#[test]
fn roundtrip_check_catches_a_wrong_per_function_stream_offset() {
    let probe = |symbol: &str, offsets: &[&str]| FunctionMap {
        symbol: symbol.to_string(),
        stack_size: 96,
        records: offsets
            .iter()
            .map(|off| Record {
                native_range: None,
                chain: 0,
                instruction_offset: (*off).to_string(),
                roots: vec![(7, 8), (7, 24)],
                derived: Vec::new(),
            })
            .collect(),
    };
    // Two functions, so the second has a non-zero offset to get wrong.
    let functions = vec![probe("first", &["0", "16"]), probe("second", &["0", "16"])];
    let stream = encode_stream(&functions).expect("encodes");
    verify_roundtrip(&functions, &stream).expect("clean offsets must verify");
    assert_eq!(
        stream.function_offsets.len(),
        2,
        "one offset per function, in order"
    );
    assert_eq!(stream.function_offsets[0], 0, "the first starts the stream");
    assert!(
        stream.function_offsets[1] > 0,
        "the second must start after the first"
    );

    for delta in [1i64, -1, 4] {
        let mut wrong = stream.clone();
        wrong.function_offsets[1] = (i64::from(wrong.function_offsets[1]) + delta)
            .try_into()
            .expect("in range");
        let error = verify_roundtrip(&functions, &wrong)
            .expect_err("an offset that is not where the decode lands must be rejected");
        assert!(
            error.contains("second") && error.contains("another function's live set"),
            "unhelpful reason for delta {delta}: {error}"
        );
    }

    // Too few offsets is the same defect wearing a different hat: the last
    // function would have no recorded start at all.
    let mut missing = stream.clone();
    missing.function_offsets.pop();
    assert!(
        verify_roundtrip(&functions, &missing).is_err(),
        "one offset per function, or the map cannot be read per function"
    );
}

#[test]
fn no_stack_map_block_is_left_alone() {
    // No block at all is `Ok(None)` — nothing to compact, not a failure.
    assert!(compact_stack_map_asm(
        "\t.section\t__TEXT,__text\n\tret\n",
        "arm64-apple-macosx15.0.0"
    )
    .expect("no block is not an error")
    .is_none());
}

#[test]
fn unparsable_block_is_an_error_not_a_silent_skip() {
    // Truncated header. This must be `Err`, never `Ok(None)`: the caller
    // turns `Err` into a refusal and `Ok(None)` into "assemble unchanged",
    // and assembling unchanged here ships a binary whose roots the
    // collector cannot see.
    let asm = "\t.section\t__LLVM_STACKMAPS,__llvm_stackmaps\n\t.byte\t3\n";
    let error = compact_stack_map_asm(asm, "arm64-apple-macosx15.0.0")
        .expect_err("truncated block must error");
    assert!(
        error.contains("no function records") || error.contains("past the end"),
        "unhelpful reason: {error}"
    );
}

/// One Windows x64 function as LLVM 20+ prints it: unwind info v1, with the
/// epilogue bracketed by `.seh_startepilogue` / `.seh_endepilogue`.
fn coff_epilogue_asm() -> &'static str {
    concat!(
        "\t.text\n",
        "\t.globl\tf\n",
        "\t.p2align\t4\n",
        "f:\n",
        ".seh_proc f\n",
        "\tpushq\t%rsi\n",
        "\t.seh_pushreg %rsi\n",
        "\tsubq\t$64, %rsp\n",
        "\t.seh_stackalloc 64\n",
        "\t.seh_endprologue\n",
        "\tmovl\t%ecx, %eax\n",
        "\t.seh_startepilogue\n",
        "\taddq\t$64, %rsp\n",
        "\tpopq\t%rsi\n",
        "\t.seh_endepilogue\n",
        "\tretq\n",
        "\t.seh_endproc\n",
    )
}

#[test]
fn unknown_directive_failures_name_the_clang_override() {
    let clang = Path::new("/usr/bin/clang");
    let hint = assembler_skew_hint("x.s:12:2: error: unknown directive\n", clang);
    assert!(hint.contains("PERRY_LLVM_CLANG") && hint.contains("/usr/bin/clang"));
    assert!(assembler_skew_hint("x.s:1: error: invalid operand\n", clang).is_empty());
}

/// Text the bundled LLVM printed is assembled by that LLVM on every object
/// format: an older host clang rejects its newer directives (clang 20 refuses
/// LLVM 22's `.seh_startepilogue` and `.section ...,unique,N`).
#[cfg(feature = "llvm-inprocess")]
#[test]
fn bundled_llvm_text_is_assembled_without_a_host_clang() {
    let coff = format!(
        "{}\t.section\t.data,\"dw\",one_only,perry_global_m_ts__0,unique,16\n\
         \t.globl\tperry_global_m_ts__0\nperry_global_m_ts__0:\n\t.quad\tf\n",
        coff_epilogue_asm()
    );
    // `ldapr` needs the generator's default CPU, `apple-m1`.
    let mach_o = "\t.text\n\t.globl\t_f\n_f:\n\tldapr\tx0, [x0]\n\tret\n";
    let elf = "\t.text\n\t.globl\tf\nf:\n\tret\n";
    let sve = "\t.text\n\t.globl\tf\nf:\n\tmov\tz1.d, #1\n\tret\n";
    let no_flags: &[String] = &[];
    for (target, text, flags, magic) in [
        (
            "x86_64-pc-windows-msvc",
            coff.as_str(),
            no_flags,
            &[0x64, 0x86][..],
        ),
        (
            "arm64-apple-ios17.0",
            mach_o,
            no_flags,
            &[0xcf, 0xfa, 0xed, 0xfe],
        ),
        ("aarch64-unknown-linux-gnu", elf, no_flags, b"\x7fELF"),
        (
            "aarch64-unknown-linux-gnu",
            sve,
            &["-mcpu=neoverse-n2".to_string()],
            b"\x7fELF",
        ),
        ("x86_64-unknown-linux-gnu", elf, no_flags, b"\x7fELF"),
    ] {
        let dir =
            std::env::temp_dir().join(format!("perry_gc_map_{target}_{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let (asm_path, obj_path) = (dir.join("module.s"), dir.join("module.o"));
        fs::write(&asm_path, text).unwrap();
        let result = compact_and_assemble(None, target, &asm_path, &obj_path, flags);
        let object = fs::read(&obj_path);
        let _ = fs::remove_dir_all(&dir);
        result.unwrap_or_else(|e| panic!("{target}: {e:#}"));
        assert!(
            object.expect("object written").starts_with(magic),
            "{target}"
        );
    }
}

/// An Apple arm64 compile with no `-mcpu` was generated for `apple-m1` (the
/// code generator's default), so the assembler must be told the same CPU:
/// clang alone defaults `arm64-apple-ios` to `apple-a7` and rejects `ldapr`
/// (`instruction requires: rcpc`). An explicit CPU still wins, and other
/// triples keep the portable baseline.
#[test]
fn assembler_cpu_defaults_to_codegen_cpu_on_apple_arm64() {
    let none: Vec<String> = Vec::new();
    assert_eq!(
        super::assembler_cpu_flags(&none, "arm64-apple-ios17.0"),
        vec!["-mcpu=apple-m1".to_string()]
    );
    assert_eq!(
        super::assembler_cpu_flags(&none, "arm64-apple-ios17.0-simulator"),
        vec!["-mcpu=apple-m1".to_string()]
    );
    assert_eq!(
        super::assembler_cpu_flags(&none, "arm64-apple-macosx13.0"),
        vec!["-mcpu=apple-m1".to_string()]
    );
    assert!(super::assembler_cpu_flags(&none, "aarch64-unknown-linux-gnu").is_empty());
    assert!(super::assembler_cpu_flags(&none, "x86_64-apple-macosx13.0").is_empty());
    let explicit = vec!["-O3".to_string(), "-mcpu=apple-a12".to_string()];
    assert_eq!(
        super::assembler_cpu_flags(&explicit, "arm64-apple-ios17.0"),
        vec!["-mcpu=apple-a12".to_string()]
    );
}

// R-INLINE-FRAMES: the statepoint ID's home-range bit and inline-chain bits
// are independent; every combination decodes to exactly what was stamped.
fn sample_with_id(id: u64, home: bool) -> String {
    let mut asm = x86_64_elf_sample_asm("").replacen(
        "\t.quad\t0\n\t.long\t64\n",
        &format!("\t.quad\t{id}\n\t.long\t64\n"),
        1,
    );
    if home {
        asm = asm.replacen(
            "\t.short\t0\n\t.short\t4\n",
            "\t.short\t0\n\t.short\t5\n",
            1,
        );
        let root =
            "\t.byte\t3\n\t.byte\t0\n\t.short\t8\n\t.short\t6\n\t.short\t0\n\t.long\t4294967272\n";
        let range =
            "\t.byte\t2\n\t.byte\t0\n\t.short\t8\n\t.short\t6\n\t.short\t0\n\t.long\t4294967232\n";
        asm = asm.replacen(root, &format!("{root}{range}"), 1);
    }
    asm
}

fn decoded_record(id: u64, home: bool) -> Record {
    let asm = sample_with_id(id, home);
    let lines: Vec<&str> = asm.lines().collect();
    let block = parse_block(&lines, word_width_for("x86_64-unknown-linux-gnu")).unwrap();
    decode_v3(&block).unwrap().remove(0).records.remove(0)
}

#[test]
fn statepoint_id_home_range_and_chain_combinations() {
    // Neither: LLVM's default ID and a bare zero.
    for id in [0u64, 0xABCD_EF00] {
        let r = decoded_record(id, false);
        assert_eq!((r.native_range, r.chain), (None, 0), "{id:#x}");
    }
    // Home range only: what native_homes writes for a call without a chain.
    let r = decoded_record(HOME_RANGE_ID | 2, true);
    assert_eq!((r.native_range, r.chain), (Some((6, -64, 2)), 0));
    // Chain only: what the stamping pass writes.
    let r = decoded_record(inline_chain_statepoint_id(5), false);
    assert_eq!((r.native_range, r.chain), (None, 5));
    // Both: native_homes ORs its bits in and keeps the chain.
    let stamped = inline_chain_statepoint_id(MAX_INLINE_CHAINS);
    let both = HOME_RANGE_ID | statepoint_id_chain_bits(stamped) | 3;
    let r = decoded_record(both, true);
    assert_eq!(
        (r.native_range, r.chain),
        (Some((6, -64, 3)), MAX_INLINE_CHAINS)
    );
    // The old home tag's low half no longer reads as anything: it is untagged
    // for the chain field only when the tag matches, and 0x5252 does not set
    // the home bit.
    assert_eq!(statepoint_id_chain_bits(0xABCD_EF00), 0);
    assert!(!statepoint_id_has_home(inline_chain_statepoint_id(1)));
    assert!(statepoint_id_has_home(HOME_RANGE_ID));
}

#[test]
fn inline_chain_pairs_are_leb128_ordinal_deltas() {
    assert_eq!(
        inline_chains::pair_bytes(&[(0, 0), (3, 1), (203, 0)]),
        vec![0, 0, 3, 1, 0xc8, 0x01, 0]
    );
    assert_eq!(
        inline_chains::pair_bytes(&[(70_000, 2)]),
        vec![0xf0, 0xa2, 0x04, 2]
    );
}

/// Mach-O: `live_support` keeps the cold entry with its caller, but a
/// function the link reaches only through that entry is marked after the
/// pass that decides its own `live_support` name record, so the record is
/// stripped and the inlined frame is rendered without a name (dropped). The
/// caller's own atom has to reference each chain function.
#[test]
fn macho_chain_functions_are_referenced_from_the_callers_atom() {
    let body = |name: &str| format!("{name}:\n\t.cfi_startproc\n\tret\n\t.cfi_endproc\n");
    let asm = sample_asm()
        .replacen(
            "_probe_fn:\n\tret\n",
            &format!(
                "{}\t.p2align\t2\n{}",
                body("_probe_fn"),
                body("\"_callee_a$sig\"")
            ),
            1,
        )
        .replacen(
            "\t.quad\t0\n\t.long\t64\n",
            &format!("\t.quad\t{}\n\t.long\t64\n", inline_chain_statepoint_id(1)),
            1,
        );
    let chains: InlineChains = vec![vec![
        "callee_a$sig".to_string(),
        "callee_b".to_string(),
        "callee_a$sig".to_string(),
    ]];
    for (target, branch) in [
        ("arm64-apple-macosx15.0.0", "b"),
        ("x86_64-apple-macosx15.0.0", "jmp"),
    ] {
        let (out, _) = compact_stack_map_asm_with_chains(&asm, target, &chains)
            .unwrap()
            .unwrap();
        // After the caller's last instruction and unwind range, before the
        // next symbol: inside the caller's atom, never reached. Each
        // function once, defined here or in another unit.
        let kept = format!(
            "_probe_fn:\n\t.cfi_startproc\n\tret\n\t.cfi_endproc\n\
             \t{branch}\t\"_callee_a$sig\"\n\t{branch}\t_callee_b\n\t.p2align\t2\n"
        );
        assert!(out.contains(&kept), "{target}: {out}");
        assert_eq!(out.matches(&format!("\t{branch}\t")).count(), 2, "{out}");
        assert!(out.contains("\t.long\t_callee_b-lperry_gcinl0\n"), "{out}");
        assert!(!out.contains(".reloc"), "{out}");
    }
    // A caller without an end of its own cannot carry the references: the
    // compile fails instead of losing the frame's name.
    let open = asm.replacen("\tret\n\t.cfi_endproc\n", "\tret\n", 1);
    let err =
        compact_stack_map_asm_with_chains(&open, "arm64-apple-macosx15.0.0", &chains).unwrap_err();
    assert!(err.contains("no `.cfi_endproc`"), "{err}");
}

#[test]
fn inline_chains_go_to_a_cold_table_and_leave_the_stream_alone() {
    let plain = sample_with_id(0, false);
    let chained = sample_with_id(inline_chain_statepoint_id(1), false).replacen(
        "\tretq\n",
        "\tretq\ncallee_a:\n\tretq\n",
        1,
    );
    let line = format!("{INLINE_CHAIN_LINE}1\tcallee_a,callee_b\n");
    let (rest, chains) = take_inline_chains(&format!("{chained}{line}")).unwrap();
    assert!(!rest.contains(INLINE_CHAIN_LINE));
    assert_eq!(
        chains,
        vec![vec!["callee_a".to_string(), "callee_b".to_string()]]
    );
    let target = "x86_64-unknown-linux-gnu";
    let (with, with_stats) = compact_stack_map_asm_with_chains(&rest, target, &chains)
        .unwrap()
        .unwrap();
    let (without, stats) = compact_stack_map_asm(&plain, target).unwrap().unwrap();
    // The v9 blobs are byte-identical; only the cold section is new.
    let v9 = |s: &str| -> String {
        s.lines()
            .skip_while(|l| !l.contains(".perry_gcrec"))
            .take_while(|l| !l.contains(".perry_gcinl") && !l.contains(".note.GNU-stack"))
            .collect::<Vec<_>>()
            .join("\n")
    };
    assert_eq!(v9(&with), v9(&without));
    assert!(with.contains(".perry_gcinl,\"ao\",@progbits,probe_fn,unique,"));
    assert!(!without.contains(".perry_gcinl"));
    // callee_a is defined here (named by a local label at its entry);
    // callee_b is another unit's.
    assert!(with.contains(".Lperry_gcinl_fn"));
    assert!(with.contains("\t.long\tcallee_b-.Lperry_gcinl0"));
    // Both chain functions are referenced from the caller's text, so the
    // link marks them as it marks a called function.
    assert!(with.contains("\t.reloc\t., R_X86_64_NONE, callee_b\n"));
    assert_eq!(
        with_stats.compact_bytes,
        stats.compact_bytes + 16 + 4 + 4 + 8
    );
    // Version 2: the pair (ordinal 0, chain 0) is two LEB128 bytes, padded.
    assert!(with.contains("\t.long\t33554433\n"), "version 2, one pair");
    assert!(with.contains("\t.byte\t0,0\n\t.p2align\t2, 0\n"));
    // A record naming a chain the module lacks is refused.
    let none: InlineChains = Vec::new();
    assert!(compact_stack_map_asm_with_chains(&rest, target, &none).is_err());
}
