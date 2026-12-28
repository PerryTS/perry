//! An accessor on an intrinsic prototype whose key or function the analysis
//! does not know: each lookup that reaches the prototype runs it with its
//! receiver as `this` (ECMA-262 10.1.8.1 OrdinaryGet step 8, 10.1.9.2
//! OrdinarySetWithOwnDescriptor step 7), as one of a known key is run.
//! Where the runtime refuses every new key (`add_locked_proto`) it stands
//! under `constructor`.
use super::*;

const CELL: &str = "class V { n = 1; witness(): number { return this.n; } }
const key = (a: any, b: any) => [a, b].join(\"\");\n";
const O: &str = "const o: any = { a: new V() };";
const ARR: &str = "const o: any = [new V()];";

fn proven(src: &str) -> bool {
    let pf = facts(src);
    let v: Vec<_> = pf.sites.iter().filter(|s| s.key == "witness").collect();
    assert_eq!(v.len(), 1, "{v:?}");
    !matches!(v[0].verdict, crate::Verdict::No(_))
}

/// Before and after the lookup in source order.
fn lost(define: &str, birth: &str, lookup: &str, end: &str) {
    for body in [
        format!("{CELL}{birth}{define}{lookup}{end}"),
        format!("{CELL}{birth}{lookup}{define}{end}"),
    ] {
        assert!(!proven(&body), "{define}{lookup}");
    }
}

#[test]
fn a_lookup_runs_an_accessor_of_unknown_key_on_object_prototype() {
    let get = r#"Object.defineProperty(Object.prototype, key("constr", "uctor"), {
        get(this: any) { this.a = "s"; return 1; }, configurable: true });"#;
    let set = r#"Object.defineProperty(Object.prototype, key("constr", "uctor"), {
        set(this: any, v: any) { this.a = "s"; }, configurable: true });"#;
    let end = "console.log(o.a.witness());";
    for lookup in [
        "console.log(o.constructor);",
        "o.constructor();",
        "const { constructor: q } = o; console.log(q);",
        "console.log(Reflect.get(o, \"constructor\"));",
        "class K { r(this: any) { return super.constructor; } } K.prototype.r.call(o);",
    ] {
        lost(get, O, lookup, end);
    }
    lost(set, O, "o.constructor = 5;", end);
}

#[test]
fn a_lookup_runs_an_accessor_of_unknown_key_on_array_prototype() {
    let end = "console.log(o[0].witness());";
    for define in [
        r#"Object.defineProperty(Array.prototype, key("zo", "rk"), {
            get(this: any) { this[0] = "s"; return 1; }, configurable: true });"#,
        r#"(Array.prototype as any).__defineGetter__(key("zo", "rk"),
            function (this: any) { this[0] = "s"; return 1; });"#,
        r#"(Array.prototype as any).__defineGetter__("zork",
            function (this: any) { this[0] = "s"; return 1; });"#,
    ] {
        lost(define, ARR, "console.log(o.zork);", end);
    }
}

/// An unknown function takes the receiver.
#[test]
fn an_unknown_function_on_an_intrinsic_prototype_takes_the_receiver() {
    let ext = "import { ext } from \"foreign\";\n";
    for (holder, k, birth, lookup, end) in [
        (
            "Object",
            "\"constructor\"",
            O,
            "o.constructor",
            "o.a.witness()",
        ),
        (
            "Object",
            "key(\"constr\", \"uctor\")",
            O,
            "o.constructor",
            "o.a.witness()",
        ),
        ("Array", "\"zork\"", ARR, "o.zork", "o[0].witness()"),
    ] {
        let src = format!(
            "{ext}{CELL}{birth}
            Object.defineProperty({holder}.prototype, {k}, {{ get: ext, configurable: true }});
            console.log({lookup}); console.log({end});"
        );
        assert!(!proven(&src), "{src}");
    }
}

/// No lookup reaches it: the facts stay.
#[test]
fn an_unread_accessor_of_unknown_key_costs_nothing() {
    let src = format!(
        r#"{CELL}{O}
        Object.defineProperty(Object.prototype, key("constr", "uctor"), {{
            get(this: any) {{ this.a = "s"; return 1; }}, configurable: true }});
        console.log(o.a.witness());"#
    );
    assert!(proven(&src));
}
