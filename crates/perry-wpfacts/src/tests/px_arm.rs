//! Rule R-PX-ARM: a Proxy internal method takes ONE arm, chosen by its trap
//! read (ECMA-262 10.5.8 step 6 "If trap is undefined, return ?
//! target.[[Get]]( P, Receiver )" and the same step of 10.5.1 - 10.5.13;
//! GetMethod 7.3.11). The forward to the target is made only while the trap
//! read may hold `undefined`, `null` or a value the runtime calls no closure
//! for; the trap call is made for what the read holds.
use super::*;
use crate::model::{Model, TOP, prim};

const PRE: &str = r#"
declare function external(x: unknown): any;
class Payload { n = 1; }
const payload = new Payload();
const cond: boolean = external(0);
"#;

fn sabotage() -> FactsConfig {
    FactsConfig {
        sabotage: Some("px_arm".into()),
        ..FactsConfig::default()
    }
}

/// `body`, then the site `payload.n`: proven unless `payload` reached
/// unknown code.
fn proven_with(body: &str, cfg: FactsConfig) -> bool {
    let src = format!("{PRE}{body}\nconsole.log(payload.n); // LOOKUP_N\n");
    let at = src.find("// LOOKUP_N").expect("named site");
    let line = src[..at].rfind('\n').map_or(0, |p| p + 1) as u32;
    let pf = facts_with(&src, cfg);
    let sites: Vec<_> = pf
        .sites
        .iter()
        .filter(|s| !s.is_call && s.key == "n" && (line..at as u32).contains(&s.byte_offset))
        .collect();
    assert!(!sites.is_empty(), "missing LOOKUP_N\n{src}");
    sites.iter().all(|s| !matches!(s.verdict, Verdict::No(_)))
}

fn proven(body: &str) -> bool {
    proven_with(body, FactsConfig::default())
}

/// The forward arm is closed with the rule and open under the negative
/// control (today's both arms).
#[track_caller]
fn one_arm(body: &str) {
    assert!(proven(body), "the forward arm ran beside the trap:\n{body}");
    assert!(
        !proven_with(body, sabotage()),
        "PERRY_FACTS_SABOTAGE=px_arm must take both arms:\n{body}"
    );
}

/// The forward arm must be open.
#[track_caller]
fn forwards(body: &str) {
    assert!(!proven(body), "the forward arm is missing:\n{body}");
}

fn solved(src: &str) -> Model {
    let src = format!("{PRE}{src}");
    let ast = Box::leak(Box::new(
        perry_parser::parse_typescript(&src, "t.ts").unwrap(),
    ));
    let hir = Box::leak(Box::new(foreign_code(
        perry_hir::lower_module(ast, "t", "t.ts").unwrap(),
    )));
    let mut g = crate::r#gen::Gen::new(vec![("t.ts", &*hir)], false, false);
    g.m.max_work = 50_000_000;
    g.register_all();
    g.link_exports();
    g.walk_all();
    g.feed_parent_values();
    g.m.summarize_and_replay();
    g.m.solve();
    assert!(!g.m.work_exceeded(), "the solve finishes");
    g.m
}

/// What the trap reads of the program's Proxies hold: (the primitive kinds,
/// whether ⊤ is among the values, the number of other values), one entry
/// per arm node.
fn arms(src: &str) -> Vec<(u16, bool, usize)> {
    let m = solved(src);
    (0..m.nodes.len())
        .filter(|&n| m.labels[n] == "proxy-arm")
        .map(|n| {
            let toks = m.nodes[n].pts.to_sorted();
            (
                m.nodes[n].prim,
                toks.contains(&TOP),
                toks.iter().filter(|&&t| t != TOP).count(),
            )
        })
        .collect()
}

const GET_T: &str = "const t: any = { get a() { external(payload); return 1; } };";

/// The rule rests on this: a trap read that finds no property holds
/// `undefined` (OrdinaryGet 10.1.8.1 step 2.c), whatever the reason.
#[test]
fn a_missed_trap_read_holds_undefined() {
    for (what, src) in [
        ("handler {}", "const h: any = {};"),
        (
            "nothing inherited",
            "const h: any = Object.create({ other() {} });",
        ),
        (
            "deleted",
            "const h: any = { get(t: any, k: any) { return 7; } }; delete h.get;",
        ),
        (
            "inherited, the prototype replaced",
            "const h: any = Object.create({ get(t: any, k: any) { return 7; } }); Object.setPrototypeOf(h, {});",
        ),
        (
            "one of two handlers",
            "const h: any = cond ? { get(t: any, k: any) { return 7; } } : {};",
        ),
    ] {
        let a = arms(&format!(
            "{GET_T}\n{src}\nconst px: any = new Proxy(t, h);\nconsole.log(px.a);"
        ));
        assert!(!a.is_empty(), "{what}: no trap read");
        assert!(
            a.iter().all(|&(p, top, _)| p & prim::UNDEF != 0 || top),
            "{what}: the trap read lacks undefined: {a:?}"
        );
        if what == "one of two handlers" {
            assert!(a.iter().all(|&(_, _, fns)| fns == 1), "{what}: {a:?}");
        }
    }
    // A handler from unknown code: any value.
    let a = arms(&format!(
        "{GET_T}\nconst px: any = new Proxy(t, external(0));\nconsole.log(px.a);"
    ));
    assert!(!a.is_empty() && a.iter().all(|&(_, top, _)| top), "{a:?}");
    // The control: a trap that is there is the only value.
    let a = arms(&format!(
        "{GET_T}\nconst px: any = new Proxy(t, {{ get(t: any, k: any) {{ return 7; }} }});\nconsole.log(px.a);"
    ));
    assert_eq!(a.len(), 1, "{a:?}");
    assert_eq!((a[0].0, a[0].1, a[0].2), (0, false, 1), "{a:?}");
}

/// An inner Proxy whose trap `name` hands `payload` out: the forward of the
/// outer Proxy's same internal method runs it.
fn inner(name: &str) -> String {
    format!(
        "const t: any = new Proxy({{ a: 1 }} as any, {{ {name}(...xs: any[]) {{ external(payload); return true; }} }});"
    )
}

/// Each internal method with its trap: the trap arm alone. (10.5.3
/// [[IsExtensible]] and 10.5.11 [[OwnPropertyKeys]] read the target for
/// their invariant checks with a trap too, rule PXINV: their target read is
/// no arm.)
#[test]
fn an_operation_with_its_trap_runs_no_forward() {
    // [[Get]] 10.5.8: the target's getter.
    one_arm(&format!(
        "{GET_T}\nconst px: any = new Proxy(t, {{ get(t: any, k: any, r: any) {{ return 7; }} }});\nconsole.log(px.a, px[String(cond)], Reflect.get(px, \"a\", {{}}));"
    ));
    // [[Set]] 10.5.9: the target's setter.
    one_arm(
        "const t: any = { set a(v: any) { external(payload); } };\n\
         const px: any = new Proxy(t, { set(t: any, k: any, v: any, r: any) { return true; } });\n\
         px.a = 1; Reflect.set(px, \"a\", 2, {});",
    );
    // [[Set]]: the stored value reaches neither the target nor the
    // Receiver's definition (10.1.9.2 runs only in the forward).
    one_arm(
        "const t: any = { a: null };\n\
         const px: any = new Proxy(t, { set(t: any, k: any, v: any, r: any) { return true; } });\n\
         px.a = payload; external(t.a);",
    );
    // [[HasProperty]] 10.5.7: the target's chain.
    one_arm(&format!(
        "{}\nconst px: any = new Proxy(Object.create(t), {{ has(t: any, k: any) {{ return true; }} }});\nconsole.log(\"zz\" in px);",
        inner("has")
    ));
    // [[Delete]] 10.5.10.
    one_arm(&format!(
        "{}\nconst px: any = new Proxy(t, {{ deleteProperty(t: any, k: any) {{ return true; }} }});\ndelete px.a;",
        inner("deleteProperty")
    ));
    // [[DefineOwnProperty]] 10.5.6.
    one_arm(&format!(
        "{}\nconst px: any = new Proxy(t, {{ defineProperty(t: any, k: any, d: any) {{ return true; }} }});\nObject.defineProperty(px, \"a\", {{ value: 1, configurable: true }});",
        inner("defineProperty")
    ));
    // [[GetOwnProperty]] 10.5.5: the target's descriptor value.
    one_arm(
        "const t: any = { a: payload };\n\
         const px: any = new Proxy(t, { getOwnPropertyDescriptor(t: any, k: any) { return { value: 1, configurable: true, writable: true, enumerable: true }; } });\n\
         external(Object.getOwnPropertyDescriptor(px, \"a\")!.value);",
    );
    // [[GetPrototypeOf]] 10.5.1: the target's prototype.
    one_arm(
        "const t: any = Object.create(payload);\n\
         const px: any = new Proxy(t, { getPrototypeOf(t: any) { return null; } });\n\
         external(Object.getPrototypeOf(px));",
    );
    // [[SetPrototypeOf]] 10.5.2.
    one_arm(&format!(
        "{}\nconst px: any = new Proxy(t, {{ setPrototypeOf(t: any, v: any) {{ return true; }} }});\nObject.setPrototypeOf(px, {{}});",
        inner("setPrototypeOf")
    ));
    // [[PreventExtensions]] 10.5.4.
    one_arm(&format!(
        "{}\nconst px: any = new Proxy(t, {{ preventExtensions(t: any) {{ return false; }} }});\nReflect.preventExtensions(px);",
        inner("preventExtensions")
    ));
    // [[Call]] 10.5.12.
    one_arm(
        "const t: any = function () { external(payload); };\n\
         const px: any = new Proxy(t, { apply(t: any, th: any, args: any) { return 1; } });\n\
         px(); Reflect.apply(px, null, []);",
    );
    // [[Construct]] 10.5.13.
    one_arm(
        "const t: any = class { constructor() { external(payload); } };\n\
         const px: any = new Proxy(t, { construct(t: any, args: any, nt: any) { return {}; } });\n\
         new px(); Reflect.construct(px, []);",
    );
}

/// The design's fixture: a spread of a Proxy of an Array whose `get` trap
/// answers every key reads no member of the Array's chain.
#[test]
fn a_spread_of_a_trapped_array_proxy_reads_no_array_method() {
    one_arm(
        "const arr: any[] = [1, 2];\n\
         const px: any = new Proxy(arr, { get(t: any, k: any, r: any) { return 7; } });\n\
         const d: any = { ...px };\n\
         const f = d.x;\n\
         if (typeof f === \"function\") { f.call(arr); external(payload); }",
    );
}

/// The negative controls: each must forward (the target's getter runs).
#[test]
fn a_trap_read_that_may_miss_forwards() {
    let trap = "get(t: any, k: any, r: any) { return 7; }";
    for h in [
        // No trap.
        "const h: any = {};".to_string(),
        // One of two handlers has none.
        format!("const h: any = cond ? {{ {trap} }} : {{}};"),
        // `null` (GetMethod 7.3.11 step 2) and a value that is not callable.
        "const h: any = { get: null };".to_string(),
        "const h: any = { get: 1 };".to_string(),
        // A handler from unknown code.
        "const h: any = external(0);".to_string(),
        // Inherited, the prototype replaced later.
        format!("const h: any = Object.create({{ {trap} }}); Object.setPrototypeOf(h, {{}});"),
    ] {
        forwards(&format!(
            "{GET_T}\n{h}\nconst px: any = new Proxy(t, h);\nconsole.log(px.a);"
        ));
    }
    // After ProxyCreate: the trap replaced, deleted, stored under an unknown
    // key, and the handler handed to unknown code.
    for late in [
        "h.get = undefined;",
        "delete h.get;",
        "h[String(external(0))] = 1;",
        "external(h);",
    ] {
        forwards(&format!(
            "{GET_T}\nconst h: any = {{ {trap} }};\nconst px: any = new Proxy(t, h);\n{late}\nconsole.log(px.a);"
        ));
        forwards(&format!(
            "{GET_T}\nconst h: any = {{ {trap} }};\nconst px: any = new Proxy(t, h);\nconsole.log(px.a);\n{late}"
        ));
    }
    // A trap added later: the read before it forwarded.
    forwards(&format!(
        "{GET_T}\nconst h: any = {{}};\nconst px: any = new Proxy(t, h);\nconsole.log(px.a);\nh.get = function (t: any, k: any) {{ return 7; }};"
    ));
    // A second Proxy of the same target with no trap; a Proxy of the Proxy.
    forwards(&format!(
        "{GET_T}\nconst px: any = new Proxy(t, {{ {trap} }});\nconst q: any = new Proxy(t, {{}});\nconsole.log(px.a, q.a);"
    ));
    forwards(&format!(
        "{GET_T}\nconst q: any = new Proxy(t, {{}});\nconst px: any = new Proxy(q, {{ has(t: any, k: any) {{ return true; }} }});\nconsole.log(px.a);"
    ));
    // The trap of another operation closes no arm of this one.
    forwards(&format!(
        "{GET_T}\nconst px: any = new Proxy(t, {{ set(t: any, k: any, v: any, r: any) {{ return true; }} }});\nconsole.log(px.a);"
    ));
    // A trap that forwards by itself.
    forwards(&format!(
        "{GET_T}\nconst px: any = new Proxy(t, {{ get(t: any, k: any, r: any) {{ return Reflect.get(t, k, r); }} }});\nconsole.log(px.a);"
    ));
}

/// Nothing is decided by "no trap seen yet": the facts are the same in
/// every solve order.
#[test]
fn the_arm_is_the_same_in_every_order() {
    use crate::model::WlOrder;
    let trap = "get(t: any, k: any, r: any) { return 7; }";
    let closed =
        format!("{GET_T}\nconst px: any = new Proxy(t, {{ {trap} }});\nconsole.log(px.a);");
    let open = format!(
        "{GET_T}\nconst h: any = {{ {trap} }};\nconst px: any = new Proxy(t, h);\nconsole.log(px.a);\nif (cond) delete h.get;"
    );
    for order in [
        WlOrder::Fifo,
        WlOrder::Lifo,
        WlOrder::Shuffle(7),
        WlOrder::Shuffle(1),
        WlOrder::Shuffle(2),
    ] {
        let cfg = || FactsConfig {
            wl_order: Some(order),
            ..FactsConfig::default()
        };
        assert!(proven_with(&closed, cfg()), "{order:?}");
        assert!(!proven_with(&open, cfg()), "{order:?}");
    }
}
