use super::*;
use perry_hir::types::Type;
use perry_hir::{Function, Param, TYPED_ARRAY_KIND_FLOAT64};

// These cases hold no proven method site: the module scan and the statement
// probe over an empty proven set.
fn buffer_exposure(m: &Module) -> BufferExposure {
    super::buffer_exposure(m, &BTreeSet::new())
}

fn stmt_may_expose(stmt: &Stmt, id: u32) -> bool {
    super::stmt_may_expose(stmt, id, &BTreeSet::new())
}

fn let_stmt(id: u32, init: Expr) -> Stmt {
    Stmt::Let {
        lexical: false,
        byte_offset: 0,
        id,
        name: format!("v{id}"),
        ty: Type::Any,
        mutable: false,
        init: Some(init),
    }
}

fn fresh(id: u32) -> Stmt {
    let_stmt(
        id,
        Expr::TypedArrayNew {
            kind: TYPED_ARRAY_KIND_FLOAT64,
            arg: Some(Box::new(Expr::Integer(8))),
        },
    )
}

fn call(fid: u32, args: Vec<Expr>) -> Expr {
    Expr::Call {
        byte_end: 0,
        callee: Box::new(Expr::FuncRef(fid)),
        args,
        type_args: vec![],
        byte_offset: 0,
        callee_text: None,
    }
}

fn get(recv: u32, index: Expr) -> Expr {
    Expr::IndexGet {
        element_offset: 0,
        byte_offset: 0,
        byte_end: 0,
        object: Box::new(Expr::LocalGet(recv)),
        index: Box::new(index),
    }
}

fn prop(recv: u32, name: &str) -> Expr {
    Expr::PropertyGet {
        byte_end: 0,
        byte_offset: 0,
        object: Box::new(Expr::LocalGet(recv)),
        property: name.to_string(),
    }
}

fn param(id: u32) -> Param {
    Param {
        byte_offset: 0,
        id,
        name: format!("p{id}"),
        ty: Type::Any,
        default: None,
        decorators: vec![],
        is_rest: false,
        optional: false,
        arguments_object: None,
    }
}

fn func(id: u32, params: Vec<Param>, body: Vec<Stmt>) -> Function {
    Function {
        byte_offset: 0,
        id,
        name: format!("f{id}"),
        type_params: vec![],
        params,
        return_type: Type::Any,
        body,
        is_async: false,
        is_generator: false,
        is_strict: false,
        is_exported: false,
        captures: vec![],
        decorators: vec![],
        was_plain_async: false,
        was_unrolled: false,
        construct_only: false,
    }
}

fn module(init: Vec<Stmt>, functions: Vec<Function>) -> Module {
    let mut m = Module::new("sealed_test");
    m.init = init;
    m.functions = functions;
    m
}

#[test]
fn element_reads_length_and_a_sealed_callee_keep_the_seal() {
    // const a = new Float64Array(8); a[0]; a.length; f(a);  f(p) { p[1]; }
    let m = module(
        vec![
            fresh(10),
            Stmt::Expr(get(10, Expr::Integer(0))),
            Stmt::Expr(prop(10, "length")),
            Stmt::Expr(call(1, vec![Expr::LocalGet(10)])),
        ],
        vec![func(
            1,
            vec![param(20)],
            vec![Stmt::Expr(get(20, Expr::Integer(1)))],
        )],
    );
    let exposed = buffer_exposure(&m).exposed;
    assert!(!exposed.contains(&10));
    assert!(!exposed.contains(&20));
}

#[test]
fn reading_buffer_exposes_the_binding() {
    let m = module(vec![fresh(10), Stmt::Expr(prop(10, "buffer"))], vec![]);
    assert!(buffer_exposure(&m).exposed.contains(&10));
}

#[test]
fn a_callee_that_exposes_its_param_exposes_the_argument() {
    // f(a);  f(p) { g(p); }  g(q) { q.buffer; }
    let m = module(
        vec![fresh(10), Stmt::Expr(call(1, vec![Expr::LocalGet(10)]))],
        vec![
            func(
                1,
                vec![param(20)],
                vec![Stmt::Expr(call(2, vec![Expr::LocalGet(20)]))],
            ),
            func(2, vec![param(30)], vec![Stmt::Expr(prop(30, "buffer"))]),
        ],
    );
    let exposed = buffer_exposure(&m).exposed;
    assert!(exposed.contains(&30));
    assert!(exposed.contains(&20));
    assert!(exposed.contains(&10));
}

#[test]
fn an_unknown_callee_or_missing_param_exposes_the_argument() {
    // f(a) where f has no param at that position; h(b) where h is not a
    // module function.
    let m = module(
        vec![
            fresh(10),
            fresh(11),
            Stmt::Expr(call(1, vec![Expr::LocalGet(10)])),
            Stmt::Expr(call(99, vec![Expr::LocalGet(11)])),
        ],
        vec![func(1, vec![], vec![])],
    );
    let exposed = buffer_exposure(&m).exposed;
    assert!(exposed.contains(&10));
    assert!(exposed.contains(&11));
}

#[test]
fn a_key_that_may_be_a_string_exposes_the_receiver() {
    // const k = "buffer"; a[k];   const j = 3; b[j + 1];   c[o.name] (a shape of unknown type)
    let m = module(
        vec![
            fresh(10),
            fresh(11),
            fresh(14),
            Stmt::Expr(get(14, prop(13, "name"))),
            let_stmt(12, Expr::String("buffer".to_string())),
            let_stmt(13, Expr::Integer(3)),
            Stmt::Expr(get(10, Expr::LocalGet(12))),
            Stmt::Expr(get(
                11,
                Expr::Binary {
                    byte_offset: 0,
                    op: BinaryOp::Add,
                    left: Box::new(Expr::LocalGet(13)),
                    right: Box::new(Expr::Integer(1)),
                },
            )),
        ],
        vec![],
    );
    let exposed = buffer_exposure(&m).exposed;
    assert!(exposed.contains(&10));
    assert!(!exposed.contains(&11));
    assert!(exposed.contains(&14));
}

#[test]
fn a_parameter_key_is_never_a_string_only_if_every_call_passes_a_number() {
    // f(a, 2) and g(b, "buffer"):  f(p, i) { p[i]; }  g(q, k) { q[k]; }
    let m = module(
        vec![
            fresh(10),
            fresh(11),
            Stmt::Expr(call(1, vec![Expr::LocalGet(10), Expr::Integer(2)])),
            Stmt::Expr(call(
                2,
                vec![Expr::LocalGet(11), Expr::String("buffer".to_string())],
            )),
        ],
        vec![
            func(
                1,
                vec![param(20), param(21)],
                vec![Stmt::Expr(get(20, Expr::LocalGet(21)))],
            ),
            func(
                2,
                vec![param(30), param(31)],
                vec![Stmt::Expr(get(30, Expr::LocalGet(31)))],
            ),
        ],
    );
    let exposed = buffer_exposure(&m).exposed;
    assert!(!exposed.contains(&10));
    assert!(exposed.contains(&11));
}

#[test]
fn an_element_read_of_a_fresh_array_is_a_number_key() {
    // const k = b[0]; a[k];
    let m = module(
        vec![
            fresh(10),
            fresh(11),
            let_stmt(12, get(11, Expr::Integer(0))),
            Stmt::Expr(get(10, Expr::LocalGet(12))),
        ],
        vec![],
    );
    assert!(!buffer_exposure(&m).exposed.contains(&10));
}

#[test]
fn an_exported_or_reassigned_binding_is_exposed() {
    let mut m = module(
        vec![
            fresh(10),
            fresh(11),
            Stmt::Expr(Expr::LocalSet(11, Box::new(Expr::Integer(0)))),
        ],
        vec![],
    );
    m.exports.push(perry_hir::Export::Named {
        local: "v10".to_string(),
        exported: "v10".to_string(),
    });
    let exposed = buffer_exposure(&m).exposed;
    assert!(exposed.contains(&10));
    assert!(exposed.contains(&11));
}

#[test]
fn a_recursive_callee_stays_sealed() {
    // f(a);  f(p) { p[0]; f(p); }
    let m = module(
        vec![fresh(10), Stmt::Expr(call(1, vec![Expr::LocalGet(10)]))],
        vec![func(
            1,
            vec![param(20)],
            vec![
                Stmt::Expr(get(20, Expr::Integer(0))),
                Stmt::Expr(call(1, vec![Expr::LocalGet(20)])),
            ],
        )],
    );
    let exposed = buffer_exposure(&m).exposed;
    assert!(!exposed.contains(&10));
    assert!(!exposed.contains(&20));
}

#[test]
fn a_sloppy_element_store_keeps_the_seal() {
    // a[1] = 2 in sloppy code lowers to PutValueSet { target: a, receiver: a }.
    let put = |target: u32, receiver: u32| {
        Stmt::Expr(Expr::PutValueSet {
            target: Box::new(Expr::LocalGet(target)),
            key: Box::new(Expr::Integer(1)),
            value: Box::new(Expr::Integer(2)),
            receiver: Box::new(Expr::LocalGet(receiver)),
            strict: false,
            element_offset: 0,
            byte_offset: 0,
            byte_end: 0,
        })
    };
    let m = module(
        vec![fresh(10), fresh(11), fresh(12), put(10, 10), put(11, 12)],
        vec![],
    );
    let exposed = buffer_exposure(&m).exposed;
    assert!(!exposed.contains(&10));
    assert!(exposed.contains(&11));
    assert!(exposed.contains(&12));
}

#[test]
fn an_alias_is_sealed_only_if_its_uses_are() {
    // const b = a; b[0];   const d = c; d.buffer;
    let m = module(
        vec![
            fresh(10),
            let_stmt(11, Expr::LocalGet(10)),
            Stmt::Expr(get(11, Expr::Integer(0))),
            fresh(12),
            let_stmt(13, Expr::LocalGet(12)),
            Stmt::Expr(prop(13, "buffer")),
        ],
        vec![],
    );
    let exposed = buffer_exposure(&m).exposed;
    assert!(!exposed.contains(&10));
    assert!(exposed.contains(&12));
}

#[test]
fn a_canonical_numeric_string_key_is_an_element_key() {
    let m = module(
        vec![
            fresh(10),
            fresh(11),
            Stmt::Expr(get(10, Expr::String("0".to_string()))),
            Stmt::Expr(get(11, Expr::String("01".to_string()))),
        ],
        vec![],
    );
    let exposed = buffer_exposure(&m).exposed;
    assert!(!exposed.contains(&10));
    assert!(exposed.contains(&11));
}

#[test]
fn an_exposure_in_a_closure_or_another_function_is_remote() {
    // const a = ...; a.buffer;           (own body: late)
    // const b = ...; () => b.buffer;     (closure: remote)
    let closure = Expr::Closure {
        type_params: Vec::new(),
        byte_offset: 0,
        func_id: 99,
        params: vec![],
        return_type: Type::Any,
        body: vec![Stmt::Expr(prop(11, "buffer"))],
        captures: vec![11],
        mutable_captures: vec![],
        captures_this: false,
        captures_new_target: false,
        construct_only: false,
        enclosing_class: None,
        is_arrow: true,
        is_async: false,
        is_generator: false,
        is_strict: false,
    };
    let m = module(
        vec![
            fresh(10),
            Stmt::Expr(prop(10, "buffer")),
            fresh(11),
            Stmt::Expr(closure),
        ],
        vec![],
    );
    let exposure = buffer_exposure(&m);
    assert!(exposure.exposed.contains(&10) && !exposure.remote.contains(&10));
    assert!(exposure.exposed.contains(&11) && exposure.remote.contains(&11));
}

#[test]
fn the_statement_probe_flags_every_exposing_use() {
    let receiver = |key: Expr| Stmt::Expr(get(10, key));
    assert!(!stmt_may_expose(&receiver(Expr::Integer(0)), 10));
    assert!(!stmt_may_expose(&Stmt::Expr(prop(10, "length")), 10));
    // A local key needs module facts: the probe counts it as exposing.
    assert!(stmt_may_expose(&receiver(Expr::LocalGet(3)), 10));
    assert!(stmt_may_expose(&Stmt::Expr(prop(10, "buffer")), 10));
    assert!(stmt_may_expose(
        &Stmt::Expr(call(1, vec![Expr::LocalGet(10)])),
        10
    ));
    // Nested in a loop body.
    let looped = Stmt::While {
        condition: Expr::Bool(true),
        body: vec![receiver(Expr::Integer(1)), Stmt::Expr(prop(10, "buffer"))],
    };
    assert!(stmt_may_expose(&looped, 10));
    assert!(!stmt_may_expose(&looped, 11));
}

#[test]
fn a_direct_call_key_is_never_a_string_only_if_every_return_is() {
    // f(i) { return i | 0; }  g(i) { return "buffer"; }  h(i) { return h(i); }
    // a[f(1)];  b[g(1)];  c[h(1)];  d[k(1)] where k is not a module function.
    let or0 = |id: u32| Expr::Binary {
        byte_offset: 0,
        op: BinaryOp::BitOr,
        left: Box::new(Expr::LocalGet(id)),
        right: Box::new(Expr::Integer(0)),
    };
    let m = module(
        vec![
            fresh(10),
            fresh(11),
            fresh(12),
            fresh(13),
            Stmt::Expr(get(10, call(1, vec![Expr::Integer(1)]))),
            Stmt::Expr(get(11, call(2, vec![Expr::Integer(1)]))),
            Stmt::Expr(get(12, call(3, vec![Expr::Integer(1)]))),
            Stmt::Expr(get(13, call(99, vec![Expr::Integer(1)]))),
        ],
        vec![
            func(1, vec![param(20)], vec![Stmt::Return(Some(or0(20)), 0)]),
            func(
                2,
                vec![param(30)],
                vec![Stmt::Return(Some(Expr::String("buffer".to_string())), 0)],
            ),
            func(
                3,
                vec![param(40)],
                vec![Stmt::Return(Some(call(3, vec![Expr::LocalGet(40)])), 0)],
            ),
        ],
    );
    let exposed = buffer_exposure(&m).exposed;
    assert!(!exposed.contains(&10));
    assert!(exposed.contains(&11));
    assert!(!exposed.contains(&12));
    assert!(exposed.contains(&13));
}

#[test]
fn a_returned_parameter_follows_its_arguments() {
    // id(x) { return x; }  a[id(2)];  b[id2("buffer")] with id2 the same body.
    let m = module(
        vec![
            fresh(10),
            fresh(11),
            Stmt::Expr(get(10, call(1, vec![Expr::Integer(2)]))),
            Stmt::Expr(get(11, call(2, vec![Expr::String("buffer".to_string())]))),
        ],
        vec![
            func(
                1,
                vec![param(20)],
                vec![Stmt::Return(Some(Expr::LocalGet(20)), 0)],
            ),
            func(
                2,
                vec![param(30)],
                vec![Stmt::Return(Some(Expr::LocalGet(30)), 0)],
            ),
        ],
    );
    let exposed = buffer_exposure(&m).exposed;
    assert!(!exposed.contains(&10));
    assert!(exposed.contains(&11));
}

#[test]
fn an_async_or_generator_callee_key_exposes_the_receiver() {
    let mut f = func(1, vec![], vec![Stmt::Return(Some(Expr::Integer(0)), 0)]);
    f.is_async = true;
    let mut g = func(2, vec![], vec![Stmt::Return(Some(Expr::Integer(0)), 0)]);
    g.is_generator = true;
    let m = module(
        vec![
            fresh(10),
            fresh(11),
            Stmt::Expr(get(10, call(1, vec![]))),
            Stmt::Expr(get(11, call(2, vec![]))),
        ],
        vec![f, g],
    );
    let exposed = buffer_exposure(&m).exposed;
    assert!(exposed.contains(&10));
    assert!(exposed.contains(&11));
}

#[test]
fn typed_store_of_a_missing_element_can_expose_the_view() {
    let stmt = Stmt::Expr(Expr::IndexSet {
        object: Box::new(Expr::LocalGet(10)),
        index: Box::new(get(11, Expr::Integer(100))),
        value: Box::new(Expr::Integer(2)),
        element_offset: 42,
        byte_offset: 0,
        byte_end: 0,
    });
    let m = module(vec![fresh(10), fresh(11), stmt], vec![]);
    assert!(buffer_exposure(&m).exposed.contains(&10));
    assert!(stmt_may_expose(&m.init[2], 10));
    let safe = BTreeSet::from([42]);
    assert!(
        !super::buffer_exposure_with_keys(&m, &BTreeSet::new(), &safe)
            .exposed
            .contains(&10)
    );
}

#[test]
fn typed_store_of_a_local_index_needs_an_initialized_number_or_an_in_bounds_seed() {
    let store = || {
        Stmt::Expr(Expr::IndexSet {
            object: Box::new(Expr::LocalGet(10)),
            index: Box::new(Expr::LocalGet(11)),
            value: Box::new(Expr::Integer(1)),
            element_offset: 0,
            byte_offset: 0,
            byte_end: 0,
        })
    };
    let exposed = |stmts| {
        buffer_exposure(&module(stmts, vec![]))
            .exposed
            .contains(&10)
    };
    for seed in [Expr::Integer(0), get(10, Expr::Integer(7))] {
        assert!(!exposed(vec![fresh(10), let_stmt(11, seed), store()]));
    }
    for seed in [
        Expr::Bool(false),
        Expr::Undefined,
        get(10, Expr::Integer(8)),
    ] {
        assert!(exposed(vec![fresh(10), let_stmt(11, seed), store()]));
    }
    assert!(exposed(vec![
        fresh(10),
        store(),
        let_stmt(11, Expr::Integer(0))
    ]));
}

#[test]
fn a_store_key_read_from_another_view_needs_that_view_sealed_and_in_bounds() {
    let store = |key: Expr| {
        Stmt::Expr(Expr::IndexSet {
            object: Box::new(Expr::LocalGet(10)),
            index: Box::new(key),
            value: Box::new(Expr::Integer(1)),
            element_offset: 0,
            byte_offset: 0,
            byte_end: 0,
        })
    };
    let exposed = |rest: Vec<Stmt>| {
        let mut stmts = vec![fresh(10), fresh(11), fresh(12)];
        stmts.extend(rest);
        buffer_exposure(&module(stmts, vec![])).exposed
    };
    assert!(!exposed(vec![store(get(11, Expr::Integer(7)))]).contains(&10));
    assert!(exposed(vec![store(get(11, Expr::Integer(8)))]).contains(&10));
    // The key's view hands out its buffer: it can be detached, and the read
    // is then undefined.
    let leak = |id| Stmt::Expr(prop(id, "buffer"));
    assert!(exposed(vec![store(get(11, Expr::Integer(7))), leak(11)]).contains(&10));
    // The same through a chain: 12 leaks, so a store to 11 can run a setter
    // that receives 11, so the key read from 11 is no longer a Number.
    let chain = Stmt::Expr(Expr::IndexSet {
        object: Box::new(Expr::LocalGet(11)),
        index: Box::new(get(12, Expr::Integer(0))),
        value: Box::new(Expr::Integer(1)),
        element_offset: 0,
        byte_offset: 0,
        byte_end: 0,
    });
    let sealed = exposed(vec![store(get(11, Expr::Integer(0))), chain.clone()]);
    assert!(!sealed.contains(&10) && !sealed.contains(&11));
    let open = exposed(vec![store(get(11, Expr::Integer(0))), chain, leak(12)]);
    assert!(open.contains(&10) && open.contains(&11));
}

fn store_to(view: u32, key: Expr) -> Stmt {
    Stmt::Expr(Expr::IndexSet {
        object: Box::new(Expr::LocalGet(view)),
        index: Box::new(key),
        value: Box::new(Expr::Integer(1)),
        element_offset: 0,
        byte_offset: 0,
        byte_end: 0,
    })
}

/// `function f1(key) { <body>; v10[key] = 1 }`, `v10` and `v11` fresh views
/// of eight elements, `init` after them. Is `v10` exposed?
fn key_param_exposes(init: Vec<Stmt>, body: Vec<Stmt>, adjust: impl Fn(&mut Function)) -> bool {
    let mut stmts = vec![fresh(10), fresh(11)];
    stmts.extend(init);
    let mut body = body;
    body.push(store_to(10, Expr::LocalGet(20)));
    let mut f = func(1, vec![param(20)], body);
    adjust(&mut f);
    buffer_exposure(&module(stmts, vec![f]))
        .exposed
        .contains(&10)
}

#[test]
fn a_parameter_store_key_needs_a_number_from_every_way_to_call_the_function() {
    let in_bounds = || Stmt::Expr(call(1, vec![get(11, Expr::Integer(0))]));
    let none = |_: &mut Function| {};
    let func_ref = || Box::new(Expr::FuncRef(1));
    assert!(!key_param_exposes(vec![in_bounds()], vec![], none));

    // Another way to reach the function.
    let method = |name: &str| Expr::Call {
        byte_end: 0,
        callee: Box::new(Expr::PropertyGet {
            byte_end: 0,
            byte_offset: 0,
            object: func_ref(),
            property: name.to_string(),
        }),
        args: vec![],
        type_args: vec![],
        byte_offset: 0,
        callee_text: None,
    };
    let new_f = Expr::NewDynamic {
        callee: func_ref(),
        args: vec![],
        byte_offset: 0,
        byte_end: 0,
        callee_text: None,
        cjs_class_ref: None,
    };
    let spread = Expr::CallSpread {
        callee: func_ref(),
        args: vec![perry_hir::CallArg::Spread(Expr::Array(vec![], None))],
        type_args: vec![],
        byte_offset: 0,
        byte_end: 0,
        callee_text: None,
    };
    for escape in [
        Expr::FuncRef(1),
        method("call"),
        method("apply"),
        method("bind"),
        new_f,
        spread,
        call(2, vec![Expr::FuncRef(1)]),
    ] {
        let label = format!("{escape:?}");
        assert!(
            key_param_exposes(vec![in_bounds(), Stmt::Expr(escape)], vec![], none),
            "{label}"
        );
    }
    assert!(key_param_exposes(vec![in_bounds()], vec![], |f| {
        f.is_exported = true
    }));

    // A missing argument, or one that is no Number.
    for args in [
        vec![],
        vec![Expr::Undefined],
        vec![get(11, Expr::Integer(8))],
    ] {
        let init = vec![in_bounds(), Stmt::Expr(call(1, args))];
        assert!(key_param_exposes(init, vec![], none));
    }
}

#[test]
fn a_written_parameter_is_no_store_key_proof() {
    let init = || vec![Stmt::Expr(call(1, vec![Expr::Integer(0)]))];
    let write = |v: Expr| Stmt::Expr(Expr::LocalSet(20, Box::new(v)));
    let none = |_: &mut Function| {};
    assert!(!key_param_exposes(
        init(),
        vec![write(Expr::Integer(3))],
        none
    ));
    assert!(key_param_exposes(
        init(),
        vec![write(Expr::Undefined)],
        none
    ));
    // Written in an inner function: the write counts wherever it stands.
    let inner = func(3, vec![], vec![write(Expr::Undefined)]);
    let mut writer = func(1, vec![param(20)], vec![store_to(10, Expr::LocalGet(20))]);
    let m = module(
        vec![fresh(10), init().remove(0)],
        vec![writer.clone(), inner],
    );
    assert!(buffer_exposure(&m).exposed.contains(&10));
    // `arguments[0] = undefined` writes a sloppy parameter.
    let mut arguments = param(21);
    arguments.arguments_object = Some(perry_hir::ArgumentsObjectMeta {
        strict: false,
        simple_parameters: true,
        mapped_parameter_ids: vec![(0, 20)],
        restricted_callee: false,
    });
    writer.params.push(arguments);
    let m = module(vec![fresh(10), init().remove(0)], vec![writer]);
    assert!(buffer_exposure(&m).exposed.contains(&10));
}

#[test]
fn a_parameter_loses_its_proof_with_the_view_its_argument_was_read_from() {
    let init = |rest: Vec<Stmt>| {
        let mut v = vec![Stmt::Expr(call(1, vec![get(11, Expr::Integer(0))]))];
        v.extend(rest);
        v
    };
    let none = |_: &mut Function| {};
    assert!(!key_param_exposes(init(vec![]), vec![], none));
    let leak = Stmt::Expr(prop(11, "buffer"));
    assert!(key_param_exposes(init(vec![leak]), vec![], none));
    // Exposed only in a later round: a store to 11 under an out-of-bounds key.
    let late = store_to(11, get(11, Expr::Integer(8)));
    assert!(key_param_exposes(init(vec![late]), vec![], none));
}

#[test]
fn a_store_key_view_needs_a_known_length_a_number_kind_and_one_value() {
    let exposed = |view: Vec<Stmt>, index: Expr| {
        let mut stmts = vec![fresh(10), fresh(12)];
        stmts.extend(view);
        stmts.push(store_to(10, get(11, index)));
        buffer_exposure(&module(stmts, vec![]))
            .exposed
            .contains(&10)
    };
    let view = |kind, arg: Expr| {
        let_stmt(
            11,
            Expr::TypedArrayNew {
                kind,
                arg: Some(Box::new(arg)),
            },
        )
    };
    let f64s = |arg| view(TYPED_ARRAY_KIND_FLOAT64, arg);
    let zero = || Expr::Integer(0);
    assert!(!exposed(vec![f64s(Expr::Integer(1))], zero()));
    for index in [
        Expr::Number(-0.0),
        Expr::Number(1.5),
        Expr::Integer(-1),
        Expr::Integer(1),
    ] {
        assert!(exposed(vec![f64s(Expr::Integer(1))], index));
    }
    for arg in [
        Expr::Array(vec![Expr::Integer(1)], None),
        Expr::LocalGet(12),
        prop(12, "buffer"),
        Expr::Integer(0),
    ] {
        assert!(exposed(vec![f64s(arg)], zero()));
    }
    for kind in [
        perry_hir::TYPED_ARRAY_KIND_BIGINT64,
        perry_hir::TYPED_ARRAY_KIND_BIGUINT64,
    ] {
        assert!(exposed(vec![view(kind, Expr::Integer(1))], zero()));
    }
    let set = Stmt::Expr(Expr::LocalSet(11, Box::new(Expr::Undefined)));
    assert!(exposed(vec![f64s(Expr::Integer(1)), set], zero()));
}
