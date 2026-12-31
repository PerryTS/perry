//! A `console.<m>(...)` call binds the runtime's console intrinsic only at a
//! site the whole-program facts prove reads the native member
//! (`ElisionFacts::native_member_calls`, keyed by the callee read's offset).
//! Any other site reads `console.<m>` and calls the value it holds: a store
//! the program makes through a value (a parameter, `globalThis[k]`, code run
//! by `new Function` or indirect eval) may have replaced the member.
//!
//! Each test compiles one module twice, the same HIR with and without the
//! site's proof, so the only input that differs is the proof.

use std::sync::Arc;

use perry_hir::types::Type;
use perry_hir::{Expr, Function, Module as HirModule, Stmt};

/// The callee read's offset of the one console call under test.
const SITE: u32 = 41;

fn compile(body: Vec<Stmt>, proven: &[u32]) -> String {
    compile_with_site(body, proven, "", 0)
}

fn compile_with_site(body: Vec<Stmt>, proven: &[u32], key: &str, flags: u16) -> String {
    let site = perry_hir::folded_call::Site::Callee(SITE);
    compile_at(body, proven, site, key, flags)
}

fn compile_at(
    body: Vec<Stmt>,
    proven: &[u32],
    site: perry_hir::folded_call::Site,
    key: &str,
    flags: u16,
) -> String {
    let mut hir = HirModule::new("console_site_facts");
    hir.functions.push(Function {
        byte_offset: 0,
        id: 0,
        name: "build".to_string(),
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
    });
    let elision = crate::ElisionFacts {
        method_sites: [((site, key.to_owned()), flags)].into(),
        native_member_calls: proven.iter().copied().collect(),
        namespace_pair_arms: true.into(),
        ..Default::default()
    };
    let opts = crate::CompileOptions {
        emit_ir_only: true,
        program_facts: crate::ProgramFactsView {
            elision: Arc::new(elision),
            ..Default::default()
        },
        ..Default::default()
    };
    let bytes = crate::compile_module(&hir, opts).expect("test module compiles");
    String::from_utf8(bytes).expect("LLVM IR is UTF-8")
}

fn console_callee(method: &str) -> Box<Expr> {
    Box::new(Expr::PropertyGet {
        byte_end: 0,
        object: Box::new(Expr::GlobalGet(0)),
        property: method.to_string(),
        byte_offset: SITE,
    })
}

fn console_call(method: &str) -> Vec<Stmt> {
    vec![Stmt::Expr(Expr::Call {
        byte_end: 0,
        callee: console_callee(method),
        args: vec![Expr::String("hello".to_string())],
        type_args: Vec::new(),
        byte_offset: SITE,
        callee_text: None,
    })]
}

fn console_spread_call(method: &str) -> Vec<Stmt> {
    vec![Stmt::Expr(Expr::CallSpread {
        byte_end: 0,
        callee: console_callee(method),
        args: vec![perry_hir::CallArg::Spread(Expr::Array(
            vec![Expr::String("hello".to_string())],
            None,
        ))],
        type_args: Vec::new(),
        byte_offset: SITE,
        callee_text: None,
    })]
}

/// The body of the function `build` lowers to.
fn build_body(ir: &str) -> &str {
    let at = ir
        .lines()
        .position(|l| l.starts_with("define ") && l.contains("build"))
        .expect("the build function is defined");
    let start = ir.lines().take(at).map(|l| l.len() + 1).sum::<usize>();
    let end = ir[start..].find("\n}\n").expect("function body ends") + start;
    &ir[start..end]
}

fn calls(body: &str, callee: &str) -> bool {
    body.lines()
        .any(|l| l.contains("call ") && l.contains(&format!("@{callee}(")))
}

#[test]
fn unproven_console_log_reads_the_member_and_calls_it() {
    let ir = compile(console_call("log"), &[]);
    let body = build_body(&ir);
    assert!(
        calls(body, "js_builtin_namespace_member"),
        "an unproven site reads console.log:\n{body}"
    );
    assert!(
        !body
            .lines()
            .any(|l| l.contains("call ") && l.contains("@js_console_log")),
        "an unproven site never binds the console intrinsic:\n{body}"
    );
}

#[test]
fn proven_console_log_binds_the_intrinsic() {
    let ir = compile(console_call("log"), &[SITE]);
    let body = build_body(&ir);
    assert!(
        body.lines()
            .any(|l| l.contains("call ") && l.contains("@js_console_log")),
        "a proven site binds the console intrinsic:\n{body}"
    );
    assert!(
        !calls(body, "js_builtin_namespace_member"),
        "a proven site reads no member:\n{body}"
    );
}

#[test]
fn a_proof_for_another_site_does_not_bind_the_intrinsic() {
    let ir = compile(console_call("log"), &[SITE + 1]);
    let body = build_body(&ir);
    assert!(
        !body
            .lines()
            .any(|l| l.contains("call ") && l.contains("@js_console_log")),
        "only the proven offset binds the intrinsic:\n{body}"
    );
}

#[test]
fn unproven_console_spread_call_is_the_real_call() {
    let unproven = compile(console_spread_call("log"), &[]);
    let body = build_body(&unproven);
    assert!(
        !calls(body, "js_console_log_spread"),
        "an unproven spread site never binds the console intrinsic:\n{body}"
    );
    let proven = compile(console_spread_call("log"), &[SITE]);
    assert!(
        calls(build_body(&proven), "js_console_log_spread"),
        "a proven spread site binds the console intrinsic:\n{}",
        build_body(&proven)
    );
}

#[test]
fn native_dispatch_namespace_selection_matches_the_shared_predicate() {
    for (namespace, method, fast, symbol) in [
        (
            "Math",
            "abs",
            Expr::MathAbs(Box::new(Expr::Number(-3.0))),
            "llvm.fabs.f64",
        ),
        (
            "Math",
            "round",
            Expr::MathRound(Box::new(Expr::Number(1.5))),
            "js_math_round",
        ),
        (
            "Number",
            "isInteger",
            Expr::NumberIsInteger(Box::new(Expr::Number(1.0))),
            "js_number_is_integer",
        ),
        (
            "Number",
            "isSafeInteger",
            Expr::NumberIsSafeInteger(Box::new(Expr::Number(1.0))),
            "js_number_is_safe_integer",
        ),
    ] {
        let generic = Expr::Call {
            callee: Box::new(Expr::PropertyGet {
                object: Box::new(Expr::PropertyGet {
                    object: Box::new(Expr::GlobalThisExpr),
                    property: namespace.into(),
                    byte_offset: 0,
                    byte_end: 0,
                }),
                property: method.into(),
                byte_offset: SITE,
                byte_end: 0,
            }),
            args: vec![Expr::Number(1.0)],
            type_args: vec![],
            byte_offset: SITE,
            byte_end: 0,
            callee_text: None,
        };
        let pair = Expr::Conditional {
            byte_offset: 0,
            condition: Box::new(Expr::NamespacePatched(namespace.into())),
            then_expr: Box::new(generic),
            else_expr: Box::new(fast),
        };
        for proven in [vec![], vec![SITE], vec![SITE + 1]] {
            let selected = perry_hir::namespace_pairs::intrinsic_selected(
                SITE,
                &proven.iter().copied().collect(),
            );
            let ir = compile(vec![Stmt::Expr(pair.clone())], &proven);
            let body = build_body(&ir);
            assert_eq!(
                calls(body, symbol),
                selected,
                "{namespace}.{method}: {body}"
            );
            assert_eq!(
                calls(body, "js_builtin_namespace_member"),
                !selected,
                "{body}"
            );
            if selected {
                assert!(
                    !body
                        .lines()
                        .any(|l| l.contains("call ") && l.contains("js_native_call_method")),
                    "{body}"
                );
            }
        }
    }
}

fn member_call(object: Expr, method: &str, args: Vec<Expr>) -> Vec<Stmt> {
    vec![Stmt::Expr(Expr::Call {
        callee: Box::new(Expr::PropertyGet {
            object: Box::new(object),
            property: method.into(),
            byte_offset: SITE,
            byte_end: SITE + 10,
        }),
        args,
        type_args: vec![],
        byte_offset: SITE,
        byte_end: SITE + 10,
        callee_text: None,
    })]
}

#[test]
fn native_dispatch_string_identity_still_uses_a_checked_entry() {
    let ir = compile(
        member_call(
            Expr::String("abc".into()),
            "charAt",
            vec![Expr::Number(0.0)],
        ),
        &[SITE],
    );
    let body = build_body(&ir);
    assert!(
        body.contains("@js_string_m_charAt1("),
        "checked slow arm must remain visible: {body}"
    );
}

#[test]
fn native_dispatch_collection_identity_does_not_remove_receiver_guards() {
    for (object, method, args) in [
        (
            Expr::Array(vec![Expr::Number(1.0)], None),
            "fill",
            vec![Expr::Number(3.0)],
        ),
        (Expr::MapNew, "clear", vec![]),
    ] {
        let ir = compile(member_call(object, method, args), &[SITE]);
        let body = build_body(&ir);
        assert!(
            body.contains("ownoverride.own"),
            "NativeMember alone must not remove the own-method fallback: {body}"
        );
    }
}

#[test]
fn native_dispatch_named_now_is_not_the_receiverless_perf_intrinsic() {
    let ir = compile(
        member_call(
            Expr::PropertyGet {
                object: Box::new(Expr::GlobalGet(0)),
                property: "performance".into(),
                byte_offset: 0,
                byte_end: 0,
            },
            "now",
            vec![],
        ),
        &[],
    );
    let body = build_body(&ir);
    assert!(
        !calls(body, "js_performance_now"),
        "ordinary member call cannot borrow the NativeMethodCall certificate: {body}"
    );
}

#[test]
fn native_dispatch_certificate_selects_direct_entries() {
    use perry_hir::folded_call::{SITE_DIRECT_MAP, SITE_DIRECT_STRING, SITE_MAP};
    let string = compile_with_site(
        member_call(Expr::String("abc".into()), "trim", vec![]),
        &[SITE],
        "trim",
        SITE_DIRECT_STRING,
    );
    assert!(
        calls(build_body(&string), "js_string_b_trim0"),
        "{}",
        build_body(&string)
    );
    let map = Expr::PropertyGet {
        object: Box::new(Expr::GlobalGet(0)),
        property: "table".into(),
        byte_offset: 0,
        byte_end: 0,
    };
    let ir = compile_with_site(
        member_call(map, "clear", vec![]),
        &[SITE],
        "clear",
        SITE_MAP | SITE_DIRECT_MAP,
    );
    assert!(
        calls(build_body(&ir), "js_map_clear"),
        "{}",
        build_body(&ir)
    );
    assert!(!build_body(&ir).contains("ownoverride.own"));
    // A receiver of any shape (here a binding read, not a field): the
    // certificate is the receiver's values, so the kind-typed entry.
    let ir = compile_with_site(
        member_call(Expr::GlobalGet(0), "get", vec![Expr::Number(1.0)]),
        &[SITE],
        "get",
        SITE_MAP | SITE_DIRECT_MAP,
    );
    let body = build_body(&ir);
    assert!(calls(body, "js_map_get__Map"), "{body}");
    assert!(!calls(body, "js_bm_get1"), "{body}");
    for (key, entry) in [("has", "js_map_has__Map"), ("delete", "js_map_delete__Map")] {
        let ir = compile_with_site(
            member_call(Expr::GlobalGet(0), key, vec![Expr::Number(1.0)]),
            &[SITE],
            key,
            SITE_MAP | SITE_DIRECT_MAP,
        );
        let body = build_body(&ir);
        assert!(calls(body, entry), "{key}: {body}");
        assert!(!calls(body, "js_bm_lookup"), "{key}: {body}");
    }
}

type MapCall = fn(Box<Expr>, Box<Expr>) -> Expr;

/// `m.get(k)` on a local annotated `Map<K, V>` is a folded node. Where the
/// facts prove every value of the local a realm-born Map with the built-in
/// member, it is the kind-typed entry alone, as without the annotation. A
/// proof of the values only, or of a receiver that may be nullish, keeps the
/// guard.
#[test]
fn a_folded_map_call_with_a_proven_member_is_the_kind_typed_entry() {
    use perry_hir::folded_call::{SITE_MAP, SITE_MAP_MEMBER_OR_NULLISH, Site};
    const M: u32 = 1;
    let map = || Box::new(Expr::LocalGet(M));
    let key = || Box::new(Expr::Number(1.0));
    let nodes: [(&str, &str, MapCall); 4] = [
        ("get", "js_map_get__Map", |map, key| Expr::MapGet {
            map,
            key,
        }),
        ("has", "js_map_has__Map", |map, key| Expr::MapHas {
            map,
            key,
        }),
        ("delete", "js_map_delete__Map", |map, key| Expr::MapDelete {
            map,
            key,
        }),
        ("set", "js_map_set__Map", |map, key| Expr::MapSet {
            map,
            key,
            value: Box::new(Expr::Number(2.0)),
        }),
    ];
    for (method, entry, node) in nodes {
        let compile = |flags| {
            let body = vec![
                Stmt::Let {
                    lexical: false,
                    byte_offset: 0,
                    id: M,
                    name: "m".into(),
                    ty: Type::Generic {
                        base: "Map".into(),
                        type_args: vec![Type::Number, Type::Number],
                    },
                    mutable: false,
                    init: Some(Expr::GlobalGet(0)),
                },
                Stmt::Expr(node(map(), key())),
            ];
            compile_at(body, &[], Site::Local(M), method, flags)
        };
        let ir = compile(SITE_MAP | SITE_MAP_MEMBER_OR_NULLISH);
        let body = build_body(&ir);
        assert!(calls(body, entry), "{method}: {body}");
        for guard in ["ownoverride", "collection_recv", "collbrand"] {
            assert!(!body.contains(guard), "{method} keeps {guard}: {body}");
        }
        for flags in [0, SITE_MAP, SITE_MAP_MEMBER_OR_NULLISH] {
            let ir = compile(flags);
            let body = build_body(&ir);
            assert!(!calls(body, entry), "{method} {flags}: {body}");
            assert!(body.contains("ownoverride"), "{method} {flags}: {body}");
        }
    }
}

/// `m.set(k, m.get(k))` looks its entry up once (`map_entry_fusion`). A
/// proven receiver does not split the pair.
#[test]
fn a_proven_get_then_set_pair_keeps_its_one_lookup() {
    use perry_hir::folded_call::{SITE_MAP, SITE_MAP_MEMBER_OR_NULLISH, Site};
    const M: u32 = 1;
    let key = || Box::new(Expr::Number(1.0));
    let set = Expr::MapSet {
        map: Box::new(Expr::LocalGet(M)),
        key: key(),
        value: Box::new(Expr::MapGet {
            map: Box::new(Expr::LocalGet(M)),
            key: key(),
        }),
    };
    for method in ["get", "set"] {
        let body = vec![
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: M,
                name: "m".into(),
                ty: Type::Any,
                mutable: false,
                init: Some(Expr::GlobalGet(0)),
            },
            Stmt::Expr(set.clone()),
        ];
        let flags = SITE_MAP | SITE_MAP_MEMBER_OR_NULLISH;
        let ir = compile_at(body, &[], Site::Local(M), method, flags);
        let body = build_body(&ir);
        assert!(calls(body, "js_map_get_entry"), "{method}: {body}");
        assert!(!calls(body, "js_map_set__Map"), "{method}: {body}");
    }
}

/// MAPMIXED R-KIND-ARM: a site whose heap receivers of a non-ordinary cell
/// kind are realm-born Maps (`SITE_DIRECT_MAP_ARM`) calls the kind-typed
/// entry on that edge of the kind test; the primitive edge keeps the builtin
/// call and an ordinary object the probe. Without the bit: no typed entry.
#[test]
fn a_map_arm_takes_the_kind_typed_entry_on_its_kind_edge() {
    use perry_hir::folded_call::SITE_DIRECT_MAP_ARM;
    let recv = || Expr::PropertyGet {
        object: Box::new(Expr::GlobalGet(0)),
        property: "table".into(),
        byte_offset: 0,
        byte_end: 0,
    };
    let ir = compile_with_site(
        member_call(recv(), "get", vec![Expr::Number(1.0)]),
        &[],
        "get",
        SITE_DIRECT_MAP_ARM,
    );
    let body = build_body(&ir);
    assert!(calls(body, "js_map_get__Map"), "{body}");
    assert!(body.contains("msite.map_arm"), "{body}");
    assert!(calls(body, "js_bm_get1"), "{body}");
    let ir = compile_with_site(
        member_call(recv(), "get", vec![Expr::Number(1.0)]),
        &[],
        "get",
        0,
    );
    assert!(
        !calls(build_body(&ir), "js_map_get__Map"),
        "{}",
        build_body(&ir)
    );
}

/// No by-name entry of any kind in `body`.
fn assert_no_by_name(body: &str, what: &str) {
    for entry in ["js_native_call_method", "js_method_call_s", "js_bm_"] {
        assert!(!body.contains(entry), "{what} calls {entry}: {body}");
    }
}

/// `lower_array_method::has_direct_form` promises a call with no by-name
/// entry at every arity it admits.
#[test]
fn every_direct_array_form_lowers_without_a_by_name_call() {
    use perry_hir::folded_call::{SITE_ARRAY_MEMBER, SITE_ARRAY_MEMBER_OR_NULLISH};
    for key in [
        "pop",
        "shift",
        "entries",
        "keys",
        "values",
        "concat",
        "reverse",
        "join",
        "flat",
        "sort",
        "at",
        "toReversed",
        "toSorted",
        "some",
        "every",
        "find",
        "findIndex",
        "findLast",
        "findLastIndex",
        "map",
        "filter",
        "forEach",
        "flatMap",
        "reduce",
        "reduceRight",
        "includes",
        "indexOf",
        "lastIndexOf",
        "slice",
        "with",
        "fill",
        "copyWithin",
        "push",
        "toSpliced",
        "unshift",
        "splice",
    ] {
        for argc in 0..5 {
            if !crate::lower_array_method::has_direct_form(key, argc) {
                continue;
            }
            let args = || (0..argc).map(|i| Expr::Number(i as f64)).collect();
            for flags in [
                SITE_ARRAY_MEMBER | SITE_ARRAY_MEMBER_OR_NULLISH,
                SITE_ARRAY_MEMBER_OR_NULLISH,
            ] {
                let ir = compile_with_site(
                    member_call(Expr::GlobalGet(0), key, args()),
                    &[SITE],
                    key,
                    flags,
                );
                let body = build_body(&ir);
                assert_no_by_name(body, &format!("{key}/{argc}"));
                let tested = body.contains("wpf.get.nullish");
                assert_eq!(
                    tested,
                    flags & SITE_ARRAY_MEMBER == 0,
                    "{key}/{argc}: {body}"
                );
            }
        }
    }
    let ir = compile_with_site(
        member_call(
            Expr::GlobalGet(0),
            "push",
            vec![Expr::Number(1.0), Expr::Number(2.0)],
        ),
        &[SITE],
        "push",
        SITE_ARRAY_MEMBER,
    );
    assert!(calls(build_body(&ir), "js_array_push_variadic"));
}

/// A lone spread is pushed from its operand; any other list is built first.
#[test]
fn a_proven_push_of_a_lone_spread_builds_no_list() {
    use perry_hir::CallArg;
    use perry_hir::folded_call::SITE_ARRAY_MEMBER;
    let compile_push = |args| {
        let call = Expr::CallSpread {
            callee: Box::new(Expr::PropertyGet {
                object: Box::new(Expr::GlobalGet(0)),
                property: "push".into(),
                byte_offset: SITE,
                byte_end: SITE + 10,
            }),
            args,
            type_args: vec![],
            byte_offset: SITE,
            byte_end: SITE + 10,
            callee_text: None,
        };
        compile_with_site(vec![Stmt::Expr(call)], &[SITE], "push", SITE_ARRAY_MEMBER)
    };
    let spread = || CallArg::Spread(Expr::Array(vec![Expr::Number(1.0)], None));
    let lone = compile_push(vec![spread()]);
    assert!(calls(build_body(&lone), "js_array_push_spread"), "{lone}");
    assert!(!calls(build_body(&lone), "js_array_push_list"), "{lone}");
    let two = compile_push(vec![spread(), CallArg::Expr(Expr::Number(2.0))]);
    assert!(calls(build_body(&two), "js_array_push_list"), "{two}");
}

/// The static Array type is no proof of the member: an own `push` or a
/// relinked prototype answers the call.
#[test]
fn an_unproven_array_push_is_by_name() {
    for argc in 0..4 {
        let args = (0..argc).map(|i| Expr::Number(i as f64)).collect();
        let array = Expr::Array(vec![Expr::Number(1.0)], None);
        let ir = compile_with_site(member_call(array, "push", args), &[SITE], "push", 0);
        let body = build_body(&ir);
        for entry in ["js_array_push_variadic", "js_array_push_f64_spec"] {
            assert!(!calls(body, entry), "push/{argc}: {body}");
        }
    }
}

#[test]
fn a_proven_string_or_set_member_has_no_other_arm() {
    use perry_hir::folded_call::{SITE_SET_MEMBER_OR_NULLISH, SITE_STRING_MEMBER_OR_NULLISH};
    for (key, flags, entry) in [
        ("startsWith", SITE_STRING_MEMBER_OR_NULLISH, "js_string_"),
        ("has", SITE_SET_MEMBER_OR_NULLISH, "js_set_has"),
    ] {
        // A receiver of no static type (a namespace object takes its own path).
        let receiver = Expr::PropertyGet {
            object: Box::new(Expr::GlobalGet(0)),
            property: "holder".into(),
            byte_offset: 0,
            byte_end: 0,
        };
        let ir = compile_with_site(
            member_call(receiver, key, vec![Expr::DateNow]),
            &[SITE],
            key,
            flags,
        );
        let body = build_body(&ir);
        assert!(body.contains(entry), "{key}: {body}");
        assert_no_by_name(body, key);
        // The member read throws before the argument is evaluated: that is on
        // the edge of an object receiver.
        assert!(body.contains(".nullish."), "{key}: {body}");
        let label = body
            .lines()
            .find(|l| l.contains(".obj.") && l.ends_with(':'))
            .expect("the receiver is tested");
        let test = body.find(label).expect("a line of the body");
        let arg = body
            .find("@js_date_now")
            .expect("the argument is evaluated");
        assert!(test < arg, "{key}: {body}");
    }
}

/// Every method and arity `member_call::typed_array_entry` admits calls its
/// runtime entry and nothing by name; one argument more than the method takes
/// and a site without the fact are by name.
#[test]
fn a_proven_typed_array_member_calls_its_entry() {
    use perry_hir::folded_call::{SITE_TYPED_ARRAY, SITE_TYPED_ARRAY_MEMBER_OR_NULLISH};
    let lower = |key: &str, argc: usize, flags: u16| {
        let receiver = Expr::PropertyGet {
            object: Box::new(Expr::GlobalGet(0)),
            property: "holder".into(),
            byte_offset: 0,
            byte_end: 0,
        };
        let args = (0..argc).map(|_| Expr::DateNow).collect();
        let ir = compile_with_site(member_call(receiver, key, args), &[SITE], key, flags);
        build_body(&ir).to_string()
    };
    for (key, most, entry) in [
        ("set", 2, "js_typed_array_set_from"),
        ("subarray", 2, "js_typed_array_subarray"),
        ("slice", 2, "js_typed_array_slice_value"),
        ("fill", 3, "js_typed_array_fill"),
        ("copyWithin", 3, "js_typed_array_copy_within"),
        ("sort", 1, "js_typed_array_sort_"),
    ] {
        for argc in 0..=most {
            let nullish = lower(key, argc, SITE_TYPED_ARRAY_MEMBER_OR_NULLISH);
            assert!(nullish.contains(entry), "{key}/{argc}: {nullish}");
            assert_no_by_name(&nullish, key);
            assert!(nullish.contains(".nullish."), "{key}/{argc}: {nullish}");
            let exact = lower(
                key,
                argc,
                SITE_TYPED_ARRAY | SITE_TYPED_ARRAY_MEMBER_OR_NULLISH,
            );
            assert!(exact.contains(entry), "{key}/{argc}: {exact}");
            assert_no_by_name(&exact, key);
            assert!(!exact.contains(".nullish."), "{key}/{argc}: {exact}");
        }
        let past = lower(key, most + 1, SITE_TYPED_ARRAY_MEMBER_OR_NULLISH);
        assert!(!past.contains(entry), "{key}: {past}");
        assert!(!lower(key, 1, 0).contains(entry), "{key}");
    }
}
