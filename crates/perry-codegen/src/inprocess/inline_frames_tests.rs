use super::*;
use inkwell::OptimizationLevel;
use inkwell::context::Context;
use inkwell::passes::PassBuilderOptions;
use inkwell::targets::{CodeModel, RelocMode, Target, TargetTriple};

/// `prepare`, `always-inline`, `stamp` over `ir`: the chain lines and the
/// module's IR afterwards.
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
                crate::linker::STATEPOINT_INLINE_PASS,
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
define double @body(double %x) alwaysinline "perry-js-frame" gc "statepoint-example" {
  call void @may_collect()
  ret double %x
}
define double @caller(double %x) gc "statepoint-example" {
  %v = call double @body(double %x)
  ret double %v
}
"#;
    let (lines, after) = chains_for(ir, "coff_frame", "x86_64-pc-windows-msvc").unwrap();
    assert!(lines.is_empty(), "{lines}");
    assert!(after.contains("call double @body("), "{after}");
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
define double @perry_method_C_put(double %x) gc "statepoint-example" {{
  call void @may_collect()
  ret double %x
}}
define internal double @"perry_method_C_put{suffix}"(double %x) alwaysinline "perry-js-frame" gc "statepoint-example" {{
  call void @may_collect()
  ret double %x
}}
define double @caller(double %x) gc "statepoint-example" {{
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
define internal double @"{name}"(double %x) alwaysinline "perry-js-frame" gc "statepoint-example" {{
  call void @may_collect()
  ret double %x
}}
define double @caller(double %x) gc "statepoint-example" {{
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
define double @"perry_method_C_put$pshape"(double %x) alwaysinline "perry-js-frame" gc "statepoint-example" {
  call void @may_collect()
  ret double %x
}
define double @caller(double %x) gc "statepoint-example" {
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
define internal double @local_body(double %x) alwaysinline "perry-js-frame" gc "statepoint-example" {
  call void @may_collect()
  ret double %x
}
define double @kept_body(double %x) alwaysinline "perry-js-frame" gc "statepoint-example" {
  call void @may_collect()
  ret double %x
}
define double @caller(double %x) gc "statepoint-example" {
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
            crate::linker::STATEPOINT_INLINE_PASS,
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
define double @caller(double %x) "perry-js-frame" gc "statepoint-example" {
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
define internal double @"perry_method_C_put$sig"(double %x) noinline {FRAME} gc "statepoint-example" {{
  call void @may_collect()
  ret double %x
}}
define double @perry_method_C_put(double %x) alwaysinline gc "statepoint-example" {{
  %v = call double @"perry_method_C_put$sig"(double %x)
  ret double %v
}}
define double @caller(double %x) {FRAME} gc "statepoint-example" {{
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
define double @leaf(double %x) alwaysinline {FRAME} gc "statepoint-example" {{
  call void @may_collect()
  ret double %x
}}
define internal double @"perry_method_C_put$sig"(double %x) alwaysinline {FRAME} gc "statepoint-example" {{
  call void @may_collect()
  %v = call double @leaf(double %x)
  ret double %v
}}
define double @perry_method_C_put(double %x) gc "statepoint-example" {{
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
define double @"perry_method_C_put$sig"(double %x) noinline {FRAME} gc "statepoint-example" {{
  call void @may_collect()
  ret double %x
}}
define double @perry_method_C_put(double %x) alwaysinline gc "statepoint-example" {{
  %v = call double @"perry_method_C_put$sig"(double %x)
  ret double %v
}}
define double @"perry_method_C_put$spec_f64"(double %x) alwaysinline {FRAME} gc "statepoint-example" {{
  %v = call double @perry_method_C_put(double %x)
  ret double %v
}}
define double @caller(double %x) {FRAME} gc "statepoint-example" {{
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
define internal double @"perry_method_C_at$idx_u31_1$i32"(double %x) alwaysinline {FRAME} gc "statepoint-example" {{
  call void @may_collect()
  ret double %x
}}
define double @perry_method_C_at(double %x) alwaysinline {{
  %v = call double @"perry_method_C_at$idx_u31_1$i32"(double %x)
  ret double %v
}}
define double @caller(double %x) {FRAME} gc "statepoint-example" {{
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
define double @perry_method_C_at(double %x) {FRAME} gc "statepoint-example" !dbg !7 {{
  ret double %x, !dbg !DILocation(line: 0, scope: !7)
}}
define internal double @"perry_method_C_at$idx_u31_1$i32"(double %x) alwaysinline {FRAME} gc "statepoint-example" !dbg !5 {{
  call void @may_collect(), !dbg !DILocation(line: 3, scope: !5)
  ret double %x, !dbg !DILocation(line: 3, scope: !5)
}}
define internal double @"perry_method_C_at$idx_u31_1"(double %x) alwaysinline !dbg !6 {{
  %v = call double @"perry_method_C_at$idx_u31_1$i32"(double %x), !dbg !DILocation(line: 0, scope: {call_scope})
  ret double %v, !dbg !DILocation(line: 0, scope: !6)
}}
define double @caller(double %x) {FRAME} gc "statepoint-example" !dbg !9 {{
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

/// A stack map that carries no chains (COFF): a body with a recording call
/// stays a call, one whose only recording call is the stack-depth overflow
/// (which frame silence ignores) is still inlined, and nothing is stamped.
#[test]
fn a_target_without_chains_keeps_a_recording_body_a_call() {
    let ir = r#"
declare void @may_collect()
declare void @js_stack_overflow()
define double @recording(double %x) alwaysinline "perry-js-frame" gc "statepoint-example" {
  call void @may_collect()
  ret double %x
}
define double @checked(double %x) alwaysinline "perry-js-frame" gc "statepoint-example" {
  call void @js_stack_overflow()
  ret double %x
}
define double @caller(double %x) gc "statepoint-example" {
  %v = call double @recording(double %x)
  %w = call double @checked(double %v)
  ret double %w
}
"#;
    super::super::global_init(&[]);
    let context = Context::create();
    let module = super::super::parse_ir_text(&context, ir, "no_chains").unwrap();
    assert!(prepare(&module, own_scopes(&module), false).is_none());
    let noinline = enum_kind("noinline");
    let refused: Vec<String> = instructions(module.get_function("caller").unwrap().as_value_ref())
        .into_iter()
        .filter(|&i| is_call(i))
        .filter(|&i| {
            let attr = unsafe {
                llvm_sys::core::LLVMGetCallSiteEnumAttribute(
                    i,
                    LLVMAttributeFunctionIndex,
                    noinline,
                )
            };
            !attr.is_null()
        })
        .map(|i| name_of(called_function(i).unwrap()))
        .collect();
    assert_eq!(refused, ["recording"]);
}
