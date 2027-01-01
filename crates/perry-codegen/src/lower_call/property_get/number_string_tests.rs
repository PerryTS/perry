//! `receiver.toString(arg)` reads the method off its receiver before the
//! argument runs: a nullish receiver throws first (ECMA-262 13.3.6.1).

use perry_hir::{Expr, Stmt};

use crate::temp_root_coverage::main_ir_for;

const V: u32 = 1;
const READ: &str = "@js_method_lookup(ptr %";

fn to_string(arg: Expr) -> String {
    let value = Stmt::Let {
        lexical: true,
        byte_offset: 0,
        id: V,
        name: "v".to_string(),
        ty: perry_hir::types::Type::Any,
        mutable: false,
        init: Some(Expr::PropertyGet {
            byte_end: 0,
            object: Box::new(Expr::GlobalGet(0)),
            property: "v".to_string(),
            byte_offset: 0,
        }),
    };
    let call = Expr::Call {
        byte_end: 0,
        callee: Box::new(Expr::PropertyGet {
            byte_end: 0,
            object: Box::new(Expr::LocalGet(V)),
            property: "toString".to_string(),
            byte_offset: 0,
        }),
        args: vec![arg],
        type_args: Vec::new(),
        byte_offset: 0,
        callee_text: None,
    };
    main_ir_for("to_string_receiver", vec![value, Stmt::Expr(call)])
}

#[test]
fn an_argument_that_can_run_code_waits_for_the_read() {
    let getter = Expr::PropertyGet {
        byte_end: 0,
        object: Box::new(Expr::LocalGet(V)),
        property: "radix".to_string(),
        byte_offset: 0,
    };
    let ir = to_string(getter);
    let at = |text: &str| ir.rfind(text).unwrap_or_else(|| panic!("no {text}:\n{ir}"));
    assert!(at(READ) < at("@js_object_get_field_value(i64 %"), "{ir}");
    assert!(at(READ) < at("@js_builtin_to_string_arg(double %"), "{ir}");
}

/// The runtime entry tests the receiver itself; a literal needs no order.
#[test]
fn a_literal_argument_needs_no_read_before_it() {
    for arg in [Expr::Integer(16), Expr::String("hex".to_string())] {
        let ir = to_string(arg);
        assert!(!ir.contains(READ), "{ir}");
    }
}
