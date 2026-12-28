//! `%TypedArray%.from` / `.of` with the realm's own kind constructor as
//! `this` (`Float32Array.from(..)`, ECMA-262 23.2.2.1, 23.2.2.2): the map
//! function is called with (kValue, k) and `this` = thisArg, every stored
//! value is converted by ToNumber / ToBigInt, the result is a fresh typed
//! array. Nothing is handed to unknown code. `escapes`: node runs a method
//! of `o` that hands it on, so the facts must not prove it.

use super::*;

fn verdict(body: &str) -> Verdict {
    let src = format!(
        r#"
        declare function external(x?: unknown): any;
        class Svc {{ size = 3; leak() {{ external(this); }} }}
        class ValueOf {{ size = 3; valueOf(): any {{ external(this); return 1; }} }}
        function g(a: any) {{ return a.size; }}
        {body}
        "#
    );
    site(&facts(&src), "size").verdict.clone()
}

fn proven(v: &Verdict) -> bool {
    !matches!(v, Verdict::No(_))
}

macro_rules! case {
    ($name:ident, $escapes:expr_2021, $body:expr_2021) => {
        #[test]
        fn $name() {
            let v = verdict($body);
            assert_eq!(!proven(&v), $escapes, "{v:?}");
        }
    };
}

case!(
    from_map_result_is_coerced,
    true,
    "const o: any = new ValueOf(); Float32Array.from({ length: 1 }, () => o); console.log(g(o));"
);
case!(
    from_map_gets_this_arg,
    true,
    "const o: any = new Svc(); Float32Array.from([1], function (this: any) { this.leak(); return 0; }, o); console.log(g(o));"
);
case!(
    from_map_gets_the_element,
    true,
    "const o: any = new Svc(); Float32Array.from([o], (v: any) => { v.leak(); return 0; }); console.log(g(o));"
);
case!(
    from_array_like_elements_are_coerced,
    true,
    "const o: any = new ValueOf(); Uint8Array.from({ length: 1, 0: o } as any); console.log(g(o));"
);
case!(
    of_items_are_coerced,
    true,
    "const o: any = new ValueOf(); Uint32Array.of(o); console.log(g(o));"
);
case!(
    from_source_is_not_handed_on,
    false,
    "const o: any = new Svc(); const t = Float32Array.from([o], (v: any) => v.size); console.log(g(o), t[0]);"
);
case!(
    from_map_closure_is_not_handed_on,
    false,
    "const o: any = new Svc(); const t = Int16Array.from({ length: 4 }, (_v: any, k: number) => k + g(o)); console.log(t[1]);"
);
