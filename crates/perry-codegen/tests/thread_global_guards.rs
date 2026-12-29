//! IR contract of the file-level variable guards (`codegen::thread_guard`):
//! every load and store of a guarded slot has one in a program with thread
//! agents, and no other program has any.

use perry_codegen::{CompileOptions, compile_module};
use perry_hir::types::Type;
use perry_hir::{Expr, Function, Module, Stmt};

fn function(id: u32, name: &str, body: Vec<Stmt>) -> Function {
    Function {
        byte_offset: 0,
        id,
        name: name.to_string(),
        type_params: Vec::new(),
        params: Vec::new(),
        return_type: Type::Any,
        body,
        is_async: false,
        is_generator: false,
        is_strict: true,
        is_exported: true,
        captures: Vec::new(),
        decorators: Vec::new(),
        was_plain_async: false,
        was_unrolled: false,
        construct_only: false,
    }
}

fn ir(agents: bool, workers: bool) -> String {
    let mut module = Module::new("guards.ts");
    for (id, name, init) in [
        (
            1,
            "object",
            Expr::Object(vec![("a".into(), Expr::Number(1.0))]),
        ),
        (2, "count", Expr::Number(7.0)),
        (3, "changed", Expr::Number(1.0)),
    ] {
        module.init.push(Stmt::Let {
            lexical: false,
            byte_offset: 0,
            id,
            name: name.to_string(),
            ty: Type::Any,
            mutable: true,
            init: Some(init),
        });
    }
    let read = |id| vec![Stmt::Return(Some(Expr::LocalGet(id)), 0)];
    module.functions.push(function(10, "readObject", read(1)));
    module.functions.push(function(11, "readCount", read(2)));
    module.functions.push(function(
        12,
        "write",
        vec![Stmt::Expr(Expr::LocalSet(3, Box::new(Expr::Number(2.0))))],
    ));
    let opts = CompileOptions {
        emit_ir_only: true,
        is_entry_module: false,
        program_has_thread_agents: agents,
        program_has_worker: workers,
        ..Default::default()
    };
    String::from_utf8(compile_module(&module, opts).expect("compiles")).unwrap()
}

fn body<'a>(ir: &'a str, name: &str) -> &'a str {
    let at = ir
        .find(&format!("@perry_fn_guards_ts__{name}("))
        .unwrap_or_else(|| panic!("{name}"));
    let start = ir[..at].rfind("define ").expect("a definition comes first");
    let end = ir[start..].find("\n}").expect("body end");
    &ir[start..start + end]
}

#[test]
fn programs_without_shared_slots_have_no_guard() {
    for (agents, workers) in [(false, false), (false, true)] {
        let ir = ir(agents, workers);
        for name in ["perry_thread_guard_", "PERRY_CURRENT_AGENT", "file-level"] {
            assert!(
                !ir.contains(name),
                "{name} agents={agents} workers={workers}"
            );
        }
    }
}

#[test]
fn shared_slots_are_guarded() {
    let ir = ir(true, false);
    assert!(body(&ir, "readObject").contains("@perry_thread_guard_read(double"));
    assert!(!body(&ir, "readCount").contains("perry_thread_guard_"));
    let write = body(&ir, "write");
    let guard = write.find("@perry_thread_guard_write(").expect("guard");
    let store = write.find("ptr @perry_global_guards_ts__3").expect("store");
    assert!(guard < store, "the guard comes before the store\n{write}");
    assert!(ir.contains("file-level variable 'changed'"));
}

/// Every agent of a program that also starts Workers has its own slots. A
/// thread starts with copies, so the read refuses only the word that says a
/// value was not copied, and the module lists its slots for the launch.
#[test]
fn slots_of_a_program_with_workers_are_copied() {
    let ir = ir(true, true);
    assert!(body(&ir, "readObject").contains("@perry_thread_guard_read_copy(double"));
    assert!(!body(&ir, "readCount").contains("perry_thread_guard_"));
    assert!(body(&ir, "write").contains("@perry_thread_guard_write("));
    let at = ir
        .find("define void @__perry_thread_slots_guards_ts(")
        .expect("the walker");
    let walker = &ir[at..at + ir[at..].find("\n}").unwrap()];
    for id in 1..=3 {
        let slot = format!("@js_thread_agent_slot(ptr @perry_global_guards_ts__{id}, i32 0");
        assert!(walker.contains(&slot), "{slot} in\n{walker}");
    }
}
