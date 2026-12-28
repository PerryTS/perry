//! #11910: `recv.m(args)` reads `recv.m` before arguments that can run code.
//!
//! A call whose arguments are order-free keeps the fused method site (no
//! lookup half, no `js_method_lookup`); a call with an effectful
//! argument emits the lookup half, and the read happens before the argument's
//! call. `recv.m?.(args)` is one split site whose lookup value its guard
//! tests, so `recv.m` is read once.

use crate::compile_module;
use perry_hir::types::Type;
use perry_hir::{CallArg, CompareOp, Expr, Function, Module, ModuleInitKind, Param, Stmt};

const RECV: u32 = 1;
const G: u32 = 2;
const LOOKUP: &str = "call double @js_method_lookup(";
const CALL_SPLIT: &str = "call double @js_method_call_split(";

fn param(id: u32, name: &str) -> Param {
    Param {
        byte_offset: 0,
        id,
        name: name.to_string(),
        ty: Type::Any,
        default: None,
        decorators: Vec::new(),
        is_rest: false,
        optional: false,
        arguments_object: None,
    }
}

fn method_call(recv: Expr, args: Vec<Expr>) -> Expr {
    Expr::Call {
        byte_end: 0,
        callee: Box::new(Expr::PropertyGet {
            byte_end: 0,
            object: Box::new(recv),
            property: "m".to_string(),
            byte_offset: 0,
        }),
        args,
        type_args: Vec::new(),
        byte_offset: 0,
        callee_text: None,
    }
}

fn effectful_arg() -> Expr {
    Expr::Call {
        byte_end: 0,
        callee: Box::new(Expr::LocalGet(G)),
        args: Vec::new(),
        type_args: Vec::new(),
        byte_offset: 0,
        callee_text: None,
    }
}

/// `function f(o, g) { return <body>; }` in an otherwise empty module.
fn module_with(body: Expr) -> Module {
    let mut m = Module::new("method_order.ts");
    m.functions.push(Function {
        byte_offset: 0,
        id: 50,
        name: "f".to_string(),
        type_params: Vec::new(),
        params: vec![param(RECV, "o"), param(G, "g")],
        return_type: Type::Any,
        body: vec![Stmt::Return(Some(body), 0)],
        is_async: false,
        is_generator: false,
        is_exported: true,
        captures: Vec::new(),
        decorators: Vec::new(),
        was_plain_async: false,
        was_unrolled: false,
        construct_only: false,
        is_strict: true,
    });
    m.init_kind = ModuleInitKind::Eager;
    m
}

fn ir_for(m: Module) -> String {
    String::from_utf8(
        compile_module(&m, crate::temp_root_coverage::entry_opts()).expect("module compiles"),
    )
    .expect("LLVM IR is UTF-8")
}

/// The body of `@perry_fn_..._f`.
fn f_body(ir: &str) -> &str {
    let start = ir
        .match_indices("define ")
        .map(|(i, _)| i)
        .find(|&i| ir[i..].lines().next().is_some_and(|l| l.contains("__f(")))
        .expect("f is defined");
    let rest = &ir[start..];
    &rest[..rest.find("\n}\n").expect("f ends")]
}

#[test]
fn an_order_free_argument_keeps_the_fused_site() {
    let ir = ir_for(module_with(method_call(
        Expr::LocalGet(RECV),
        vec![Expr::Number(1.0), Expr::LocalGet(G)],
    )));
    let f = f_body(&ir);
    assert!(
        f.contains("call double @js_method_call_slow("),
        "the site is emitted:\n{f}"
    );
    assert!(
        !f.contains(LOOKUP),
        "no lookup half for order-free arguments:\n{f}"
    );
    assert!(
        !f.contains(CALL_SPLIT),
        "no split call half for order-free arguments:\n{f}"
    );
}

#[test]
fn an_effectful_argument_runs_after_the_lookup() {
    let ir = ir_for(module_with(method_call(
        Expr::LocalGet(RECV),
        vec![effectful_arg()],
    )));
    let f = f_body(&ir);
    let lookup = f
        .find(LOOKUP)
        .expect("the lookup runs before the arguments");
    let arg_call = f
        .find("call double @js_native_call_value(")
        .or_else(|| f.find("@js_closure_call0("))
        .expect("the argument's call is emitted");
    assert!(lookup < arg_call, "the read precedes the argument:\n{f}");
    let call = f
        .find(CALL_SPLIT)
        .expect("a read value or a by-name answer is called after the arguments");
    assert!(arg_call < call, "the call follows the argument:\n{f}");
}

#[test]
fn an_optional_call_reads_the_method_once() {
    // `o.m?.(1)` as the optional-chain lowering builds it.
    let guard = Expr::Compare {
        byte_offset: 0,
        op: CompareOp::LooseEq,
        left: Box::new(Expr::PropertyGet {
            byte_end: 0,
            object: Box::new(Expr::LocalGet(RECV)),
            property: "m".to_string(),
            byte_offset: 0,
        }),
        right: Box::new(Expr::Null),
    };
    let ir = ir_for(module_with(Expr::Conditional {
        byte_offset: 0,
        condition: Box::new(guard),
        then_expr: Box::new(Expr::Undefined),
        else_expr: Box::new(method_call(Expr::LocalGet(RECV), vec![Expr::Number(1.0)])),
    }));
    let f = f_body(&ir);
    assert_eq!(f.matches(LOOKUP).count(), 1, "one split site:\n{f}");
    assert!(
        f.contains("optcall.short"),
        "the guard tests the lookup value:\n{f}"
    );
    // The guard's own read sits only on the by-name path (`msite.opt_named`),
    // after the lookup.
    let named = f.find("msite.opt_named").expect("by-name guard block");
    assert!(f.find(LOOKUP).unwrap() < named, "lookup first:\n{f}");
}

/// `callee == null ? undefined : call`, the optional-chain lowering of
/// `callee?.(args)`.
fn optional(callee: Expr, call: Expr) -> Module {
    module_with(Expr::Conditional {
        byte_offset: 0,
        condition: Box::new(Expr::Compare {
            byte_offset: 0,
            op: CompareOp::LooseEq,
            left: Box::new(callee),
            right: Box::new(Expr::Null),
        }),
        then_expr: Box::new(Expr::Undefined),
        else_expr: Box::new(call),
    })
}

/// A computed key and a spread list have no method site: the value the guard
/// read is the one called, so no second read follows the arguments.
#[test]
fn an_optional_keyed_or_spread_call_calls_the_value_its_guard_read() {
    let keyed = || Expr::IndexGet {
        object: Box::new(Expr::LocalGet(RECV)),
        index: Box::new(Expr::LocalGet(G)),
        byte_offset: 0,
        byte_end: 0,
        element_offset: 0,
    };
    let named = || Expr::PropertyGet {
        byte_end: 0,
        object: Box::new(Expr::LocalGet(RECV)),
        property: "m".to_string(),
        byte_offset: 0,
    };
    let call = Expr::Call {
        byte_end: 0,
        callee: Box::new(keyed()),
        args: vec![effectful_arg()],
        type_args: Vec::new(),
        byte_offset: 0,
        callee_text: None,
    };
    let spread = |callee| Expr::CallSpread {
        byte_end: 0,
        callee: Box::new(callee),
        args: vec![CallArg::Spread(Expr::LocalGet(G))],
        type_args: Vec::new(),
        byte_offset: 0,
        callee_text: None,
    };
    for (module, entry) in [
        (optional(keyed(), call), "js_method_call_value("),
        (
            optional(keyed(), spread(keyed())),
            "js_method_call_value_apply(",
        ),
        (
            optional(named(), spread(named())),
            "js_method_call_value_apply(",
        ),
    ] {
        let ir = ir_for(module);
        let f = f_body(&ir);
        let short = f.find("optread.short").expect("the guard tests the read");
        let value_call = f.find(entry).unwrap_or_else(|| panic!("{entry}:\n{f}"));
        assert!(short < value_call, "{f}");
        for second in ["js_method_prepare(", "js_native_call_method", LOOKUP] {
            assert!(!f.contains(second), "a second read ({second}):\n{f}");
        }
    }
}

/// `function f(o, xs: number[]) { return o.m(...spread); }`.
fn spread_module(spread: Expr) -> Module {
    let mut m = module_with(Expr::CallSpread {
        byte_end: 0,
        callee: Box::new(Expr::PropertyGet {
            byte_end: 0,
            object: Box::new(Expr::LocalGet(RECV)),
            property: "m".to_string(),
            byte_offset: 0,
        }),
        args: vec![CallArg::Spread(spread)],
        type_args: Vec::new(),
        byte_offset: 0,
        callee_text: None,
    });
    m.functions[0].params[1].ty = Type::Array(Box::new(Type::Number));
    m
}

fn method_read(f: &str) -> Option<usize> {
    ["call double @js_method_prepare(", LOOKUP]
        .iter()
        .filter_map(|needle| f.find(needle))
        .min()
}

#[test]
fn a_spread_array_local_is_copied_after_the_method_read() {
    // #17139: a getter on `o.m` can write the array through an alias.
    let f = ir_for(spread_module(Expr::LocalGet(G)));
    let f = f_body(&f);
    let read = method_read(f).unwrap_or_else(|| panic!("the method is read first:\n{f}"));
    let copy = ["@js_array_spread_append(", "@js_array_like_to_array("]
        .iter()
        .filter_map(|needle| f.find(needle))
        .min()
        .unwrap_or_else(|| panic!("the spread is copied:\n{f}"));
    assert!(read < copy, "the read precedes the copy:\n{f}");
}

#[test]
fn a_spread_array_literal_keeps_the_by_name_call() {
    let f = ir_for(spread_module(Expr::Array(vec![Expr::Number(1.0)], None)));
    let f = f_body(&f);
    assert!(
        method_read(f).is_none(),
        "a fresh literal has no alias:\n{f}"
    );
}

/// A proven array element is a property reference: its spread call reads it
/// through the method lookup, which passes the array as `this`, and names the
/// callee when the value is not callable.
#[test]
fn a_spread_call_of_an_array_element_keeps_the_array_as_this() {
    let mut m = spread_module(Expr::Array(vec![Expr::Number(1.0)], None));
    let Some(Stmt::Return(
        Some(Expr::CallSpread {
            callee,
            callee_text,
            ..
        }),
        _,
    )) = m.functions[0].body.last_mut()
    else {
        panic!("the function returns the call");
    };
    **callee = Expr::IndexGet {
        object: Box::new(Expr::LocalGet(G)),
        index: Box::new(Expr::Integer(0)),
        byte_offset: 0,
        byte_end: 0,
        element_offset: 0,
    };
    *callee_text = Some("g[0]".into());
    let f = ir_for(m);
    let f = f_body(&f);
    assert!(f.contains("call double @js_method_prepare("), "{f}");
    assert!(
        f.contains("call double @js_method_call_value_apply_text("),
        "{f}"
    );
    assert!(!f.contains("@js_closure_call_apply_with_spread"), "{f}");
}
