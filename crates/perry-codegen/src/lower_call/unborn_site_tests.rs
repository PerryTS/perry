//! R-PERF-NOW-UNBORN / R-STDOUT-WRITE-UNBORN: which sites call the direct
//! entries, and what stays the ordinary call.

use perry_hir::types::Type;
use perry_hir::{Expr, Function, Module as HirModule, Stmt};

fn compile(body: Vec<Stmt>) -> String {
    let mut hir = HirModule::new("unborn_site");
    hir.functions.push(Function {
        byte_offset: 0,
        id: 0,
        name: "build".to_string(),
        type_params: Vec::new(),
        params: Vec::new(),
        return_type: Type::Any,
        body,
        is_async: false,
        is_generator: false,
        is_strict: true,
        is_exported: false,
        captures: Vec::new(),
        decorators: Vec::new(),
        was_plain_async: false,
        was_unrolled: false,
        construct_only: false,
    });
    let opts = crate::CompileOptions {
        emit_ir_only: true,
        ..Default::default()
    };
    let bytes = crate::compile_module(&hir, opts).expect("test module compiles");
    String::from_utf8(bytes).expect("LLVM IR is UTF-8")
}

fn build_body(ir: &str) -> &str {
    let at = ir
        .lines()
        .position(|l| l.starts_with("define ") && l.contains("build"))
        .expect("the build function is defined");
    let start = ir.lines().take(at).map(|l| l.len() + 1).sum::<usize>();
    let end = ir[start..].find("\n}\n").expect("function body ends") + start;
    &ir[start..end]
}

fn call_line(body: &str, callee: &str) -> Option<usize> {
    body.lines()
        .position(|l| l.contains("call ") && l.contains(&format!("@{callee}(")))
}

fn calls(body: &str, callee: &str) -> bool {
    call_line(body, callee).is_some()
}

fn member_call(object: Expr, method: &str, args: Vec<Expr>) -> Expr {
    Expr::Call {
        callee: Box::new(Expr::PropertyGet {
            object: Box::new(object),
            property: method.into(),
            byte_offset: 40,
            byte_end: 50,
        }),
        args,
        type_args: vec![],
        byte_offset: 40,
        byte_end: 52,
        callee_text: None,
    }
}

fn performance() -> Expr {
    Expr::PropertyGet {
        object: Box::new(Expr::GlobalGet(0)),
        property: "performance".into(),
        byte_offset: 30,
        byte_end: 0,
    }
}

#[test]
fn performance_now_tries_the_direct_entry_and_keeps_the_ordinary_call() {
    let ir = compile(vec![Stmt::Expr(member_call(performance(), "now", vec![]))]);
    let body = build_body(&ir);
    let site = call_line(body, "js_performance_now_site").expect("the site's entry");
    // The decline: the accessor read of `performance`, then the method call.
    let read = call_line(body, "js_global_accessor_get").expect("the ordinary read");
    assert!(site < read, "the entry runs first: {body}");
}

#[test]
fn now_on_another_receiver_is_the_ordinary_call() {
    let ir = compile(vec![Stmt::Expr(member_call(
        Expr::Undefined,
        "now",
        vec![],
    ))]);
    assert!(!calls(build_body(&ir), "js_performance_now_site"));
    // An argument is no `performance.now()` this site answers.
    let ir = compile(vec![Stmt::Expr(member_call(
        performance(),
        "now",
        vec![Expr::Number(1.0)],
    ))]);
    assert!(!calls(build_body(&ir), "js_performance_now_site"));
}

#[test]
fn stdout_write_reads_its_callee_before_the_arguments_without_the_stream() {
    let arg = member_call(Expr::Undefined, "toString", vec![]);
    let ir = compile(vec![Stmt::Expr(member_call(
        Expr::ProcessStdout,
        "write",
        vec![arg],
    ))]);
    let body = build_body(&ir);
    let callee = call_line(body, "js_process_stdout_write_callee").expect("callee read");
    let call = call_line(body, "js_process_stdout_write_call").expect("the call");
    assert!(callee < call, "{body}");
    assert!(
        !calls(body, "js_process_stdout"),
        "the site never reads the stream itself: {body}"
    );
}

#[test]
fn a_dropped_stdout_on_registers_without_the_stream() {
    let on = || Expr::ProcessStdoutOn {
        event: Box::new(Expr::String("resize".into())),
        handler: Box::new(Expr::Undefined),
    };
    let ir = compile(vec![Stmt::Expr(on())]);
    let body = build_body(&ir);
    assert!(calls(body, "js_process_stdout_on_discard"), "{body}");
    assert!(!calls(body, "js_process_stdout_on"), "{body}");
    // A used value is the stream: the registering read returns it.
    let ir = compile(vec![Stmt::Expr(member_call(
        Expr::Undefined,
        "push",
        vec![on()],
    ))]);
    let body = build_body(&ir);
    assert!(calls(body, "js_process_stdout_on"), "{body}");
    assert!(!calls(body, "js_process_stdout_on_discard"), "{body}");
}
