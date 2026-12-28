use super::run;
use crate::inprocess::{global_init, parse_ir_text};
use inkwell::OptimizationLevel;
use inkwell::context::Context;
use inkwell::targets::{CodeModel, RelocMode, Target, TargetMachine, TargetTriple};

fn machine() -> TargetMachine {
    global_init(&[]);
    let triple = TargetTriple::create("x86_64-unknown-linux-gnu");
    let level = OptimizationLevel::Default;
    Target::from_triple(&triple)
        .unwrap()
        .create_target_machine(&triple, "", "", level, RelocMode::PIC, CodeModel::Default)
        .unwrap()
}

/// The IR of these definitions after the round.
fn after(is_native: bool, definitions: &str) -> String {
    let machine = machine();
    let marker = match is_native {
        true => "!perry.native_mode = !{!0}\n!0 = !{}\n",
        false => "",
    };
    let context = Context::create();
    let module = parse_ir_text(&context, &format!("{marker}{definitions}"), "early").unwrap();
    run(&module, &machine).unwrap();
    module.verify().unwrap();
    module.print_to_string().to_string()
}

/// A private function that stores `stores` numbers, one after the other.
fn slow(stores: usize) -> String {
    let mut text = "define internal void @slow(ptr %p) {\n".to_string();
    for i in 0..stores {
        text += &format!("  store volatile i32 {i}, ptr %p\n");
    }
    text + "  ret void\n}\n"
}

/// `step` has a slow path that nothing else calls, and `user` calls it twice.
fn step(attributes: &str) -> String {
    format!(
        "define internal i32 @step(ptr %p) {attributes} {{
  %x = load i32, ptr %p
  %c = icmp eq i32 %x, 0
  br i1 %c, label %rare, label %usual
rare:
  call void @slow(ptr %p)
  br label %usual
usual:
  ret i32 %x
}}
define i32 @user(ptr %p, ptr %q) {{
  %a = call i32 @step(ptr %p)
  %b = call i32 @step(ptr %q)
  %r = add i32 %a, %b
  ret i32 %r
}}
"
    )
}

fn calls(ir: &str, name: &str) -> usize {
    let call = format!("@{name}(");
    let is_call = |line: &&str| line.contains("call ") && line.contains(&call);
    ir.lines().filter(is_call).count()
}

#[test]
fn a_slow_path_with_one_caller_stays_a_call() {
    let ir = after(true, &(slow(200) + &step("")));
    // In `step` itself and in both places it went to.
    assert_eq!((calls(&ir, "step"), calls(&ir, "slow")), (0, 3), "{ir}");
    // A small one goes along.
    let ir = after(true, &(slow(3) + &step("")));
    assert_eq!((calls(&ir, "step"), calls(&ir, "slow")), (0, 0), "{ir}");
}

#[test]
fn what_must_stay_a_call_does() {
    let ir = after(true, &(slow(200) + &step("noinline")));
    assert_eq!((calls(&ir, "step"), calls(&ir, "slow")), (2, 1), "{ir}");
}

#[test]
fn every_function_is_as_private_as_before() {
    let text = slow(200) + &step("") + "define hidden void @kept() {\n  ret void\n}\n";
    let ir = after(true, &text);
    for start in [
        "define internal void @slow(",
        "define internal i32 @step(",
        "define i32 @user(",
        "define hidden void @kept(",
    ] {
        assert!(ir.contains(start), "{start}\n{ir}");
    }
}

#[test]
fn a_regular_module_is_left_alone() {
    let ir = after(false, &(slow(3) + &step("")));
    assert_eq!((calls(&ir, "step"), calls(&ir, "slow")), (2, 1), "{ir}");
}
