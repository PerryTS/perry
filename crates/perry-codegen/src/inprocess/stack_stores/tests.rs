use super::*;
use crate::inprocess::parse_ir_text;
use inkwell::context::Context;

const HEAD: &str = "declare void @collects()\n\
declare void @leaf() \"gc-leaf-function\"\n\
declare i64 @make()\n\
declare double @llvm.sqrt.f64(double)\n";

/// `body` behind the declarations, with the pass applied.
fn stored(body: &str) -> String {
    after(body, |module| {
        apply(module);
    })
}

fn after(body: &str, pass: impl Fn(&Module<'_>)) -> String {
    let context = Context::create();
    let module = parse_ir_text(&context, &format!("{HEAD}{body}"), "stack_stores").unwrap();
    pass(&module);
    module.verify().unwrap();
    module.print_to_string().to_string()
}

fn stores(ir: &str) -> Vec<&str> {
    ir.lines()
        .map(str::trim)
        .filter(|l| l.starts_with("store volatile"))
        .collect()
}

#[test]
fn a_value_live_across_a_collecting_call_is_stored() {
    let used_after = "define i64 @f(i64 %v) {\n call void @collects()\n ret i64 %v\n}";
    let ir = stored(used_after);
    let store = ir.find("store volatile i64 %v, ptr").expect("stored");
    assert!(store < ir.find("call void @collects()").unwrap(), "{ir}");
    assert_eq!(stores(&ir).len(), 1, "{ir}");
    // Controls: a call that cannot collect, by its declaration or its site.
    assert!(stores(&stored(&used_after.replace("collects", "leaf"))).is_empty());
    let marked = used_after.replace("collects()", "collects() \"gc-leaf-function\"");
    assert!(stores(&stored(&marked)).is_empty());
}

#[test]
fn a_dead_value_is_not_stored() {
    let ir = stored(
        "define i64 @f(i64 %v) {\n %w = add i64 %v, 1\n call void @collects()\n ret i64 7\n}",
    );
    assert!(stores(&ir).is_empty(), "{ir}");
    assert!(!ir.contains("alloca"), "{ir}");
}

/// A runtime function does not store its parameters, a compiled one does.
#[test]
fn an_operand_is_stored_unless_the_callee_is_compiled_code() {
    let ir = |callee: &str, head: &str| {
        let call = format!("call void {callee}(i64 %v)");
        let body = format!("define void @f(i64 %v, ptr %fp) {{\n {call}\n ret void\n}}");
        stored(&format!("{head}\n{body}"))
    };
    let runtime = ir("@js_use", "declare void @js_use(i64)");
    assert_eq!(stores(&runtime).len(), 1, "{runtime}");
    assert!(runtime.contains("store volatile i64 %v"), "{runtime}");
    // Through a value: the callee is not known.
    let unknown = ir("%fp", "");
    assert!(unknown.contains("store volatile i64 %v"), "{unknown}");
    // Controls: the callee's own frame has it, here or in another module.
    let other = ir("@perry_fn_m__g", "declare void @perry_fn_m__g(i64)");
    assert!(stores(&other).is_empty(), "{other}");
    let here = ir(
        "@g",
        "define i64 @g(i64 %p) {\n call void @collects()\n ret i64 %p\n}",
    );
    assert_eq!(stores(&here).len(), 1, "{here}");
    assert!(here.contains("store volatile i64 %p"), "{here}");
    // Control: a call that cannot collect.
    let leaf = ir(
        "@js_leaf",
        "declare void @js_leaf(i64) \"gc-leaf-function\"",
    );
    assert!(stores(&leaf).is_empty(), "{leaf}");
}

#[test]
fn a_proven_number_is_not_stored() {
    let number = "define double @f(double %a) {\n %n = fmul double %a, 3.0\n\
        %r = call double @llvm.sqrt.f64(double %n)\n %i = fptosi double %r to i32\n\
        call void @collects()\n %d = sitofp i32 %i to double\n %s = fadd double %r, %d\n\
        ret double %s\n}";
    assert!(stores(&stored(number)).is_empty());
    // Control: the parameter itself may be a boxed reference.
    let ir = stored(&number.replace("fadd double %r", "fadd double %a"));
    assert_eq!(stores(&ir).len(), 1, "{ir}");
    assert!(ir.contains("store volatile double %a"), "{ir}");
}

#[test]
fn a_loop_counter_is_not_stored_and_a_loop_reference_is() {
    let ir = stored(
        "define i64 @f(i64 %head, i32 %n) {\nentry:\n br label %loop\nloop:\n\
         %i = phi i32 [ 0, %entry ], [ %next, %loop ]\n\
         %item = phi i64 [ %head, %entry ], [ %made, %loop ]\n\
         %next = add i32 %i, 1\n %made = call i64 @make()\n\
         %tag = lshr i64 %item, 48\n call void @collects()\n\
         %sum = add i64 %tag, %item\n\
         %more = icmp ult i64 %sum, 9\n br i1 %more, label %loop, label %done\ndone:\n\
         ret i64 %made\n}",
    );
    let all = stores(&ir);
    assert!(all.iter().any(|s| s.contains("%item,")), "{ir}");
    assert!(all.iter().any(|s| s.contains("%made,")), "{ir}");
    for number in ["%i,", "%next,", "%tag,", "%n,"] {
        assert!(!all.iter().any(|s| s.contains(number)), "{number} in {ir}");
    }
}

#[test]
fn an_address_fills_its_slot() {
    let ir = stored(
        "define i32 @f(ptr %cell, i32 %raw) {\n %field = getelementptr i8, ptr %cell, i32 16\n\
         call void @collects()\n %x = load i32, ptr %field\n %y = add i32 %x, %raw\n\
         ret i32 %y\n}",
    );
    // The base is not used again: the address inside the cell names it.
    assert!(ir.contains("ptrtoint ptr %field to i64"), "{ir}");
    assert!(!ir.contains("ptrtoint ptr %cell"), "{ir}");
    assert!(ir.contains("zext i32 %raw to i64"), "{ir}");
    assert_eq!(stores(&ir).len(), 2, "{ir}");
}

#[test]
fn a_slot_is_cleared_when_its_value_is_dead() {
    let ir = stored(
        "define void @f(i64 %v, ptr %out) {\n call void @collects()\n\
         store i64 %v, ptr %out\n call void @collects()\n ret void\n}",
    );
    let all = stores(&ir);
    assert_eq!(
        all.iter().filter(|s| s.contains("i64 0,")).count(),
        2,
        "{ir}"
    );
}

/// The unwind edge of an invoke is a use behind the call like any other.
#[test]
fn a_value_only_a_handler_reads_is_stored() {
    let ir = stored(
        "declare i32 @__gxx_wasm_personality_v0(...)\n\
         define i64 @f(i64 %v) personality ptr @__gxx_wasm_personality_v0 {\n\
         invoke void @collects() to label %ok unwind label %pad\nok:\n ret i64 0\npad:\n\
         %cs = catchswitch within none [label %in] unwind to caller\nin:\n\
         %cp = catchpad within %cs [ptr null]\n catchret from %cp to label %out\nout:\n\
         ret i64 %v\n}",
    );
    assert!(ir.contains("store volatile i64 %v"), "{ir}");
}

/// Nothing reads the area, so the optimizer drops every store that is not
/// volatile (the control) and none that is.
#[test]
fn the_stores_survive_the_optimizer() {
    let ir = stored("define i64 @f(i64 %v) {\n call void @collects()\n ret i64 %v\n}");
    let target = crate::codegen::default_target_triple();
    let optimized = |ir: &str| {
        crate::inprocess::ir_after_passes(ir, &target, "stack_stores", "default<O2>").unwrap()
    };
    assert_eq!(stores(&optimized(&ir)).len(), 1);
    let plain = optimized(&ir.replace("store volatile", "store"));
    assert!(!plain.contains("store "), "{plain}");
}

/// What a function calls decides whether it starts with the poll.
#[test]
fn a_function_that_calls_the_runtime_polls_at_its_entry() {
    let ir = |call: &str| {
        let body = format!(
            "declare void @js_use(i64)\n\
             declare void @perry_fn_m__g(i64)\n\
             declare ptr @js_inline_arena_slow_alloc(ptr, i32, i32)\n\
             define void @__perry_wabi.js_use.0(i64 %v) {{\n\
             call void @js_use(i64 %v)\n\
             ret void\n}}\n\
             define ptr @__perry_wabi.js_inline_arena_slow_alloc.1(ptr %s) {{\n\
             %p = call ptr @js_inline_arena_slow_alloc(ptr %s, i32 8, i32 8)\n\
             ret ptr %p\n}}\n\
             define i64 @f(i64 %v, ptr %fp) {{\n\
             %a = alloca i64\n\
             store i64 %v, ptr %a\n\
             {call}\n\
             %w = load i64, ptr %a\n\
             %x = add i64 %w, %v\n\
             ret i64 %x\n}}"
        );
        after(&body, |module| {
            poll_at_entries(module);
            apply(module);
        })
    };
    for call in [
        "call void @js_use(i64 %v)",
        "call void @__perry_wabi.js_use.0(i64 %v)",
        "call void %fp(i64 %v)",
    ] {
        let ir = ir(call);
        let polls = ir.matches("call void @js_gc_loop_safepoint()").count();
        assert_eq!(polls, 1, "{ir}");
        let f = &ir[ir.find("define i64 @f(").unwrap()..];
        let at = |what: &str| f.find(what).unwrap_or_else(|| panic!("{what}: {f}"));
        // The frame slot stays in the entry block, before the test of the word.
        let test = at("load volatile i32, ptr @PERRY_GC_POLL_ARMED");
        assert!(at("%a = alloca i64") < test, "{f}");
        // Only a due collection takes the call, and the parameter is stored for it.
        assert!(test < at("gcpoll.due:"), "{f}");
        assert!(
            at("store volatile i64 %v") < at("@js_gc_loop_safepoint()"),
            "{f}"
        );
    }
    // Controls: compiled code, its refill, a leaf.
    for call in [
        "call void @perry_fn_m__g(i64 %v)",
        "call ptr @__perry_wabi.js_inline_arena_slow_alloc.1(ptr %fp)",
        "call void @js_use(i64 %v) \"gc-leaf-function\"",
    ] {
        let ir = ir(call);
        assert!(!ir.contains("js_gc_loop_safepoint"), "{ir}");
    }
}
