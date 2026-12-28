use std::collections::{HashMap, HashSet};

use super::{ModuleTdzFacts, apply};
use crate::ir::*;
use crate::tdz_check;
use crate::types::{FuncId, LocalId, Type};

const X: LocalId = 7;
const Y: LocalId = 8;
/// A `var` of a top-level block, hoisted by lowering.
const NESTED: LocalId = 20;

fn let_stmt(id: LocalId, name: &str, init: Expr) -> Stmt {
    Stmt::Let {
        lexical: false,
        byte_offset: 0,
        id,
        name: name.to_string(),
        ty: Type::Any,
        mutable: false,
        init: Some(init),
    }
}

fn function(id: FuncId, name: &str, body: Vec<Stmt>) -> Function {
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
        is_exported: false,
        captures: Vec::new(),
        decorators: Vec::new(),
        was_plain_async: false,
        was_unrolled: false,
        construct_only: false,
    }
}

fn closure(func_id: FuncId, body: Vec<Stmt>) -> Expr {
    Expr::Closure {
        type_params: Vec::new(),
        byte_offset: 0,
        func_id,
        params: Vec::new(),
        return_type: Type::Any,
        body,
        captures: Vec::new(),
        mutable_captures: Vec::new(),
        captures_this: false,
        captures_new_target: false,
        construct_only: false,
        enclosing_class: None,
        is_arrow: true,
        is_async: false,
        is_generator: false,
        is_strict: true,
    }
}

fn call(callee: Expr) -> Expr {
    Expr::Call {
        byte_end: 0,
        callee: Box::new(callee),
        args: Vec::new(),
        type_args: Vec::new(),
        byte_offset: 0,
        callee_text: None,
    }
}

fn empty_class(name: &str) -> Class {
    Class {
        id: 1,
        name: name.to_string(),
        type_params: Vec::new(),
        extends: None,
        extends_name: None,
        native_extends: None,
        extends_expr: None,
        heritage_lexically_shadowed: false,
        fields: Vec::new(),
        constructor: None,
        methods: Vec::new(),
        getters: Vec::new(),
        setters: Vec::new(),
        static_accessor_names: Vec::new(),
        static_accessor_fn_ids: Vec::new(),
        static_fields: Vec::new(),
        static_methods: Vec::new(),
        computed_members: Vec::new(),
        decorators: Vec::new(),
        is_exported: false,
        aliases: Vec::new(),
        is_nested: false,
        decl_stmt: None,
        alloc_width_hint: 0,
        specialized_from: None,
    }
}

fn ret(expr: Expr) -> Stmt {
    Stmt::Return(Some(expr), 0)
}

fn run(module: &mut Module, exports_may_run_early: bool) {
    let lexical: HashSet<LocalId> = [X, Y].into_iter().collect();
    let classes = HashMap::new();
    apply(
        module,
        &ModuleTdzFacts {
            lexical_ids: &lexical,
            class_positions: &classes,
            exports_may_run_early,
            nested_vars: &[NESTED],
        },
    );
}

fn call_spread(callee: Expr, spread: Expr) -> Expr {
    Expr::CallSpread {
        byte_offset: 0,
        byte_end: 0,
        callee: Box::new(callee),
        args: vec![CallArg::Spread(spread)],
        type_args: Vec::new(),
        callee_text: None,
    }
}

fn guarded(id: LocalId, name: &str, access: Expr) -> Expr {
    Expr::Sequence(vec![tdz_check::check(id, name, 0), access])
}

fn dbg<T: std::fmt::Debug>(value: &T) -> String {
    format!("{value:?}")
}

#[test]
fn a_top_level_read_before_the_declarator_throws_and_one_after_does_not() {
    let mut module = Module::new("m.ts");
    module.init = vec![
        Stmt::Expr(Expr::LocalGet(X)),
        let_stmt(X, "x", Expr::Integer(1)),
        Stmt::Expr(Expr::LocalGet(X)),
    ];
    run(&mut module, false);
    assert_eq!(
        dbg(&module.init[0]),
        dbg(&Stmt::Expr(tdz_check::throw("x", 0)))
    );
    assert_eq!(dbg(&module.init[2]), dbg(&Stmt::Expr(Expr::LocalGet(X))));
}

#[test]
fn a_read_in_the_binding_s_own_initializer_throws() {
    let mut module = Module::new("m.ts");
    module.init = vec![let_stmt(
        X,
        "x",
        Expr::PropertyGet {
            byte_end: 0,
            object: Box::new(Expr::LocalGet(X)),
            property: "a".into(),
            byte_offset: 0,
        },
    )];
    run(&mut module, false);
    let Stmt::Let {
        init: Some(init), ..
    } = &module.init[0]
    else {
        panic!()
    };
    assert!(dbg(init).contains(tdz_check::TDZ_THROW), "{init:?}");
}

#[test]
fn a_top_level_write_before_the_declarator_evaluates_the_value_then_throws() {
    let mut module = Module::new("m.ts");
    module.init = vec![
        Stmt::Expr(Expr::LocalSet(X, Box::new(call(Expr::FuncRef(1))))),
        let_stmt(X, "x", Expr::Integer(1)),
    ];
    run(&mut module, false);
    assert_eq!(
        dbg(&module.init[0]),
        dbg(&Stmt::Expr(Expr::Sequence(vec![
            call(Expr::FuncRef(1)),
            tdz_check::throw("x", 0)
        ])))
    );
}

#[test]
fn a_closure_created_before_the_declarator_is_checked_and_one_after_is_not() {
    let mut module = Module::new("m.ts");
    module.init = vec![
        Stmt::Expr(closure(10, vec![ret(Expr::LocalGet(X))])),
        let_stmt(X, "x", Expr::Integer(1)),
        Stmt::Expr(closure(11, vec![ret(Expr::LocalGet(X))])),
    ];
    run(&mut module, false);
    let early = dbg(&module.init[0]);
    assert!(early.contains(tdz_check::TDZ_CHECK), "{early}");
    assert!(!early.contains(tdz_check::TDZ_THROW), "{early}");
    assert!(!dbg(&module.init[2]).contains(tdz_check::TDZ_CHECK));
}

#[test]
fn a_hoisted_function_is_checked_only_when_it_can_run_before_the_declarator() {
    let mut module = Module::new("m.ts");
    module.functions = vec![
        function(1, "early", vec![ret(Expr::LocalGet(X))]),
        function(2, "late", vec![ret(Expr::LocalGet(X))]),
        function(3, "via", vec![ret(call(Expr::FuncRef(4)))]),
        function(4, "indirect", vec![ret(Expr::LocalGet(X))]),
    ];
    module.init = vec![
        Stmt::Expr(call(Expr::FuncRef(1))),
        Stmt::Expr(closure(10, vec![ret(call(Expr::FuncRef(3)))])),
        let_stmt(X, "x", Expr::Integer(1)),
        Stmt::Expr(call(Expr::FuncRef(2))),
    ];
    run(&mut module, false);
    let checked = |i: usize| dbg(&module.functions[i].body).contains(tdz_check::TDZ_CHECK);
    assert!(checked(0), "called before the declarator");
    assert!(!checked(1), "first reachable after the declarator");
    assert!(checked(3), "reachable through a closure created early");
}

/// Nothing refers to `f` and nothing exports it, so it can never run: no
/// check. The same body referred to before the declarator is checked, so
/// the absence of the check is the reach rule, not a missed read.
#[test]
fn an_unreferenced_function_is_never_checked() {
    for (referenced, expect) in [(false, false), (true, true)] {
        let mut module = Module::new("m.ts");
        module.functions = vec![function(1, "f", vec![ret(Expr::LocalGet(X))])];
        module.init = vec![let_stmt(X, "x", Expr::Integer(1))];
        if referenced {
            module.init.insert(0, Stmt::Expr(call(Expr::FuncRef(1))));
        }
        run(&mut module, true);
        assert_eq!(
            dbg(&module.functions[0].body).contains(tdz_check::TDZ_CHECK),
            expect
        );
    }
}

#[test]
fn an_exported_function_is_checked_only_when_an_importer_can_run_first() {
    for (early, expect) in [(true, true), (false, false)] {
        let mut module = Module::new("m.ts");
        let mut f = function(1, "f", vec![ret(Expr::LocalGet(X))]);
        f.is_exported = true;
        module.functions = vec![f];
        module.init = vec![
            let_stmt(X, "x", Expr::Integer(1)),
            Stmt::Expr(call(Expr::FuncRef(1))),
        ];
        run(&mut module, early);
        assert_eq!(
            dbg(&module.functions[0].body).contains(tdz_check::TDZ_CHECK),
            expect
        );
    }
}

#[test]
fn a_checked_member_read_keeps_its_shape_under_the_check() {
    let mut module = Module::new("m.ts");
    let read = Expr::PropertyGet {
        byte_end: 0,
        object: Box::new(Expr::LocalGet(X)),
        property: "a".into(),
        byte_offset: 0,
    };
    module.functions = vec![function(1, "f", vec![ret(call(read.clone()))])];
    // Called before the declarator, so its read is checked.
    module.init = vec![
        Stmt::Expr(call(Expr::FuncRef(1))),
        let_stmt(X, "x", Expr::Integer(1)),
    ];
    run(&mut module, false);
    assert_eq!(
        dbg(&module.functions[0].body),
        dbg(&vec![ret(guarded(X, "x", call(read)))])
    );
}

#[test]
fn a_checked_spread_call_keeps_its_member_callee_under_the_check() {
    // A spread call must end up as `(check, recv.m(...xs))`, not
    // `(check, recv.m)(...xs)`: the latter is an unbound call, so the
    // receiver is lost and `Array.prototype` mutators see `this ===
    // undefined`. Mirrors the non-spread case above.
    let mut module = Module::new("m.ts");
    let callee = Expr::PropertyGet {
        byte_end: 0,
        object: Box::new(Expr::LocalGet(X)),
        property: "push".into(),
        byte_offset: 0,
    };
    let spread = Expr::LocalGet(Y);
    module.functions = vec![function(
        1,
        "f",
        vec![Stmt::Expr(call_spread(callee.clone(), spread.clone()))],
    )];
    // Called before the declarator, so its read is checked.
    module.init = vec![
        Stmt::Expr(call(Expr::FuncRef(1))),
        let_stmt(X, "x", Expr::Integer(1)),
    ];
    run(&mut module, false);
    assert_eq!(
        dbg(&module.functions[0].body),
        dbg(&vec![Stmt::Expr(guarded(
            X,
            "x",
            call_spread(callee, spread)
        ))])
    );
}

#[test]
fn a_checked_write_evaluates_the_value_before_the_check() {
    let mut module = Module::new("m.ts");
    module.functions = vec![function(
        1,
        "f",
        vec![Stmt::Expr(Expr::LocalSet(Y, Box::new(Expr::Integer(2))))],
    )];
    // Called before the declarator, so its write is checked.
    module.init = vec![
        Stmt::Expr(call(Expr::FuncRef(1))),
        let_stmt(Y, "y", Expr::Integer(1)),
    ];
    run(&mut module, false);
    assert_eq!(
        dbg(&module.functions[0].body),
        dbg(&vec![Stmt::Expr(Expr::LocalSet(
            Y,
            Box::new(tdz_check::check_then(Y, "y", Expr::Integer(2), 0))
        ))])
    );
}

#[test]
fn a_class_defined_after_the_declarator_is_not_checked() {
    for (position, expect) in [(0usize, true), (1usize, false)] {
        let mut module = Module::new("m.ts");
        let mut class = empty_class("K");
        class.methods = vec![function(1, "m", vec![ret(Expr::LocalGet(X))])];
        module.classes = vec![class];
        module.init = vec![let_stmt(X, "x", Expr::Integer(1))];
        let lexical: HashSet<LocalId> = [X].into_iter().collect();
        let classes: HashMap<String, usize> = [("K".to_string(), position)].into_iter().collect();
        apply(
            &mut module,
            &ModuleTdzFacts {
                lexical_ids: &lexical,
                class_positions: &classes,
                exports_may_run_early: false,
                nested_vars: &[],
            },
        );
        assert_eq!(
            dbg(&module.classes[0].methods[0].body).contains(tdz_check::TDZ_CHECK),
            expect,
            "class at {position}"
        );
    }
}

#[test]
fn a_var_binding_is_never_touched() {
    let mut module = Module::new("m.ts");
    const V: LocalId = 9;
    module.init = vec![
        Stmt::Expr(Expr::LocalGet(V)),
        let_stmt(V, "v", Expr::Integer(1)),
    ];
    run(&mut module, false);
    assert_eq!(dbg(&module.init[0]), dbg(&Stmt::Expr(Expr::LocalGet(V))));
}

fn var_stmt(id: LocalId, name: &str, init: Expr) -> Stmt {
    Stmt::Let {
        lexical: false,
        byte_offset: 0,
        id,
        name: name.to_string(),
        ty: Type::Any,
        mutable: true,
        init: Some(init),
    }
}

/// A `var` holds `undefined` until its declarator runs; a read that can run
/// earlier (here, a closure created before it) gets the hoisted
/// `let v = undefined` a function body's `var` has, at the module's start.
#[test]
fn a_var_read_before_its_declarator_is_hoisted_with_undefined() {
    let mut module = Module::new("m.ts");
    const V: LocalId = 9;
    module.init = vec![
        Stmt::Expr(closure(10, vec![ret(Expr::LocalGet(V))])),
        var_stmt(V, "v", Expr::Array(Vec::new(), None)),
    ];
    run(&mut module, false);
    assert_eq!(module.init.len(), 3);
    assert_eq!(
        dbg(&module.init[0]),
        dbg(&var_stmt(V, "v", Expr::Undefined))
    );
    assert!(
        !dbg(&module.init).contains(tdz_check::TDZ_CHECK),
        "a var has no dead zone"
    );
}

/// A `var` every read of which runs after its declarator holds only what it
/// is assigned: it is left exactly as it was.
#[test]
fn a_var_read_only_after_its_declarator_is_not_hoisted() {
    let mut module = Module::new("m.ts");
    const V: LocalId = 9;
    module.functions = vec![function(1, "late", vec![ret(Expr::LocalGet(V))])];
    module.init = vec![
        var_stmt(V, "v", Expr::Array(Vec::new(), None)),
        Stmt::Expr(call(Expr::FuncRef(1))),
    ];
    let before = dbg(&module.init);
    run(&mut module, false);
    assert_eq!(dbg(&module.init), before);
}

fn declaration(id: LocalId, name: &str) -> Stmt {
    let mut stmt = var_stmt(id, name, Expr::Undefined);
    if let Stmt::Let { init, .. } = &mut stmt {
        *init = None;
    }
    stmt
}

/// A function that stores into two `var`s, one of them in a block; each has
/// a `let v = 1` where the source declares it.
fn module_with_a_storing_function(writes: bool) -> Module {
    let mut module = Module::new("m.ts");
    const V: LocalId = 9;
    let access = |id| match writes {
        true => Expr::LocalSet(id, Box::new(Expr::Integer(5))),
        false => Expr::LocalGet(id),
    };
    module.functions = vec![function(
        1,
        "store",
        vec![Stmt::Expr(access(V)), Stmt::Expr(access(NESTED))],
    )];
    module.functions[0].is_exported = true;
    module.init = vec![
        var_stmt(NESTED, "nested", Expr::Undefined),
        Stmt::Expr(call(Expr::FuncRef(1))),
        var_stmt(V, "v", Expr::Integer(1)),
        var_stmt(NESTED, "nested", Expr::Integer(1)),
    ];
    module
}

fn lets_of(module: &Module, var: LocalId) -> Vec<String> {
    let of_var = |stmt: &&Stmt| matches!(stmt, Stmt::Let { id, .. } if *id == var);
    module.init.iter().filter(of_var).map(dbg).collect()
}

/// A cycle partner can store into a `var` before the module's body runs. The
/// hoisted declarations then carry no value, so the body does not take the
/// stored one away; they stay, for the `undefined` the binding starts with.
/// A declarator with an initializer still stores.
#[test]
fn a_var_a_cycle_partner_can_store_into_is_hoisted_without_a_value() {
    let mut module = module_with_a_storing_function(true);
    run(&mut module, true);
    for (id, name) in [(9, "v"), (NESTED, "nested")] {
        let lets = lets_of(&module, id);
        assert!(lets.len() >= 2, "{lets:?}");
        let (last, hoisted) = lets.split_last().unwrap();
        assert_eq!(*last, dbg(&var_stmt(id, name, Expr::Integer(1))));
        for placeholder in hoisted {
            assert_eq!(*placeholder, dbg(&declaration(id, name)));
        }
    }
}

/// No function writes the `var`, or nothing runs before the module: the
/// hoisted declaration keeps its `undefined`.
#[test]
fn a_var_nothing_can_store_into_early_is_hoisted_with_undefined() {
    for (writes, in_cycle) in [(false, true), (true, false)] {
        let mut module = module_with_a_storing_function(writes);
        run(&mut module, in_cycle);
        for (id, name) in [(9, "v"), (NESTED, "nested")] {
            let lets = lets_of(&module, id);
            assert_eq!(lets[0], dbg(&var_stmt(id, name, Expr::Undefined)));
        }
    }
}

fn import(source: &str, imported: &str, local: &str) -> Import {
    Import {
        source: source.to_string(),
        specifiers: vec![ImportSpecifier::Named {
            imported: imported.to_string(),
            local: local.to_string(),
        }],
        is_native: false,
        module_kind: ModuleKind::NativeCompiled,
        resolved_path: None,
        type_only: false,
        runtime_erased: false,
        is_dynamic: false,
        is_deferred: false,
        is_dynamic_target: false,
        is_deferred_require: false,
        is_adopted_require: false,
    }
}

fn export(local: &str) -> Export {
    Export::Named {
        local: local.to_string(),
        exported: local.to_string(),
    }
}

#[test]
fn an_exported_binding_is_named_after_its_declarator_when_an_importer_can_run_first() {
    let mut module = Module::new("a.ts");
    module.init = vec![let_stmt(X, "x", Expr::Integer(7))];
    module.exports = vec![export("x")];
    run(&mut module, true);
    assert_eq!(
        dbg(&module.init),
        dbg(&vec![
            let_stmt(X, "x", Expr::Integer(7)),
            Stmt::Expr(tdz_check::check(X, "x", 0)),
        ])
    );
}

#[test]
fn a_commonjs_module_s_exports_are_never_seeded() {
    // The CJS-to-ESM wrap: `const _cjs = (function(){…})()` and
    // `export const y = _cjs.y`. Codegen drops `y`'s initializer and reads
    // `module.exports.y` live, so a check after it would see a sentinel that
    // nothing ever clears (#11987).
    let mut module = Module::new("utils.js");
    module.imports = vec![import(
        "node:module",
        "createRequire",
        "__perry_cjs_create_require",
    )];
    let wrap = vec![
        let_stmt(X, "_cjs", call(closure(1, Vec::new()))),
        let_stmt(
            Y,
            "y",
            Expr::PropertyGet {
                byte_end: 0,
                object: Box::new(Expr::LocalGet(X)),
                property: "y".to_string(),
                byte_offset: 0,
            },
        ),
    ];
    module.init = wrap.clone();
    module.exports = vec![export("_cjs"), export("y")];
    run(&mut module, true);
    assert_eq!(dbg(&module.init), dbg(&wrap));
}

#[test]
fn a_checked_delete_keeps_its_member_operand_under_the_check() {
    let mut module = Module::new("m.ts");
    let target = Expr::PropertyGet {
        byte_end: 0,
        object: Box::new(Expr::LocalGet(X)),
        property: "a".into(),
        byte_offset: 0,
    };
    let del = Expr::Delete(Box::new(target));
    module.functions = vec![function(1, "f", vec![ret(del.clone())])];
    module.init = vec![
        Stmt::Expr(call(Expr::FuncRef(1))),
        let_stmt(X, "x", Expr::Integer(1)),
    ];
    run(&mut module, false);
    // `delete (check, x.a)` would delete nothing: the check is lifted out.
    assert_eq!(
        dbg(&module.functions[0].body),
        dbg(&vec![ret(guarded(X, "x", del))])
    );
}

#[test]
fn only_a_sequence_that_loses_its_check_is_unwrapped() {
    let mut module = Module::new("m.ts");
    let one_step = Stmt::Expr(Expr::Sequence(vec![Expr::Integer(7)]));
    let access = call(Expr::LocalGet(Y));
    module.functions = vec![function(
        1,
        "f",
        vec![one_step.clone(), ret(guarded(X, "x", access.clone()))],
    )];
    module.init = vec![
        let_stmt(X, "x", Expr::Integer(1)),
        let_stmt(Y, "y", Expr::Integer(2)),
        Stmt::Expr(call(Expr::FuncRef(1))),
    ];
    run(&mut module, false);
    assert_eq!(
        dbg(&module.functions[0].body),
        dbg(&vec![one_step, ret(access)])
    );
}

/// The class holds its one name in `definition_steps` and in the sequence. A
/// later pass finds the pair there and evaluates a name that suspends once.
#[test]
fn a_class_with_one_computed_name_keeps_the_sequence_of_its_first_evaluation() {
    let source = "const w = async (n: string) => n;\n\
         async function f() { class A { [await w('k')]() {} } return A; }\n\
         f(); f();";
    let parsed = perry_parser::parse_typescript(source, "class_name.ts").unwrap();
    let module = crate::lower_module(&parsed, "class_name", "class_name.ts").unwrap();
    let mut steps = Vec::new();
    tdz_check::for_each_module_expr(&module, &mut |expr| {
        if let Expr::ClassExprFresh {
            shared_first_evaluation: Some(first),
            definition_steps,
            ..
        } = expr
        {
            let Expr::Sequence(first) = first.as_ref() else {
                panic!("{first:#?}");
            };
            steps.push((first.len(), definition_steps.len()));
        }
    });
    assert_eq!(steps, [(1, 1)]);
}

/// The inliner copies a closure with its id, and one body is emitted for all
/// the copies: a function that never runs keeps the checks of its copy.
#[test]
fn a_copy_of_a_closure_that_runs_early_keeps_its_checks() {
    let read = |id| closure(id, vec![ret(guarded(X, "x", Expr::LocalGet(X)))]);
    let checks_kept = |copied: FuncId| {
        let mut module = Module::new("m");
        module.init = vec![Stmt::Expr(read(50)), let_stmt(X, "x", Expr::Integer(1))];
        module.functions = vec![function(1, "unused", vec![Stmt::Expr(read(copied))])];
        super::apply_outside_cycles(&mut module);
        dbg(&module.functions[0].body).contains(tdz_check::TDZ_CHECK)
    };
    assert!(checks_kept(50));
    assert!(!checks_kept(51));
}
