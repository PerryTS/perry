//! `<TypedArray>.from(src, mapFn[, thisArg])` never reaches dynamic dispatch,
//! whose callee has lost the constructor receiver (#16879).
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
fn typed_array_from_with_map_fn_copies_the_mapped_array() {
    for name in [
        "Int8Array",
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
        let expected = crate::ir::typed_array_kind_for_name(name).unwrap();
        for (call, has_this) in [("(src, f)", false), ("(src, f, t)", true)] {
            let source = format!(
                "const src = [1]; const f = (x: any) => x; const t = {{}}; const value = {name}.from{call};"
            );
            match lowered_value(&source) {
                Expr::TypedArrayNew {
                    kind,
                    arg: Some(arg),
                } if kind == expected => match *arg {
                    Expr::ArrayFromMapped { this_arg, .. } => {
                        assert_eq!(this_arg.is_some(), has_this, "{name}.from{call}")
                    }
                    other => panic!("{name}.from{call} copies {other:?}"),
                },
                other => panic!("{name}.from{call} lowered to {other:?}"),
            }
        }
    }
}
