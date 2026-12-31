use super::*;
use crate::inprocess::{optimize_and_emit_module, parse_ir_text, single_piece};
use inkwell::context::Context;

const HEAD: &str = "declare void @collects()\n\
declare void @leaf() \"gc-leaf-function\"\n\
declare double @make()\n\
declare void @takes(i64)\n\
declare i32 @__gxx_personality_v0(...)\n";

/// `0x7FFD << 48`, taken off with 4800 bytes: ahead of every cell.
const OUTSIDE: &str = "-9222527611924648624";
/// The same without them, plus 8: inside.
const INSIDE: &str = "-9222527611924643832";

fn marked(body: &str) -> String {
    let context = Context::create();
    let module = parse_ir_text(&context, &format!("{HEAD}{body}"), "owner_words").unwrap();
    apply(&module);
    module.verify().unwrap();
    module.print_to_string().to_string()
}

fn marks(ir: &str) -> Vec<String> {
    ir.lines()
        .filter(|l| l.contains("perry.owner"))
        .filter_map(|l| Some(l.split_once("\"(")?.1.split_once(')')?.0.to_string()))
        .collect()
}

/// A base made of the box `%o` plus `OFFSET`, read behind `CALL` in a loop.
/// The load is volatile, or it moves behind the loop and the address with it.
const LOOP: &str = "define double @f(i64 %n) {\n\
entry:\n  %o = call double @make()\n  %bits = bitcast double %o to i64\n\
  %base = add i64 %bits, OFFSET\n  br label %loop\n\
loop:\n  %i = phi i64 [ 0, %entry ], [ %next, %loop ]\n  call void CALL()\n\
  %off = shl i64 %i, 3\n  %at = add i64 %base, %off\n  %p = inttoptr i64 %at to ptr\n\
  %v = load volatile double, ptr %p\n  %next = add i64 %i, 1\n  %more = icmp ult i64 %next, %n\n\
  br i1 %more, label %loop, label %exit\n\
exit:\n  ret double %v\n}\n";

fn loop_with(offset: &str, call: &str) -> String {
    LOOP.replace("OFFSET", offset).replace("CALL", call)
}

#[test]
fn the_owner_of_an_address_outside_its_cell_is_read_behind_the_call() {
    let ir = marked(&loop_with(OUTSIDE, "@collects"));
    assert_eq!(marks(&ir), ["i64 %bits"], "{ir}");
    let mark = ir.find("perry.owner").unwrap();
    assert!(ir.find("call void @collects").unwrap() < mark, "{ir}");
    // Control: no call that can collect.
    assert!(marks(&marked(&loop_with(OUTSIDE, "@leaf"))).is_empty());
}

#[test]
fn a_word_that_names_its_cell_needs_no_mark() {
    let inside = "define i64 @f() {\n  %o = call double @make()\n  %bits = bitcast double %o to i64\n\
        %at = add i64 %bits, OFFSET\n  call void @collects()\n  %p = inttoptr i64 %at to ptr\n\
        %v = load i64, ptr %p\n  ret i64 %v\n}";
    assert!(marks(&marked(&inside.replace("OFFSET", INSIDE))).is_empty());
    let ir = marked(&inside.replace("OFFSET", OUTSIDE));
    assert_eq!(marks(&ir), ["i64 %bits"], "{ir}");
}

/// Two owners meet: neither reaches the use by itself.
#[test]
fn owners_that_meet_in_a_phi_get_a_phi() {
    let ir = marked(&format!(
        "define i64 @f(i1 %c) {{\nentry:\n  br i1 %c, label %a, label %b\n\
a:\n  %x = call double @make()\n  %xb = bitcast double %x to i64\n  %xa = add i64 %xb, {OUTSIDE}\n  br label %join\n\
b:\n  %y = call double @make()\n  %yb = bitcast double %y to i64\n  %ya = add i64 %yb, {OUTSIDE}\n  br label %join\n\
join:\n  %at = phi i64 [ %xa, %a ], [ %ya, %b ]\n  call void @collects()\n\
  %p = inttoptr i64 %at to ptr\n  %v = load i64, ptr %p\n  ret i64 %v\n}}"
    ));
    assert!(
        ir.contains("%owner = phi double [ %x, %a ], [ %y, %b ]"),
        "{ir}"
    );
    assert!(marks(&ir).contains(&"double %owner".to_string()), "{ir}");
}

/// The call lies behind the use, and the loop comes back to the use.
#[test]
fn a_call_behind_the_use_in_a_loop_counts() {
    let ir = loop_with(OUTSIDE, "@leaf")
        .replace("  %next = add", "  call void @collects()\n  %next = add");
    assert_eq!(marks(&marked(&ir)), ["i64 %bits"], "{ir}");
}

/// The call lies ahead of the phi: only the phi of the owners reads them.
#[test]
fn a_call_ahead_of_the_phi_counts() {
    let ir = marked(&format!(
        "define i64 @f(i1 %c) {{\nentry:\n  br i1 %c, label %a, label %b\n\
a:\n  %x = call double @make()\n  %xb = bitcast double %x to i64\n  %xa = add i64 %xb, {OUTSIDE}\n\
  call void @collects()\n  br label %join\n\
b:\n  %y = call double @make()\n  %yb = bitcast double %y to i64\n  %ya = add i64 %yb, {OUTSIDE}\n  br label %join\n\
join:\n  %at = phi i64 [ %xa, %a ], [ %ya, %b ]\n\
  %p = inttoptr i64 %at to ptr\n  %v = load i64, ptr %p\n  ret i64 %v\n}}"
    ));
    assert_eq!(marks(&ir), ["i64 %xb"], "{ir}");
}

/// An address that goes on by a step from memory: the object stays its owner
/// however often the loop runs.
#[test]
fn a_step_from_memory_does_not_push_the_owner_out() {
    let ir = marked(&format!(
        "define i64 @f(ptr %steps) {{\nentry:\n  %o = call double @make()\n  %b = bitcast double %o to i64\n\
  %from = add i64 %b, {OUTSIDE}\n  br label %loop\n\
loop:\n  %at = phi i64 [ %from, %entry ], [ %next, %loop ]\n  call void @collects()\n\
  %p = inttoptr i64 %at to ptr\n  %v = load i64, ptr %p\n  %step = load i64, ptr %steps\n\
  %next = add i64 %at, %step\n  %more = icmp ne i64 %v, 0\n  br i1 %more, label %loop, label %exit\n\
exit:\n  ret i64 %v\n}}"
    ));
    let kept = ["%b", "%o"].iter().any(|o| {
        ir.lines().any(|l| {
            l.trim().starts_with("%owner")
                && l.contains(&format!("[ {o}, %entry ]"))
                && l.contains("[ %owner")
        })
    });
    assert!(kept, "{ir}");
}

/// A phi with no word on one way in: the owner of the others is made on their
/// way only, and a phi of owners stands for it (`marked` verifies the module).
#[test]
fn a_way_without_a_word_has_no_owner() {
    for none in ["undef", "poison"] {
        let ir = marked(&format!(
            "define i64 @f(i1 %c, i1 %d) {{\nentry:\n  br i1 %c, label %made, label %meet\n\
made:\n  %o = call double @make()\n  %b = bitcast double %o to i64\n\
  %out = add i64 %b, {OUTSIDE}\n  br label %meet\n\
meet:\n  %at = phi i64 [ {none}, %entry ], [ %out, %made ]\n  call void @collects()\n\
  br i1 %d, label %read, label %exit\n\
read:\n  %p = inttoptr i64 %at to ptr\n  %v = load i64, ptr %p\n  ret i64 %v\n\
exit:\n  ret i64 0\n}}"
        ));
        let owner = ir.lines().find(|l| l.trim().starts_with("%owner"));
        assert!(
            owner.is_some_and(|l| l.contains("null, %entry")
                || l.contains("0, %entry")
                || l.contains("0.000000e+00, %entry")),
            "{ir}"
        );
        assert!(!marks(&ir).is_empty(), "{ir}");
    }
}

/// The address of a cell outside itself goes into a call that may unwind. The
/// owner has to live over the call on the way out of it.
#[test]
fn an_argument_keeps_its_owner_until_the_call_returns() {
    let call = format!(
        "define void @f() {{\n  %o = call double @make()\n  %b = bitcast double %o to i64\n\
  %at = add i64 %b, {OUTSIDE}\n  call void @takes(i64 %at)\n  ret void\n}}"
    );
    let ir = marked(&call);
    assert_eq!(marks(&ir), ["i64 %b"], "{ir}");
    assert!(ir.find("call void @takes").unwrap() < ir.find("perry.owner").unwrap());
    let invoke = format!(
        "define void @f(i1 %c) personality ptr @__gxx_personality_v0 {{\nentry:\n  br i1 %c, label %go, label %out\n\
go:\n  %o = call double @make()\n  %b = bitcast double %o to i64\n  %at = add i64 %b, {OUTSIDE}\n\
  invoke void @takes(i64 %at) to label %out unwind label %pad\n\
out:\n  ret void\npad:\n  %l = landingpad {{ ptr, i32 }} cleanup\n  resume {{ ptr, i32 }} %l\n}}"
    );
    let ir = marked(&invoke);
    assert!(ir.contains("phi i64 [ %b, %go ]"), "{ir}");
    assert_eq!(marks(&ir), ["i64 %owner"], "{ir}");
    // Two such calls with one way out, which has a mark itself.
    let ir = marked(&format!(
        "define void @f(i1 %c) personality ptr @__gxx_personality_v0 {{\nentry:\n  %o = call double @make()\n\
  %b = bitcast double %o to i64\n  %at = add i64 %b, {OUTSIDE}\n  br i1 %c, label %one, label %two\n\
one:\n  invoke void @takes(i64 %at) to label %out unwind label %pad\n\
two:\n  invoke void @takes(i64 %at) to label %out unwind label %pad\n\
out:\n  call void @takes(i64 %at)\n  ret void\n\
pad:\n  %l = landingpad {{ ptr, i32 }} cleanup\n  resume {{ ptr, i32 }} %l\n}}"
    ));
    assert_eq!(marks(&ir), ["i64 %b"], "{ir}");
}

/// Numbers are no owners: a counter and a product cost nothing.
#[test]
fn numbers_get_no_mark() {
    let ir = marked(
        "define i64 @f(i64 %a) {\n  %m = mul i64 %a, 24\n  %s = shl i64 %a, 3\n  %n = add i64 %m, 4800\n\
  call void @collects()\n  %r = add i64 %n, %s\n  ret i64 %r\n}",
    );
    assert!(marks(&ir).is_empty(), "{ir}");
}

const CHILD: &str = "PERRY_OWNER_WORDS_CHILD";
const NAME: &str =
    "inprocess::owner_words::tests::the_machine_code_keeps_the_owner_and_the_checker_sees_it";

/// Through the pipeline and the back end, for the checker of the machine code
/// (`owner_check.cpp`): nothing to report with the pass, and a report without.
/// In a child process: both read the environment.
#[cfg(not(windows))]
#[test]
fn the_machine_code_keeps_the_owner_and_the_checker_sees_it() {
    if let Ok(triple) = std::env::var(CHILD) {
        let context = Context::create();
        let source = format!("{HEAD}{}", loop_with(OUTSIDE, "@collects"));
        let module = parse_ir_text(&context, &source, "owner_words").unwrap();
        let args = ["-O2", "-S"].map(String::from);
        let asm = optimize_and_emit_module(&module, &triple, &args, true).map(single_piece);
        println!("{}", String::from_utf8(asm.unwrap()).unwrap());
        return;
    }
    let run = |triple: &str, pass: &str| {
        let file = std::env::temp_dir().join(format!(
            "perry-owner-{}-{triple}-{pass}",
            std::process::id()
        ));
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", NAME, "--nocapture", "--test-threads=1"])
            .env(CHILD, triple)
            .env("PERRY_OWNER_CHECK", &file)
            .env("PERRY_OWNER_SABOTAGE", pass)
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
        let report = std::fs::read_to_string(&file).unwrap();
        std::fs::remove_file(&file).unwrap();
        assert!(report.contains("f\tsum\tcalls=2 "), "{report}");
        report
    };
    for triple in ["x86_64-unknown-linux-gnu", "aarch64-unknown-linux-gnu"] {
        let kept = run(triple, "no");
        assert!(kept.contains(" bare=0 arguments=0 "), "{triple}: {kept}");
        let lost = run(triple, "off");
        assert!(lost.contains("f\tbare\tcollects"), "{triple}: {lost}");
    }
}
