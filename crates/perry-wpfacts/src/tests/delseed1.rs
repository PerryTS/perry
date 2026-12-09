//! DELSEED1: a delete stores no value (ECMA-262 13.5.1.2, OrdinaryDelete
//! 10.1.10): it may make an own key of the object absent, never present,
//! and never gives one a new value. An object made HARD by deletes alone
//! keeps its fields' values: a later read of a deleted key finds it absent
//! (`undefined`, or the member the chain holds, OrdinaryGet 10.1.8.1),
//! never a Number, a String, a BigInt or a Symbol nobody stored. The shape
//! is three.js `BufferGeometry.deleteAttribute` (`delete
//! this.attributes[name]`) beside `WebGLRenderer` reading
//! `geometry.attributes[name]`.
use super::*;

fn one(src: &str) -> ProgramFacts {
    let path = "t.ts".to_string();
    let module = perry_parser::parse_typescript(src, &path).expect("parses");
    let hir = perry_hir::lower_module(&module, "t", &path).expect("lowers");
    crate::compute(&[(path, &hir)], &FactsConfig::default())
}

/// The verdicts and receivers of the reads of `key`, in source order.
fn reads(pf: &ProgramFacts, key: &str) -> Vec<String> {
    let mut s: Vec<_> = pf
        .sites
        .iter()
        .filter(|s| s.key == key && !s.is_call)
        .collect();
    s.sort_by_key(|s| (s.module, s.byte_offset));
    let v: Vec<String> = s
        .iter()
        .map(|s| format!("{:?} {:?}", s.verdict, s.receivers))
        .collect();
    eprintln!("DELSEED1 {key}: {v:?}");
    v
}

fn proven(v: &[String]) -> bool {
    !v.is_empty()
        && v.iter()
            .all(|v| v.starts_with("T0Mono") || v.starts_with("T0Set"))
}

const CLS: &str = "class A { k = 1; }\nclass B { k = 2; }\nconst g: any = { position: new A(), normal: new B() };\nconst name: string = String(Date.now());\n";

/// A delete under a key of unknown content, then a read of the object's
/// values under a computed key: each holds A or B, a member the chain
/// holds under that key, or is absent; no primitive the program never
/// stored there.
#[test]
fn delseed1_computed_read_after_computed_delete_holds_only_stored_values() {
    let src = format!(
        "{CLS}function del(n: string): void {{ delete g[n]; }}\ndel(name);\nconst a = g[name];\nif (a !== undefined) {{ console.log(a.k); }}\n"
    );
    let v = reads(&one(&src), "k");
    assert!(
        !v.is_empty() && v.iter().all(|v| !v.contains("primitive beside an object")),
        "a holds no primitive: {v:?}"
    );
}

/// A named delete makes the object HARD too: the other key keeps its value.
#[test]
fn delseed1_named_read_after_named_delete_holds_only_stored_values() {
    let src = format!(
        "{CLS}delete g.normal;\nconst a = g.position;\nif (a !== undefined) {{ console.log(a.k); }}\n"
    );
    let v = reads(&one(&src), "k");
    assert!(proven(&v), "a holds A only: {v:?}");
}

/// Soundness: a value stored under a computed key still reaches the read
/// after the delete (the store, not the delete, writes it).
#[test]
fn delseed1_a_computed_store_beside_the_delete_still_counts() {
    let src = format!(
        "{CLS}function del(n: string): void {{ delete g[n]; }}\ndel(name);\ng[name] = 5;\nconst a = g[name];\nif (a !== undefined) {{ console.log(a.k); }}\n"
    );
    let v = reads(&one(&src), "k");
    assert!(!proven(&v), "a may be the stored 5: {v:?}");
}

/// Soundness: a defineProperty under a computed key after the delete may
/// install an accessor or any value: its seed still comes (rule D1 order).
#[test]
fn delseed1_a_computed_define_after_the_delete_still_seeds() {
    let src = format!(
        "{CLS}function del(n: string): void {{ delete g[n]; }}\ndel(name);\nObject.defineProperty(g, name, {{ get(): any {{ return 7; }} }});\nconst a = g[name];\nif (a !== undefined) {{ console.log(a.k); }}\n"
    );
    let v = reads(&one(&src), "k");
    assert!(!proven(&v), "a may be anything the definition gives: {v:?}");
}

/// Soundness (GUARDS3 shadow proof): a delete under a computed key on a
/// class prototype may remove any method there: the class keeps an
/// any-key blocker on its prototype.
#[test]
fn delseed1_a_delete_on_a_class_prototype_keeps_the_shadow_blocker() {
    let src = "class P { m(): number { return 1; } }\nconst p = new P();\nconst n: string = String(Date.now());\ndelete (P.prototype as any)[n];\nconsole.log(p.m());\n";
    let pf = one(src);
    let any = pf.shadow_writes.values().any(|w| w.proto_any.is_some());
    eprintln!("DELSEED1 shadow: {:?}", pf.shadow_writes);
    assert!(any, "P.prototype may lose any key: {:?}", pf.shadow_writes);
}
