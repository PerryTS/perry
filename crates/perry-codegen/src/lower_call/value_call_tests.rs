//! The method-site call floor (CALLFLOOR2): a keyed call on an Array reads
//! the element through the indexed read's dense-prefix arm and calls a plain
//! body at the site; a coloured key's slot word goes to the closure test with
//! no hole compare. Every other value keeps the complete call.

use crate::{compile_module, CompileOptions};
use perry_hir::types::Type;
use perry_hir::{CallArg, Expr, Module, Stmt};

fn let_any(id: u32, name: &str, init: Expr) -> Stmt {
    Stmt::Let {
        lexical: false,
        byte_offset: 0,
        id,
        name: name.into(),
        ty: Type::Any,
        mutable: false,
        init: Some(init),
    }
}

fn call(callee: Expr, text: &str) -> Stmt {
    Stmt::Expr(Expr::Call {
        byte_end: 0,
        callee: Box::new(callee),
        args: vec![Expr::Number(1.0)],
        type_args: Vec::new(),
        byte_offset: 0,
        callee_text: Some(text.into()),
    })
}

fn ir(module: &Module) -> String {
    String::from_utf8(
        compile_module(
            module,
            CompileOptions {
                emit_ir_only: true,
                ..Default::default()
            },
        )
        .unwrap(),
    )
    .unwrap()
}

#[test]
fn keyed_call_reads_an_array_element_through_the_dense_prefix() {
    let mut m = Module::new("keyed_element.ts");
    m.init.push(let_any(1, "fs", Expr::GlobalGet(100)));
    m.init.push(let_any(2, "i", Expr::GlobalGet(101)));
    m.init.push(call(
        Expr::IndexGet {
            element_offset: 0,
            byte_offset: 0,
            byte_end: 0,
            object: Box::new(Expr::LocalGet(1)),
            index: Box::new(Expr::LocalGet(2)),
        },
        "fs[i]",
    ));
    let ir = ir(&m);
    // the element arm: band, guard word, `idx <u P`, the element load.
    assert!(ir.contains("aprefix.deref"), "{ir}");
    assert!(ir.contains("aprefix.prefix"), "{ir}");
    assert!(ir.contains("aprefix.hit"), "{ir}");
    // its value joins the probe's answer ahead of the one function-value
    // call (`this` = the receiver), the plain body called at the site.
    assert!(ir.contains("ksite.value"), "{ir}");
    assert!(ir.contains("call double @perry_probe_get_keyed("), "{ir}");
    assert!(ir.contains("ccall.plain"), "{ir}");
    // the complete call (the dispatcher, naming the callee) on the cold edge.
    assert!(ir.contains("@js_native_call_method_value_text("), "{ir}");
}

#[test]
fn a_keyed_spread_call_names_its_callee() {
    let mut m = Module::new("keyed_spread.ts");
    for (id, name) in [(1, "o"), (2, "k"), (3, "a")] {
        m.init.push(let_any(id, name, Expr::GlobalGet(100 + id)));
    }
    m.init.push(Stmt::Expr(Expr::CallSpread {
        byte_offset: 0,
        byte_end: 0,
        callee: Box::new(Expr::IndexGet {
            element_offset: 0,
            byte_offset: 0,
            byte_end: 0,
            object: Box::new(Expr::LocalGet(1)),
            index: Box::new(Expr::LocalGet(2)),
        }),
        args: vec![CallArg::Spread(Expr::LocalGet(3))],
        type_args: Vec::new(),
        callee_text: Some("o[k]".into()),
    }));
    let ir = ir(&m);
    assert!(
        ir.contains("@js_native_call_method_value_apply_text("),
        "{ir}"
    );
}

#[test]
fn a_hole_fails_the_function_value_band() {
    // The method site's colour arm hands a slot's word to the closure test
    // with no hole compare: TAG_HOLE must fail that test's first compare.
    assert!(crate::expr::layout_read::hole_fails_closure_band());
    use crate::expr::receiver_range::{RECEIVER_BIAS, RECEIVER_SPAN};
    assert!(crate::nanbox::TAG_HOLE.wrapping_sub(RECEIVER_BIAS) >= RECEIVER_SPAN);
}
