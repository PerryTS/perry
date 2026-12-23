//! `widen_mutable_captures_stmts` sees closures, captures and assignments
//! under every `Expr` variant, not only the ones its walkers enumerate (#10654).
//! `Math.sin(…)` lowers to `Expr::MathSin`, which no walker here names.

use crate::ir::{Expr, Stmt};
use crate::lower::expr_function::closure_type_params_tests::{function_body, lower_src};
use crate::types::LocalId;

fn let_id(stmts: &[Stmt], name: &str) -> LocalId {
    stmts
        .iter()
        .find_map(|stmt| match stmt {
            Stmt::Let { id, name: n, .. } if n == name => Some(*id),
            _ => None,
        })
        .unwrap_or_else(|| panic!("no `let {name}`"))
}

/// `mutable_captures` of every closure in `stmts` that captures `id`.
fn mutable_captures_of_capturers(list: &[Stmt], id: LocalId) -> Vec<Vec<LocalId>> {
    fn expr(e: &Expr, id: LocalId, out: &mut Vec<Vec<LocalId>>) {
        if let Expr::Closure {
            captures,
            mutable_captures,
            body,
            ..
        } = e
        {
            if captures.contains(&id) {
                out.push(mutable_captures.clone());
            }
            stmts(body, id, out);
        }
        crate::walker::walk_expr_children(e, &mut |child| expr(child, id, out));
    }
    fn stmts(list: &[Stmt], id: LocalId, out: &mut Vec<Vec<LocalId>>) {
        for stmt in list {
            crate::walker::stmt_any_expr(stmt, &mut |e| {
                expr(e, id, out);
                false
            });
        }
    }
    let mut out = Vec::new();
    stmts(list, id, &mut out);
    out
}

fn assert_all_capturers_mutable(src: &str) {
    let module = lower_src(src);
    let body = function_body(&module, "f");
    let x = let_id(body, "x");
    let capturers = mutable_captures_of_capturers(body, x);
    assert!(!capturers.is_empty(), "no closure captures `x`");
    for mutable in capturers {
        assert!(mutable.contains(&x), "`x` captured by value: {mutable:?}");
    }
}

#[test]
fn a_write_in_a_closure_under_an_unlisted_variant_widens_its_siblings() {
    assert_all_capturers_mutable(
        "function f(): number {
            let x = 0;
            const get = () => x;
            Math.sin((() => { x = 5; return 0; })());
            return get();
        }",
    );
}

#[test]
fn a_scope_level_write_under_an_unlisted_variant_widens_capturers() {
    assert_all_capturers_mutable(
        "function f(): number {
            let x = 0;
            const get = () => x;
            Math.sin(x = 5);
            return get();
        }",
    );
}

#[test]
fn a_capturing_closure_under_an_unlisted_variant_is_widened() {
    assert_all_capturers_mutable(
        "function f(): number {
            let x = 0;
            const r = Math.sin((() => x)());
            x = 5;
            return r;
        }",
    );
}

/// Every closure that captures the `x` declared somewhere in `src` captures it
/// as a shared binding.
fn assert_x_is_shared_in(src: &str) {
    let mut module = lower_src(src);
    let mut roots = 0;
    crate::walker::module_for_each_code_root_mut(&mut module, &mut |root| {
        let mut declared = Vec::new();
        collect_x(root.stmts, &mut declared);
        for x in declared {
            let capturers = mutable_captures_of_capturers(root.stmts, x);
            assert!(!capturers.is_empty(), "no closure captures `x`");
            for mutable in capturers {
                assert!(mutable.contains(&x), "`x` captured by value: {mutable:?}");
            }
            roots += 1;
        }
    });
    assert!(roots > 0, "no `x` in {src}");
}

fn collect_x(list: &[Stmt], out: &mut Vec<LocalId>) {
    fn expr(e: &Expr, out: &mut Vec<LocalId>) {
        if let Expr::Closure { body, .. } = e {
            collect_x(body, out);
        }
        crate::walker::walk_expr_children(e, &mut |child| expr(child, out));
    }
    for stmt in list {
        if let Stmt::Let { id, name, .. } = stmt {
            if name == "x" {
                out.push(*id);
            }
        }
        crate::walker::stmt_for_each_child(stmt, &mut |child| {
            collect_x(std::slice::from_ref(child), out)
        });
        crate::walker::stmt_any_expr(stmt, &mut |e| {
            expr(e, out);
            false
        });
    }
}

const WRITTEN_AFTER_CAPTURE: &str =
    "() => { let x = 0; const get = () => x; x = 5; return get(); }";

#[test]
fn a_binding_of_a_closure_outside_every_function_body_is_widened() {
    for class in [
        "class C { f = @; }",
        "class C { f = { nested: @ }; }",
        "class C { static f = @; }",
        "class C { #f = @; get f() { return this.#f; } }",
        "const C = class { f = @; };",
    ] {
        assert_x_is_shared_in(&class.replace('@', WRITTEN_AFTER_CAPTURE));
    }
}

#[test]
fn a_binding_of_a_computed_member_is_widened() {
    for class in [
        "declare const k: any; class C { [k]() { return @; } }",
        "declare const k: any; class C { static get [k]() { return @; } }",
        "declare const k: any; class C { [k(@)]() { } }",
    ] {
        assert_x_is_shared_in(&class.replace('@', WRITTEN_AFTER_CAPTURE));
    }
}
