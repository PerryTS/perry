// `is_even` -> `is_odd` share a prototype (`musttail`); `is_odd` ->
// `is_even_num` -> `is_odd` do not (`tail`). `is_odd` returns through two
// branches and a phi; `is_even_num` clears a root slot after its call.
const MUTUAL: &str = r#"
declare void @may_collect()

define preserve_nonecc double @is_even(i32 %n) noinline "frame-pointer"="non-leaf" "perry-js-frame" "perry-proper-tail-calls" gc "statepoint-example" {
entry:
  call void @may_collect()
  %z = icmp eq i32 %n, 0
  br i1 %z, label %done, label %next
done:
  ret double 1.0
next:
  %m = sub i32 %n, 1
  %r = call preserve_nonecc double @is_odd(i32 %m)
  ret double %r
}

define preserve_nonecc double @is_odd(i32 %n) noinline "frame-pointer"="non-leaf" "perry-js-frame" "perry-proper-tail-calls" gc "statepoint-example" {
entry:
  %z = icmp eq i32 %n, 0
  br i1 %z, label %merge, label %next
next:
  %m = sub i32 %n, 1
  %d = sitofp i32 %m to double
  %r = call preserve_nonecc double @is_even_num(double %d)
  br label %join
join:
  br label %merge
merge:
  %v = phi double [ 0.0, %entry ], [ %r, %join ]
  ret double %v
}

define preserve_nonecc double @is_even_num(double %x) noinline "frame-pointer"="non-leaf" "perry-js-frame" "perry-proper-tail-calls" gc "statepoint-example" {
entry:
  %slot = alloca ptr addrspace(1)
  store ptr addrspace(1) null, ptr %slot
  call void @may_collect()
  %z = fcmp oeq double %x, 0.0
  br i1 %z, label %done, label %next
done:
  ret double 1.0
next:
  %y = fsub double %x, 1.0
  %m = fptosi double %y to i32
  %r = call preserve_nonecc double @is_odd(i32 %m)
  store ptr addrspace(1) null, ptr %slot
  ret double %r
}
"#;

fn emit(ir: &str, target: &str) -> String {
    let context = inkwell::context::Context::create();
    let module = crate::inprocess::parse_ir_text(&context, ir, "tail_calls").unwrap();
    let pieces = crate::inprocess::optimize_and_emit_module(
        &module,
        target,
        &["-O3".into(), "-S".into()],
        true,
    )
    .unwrap();
    String::from_utf8(crate::inprocess::single_piece(pieces)).unwrap()
}

/// The lines of `function`'s body.
fn body_of<'a>(asm: &'a str, function: &str) -> Vec<&'a str> {
    let start = asm
        .lines()
        .position(|l| {
            l.trim_start_matches('_')
                .starts_with(&format!("{function}:"))
        })
        .unwrap_or_else(|| panic!("no `{function}` in:\n{asm}"));
    asm.lines()
        .skip(start + 1)
        .take_while(|l| !l.contains(".cfi_endproc"))
        .map(str::trim)
        .filter(|l| !l.starts_with('.'))
        .collect()
}

/// The first word of each line of `function`'s body that names a sibling.
fn calls_in<'a>(asm: &'a str, function: &str) -> Vec<&'a str> {
    body_of(asm, function)
        .into_iter()
        .filter(|l| l.contains("is_even") || l.contains("is_odd"))
        .filter_map(|l| l.split_whitespace().next())
        .collect()
}

#[test]
fn mutual_recursion_jumps_instead_of_calling() {
    // Any jump, conditional or not, but no call.
    for (target, calls_insn) in [
        ("aarch64-apple-darwin", &["bl", "blr"][..]),
        ("x86_64-unknown-linux-gnu", &["call", "callq"][..]),
    ] {
        let asm = emit(MUTUAL, target);
        for f in ["is_even", "is_odd", "is_even_num"] {
            let calls = calls_in(&asm, f);
            assert!(
                !calls.is_empty() && !calls.iter().any(|c| calls_insn.contains(c)),
                "{target}: `{f}` must jump to its sibling, got {calls:?}:\n{asm}"
            );
            // A cycle of jumps never reaches a loop back-edge or the stack
            // limit; only this poll lets `worker.terminate()` end it.
            assert!(
                body_of(&asm, f)
                    .iter()
                    .any(|l| l.contains("PERRY_LOOP_INTERRUPT_ARMED")),
                "{target}: `{f}` must poll the interrupt word before jumping:\n{asm}"
            );
        }
    }
}

#[test]
fn node_platform_escaping_slot_runtime_callee_or_other_convention_keeps_the_call() {
    let escaping = r#"
declare void @take(ptr)
define preserve_nonecc double @f(i32 %n) "perry-js-frame" "perry-proper-tail-calls" gc "statepoint-example" {
entry:
  %slot = alloca i64
  call void @take(ptr %slot)
  %r = call preserve_nonecc double @f(i32 %n)
  ret double %r
}
"#;
    let runtime = r#"
declare preserve_nonecc double @js_helper(i32)
define preserve_nonecc double @f(i32 %n) "perry-js-frame" "perry-proper-tail-calls" gc "statepoint-example" {
entry:
  %r = call preserve_nonecc double @js_helper(i32 %n)
  ret double %r
}
"#;
    let convention = r#"
declare double @perry_fn_g(i32)
define preserve_nonecc double @f(i32 %n) "perry-js-frame" "perry-proper-tail-calls" gc "statepoint-example" {
entry:
  %r = call double @perry_fn_g(i32 %n)
  ret double %r
}
"#;
    let node = r#"
define preserve_nonecc double @f(i32 %n) "perry-js-frame" gc "statepoint-example" {
entry:
  %r = call preserve_nonecc double @f(i32 %n)
  ret double %r
}
"#;
    for ir in [escaping, runtime, convention, node] {
        let context = inkwell::context::Context::create();
        let module = crate::inprocess::parse_ir_text(&context, ir, "tail_calls").unwrap();
        assert_eq!(
            super::apply(&module, true).unwrap(),
            0,
            "{}",
            module.print_to_string()
        );
    }
}

#[test]
fn slots_lent_to_borrowing_helpers_keep_the_tail_call() {
    let ir = r#"
declare i64 @js_array_push_f64_spec_or_method(ptr, double, ptr)
declare void @js_literal_shape_initialize(double, ptr, ptr, i32)
@keys = global i64 0
define preserve_nonecc double @f(ptr %arr, double %v) noinline "perry-js-frame" "perry-proper-tail-calls" gc "statepoint-example" {
entry:
  %own = alloca i32
  %values = alloca [2 x double]
  %pushed = call i64 @js_array_push_f64_spec_or_method(ptr %arr, double %v, ptr %own)
  %first = getelementptr double, ptr %values, i64 0
  store double %v, ptr %first
  call void @js_literal_shape_initialize(double %v, ptr @keys, ptr %values, i32 2)
  %r = call preserve_nonecc double @f(ptr %arr, double %v)
  ret double %r
}
"#;
    let context = inkwell::context::Context::create();
    let module = crate::inprocess::parse_ir_text(&context, ir, "tail_calls").unwrap();
    assert_eq!(
        super::apply(&module, true).unwrap(),
        1,
        "{}",
        module.print_to_string()
    );
    let marked = module.print_to_string().to_string();
    assert!(
        marked.contains("musttail call preserve_nonecc double @f("),
        "{marked}"
    );

    // One slot lent to a borrowing helper does not excuse another one that
    // escapes to any other callee.
    let mixed = r#"
declare i64 @js_array_push_f64_spec_or_method(ptr, double, ptr)
declare void @take(ptr)
define preserve_nonecc double @f(ptr %arr, double %v) noinline "perry-js-frame" "perry-proper-tail-calls" gc "statepoint-example" {
entry:
  %own = alloca i32
  %kept = alloca double
  %pushed = call i64 @js_array_push_f64_spec_or_method(ptr %arr, double %v, ptr %own)
  call void @take(ptr %kept)
  %r = call preserve_nonecc double @f(ptr %arr, double %v)
  ret double %r
}
"#;
    let module = crate::inprocess::parse_ir_text(&context, mixed, "tail_calls_mixed").unwrap();
    assert_eq!(
        super::apply(&module, true).unwrap(),
        0,
        "{}",
        module.print_to_string()
    );

    // wasm32 reaches the helper through its ABI adapter; an adapter for any
    // other callee still lets the slot escape.
    for (adapted, marked) in [("js_array_push_f64_spec_or_method", 1), ("take", 0)] {
        let ir = format!(
            r#"
declare i64 @{adapted}(ptr, double, ptr)
define internal i64 @__perry_wabi.{adapted}.3(i64 %a, double %v, ptr %own) {{
  %p = inttoptr i64 %a to ptr
  %r = call i64 @{adapted}(ptr %p, double %v, ptr %own)
  ret i64 %r
}}
define double @f(i64 %arr, double %v) noinline "perry-js-frame" "perry-proper-tail-calls" {{
entry:
  %own = alloca i32
  %pushed = call i64 @__perry_wabi.{adapted}.3(i64 %arr, double %v, ptr %own)
  %r = call double @f(i64 %arr, double %v)
  ret double %r
}}
"#
        );
        let module = crate::inprocess::parse_ir_text(&context, &ir, "tail_calls_wabi").unwrap();
        assert_eq!(
            super::apply(&module, false).unwrap(),
            marked,
            "{}",
            module.print_to_string()
        );
    }
}

// The wasm32 shapes: shadow frames instead of statepoints. `is_even` clears a
// frame slot after its call; `is_odd` returns through a phi, which the
// optimizer merges into a shared `ret`.
#[cfg(feature = "target-wasi")]
const SHADOW: &str = r#"
declare ptr @__perry_shadow_frame_enter(i32)
declare void @__perry_shadow_frame_pop(i64)
declare void @js_shadow_slot_bind(i32, ptr)
declare void @js_shadow_slot_set(i32, i64)
declare void @may_collect()

define double @is_even(i32 %n) noinline "perry-js-frame" "perry-proper-tail-calls" {
entry:
  %handle = alloca i64
  %slot = alloca double
  %frame = call ptr @__perry_shadow_frame_enter(i32 1)
  store i64 7, ptr %handle
  call void @js_shadow_slot_bind(i32 0, ptr %slot)
  call void @may_collect()
  %z = icmp eq i32 %n, 0
  br i1 %z, label %done, label %next
done:
  %h0 = load i64, ptr %handle
  call void @__perry_shadow_frame_pop(i64 %h0)
  ret double 1.0
next:
  %m = sub i32 %n, 1
  %r = call double @is_odd(i32 %m)
  store double 0.0, ptr %slot
  call void @js_shadow_slot_set(i32 0, i64 0)
  %h1 = load i64, ptr %handle
  call void @__perry_shadow_frame_pop(i64 %h1)
  ret double %r
}

define double @is_odd(i32 %n) noinline "perry-js-frame" "perry-proper-tail-calls" {
entry:
  %handle = alloca i64
  %frame = call ptr @__perry_shadow_frame_enter(i32 0)
  store i64 7, ptr %handle
  call void @may_collect()
  %z = icmp eq i32 %n, 0
  br i1 %z, label %merge, label %next
next:
  %m = sub i32 %n, 1
  %d = sitofp i32 %m to double
  %r = call double @is_even_num(double %d)
  br label %merge
merge:
  %v = phi double [ 0.0, %entry ], [ %r, %next ]
  %h = load i64, ptr %handle
  call void @__perry_shadow_frame_pop(i64 %h)
  ret double %v
}

define double @is_even_num(double %x) noinline "perry-js-frame" "perry-proper-tail-calls" {
entry:
  %z = fcmp oeq double %x, 0.0
  br i1 %z, label %done, label %next
done:
  ret double 1.0
next:
  %y = fsub double %x, 1.0
  %m = fptosi double %y to i32
  %r = call double @is_odd(i32 %m)
  ret double %r
}
"#;

#[cfg(feature = "target-wasi")]
#[test]
fn wasm_shadow_frames_pop_before_a_return_call() {
    crate::function::set_program_proper_tail_calls(true);
    let context = inkwell::context::Context::create();
    let module = crate::inprocess::parse_ir_text(&context, SHADOW, "tail_calls").unwrap();
    // wasm32 roots through shadow frames, not statepoints.
    let pieces = crate::inprocess::optimize_and_emit_module(
        &module,
        "wasm32-unknown-wasip1",
        &["-O3".into(), "-S".into()],
        false,
    )
    .unwrap();
    let asm = String::from_utf8(crate::inprocess::single_piece(pieces)).unwrap();
    for f in ["is_even", "is_odd", "is_even_num"] {
        let start = asm
            .lines()
            .position(|l| l.starts_with(&format!("{f}:")))
            .unwrap_or_else(|| panic!("no `{f}` in:\n{asm}"));
        let body: Vec<&str> = asm
            .lines()
            .skip(start + 1)
            .take_while(|l| !l.contains("end_function"))
            .map(str::trim)
            .filter(|l| !l.starts_with('.'))
            .collect();
        let sibling = body
            .iter()
            .position(|l| l.contains("is_even") || l.contains("is_odd"))
            .unwrap_or_else(|| panic!("`{f}` calls no sibling:\n{asm}"));
        assert!(
            body[sibling].starts_with("return_call"),
            "`{f}` must leave its frame for the sibling:\n{asm}"
        );
        // The shadow frame is gone before the jump that reuses the wasm frame.
        let pops: Vec<_> = body
            .iter()
            .enumerate()
            .filter(|(_, l)| l.contains("__perry_shadow_frame_pop"))
            .map(|(i, _)| i)
            .collect();
        assert!(
            f == "is_even_num" || pops.iter().any(|&i| i < sibling),
            "`{f}` must pop its shadow frame before the jump:\n{asm}"
        );
    }
}
