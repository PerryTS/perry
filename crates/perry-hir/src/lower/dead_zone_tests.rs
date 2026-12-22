use std::collections::HashSet;

use crate::ir::*;
use crate::tdz_check;
use crate::types::LocalId;

fn lower(source: &str) -> Module {
    let parsed = perry_parser::parse_typescript(source, "dead_zone.ts").unwrap();
    crate::lower_module(&parsed, "dead_zone", "dead_zone.ts").unwrap()
}

/// The body of `function f` in a module that also declares `g`.
fn body(statements: &str) -> Vec<Stmt> {
    lower(&format!(
        "function g(x?: any): any {{ return x; }}\n\
         function f(p: any) {{ {statements} }}\n\
         export {{ f, g }};"
    ))
    .functions
    .into_iter()
    .find(|function| function.name == "f")
    .expect("function f")
    .body
}

/// The binding a dead-zone throw names, when `expr` is one.
fn thrown(expr: &Expr) -> Option<&str> {
    match expr {
        Expr::Call { callee, args, .. } => match (callee.as_ref(), args.as_slice()) {
            (Expr::ExternFuncRef { name, .. }, [Expr::String(binding)])
                if name == tdz_check::TDZ_THROW =>
            {
                Some(binding)
            }
            _ => None,
        },
        _ => None,
    }
}

/// Every binding a dead-zone throw of `stmts` names, in order.
fn throws(stmts: &[Stmt]) -> Vec<String> {
    let mut names = Vec::new();
    tdz_check::for_each_stmts_expr(stmts, &mut |expr| {
        names.extend(thrown(expr).map(str::to_string));
    });
    names
}

fn declared(stmts: &[Stmt], name: &str) -> Vec<LocalId> {
    let mut ids = Vec::new();
    tdz_check::for_each_stmt_deep(stmts, &mut |stmt| match stmt {
        Stmt::Let { id, name: n, .. } if n == name => ids.push(*id),
        _ => {}
    });
    ids
}

#[test]
fn a_store_evaluates_its_value_then_throws() {
    let stmts = body("y = g(1); let y; return y;");
    let Stmt::Expr(Expr::Sequence(parts)) = &stmts[0] else {
        panic!("{stmts:#?}");
    };
    assert!(matches!(parts[0], Expr::Call { .. }), "{parts:#?}");
    assert_eq!(thrown(&parts[1]), Some("y"), "{parts:#?}");
    assert_eq!(throws(&stmts), ["y"], "{stmts:#?}");
}

#[test]
fn a_read_throws_in_place_of_the_whole_access() {
    for read in [
        "y;",
        "y.p;",
        "y.push(g());",
        "y(g());",
        "new y(g());",
        "y?.p;",
        "y`a`;",
        "(y as any)!.p.q();",
        "y++;",
    ] {
        let stmts = body(&format!("{read} let y: any;"));
        let Stmt::Expr(expr) = &stmts[0] else {
            panic!("{read}: {stmts:#?}");
        };
        assert_eq!(thrown(expr), Some("y"), "{read}: {stmts:#?}");
    }
}

#[test]
fn the_nearest_binding_shadows_even_before_its_declaration() {
    let stmts = body("{ g(p); let p = 1; } g(p); { g(Map); const Map = 1; }");
    assert_eq!(throws(&stmts), ["p", "Map"], "{stmts:#?}");
}

#[test]
fn a_reference_after_the_declaration_reads_the_binding() {
    let stmts = body("if (p) y; let y = 1; const r = y; y = r; return () => y;");
    assert_eq!(throws(&stmts), ["y"], "{stmts:#?}");
    let y = declared(&stmts, "y")[0];
    assert!(
        stmts.iter().any(
            |stmt| matches!(stmt, Stmt::Let { name, init: Some(Expr::LocalGet(id)), .. } if name == "r" && *id == y)
        ),
        "{stmts:#?}"
    );
}

/// A name another scope declares is no reference to this one's binding, so the
/// block registers no placeholder and its ids stay consecutive.
#[test]
fn a_list_without_an_early_reference_is_untouched() {
    let stmts = body("{ const r = 1; g(r); } for (const r of p) g(r); const r = 2; return r;");
    assert!(throws(&stmts).is_empty(), "{stmts:#?}");
    let shadowed = body("{ const q = 1; g(q); } for (const q of p) g(q); const r = 2; return r;");
    assert_eq!(
        declared(&stmts, "r").last(),
        declared(&shadowed, "r").last()
    );
}

#[test]
fn a_binding_an_earlier_closure_captures_keeps_its_cell() {
    let stmts = body("const read = () => y; g(y); y = 2; let y = 1; return read;");
    assert_eq!(throws(&stmts), ["y", "y"], "{stmts:#?}");
    let y = declared(&stmts, "y")[0];
    assert!(
        stmts
            .iter()
            .any(|stmt| matches!(stmt, Stmt::PreallocateTdzBoxes(ids) if ids.contains(&y))),
        "{stmts:#?}"
    );
    let mut captured = HashSet::new();
    tdz_check::for_each_stmts_expr(&stmts, &mut |expr| {
        if let Expr::Closure { captures, .. } = expr {
            captured.extend(captures.iter().copied());
        }
    });
    assert_eq!(captured, HashSet::from([y]), "{stmts:#?}");
}

/// A spread literal's parts are lowered inside a builder's scope that also
/// runs in place.
#[test]
fn a_spread_reads_the_dead_zone() {
    assert_eq!(throws(&body("g({ ...y }); let y = {};")), ["y"]);
    assert_eq!(throws(&body("g({ a: y, ...p }); let y = {};")), ["y"]);
}

/// The builder of a used destructuring assignment is a closure that runs in
/// place: it throws, and captures no placeholder.
#[test]
fn a_synthesized_builder_throws_and_captures_nothing() {
    let stmts = body("const r = ([y] = g()); let y; return r;");
    assert!(throws(&stmts).contains(&"y".to_string()), "{stmts:#?}");
    tdz_check::for_each_stmts_expr(&stmts, &mut |expr| {
        if let Expr::Closure { captures, .. } = expr {
            assert!(captures.is_empty(), "{stmts:#?}");
        }
    });
}

#[test]
fn declarators_and_patterns_are_ordered() {
    assert_eq!(throws(&body("let a = b, b = 1;")), ["b"]);
    assert!(throws(&body("let a = 1, b = a;")).is_empty());
    assert_eq!(throws(&body("let { a = b, b } = p;")), ["b"]);
    assert!(throws(&body("let { a, b = a } = p;")).is_empty());
    assert_eq!(throws(&body("let y = y;")), ["y"]);
}

#[test]
fn loop_heads_and_switch_cases_have_a_dead_zone() {
    assert_eq!(throws(&body("for (const x of [x]) g(x);")), ["x"]);
    assert_eq!(throws(&body("for (const p in p) g(p);")), ["p"]);
    assert_eq!(
        throws(&body("for (let i = n, n = 1; i < n; i++) g(i);")),
        ["n"]
    );
    let cases = "switch (p) { case p: g(p); break; default: let p = 1; g(p); }";
    assert_eq!(throws(&body(cases)), ["p", "p"]);
}

#[test]
fn a_class_is_in_its_dead_zone_until_it_is_defined() {
    assert_eq!(throws(&body("new C(); class C {} return new C();")), ["C"]);
    assert_eq!(
        throws(&body("C.s; C = 1 as any; class C { static s = 1; }")),
        ["C", "C"]
    );
    // The heritage stands in the class and in the statement that defines it.
    for heritage in ["class A extends B {} class B {}", "class A extends A {}"] {
        assert!(!throws(&body(heritage)).is_empty(), "{heritage}");
    }
    // A member body runs later and names the later class.
    assert!(throws(&body("class A { m() { return new B(); } } class B {}")).is_empty());
}

#[test]
fn var_and_function_declarations_have_no_dead_zone() {
    let stmts = body("g(v); v = 1; g(h()); var v; function h() { return 1; }");
    assert!(throws(&stmts).is_empty(), "{stmts:#?}");
}

/// The source of a `for..of` or `for..in` head sees bindings nothing ever
/// initializes, so a closure made there throws and captures nothing.
#[test]
fn a_closure_in_a_loop_head_source_always_throws() {
    for head in ["const x of", "let x in", "const { x } of", "const [x] of"] {
        let stmts = body(&format!(
            "let x = 1; let save; for ({head} (save = () => x, p)) g(x); return save;"
        ));
        assert_eq!(throws(&stmts), ["x"], "{head}: {stmts:#?}");
        tdz_check::for_each_stmts_expr(&stmts, &mut |expr| {
            if let Expr::Closure { captures, .. } = expr {
                assert!(captures.is_empty(), "{head}: {stmts:#?}");
            }
        });
    }
    let own_name = body("for (const x of p.map((x) => g(x))) g(x);");
    assert!(throws(&own_name).is_empty(), "{own_name:#?}");
}

#[test]
fn a_closure_in_a_pattern_reaches_a_later_leaf() {
    for pattern in ["{ a = () => b, b }", "[a = () => b, b]"] {
        let stmts = body(&format!("const {pattern} = p; return a;"));
        assert!(throws(&stmts).is_empty(), "{pattern}: {stmts:#?}");
        let b = declared(&stmts, "b")[0];
        let mut captured = HashSet::new();
        tdz_check::for_each_stmts_expr(&stmts, &mut |expr| {
            if let Expr::Closure { captures, .. } = expr {
                captured.extend(captures.iter().copied());
            }
        });
        assert_eq!(captured, HashSet::from([b]), "{pattern}: {stmts:#?}");
    }
}

#[test]
fn a_member_decorator_reads_the_dead_zone() {
    for member in ["@g(y) m() {}", "@g(y) f = 1;", "@g(y) static m() {}"] {
        let module = lower(&format!(
            "function g(x?: any): any {{ return x; }}\n\
             export function f() {{ class A {{ {member} }} const y = 1; return A; }}"
        ));
        let class = module.classes.iter().find(|c| c.name.starts_with('A'));
        let class = class.expect("class A");
        let args: Vec<&Expr> = class
            .methods
            .iter()
            .chain(&class.static_methods)
            .flat_map(|m| &m.decorators)
            .chain(class.fields.iter().flat_map(|f| &f.decorators))
            .flat_map(|d| &d.args)
            .collect();
        assert!(
            matches!(args.as_slice(), [arg] if thrown(arg) == Some("y")),
            "{member}: {args:#?}"
        );
    }
}

/// How many stores of `stmts` check their binding first.
fn checked_stores(stmts: &[Stmt]) -> usize {
    let mut count = 0;
    tdz_check::for_each_stmts_expr(stmts, &mut |expr| {
        if let Expr::LocalSet(id, value) = expr {
            count += usize::from(tdz_check::checked_binding(value) == Some(*id));
        }
    });
    count
}

#[test]
fn a_store_that_can_precede_the_declaration_is_checked() {
    for (source, checks) in [
        ("const h = () => { y = 1; }; h(); let y; return y;", 1),
        ("const h = () => { [y] = [1]; }; h(); let y; return y;", 1),
        (
            "const h = () => { for (y of p); }; h(); let y; return y;",
            1,
        ),
        ("h(); let y; return y; function h() { y = 1; }", 1),
        ("switch (p) { case 0: let y; break; case 1: y = 1; }", 1),
        ("let q = h(); let y; return q; function h() { y = 1; }", 1),
        (
            "const h = () => g2(); h(); let y; return y; function g2() { y = 1; }",
            1,
        ),
        // Nothing names the function before the declaration.
        ("let y; h(); return y; function h() { y = 1; }", 0),
        ("g(1); let y; h(); return y; function h() { y = 1; }", 0),
        // Standing after the declaration, in the function that owns it.
        ("const h = () => y; let y = 0; y = 1; return h;", 0),
        ("let y; const h = () => { y = 1; }; return h;", 0),
        ("switch (p) { case 0: let y; y = 1; }", 0),
    ] {
        let stmts = body(source);
        assert_eq!(checked_stores(&stmts), checks, "{source}: {stmts:#?}");
    }
}

#[test]
fn a_closure_before_a_const_cannot_assign_it() {
    for source in [
        "const h = () => { y = 1; }; const y = 0; h(); return y;",
        "const h = () => { for (y of p); }; const y = 0; h(); return y;",
    ] {
        let stmts = body(source);
        let text = format!("{stmts:?}");
        assert_eq!(checked_stores(&stmts), 0, "{source}: {text}");
        assert!(
            text.contains("js_throw_type_error_const_assignment"),
            "{source}: {text}"
        );
    }
}
