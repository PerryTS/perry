use super::*;
use perry_hir::Param;
use perry_hir::types::Type;

fn function(body: Vec<Stmt>, is_async: bool) -> Function {
    Function {
        byte_offset: 0,
        id: 1,
        name: "f".into(),
        type_params: vec![],
        params: vec![Param {
            byte_offset: 0,
            id: 1,
            name: "x".into(),
            ty: Type::Any,
            default: None,
            decorators: vec![],
            is_rest: false,
            optional: false,
            arguments_object: None,
        }],
        return_type: Type::Any,
        body,
        is_async,
        is_generator: false,
        is_strict: true,
        is_exported: true,
        captures: vec![],
        decorators: vec![],
        was_plain_async: false,
        was_unrolled: false,
        construct_only: false,
    }
}

fn crypto() -> Expr {
    Expr::NativeModuleRef("crypto".into())
}

fn call(recv: Expr, method: &str, args: Vec<Expr>) -> Expr {
    Expr::Call {
        byte_end: 0,
        callee: Box::new(Expr::PropertyGet {
            byte_end: 0,
            object: Box::new(recv),
            property: method.into(),
            byte_offset: 0,
        }),
        args,
        type_args: vec![],
        byte_offset: 0,
        callee_text: None,
    }
}

fn s(v: &str) -> Expr {
    Expr::String(v.into())
}

fn x() -> Expr {
    Expr::LocalGet(1)
}

fn create_hash(alg: &str) -> Expr {
    call(crypto(), "createHash", vec![s(alg)])
}

fn create_hmac(alg: &str) -> Expr {
    call(crypto(), "createHmac", vec![s(alg), s("key")])
}

fn let_h(id: u32, init: Expr) -> Stmt {
    Stmt::Let {
        lexical: false,
        byte_offset: 0,
        id,
        name: "h".into(),
        ty: Type::Named("Hash".into()),
        mutable: false,
        init: Some(init),
    }
}

fn h(id: u32) -> Expr {
    Expr::LocalGet(id)
}

fn run_fn(body: Vec<Stmt>) -> Vec<Stmt> {
    run_fn_async(body, false)
}

fn run_fn_async(body: Vec<Stmt>, is_async: bool) -> Vec<Stmt> {
    let mut module = Module::new("m");
    module.functions.push(function(body, is_async));
    run(&mut module);
    module.functions.remove(0).body
}

fn dbg(body: &[Stmt]) -> String {
    format!("{body:?}")
}

fn assert_handle_free(body: &[Stmt]) {
    let d = dbg(body);
    assert!(
        d.contains(CHAIN_DIGEST),
        "expected the handle-free chain: {d}"
    );
    assert!(
        !d.contains("\"createHash\"") && !d.contains("\"createHmac\""),
        "no handle-creating call may remain: {d}"
    );
}

fn assert_unchanged(body: Vec<Stmt>) {
    let before = dbg(&body);
    let after = run_fn(body);
    assert_eq!(
        dbg(&after),
        before,
        "escaping object must keep the handle path"
    );
}

#[test]
fn inline_chain_with_several_updates_lowers_to_one_frame_state() {
    // crypto.createHash("sha1").update(x).update("y", "utf8").digest("base64")
    let chain = call(
        call(
            call(create_hash("sha1"), "update", vec![x()]),
            "update",
            vec![s("y"), s("utf8")],
        ),
        "digest",
        vec![s("base64")],
    );
    let out = run_fn(vec![Stmt::Return(Some(chain), 0)]);
    assert_handle_free(&out);
    let expected = call(
        crypto(),
        CHAIN_DIGEST,
        vec![
            call(
                crypto(),
                CHAIN_UPDATE,
                vec![
                    call(
                        crypto(),
                        CHAIN_UPDATE,
                        vec![call(crypto(), CHAIN_INIT_HASH, vec![s("sha1")]), x()],
                    ),
                    s("y"),
                    s("utf8"),
                ],
            ),
            s("base64"),
        ],
    );
    assert_eq!(dbg(&out), dbg(&[Stmt::Return(Some(expected), 0)]));
}

#[test]
fn inline_hmac_chain_with_no_digest_encoding_is_rewritten() {
    let chain = call(
        call(create_hmac("sha512"), "update", vec![x()]),
        "digest",
        vec![],
    );
    let out = run_fn(vec![Stmt::Return(Some(chain), 0)]);
    assert_handle_free(&out);
    assert!(dbg(&out).contains(CHAIN_INIT_HMAC));
}

#[test]
fn an_hmac_with_options_keeps_the_handle() {
    let create = call(crypto(), "createHmac", vec![s("sha1"), s("key"), x()]);
    let chain = call(call(create, "update", vec![x()]), "digest", vec![s("hex")]);
    assert_unchanged(vec![Stmt::Return(Some(chain), 0)]);
}

#[test]
fn literal_sha256_fast_path_is_left_to_its_direct_helper() {
    let chain = call(
        call(create_hash("sha256"), "update", vec![s("abc")]),
        "digest",
        vec![s("hex")],
    );
    assert_unchanged(vec![Stmt::Return(Some(chain), 0)]);
}

#[test]
fn inline_chain_awaiting_in_an_argument_keeps_the_handle() {
    let chain = call(
        call(
            create_hash("sha1"),
            "update",
            vec![Expr::Await(Box::new(x()), 0)],
        ),
        "digest",
        vec![s("hex")],
    );
    let body = vec![Stmt::Return(Some(chain), 0)];
    let before = dbg(&body);
    assert_eq!(dbg(&run_fn_async(body, true)), before);
}

#[test]
fn block_local_hash_used_only_by_update_and_digest_is_rewritten() {
    // const h = crypto.createHash("sha1"); h.update(x); return h.digest("hex");
    let body = vec![
        let_h(2, create_hash("sha1")),
        Stmt::Expr(call(h(2), "update", vec![x()])),
        Stmt::Return(Some(call(h(2), "digest", vec![s("hex")])), 0),
    ];
    let out = run_fn(body);
    assert_handle_free(&out);
    let d = dbg(&out);
    // The binding's declared `Hash` type is dropped: it holds a frame address.
    assert!(d.contains("ty: Any"), "{d}");
    assert!(
        !d.contains("\"update\"") && !d.contains("\"digest\""),
        "{d}"
    );
}

#[test]
fn block_local_in_a_loop_body_with_chained_updates_is_rewritten() {
    // for (;;) { const h = createHash("md5"); h.update(x).update(x); s = h.digest(); }
    let body = vec![Stmt::While {
        condition: Expr::Bool(true),
        body: vec![
            let_h(2, create_hash("md5")),
            Stmt::Expr(call(call(h(2), "update", vec![x()]), "update", vec![x()])),
            Stmt::Expr(Expr::LocalSet(1, Box::new(call(h(2), "digest", vec![])))),
            Stmt::Break,
        ],
    }];
    assert_handle_free(&run_fn(body));
}

#[test]
fn jwa_sequence_shape_is_rewritten() {
    // var hmac = createHmac(alg, key); var sig = (hmac.update(x), hmac.digest('base64'));
    let body = vec![
        let_h(2, create_hmac("sha256")),
        Stmt::Let {
            lexical: false,
            byte_offset: 0,
            id: 3,
            name: "sig".into(),
            ty: Type::Any,
            mutable: true,
            init: Some(Expr::Sequence(vec![
                call(h(2), "update", vec![x()]),
                call(h(2), "digest", vec![s("base64")]),
            ])),
        },
        Stmt::Return(Some(Expr::LocalGet(3)), 0),
    ];
    assert_handle_free(&run_fn(body));
}

#[test]
fn update_in_a_nested_branch_before_digest_is_rewritten() {
    let body = vec![
        let_h(2, create_hash("sha1")),
        Stmt::If {
            condition: x(),
            then_branch: vec![Stmt::Expr(call(h(2), "update", vec![x()]))],
            else_branch: None,
        },
        Stmt::Return(Some(call(h(2), "digest", vec![s("hex")])), 0),
    ];
    assert_handle_free(&run_fn(body));
}

#[test]
fn hash_passed_to_a_function_escapes() {
    let body = vec![
        let_h(2, create_hash("sha1")),
        Stmt::Expr(Expr::Call {
            byte_end: 0,
            callee: Box::new(Expr::LocalGet(1)),
            args: vec![h(2)],
            type_args: vec![],
            byte_offset: 0,
            callee_text: None,
        }),
        Stmt::Return(Some(call(h(2), "digest", vec![s("hex")])), 0),
    ];
    assert_unchanged(body);
}

#[test]
fn stored_hash_escapes() {
    let body = vec![
        let_h(2, create_hash("sha1")),
        Stmt::Expr(Expr::LocalSet(1, Box::new(h(2)))),
        Stmt::Return(Some(call(h(2), "digest", vec![s("hex")])), 0),
    ];
    assert_unchanged(body);
}

#[test]
fn returned_hash_escapes() {
    let body = vec![
        let_h(2, create_hash("sha1")),
        Stmt::Expr(call(h(2), "update", vec![x()])),
        Stmt::Return(Some(h(2)), 0),
    ];
    assert_unchanged(body);
}

#[test]
fn copy_escapes() {
    let body = vec![
        let_h(2, create_hash("sha1")),
        Stmt::Let {
            lexical: false,
            byte_offset: 0,
            id: 3,
            name: "c".into(),
            ty: Type::Any,
            mutable: false,
            init: Some(call(h(2), "copy", vec![])),
        },
        Stmt::Return(Some(call(h(2), "digest", vec![s("hex")])), 0),
    ];
    assert_unchanged(body);
}

#[test]
fn stream_use_escapes() {
    let body = vec![
        let_h(2, create_hash("sha1")),
        Stmt::Expr(call(h(2), "write", vec![x()])),
        Stmt::Expr(call(h(2), "end", vec![])),
        Stmt::Return(Some(call(h(2), "digest", vec![s("hex")])), 0),
    ];
    assert_unchanged(body);
}

#[test]
fn update_result_used_as_a_value_escapes() {
    // const r = h.update(x) aliases the object.
    let body = vec![
        let_h(2, create_hash("sha1")),
        Stmt::Let {
            lexical: false,
            byte_offset: 0,
            id: 3,
            name: "r".into(),
            ty: Type::Any,
            mutable: false,
            init: Some(call(h(2), "update", vec![x()])),
        },
        Stmt::Return(Some(call(h(2), "digest", vec![s("hex")])), 0),
    ];
    assert_unchanged(body);
}

#[test]
fn hash_captured_by_a_closure_escapes() {
    let closure = Expr::Closure {
        type_params: Vec::new(),
        byte_offset: 0,
        func_id: 9,
        params: vec![],
        return_type: Type::Any,
        body: vec![Stmt::Return(Some(call(h(2), "digest", vec![s("hex")])), 0)],
        captures: vec![2],
        mutable_captures: vec![],
        captures_this: false,
        captures_new_target: false,
        construct_only: false,
        is_strict: true,
        enclosing_class: None,
        is_arrow: true,
        is_async: false,
        is_generator: false,
    };
    let body = vec![
        let_h(2, create_hash("sha1")),
        Stmt::Expr(call(h(2), "update", vec![x()])),
        Stmt::Return(Some(closure), 0),
    ];
    assert_unchanged(body);
}

#[test]
fn await_between_declaration_and_digest_keeps_the_handle() {
    let body = vec![
        let_h(2, create_hash("sha1")),
        Stmt::Expr(Expr::Await(Box::new(x()), 0)),
        Stmt::Return(Some(call(h(2), "digest", vec![s("hex")])), 0),
    ];
    let before = dbg(&body);
    assert_eq!(dbg(&run_fn_async(body, true)), before);
}

#[test]
fn reference_from_another_function_escapes() {
    // A second function naming the same LocalId (a hoisted inner function
    // capturing it) must block the rewrite even though it is not in `f`.
    let mut module = Module::new("m");
    module.functions.push(function(
        vec![
            let_h(2, create_hash("sha1")),
            Stmt::Return(Some(call(h(2), "digest", vec![s("hex")])), 0),
        ],
        false,
    ));
    let mut other = function(vec![Stmt::Return(Some(h(2)), 0)], false);
    other.id = 2;
    module.functions.push(other);
    let before = dbg(&module.functions[0].body);
    run(&mut module);
    assert_eq!(dbg(&module.functions[0].body), before);
}

fn run_init(init: Vec<Stmt>) -> Vec<Stmt> {
    let mut module = Module::new("m");
    module.init = init;
    run(&mut module);
    module.init
}

#[test]
fn module_init_const_in_a_loop_body_is_rewritten() {
    // The #11515 createHash-only loop: `for (..) { const h = ...; h.update(..); s += h.digest("hex").length }`.
    let init = vec![Stmt::While {
        condition: Expr::Bool(true),
        body: vec![
            let_h(2, create_hash("sha1")),
            Stmt::Expr(call(h(2), "update", vec![x()])),
            Stmt::Expr(Expr::LocalSet(
                1,
                Box::new(Expr::PropertyGet {
                    byte_end: 0,
                    object: Box::new(call(h(2), "digest", vec![s("hex")])),
                    property: "length".into(),
                    byte_offset: 0,
                }),
            )),
            Stmt::Break,
        ],
    }];
    assert_handle_free(&run_init(init));
}

#[test]
fn module_top_level_binding_keeps_the_handle() {
    // Could be exported or a script global: named without a LocalId.
    let init = vec![
        let_h(2, create_hash("sha1")),
        Stmt::Expr(call(h(2), "update", vec![x()])),
        Stmt::Expr(call(h(2), "digest", vec![s("hex")])),
    ];
    let before = dbg(&init);
    assert_eq!(dbg(&run_init(init)), before);
}

#[test]
fn module_init_nested_var_keeps_the_handle() {
    // A nested `var` (HIR: mutable) at module scope is still a script global.
    let mut decl = let_h(2, create_hash("sha1"));
    if let Stmt::Let { mutable, .. } = &mut decl {
        *mutable = true;
    }
    let init = vec![Stmt::If {
        condition: x(),
        then_branch: vec![decl, Stmt::Expr(call(h(2), "digest", vec![s("hex")]))],
        else_branch: None,
    }];
    let before = dbg(&init);
    assert_eq!(dbg(&run_init(init)), before);
}

fn closure(func_id: u32, params: Vec<Param>, body: Vec<Stmt>, captures: Vec<u32>) -> Expr {
    Expr::Closure {
        type_params: Vec::new(),
        byte_offset: 0,
        func_id,
        params,
        return_type: Type::Any,
        body,
        captures,
        mutable_captures: vec![],
        captures_this: false,
        captures_new_target: false,
        construct_only: false,
        is_strict: false,
        enclosing_class: None,
        is_arrow: false,
        is_async: false,
        is_generator: false,
    }
}

fn plain_let(id: u32, name: &str, mutable: bool, init: Expr) -> Stmt {
    Stmt::Let {
        lexical: false,
        byte_offset: 0,
        id,
        name: name.into(),
        ty: Type::Any,
        mutable,
        init: Some(init),
    }
}

fn wrapped_module() -> Module {
    let mut m = Module::new("m");
    m.imports.push(perry_hir::Import {
        source: "perry:cjs".into(),
        specifiers: vec![perry_hir::ImportSpecifier::Named {
            imported: "cache".into(),
            local: "__perry_cjs_cache".into(),
        }],
        module_kind: Default::default(),
        is_native: false,
        resolved_path: None,
        type_only: false,
        runtime_erased: false,
        is_dynamic: false,
        is_deferred: false,
        is_dynamic_target: false,
        is_deferred_require: false,
        is_adopted_require: false,
    });
    m
}

// The same preamble, crypto alias and signer in a flat module or factory.
// The loader is declared at 20, between the record (10) and resolver (30).
fn cjs_body(m: &mut Module, flat: bool) -> Vec<Stmt> {
    let require_param = Param {
        byte_offset: 0,
        id: 30,
        name: "specifier".into(),
        ty: Type::Any,
        default: None,
        decorators: vec![],
        is_rest: false,
        optional: false,
        arguments_object: None,
    };
    let signer_body = vec![
        plain_let(47, "hmac", true, Expr::Undefined),
        plain_let(
            47,
            "hmac",
            true,
            call(h(2), "createHmac", vec![s("sha256"), s("key")]),
        ),
        plain_let(
            48,
            "sig",
            true,
            Expr::Sequence(vec![
                call(h(47), "update", vec![s("thing")]),
                call(h(47), "digest", vec![s("base64")]),
            ]),
        ),
        Stmt::Return(Some(h(48)), 0),
    ];
    let at = |id, name: &str, offset, init| {
        let mut stmt = plain_let(id, name, false, init);
        if let Stmt::Let { byte_offset, .. } = &mut stmt {
            *byte_offset = offset;
        }
        stmt
    };
    let mut body = vec![at(3, "__cjs_module", 10, Expr::Null)];
    let callee = if flat {
        let mut loader = function(vec![], false);
        loader.id = 7;
        loader.name = "require".into();
        loader.params = vec![require_param];
        loader.byte_offset = 20;
        loader.is_exported = false;
        m.functions.push(loader);
        Expr::FuncRef(7)
    } else {
        let mut loader = closure(7, vec![require_param], vec![], vec![]);
        if let Expr::Closure { byte_offset, .. } = &mut loader {
            *byte_offset = 20;
        }
        body.push(at(8, "require", 20, loader));
        h(8)
    };
    body.extend([
        at(4, "__perry_cjs_resolve", 30, Expr::Null),
        plain_let(2, "crypto", true, Expr::Undefined),
        plain_let(
            2,
            "crypto",
            true,
            Expr::Call {
                byte_end: 0,
                callee: Box::new(callee),
                args: vec![s("crypto")],
                type_args: vec![],
                byte_offset: 0,
                callee_text: None,
            },
        ),
        plain_let(10, "sign", false, closure(9, vec![], signer_body, vec![2])),
    ]);
    body
}

fn flat_module() -> Module {
    let mut m = wrapped_module();
    m.init = cjs_body(&mut m, true);
    m
}

fn cjs_module(factory_name: &str, extra: Vec<Stmt>) -> Module {
    let mut m = wrapped_module();
    let mut body = cjs_body(&mut m, false);
    body.extend(extra);
    let factory = plain_let(1, factory_name, false, closure(5, vec![], body, vec![]));
    m.init = vec![plain_let(
        0,
        "_cjs",
        false,
        Expr::Call {
            callee: Box::new(closure(6, vec![], vec![factory], vec![])),
            args: vec![],
            type_args: vec![],
            byte_offset: 0,
            byte_end: 0,
            callee_text: None,
        },
    )];
    m
}

fn unchanged(mut m: Module) {
    let before = dbg(&m.init);
    run(&mut m);
    assert_eq!(dbg(&m.init), before);
}

#[test]
fn cjs_require_crypto_alias_with_hoisted_var_is_rewritten() {
    let mut m = cjs_module("__perry_cjs_factory", vec![]);
    run(&mut m);
    let out = dbg(&m.init);
    assert!(
        out.contains(CHAIN_INIT_HMAC) && out.contains(CHAIN_DIGEST),
        "{out}"
    );
    // The alias is still read (node throws on an undefined receiver) before
    // the arguments are evaluated.
    assert!(
        out.contains("Sequence([PropertyGet { object: LocalGet(2), property: \"createHmac\""),
        "{out}"
    );
    assert!(!out.contains("property: \"update\""), "{out}");
}

#[test]
fn cjs_alias_that_is_reassigned_keeps_the_handle() {
    let before = cjs_module(
        "__perry_cjs_factory",
        vec![Stmt::Expr(Expr::LocalSet(2, Box::new(Expr::Null)))],
    );
    unchanged(before);
}

#[test]
fn require_outside_the_cjs_wrapper_is_not_trusted() {
    // A user function named `require` proves nothing about what it returns.
    let before = cjs_module("user_factory", vec![]);
    unchanged(before);
}

#[test]
fn flat_cjs_uses_the_module_function() {
    let mut m = flat_module();
    run(&mut m);
    let out = dbg(&m.init);
    assert!(
        out.contains(CHAIN_INIT_HMAC) && out.contains(CHAIN_DIGEST),
        "{out}"
    );
}

#[test]
fn esm_require_closure_is_not_the_wrapper() {
    let mut m = Module::new("m");
    m.init = cjs_body(&mut m, false);
    unchanged(m);
}

#[test]
fn flat_cjs_body_function_can_replace_require() {
    let mut m = flat_module();
    // Only the last declaration survives, even with the same parameter name.
    m.functions[0].byte_offset = 40;
    unchanged(m);
}

#[test]
fn flat_cjs_var_require_is_not_the_wrapper() {
    let mut m = flat_module();
    m.init.push(plain_let(8, "require", true, Expr::FuncRef(7)));
    unchanged(m);
}

#[test]
fn flat_cjs_reassigned_alias_keeps_the_handle() {
    let mut m = flat_module();
    m.init
        .push(Stmt::Expr(Expr::LocalSet(2, Box::new(Expr::Null))));
    unchanged(m);
}

#[test]
fn flat_cjs_accepts_a_direct_preamble_closure() {
    let mut m = wrapped_module();
    m.init = cjs_body(&mut m, false);
    run(&mut m);
    assert!(dbg(&m.init).contains(CHAIN_INIT_HMAC));
}

#[test]
fn flat_cjs_requires_the_exact_function_id() {
    let mut m = flat_module();
    m.functions[0].id = 8;
    unchanged(m);
}
