//! A dependency in an import cycle runs before this module body and may store
//! a heap value into one of its globals through a hoisted function. The
//! global must be a root by then, so the registration belongs to the module
//! preparation that precedes every dependency, never to the body.

use crate::{compile_module, CompileOptions};
use perry_hir::types::Type;
use perry_hir::{Expr, Function, Module, Stmt};

const ROOT: &str = "ptrtoint ptr @perry_global_roots_ts__1 to i64";

fn module() -> Module {
    let mut m = Module::new("roots.ts");
    m.functions.push(Function {
        id: 1,
        name: "read".into(),
        return_type: Type::Any,
        body: vec![Stmt::Return(Some(Expr::LocalGet(1)), 1)],
        byte_offset: 0,
        type_params: Vec::new(),
        params: Vec::new(),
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
    m.init.push(Stmt::Let {
        id: 1,
        name: "cache".into(),
        ty: Type::Any,
        mutable: true,
        byte_offset: 1,
        lexical: true,
        init: Some(Expr::Array(Vec::new(), None)),
    });
    m
}

/// The function whose body holds `needle`: its name.
fn holder<'a>(ir: &'a str, needle: &str) -> &'a str {
    let at = ir.find(needle).unwrap_or_else(|| panic!("no {needle}"));
    let define = ir[..at].rfind("\ndefine ").expect("inside a function");
    let name = &ir[define..][ir[define..].find("@").unwrap()..];
    &name[..name.find("(").unwrap()]
}

#[test]
fn module_globals_are_roots_before_any_dependency_body() {
    for is_entry_module in [true, false] {
        let opts = CompileOptions {
            emit_ir_only: true,
            is_entry_module,
            ..Default::default()
        };
        let ir = String::from_utf8(compile_module(&module(), opts).unwrap()).unwrap();
        assert_eq!(ir.matches(ROOT).count(), 1, "registered once");
        let chunk = holder(&ir, ROOT);
        assert_eq!(
            holder(&ir, &format!("call void {chunk}()")),
            "@__perry_prepare_literals_roots_ts",
            "entry={is_entry_module}"
        );
    }
}
