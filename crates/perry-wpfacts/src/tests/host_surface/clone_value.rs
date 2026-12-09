//! CLONEVAL: a host-surface manifest describes a structured clone (HTML
//! 2.7.3 StructuredSerialize, 2.7.6 StructuredDeserialize) exactly. The
//! test provider gets a pool `posted` and, on `Node.prototype`:
//! - `post(v)`: `coerce(arg(0), clone)` (the poster's side: getters on the
//!   posted graph run at this call; a DataCloneError is a `DOMException`
//!   among its `throws`), then `v` stored into `posted`;
//! - `serialize(v)`: the poster's side only;
//! - the getter `received`: `clone(pool(posted))`, a fresh copy;
//! - the getter `data`: `clone(any)`, what a sender outside the program
//!   posted;
//! - `external()`: `clone({any: [Text.prototype]})`, the same with a
//!   serializable platform interface.

use super::*;
use crate::model::prim;

/// `T_DOM` with the members above on `Node.prototype`.
fn manifest() -> String {
    let get = |key: &str, ret: &str| {
        format!(
            r#"{{"key":"{key}","kind":"accessor","attributes":6,"get":{{"entry":{{"operation":"kGet_{key}"}},"effects":[{{"returns":{ret}}}],"throws":["perry-realm:TypeError"]}}}},"#
        )
    };
    let coerce = r#"{"coerce":{"slot":{"root":{"arg":0}},"protocol":"clone"}}"#;
    let undef = r#"{"returns":{"prim":["undefined"]}}"#;
    let members = format!(
        r#"{{"key":"post","kind":"method","attributes":7,"length":1,"entry":{{"operation":"kOp_post"}},"args":[{{"name":"message","idl":"any"}}],"effects":[{coerce},{{"stores":{{"src":{{"root":{{"arg":0}}}},"dst":{{"root":{{"pool":"posted"}}}}}}}},{undef}],"throws":["perry-realm:TypeError","DOMException"]}},{{"key":"serialize","kind":"method","attributes":7,"length":1,"entry":{{"operation":"kOp_serialize"}},"args":[{{"name":"message","idl":"any"}}],"effects":[{coerce},{undef}],"throws":["DOMException"]}},{received}{data}{{"key":"external","kind":"method","attributes":7,"length":0,"entry":{{"operation":"kOp_external"}},"effects":[{{"returns":{{"clone":{{"any":["Text.prototype"]}}}}}}],"throws":[]}},{{"key":"removeChild","#,
        received = get("received", r#"{"clone":{"root":{"pool":"posted"}}}"#),
        data = get("data", r#"{"clone":"any"}"#),
    );
    let text = T_DOM
        .replace(
            r#"{"name":"timers"}]"#,
            r#"{"name":"timers"},{"name":"posted"}]"#,
        )
        .replacen(r#"{"key":"removeChild","#, &members, 1);
    assert_ne!(text, T_DOM);
    text
}

fn facts(src: &str) -> ProgramFacts {
    let text = manifest();
    let host =
        crate::host::load(&[("t-dom.json", &text)], "macos").expect("the test provider loads");
    let mut cfg = FactsConfig {
        host: Some(host),
        ..FactsConfig::default()
    };
    cfg.max_work.get_or_insert(50_000_000);
    let module = perry_parser::parse_typescript(src, "t.ts").expect("parses");
    let hir = perry_hir::lower_module(&module, "t", "t.ts").expect("lowers");
    compute(&[("t.ts".to_string(), &hir)], &cfg)
}

/// The receivers, primitive kinds and ⊤ of the reads of `key`.
fn probe(pf: &ProgramFacts, key: &str) -> (Vec<String>, u16, bool) {
    let v: Vec<_> = pf.sites.iter().filter(|s| s.key == key).collect();
    assert!(!v.is_empty(), "no .{key} read\n{}", pf.dump_text());
    let (mut r, mut p, mut top) = (Vec::new(), 0u16, false);
    for s in v {
        r.extend(
            s.receivers
                .iter()
                .filter(|x| !x.starts_with("primitive:"))
                .cloned(),
        );
        p |= s.receiver_prims;
        top |= s.top;
    }
    r.sort();
    r.dedup();
    eprintln!(
        "CLONEVAL .{key}: recv {r:?} prims {} top {top}",
        prim::name(p)
    );
    (r, p, top)
}

fn has(rs: &[String], what: &str) -> bool {
    rs.iter().any(|r| r.contains(what))
}

const PRE: &str = r#"
const host: any = globalThis.document.createElement('div');
class C { tag = 1; m() { return this.tag; } }
"#;

/// A class instance comes back an ordinary object of `Object.prototype`
/// holding its own fields: never `C`'s instance or prototype, so `m` is not
/// reachable from the copy.
#[test]
fn a_posted_class_instance_comes_back_a_plain_object() {
    let pf = facts(&format!(
        "{PRE}host.post(new C());\nconst back: any = host.received;\nback.p1;\nback.tag.p2;\nback.m.p3;\n"
    ));
    let (r1, _, t1) = probe(&pf, "p1");
    assert!(!r1.is_empty() && !t1, "{r1:?}\n{}", pf.dump_text());
    assert!(!has(&r1, ":C"), "a copy is no C: {r1:?}");
    let (r2, p2, t2) = probe(&pf, "p2");
    assert!(
        p2 & prim::NUM != 0 && !t2 && r2.is_empty(),
        "tag is a number: {r2:?}"
    );
    // `m` lives on C.prototype, which the copy does not inherit.
    let (r3, p3, t3) = probe(&pf, "p3");
    assert!(!t3 && r3.is_empty(), "no method on the copy: {r3:?}");
    assert_eq!(p3 & !prim::UNDEF, 0, "only undefined: {}", prim::name(p3));
}

/// A Map comes back a fresh Map born at the clone, not the posted one.
#[test]
fn a_posted_map_comes_back_a_fresh_map() {
    let pf = facts(&format!(
        "{PRE}const src = new Map([[1, new C()]]);\nsrc.p0;\nhost.post(src);\nconst back: any = host.received;\nback.p1;\n"
    ));
    let (r0, _, _) = probe(&pf, "p0");
    let (r1, _, t1) = probe(&pf, "p1");
    assert!(!t1 && has(&r1, "Map"), "a Map: {r1:?}\n{}", pf.dump_text());
    assert!(
        r1.iter().all(|r| !r0.contains(r)),
        "never the source {r0:?}: {r1:?}"
    );
    assert!(!has(&r1, ":C"), "{r1:?}");
}

/// The poster's side runs the posted object's getters at the posting call:
/// the getter's `this` is the posted object.
#[test]
fn a_getter_on_the_posted_object_runs_at_serialize() {
    let pf = facts(&format!(
        "{PRE}const seen: any = {{ v: 0 }};\nconst o = {{ marker: 1, get g() {{ seen.v = this; return 2; }} }};\nhost.serialize(o);\nseen.v.p1;\n"
    ));
    let (r1, _, t1) = probe(&pf, "p1");
    assert!(
        !t1 && !r1.is_empty(),
        "the getter ran with this = o: {r1:?}\n{}",
        pf.dump_text()
    );
}

/// A function in the posted graph is a DataCloneError: the posting call
/// throws (host `throws` names are checked at load; the solver gives a
/// host call's throw the runtime's error object), and the copy holds no
/// function.
#[test]
fn a_function_in_the_posted_graph_is_a_data_clone_error() {
    let pf = facts(&format!(
        "{PRE}try {{ host.post({{ f: () => 1, n: 2 }}); }} catch (e: any) {{ e.p1; }}\nconst back: any = host.received;\nback.f.p2;\nback.n.p3;\n"
    ));
    let (r1, _, t1) = probe(&pf, "p1");
    assert!(
        !t1 && !r1.is_empty(),
        "the posting call throws: {r1:?}\n{}",
        pf.dump_text()
    );
    let (r2, p2, t2) = probe(&pf, "p2");
    assert!(!t2 && r2.is_empty(), "no function on the copy: {r2:?}");
    assert_eq!(p2 & !prim::UNDEF, 0, "{}", prim::name(p2));
    let (_, p3, _) = probe(&pf, "p3");
    assert!(p3 & prim::NUM != 0, "{}", prim::name(p3));
}

/// `clone(any)`: the root is exactly the clone tree (ordinary objects,
/// Arrays, the cloneable built-ins) and primitives but a Symbol. Nested
/// reads, named or computed, stay in the tree and what the built-ins
/// inherit: never ⊤, never a program object or function.
#[test]
fn clone_any_is_a_fresh_cloneable_graph() {
    let pf = facts(&format!(
        "{PRE}const k = String(Math.random());\nconst d: any = host.data;\nd.p1;\nd.a.b.c.p2;\nd[0].x.p3;\nd.q[k].p4;\n"
    ));
    let (r1, p1, t1) = probe(&pf, "p1");
    assert!(!t1, "the root is not ⊤\n{}", pf.dump_text());
    for what in [
        "json",
        "Array",
        "Map",
        "Set",
        "Date",
        "RegExp",
        "Error",
        "ArrayBuffer",
        "TypedArray",
    ] {
        assert!(has(&r1, what), "{what}: {r1:?}");
    }
    assert!(
        r1.iter().all(|r| r.contains("@call")),
        "only births of the call: {r1:?}"
    );
    assert_eq!(p1 & prim::SYMBOL, 0, "{}", prim::name(p1));
    assert!(
        p1 & prim::STR != 0 && p1 & prim::NUM != 0,
        "{}",
        prim::name(p1)
    );
    for key in ["p2", "p3", "p4"] {
        let (r, _, t) = probe(&pf, key);
        assert!(!t, ".{key} is not ⊤\n{}", pf.dump_text());
        assert!(has(&r, "Map") && has(&r, "json"), ".{key}: {r:?}");
        assert!(
            !has(&r, ":C") && !has(&r, "t.ts") && !has(&r, "Text"),
            ".{key}: {r:?}"
        );
    }
}

/// `clone({any: [Text.prototype]})`: the tree holds fresh `Text` platform
/// objects too, at any depth.
#[test]
fn clone_any_holds_the_listed_platform_objects() {
    let pf = facts(&format!(
        "{PRE}const d: any = host.external();\nd.p1;\nd.x.y.p2;\n"
    ));
    for key in ["p1", "p2"] {
        let (r, _, t) = probe(&pf, key);
        assert!(
            !t && has(&r, "Text.prototype"),
            ".{key}: {r:?}\n{}",
            pf.dump_text()
        );
        assert!(!has(&r, ":C"), ".{key}: {r:?}");
    }
}
