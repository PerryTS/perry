//! Imported function method spreads must preserve the function receiver:
//! call/apply/bind (#11175) and a property the program stores on it (#17139).
use perry_hir::{types::Type, CallArg, Expr, Module, Stmt};

#[test]
fn imported_function_method_spreads_use_receiver_dispatch() {
    for method in ["call", "apply", "bind", "prop"] {
        let mut module = Module::new("imported_function_method_spread.ts");
        module.init = vec![Stmt::Expr(Expr::CallSpread {
            byte_end: 0,
            byte_offset: 0,
            callee: Box::new(Expr::PropertyGet {
                byte_end: 0,
                object: Box::new(Expr::ExternFuncRef {
                    name: "fn".into(),
                    param_types: vec![Type::Any, Type::Any],
                    return_type: Type::Any,
                }),
                property: method.into(),
                byte_offset: 0,
            }),
            args: vec![CallArg::Spread(Expr::Array(vec![Expr::Null], None))],
            type_args: vec![],
            callee_text: None,
        })];
        let mut options = crate::CompileOptions {
            emit_ir_only: true,
            ..Default::default()
        };
        options
            .import_function_prefixes
            .insert("fn".into(), "helper".into());
        options.imported_func_param_counts.insert("fn".into(), 2);
        let ir = String::from_utf8(crate::compile_module(&module, options).unwrap()).unwrap();
        assert!(
            ir.contains("call double @js_native_call_method_apply_by_id("),
            "{method} lost its imported function receiver:\n{ir}"
        );
        let lines: Vec<_> = ir.lines().collect();
        let dispatch = lines
            .iter()
            .position(|line| line.contains("call double @js_native_call_method_apply_by_id("))
            .unwrap();
        let receiver = lines[dispatch]
            .split_once("(double ")
            .unwrap()
            .1
            .split(',')
            .next()
            .unwrap();
        let receiver_load = lines
            .iter()
            .position(|line| line.trim_start().starts_with(&format!("{receiver} =")))
            .unwrap();
        // The argument vector is built by the one spread drain
        // (js_array_spread_append), which allocates and runs the iterator.
        let last_drain = lines
            .iter()
            .rposition(|line| {
                line.contains("@js_array_spread_append(")
                    && !line.trim_start().starts_with("declare")
            })
            .unwrap_or_else(|| panic!("{method}: no spread drain in:\n{ir}"));
        assert!(
            receiver_load > last_drain,
            "{method} must reload the receiver after argument allocation:\n{ir}"
        );
        assert!(
            !ir.contains("call double @js_closure_call_apply_with_spread("),
            "{method} must not call an unbound method value:\n{ir}"
        );
    }
}
