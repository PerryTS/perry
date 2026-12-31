//! `decoder.decode(ta.subarray(..))` is one call for a receiver typed as a
//! typed array, with the receiver tested before the arguments run.

use perry_hir::types::Type;
use perry_hir::{Expr, Module, Stmt};

fn ir_of(receiver: Type, args: Vec<Expr>) -> String {
    let mut m = Module::new("decode_subarray");
    let declare = |id: u32, name: &str, ty: Type, init: Expr| Stmt::Let {
        lexical: false,
        byte_offset: 0,
        id,
        name: name.into(),
        ty,
        mutable: true,
        init: Some(init),
    };
    m.init
        .push(declare(0, "bytes", receiver, Expr::GlobalGet(0)));
    let view = Expr::Call {
        callee: Box::new(Expr::PropertyGet {
            object: Box::new(Expr::LocalGet(0)),
            property: "subarray".into(),
            byte_offset: 0,
            byte_end: 0,
        }),
        args,
        type_args: Vec::new(),
        byte_offset: 0,
        byte_end: 0,
        callee_text: None,
    };
    m.init.push(declare(
        1,
        "text",
        Type::Any,
        Expr::TextDecoderDecode {
            decoder: Box::new(Expr::Undefined),
            input: Box::new(view),
        },
    ));
    String::from_utf8(
        crate::compile_module(
            &m,
            crate::CompileOptions {
                emit_ir_only: true,
                is_entry_module: true,
                target: Some("x86_64-unknown-linux-gnu".into()),
                ..Default::default()
            },
        )
        .unwrap(),
    )
    .unwrap()
}

fn calls(ir: &str, callee: &str) -> usize {
    ir.lines()
        .filter(|l| l.contains("call ") && l.contains(&format!("@{callee}(")))
        .count()
}

#[test]
fn a_view_that_only_the_decoder_sees_is_not_made() {
    let bytes = || Type::Named("Uint8Array".into());
    for argc in 0..=2 {
        let ir = ir_of(bytes(), (0..argc).map(|_| Expr::DateNow).collect());
        assert_eq!(calls(&ir, "js_text_decoder_decode_subarray"), 1, "{argc}");
        assert_eq!(calls(&ir, "js_typed_array_subarray_call"), 0, "{argc}");
        assert_eq!(calls(&ir, "js_text_decoder_decode_llvm"), 0, "{argc}");
    }
    // The receiver is tested first: `null.subarray(f())` never runs `f`.
    let ir = ir_of(bytes(), vec![Expr::DateNow]);
    let body = ir
        .find("call i64 @js_text_decoder_decode_subarray(")
        .expect("the call");
    let test = ir.find(".nullish").expect("the receiver is tested");
    let argument = ir.find("call double @js_date_now").expect("the argument");
    assert!(test < argument && argument < body, "{ir}");
    // Another receiver, or an argument more, takes the two calls.
    let ir = ir_of(Type::Any, vec![Expr::DateNow]);
    assert_eq!(calls(&ir, "js_text_decoder_decode_subarray"), 0);
    assert_eq!(calls(&ir, "js_text_decoder_decode_llvm"), 1);
    let ir = ir_of(bytes(), (0..3).map(|_| Expr::DateNow).collect());
    assert_eq!(calls(&ir, "js_text_decoder_decode_subarray"), 0);
}
