use crate::{Expr, Stmt};

fn lower(source: &str) -> crate::Module {
    let mut cache = perry_diagnostics::SourceCache::new();
    let parsed =
        perry_parser::parse_typescript_with_cache(source, "hoist.cts", &mut cache).unwrap();
    crate::lower_module(&parsed.module, "hoist", "hoist.cts").unwrap()
}

#[test]
fn sloppy_block_initialization_precedes_reads_but_outer_copy_stays_at_declaration() {
    let module = lower(
        r#"
        function test() {
            for (let i = 0; i < 2; i++) {
                const before = read;
                function read() { return i; }
                const after = read;
            }
            return read;
        }
    "#,
    );
    let function = module.functions.iter().find(|f| f.name == "test").unwrap();
    let body = function
        .body
        .iter()
        .find_map(|s| match s {
            Stmt::For { body, .. } => Some(body),
            _ => None,
        })
        .unwrap();
    let (init_position, inner_id) = body
        .iter()
        .enumerate()
        .find_map(|(pos, stmt)| match stmt {
            Stmt::Let {
                id,
                name,
                init: Some(Expr::Closure { .. }),
                ..
            } if name == "read" => Some((pos, *id)),
            _ => None,
        })
        .unwrap();
    let read_position = body.iter().position(|s| matches!(s,
        Stmt::Let { name, init: Some(Expr::LocalGet(id)), .. } if name == "before" && *id == inner_id
    )).expect("a pre-declaration read must resolve to the block-local function");
    let (copy_position, outer_id) = body.iter().enumerate().find_map(|(pos, stmt)| match stmt {
        Stmt::Expr(Expr::LocalSet(outer, value)) if matches!(value.as_ref(), Expr::LocalGet(id) if *id == inner_id) => Some((pos, *outer)),
        _ => None,
    }).unwrap();
    assert!(
        init_position < read_position && read_position < copy_position,
        "{body:#?}"
    );
    assert_ne!(inner_id, outer_id, "Annex B must keep two bindings");
    assert!(function.body.iter().any(|s| matches!(s,
        Stmt::Return(Some(Expr::LocalGet(id)), _) if *id == outer_id
    )));
}

#[test]
fn block_function_shadows_a_parameter_in_both_strictness_modes() {
    for directive in ["", "'use strict';"] {
        let source = format!(
            r#"
            function test(read) {{
                {directive}
                {{
                    const before = read;
                    function read() {{ return 7; }}
                }}
                return read;
            }}
        "#
        );
        let module = lower(&source);
        let function = module.functions.iter().find(|f| f.name == "test").unwrap();
        let parameter = function.params[0].id;
        // A lexical block is retained as an always-entered branch so its
        // bindings have a distinct scope in HIR.
        let block = function
            .body
            .iter()
            .find_map(|stmt| match stmt {
                Stmt::If {
                    condition: Expr::Bool(true),
                    then_branch,
                    else_branch: None,
                } => Some(then_branch),
                _ => None,
            })
            .expect("the lexical block must retain its scope");
        let inner_id = block
            .iter()
            .find_map(|s| match s {
                Stmt::Let {
                    id,
                    name,
                    init: Some(Expr::Closure { .. } | Expr::FuncRef(_)),
                    ..
                } if name == "read" => Some(*id),
                _ => None,
            })
            .unwrap_or_else(|| panic!("missing block function binding: {block:#?}"));
        assert_ne!(inner_id, parameter, "directive={directive}");
        assert!(block.iter().any(|s| matches!(s,
            Stmt::Let { name, init: Some(Expr::LocalGet(id)), .. } if name == "before" && *id == inner_id
        )), "the early read must use the shadowing block binding");
        assert!(function.body.iter().any(|s| matches!(s,
            Stmt::Return(Some(Expr::LocalGet(id)), _) if *id == parameter
        )));
    }
}

/// The ids every `Stmt::Let` named `name` binds, anywhere in `stmts` (nested
/// statements included; closure bodies are other functions).
fn let_ids(stmts: &[Stmt], name: &str) -> std::collections::BTreeSet<crate::types::LocalId> {
    fn walk(s: &Stmt, name: &str, out: &mut std::collections::BTreeSet<crate::types::LocalId>) {
        if let Stmt::Let { id, name: n, .. } = s {
            if n == name {
                out.insert(*id);
            }
        }
        crate::walker::stmt_for_each_child(s, &mut |c| walk(c, name, out));
    }
    let mut out = std::collections::BTreeSet::new();
    for s in stmts {
        walk(s, name, &mut out);
    }
    out
}

fn function_body<'m>(module: &'m crate::Module, name: &str) -> &'m crate::Function {
    module.functions.iter().find(|f| f.name == name).unwrap()
}

/// A `var` is ONE binding of its function (ECMA-262 VarDeclaredNames,
/// 10.2.11): every declarator of it, in whatever block, loop head or pattern,
/// binds the id the body's entry slot holds, so a read before the declarator
/// (in an earlier iteration, outside the block, in a closure) sees its writes.
#[test]
fn every_var_declarator_binds_the_one_function_binding() {
    let cases = [
        (
            "j",
            "function f(a) { let s = 0; for (let r = 0; r < 3; r++) { s = s + (j ?? 0); for (var j = 0.5; j < 2; j++) {} } return s; }",
        ),
        (
            "v",
            "function f(a) { let s = 0; for (let r = 0; r < 3; r++) { s = s + (v ?? 0); for (var v of a) {} } return s; }",
        ),
        (
            "p",
            "function f(a) { let s = ''; for (let r = 0; r < 3; r++) { s = s + (p ?? '-'); for (var p in a) {} } return s; }",
        ),
        (
            "x",
            "function f(a) { let s = 0; for (let r = 0; r < a.length; r++) { s = s + (x ?? 0); for (var x = a[r]; x < 0; x++) {} } return s; }",
        ),
        (
            "x",
            "function f(a) { let s = 0; s = s + (x ?? 0); for (let k = 0; k < a.length; k++) { var x = a[k]; } return s + (x ?? 0); }",
        ),
        (
            "c",
            "function f(xs) { let s = 0; for (let r = 0; r < 2; r++) { s = s + (c ?? 0); for (var { a, b: [c] } of xs) {} } return s + c; }",
        ),
        (
            "y",
            "function f(z) { const g = () => y; if (z) { var [x, ...y] = z; } return g(); }",
        ),
        (
            "p",
            "function f(c, o) { var p = 1; if (c) { var { p } = o; } return p; }",
        ),
        (
            "p",
            "function f(c, o) { if (c) { var { p = 2 } = o; } var p = 1; return p; }",
        ),
        (
            "p",
            "function f(o) { for (var { p } = o, i = 0; i < 1; i++) {} return p; }",
        ),
        (
            "k",
            "function f() { const fs = []; for (let r = 0; r < 3; r++) { fs.push(() => k); for (var k = r; k < r + 1; k++) {} } return fs; }",
        ),
        (
            "w",
            "function f(i) { switch (i) { case 1: { var w = 1; break; } default: var w = 2; } return w; }",
        ),
        (
            "t",
            "function f() { try { var t = 1; } catch (e) { var t = 2; } finally { var t = 3; } return t; }",
        ),
        (
            "q",
            "function f() { lab: { for (const z of [1]) { var q = z; break lab; } } return q; }",
        ),
        (
            "j",
            "function* f(n) { for (let r = 0; r < n; r++) { yield j; for (var j = 5; j < 6; j++) {} } return j; }",
        ),
        (
            "j",
            "async function f(n) { for (let r = 0; r < n; r++) { await null; for (var j = 2; j < 3; j++) {} } return j; }",
        ),
        (
            "u",
            "function f() { for (let r = 0; r < 2; r++) { for (var u of (function* () { yield 1; })()) {} } return u; }",
        ),
    ];
    for (name, src) in cases {
        let module = lower(src);
        let f = function_body(&module, "f");
        let ids = let_ids(&f.body, name);
        assert_eq!(
            ids.len(),
            1,
            "`var {name}` has {} bindings in {src}: {:#?}",
            ids.len(),
            f.body
        );
    }
}

/// A loop-head `var` of a parameter's name is the parameter (10.2.11 step 27:
/// no new binding for a name already in parameterNames).
#[test]
fn a_loop_head_var_of_a_parameter_name_is_the_parameter() {
    for src in [
        "function f(p) { const before = p; for (var p of [4, 5]) {} return before + p; }",
        "function f(p) { const before = p; for (var p = 0; p < 2; p++) {} return before + p; }",
        "function f(p) { const before = p; for (var p in { a: 1 }) {} return before + p; }",
    ] {
        let module = lower(src);
        let f = function_body(&module, "f");
        let param = f.params[0].id;
        let ids = let_ids(&f.body, "p");
        assert!(
            ids.iter().all(|id| *id == param),
            "{src}: {ids:?} vs param {param}"
        );
    }
}

/// Annex B.3.4: a `var` of a simple catch parameter's name inside the catch
/// block writes the catch parameter; the function's `var` binding keeps its
/// value (undefined here).
#[test]
fn a_var_of_the_catch_parameter_name_writes_the_catch_parameter() {
    let module = lower(
        "function f() { try { throw 1; } catch (e) { var e = 2; for (var e of [3]) {} } return e; }",
    );
    let f = function_body(&module, "f");
    let catch = f
        .body
        .iter()
        .find_map(|s| match s {
            Stmt::Try { catch, .. } => catch.as_ref(),
            _ => None,
        })
        .unwrap();
    let (param, _) = catch.param.clone().unwrap();
    let inner = let_ids(&catch.body, "e");
    assert_eq!(inner.into_iter().collect::<Vec<_>>(), vec![param]);
    let returned = f.body.iter().find_map(|s| match s {
        Stmt::Return(Some(Expr::LocalGet(id)), _) => Some(*id),
        _ => None,
    });
    assert_ne!(returned, Some(param));
}

/// Script and module top level: a `var` in a nested loop head is the one
/// top-level binding too.
#[test]
fn a_top_level_var_in_a_nested_loop_head_is_one_binding() {
    let module = lower(
        "const out = []; for (let r = 0; r < 3; r++) { out.push(j); for (var j = 1; j < 2; j++) {} } for (var v of [7, 8]) {} out.push(j, v);",
    );
    assert_eq!(let_ids(&module.init, "j").len(), 1, "{:#?}", module.init);
    assert_eq!(let_ids(&module.init, "v").len(), 1, "{:#?}", module.init);
}

/// A nested `var` that runs before the top-level declarator of its name writes
/// the same binding.
#[test]
fn a_nested_top_level_var_before_its_declarator_is_one_binding() {
    let module = lower("{ var { a } = { a: 1 }; var b = 2; } var a, b; a + b;");
    for name in ["a", "b"] {
        assert_eq!(let_ids(&module.init, name).len(), 1, "{:#?}", module.init);
    }
}

/// A `var` leaf of a loop-head pattern is an ordinary writable binding.
#[test]
fn a_var_leaf_of_a_loop_head_pattern_is_mutable() {
    let module =
        lower("function f(m) { for (var [k, { v }] of m) {} k = 1; v = 2; return k + v; }");
    let body = format!("{:?}", function_body(&module, "f").body);
    assert!(
        !body.contains("js_throw_type_error_const_assignment"),
        "{body}"
    );
}

/// A `var` that names a parameter assigns it: the parameter is the only
/// definition of the binding.
#[test]
fn a_var_that_names_a_parameter_is_an_assignment() {
    for source in [
        "function f(p = 1) { var p = 2; return p; }",
        "function f(p) { for (var p = 0; p < 3; p++) {} return p; }",
        "function f(p, o) { if (o) { var { p } = o; } return p; }",
        "function f(p, m) { for (var [p] of m) {} return p; }",
        "function f(p) { const g = () => p; if (g()) { var p = 2; } return g(); }",
    ] {
        let module = lower(source);
        let f = function_body(&module, "f");
        assert_eq!(let_ids(&f.body, "p").len(), 0, "{source}: {:#?}", f.body);
        let cells = entry_cells(&module, "f");
        assert!(!cells.contains(&f.params[0].id), "{source}: {cells:?}");
        let text = format!("{:?}", f.body);
        assert!(
            text.contains(&format!("LocalSet({}", f.params[0].id)),
            "{source}: {text}"
        );
    }
}

/// A closure's write to its function's binding declares nothing in the
/// closure, though the module has a pending `var` of the same name.
#[test]
fn a_write_to_an_outer_function_binding_does_not_redeclare_it() {
    let module =
        lower("function f() { let y = 1; const g = () => { y = 9; }; g(); return y; } var y = 2;");
    let body = format!("{:?}", function_body(&module, "f").body);
    assert_eq!(body.matches("name: \"y\"").count(), 1, "{body}");
}

/// The ids `PreallocateBoxes` gives a cell at the entry of function `name`.
fn entry_cells(module: &crate::Module, name: &str) -> Vec<u32> {
    let function = module.functions.iter().find(|f| f.name == name).unwrap();
    function
        .body
        .iter()
        .filter_map(|s| match s {
            Stmt::PreallocateBoxes(ids) => Some(ids.clone()),
            _ => None,
        })
        .flatten()
        .collect()
}

fn var_id(module: &crate::Module, function: &str, name: &str) -> u32 {
    let function = module
        .functions
        .iter()
        .find(|f| f.name == function)
        .unwrap();
    function
        .body
        .iter()
        .find_map(|s| match s {
            Stmt::Let { id, name: n, .. } if n == name => Some(*id),
            _ => None,
        })
        .unwrap()
}

#[test]
fn a_loop_head_var_captured_before_a_head_write_lives_in_one_cell() {
    // Each function: a closure that can run before a later write of the head
    // binding (created before the loop, inside it, inside an enclosing loop,
    // or a hoisted function declaration). Its snapshot would miss the write.
    for (function, name) in [
        ("before", "v"),
        ("inside", "k"),
        ("outer", "w"),
        ("hoisted", "j"),
    ] {
        let module = lower(
            r#"
            function before(a) { const g = () => v; for (var v of a) {} return g(); }
            function inside(o) { const fs = []; for (var k in o) fs.push(() => k); return fs; }
            function outer(a) { const fs = []; for (let r = 0; r < 2; r++) { for (var w of a) {} fs.push(() => w); } return fs; }
            function hoisted(n) { for (var j = 0; j < n; j++) {} return read; function read() { return j; } }
        "#,
        );
        let id = var_id(&module, function, name);
        assert!(
            entry_cells(&module, function).contains(&id),
            "{function}: `{name}` gets its cell at entry"
        );
    }
}

#[test]
fn a_loop_head_var_captured_only_after_its_loop_keeps_no_cell() {
    // Every head write runs before the closure is created: the snapshot is
    // the final value.
    let module = lower(
        r#"
        function after(a) { for (var v of a) {} const g = () => v; return g(); }
    "#,
    );
    let id = var_id(&module, "after", "v");
    assert!(!entry_cells(&module, "after").contains(&id));
}

#[test]
fn a_nested_function_own_var_does_not_box_a_same_named_binding() {
    // The nested function declares its own `i` (a `var` statement, a `var`
    // loop head): no closure reads the enclosing `i`, which keeps no cell,
    // whether a `var` statement or a loop head declares it.
    let module = lower(
        r#"
        function stmt(n) { function q() { var i; for (i = 0; i < 2; i++) {} return i; } var i; for (i = 0; i < n; i++) q(); return i; }
        function head(n) { function q() { for (var i = 0; i < 2; i++) {} return i; } for (var i = 0; i < n; i++) q(); return i; }
    "#,
    );
    for function in ["stmt", "head"] {
        let id = var_id(&module, function, "i");
        assert!(
            !entry_cells(&module, function).contains(&id),
            "{function}: `i` keeps no cell"
        );
    }
}

/// A name declared by `const` in the head of a classic `for` cannot be
/// assigned; one declared by `let` can.
#[test]
fn a_const_of_a_classic_for_head_is_immutable() {
    for (kind, throws) in [("const", true), ("let", false)] {
        for head in [
            "{K} [a] = m",
            "{K} { b: { a = 1 } } = m",
            "{K} a = 1",
            "{K} b = m, { a } = m",
            "{K} b = m, a = m",
            "{K} [{ a }] = m",
        ] {
            let loop_ = format!("for ({}; ;) {{ a = 6; break; }}", head.replace("{K}", kind));
            for source in [
                format!("function f(m) {{ {loop_} }}"),
                format!("const m = [1]; {loop_}"),
            ] {
                let module = lower(&source);
                let text = format!("{:?} {:?}", module.functions, module.init);
                assert_eq!(
                    text.contains("js_throw_type_error_const_assignment"),
                    throws,
                    "{source}: {text}"
                );
            }
        }
    }
}

/// `{ a }` and `{ a = 1 }` in a `const` declaration bind a name that cannot be
/// assigned, as `{ b: a }` and `[a]` do.
#[test]
fn a_shorthand_leaf_of_a_const_pattern_is_immutable() {
    for (kind, throws) in [("const", true), ("let", false), ("var", false)] {
        for pattern in ["{ a }", "{ a = 1 }", "{ b: [{ a }] }", "{ b: a }", "[a]"] {
            for write in ["a = 6", "a++"] {
                let code = format!("{kind} {pattern} = m; {write};");
                for source in [
                    format!("function f(m) {{ {code} }}"),
                    format!("const m = {{}}; {code}"),
                ] {
                    let module = lower(&source);
                    let text = format!("{:?} {:?}", module.functions, module.init);
                    assert_eq!(
                        text.contains("js_throw_type_error_const_assignment"),
                        throws,
                        "{source}: {text}"
                    );
                }
            }
        }
    }
}

/// The names of a `let` pattern in a `for...of` head can be assigned, in the
/// body and in the pattern's own defaults, whatever the loop iterates; those of
/// a `const` pattern cannot.
#[test]
fn only_a_const_pattern_of_a_for_of_head_is_immutable() {
    let prelude = "function* gen() { yield m; } \
        class It { [Symbol.iterator]() { return gen(); } } const it = new It();";
    let heads = [
        ("for", "gen()"),
        ("for", "it"),
        ("for", "[m]"),
        ("for", "list"),
        ("for await", "list"),
        ("for await", "gen()"),
    ];
    let loops = [
        ("{ a }", "a++;"),
        ("{ a = 1 }", "a = 6;"),
        ("{ x: a }", "a++;"),
        ("[a]", "a = 6;"),
        ("{ a, b = a++ }", ""),
        ("{ a, b = () => { a = 6; } }", ""),
        ("[a, b = a++]", ""),
    ];
    for (kind, throws) in [("const", true), ("let", false), ("var", false)] {
        for (head, source) in heads {
            for (pattern, body) in loops {
                let loop_ = format!("{head} ({kind} {pattern} of {source}) {{ {body} }}");
                for code in [
                    format!("async function f(m, list) {{ {loop_} }}"),
                    format!("const list = [m]; {loop_}"),
                ] {
                    let module = lower(&format!("const m = {{}}; {prelude} {code}"));
                    let text = format!("{:?} {:?}", module.functions, module.init);
                    assert_eq!(
                        text.contains("js_throw_type_error_const_assignment"),
                        throws,
                        "{code}: {text}"
                    );
                }
            }
        }
    }
}

/// `true` when the body of `test` binds `gen` before its first other statement
/// (cells that are allocated at entry aside).
fn binds_gen_at_entry(body: &str) -> bool {
    let module = lower(&format!("function test(base) {{ {body} }}"));
    let function = module.functions.iter().find(|f| f.name == "test").unwrap();
    let first_other = function.body.iter().position(|s| {
        !matches!(
            s,
            Stmt::PreallocateBoxes(_)
                | Stmt::PreallocateTdzBoxes(_)
                | Stmt::Let {
                    init: Some(Expr::Closure { .. }),
                    ..
                }
        )
    });
    let bound = function.body.iter().position(
        |s| matches!(s, Stmt::Let { name, init: Some(Expr::Closure { .. }), .. } if name == "gen"),
    );
    bound.is_some_and(|at| first_other.is_none_or(|other| at < other))
}

#[test]
fn a_generator_a_function_declaration_reads_is_bound_at_entry_in_either_order() {
    for decl in [
        "function* gen(n) { yield n + base; }",
        "function* gen(n) { yield n; }",
        "async function* gen(n) { yield n + base; }",
        "async function gen(n) { return n + base; }",
        "function gen(n) { return n + base; }",
    ] {
        let run = "function run() { return gen(2); }";
        for body in [
            format!("return run; {decl} {run}"),
            format!("return run; {run} {decl}"),
            format!("const out = run(); {decl} {run} return out;"),
        ] {
            assert!(binds_gen_at_entry(&body), "{body}");
        }
    }
}

#[test]
fn a_generator_read_by_an_earlier_statement_in_any_position_is_bound_at_entry() {
    for early in [
        "return { list() { return gen(3); } };",
        "return { get list() { return gen(3); } };",
        "class A { list() { return gen(3); } } return new A();",
        "return (it = gen(3)) => it;",
        "const { it = gen(3) } = base; return it;",
    ] {
        let body = format!("{early} function* gen(n) {{ yield n + base; }}");
        let module = lower(&format!("function test(base) {{ {body} }}"));
        let function = module.functions.iter().find(|f| f.name == "test").unwrap();
        let bound = function.body.iter().position(|s| {
            matches!(s, Stmt::Let { name, init: Some(Expr::Closure { .. }), .. } if name == "gen")
        });
        let ret = function
            .body
            .iter()
            .position(|s| matches!(s, Stmt::Return(..)));
        assert!(
            bound.is_some() && bound < ret,
            "{body}: {:#?}",
            function.body
        );
    }
}

#[test]
fn a_generator_only_its_own_body_and_later_statements_read_keeps_its_function() {
    let module = lower(
        "function test() { function* gen(n) { if (n) yield* gen(n - 1); } return [...gen(3)]; }",
    );
    assert!(
        module
            .functions
            .iter()
            .any(|f| f.name == "gen" && f.is_generator)
    );
}

#[test]
fn of_two_generators_of_one_name_the_last_is_bound_before_a_read_between_them() {
    let first = "function* gen() { yield 1; }";
    let last = "function* gen() { yield 11; }";
    let body = format!("{first} const seen = gen; {last} return seen;");
    let module = lower(&format!("function test() {{ {body} }}"));
    let function = module.functions.iter().find(|f| f.name == "test").unwrap();
    let position = |wanted: &str| {
        function
            .body
            .iter()
            .rposition(|s| matches!(s, Stmt::Let { name, .. } if name == wanted))
            .unwrap()
    };
    assert!(position("gen") < position("seen"), "{:#?}", function.body);
}

#[test]
fn a_generator_called_early_captures_the_dead_zone_cell_of_a_later_let() {
    let module = lower(
        "function test() { run(); let held = 7; function* gen() { yield held; } \
         function run() { return [...gen()]; } }",
    );
    let function = module.functions.iter().find(|f| f.name == "test").unwrap();
    let held = function
        .body
        .iter()
        .find_map(|s| match s {
            Stmt::Let { name, id, .. } if name == "held" => Some(*id),
            _ => None,
        })
        .unwrap();
    assert!(
        function
            .body
            .iter()
            .any(|s| matches!(s, Stmt::PreallocateTdzBoxes(ids) if ids.contains(&held)))
    );
    assert!(function.body.iter().any(|s| matches!(s,
        Stmt::Let { name, init: Some(Expr::Closure { captures, .. }), .. }
            if name == "gen" && captures.contains(&held)
    )));
}
