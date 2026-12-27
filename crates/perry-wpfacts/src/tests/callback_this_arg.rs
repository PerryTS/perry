//! A builtin hands its `thisArg` to the callback it runs: the array methods
//! lowered to `Expr::ArrayLikeMethod` (R-ARRAYLIKE-CALL), `Array.from` called
//! as a value (R-FROM-THIS), `%TypedArray%.from` through `.call` and
//! `Array.fromAsync` (R-NATIVE-EXACT).
//!
//! `escapes`: node hands `o` to `external` in the callback, so the facts must
//! not prove a read of `o`. `reads`: the callback stores into the builtin
//! object `Array.prototype`, so a read through an array is no absent key.

use super::*;

fn proven(body: &str) -> (bool, String) {
    let src = format!(
        r#"
        declare function external(x?: unknown): any;
        class Svc {{ size = 3; leak() {{ external(this); }} }}
        const o: any = new Svc();
        const pick = process.argv.length > 9;
        function g(this: any): any {{ this.leak(); return 1; }}
        {body}
        console.log(o.size);
        "#
    );
    let v = site(&facts(&src), "size").verdict.clone();
    (!matches!(v, Verdict::No(_)), format!("{v:?}"))
}

#[track_caller]
fn escapes(body: &str) {
    let (p, v) = proven(body);
    assert!(!p, "{body}: {v}");
}

#[track_caller]
fn kept(body: &str) {
    let (p, v) = proven(body);
    assert!(p, "{body}: {v}");
}

const METHODS: [&str; 9] = [
    "forEach",
    "map",
    "filter",
    "some",
    "every",
    "find",
    "findIndex",
    "findLast",
    "findLastIndex",
];

#[test]
fn array_callback_runs_on_its_this_arg() {
    for m in METHODS {
        escapes(&format!("[1].{m}(g, o);"));
        escapes(&format!("const a: number[] = [1, 2]; a.{m}(g, o);"));
    }
}

#[test]
fn array_callback_gets_the_element() {
    for m in METHODS {
        escapes(&format!("[o].{m}((x: any) => {{ x.leak(); }}, 1);"));
    }
}

#[test]
fn a_function_this_arg_is_not_called() {
    for m in METHODS {
        kept(&format!("[1].{m}(() => 1, () => {{ external(o); }});"));
    }
}

#[test]
fn array_callback_arguments_are_no_elements() {
    for m in METHODS {
        kept(&format!(
            "const a: number[] = [1]; a.{m}(function () {{ return 1; }}, o); external(a[0]);"
        ));
    }
}

#[test]
fn an_own_for_each_on_the_receiver_runs() {
    escapes(
        "const a: number[] = [1];\n\
         (a as any).forEach = function (_f: any, t: any) { t.leak(); };\n\
         a.forEach(() => {}, o);",
    );
}

#[test]
fn array_from_value_call_runs_the_map_on_its_this_arg() {
    escapes("const b: any = { f: Array.from }; b.f.call(Array, [1], g, o);");
    escapes("const b: any = { f: Array.from }; b.f([1], g, o);");
    escapes("const b: any = { f: Array.from }; b.f.apply(Array, [[1], g, o]);");
    escapes("const b: any = { f: Array.from }; const r: any[] = [[1], g, o]; b.f(...r);");
    escapes("class Sub extends Array {} (Sub as any).from([1], g, o);");
}

#[test]
fn array_from_value_call_without_a_this_arg_keeps_the_program_objects() {
    kept("const b: any = { f: Array.from }; b.f.call(Array, [1], g);");
    kept("const b: any = { f: Array.from }; b.f.call(Array, [1], function () { return 1; }, o);");
}

#[test]
fn typed_array_from_call_runs_the_map_on_its_this_arg() {
    escapes("(Uint8Array.from as any).call(Uint8Array, [1], g, o);");
    escapes("const C: any = pick ? Uint8Array : Float32Array; C.from.call(C, [1], g, o);");
    escapes(
        "const C: any = pick ? {} : Float32Array; const f: any = Int8Array.from; f.call(C, [1], g, o);",
    );
    escapes("(Uint8Array.from as any).call(external(), [1], g, o);");
}

#[test]
fn typed_array_from_call_hands_nothing_on() {
    kept("(Uint8Array.from as any).call(Uint8Array, [1], (x: any) => x, o);");
    kept("const C: any = pick ? Uint8Array : Float32Array; C.from.call(C, [1], (x: any) => x, o);");
    // No constructor: a TypeError before an argument is read.
    kept("try { (Uint8Array.from as any).call({}, [1], g, o); } catch {}");
    kept("try { (Uint8Array.from as any).call(1, [1], g, o); } catch {}");
}

#[test]
fn from_async_runs_the_map_on_its_this_arg() {
    escapes("(Array as any).fromAsync([1], g, o);");
    escapes("const f: any = (Array as any).fromAsync; f.call(Array, [1], g, o);");
}

#[test]
fn from_async_reads_every_source_form() {
    let leak = "(x: any) => { x.leak(); }";
    escapes(&format!("(Array as any).fromAsync([o], {leak});"));
    escapes(&format!(
        "(Array as any).fromAsync([Promise.resolve(o)], {leak});"
    ));
    escapes(&format!(
        "(Array as any).fromAsync({{ length: 1, 0: o }}, {leak});"
    ));
    escapes(&format!(
        "async function* s() {{ yield o; }} (Array as any).fromAsync(s(), {leak});"
    ));
    escapes(&format!(
        "const s: any = {{ [Symbol.asyncIterator]() {{ let d = false; return {{ async next() {{\n\
         const r = {{ done: d, value: o }}; d = true; return r; }} }}; }} }};\n\
         (Array as any).fromAsync(s, {leak});"
    ));
    escapes("(Array as any).fromAsync([o]).then((r: any) => { r[0].leak(); });");
    escapes("(Array as any).fromAsync([1], async () => o).then((r: any) => { r[0].leak(); });");
    escapes("(Array as any).fromAsync([1], () => { throw o; }).catch((e: any) => { e.leak(); });");
    escapes(
        "class Sub extends Array { constructor(...a: any[]) { super(); external(o); } }\n\
         (Sub as any).fromAsync([1]);",
    );
}

#[test]
fn from_async_hands_nothing_on() {
    kept("(Array as any).fromAsync([o], (x: any) => x.size, o);");
    kept("(Array as any).fromAsync([o]).then((r: any) => r.length);");
}

/// `this.zq = V` with `this` = `Array.prototype`: `[3].zq` is `V`.
#[track_caller]
fn reads(call: &str) {
    let src = format!(
        r#"
        const V: any = {{ m: "x", n: 2 }};
        const pick = process.argv.length > 9;
        function g(this: any) {{ this.zq = V; return 1; }}
        {call}
        const a: any = [3];
        console.log(a.zq);
        "#
    );
    let v = format!("{:?}", site(&facts(&src), "zq").verdict);
    assert!(v.starts_with("No("), "{call}: {v}");
}

#[test]
fn a_builtin_this_arg_is_written() {
    reads("[1].forEach(g, Array.prototype);");
    reads("const b: any = { f: Array.from }; b.f.call(Array, [1], g, Array.prototype);");
    reads("(Uint8Array.from as any).call(Uint8Array, [1], g, Array.prototype);");
    reads("(Array as any).fromAsync([1], g, Array.prototype);");
    reads("(Array as any).fromAsync([Array.prototype], (p: any) => { p.zq = V; });");
}
