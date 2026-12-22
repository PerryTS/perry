//! `<TypedArray>.from(src, mapFn[, thisArg])` is a call of the constructor's own
//! `from`: its callee keeps the constructor as the receiver (#16879).
use super::*;

fn lowered_value(source: &str) -> Expr {
    let parsed = perry_parser::parse_typescript(source, "ta-from.ts").unwrap();
    let hir = super::lower_module(&parsed, "ta-from", "ta-from.ts").unwrap();
    hir.init
        .iter()
        .find_map(|stmt| match stmt {
            Stmt::Let {
                name,
                init: Some(value),
                ..
            } if name == "value" => Some(value.clone()),
            _ => None,
        })
        .expect("value declaration must be present")
}

#[cfg(not(feature = "native-frontend-host"))]
#[test]
fn typed_array_from_with_map_fn_keeps_the_constructor_receiver() {
    for name in [
        "Int8Array",
        "Uint8Array",
        "Uint8ClampedArray",
        "Int16Array",
        "Uint16Array",
        "Int32Array",
        "Uint32Array",
        "Float16Array",
        "Float32Array",
        "Float64Array",
        "BigInt64Array",
        "BigUint64Array",
    ] {
        for (call, arg_count) in [
            (".from(src, f)", 2),
            (".from(src, f, t)", 3),
            ("[\"from\"](src, f)", 2),
        ] {
            let source = format!(
                "const src = [1]; const f = (x: any) => x; const t = {{}}; const value = {name}{call};"
            );
            let Expr::Call { callee, args, .. } = lowered_value(&source) else {
                panic!("{name}{call} is not a call");
            };
            assert_eq!(args.len(), arg_count, "{name}{call}");
            let receiver = match *callee {
                Expr::PropertyGet {
                    object, property, ..
                } if property == "from" => *object,
                Expr::IndexGet { object, .. } => *object,
                other => panic!("{name}{call} calls {other:?}"),
            };
            assert!(
                matches!(
                    &receiver,
                    Expr::PropertyGet { object, property, .. }
                        if property == name && matches!(**object, Expr::GlobalGet(0))
                ),
                "{name}{call} calls `from` on {receiver:?}"
            );
        }
    }
}
