//! A native body that does not read its receiver, or reads it only through
//! the tokens a node holds, states its work once per call, not once per
//! (call, receiver object): `hasOwnProperty` / `propertyIsEnumerable` keep
//! one receiver node per call (`Model::native_recv`), ToObject one node per
//! (operand, wrapper tokens) (`Model::to_objects`), `Object(v)` one result
//! per call (`Model::object_ctors`). Before, a method-form call whose callee
//! set held `Object` and `Object.prototype`'s methods made seven nodes per
//! receiver object of every call (a three.js shader program: 453k times).
//! RED: the node counts grow with the calls, not with calls x receivers.
//! KEEP: a Proxy receiver's trap, the key's conversion, the wrappers of a
//! primitive operand, the object an object operand is, and the throw on
//! `undefined` / `null` are stated as before.
use super::*;

fn solved(src: &str) -> crate::r#gen::Gen<'static> {
    let ast = Box::leak(Box::new(
        perry_parser::parse_typescript(src, "t.ts").unwrap(),
    ));
    let hir = Box::leak(Box::new(perry_hir::lower_module(ast, "t", "t.ts").unwrap()));
    let mut g = crate::r#gen::Gen::new(vec![("t.ts", &*hir)], false, false);
    g.m.max_work = 50_000_000;
    g.register_all();
    g.link_exports();
    g.walk_all();
    g.feed_parent_values();
    g.m.summarize_and_replay();
    g.m.solve();
    g
}

fn count_label(g: &crate::r#gen::Gen<'static>, label: &str) -> usize {
    g.m.labels.iter().filter(|l| **l == label).count()
}

/// Whether function `name` is an active body after the whole pipeline.
fn runs(src: &str, name: &str) -> bool {
    let module = perry_parser::parse_typescript(src, "t.ts").expect("parses");
    let hir = perry_hir::lower_module(&module, "t", "t.ts").expect("lowers");
    let cfg = FactsConfig {
        max_work: Some(50_000_000),
        ..FactsConfig::default()
    };
    let pf = crate::compute(&[("t.ts".to_string(), &hir)], &cfg);
    let id = hir
        .functions
        .iter()
        .find(|f| f.name == name)
        .expect("fn")
        .id;
    pf.body_reach.bodies.iter().any(|(_, i, _)| *i == id)
}

/// Sixteen receiver objects of sixteen shapes.
fn receivers() -> String {
    (0..16)
        .map(|i| format!("{{ p{i}: {i} }}"))
        .collect::<Vec<_>>()
        .join(", ")
}

/// `n` call sites `body`, each run with every receiver.
fn sites(n: usize, body: &str) -> String {
    let r = receivers();
    (0..n)
        .map(|i| format!("function h{i}(x: any, k: any) {{ return {body}; }}\nfor (const v of [{r}]) console.log(h{i}(v, \"p3\"));"))
        .collect::<Vec<_>>()
        .join("\n")
}

fn recv_nodes(g: &crate::r#gen::Gen<'static>) -> usize {
    count_label(g, "hasown-recv") + count_label(g, "hasown-proto-recv")
}

#[test]
fn hasown1_red_one_receiver_node_per_method_call() {
    let g = solved(&sites(4, "x.hasOwnProperty(k)"));
    let n = recv_nodes(&g);
    assert!(n >= 1, "the own-property test is stated: {n}");
    assert!(
        n <= 8,
        "one receiver node per call, not per (call, receiver): {n}"
    );
}

#[test]
fn hasown1_red_one_receiver_node_per_borrowed_call() {
    // The callee is a value: `Object.prototype.hasOwnProperty` read off one
    // object and called on each.
    let r = receivers();
    let src = format!(
        "const own: any = ({{}} as any).hasOwnProperty;\n\
         function h(x: any, k: any) {{ x.q = own; return x.q(k); }}\n\
         for (const v of [{r}]) console.log(h(v, \"p3\"));\n"
    );
    let g = solved(&src);
    let n = recv_nodes(&g);
    assert!(
        n <= 2,
        "one receiver node per call, not per (call, receiver): {n}"
    );
}

#[test]
fn hasown1_red_object_called_under_constructor_once_per_call() {
    let g = solved(&sites(4, "x.constructor(k)"));
    let (o, to, w) = (
        count_label(&g, "object-ctor-ordinary"),
        count_label(&g, "to-object"),
        count_label(&g, "to-object-wrapper"),
    );
    assert!(o >= 1 && to >= 1, "Object(k) is stated: {o} {to}");
    assert!(o <= 8, "one result per call, not per (call, receiver): {o}");
    assert!(to <= 8, "one ToObject per (call, operand): {to}");
    assert!(w <= 32, "four wrapper nodes per ToObject: {w}");
}

/// A method call some of whose receivers are Proxies whose `get` trap reads
/// the target under the trap's key: the callee set holds what any key of
/// `Object.prototype` reads.
#[test]
fn hasown1_red_proxy_get_any_key_callee() {
    let r = receivers();
    let src = format!(
        "class N {{ build(b: any) {{ return 1; }} }}\n\
         const handler = {{ get(t: any, p: any, r: any) {{ return Reflect.get(t, p, r); }} }};\n\
         const px: any = new Proxy(new N(), handler);\n\
         console.log(px.other, px.build(1));\n\
         function h(x: any, k: any) {{ return x.build(k); }}\n\
         for (const v of [px, new N(), {r}]) {{ try {{ console.log(h(v, 1)); }} catch (e) {{}} }}\n"
    );
    let g = solved(&src);
    let (n, o, to) = (
        recv_nodes(&g),
        count_label(&g, "object-ctor-ordinary"),
        count_label(&g, "to-object"),
    );
    eprintln!("hasown1 proxy-get fixture: recv={n} ordinary={o} to-object={to}");
    assert!(n <= 4 && o <= 4 && to <= 6, "per call: {n} {o} {to}");
}

#[test]
fn hasown1_keep_each_proxy_receiver_trap_runs() {
    let src = "function trapA() { return undefined; }\nfunction trapB() { return undefined; }\n\
        const a: any = new Proxy({}, { getOwnPropertyDescriptor(t: any, k: any) { return trapA(); } });\n\
        const b: any = new Proxy({}, { getOwnPropertyDescriptor(t: any, k: any) { return trapB(); } });\n\
        function h(x: any, k: any) { return x.hasOwnProperty(k); }\n\
        for (const v of [{ p: 1 }, a, { q: 2 }, b]) console.log(h(v, \"p\"));\n";
    assert!(runs(src, "trapA"), "the first Proxy's trap runs");
    assert!(runs(src, "trapB"), "the second Proxy's trap runs");
}

#[test]
fn hasown1_keep_answer_is_either_boolean() {
    // `p` is an own key of one receiver only, a getter on another.
    let src =
        "function yes() { return 1; }\nfunction no() { return 0; }\nfunction got() { return 2; }\n\
        function h(x: any, k: any) { return x.hasOwnProperty(k); }\n\
        for (const v of [{ p: 1 }, { q: 2 }, { get p() { return got(); } }]) {\n\
          if (h(v, \"p\")) console.log(yes()); else console.log(no());\n\
        }\n";
    assert!(runs(src, "yes"), "true is an answer");
    assert!(runs(src, "no"), "false is an answer");
}

#[test]
fn hasown1_keep_key_conversion_runs() {
    let src = "function keyOf() { return \"p\"; }\n\
        const key = { toString() { return keyOf(); } };\n\
        function h(x: any, k: any) { return x.hasOwnProperty(k); }\n\
        for (const v of [{ p: 1 }, { q: 2 }, 5, \"s\", true]) console.log(h(v, key));\n";
    assert!(
        runs(src, "keyOf"),
        "ToPropertyKey(key) runs the key's toString"
    );
}

#[test]
fn hasown1_keep_nullish_receiver_throws() {
    let src = "function caught() { return 1; }\nfunction after() { return 2; }\n\
        function h(x: any, k: any) { return x.hasOwnProperty(k); }\n\
        for (const v of [null, undefined]) {\n\
          try { console.log(h(v, \"p\")); } catch (e) { console.log(caught()); }\n\
        }\n\
        console.log(after());\n";
    assert!(runs(src, "caught"), "ToObject(undefined) throws");
    assert!(runs(src, "after"));
}

#[test]
fn hasown1_keep_object_of_an_object_is_that_object() {
    let src = "function mA() { return 1; }\nfunction mB() { return 2; }\n\
        class A { m() { return mA(); } }\nclass B { m() { return mB(); } }\n\
        function h(x: any, v: any) { return x.constructor(v); }\n\
        const vals: any[] = [new A(), new B()];\n\
        for (const o of [{ p: 1 }, { q: 2 }, { r: 3 }]) for (const v of vals) console.log(h(o, v).m());\n";
    assert!(runs(src, "mA"), "Object(a) is a");
    assert!(runs(src, "mB"), "Object(b) is b");
}

#[test]
fn hasown1_keep_object_of_a_primitive_is_its_wrapper() {
    // The wrapper of a string has String.prototype's methods, the result of
    // a nullish operand is an ordinary object: both reach the callback's
    // caller.
    let src = "function cb(c: any) { return c; }\n\
        function h(x: any, v: any) { return x.constructor(v); }\n\
        const outs: any[] = [];\n\
        for (const o of [{ p: 1 }, { q: 2 }, { r: 3 }]) for (const v of [\"ab\", 5, true, null, undefined]) outs.push(h(o, v));\n\
        for (const w of outs) { if (typeof w.replace === \"function\") console.log(w.replace(\"a\", cb)); }\n";
    assert!(
        runs(src, "cb"),
        "the String wrapper's replace calls the callback"
    );
}
