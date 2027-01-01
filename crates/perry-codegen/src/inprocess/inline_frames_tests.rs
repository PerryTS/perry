use super::*;
use inkwell::OptimizationLevel;
use inkwell::context::Context;
use inkwell::passes::PassBuilderOptions;
use inkwell::targets::{CodeModel, RelocMode, Target, TargetTriple};

/// `prepare`, `always-inline`, `stamp` over `ir`: the chain lines and the
/// module's IR afterwards, as on a host that can write the section. None of
/// the three needs LLVM's C++ API, so these tests run on every host.
fn chains_of(ir: &str, module_name: &str) -> Result<(String, String)> {
    chains_for(ir, module_name, "x86_64-unknown-linux-gnu")
}

fn chains_for(ir: &str, module_name: &str, target_name: &str) -> Result<(String, String)> {
    super::super::global_init(&[]);
    let context = Context::create();
    let module = super::super::parse_ir_text(&context, ir, module_name)?;
    let triple = TargetTriple::create(target_name);
    let target = Target::from_triple(&triple).map_err(|e| anyhow!("{e}"))?;
    let tm = target
        .create_target_machine(
            &triple,
            super::super::default_cpu_for_triple(target_name),
            "",
            OptimizationLevel::None,
            RelocMode::PIC,
            CodeModel::Default,
        )
        .ok_or_else(|| anyhow!("no target machine"))?;
    module.set_triple(&triple);
    let inline = || {
        module
            .run_passes(
                crate::linker::EARLY_INLINE_PASS,
                &tm,
                PassBuilderOptions::create(),
            )
            .map_err(|e| anyhow!("{e}"))
    };
    let scopes = inline_forwarders(&module, &inline)?;
    let prepared = prepare(&module, scopes, true).expect("an inlinable body");
    inline()?;
    let lines = stamp(&module, &prepared, true)?;
    Ok((lines, module.print_to_string().to_string()))
}

#[test]
fn coff_keeps_the_physical_frame_of_a_recording_body() {
    let ir = r#"
declare void @may_collect()
define double @body(double %x) alwaysinline "perry-js-frame" "perry-inline-carrier" {
  call void @may_collect()
  ret double %x
}
define double @caller(double %x) "perry-inline-carrier" {
  %v = call double @body(double %x)
  ret double %v
}
"#;
    // A target without the section keeps the call, and so does a Windows
    // target, whose section no linked program has read.
    for (name, target) in [
        ("bsd_frame", "x86_64-unknown-freebsd"),
        ("coff_frame", "x86_64-pc-windows-msvc"),
    ] {
        let (lines, after) = chains_for(ir, name, target).unwrap();
        assert!(lines.is_empty(), "{target}: {lines}");
        assert!(after.contains("call double @body("), "{target}: {after}");
    }
    assert!(!chains_of(ir, "elf_frame").unwrap().0.is_empty());
}

/// Every generated body of `F` whose calls are all inlined is deleted;
/// the chain names `F`, whatever the suffix (LINKFIX1: `$idx_u31_6` and
/// `$receiver5$pshape` named the deleted body and the link failed).
#[test]
fn a_generated_body_of_any_suffix_is_its_public_function_frame() {
    for suffix in [
        "$idx_u31_6",
        "$idx_u31_6$i32",
        "$receiver5$pshape",
        "$pshape",
        "$sig",
        "$spec_b_i32",
        "$generic",
        "$some_later_kind",
    ] {
        let ir = format!(
            r#"
declare void @may_collect()
define double @perry_method_C_put(double %x) "perry-inline-carrier" {{
  call void @may_collect()
  ret double %x
}}
define internal double @"perry_method_C_put{suffix}"(double %x) alwaysinline "perry-js-frame" "perry-inline-carrier" {{
  call void @may_collect()
  ret double %x
}}
define double @caller(double %x) "perry-inline-carrier" {{
  %v = call double @"perry_method_C_put{suffix}"(double %x)
  ret double %v
}}
"#
        );
        let (lines, after) = chains_of(&ir, "generated_body").unwrap();
        assert_eq!(
            lines,
            format!("{INLINE_CHAIN_LINE}1\tperry_method_C_put\n"),
            "{suffix}"
        );
        // The body is gone: a chain naming it would not link.
        assert!(
            !after.contains(&format!(
                "define internal double @\"perry_method_C_put{suffix}\""
            )),
            "{suffix}: {after}"
        );
    }
}

/// A body with no function the link keeps is not inlined: neither the
/// generated name nor a public one can name its frame.
#[test]
fn a_body_the_link_may_not_keep_is_refused() {
    for (name, public) in [
        ("local_body", ""),
        ("perry_method_C_put$pshape", ""),
        (
            "perry_method_C_put$pshape",
            "define internal double @perry_method_C_put(double %x) { ret double %x }",
        ),
    ] {
        let ir = format!(
            r#"
declare void @may_collect()
{public}
define internal double @"{name}"(double %x) alwaysinline "perry-js-frame" "perry-inline-carrier" {{
  call void @may_collect()
  ret double %x
}}
define double @caller(double %x) "perry-inline-carrier" {{
  %v = call double @"{name}"(double %x)
  ret double %v
}}
"#
        );
        let (lines, after) = chains_of(&ir, "refused_body").unwrap();
        assert_eq!(lines, "", "{name}");
        assert!(
            after.contains(&format!("call double @\"{name}\"(double %x)"))
                || after.contains(&format!("call double @{name}(double %x)")),
            "{name}: {after}"
        );
    }
}

/// The link keeps the generated body itself (external, or declared here
/// and defined by another unit) and the module has no public one: the
/// chain names the body.
#[test]
fn a_kept_generated_body_without_a_public_function_names_itself() {
    let ir = r#"
declare void @may_collect()
define double @"perry_method_C_put$pshape"(double %x) alwaysinline "perry-js-frame" "perry-inline-carrier" {
  call void @may_collect()
  ret double %x
}
define double @caller(double %x) "perry-inline-carrier" {
  %v = call double @"perry_method_C_put$pshape"(double %x)
  ret double %v
}
"#;
    let (lines, _) = chains_of(ir, "kept_body").unwrap();
    assert_eq!(
        lines,
        format!("{INLINE_CHAIN_LINE}1\tperry_method_C_put$pshape\n")
    );
}

/// The seam is strict: a chain through a body no kept function names
/// fails the compile instead of failing the link.
#[test]
fn stamp_fails_on_a_chain_no_kept_function_names() {
    let ir = r#"
declare void @may_collect()
define internal double @local_body(double %x) alwaysinline "perry-js-frame" "perry-inline-carrier" {
  call void @may_collect()
  ret double %x
}
define double @kept_body(double %x) alwaysinline "perry-js-frame" "perry-inline-carrier" {
  call void @may_collect()
  ret double %x
}
define double @caller(double %x) "perry-inline-carrier" {
  %v = call double @local_body(double %x)
  %w = call double @kept_body(double %v)
  ret double %w
}
"#;
    super::super::global_init(&[]);
    let context = Context::create();
    let module = super::super::parse_ir_text(&context, ir, "strict_seam").unwrap();
    let prepared = prepare(&module, own_scopes(&module), true).unwrap();
    // Undo the refusal (the caller has its scope through `kept_body`).
    let caller = module.get_function("caller").unwrap().as_value_ref();
    let noinline = enum_kind("noinline");
    for inst in instructions(caller) {
        if is_call(inst) {
            unsafe { LLVMRemoveCallSiteEnumAttribute(inst, LLVMAttributeFunctionIndex, noinline) };
        }
    }
    let target_name = "x86_64-unknown-linux-gnu";
    let triple = TargetTriple::create(target_name);
    let tm = Target::from_triple(&triple)
        .unwrap()
        .create_target_machine(
            &triple,
            super::super::default_cpu_for_triple(target_name),
            "",
            OptimizationLevel::None,
            RelocMode::PIC,
            CodeModel::Default,
        )
        .unwrap();
    module
        .run_passes(
            crate::linker::EARLY_INLINE_PASS,
            &tm,
            PassBuilderOptions::create(),
        )
        .unwrap();
    let err = stamp(&module, &prepared, true).unwrap_err().to_string();
    assert!(err.contains("has no function the link keeps"), "{err}");
}

/// A call of a statement the HIR inliner copied names that statement's
/// function, also when the module is split and another unit defines it: only
/// the attribute mentions the function here.
#[test]
fn a_copied_statement_names_a_function_of_another_unit() {
    let ir = r#"
declare void @may_collect()
define double @caller(double %x) "perry-js-frame" "perry-inline-carrier" {
  call void @may_collect() "perry-copied-frame"="elsewhere"
  ret double %x
}
"#;
    let (lines, after) = chains_of(ir, "split_copy").unwrap();
    assert!(lines.contains("elsewhere"), "{lines}");
    assert!(after.contains("declare void @elsewhere()"), "{after}");
}

const FRAME: &str = "\"perry-js-frame\"";

/// DUPFRAME1: the boxed entry `F` forwards to the body `F$sig`. Inlined
/// into a caller it adds no frame: the body it enters is the call's one
/// frame, whether physical or the next chain element.
#[test]
fn an_inlined_entry_adds_no_frame() {
    // The body stays a physical frame: nothing to stamp.
    let ir = format!(
        r#"
declare void @may_collect()
define internal double @"perry_method_C_put$sig"(double %x) noinline {FRAME} "perry-inline-carrier" {{
  call void @may_collect()
  ret double %x
}}
define double @perry_method_C_put(double %x) alwaysinline "perry-inline-carrier" {{
  %v = call double @"perry_method_C_put$sig"(double %x)
  ret double %v
}}
define double @caller(double %x) {FRAME} "perry-inline-carrier" {{
  %v = call double @perry_method_C_put(double %x)
  ret double %v
}}
"#
    );
    let (lines, after) = chains_of(&ir, "entry_physical_body").unwrap();
    assert_eq!(lines, "", "{after}");
    assert!(
        !after.contains("call double @perry_method_C_put("),
        "{after}"
    );
    // The body is inlined through the entry: one chain element, not two.
    let ir = ir.replace("noinline", "alwaysinline");
    let (lines, _) = chains_of(&ir, "entry_inlined_body").unwrap();
    assert_eq!(lines, format!("{INLINE_CHAIN_LINE}1\tperry_method_C_put\n"));
}

/// DUPFRAME1: the body inlined into its own entry. The entry's physical
/// frame is named by the entry's record, which is the body's function:
/// the chain does not list the body again. A body inlined below it still
/// is listed.
#[test]
fn a_body_inlined_into_its_entry_is_the_entry_frame() {
    let ir = format!(
        r#"
declare void @may_collect()
define double @leaf(double %x) alwaysinline {FRAME} "perry-inline-carrier" {{
  call void @may_collect()
  ret double %x
}}
define internal double @"perry_method_C_put$sig"(double %x) alwaysinline {FRAME} "perry-inline-carrier" {{
  call void @may_collect()
  %v = call double @leaf(double %x)
  ret double %v
}}
define double @perry_method_C_put(double %x) "perry-inline-carrier" {{
  %v = call double @"perry_method_C_put$sig"(double %x)
  ret double %v
}}
"#
    );
    let (lines, after) = chains_of(&ir, "body_in_entry").unwrap();
    assert_eq!(lines, format!("{INLINE_CHAIN_LINE}1\tleaf\n"), "{after}");
}

/// A body calling its own function is a JS call: recursion through the
/// entry keeps one frame per call (the names are those of a forwarder,
/// the attribute tells them apart).
#[test]
fn a_recursive_call_through_the_entry_keeps_its_frame() {
    let ir = format!(
        r#"
declare void @may_collect()
define double @"perry_method_C_put$sig"(double %x) noinline {FRAME} "perry-inline-carrier" {{
  call void @may_collect()
  ret double %x
}}
define double @perry_method_C_put(double %x) alwaysinline "perry-inline-carrier" {{
  %v = call double @"perry_method_C_put$sig"(double %x)
  ret double %v
}}
define double @"perry_method_C_put$spec_f64"(double %x) alwaysinline {FRAME} "perry-inline-carrier" {{
  %v = call double @perry_method_C_put(double %x)
  ret double %v
}}
define double @caller(double %x) {FRAME} "perry-inline-carrier" {{
  %v = call double @"perry_method_C_put$spec_f64"(double %x)
  ret double %v
}}
"#
    );
    let (lines, _) = chains_of(&ir, "recursion").unwrap();
    assert_eq!(lines, format!("{INLINE_CHAIN_LINE}1\tperry_method_C_put\n"));
}

/// The guard entry of an indexed clone has no stack maps and no frame.
/// Inlined into a caller with stack maps it takes the body with it, under
/// a chain; its own physical function, which has no record for a chain,
/// keeps the call.
#[test]
fn a_body_follows_its_forwarder_into_a_caller_with_stack_maps() {
    let ir = format!(
        r#"
declare void @may_collect()
define internal double @"perry_method_C_at$idx_u31_1$i32"(double %x) alwaysinline {FRAME} "perry-inline-carrier" {{
  call void @may_collect()
  ret double %x
}}
define double @perry_method_C_at(double %x) alwaysinline {{
  %v = call double @"perry_method_C_at$idx_u31_1$i32"(double %x)
  ret double %v
}}
define double @caller(double %x) {FRAME} "perry-inline-carrier" {{
  %v = call double @perry_method_C_at(double %x)
  ret double %v
}}
"#
    );
    let (lines, after) = chains_of(&ir, "forwarder").unwrap();
    assert_eq!(
        lines,
        format!("{INLINE_CHAIN_LINE}1\tperry_method_C_at\n"),
        "{after}"
    );
    // One call of the body is left: the forwarder's own.
    let body_call = "call double @\"perry_method_C_at$idx_u31_1$i32\"(";
    assert_eq!(after.matches(body_call).count(), 1, "{after}");
    let caller = after.split("@caller(").nth(1).unwrap();
    assert!(!caller.contains("call double @"), "{after}");
}

/// The same with the module's own debug info and a local forwarder: inlining
/// the forwarder deletes it, and its scopes (its subprogram, and the lexical
/// block of its call) stay in the chain of the body that followed it. The
/// chain names the body; the forwarder owns no frame.
#[test]
fn a_deleted_forwarder_of_a_module_with_debug_info_keeps_its_scopes() {
    for call_scope in ["!6", "!8"] {
        let ir = format!(
            r#"
declare void @may_collect()
define double @perry_method_C_at(double %x) {FRAME} "perry-inline-carrier" !dbg !7 {{
  ret double %x, !dbg !DILocation(line: 0, scope: !7)
}}
define internal double @"perry_method_C_at$idx_u31_1$i32"(double %x) alwaysinline {FRAME} "perry-inline-carrier" !dbg !5 {{
  call void @may_collect(), !dbg !DILocation(line: 3, scope: !5)
  ret double %x, !dbg !DILocation(line: 3, scope: !5)
}}
define internal double @"perry_method_C_at$idx_u31_1"(double %x) alwaysinline !dbg !6 {{
  %v = call double @"perry_method_C_at$idx_u31_1$i32"(double %x), !dbg !DILocation(line: 0, scope: {call_scope})
  ret double %v, !dbg !DILocation(line: 0, scope: !6)
}}
define double @caller(double %x) {FRAME} "perry-inline-carrier" !dbg !9 {{
  %v = call double @"perry_method_C_at$idx_u31_1"(double %x), !dbg !DILocation(line: 9, scope: !9)
  ret double %v, !dbg !DILocation(line: 9, scope: !9)
}}
!llvm.dbg.cu = !{{!0}}
!llvm.module.flags = !{{!2}}
!0 = distinct !DICompileUnit(language: DW_LANG_C, file: !1, emissionKind: LineTablesOnly)
!1 = !DIFile(filename: "c.ts", directory: "")
!2 = !{{i32 2, !"Debug Info Version", i32 3}}
!3 = !DISubroutineType(types: !4)
!4 = !{{}}
!5 = distinct !DISubprogram(name: "body", file: !1, line: 1, type: !3, unit: !0, spFlags: DISPFlagDefinition)
!6 = distinct !DISubprogram(name: "forwarder", file: !1, line: 1, type: !3, unit: !0, spFlags: DISPFlagDefinition)
!7 = distinct !DISubprogram(name: "public", file: !1, line: 1, type: !3, unit: !0, spFlags: DISPFlagDefinition)
!8 = !DILexicalBlockFile(scope: !6, file: !1, discriminator: 7)
!9 = distinct !DISubprogram(name: "caller", file: !1, line: 8, type: !3, unit: !0, spFlags: DISPFlagDefinition)
"#
        );
        let (lines, after) = chains_of(&ir, "deleted_forwarder").unwrap();
        assert!(
            !after.contains("define internal double @\"perry_method_C_at$idx_u31_1\"("),
            "the forwarder is deleted: {after}"
        );
        assert_eq!(
            lines,
            format!("{INLINE_CHAIN_LINE}1\tperry_method_C_at\n"),
            "{after}"
        );
    }
}

// ---- The section as emitted (`inline_frames.cpp`) ----

// The tests that emit an object with the section, or with LLVM's own passes,
// call C++ of ours. `build.rs` does not build it on a Windows host, where
// `section_applies` and `own_entry_applies` are false: these tests and their
// helpers are not there either.
#[cfg(not(windows))]
use object::read::{Object, ObjectSection, ObjectSymbol, RelocationTarget};

#[cfg(not(windows))]
const LINUX: [&str; 2] = ["x86_64-unknown-linux-gnu", "aarch64-unknown-linux-gnu"];

/// The assembly of `caller` after the whole pipeline of a unit.
fn caller_after_pipeline(ir: &str, target: &str, level: &str) -> String {
    let context = Context::create();
    let module = super::super::parse_ir_text(&context, ir, "kept_frames").expect("the unit parses");
    let args = [level.to_string(), "-S".to_string()];
    let text = super::super::single_piece(
        super::super::optimize_and_emit_module(&module, target, &args, true)
            .expect("the unit emits"),
    );
    let text = String::from_utf8(text).expect("assembly text");
    let start = text.find("\ncaller:").expect("the caller is emitted");
    let body = &text[start..];
    body[..body.find(".size").unwrap_or(body.len())].to_string()
}

/// A body with one caller is cheap to LLVM's own inliner, which runs after
/// the chains are stamped: copied there it would have no frame at all
/// (`xs.forEach(function thrower() { throw ... })` lost `thrower`). The call
/// stays, direct or found by the optimizer; a gc-leaf call does not have to.
#[test]
fn a_recording_body_keeps_its_frame_through_the_whole_pipeline() {
    let unit = |call: &str| {
        format!(
            r#"
declare double @make_error(double)
declare void @raise(double)
define internal double @thrower(double %x) "perry-js-frame" "perry-inline-carrier" {{
  %e = call double @make_error(double %x)
  call void @raise(double %e)
  unreachable
}}
define internal double @silent(double %x) "perry-js-frame" "perry-inline-carrier" {{
  %y = fadd double %x, 1.0
  ret double %y
}}
define double @caller(double %x) "perry-js-frame" "perry-inline-carrier" {{
{call}
  ret double %v
}}
"#
        )
    };
    let direct = unit("  %v = call double @thrower(double %x)");
    let found = unit(
        "  %slot = alloca ptr\n  store ptr @thrower, ptr %slot\n  \
         %f = load ptr, ptr %slot\n  %v = call double %f(double %x)",
    );
    let leaf = unit("  %v = call double @silent(double %x) \"gc-leaf-function\"");
    for target in ["x86_64-unknown-linux-gnu", "aarch64-unknown-linux-gnu"] {
        for level in ["-O2", "-O3"] {
            for (what, ir) in [("direct", &direct), ("found", &found)] {
                let text = caller_after_pipeline(ir, target, level);
                assert!(
                    text.contains("thrower") && !text.contains("make_error"),
                    "{target} {level} {what}: the body was copied without its frame:\n{text}"
                );
            }
            let text = caller_after_pipeline(&leaf, target, level);
            assert!(
                !text.contains("silent"),
                "{target} {level}: a frame-silent body stays inlinable:\n{text}"
            );
        }
    }
}

/// A body whose recording body was inlined early carries that body's chain;
/// copied by LLVM's inliner into its own caller, the chain would lack it.
#[test]
fn a_body_with_a_chain_is_not_copied_after_the_stamp() {
    let ir = r#"
declare void @may_collect()
define double @inner(double %x) alwaysinline "perry-js-frame" "perry-inline-carrier" {
  call void @may_collect()
  ret double %x
}
define internal double @outer(double %x) "perry-js-frame" "perry-inline-carrier" {
  %v = call double @inner(double %x)
  ret double %v
}
define double @caller(double %x) "perry-js-frame" "perry-inline-carrier" {
  %v = call double @outer(double %x)
  %w = fadd double %v, 1.0
  ret double %w
}
"#;
    let text = caller_after_pipeline(ir, "x86_64-unknown-linux-gnu", "-O2");
    assert!(
        text.contains("outer") && !text.contains("may_collect"),
        "`outer` was copied after its chain was stamped:\n{text}"
    );
}

/// `prepare`, `always-inline`, `stamp` over `ir` for `target_name`, then
/// `then` on the stamped module.
#[cfg(not(windows))]
fn stamped<T>(
    ir: &str,
    target_name: &str,
    level: OptimizationLevel,
    then: impl FnOnce(&inkwell::targets::TargetMachine, &Module<'_>, &str) -> Result<T>,
) -> Result<T> {
    super::super::global_init(&[]);
    let context = Context::create();
    let module = super::super::parse_ir_text(&context, ir, "inline_section")?;
    let triple = TargetTriple::create(target_name);
    let target = Target::from_triple(&triple).map_err(|e| anyhow!("{e}"))?;
    let tm = target
        .create_target_machine(
            &triple,
            super::super::default_cpu_for_triple(target_name),
            "",
            level,
            RelocMode::PIC,
            CodeModel::Default,
        )
        .ok_or_else(|| anyhow!("no target machine"))?;
    // A Windows target records no chain ([`prepare`]), so the chains its
    // section writer is tested with are recorded under an ELF triple; the
    // unit is emitted for `target_name`.
    let recorded = if target_name.contains("windows") {
        TargetTriple::create(LINUX[0])
    } else {
        TargetTriple::create(target_name)
    };
    module.set_triple(&recorded);
    let inline = || {
        module
            .run_passes(
                crate::linker::EARLY_INLINE_PASS,
                &tm,
                PassBuilderOptions::create(),
            )
            .map_err(|e| anyhow!("{e}"))
    };
    let scopes = inline_forwarders(&module, &inline)?;
    let prepared = prepare(&module, scopes, true).expect("an inlinable body");
    inline()?;
    let lines = stamp(&module, &prepared, true)?;
    module.set_triple(&triple);
    then(&tm, &module, &lines)
}

/// The records of an ELF object's `perry_inl` sections: (function holding
/// the return address, offset of the return address in its section, the
/// section's bytes, frame function).
#[cfg(not(windows))]
fn elf_records(bytes: &[u8]) -> Vec<(String, u64, Vec<u8>, String)> {
    let file = object::File::parse(bytes).expect("an object");
    let mut records = Vec::new();
    for section in file.sections() {
        if section.name() != Ok("perry_inl") {
            continue;
        }
        assert_eq!(section.size() % 8, 0, "8-byte records");
        let relocations: Vec<_> = section.relocations().collect();
        assert_eq!(
            relocations.len() as u64 * 4,
            section.size(),
            "one relocation per word"
        );
        for pair in relocations.chunks(2) {
            let [(at, key), (frame_at, frame)] = pair else {
                panic!("two words per record")
            };
            assert_eq!((at % 8, *frame_at), (0, at + 4));
            let RelocationTarget::Symbol(key_symbol) = key.target() else {
                panic!("a symbol")
            };
            let key_symbol = file.symbol_by_index(key_symbol).expect("a symbol");
            let home = key_symbol.section_index().expect("defined here");
            let text = file.section_by_index(home).expect("its section");
            // PC-relative from the word itself: the addend is the offset.
            let offset = key_symbol.address() - text.address() + key.addend() as u64;
            let holder = file
                .symbols()
                .find(|s| {
                    s.section_index() == Some(home)
                        && s.size() > 0
                        && (s.address()..s.address() + s.size())
                            .contains(&(text.address() + offset - 1))
                })
                .expect("a function holds the return address");
            let RelocationTarget::Symbol(frame_symbol) = frame.target() else {
                panic!("a symbol")
            };
            assert_eq!(frame.addend(), 0, "the frame function's entry");
            records.push((
                holder.name().expect("a name").to_string(),
                offset,
                text.data().expect("bytes").to_vec(),
                file.symbol_by_index(frame_symbol)
                    .expect("a symbol")
                    .name()
                    .expect("a name")
                    .to_string(),
            ));
        }
    }
    records
}

/// Whether the instruction that ends at `offset` of `text` is a call.
#[cfg(not(windows))]
fn ends_a_call(target: &str, text: &[u8], offset: u64) -> bool {
    let at = offset as usize;
    if target.starts_with("x86_64") {
        // call rel32
        at >= 5 && text[at - 5] == 0xe8
    } else {
        // bl
        at >= 4 && u32::from_le_bytes(text[at - 4..at].try_into().unwrap()) >> 26 == 0b100101
    }
}

#[cfg(not(windows))]
const SECTION_UNIT: &str = r#"
declare void @may_collect()
declare double @llvm.sin.f64(double)
define double @perry_method_C_put(double %x) "perry-inline-carrier" {
  call void @may_collect()
  ret double %x
}
define internal double @"perry_method_C_put$pshape"(double %x) alwaysinline "perry-js-frame" "perry-inline-carrier" {
  call void @may_collect()
  ret double %x
}
define double @perry_method_C_get(double %x) "perry-inline-carrier" {
  call void @may_collect()
  ret double %x
}
define internal double @"perry_method_C_get$pshape"(double %x) alwaysinline "perry-js-frame" "perry-inline-carrier" {
  %v = call double @"perry_method_C_put$pshape"(double %x)
  ret double %v
}
define double @caller(double %x, i1 %c) "perry-js-frame" "perry-inline-carrier" {
  br i1 %c, label %left, label %right
left:
  %a = call double @"perry_method_C_put$pshape"(double %x)
  br label %end
right:
  %b = call double @"perry_method_C_get$pshape"(double %x)
  br label %end
end:
  %v = phi double [ %a, %left ], [ %b, %right ]
  %s = call double @llvm.sin.f64(double %v)
  ret double %s
}
"#;

/// The two rewritten "4b" tests of the old carrier: an ELF unit's chains are
/// records of `perry_inl`, keyed by the return address of the call.
/// The two arms of `caller` call the same function with different chains:
/// they stay two calls at every level (`nomerge`), each with its records.
#[cfg(not(windows))]
#[test]
fn elf_chains_are_records_keyed_by_the_return_address() {
    for target in LINUX {
        for level in [OptimizationLevel::None, OptimizationLevel::Default] {
            let (lines, object) = stamped(SECTION_UNIT, target, level, |tm, module, lines| {
                Ok((lines.to_string(), emit(tm, module, true, lines)?))
            })
            .unwrap();
            assert_eq!(
                lines,
                format!(
                    "{INLINE_CHAIN_LINE}1\tperry_method_C_put\n\
                     {INLINE_CHAIN_LINE}2\tperry_method_C_put,perry_method_C_get\n"
                ),
                "{target}"
            );
            let records = elf_records(&object);
            let frames: Vec<(&str, &str)> = records
                .iter()
                .map(|(holder, _, _, frame)| (holder.as_str(), frame.as_str()))
                .collect();
            assert_eq!(
                frames,
                [
                    ("caller", "perry_method_C_put"),
                    ("caller", "perry_method_C_put"),
                    ("caller", "perry_method_C_get"),
                ],
                "{target} {level:?}: innermost first"
            );
            for (_, offset, text, _) in &records {
                assert!(
                    ends_a_call(target, text, *offset),
                    "{target} {level:?}: {offset:#x}"
                );
            }
            assert!(records[0].1 < records[1].1, "{target} {level:?}: ascending");
            assert_eq!(
                records[1].1, records[2].1,
                "{target} {level:?}: one call, two frames"
            );
            let file = object::File::parse(&*object).expect("an object");
            // The holder's section names its records (R_*_NONE, no bytes), so
            // a linker that marks from the roots reaches the frames' functions.
            let naming: Vec<&str> = (file.sections())
                .filter(|text| {
                    text.relocations().any(|(_, r)| {
                        let RelocationTarget::Symbol(symbol) = r.target() else {
                            return false;
                        };
                        let records = file
                            .symbol_by_index(symbol)
                            .ok()
                            .and_then(|s| s.section_index())
                            .and_then(|home| file.section_by_index(home).ok());
                        r.flags()
                            == object::RelocationFlags::Elf {
                                r_type: object::elf::RelocationType(0),
                            }
                            && records.is_some_and(|s| s.name() == Ok("perry_inl"))
                    })
                })
                .map(|text| text.name().expect("a name"))
                .collect();
            assert_eq!(naming.len(), 1, "{target} {level:?}: {naming:?}");
            // No stack map, no debug info: the scopes are the carrier only.
            for section in file.sections() {
                let name = section.name().expect("a name");
                assert!(
                    !name.contains("stackmaps") && !name.contains("debug") && !name.contains("gc"),
                    "{target}: {name}"
                );
            }
        }
    }
}

/// Mach-O and COFF name the section their own way; no order is promised
/// there (`error_inline_frames.rs` reads it whole).
#[cfg(not(windows))]
#[test]
fn macho_and_coff_units_write_the_section() {
    for (target, name, atom) in [
        (
            "arm64-apple-macosx14.0.0",
            "__perry_inl",
            Some("lperry_inl$caller"),
        ),
        (
            "x86_64-apple-macosx14.0.0",
            "__perry_inl",
            Some("lperry_inl$caller"),
        ),
        ("x86_64-pc-windows-msvc", ".pinl$m", None),
    ] {
        for level in [OptimizationLevel::None, OptimizationLevel::Default] {
            let object = stamped(SECTION_UNIT, target, level, |tm, module, lines| {
                emit(tm, module, true, lines)
            })
            .unwrap();
            let file = object::File::parse(&*object).expect("an object");
            let sizes: Vec<u64> = file
                .sections()
                .filter(|s| s.name() == Ok(name))
                .map(|s| s.size())
                .collect();
            assert_eq!(sizes, [24], "{target} {level:?}: three records");
            if let Some(atom) = atom {
                assert!(
                    file.symbols()
                        .any(|s| s.name().is_ok_and(|n| n.starts_with(atom))),
                    "{target}: the records of a function are one atom: {:?}",
                    file.symbols()
                        .filter_map(|s| s.name().ok())
                        .collect::<Vec<_>>()
                );
                // The function names its atom: the linker reaches the frames'
                // functions before it asks which live-support atoms stay.
                let named = file.section_by_name("__text").expect("code").relocations().any(
                    |(_, r)| matches!(r.target(), RelocationTarget::Symbol(to)
                        if file.symbol_by_index(to).is_ok_and(|s| s.name().is_ok_and(|n| n.starts_with(atom)))),
                );
                assert!(named, "{target} {level:?}: the code names its records");
            }
        }
    }
}

/// A unit with chains is emitted by LLVM's own entry, with a handler on its
/// printer: without the handler that entry writes what
/// `write_to_memory_buffer` writes, byte for byte (each object from a module
/// of its own: emission changes the module). The unit calls `sin`: a
/// hand-built copy of the pipeline without the libcall names emitted a call
/// through an undefined register (build p4b2).
#[cfg(not(windows))]
#[test]
fn the_section_pipeline_emits_what_llvm_own_pipeline_emits() {
    for target in EMITTED {
        for level in [
            OptimizationLevel::None,
            OptimizationLevel::Less,
            OptimizationLevel::Default,
            OptimizationLevel::Aggressive,
        ] {
            let ours = stamped(SECTION_UNIT, target, level, |tm, module, _| {
                emit_with(tm, module, true, None)
            })
            .unwrap_or_else(|e| panic!("{target} {level:?}: {e}"));
            let stock = stamped(SECTION_UNIT, target, level, |tm, module, _| {
                Ok(tm
                    .write_to_memory_buffer(module, inkwell::targets::FileType::Object)
                    .map_err(|e| anyhow!("{e}"))?
                    .as_slice()
                    .to_vec())
            })
            .unwrap_or_else(|e| panic!("{target} {level:?}: {e}"));
            assert!(
                ours == stock,
                "{target} {level:?}: {} and {} bytes",
                ours.len(),
                stock.len()
            );
        }
    }
}

/// One of each object format and architecture perry writes the section for.
#[cfg(not(windows))]
const EMITTED: [&str; 5] = [
    LINUX[0],
    LINUX[1],
    "arm64-apple-macosx14.0.0",
    "x86_64-apple-macosx14.0.0",
    "x86_64-pc-windows-msvc",
];

/// The passes of a unit with chains are the passes LLVM's entry adds: the
/// emission taps that entry's pass manager and adds nothing. What it relies
/// on is that exactly one of those passes is the target's printer, for
/// objects and for text, at every level; an LLVM whose entry stops adding
/// one fails here (and fails the compile of a unit with chains, never
/// silently).
#[cfg(not(windows))]
#[test]
fn llvm_own_entry_adds_exactly_one_printer() {
    use std::ffi::{CStr, c_char, c_void};
    unsafe extern "C" {
        fn perry_llvm_emission_passes(
            machine: *mut c_void,
            object: bool,
            names: *mut *mut c_char,
        ) -> u32;
    }
    super::super::global_init(&[]);
    for target_name in EMITTED {
        for level in [OptimizationLevel::None, OptimizationLevel::Default] {
            for object in [true, false] {
                let triple = TargetTriple::create(target_name);
                let tm = Target::from_triple(&triple)
                    .expect("target")
                    .create_target_machine(
                        &triple,
                        super::super::default_cpu_for_triple(target_name),
                        "",
                        level,
                        RelocMode::PIC,
                        CodeModel::Default,
                    )
                    .expect("target machine");
                let mut names: *mut c_char = std::ptr::null_mut();
                // SAFETY: `tm` is live; `names` is a message the callee allocated.
                let (printers, names) = unsafe {
                    let printers =
                        perry_llvm_emission_passes(tm.as_mut_ptr().cast(), object, &mut names);
                    assert!(!names.is_null(), "{target_name}: no pass list");
                    let text = CStr::from_ptr(names).to_string_lossy().into_owned();
                    LLVMDisposeMessage(names);
                    (printers, text)
                };
                let names: Vec<&str> = names.lines().collect();
                assert_eq!(
                    printers, 1,
                    "{target_name} {level:?} object={object}: {names:?}"
                );
                // The printer is the last pass but one (the last frees the
                // machine function): every codegen pass is before it.
                assert!(names.len() > 20, "{target_name}: {names:?}");
                assert!(
                    names[names.len() - 2].contains("Assembly Printer"),
                    "{target_name} {level:?} object={object}: {:?}",
                    &names[names.len() - 3..]
                );
            }
        }
    }
}

/// A chain's number is its carrier's discriminator, 32 bits: the old limit
/// (0x7fff, the width of a statepoint ID field) is gone, and a table that
/// cannot be numbered fails the compile.
#[test]
fn a_chain_table_past_the_carrier_width_fails_the_compile() {
    assert_eq!(chain_number(0).unwrap(), 1);
    assert_eq!(chain_number(0x7fff).unwrap(), 0x8000);
    assert_eq!(
        chain_number(u32::MAX as usize - 1).unwrap(),
        MAX_INLINE_CHAINS
    );
    let error = chain_number(u32::MAX as usize).unwrap_err().to_string();
    assert!(
        error.contains("more than 4294967295 inline chains"),
        "{error}"
    );
}

#[cfg(not(windows))]
const DEBUG_TAIL: &str = r#"
!llvm.dbg.cu = !{!0}
!llvm.module.flags = !{!2}
!0 = distinct !DICompileUnit(language: DW_LANG_C, file: !1, emissionKind: KIND)
!1 = !DIFile(filename: "c.ts", directory: "")
!2 = !{i32 2, !"Debug Info Version", i32 3}
!3 = !DISubroutineType(types: !4)
!4 = !{}
"#;

/// A unit with its own debug info (`-g`): a call there that has a
/// discriminator of its own and no chain gets no record, and the unit keeps
/// its line table.
#[cfg(not(windows))]
#[test]
fn a_discriminator_of_the_unit_own_debug_info_is_not_a_chain() {
    let ir = format!(
        r#"
declare void @may_collect()
define double @perry_method_C_at(double %x) "perry-js-frame" "perry-inline-carrier" !dbg !7 {{
  ret double %x, !dbg !DILocation(line: 0, scope: !7)
}}
define internal double @"perry_method_C_at$pshape"(double %x) alwaysinline "perry-js-frame" "perry-inline-carrier" !dbg !5 {{
  call void @may_collect(), !dbg !DILocation(line: 3, scope: !5)
  ret double %x, !dbg !DILocation(line: 3, scope: !5)
}}
define double @caller(double %x) "perry-js-frame" "perry-inline-carrier" !dbg !9 {{
  call void @may_collect(), !dbg !DILocation(line: 8, scope: !8)
  %v = call double @"perry_method_C_at$pshape"(double %x), !dbg !DILocation(line: 9, scope: !9)
  call void @may_collect(), !dbg !DILocation(line: 10, scope: !6)
  ret double %v, !dbg !DILocation(line: 11, scope: !9)
}}
{}
!5 = distinct !DISubprogram(name: "body", file: !1, line: 1, type: !3, unit: !0, spFlags: DISPFlagDefinition)
!6 = !DILexicalBlockFile(scope: !9, file: !1, discriminator: 1)
!7 = distinct !DISubprogram(name: "public", file: !1, line: 1, type: !3, unit: !0, spFlags: DISPFlagDefinition)
!8 = !DILexicalBlockFile(scope: !9, file: !1, discriminator: 7)
!9 = distinct !DISubprogram(name: "caller", file: !1, line: 8, type: !3, unit: !0, spFlags: DISPFlagDefinition)
"#,
        DEBUG_TAIL.replace("KIND", "LineTablesOnly")
    );
    for target in LINUX {
        let (lines, object) = stamped(
            &ir,
            target,
            OptimizationLevel::Default,
            |tm, module, lines| Ok((lines.to_string(), emit(tm, module, true, lines)?)),
        )
        .unwrap();
        assert_eq!(lines, format!("{INLINE_CHAIN_LINE}1\tperry_method_C_at\n"));
        let records = elf_records(&object);
        let frames: Vec<(&str, &str)> = records
            .iter()
            .map(|(holder, _, _, frame)| (holder.as_str(), frame.as_str()))
            .collect();
        assert_eq!(frames, [("caller", "perry_method_C_at")], "{target}");
        let file = object::File::parse(&*object).expect("an object");
        assert!(file.section_by_name(".debug_line").is_some(), "{target}");
    }
}

/// A chained call never loses its chain silently. `stamp` makes it
/// `nomerge` and `notail` (the two arms of `SECTION_UNIT` stay two calls,
/// above); a location that is inside a carrier block without being a
/// chain's own is what merging two chained calls leaves, and a chained call
/// emitted as a jump has no return address: both fail the compile.
#[cfg(not(windows))]
#[test]
fn a_call_that_lost_its_chain_fails_the_compile() {
    let unit = |call: &str, scope: &str| {
        format!(
            r#"
declare void @ext()
define void @f() !dbg !5 {{
  {call} void @ext(), !dbg !DILocation(line: 0, scope: {scope})
  ret void
}}
define void @frame() {{
  ret void
}}
{}
!perry.inline.chains = !{{!6}}
!5 = distinct !DISubprogram(name: "f", file: !1, line: 1, type: !3, unit: !0, spFlags: DISPFlagDefinition)
!6 = distinct !DILexicalBlock(scope: !5, file: !1)
!7 = !DILexicalBlockFile(scope: !6, file: !1, discriminator: 1)
!8 = !DILexicalBlockFile(scope: !6, file: !1, discriminator: 0)
!9 = !DILexicalBlockFile(scope: !5, file: !1, discriminator: 1)
"#,
            DEBUG_TAIL.replace("KIND", "NoDebug")
        )
    };
    let emitted = |call: &str, scope: &str| -> Result<Vec<u8>> {
        super::super::global_init(&[]);
        let context = Context::create();
        let module = super::super::parse_ir_text(&context, &unit(call, scope), "lost_chain")?;
        let target_name = LINUX[0];
        let triple = TargetTriple::create(target_name);
        let target = Target::from_triple(&triple).map_err(|e| anyhow!("{e}"))?;
        let tm = target
            .create_target_machine(
                &triple,
                super::super::default_cpu_for_triple(target_name),
                "",
                OptimizationLevel::Default,
                RelocMode::PIC,
                CodeModel::Default,
            )
            .ok_or_else(|| anyhow!("no target machine"))?;
        module.set_triple(&triple);
        emit(
            &tm,
            &module,
            true,
            &format!("{INLINE_CHAIN_LINE}1\tframe\n"),
        )
    };
    // The chain's own location: one record.
    assert_eq!(elf_records(&emitted("call", "!7").unwrap()).len(), 1);
    // A discriminator outside a carrier block is the unit's own.
    assert_eq!(elf_records(&emitted("call", "!9").unwrap()).len(), 0);
    assert_eq!(elf_records(&emitted("call", "!5").unwrap()).len(), 0);
    // Merged: the nearest common scope of two chains is the block itself.
    for scope in ["!6", "!8"] {
        let error = emitted("call", scope).unwrap_err().to_string();
        assert!(error.contains("lost its inline chain"), "{scope}: {error}");
    }
    let error = emitted("tail call", "!7").unwrap_err().to_string();
    assert!(error.contains("emitted as a tail call"), "{error}");
}

/// Scanned targets without the inline-frame section keep recording bodies out
/// of line, as they did under shadow frames.
#[test]
fn android_and_openharmony_have_no_inline_frame_section() {
    for triple in [
        "aarch64-unknown-linux-android29",
        "x86_64-unknown-linux-android29",
        "aarch64-unknown-linux-ohos",
        "x86_64-unknown-linux-ohos",
    ] {
        assert!(crate::codegen::helpers::scan_target(triple), "{triple}");
        assert!(!section_applies(triple), "{triple}");
    }
    assert_eq!(
        section_applies("x86_64-unknown-linux-gnu"),
        cfg!(not(windows))
    );
}
