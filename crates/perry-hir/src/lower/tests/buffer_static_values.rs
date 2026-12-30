//! Buffer static value reads must retain their actual receiver (#11257).
use super::*;

fn lowered_value(source: &str) -> Expr {
    let parsed = perry_parser::parse_typescript(source, "buffer-values.ts").unwrap();
    let hir = super::lower_module(&parsed, "buffer-values", "buffer-values.ts").unwrap();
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

fn assert_builtin_receiver(value: &Expr, builtin: &str, member: &str) {
    let Expr::PropertyGet {
        object, property, ..
    } = value
    else {
        panic!("expected property read: {value:?}")
    };
    assert_eq!(property, member);
    let Expr::PropertyGet {
        object: global,
        property: receiver,
        ..
    } = object.as_ref()
    else {
        panic!("{builtin}.{member} lost its receiver: {value:?}")
    };
    assert!(matches!(global.as_ref(), Expr::GlobalGet(0)));
    assert_eq!(receiver, builtin);
}

#[cfg(not(feature = "native-frontend-host"))]
#[test]
fn buffer_static_values_keep_the_buffer_receiver() {
    for member in [
        "from",
        "alloc",
        "allocUnsafe",
        "allocUnsafeSlow",
        "concat",
        "isBuffer",
        "byteLength",
        "compare",
        "isEncoding",
    ] {
        let value = lowered_value(&format!("const value = Buffer.{member};"));
        assert_builtin_receiver(&value, "Buffer", member);
    }
}

/// `Buffer.compare(a, b)` calls the static of `Buffer`: no property of the
/// first argument is read (Node `lib/buffer.js`: both arguments must be
/// Uint8Arrays, the bytes are compared).
#[cfg(not(feature = "native-frontend-host"))]
#[test]
fn buffer_compare_call_is_a_member_call_on_buffer() {
    for source in [
        "const a: any = { compare() { return 42; } }; const value = Buffer.compare(a, new Uint8Array(1));",
        "import { Buffer as B } from 'node:buffer'; const a = new Uint8Array(1); const value = B.compare(a, a);",
        "import * as ns from 'buffer'; const a = new Uint8Array(1); const value = ns.Buffer.compare(a, a);",
    ] {
        let value = lowered_value(source);
        let text = format!("{value:?}");
        // Whatever form the static call takes, it keeps both arguments and
        // names `compare`; a plain call reads its callee from `Buffer`.
        assert!(text.contains("compare"), "{source}: {text}");
        if let Expr::Call { callee, args, .. } = &value {
            assert_eq!(
                args.len(),
                2,
                "an argument became the receiver: {source}: {text}"
            );
            if let Expr::PropertyGet { object, .. } = callee.as_ref() {
                assert!(
                    !matches!(object.as_ref(), Expr::LocalGet(_)),
                    "the callee is read from an argument: {source}: {text}"
                );
            }
        }
    }
}

#[cfg(not(feature = "native-frontend-host"))]
#[test]
fn buffer_custom_value_reads_keep_the_buffer_receiver() {
    let value = lowered_value("const value = Buffer.custom;");
    assert_builtin_receiver(&value, "Buffer", "custom");
}

#[cfg(not(feature = "native-frontend-host"))]
#[test]
fn other_receivers_are_preserved() {
    assert_builtin_receiver(&lowered_value("const value = Array.from;"), "Array", "from");
    let value = lowered_value("const Buffer = { from: 42 }; const value = Buffer.from;");
    let Expr::PropertyGet {
        object, property, ..
    } = &value
    else {
        panic!("expected local property: {value:?}")
    };
    assert_eq!(property, "from");
    assert!(
        matches!(object.as_ref(), Expr::LocalGet(_)),
        "shadowed Buffer: {value:?}"
    );
}

#[cfg(not(feature = "native-frontend-host"))]
#[test]
fn builtin_property_values_keep_their_owner_even_for_absent_statics() {
    for builtin in [
        "Object",
        "Array",
        "Number",
        "String",
        "Boolean",
        "Date",
        "Map",
        "Set",
        "RegExp",
        "Math",
        "JSON",
        "Reflect",
        "Promise",
        "Uint8Array",
        "Buffer",
        "ArrayBuffer",
    ] {
        for member in ["isBuffer", "isView", "hasOwn", "fromBase64", "supports"] {
            let value = lowered_value(&format!("const value = {builtin}.{member};"));
            assert_builtin_receiver(&value, builtin, member);
        }
    }
}

#[test]
fn shadowed_builtin_static_value_uses_its_local_binding() {
    let value = lowered_value("const Object = { isBuffer: 17 }; const value = Object.isBuffer;");
    let Expr::PropertyGet {
        object, property, ..
    } = value
    else {
        panic!("expected local read: {value:?}")
    };
    assert_eq!(property, "isBuffer");
    assert!(matches!(object.as_ref(), Expr::LocalGet(_)));
}
