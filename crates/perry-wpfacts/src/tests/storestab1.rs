//! STORESTAB1 rule STORE-DEL: a named store onto an object made HARD only by
//! value-free marks (deletes, named data definitions, rule D1). A delete
//! removes one own key or nothing (ECMA-262 13.5.1.2, OrdinaryDelete
//! 10.1.10): no value, no accessor, no [[Prototype]] write, no change of
//! extensibility. So every key is own writable data or absent (a key a data
//! descriptor defined excepted), and 10.1.9.2 OrdinarySetWithOwnDescriptor
//! sets it in place or creates it (step 2.c-e) with no user code: rule A's
//! `Verdict::KnownObjectStore`, no slot (codegen keeps the generic store).
//! The shape is three.js `WebGLProperties` `{}` maps with `WebGLTextures`
//! `disposeEvent` (`delete renderTargetProperties.__boundDepthTexture`).
use super::*;

fn one(src: &str) -> ProgramFacts {
    let path = "t.ts".to_string();
    let module = perry_parser::parse_typescript(src, &path).expect("parses");
    let hir = perry_hir::lower_module(&module, "t", &path).expect("lowers");
    crate::compute(&[(path, &hir)], &FactsConfig::default())
}

/// The verdicts of the stores of `key`, in source order.
fn stores(pf: &ProgramFacts, key: &str) -> Vec<String> {
    let mut s: Vec<_> = pf
        .sites
        .iter()
        .filter(|s| s.key == key && s.access.is_store())
        .collect();
    s.sort_by_key(|s| (s.module, s.byte_offset));
    let v: Vec<String> = s.iter().map(|s| format!("{:?}", s.verdict)).collect();
    eprintln!("STORESTAB1 {key}: {v:?}");
    v
}

fn known(v: &[String]) -> bool {
    !v.is_empty() && v.iter().all(|v| v == "KnownObjectStore")
}

fn refused(v: &[String]) -> bool {
    !v.is_empty() && v.iter().all(|v| v.starts_with("No"))
}

/// The WebGLProperties map: named stores in one function, two named deletes
/// in another, stores again after the deletes.
const MAP: &str = "function props(): any { return {}; }\nconst p: any = props();\nfunction fill(q: any): void { q.__webglFramebuffer = 1; q.__version = 2; q.__boundDepthTexture = 3; q.__depthDisposeCallback = 4; }\nfill(p);\nfunction dispose(q: any): void { delete q.__boundDepthTexture; delete q.__depthDisposeCallback; }\ndispose(p);\nfunction again(q: any): void { q.__boundDepthTexture = 5; q.__version = 6; }\nagain(p);\n";

/// RED on main: every store onto the map, of a deleted key or another,
/// sets own data or creates it.
#[test]
fn storestab1_stores_onto_a_map_with_named_deletes_set_data() {
    let pf = one(&format!("{MAP}console.log(p.__version);\n"));
    for k in [
        "__webglFramebuffer",
        "__version",
        "__boundDepthTexture",
        "__depthDisposeCallback",
    ] {
        let v = stores(&pf, k);
        assert!(known(&v), "{k}: a value-free mark keeps rule A: {v:?}");
    }
}

/// RED on main: a delete under a String of unknown content (deleteAttribute).
#[test]
fn storestab1_stores_after_a_computed_delete_set_data() {
    let src = "function attrs(): any { return {}; }\nconst a: any = attrs();\nfunction set(o: any): void { o.position = 1; o.normal = 2; }\nset(a);\nconst name: string = String(Date.now());\nfunction del(o: any, n: string): void { delete o[n]; }\ndel(a, name);\nset(a);\nconsole.log(a.position, a.normal);\n";
    let pf = one(src);
    for k in ["position", "normal"] {
        let v = stores(&pf, k);
        assert!(known(&v), "{k}: {v:?}");
    }
}

/// Soundness: an accessor definition is no value-free mark (it seeds the
/// object): a store may call its setter.
#[test]
fn storestab1_an_accessor_define_keeps_refusing() {
    let src = format!(
        "{MAP}Object.defineProperty(p, \"__version\", {{ set(v: any) {{ console.log(v); }} }});\nconsole.log(p.__webglFramebuffer);\n"
    );
    let pf = one(&src);
    let v = stores(&pf, "__version");
    assert!(refused(&v), "a setter may run: {v:?}");
}

/// Soundness: a named data definition may make its key non-writable: the
/// store of that key stays refused (the others keep rule A).
#[test]
fn storestab1_a_data_defined_key_keeps_refusing() {
    let src = format!(
        "{MAP}Object.defineProperty(p, \"__version\", {{ value: 9, writable: false }});\nconsole.log(p.__version);\n"
    );
    let pf = one(&src);
    let v = stores(&pf, "__version");
    assert!(refused(&v), "the definition decides writability: {v:?}");
    let w = stores(&pf, "__webglFramebuffer");
    assert!(known(&w), "another key: {w:?}");
}

/// Soundness: freeze is no value-free mark (the object stops being
/// extensible and its keys writable).
#[test]
fn storestab1_freeze_keeps_refusing() {
    let src = format!("{MAP}Object.freeze(p);\nconsole.log(p.__version);\n");
    let pf = one(&src);
    for k in ["__version", "__boundDepthTexture"] {
        let v = stores(&pf, k);
        assert!(refused(&v), "{k}: frozen: {v:?}");
    }
}

/// Soundness: a deleted own key unshadows the chain: a setter on a
/// prototype of the object runs for the store; it stays refused.
#[test]
fn storestab1_a_chain_setter_keeps_refusing() {
    let src = "const proto: any = { set k(v: any) { console.log(v); } };\nfunction mk(): any { return Object.create(proto); }\nconst o: any = mk();\nfunction put(q: any): void { q.k = 1; }\nput(o);\nfunction del(q: any): void { delete q.j; }\ndel(o);\nconsole.log(o.k);\n";
    let pf = one(src);
    let v = stores(&pf, "k");
    assert!(
        v.iter().all(|v| v != "KnownObjectStore"),
        "a setter runs: {v:?}"
    );
}

/// Soundness, no delete: the map's `{}` template has no `__version` at
/// birth, so the definition is rule D2 (`defined_keys`), which marks no
/// HARD. The stores of `__version` stay refused (the one after the
/// definition throws in strict code: 10.1.9.2 step 2.a, 6.2.5.6 step
/// 3.h), also through R9STORE1's one-literal arm (`literal_store`).
#[test]
fn storestab1_a_data_defined_key_keeps_refusing_without_a_delete() {
    let src = "function props(): any { return {}; }\nconst p: any = props();\nfunction fill(q: any): void { q.__webglFramebuffer = 1; q.__version = 2; q.__boundDepthTexture = 3; q.__depthDisposeCallback = 4; }\nfill(p);\nObject.defineProperty(p, \"__version\", { value: 9, writable: false });\nfunction again(q: any): void { q.__boundDepthTexture = 5; q.__version = 6; }\nagain(p);\nconsole.log(p.__version);\n";
    let pf = one(src);
    let v = stores(&pf, "__version");
    assert!(refused(&v), "the definition decides writability: {v:?}");
    let w = stores(&pf, "__webglFramebuffer");
    assert!(known(&w), "another key: {w:?}");
}

/// R-DEL-HOLE: a store of a deleted layout key claims no slot (the key is
/// present-unknown: the runtime fill decides in place, fill-last or the
/// overflow append), on a literal with birth keys too.
#[test]
fn a_store_of_a_deleted_layout_key_claims_no_slot() {
    let src = "function mk(i: number): any { return { a: i, b: i + 1 }; }\nconst o: any = mk(1);\nfunction drop(q: any): void { delete q.b; }\nfunction put(q: any): void { q.b = 5; q.a = 6; }\nput(o); drop(o); put(o);\nconsole.log(o.a, o.b);\n";
    let pf = one(src);
    assert!(known(&stores(&pf, "b")), "{}", pf.dump_text());
    let a = stores(&pf, "a");
    assert!(
        a.iter().all(|v| v.starts_with("T0")),
        "{a:?}\n{}",
        pf.dump_text()
    );
}
