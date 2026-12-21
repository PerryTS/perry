//! The function layout pass (`crate::function_order`), applied to the final
//! optimized module just before emission so that it sees exactly the
//! functions that become symbols.

use inkwell::attributes::AttributeLoc;
use inkwell::module::{Linkage, Module};
use inkwell::values::{AsValueRef, FunctionValue, InstructionOpcode};
use inkwell::AddressSpace;

use crate::function_order::{
    FunctionLayout, FunctionOrder, CONTINUATION_ATTR, RECORD_HOOK, STARTUP_ATTR,
};

pub(crate) fn apply(module: &Module<'_>, layout: &FunctionLayout, effective_target: &str) {
    apply_order(module, layout, effective_target);
    if matches!(layout, FunctionLayout::Default) && elf_target(effective_target) {
        place_start_run(module);
    }
    split_js_text(module);
    if crate::codegen::target_os_of(effective_target) == Some("windows") {
        tie_coff_records(module);
    }
    if effective_target.starts_with("wasm32") {
        tie_wasm_records(module);
    }
}

/// wasm: make each function that has a metadata record (`crate::fn_record`)
/// name it, and give the record a segment of its own.
///
/// wasm-ld keeps what a kept chunk's relocations name, and nothing else ties
/// two chunks: a COMDAT only folds duplicates, and there is no linked-to
/// section. So the edge from body to record has to be a relocation inside the
/// body. `i32.const <record>; drop` is the smallest instruction pair that
/// carries one; it has no effect, engines compile it to nothing and
/// `wasm-opt` deletes it. Placed here, on the final module, it is never
/// inlined into a caller, which would tie this record to that caller too.
///
/// The segment of its own is what a COMDAT is for here: globals that name one
/// section otherwise share one segment of the object, so one live record
/// would keep every other, and through their infos every body.
fn tie_wasm_records(module: &Module<'_>) {
    use inkwell::comdat::ComdatSelectionKind;
    let context = module.get_context();
    let builder = context.create_builder();
    let pointer = context.ptr_type(AddressSpace::default());
    let names_record = context.void_type().fn_type(&[pointer.into()], false);
    let mut global = module.get_first_global();
    while let Some(record) = global {
        global = record.get_next_global();
        let name = record.get_name().to_string_lossy().into_owned();
        let Some(function) =
            crate::fn_record::body_of_record_name(&name).and_then(|body| module.get_function(body))
        else {
            continue;
        };
        let Some(entry) = function.get_first_basic_block() else {
            continue;
        };
        // A body that folds with its copies in other objects takes its record
        // along; any other body's name is unique in the program, so its
        // record's is too.
        let comdat = function.as_global_value().get_comdat().unwrap_or_else(|| {
            let comdat = module.get_or_insert_comdat(&name);
            comdat.set_selection_kind(ComdatSelectionKind::Any);
            comdat
        });
        record.set_comdat(comdat);
        let mut at = entry.get_first_instruction();
        while let Some(alloca) = at.filter(|i| i.get_opcode() == InstructionOpcode::Alloca) {
            at = alloca.get_next_instruction();
        }
        match at {
            Some(instruction) => builder.position_before(&instruction),
            None => builder.position_at_end(entry),
        }
        let asm = context.create_inline_asm(
            names_record,
            "i32.const ${0:c}\ndrop".to_string(),
            "i".to_string(),
            true,
            false,
            None,
            false,
        );
        builder
            .build_indirect_call(names_record, asm, &[record.as_pointer_value().into()], "")
            .expect("the builder is positioned in the entry block");
    }
}

/// COFF: put each function that has a metadata record (`crate::fn_record`)
/// in a COMDAT it keys, and its record and its info in the same COMDAT, so
/// both are associative sections of the body's: `/OPT:REF` keeps them exactly
/// when it keeps the body (or, for the info, when live code names it; the
/// info names the body, so that keeps the body too). The info matters as much
/// as the record: a private global cannot lead a COFF COMDAT, so without this
/// every info of the unit shares one `.rdata` section, and one live info keeps
/// every body the others name. A body already in a COMDAT keeps that one (the
/// two then live with the COMDAT's leader, as the body does). Done here, on
/// the final module, because a COMDAT names a global the unit defines.
fn tie_coff_records(module: &Module<'_>) {
    use inkwell::comdat::ComdatSelectionKind;
    let mut global = module.get_first_global();
    while let Some(record) = global {
        global = record.get_next_global();
        let name = record.get_name().to_string_lossy().into_owned();
        let Some(body) = crate::fn_record::body_of_record_name(&name) else {
            continue;
        };
        let Some(function) = module.get_function(body) else {
            continue;
        };
        let body_global = function.as_global_value();
        let comdat = body_global.get_comdat().unwrap_or_else(|| {
            let comdat = module.get_or_insert_comdat(body);
            comdat.set_selection_kind(ComdatSelectionKind::NoDuplicates);
            body_global.set_comdat(comdat);
            comdat
        });
        record.set_comdat(comdat);
        if let Some(info) = module.get_global(&crate::fn_info::info_symbol(body)) {
            if info.get_comdat().is_none() && !info.is_declaration() {
                info.set_comdat(comdat);
            }
        }
    }
}

/// The program's start run, without a profile. The functions codegen marks
/// as module start code ([`STARTUP_ATTR`]: a module's initializer, its
/// evaluation record and body, its string and literal setup, the program
/// entry) and the functions they call directly are what every start of the
/// program runs, in module initialization order. Each module's lie in its
/// own stretch of the text among code that runs later or never, so one module
/// start maps a 64 KiB window of each stretch. Placed in the start sections,
/// the link gathers them into one run: native code in `.text.startup.<name>`
/// (the run behind the runtime's hot run, `hot_text_order`; GNU ld's default
/// script groups the same prefix), JS bodies in `perry_js_text.start.<name>`
/// at the front of the JS text section ([`JS_TEXT_LINK_RULE`]). Each keeps a
/// section of its own, so `--gc-sections` still drops it by itself.
///
/// Only direct calls count, one level deep: a top-level statement's callee
/// runs at start, the functions it reaches further may run much later. One
/// edge that is not a call counts too: an async or generator wrapper in the
/// run creates the closure that runs its body (the body, its call entry or
/// the closure's info record naming them is an operand of the closure's
/// creation, not a callee), and its first state runs when the wrapper is
/// called; the continuation the transform made of that body
/// ([`CONTINUATION_ATTR`]) joins the run, with the continuations it calls
/// directly (a call entry calls its body). A function LLVM found cold (only
/// reached on an error path) stays where it is, and so does a function that
/// names a section of its own.
///
/// [`JS_TEXT_LINK_RULE`]: crate::function_order::JS_TEXT_LINK_RULE
fn place_start_run<'ctx>(module: &Module<'ctx>) {
    let functions = defined_functions(module);
    let roots: Vec<FunctionValue<'ctx>> = functions
        .iter()
        .copied()
        .filter(|f| {
            f.get_string_attribute(AttributeLoc::Function, STARTUP_ATTR)
                .is_some()
        })
        .collect();
    if roots.is_empty() {
        return;
    }
    let mut start: Vec<FunctionValue<'ctx>> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let callees = roots.iter().flat_map(|root| direct_callees(*root));
    for f in roots.iter().copied().chain(callees) {
        if f.count_basic_blocks() > 0 && !is_cold(f) && seen.insert(f.as_value_ref()) {
            start.push(f);
        }
    }
    let mut bodies: Vec<FunctionValue<'ctx>> =
        start.iter().flat_map(|f| named_continuations(*f)).collect();
    while let Some(f) = bodies.pop() {
        if f.count_basic_blocks() > 0 && !is_cold(f) && seen.insert(f.as_value_ref()) {
            start.push(f);
            bodies.extend(
                direct_callees(f)
                    .into_iter()
                    .filter(|c| is_continuation(*c)),
            );
        }
    }
    let js_text = crate::codegen::helpers::JS_TEXT_SECTION_NAME;
    for f in start {
        let global = f.as_global_value();
        if global.get_comdat().is_some() {
            continue;
        }
        let name = f.get_name().to_string_lossy();
        let section = match global.get_section() {
            None => format!("{}{name}", crate::function_order::STARTUP_SECTION_PREFIX),
            Some(s) if s.to_bytes() == js_text.as_bytes() => {
                format!("{}{name}", crate::function_order::JS_START_SECTION_PREFIX)
            }
            Some(_) => continue,
        };
        global.set_section(Some(&section));
    }
}

/// The continuations ([`CONTINUATION_ATTR`]) `f` names as a value rather than
/// calls: the async or generator bodies whose closures it creates, named
/// directly or through a constant it names (the closure's info record).
fn named_continuations<'ctx>(f: FunctionValue<'ctx>) -> Vec<FunctionValue<'ctx>> {
    let mut out = Vec::new();
    for block in f.get_basic_block_iter() {
        let mut at = block.get_first_instruction();
        while let Some(inst) = at {
            at = inst.get_next_instruction();
            // SAFETY: C API reads of an instruction of a module this thread
            // owns, and of the constants it names; every handle stays inside
            // that module.
            unsafe {
                operand_continuations(inst.as_value_ref(), 0, &mut out);
            }
        }
    }
    out
}

/// The continuations among `value`'s operands; a global variable's
/// initializer and the constants in it are searched a few
/// levels deep (a record is a struct of pointers, maybe in an array).
///
/// # Safety
/// `value` is a live LLVM value of a module this thread owns.
unsafe fn operand_continuations<'ctx>(
    value: llvm_sys::prelude::LLVMValueRef,
    depth: u32,
    out: &mut Vec<FunctionValue<'ctx>>,
) {
    use llvm_sys::core::{
        LLVMGetInitializer, LLVMGetNumOperands, LLVMGetOperand, LLVMIsAConstant, LLVMIsAFunction,
        LLVMIsAGlobalVariable,
    };
    // SAFETY: the caller's contract; every handle read stays in that module.
    unsafe {
        for i in 0..LLVMGetNumOperands(value).max(0) {
            let operand = LLVMGetOperand(value, i as u32);
            if operand.is_null() {
                continue;
            }
            let function = LLVMIsAFunction(operand);
            if !function.is_null() {
                if let Some(g) = FunctionValue::new(function) {
                    if is_continuation(g) {
                        out.push(g);
                    }
                }
                continue;
            }
            if depth >= 3 {
                continue;
            }
            let global = LLVMIsAGlobalVariable(operand);
            if !global.is_null() {
                let init = LLVMGetInitializer(global);
                if !init.is_null() {
                    operand_continuations(init, depth + 1, out);
                }
                continue;
            }
            // A constant aggregate or expression (not a global: its uses
            // would lead anywhere).
            if depth > 0 && !LLVMIsAConstant(operand).is_null() {
                operand_continuations(operand, depth + 1, out);
            }
        }
    }
}

/// The function is a continuation of an async or generator wrapper's body.
fn is_continuation(f: FunctionValue<'_>) -> bool {
    f.get_string_attribute(AttributeLoc::Function, CONTINUATION_ATTR)
        .is_some()
}

/// LLVM's `cold` attribute: the function runs only on paths it judged rare.
fn is_cold(f: FunctionValue<'_>) -> bool {
    let kind = inkwell::attributes::Attribute::get_named_enum_kind_id("cold");
    f.get_enum_attribute(AttributeLoc::Function, kind).is_some()
}

/// The functions `f` calls directly (a call or an invoke, or the target of
/// a GC statepoint, which wraps every call after RS4GC), in program order.
fn direct_callees<'ctx>(f: FunctionValue<'ctx>) -> Vec<FunctionValue<'ctx>> {
    use llvm_sys::core::{LLVMGetCalledValue, LLVMGetOperand, LLVMGetValueName2, LLVMIsAFunction};
    let mut out = Vec::new();
    for block in f.get_basic_block_iter() {
        let mut at = block.get_first_instruction();
        while let Some(inst) = at {
            at = inst.get_next_instruction();
            if !matches!(
                inst.get_opcode(),
                InstructionOpcode::Call | InstructionOpcode::Invoke
            ) {
                continue;
            }
            // SAFETY: C API reads of a call instruction of a module this
            // thread owns; every handle stays inside that module.
            unsafe {
                let raw = inst.as_value_ref();
                let mut callee = LLVMIsAFunction(LLVMGetCalledValue(raw));
                if callee.is_null() {
                    continue;
                }
                let mut len = 0usize;
                let name = LLVMGetValueName2(callee, &mut len);
                let name = std::slice::from_raw_parts(name.cast::<u8>(), len);
                if name.starts_with(b"llvm.experimental.gc.statepoint") {
                    callee = LLVMIsAFunction(LLVMGetOperand(raw, 2));
                    if callee.is_null() {
                        continue;
                    }
                }
                if let Some(callee) = FunctionValue::new(callee) {
                    out.push(callee);
                }
            }
        }
    }
    out
}

/// Give every JS body still in the shared JS text section its own input
/// section, `perry_js_text.fn.<symbol>`: LLVM keeps one section for an
/// explicit section name even under function sections, and the link drops
/// unreferenced code only a whole input section at a time. The link rule
/// (`JS_TEXT_LINK_RULE`) gathers them back into the `perry_js_text` output
/// section. Bodies the order list placed already have a section of their own.
fn split_js_text(module: &Module<'_>) {
    let js_text = crate::codegen::helpers::JS_TEXT_SECTION_NAME;
    for f in defined_functions(module) {
        let global = f.as_global_value();
        if global
            .get_section()
            .is_some_and(|s| s.to_bytes() == js_text.as_bytes())
        {
            let name = f.get_name().to_string_lossy();
            global.set_section(Some(&format!(
                "{}{name}",
                crate::function_order::JS_FN_SECTION_PREFIX
            )));
        }
    }
}

fn apply_order(module: &Module<'_>, layout: &FunctionLayout, effective_target: &str) {
    match layout {
        FunctionLayout::Default => {}
        FunctionLayout::Record => record_first_calls(module),
        FunctionLayout::Order(order) => {
            if elf_target(effective_target) {
                place_listed_functions(module, order);
                if !order.is_empty()
                    && crate::codegen::target_os_of(effective_target) == Some("linux")
                {
                    back_hot_text(module);
                }
            }
        }
    }
}

/// Mach-O links order through ld64's `-order_file` and need no sections;
/// COFF and wasm keep the default layout.
fn elf_target(triple: &str) -> bool {
    !matches!(
        crate::codegen::target_os_of(triple),
        Some("macos" | "ios" | "tvos" | "watchos" | "visionos" | "windows")
    ) && !triple.contains("wasm")
}

fn defined_functions<'ctx>(module: &Module<'ctx>) -> Vec<FunctionValue<'ctx>> {
    module
        .get_functions()
        .filter(|f| f.count_basic_blocks() > 0)
        .collect()
}

/// Give every listed function its rank's section. A function in the JS text
/// section (x86_64 Linux) takes its rank there, so the JS hot run stays in
/// the range the `Error` capture classifies by (`JsTextRun`); any other
/// function that already names a section keeps it.
fn place_listed_functions(module: &Module<'_>, order: &FunctionOrder) {
    let js_text = crate::codegen::helpers::JS_TEXT_SECTION_NAME;
    for f in defined_functions(module) {
        let global = f.as_global_value();
        let name = f.get_name().to_string_lossy();
        let in_js_text = match global.get_section() {
            None => false,
            Some(s) if s.to_bytes() == js_text.as_bytes() => true,
            Some(_) => continue,
        };
        let section = match in_js_text {
            true => order.js_section_for(&name),
            false => order.section_for(&name),
        };
        if let Some(section) = section {
            global.set_section(Some(&section));
        }
    }
}

/// The linker supplies the exact rounded prefix. This call exists only in an
/// ordered Linux executable; normal IR and non-Linux IR stay unchanged.
fn back_hot_text(module: &Module<'_>) {
    let Some(main) = module.get_function("main") else {
        return;
    };
    let Some(entry) = main.get_first_basic_block() else {
        return;
    };
    let mut at = entry.get_first_instruction();
    while let Some(inst) = at {
        if inst.get_opcode() != InstructionOpcode::Alloca {
            break;
        }
        at = inst.get_next_instruction();
    }
    let Some(at) = at else { return };
    let ctx = module.get_context();
    let ptr = ctx.ptr_type(AddressSpace::default());
    let mut bounds = Vec::new();
    let bound = |name: &str| {
        let global = module
            .get_global(name)
            .unwrap_or_else(|| module.add_global(ctx.i8_type(), None, name));
        global.as_pointer_value().into()
    };
    for name in ["__perry_hot_text_start", "__perry_hot_text_limit"] {
        bounds.push(bound(name));
    }
    // The JS hot run (the ranked functions of the JS text section) is backed
    // the same way; on targets without the section it is empty.
    let js_bounds: Vec<inkwell::values::BasicMetadataValueEnum> =
        ["__perry_hot_js_text_start", "__perry_hot_js_text_limit"]
            .iter()
            .map(|n| bound(n))
            .collect();
    let hook = module.get_function("js_back_hot_text").unwrap_or_else(|| {
        module.add_function(
            "js_back_hot_text",
            ctx.void_type().fn_type(&[ptr.into(), ptr.into()], false),
            Some(Linkage::External),
        )
    });
    let builder = ctx.create_builder();
    builder.position_before(&at);
    for b in [&bounds, &js_bounds] {
        let call = builder.build_call(hook, b, "").expect("hot text call");
        call.add_attribute(
            AttributeLoc::Function,
            ctx.create_string_attribute("gc-leaf-function", ""),
        );
    }
}

/// Call the recording hook at the top of every defined function, after its
/// static allocas, with the function's private `{flag, name}` record. The
/// hook never reaches the collector; the call is marked a GC leaf.
fn record_first_calls(module: &Module<'_>) {
    let ctx = module.get_context();
    let ptr = ctx.ptr_type(AddressSpace::default());
    let functions = defined_functions(module);
    if functions.is_empty() {
        return;
    }
    let hook = module.get_function(RECORD_HOOK).unwrap_or_else(|| {
        module.add_function(
            RECORD_HOOK,
            ctx.void_type().fn_type(&[ptr.into()], false),
            Some(Linkage::External),
        )
    });
    let builder = ctx.create_builder();
    for (index, f) in functions.into_iter().enumerate() {
        let Some(entry) = f.get_first_basic_block() else {
            continue;
        };
        let mut at = entry.get_first_instruction();
        while let Some(inst) = at {
            if inst.get_opcode() != InstructionOpcode::Alloca {
                break;
            }
            at = inst.get_next_instruction();
        }
        let Some(at) = at else {
            continue;
        };
        let mut bytes = vec![0u8];
        bytes.extend_from_slice(f.get_name().to_bytes());
        bytes.push(0);
        let init = ctx.const_string(&bytes, false);
        let record = module.add_global(init.get_type(), None, &format!("__perry_fnorder.{index}"));
        record.set_linkage(Linkage::Private);
        record.set_initializer(&init);
        builder.position_before(&at);
        let call = builder
            .build_call(hook, &[record.as_pointer_value().into()], "")
            .expect("record call builds at a positioned builder");
        call.add_attribute(
            AttributeLoc::Function,
            ctx.create_string_attribute("gc-leaf-function", ""),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use inkwell::context::Context;
    use std::sync::Arc;

    const IR: &str = "define void @first() {\nentry:\n  %a = alloca i64\n  store i64 1, ptr %a\n  call void @second()\n  ret void\n}\ndefine void @second() {\nentry:\n  ret void\n}\ndefine void @third() {\nentry:\n  ret void\n}\ndeclare void @external()\n";

    fn module(ctx: &Context) -> Module<'_> {
        crate::inprocess::parse_ir_text(ctx, IR, "layout").expect("parses")
    }

    fn section(m: &Module<'_>, name: &str) -> Option<String> {
        m.get_function(name)?
            .as_global_value()
            .get_section()
            .map(|s| s.to_string_lossy().into_owned())
    }

    #[test]
    fn listed_functions_get_their_rank_and_the_rest_stay_put() {
        let ctx = Context::create();
        let m = module(&ctx);
        let order = Arc::new(FunctionOrder::parse("third\nstale_name\nfirst\nexternal\n"));
        apply(
            &m,
            &FunctionLayout::Order(order),
            "x86_64-unknown-linux-gnu",
        );
        m.verify().expect("verifies");
        assert_eq!(
            section(&m, "third").as_deref(),
            Some(".text.sorted.00000000")
        );
        assert_eq!(
            section(&m, "first").as_deref(),
            Some(".text.sorted.00000002")
        );
        assert_eq!(
            section(&m, "second"),
            None,
            "unlisted functions keep the default text"
        );
        assert_eq!(
            section(&m, "external"),
            None,
            "declarations are never placed"
        );
    }

    #[test]
    fn mach_o_and_coff_keep_the_default_sections() {
        for triple in ["arm64-apple-macosx15.0.0", "x86_64-pc-windows-msvc"] {
            let ctx = Context::create();
            let m = module(&ctx);
            let order = Arc::new(FunctionOrder::parse("first\nsecond\nthird\n"));
            apply(&m, &FunctionLayout::Order(order), triple);
            for name in ["first", "second", "third"] {
                assert_eq!(section(&m, name), None, "{triple} {name}");
            }
        }
    }

    #[test]
    fn recording_calls_the_hook_once_at_every_defined_entry() {
        let ctx = Context::create();
        let m = module(&ctx);
        apply(&m, &FunctionLayout::Record, "x86_64-unknown-linux-gnu");
        m.verify().expect("verifies");
        let ir = m.print_to_string().to_string();
        assert_eq!(
            ir.matches(&format!("call void @{RECORD_HOOK}(")).count(),
            3,
            "one hook call per defined function:\n{ir}"
        );
        // The call follows the allocas, so they stay static.
        let first = ir.split("define void @first()").nth(1).unwrap();
        let alloca = first.find("alloca").unwrap();
        let hook = first.find(RECORD_HOOK).unwrap();
        assert!(alloca < hook, "{first}");
        assert!(
            ir.contains("c\"\\00first\\00\""),
            "the record carries flag + name:\n{ir}"
        );
        assert!(ir.contains("\"gc-leaf-function\""), "{ir}");
    }

    #[test]
    fn huge_text_startup_is_only_in_nonempty_linux_ordered_main() {
        let ctx = Context::create();
        for (triple, names, want) in [
            ("x86_64-unknown-linux-gnu", "main", true),
            ("x86_64-unknown-linux-gnu", "", false),
            ("arm64-apple-macosx15.0.0", "main", false),
            ("x86_64-pc-windows-msvc", "main", false),
            ("aarch64-linux-android", "main", false),
        ] {
            let m = crate::inprocess::parse_ir_text(
                &ctx,
                "define i32 @main() {\nentry:\n %x = alloca i64\n ret i32 0\n}\n",
                "main",
            )
            .unwrap();
            apply(
                &m,
                &FunctionLayout::Order(Arc::new(FunctionOrder::parse(names))),
                triple,
            );
            m.verify().unwrap();
            let ir = m.print_to_string().to_string();
            assert_eq!(
                ir.contains("call void @js_back_hot_text("),
                want,
                "{triple}"
            );
            if want {
                assert!(ir.find("alloca").unwrap() < ir.find("call void").unwrap());
                assert!(ir.contains("@__perry_hot_text_start"));
                assert!(ir.contains("@__perry_hot_text_limit"));
            }
        }
    }

    /// On wasm a body names its own record once, after its allocas, and the
    /// record has a COMDAT (a segment of its own): the body's, if it has one.
    /// No other target changes.
    #[test]
    fn a_wasm_body_names_its_record() {
        let ir = [
            "$folded = comdat any",
            "@plain$fnrec = private constant i32 1, section \"perry_fnrec\", align 4",
            "@folded$fnrec = private constant i32 2, section \"perry_fnrec\", align 4",
            "define void @plain() {\nentry:\n  %slot = alloca i32\n  store i32 0, ptr %slot\n  ret void\n}",
            "define linkonce_odr void @folded() comdat {\nentry:\n  ret void\n}",
            "define void @bare() {\nentry:\n  ret void\n}",
            "",
        ]
        .join("\n");
        let ctx = Context::create();
        let m = crate::inprocess::parse_ir_text(&ctx, &ir, "records").expect("parses");
        let before = m.print_to_string().to_string();
        apply(&m, &FunctionLayout::Default, "aarch64-apple-macosx14.0.0");
        assert_eq!(before, m.print_to_string().to_string());

        apply(&m, &FunctionLayout::Default, "wasm32-unknown-wasip1");
        m.verify().expect("verifies");
        let after = m.print_to_string().to_string().replace('"', "");
        let body = |name: &str| {
            let start = after.find(&format!("@{name}()")).unwrap();
            after[start..].split_once("\n}").unwrap().0.to_string()
        };
        let plain = body("plain");
        assert_eq!(plain.matches("(ptr @plain$fnrec)").count(), 1, "{after}");
        assert!(plain.find("alloca").unwrap() < plain.find("asm").unwrap());
        assert!(plain.find("asm").unwrap() < plain.find("store").unwrap());
        assert_eq!(body("folded").matches("(ptr @folded$fnrec)").count(), 1);
        assert!(!body("bare").contains("asm"));
        let record = |name: &str| {
            let start = after.find(&format!("@{name}$fnrec = ")).unwrap();
            after[start..].lines().next().unwrap().to_string()
        };
        assert!(record("plain").contains(", comdat,"), "{after}");
        assert!(after.contains("$plain$fnrec = comdat any"), "{after}");
        assert!(record("folded").contains(", comdat($folded),"), "{after}");
    }

    #[test]
    fn the_default_layout_changes_nothing() {
        let ctx = Context::create();
        let m = module(&ctx);
        let before = m.print_to_string().to_string();
        apply(&m, &FunctionLayout::Default, "x86_64-unknown-linux-gnu");
        assert_eq!(before, m.print_to_string().to_string());
        assert!(!before.contains(RECORD_HOOK));
    }

    /// A module's start code: `m__init` (marked) calls the strings setup
    /// (marked) and a top-level callee in the JS text; that callee calls a
    /// function that runs later, and an error path calls a cold function.
    const START_IR: &str = "define void @m__init() \"perry-startup\" {\nentry:\n  call void @strings()\n  call void @top_level_callee()\n  call void @cold_path()\n  call void @external()\n  ret void\n}\ndefine void @strings() \"perry-startup\" {\nentry:\n  ret void\n}\ndefine void @top_level_callee() section \"perry_js_text\" {\nentry:\n  call void @runs_later()\n  ret void\n}\ndefine void @runs_later() section \"perry_js_text\" {\nentry:\n  ret void\n}\ndefine void @cold_path() cold {\nentry:\n  ret void\n}\ndefine void @unrelated() {\nentry:\n  ret void\n}\ndeclare void @external()\n";

    #[test]
    fn module_start_code_and_its_direct_callees_form_the_start_run() {
        let ctx = Context::create();
        let m = crate::inprocess::parse_ir_text(&ctx, START_IR, "start").expect("parses");
        apply(&m, &FunctionLayout::Default, "x86_64-unknown-linux-gnu");
        m.verify().expect("verifies");
        assert_eq!(
            section(&m, "m__init").as_deref(),
            Some(".text.startup.m__init")
        );
        assert_eq!(
            section(&m, "strings").as_deref(),
            Some(".text.startup.strings")
        );
        assert_eq!(
            section(&m, "top_level_callee").as_deref(),
            Some("perry_js_text.start.top_level_callee"),
            "a JS body keeps to the JS text section"
        );
        assert_eq!(
            section(&m, "runs_later").as_deref(),
            Some("perry_js_text.fn.runs_later"),
            "one level of direct calls only"
        );
        assert_eq!(section(&m, "cold_path"), None, "cold code stays out");
        assert_eq!(section(&m, "unrelated"), None);
    }

    /// An async wrapper called at start creates the closure of its body (the
    /// continuation) and of an unrelated callback; a generator wrapper names
    /// its closure's info record, which names the body's call entry; a
    /// continuation nothing in the run names stays put.
    const CONTINUATION_IR: &str = "declare i64 @make_closure(ptr)\ndefine void @m__init() \"perry-startup\" {\nentry:\n  call void @async_wrapper()\n  call void @gen_wrapper()\n  ret void\n}\ndefine void @async_wrapper() section \"perry_js_text\" {\nentry:\n  %c = call i64 @make_closure(ptr @body)\n  %d = call i64 @make_closure(ptr @callback)\n  ret void\n}\ndefine double @body() \"perry-continuation\" section \"perry_js_text\" {\nentry:\n  ret double 0.0\n}\ndefine double @callback() section \"perry_js_text\" {\nentry:\n  ret double 0.0\n}\ndefine double @other_body() \"perry-continuation\" section \"perry_js_text\" {\nentry:\n  ret double 0.0\n}\n@gen_info = internal constant { i64, ptr } { i64 1, ptr @gen_entry }\ndefine void @gen_wrapper() section \"perry_js_text\" {\nentry:\n  %c = call i64 @make_closure(ptr @gen_info)\n  ret void\n}\ndefine internal double @gen_entry() \"perry-continuation\" {\nentry:\n  %v = call double @gen_body()\n  ret double %v\n}\ndefine double @gen_body() \"perry-continuation\" {\nentry:\n  ret double 0.0\n}\n";

    #[test]
    fn an_async_wrapper_in_the_start_run_brings_its_body() {
        let ctx = Context::create();
        let m = crate::inprocess::parse_ir_text(&ctx, CONTINUATION_IR, "cont").expect("parses");
        apply(&m, &FunctionLayout::Default, "x86_64-unknown-linux-gnu");
        m.verify().expect("verifies");
        assert_eq!(
            section(&m, "async_wrapper").as_deref(),
            Some("perry_js_text.start.async_wrapper")
        );
        assert_eq!(
            section(&m, "body").as_deref(),
            Some("perry_js_text.start.body")
        );
        assert_eq!(
            section(&m, "callback").as_deref(),
            Some("perry_js_text.fn.callback"),
            "a closure that is not a continuation runs later"
        );
        assert_eq!(
            section(&m, "other_body").as_deref(),
            Some("perry_js_text.fn.other_body"),
            "a continuation no start-run function names stays put"
        );
        assert_eq!(
            section(&m, "gen_entry").as_deref(),
            Some(".text.startup.gen_entry"),
            "named through the closure's info record"
        );
        assert_eq!(
            section(&m, "gen_body").as_deref(),
            Some(".text.startup.gen_body"),
            "the body its call entry calls"
        );
    }

    #[test]
    fn the_start_run_is_elf_only_and_a_recorded_order_replaces_it() {
        for triple in [
            "arm64-apple-macosx15.0.0",
            "x86_64-pc-windows-msvc",
            "wasm32-wasip1",
        ] {
            let ctx = Context::create();
            let m = crate::inprocess::parse_ir_text(&ctx, START_IR, "start").expect("parses");
            apply(&m, &FunctionLayout::Default, triple);
            assert_eq!(section(&m, "m__init"), None, "{triple}");
        }
        let ctx = Context::create();
        let m = crate::inprocess::parse_ir_text(&ctx, START_IR, "start").expect("parses");
        let order = Arc::new(FunctionOrder::parse("strings\n"));
        apply(
            &m,
            &FunctionLayout::Order(order),
            "x86_64-unknown-linux-gnu",
        );
        assert_eq!(section(&m, "m__init"), None);
        assert_eq!(
            section(&m, "strings").as_deref(),
            Some(".text.sorted.00000000")
        );
    }
}
