//! Collectors that answer "anywhere in this expression" descend through every
//! `Expr` variant, not only the ones they enumerate (#10654). `Math.sin(…)`
//! lowers to `Expr::MathSin`, which none of them names.

use std::collections::HashSet;

use perry_hir::{Function, Module, Stmt};

fn lower_src(src: &str) -> Module {
    let src = src.to_string();
    std::thread::Builder::new()
        .stack_size(32 * 1024 * 1024)
        .spawn(move || {
            let mut cache = perry_diagnostics::SourceCache::new();
            let parsed = perry_parser::parse_typescript_with_cache(&src, "test.ts", &mut cache)
                .expect("parse should succeed");
            perry_hir::lower_module(&parsed.module, "test", "test.ts")
                .expect("lowering should succeed")
        })
        .expect("spawn")
        .join()
        .expect("lowering thread")
}

fn function<'m>(module: &'m Module, name: &str) -> &'m Function {
    module
        .functions
        .iter()
        .find(|f| f.name == name)
        .unwrap_or_else(|| panic!("function `{name}` not lowered"))
}

fn let_id(stmts: &[Stmt], name: &str) -> u32 {
    stmts
        .iter()
        .find_map(|stmt| match stmt {
            Stmt::Let { id, name: n, .. } if n == name => Some(*id),
            _ => None,
        })
        .unwrap_or_else(|| panic!("no `let {name}`"))
}

#[test]
fn a_closure_write_under_an_unlisted_variant_is_not_an_int32_local() {
    let module = lower_src(
        "function f(): number {
            let x = 0;
            const g = () => { Math.sin(x = 0.5); };
            g();
            return x;
        }",
    );
    let body = &function(&module, "f").body;
    let x = let_id(body, "x");
    let ints = super::integer_locals::collect_integer_locals(
        body,
        &HashSet::new(),
        &HashSet::new(),
        &HashSet::new(),
        &HashSet::new(),
    );
    assert!(!ints.contains(&x), "`x = 0.5` missed: {ints:?}");
}

#[test]
fn a_local_read_under_an_unlisted_variant_is_found() {
    let module = lower_src("function f(p: number): number { return Math.sin(p); }");
    let f = function(&module, "f");
    let p = f.params[0].id;
    let [Stmt::Return(Some(value), _)] = f.body.as_slice() else {
        panic!("unexpected body: {:?}", f.body);
    };
    assert!(super::expr_contains_local_get(value, p));
}

#[test]
fn an_element_write_under_an_unlisted_variant_is_a_mutation() {
    let module = lower_src(
        "function f(): number[] {
            const a = [1, 2];
            Math.sin(a[0] = 5);
            return a;
        }",
    );
    let body = &function(&module, "f").body;
    let a = let_id(body, "a");
    assert!(super::has_any_mutation(body, a));
}

#[test]
fn a_worker_write_under_an_unlisted_variant_is_an_outer_write() {
    let module = lower_src(
        "function f(): number {
            let x = 0;
            const g = () => { Math.sin(x = 1); };
            g();
            return x;
        }",
    );
    let body = &function(&module, "f").body;
    let x = let_id(body, "x");
    let closure_body = body
        .iter()
        .find_map(|stmt| match stmt {
            Stmt::Let {
                name,
                init: Some(perry_hir::Expr::Closure { body, .. }),
                ..
            } if name == "g" => Some(body),
            _ => None,
        })
        .expect("closure `g`");
    let mut inner = HashSet::new();
    for stmt in closure_body {
        crate::lower_call::collect_closure_introduced_ids(stmt, &mut inner);
    }
    let mut writes = Vec::new();
    for stmt in closure_body {
        crate::lower_call::find_outer_writes_stmt(stmt, &inner, &mut writes);
    }
    assert!(writes.contains(&x), "{writes:?}");
}

fn unsigned_locals(body: &[Stmt]) -> HashSet<u32> {
    super::i32_locals::collect_unsigned_i32_locals(body)
}

#[test]
fn a_parameter_assigned_by_an_unsigned_shift_still_holds_its_argument() {
    let module = lower_src(
        "function f(x: number, v: any = x >>> 0) {
            let own = x >>> 0;
            own = (own ^ 5) >>> 0;
            return [v, own];
        }",
    );
    let f = function(&module, "f");
    let found = unsigned_locals(&f.body);
    assert!(!found.contains(&f.params[1].id), "parameter: {found:?}");
    assert!(found.contains(&let_id(&f.body, "own")), "own: {found:?}");
}

#[test]
fn a_closure_write_disqualifies_an_unsigned_local() {
    let module = lower_src(
        "function f(x: number) {
            let v: any = x >>> 0;
            const clear = () => { v = undefined; };
            clear();
            return v;
        }",
    );
    let body = &function(&module, "f").body;
    assert!(!unsigned_locals(body).contains(&let_id(body, "v")));
}
