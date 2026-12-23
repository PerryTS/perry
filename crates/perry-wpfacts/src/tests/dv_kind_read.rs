//! R-DV-KIND-READ: the result of an integer `DataView.prototype` get is an
//! integer Number in the element type's interval (ECMA-262 25.3.1.5
//! GetViewValue, 25.1.3.17 RawBytesToNumeric, Table 73), whatever the bytes
//! and the byte order. The float and BigInt gets have no interval, and a
//! get that is not the intrinsic one on a DataView is not this rule.

use super::int_ranges::ranges;

fn get(call: &str) -> Option<(i64, i64)> {
    let src = format!(
        "function f(dv: DataView, o: number, le: boolean) {{\n\
           let x = {call};\n\
           return x;\n\
         }}\n\
         const b = new ArrayBuffer(16);\n\
         console.log(f(new DataView(b), 0, false), f(new DataView(b, 4), 2, true));\n"
    );
    *ranges(&src).get("x").expect("binding x")
}

#[test]
fn an_integer_get_holds_the_element_types_interval() {
    for (name, lo, hi) in [
        ("getInt8", -128, 127),
        ("getUint8", 0, 255),
        ("getInt16", -32768, 32767),
        ("getUint16", 0, 65535),
        ("getInt32", i64::from(i32::MIN), i64::from(i32::MAX)),
        ("getUint32", 0, i64::from(u32::MAX)),
    ] {
        assert_eq!(
            get(&format!("dv.{name}(o)")),
            Some((lo, hi)),
            "{name}, big endian"
        );
        assert_eq!(
            get(&format!("dv.{name}(o, le)")),
            Some((lo, hi)),
            "{name}, either order"
        );
    }
}

#[test]
fn a_uint32_get_plus_one_is_not_wrapped() {
    assert_eq!(get("dv.getUint32(o) + 1"), Some((1, 1 << 32)));
}

#[test]
fn float_and_bigint_gets_have_no_interval() {
    for name in ["getFloat16", "getFloat32", "getFloat64"] {
        assert_eq!(get(&format!("dv.{name}(o)")), None, "{name}");
    }
    assert_eq!(get("Number(dv.getBigUint64(o))"), None);
}

#[test]
fn a_replaced_or_inherited_get_is_not_the_intrinsic() {
    let replaced = "(DataView.prototype as any).getUint8 = function () { return 0.5; };\n\
         function f(dv: DataView) { let x = dv.getUint8(0); return x; }\n\
         console.log(f(new DataView(new ArrayBuffer(4))));\n";
    assert_eq!(*ranges(replaced).get("x").expect("binding x"), None);
    let own = "function f(dv: any) { let x = dv.getUint8(0); return x; }\n\
         const d: any = new DataView(new ArrayBuffer(4));\n\
         d.getUint8 = function () { return -7.5; };\n\
         console.log(f(d));\n";
    assert_eq!(*ranges(own).get("x").expect("binding x"), None);
    let sub = "class V extends DataView { getUint8(o: number): number { return 1000 + o; } }\n\
         function f(dv: DataView) { let x = dv.getUint8(0); return x; }\n\
         console.log(f(new V(new ArrayBuffer(4))), f(new DataView(new ArrayBuffer(4))));\n";
    let r = *ranges(sub).get("x").expect("binding x");
    assert!(r.is_none_or(|(lo, hi)| lo <= 0 && hi >= 1000), "{r:?}");
}
