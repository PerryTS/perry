//! `receiver.toString(arg)` reads the method off its receiver before the
//! argument runs: a nullish receiver throws first (ECMA-262 13.3.6.1).

use perry_hir::{Expr, Stmt};

use crate::temp_root_coverage::main_ir_for;

const V: u32 = 1;
const TEST: &str = "\ntostring.throw_nullish";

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
fn an_argument_that_can_run_code_waits_for_the_receiver_test() {
    let getter = Expr::PropertyGet {
        byte_end: 0,
        object: Box::new(Expr::LocalGet(V)),
        property: "radix".to_string(),
        byte_offset: 0,
    };
    let ir = to_string(getter);
    assert!(ir.contains(TEST), "{ir}");
    assert!(ir.contains("js_throw_type_error_property_access"), "{ir}");
}

/// The runtime entry tests the receiver itself; a literal needs no order.
#[test]
fn a_literal_argument_needs_no_receiver_test() {
    for arg in [Expr::Integer(16), Expr::String("hex".to_string())] {
        let ir = to_string(arg);
        assert!(!ir.contains(TEST), "{ir}");
    }
}
