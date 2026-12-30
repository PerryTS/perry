use perry_diagnostics::SourceCache;
use perry_hir::{ArrayElement, BinaryOp, Expr, Function, LogicalOp, Stmt, lower_module};
use perry_parser::parse_typescript_with_cache;

fn lower_src(src: &str) -> perry_hir::Module {
    lower_src_with_filename(src, "c262_parity.ts")
}

fn lower_js_src(src: &str) -> perry_hir::Module {
    lower_src_with_filename(src, "c262_parity.js")
}

fn lower_src_with_filename(src: &str, filename: &str) -> perry_hir::Module {
    let mut cache = SourceCache::new();
    let parsed =
        parse_typescript_with_cache(src, filename, &mut cache).expect("parse should succeed");
    lower_module(&parsed.module, "test", filename).expect("lower should succeed")
}

fn top_level_init<'a>(module: &'a perry_hir::Module, name: &str) -> &'a Expr {
    module
        .init
        .iter()
        .find_map(|stmt| match stmt {
            Stmt::Let {
                name: binding,
                init: Some(init),
                ..
            } if binding == name => Some(init),
            _ => None,
        })
        .unwrap_or_else(|| panic!("top-level binding `{name}` not found"))
}

fn top_level_local_id(module: &perry_hir::Module, name: &str) -> perry_hir::types::LocalId {
    module
        .init
        .iter()
        .find_map(|stmt| match stmt {
            Stmt::Let {
                id, name: binding, ..
            } if binding == name => Some(*id),
            _ => None,
        })
        .unwrap_or_else(|| panic!("top-level binding `{name}` not found"))
}

fn function<'a>(module: &'a perry_hir::Module, name: &str) -> &'a Function {
    module
        .functions
        .iter()
        .find(|func| func.name == name)
        .unwrap_or_else(|| panic!("function `{name}` not found"))
}

fn closure_display_names(module: &perry_hir::Module) -> Vec<String> {
    let mut names: Vec<String> = module.closure_display_names.values().cloned().collect();
    names.sort();
    names
}

fn class_display_names(module: &perry_hir::Module) -> Vec<String> {
    let mut names: Vec<String> = module
        .classes
        .iter()
        .map(|class| {
            module
                .class_display_names
                .get(&class.id)
                .cloned()
                .unwrap_or_else(|| class.name.clone())
        })
        .collect();
    names.sort();
    names
}

fn is_number_literal(expr: &Expr, expected: f64) -> bool {
    match expr {
        Expr::Number(actual) => *actual == expected,
        Expr::Integer(actual) => (*actual as f64) == expected,
        _ => false,
    }
}

fn expr_is_reference_error_throw_helper(expr: &Expr) -> bool {
    matches!(
        expr,
        Expr::Call { callee, .. }
            if matches!(
                callee.as_ref(),
                Expr::ExternFuncRef { name, .. }
                    if name.starts_with("js_throw_reference_error_")
            )
    )
}

#[test]
fn assignment_named_evaluation_names_bare_identifier_rhs_functions() {
    let module = lower_src(
        r#"
        var arrow, fn, gen, cover;
        arrow = () => {};
        fn = function() {};
        gen = function*() {};
        cover = (function() {});
        "#,
    );

    let names = closure_display_names(&module);
    assert!(names.iter().any(|i| i == "arrow"), "{names:?}");
    assert!(names.iter().any(|i| i == "fn"), "{names:?}");
    assert!(names.iter().any(|i| i == "gen"), "{names:?}");
    assert!(names.iter().any(|i| i == "cover"), "{names:?}");
}

#[test]
fn assignment_named_evaluation_skips_non_identifier_lhs_and_sequence_rhs() {
    let module = lower_src(
        r#"
        var fn, xCover, o;
        o = {};
        (fn) = function() {};
        xCover = (0, function() {});
        o.attr = function() {};
        "#,
    );

    let names = closure_display_names(&module);
    assert!(!names.iter().any(|i| i == "fn"), "{names:?}");
    assert!(!names.iter().any(|i| i == "xCover"), "{names:?}");
    assert!(!names.iter().any(|i| i == "attr"), "{names:?}");
}

#[test]
fn assignment_named_evaluation_names_anonymous_class_identifier_rhs_only() {
    let module = lower_src(
        r#"
        var xCls, cls, xCls2;
        xCls = class x {};
        cls = class {};
        xCls2 = class { static name() {} };
        "#,
    );

    // Class-expression templates may use unique internal registry keys for
    // per-evaluation identity. NamedEvaluation is observable through `.name`,
    // so assert against the display-name metadata consumed by codegen.
    let class_names = class_display_names(&module);
    assert!(class_names.iter().any(|i| i == "x"), "{class_names:?}");
    assert!(class_names.iter().any(|i| i == "cls"), "{class_names:?}");
    assert!(!class_names.iter().any(|i| i == "xCls"), "{class_names:?}");
    // NamedEvaluation names the class before its static `name` replaces the
    // property: messages about the class still say `xCls2`, as V8's do.
    assert!(class_names.iter().any(|i| i == "xCls2"), "{class_names:?}");
}

#[test]
fn array_is_array_static_alias_call_lowers_to_intrinsic() {
    let module = lower_src(
        r#"
        var __isArray = Array.isArray;
        var copy = __isArray;
        const result = copy([]);
        "#,
    );

    assert!(
        matches!(top_level_init(&module, "result"), Expr::ArrayIsArray(_)),
        "{:?}",
        top_level_init(&module, "result")
    );
}

#[test]
fn direct_eval_constant_addition_with_test262_whitespace_folds() {
    let module = lower_src("const folded = eval(\"1\\u0009+\\u00091\");");

    assert!(matches!(
        top_level_init(&module, "folded"),
        Expr::Number(n) if *n == 2.0
    ));
}

#[test]
fn direct_eval_simple_assignment_updates_captured_var_binding() {
    let module = lower_src(
        r#"
        var a;
        function foo() {
          eval("a = 10");
          return () => a;
        }
        "#,
    );
    let a_id = top_level_local_id(&module, "a");
    let foo = function(&module, "foo");

    assert!(
        matches!(
            foo.body.first(),
            Some(Stmt::Expr(Expr::LocalSet(id, value)))
                if *id == a_id && is_number_literal(value, 10.0)
        ),
        "{:?}",
        foo.body
    );
}

#[test]
fn arrow_default_parameter_self_reference_throws_reference_error() {
    let module = lower_src("var f = (x = x) => { return 1; };");
    let Expr::Closure { body, .. } = top_level_init(&module, "f") else {
        panic!("expected arrow closure");
    };
    let Some(Stmt::If { then_branch, .. }) = body.first() else {
        panic!("expected default-parameter guard, got {body:?}");
    };

    let throws_reference_error = match then_branch.as_slice() {
        [Stmt::Throw(Expr::ReferenceErrorNew(_, _))] => true,
        [Stmt::Throw(Expr::Call { callee, .. })] => matches!(
            callee.as_ref(),
            Expr::ExternFuncRef { name, .. } if name.starts_with("js_throw_")
        ),
        [Stmt::Expr(Expr::LocalSet(_, value))] => expr_is_reference_error_throw_helper(value),
        _ => false,
    };
    assert!(throws_reference_error, "{then_branch:?}");
}

#[test]
fn default_parameter_later_binding_throws_reference_error() {
    let module = lower_src("var f = (x = y, y = 1) => { return x; };");
    let Expr::Closure { body, .. } = top_level_init(&module, "f") else {
        panic!("expected arrow closure");
    };
    let Some(Stmt::If { then_branch, .. }) = body.first() else {
        panic!("expected default-parameter guard, got {body:?}");
    };

    assert!(
        matches!(
            then_branch.as_slice(),
            [Stmt::Expr(Expr::LocalSet(_, value))]
                if expr_is_reference_error_throw_helper(value)
        ),
        "{then_branch:?}"
    );
}

#[test]
fn function_default_parameter_later_binding_shadows_outer_binding() {
    let module = lower_src(
        r#"
        var y = 2;
        function f(x = y, y = 1) { return x; }
        "#,
    );
    let f = function(&module, "f");
    let Some(Stmt::If { then_branch, .. }) = f.body.first() else {
        panic!("expected default-parameter guard, got {:?}", f.body);
    };

    assert!(
        matches!(
            then_branch.as_slice(),
            [Stmt::Expr(Expr::LocalSet(_, value))]
                if expr_is_reference_error_throw_helper(value)
        ),
        "{then_branch:?}"
    );
}

#[test]
fn default_parameter_nested_closure_can_capture_later_binding() {
    let module = lower_src("var f = (x = () => y, y = 1) => { return x; };");
    let Expr::Closure { body, .. } = top_level_init(&module, "f") else {
        panic!("expected arrow closure");
    };
    let Some(Stmt::If { then_branch, .. }) = body.first() else {
        panic!("expected default-parameter guard, got {body:?}");
    };

    assert!(
        matches!(
            then_branch.as_slice(),
            [Stmt::Expr(Expr::LocalSet(_, value))]
                if matches!(value.as_ref(), Expr::Closure { .. })
        ),
        "{then_branch:?}"
    );
}

#[test]
fn arrow_default_parameter_eval_var_conflict_throws_syntax_error() {
    let module = lower_src(r#"var f = (a = eval("var a = 42")) => { return 1; };"#);
    let Expr::Closure { body, .. } = top_level_init(&module, "f") else {
        panic!("expected arrow closure");
    };
    let Some(Stmt::If { then_branch, .. }) = body.first() else {
        panic!("expected default-parameter guard, got {body:?}");
    };

    // The conflict throw lowers either as a SyntaxErrorNew guard (the #4122
    // shape) or, since the #5003 direct-eval fold, as the Node-exact
    // `js_throw_eval_syntax_error("Identifier 'a' has already been declared")`
    // call (verified against Node: `((a = eval("var a = 42")) => 1)()` throws
    // SyntaxError with exactly that message). Accept both shapes.
    let throws_syntax_error = match then_branch.as_slice() {
        [Stmt::Throw(Expr::SyntaxErrorNew(_, _))] => true,
        [Stmt::Throw(Expr::Call { callee, args, .. })] => {
            matches!(
                callee.as_ref(),
                Expr::ExternFuncRef { name, .. } if name == "js_throw_eval_syntax_error"
            ) && matches!(
                args.as_slice(),
                [Expr::String(msg)] if msg == "Identifier 'a' has already been declared"
            )
        }
        _ => false,
    };
    assert!(throws_syntax_error, "{then_branch:?}");
}

#[test]
fn array_elisions_lower_as_holes_not_undefined_values() {
    let module = lower_src("const arr = [1, , 2];");

    let Expr::ArraySpread(elements) = top_level_init(&module, "arr") else {
        panic!("array with elision should use spread-aware element representation");
    };
    assert_eq!(elements.len(), 3, "{elements:?}");
    assert!(
        matches!(&elements[0], ArrayElement::Expr(expr) if is_number_literal(expr, 1.0)),
        "{elements:?}"
    );
    assert!(matches!(elements[1], ArrayElement::Hole), "{elements:?}");
    assert!(
        matches!(&elements[2], ArrayElement::Expr(expr) if is_number_literal(expr, 2.0)),
        "{elements:?}"
    );
}

// A sloppy implicit global (`y = 1` with no declaration) is a real property of
// globalThis (spec CreateGlobalVarBinding), not a synthesized module local
// (#3575). The write lowers to a `PropertySet` whose receiver is the value
// globalThis (`PropertyGet { GlobalGet(0), "globalThis" }`); the later read
// resolves through the runtime globalThis fallback. The old lowering minted a
// `Let y = undefined` local, which made `globalThis.y` invisible.
fn implicit_global_property_set_value<'a>(expr: &'a Expr, name: &str) -> Option<&'a Expr> {
    let Expr::PropertySet {
        object,
        property,
        value,
        ..
    } = expr
    else {
        return None;
    };
    if property != name {
        return None;
    }
    match object.as_ref() {
        Expr::PropertyGet {
            object: inner,
            property: gt,
            ..
        } if gt == "globalThis" && matches!(inner.as_ref(), Expr::GlobalGet(0)) => {
            Some(value.as_ref())
        }
        _ => None,
    }
}

#[test]
fn sloppy_assignment_expression_targets_global_object_not_a_local() {
    let module = lower_src("const result = (y = 1) + y;");

    // No `Let y` is minted — the binding lives on globalThis.
    assert!(
        !module.init.iter().any(|stmt| matches!(
            stmt,
            Stmt::Let { name, .. } if name == "y"
        )),
        "sloppy global `y` must not be a module local: {:?}",
        module.init
    );

    let Expr::Binary {
        op: BinaryOp::Add,
        left,
        right,
        ..
    } = top_level_init(&module, "result")
    else {
        panic!("result should lower as addition");
    };

    let set_value = implicit_global_property_set_value(left.as_ref(), "y")
        .expect("assignment should target globalThis.y");
    assert!(is_number_literal(set_value, 1.0), "{set_value:?}");
    // The read `+ y` resolves through the runtime globalThis fallback.
    assert!(
        matches!(
            right.as_ref(),
            Expr::Call { callee, .. }
                if matches!(callee.as_ref(),
                    Expr::ExternFuncRef { name, .. } if name == "js_global_get_or_throw_unresolved")
        ),
        "{right:?}"
    );
}

#[test]
fn sloppy_assignment_in_if_test_targets_global_object_not_a_local() {
    let module = lower_src("if ((y = 1) + y !== 2) { throw new Error('bad'); }");

    assert!(
        !module.init.iter().any(|stmt| matches!(
            stmt,
            Stmt::Let { name, .. } if name == "y"
        )),
        "sloppy global `y` must not be a module local: {:?}",
        module.init
    );

    let Some(Stmt::If { condition, .. }) = module
        .init
        .iter()
        .find(|stmt| matches!(stmt, Stmt::If { .. }))
    else {
        panic!("expected lowered if statement, got {:?}", module.init);
    };

    let Expr::Compare { left, .. } = condition else {
        panic!("if test should lower as comparison, got {condition:?}");
    };
    let Expr::Binary {
        op: BinaryOp::Add,
        left,
        right,
        ..
    } = left.as_ref()
    else {
        panic!("comparison lhs should lower as addition, got {left:?}");
    };

    let set_value = implicit_global_property_set_value(left.as_ref(), "y")
        .expect("assignment should target globalThis.y");
    assert!(is_number_literal(set_value, 1.0), "{set_value:?}");
    assert!(
        matches!(
            right.as_ref(),
            Expr::Call { callee, .. }
                if matches!(callee.as_ref(),
                    Expr::ExternFuncRef { name, .. } if name == "js_global_get_or_throw_unresolved")
        ),
        "{right:?}"
    );
}

#[test]
fn strict_directive_recognition_requires_raw_use_strict_literal() {
    let module = lower_js_src(
        r#"
        function exactDouble() { "use strict"; }
        function exactSingle() { 'use strict'; }
        function escapedHex() { "use\x20strict"; }
        function escapedUnicode() { "use\u0020strict"; }
        function doubleBackslash() { "use\\x20strict"; }
        function trailing() { "use strict "; }
        function parenthesized() { ("use strict"); }
        function interrupted() { 0; "use strict"; }
        function laterDirective() { "not strict"; "use strict"; }
        "#,
    );

    let is_strict = |name: &str| function(&module, name).is_strict;
    assert!(is_strict("exactDouble"));
    assert!(is_strict("exactSingle"));
    assert!(is_strict("laterDirective"));
    assert!(!is_strict("escapedHex"));
    assert!(!is_strict("escapedUnicode"));
    assert!(!is_strict("doubleBackslash"));
    assert!(!is_strict("trailing"));
    assert!(!is_strict("parenthesized"));
    assert!(!is_strict("interrupted"));
}

#[test]
fn module_strictness_uses_raw_directive_tokens() {
    let exact = lower_js_src(
        r#"
        "use strict";
        function f() {}
        "#,
    );
    assert!(function(&exact, "f").is_strict);

    let escaped = lower_js_src(
        r#"
        "use\x20strict";
        function f() {}
        "#,
    );
    assert!(!function(&escaped, "f").is_strict);

    let parenthesized = lower_js_src(
        r#"
        ("use strict");
        function f() {}
        "#,
    );
    assert!(!function(&parenthesized, "f").is_strict);
}

#[test]
fn function_constructor_lookalike_directives_parse_as_sloppy_script_bodies() {
    let module = lower_js_src(
        r#"
        const doubledSpace = Function("\"use  strict\"; var public = 1; return public;");
        const escapedSpace = new Function("\"use\\x20strict\"; var yield = 2; return yield;");
        const interrupted = new Function("var interface = 3; \"use strict\"; return interface;");
        "#,
    );

    assert!(matches!(
        top_level_init(&module, "doubledSpace"),
        Expr::Closure { .. }
    ));
    assert!(matches!(
        top_level_init(&module, "escapedSpace"),
        Expr::Closure { .. }
    ));
    assert!(matches!(
        top_level_init(&module, "interrupted"),
        Expr::Closure { .. }
    ));
}

#[test]
fn sloppy_js_yield_identifier_arrow_parameters_lower() {
    let module = lower_js_src(
        r#"
        var yield = 23;
        var f = (x = yield) => x;
        var g = yield => yield;
        var h = (yield) => yield;
        "#,
    );

    assert!(matches!(top_level_init(&module, "f"), Expr::Closure { .. }));
    assert!(matches!(top_level_init(&module, "g"), Expr::Closure { .. }));
    assert!(matches!(top_level_init(&module, "h"), Expr::Closure { .. }));
}

#[test]
fn logical_property_assignment_short_circuits_the_store_4586() {
    // #4586: `obj.prop ??= v` / `||=` / `&&=` must not store unconditionally.
    // The pre-fix desugaring `obj.prop = (obj.prop OP v)` always ran PutValue,
    // which fired setters spuriously and threw `TypeError: Cannot assign to
    // read only property` on non-writable `Object.defineProperty` data props
    // (e.g. Zod v4's `inst._zod ??= {}`). The fix desugars to
    // `read(obj.prop) OP (obj.prop = v)` so the store lives on the
    // short-circuit RHS and only runs on the branch that actually writes.
    for (src, expected_op) in [
        ("const o = { x: 1 }; o.x ??= 2;", LogicalOp::Coalesce),
        ("const o = { x: 1 }; o.x ||= 2;", LogicalOp::Or),
        ("const o = { x: 1 }; o.x &&= 2;", LogicalOp::And),
    ] {
        let module = lower_src(src);
        let logical = module
            .init
            .iter()
            .rev()
            .find_map(|stmt| match stmt {
                Stmt::Expr(expr @ Expr::Logical { .. }) => Some(expr),
                _ => None,
            })
            .unwrap_or_else(|| {
                panic!(
                    "expected a short-circuiting Logical for `{src}`, got {:?}",
                    module.init
                )
            });

        let Expr::Logical {
            op, left, right, ..
        } = logical
        else {
            unreachable!();
        };
        assert_eq!(*op, expected_op, "operator mismatch for `{src}`");
        // LHS is the property READ (GetValue), not a store.
        assert!(
            matches!(left.as_ref(), Expr::PropertyGet { property, .. } if property == "x"),
            "expected a property read on the LHS for `{src}`, got {left:?}"
        );
        // The single store lives on the RHS, so it is only evaluated when the
        // short-circuit does NOT hold. Both store shapes satisfy that
        // invariant: a plain member target lowers to `PropertySet`, while a
        // parenthesized / `as`-cast target routes through `PutValueSet` so the
        // const-immutability check runs (#6300). The property being asserted
        // here is *where* the store sits, not which node encodes it.
        assert!(
            matches!(
                right.as_ref(),
                Expr::PutValueSet { .. } | Expr::PropertySet { .. }
            ),
            "expected the store to live on the short-circuit RHS for `{src}`, got {right:?}"
        );
    }
}

#[test]
fn member_updates_preserve_script_strictness_5902() {
    let module = lower_js_src(
        r#"
        var object = { named: 1, computed: 2 };
        function sloppy() {
            object.named++;
            --object["computed"];
        }
        function strict() {
            "use strict";
            object.named++;
            --object["computed"];
        }
        "#,
    );

    let update_strictness = |name: &str| {
        function(&module, name)
            .body
            .iter()
            .filter_map(|stmt| match stmt {
                Stmt::Expr(Expr::PropertyUpdate { strict, .. })
                | Stmt::Expr(Expr::IndexUpdate { strict, .. }) => Some(*strict),
                _ => None,
            })
            .collect::<Vec<_>>()
    };

    assert_eq!(update_strictness("sloppy"), vec![false, false]);
    assert_eq!(update_strictness("strict"), vec![true, true]);
}
