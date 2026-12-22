//! OWNABS1: "own data or absent" holds for an object made HARD only by
//! deletes (and named data definitions, rule D1). A delete removes one own
//! key or nothing (ECMA-262 13.5.1.2, OrdinaryDelete 10.1.10): it stores no
//! value, installs no accessor and leaves [[Prototype]] alone, so after any
//! number of deletes every key k of the object is an own data property or
//! absent (OrdinaryGet 10.1.8.1 then reads the chain): the token claim of
//! `Verdict::OwnDataOrAbsent`, which names no slot. The shape is three.js
//! `WebGLTextures` `disposeEvent` (`delete renderTargetProperties.
//! __boundDepthTexture`, `.__depthDisposeCallback`) on the shared
//! `WebGLProperties` `{}` map, and `BufferGeometry.deleteAttribute`
//! (`delete this.attributes[name]`).
use super::*;

fn one(src: &str) -> ProgramFacts {
    let path = "t.ts".to_string();
    let module = perry_parser::parse_typescript(src, &path).expect("parses");
    let hir = perry_hir::lower_module(&module, "t", &path).expect("lowers");
    crate::compute(&[(path, &hir)], &FactsConfig::default())
}

/// The verdicts of the reads of `key`, in source order.
fn reads(pf: &ProgramFacts, key: &str) -> Vec<String> {
    let mut s: Vec<_> = pf
        .sites
        .iter()
        .filter(|s| s.key == key && !s.is_call && !s.access.is_store())
        .collect();
    s.sort_by_key(|s| (s.module, s.byte_offset));
    let v: Vec<String> = s
        .iter()
        .map(|s| format!("{:?} {:?}", s.verdict, s.receivers))
        .collect();
    eprintln!("OWNABS1 {key}: {v:?}");
    v
}

fn own_or_absent(v: &[String]) -> bool {
    !v.is_empty() && v.iter().all(|v| v.starts_with("OwnDataOrAbsent"))
}

/// DEL-KEY on laid-out literals: named deletes of keys the `{}` map's layout
/// holds (its late keys, R-LATE-SLOTS) are no HARD mark, so the map keeps its
/// layout and each read is a slot read of a reserved slot: the hole (absent,
/// [[Get]] climbs the chain) or the key's own data value.
fn reserved_slot(v: &[String]) -> bool {
    !v.is_empty() && v.iter().all(|v| v.starts_with("T0Mono"))
}

/// A `{}` map filled by named stores in a function the program calls
/// (the WebGLProperties template), two named deletes in another.
const MAP: &str = "function props(): any { return {}; }\nconst p: any = props();\nfunction fill(q: any): void { q.__webglFramebuffer = 1; q.__version = 2; q.__boundDepthTexture = 3; q.__depthDisposeCallback = 4; }\nfill(p);\nfunction dispose(q: any): void { delete q.__boundDepthTexture; delete q.__depthDisposeCallback; }\ndispose(p);\n";

/// Keys the deletes do not name: own data (the stored values) or absent.
#[test]
fn ownabs1_read_of_another_key_after_named_deletes_is_own_data_or_absent() {
    let src = format!("{MAP}console.log(p.__webglFramebuffer, p.__version);\n");
    let pf = one(&src);
    for k in ["__webglFramebuffer", "__version"] {
        let v = reads(&pf, k);
        assert!(reserved_slot(&v), "{k}: reserved slot read: {v:?}");
    }
}

/// The deleted keys themselves: absent after the delete, own data before.
#[test]
fn ownabs1_read_of_a_deleted_key_is_own_data_or_absent() {
    let src = format!("{MAP}console.log(p.__boundDepthTexture, p.__depthDisposeCallback);\n");
    let pf = one(&src);
    for k in ["__boundDepthTexture", "__depthDisposeCallback"] {
        let v = reads(&pf, k);
        assert!(reserved_slot(&v), "{k}: reserved slot read: {v:?}");
    }
}

/// A delete under a String of unknown content (deleteAttribute) removes
/// some own key or none: the named reads stay own data or absent.
#[test]
fn ownabs1_read_after_a_computed_delete_is_own_data_or_absent() {
    let src = "function attrs(): any { return {}; }\nconst a: any = attrs();\nfunction set(o: any): void { o.position = 1; o.normal = 2; }\nset(a);\nconst name: string = String(Date.now());\nfunction del(o: any, n: string): void { delete o[n]; }\ndel(a, name);\nconsole.log(a.position, a.normal);\n";
    let pf = one(src);
    for k in ["position", "normal"] {
        let v = reads(&pf, k);
        assert!(own_or_absent(&v), "{k}: own data or absent: {v:?}");
    }
}

/// Soundness: a later defineProperty with an accessor under the key is
/// no value-free mark (it seeds the object): the read stays refused.
#[test]
fn ownabs1_an_accessor_define_after_the_deletes_keeps_refusing() {
    let src = format!(
        "{MAP}Object.defineProperty(p, \"__version\", {{ get(): any {{ return 7; }} }});\nconsole.log(p.__version, p.__webglFramebuffer);\n"
    );
    let pf = one(&src);
    for k in ["__version", "__webglFramebuffer"] {
        let v = reads(&pf, k);
        assert!(
            !v.is_empty() && !own_or_absent(&v),
            "{k}: an accessor may run: {v:?}"
        );
    }
}

/// Soundness: a defineProperty under a computed key after the deletes may
/// install an accessor under any key: every read stays refused.
#[test]
fn ownabs1_a_computed_define_after_the_deletes_keeps_refusing() {
    let src = format!(
        "{MAP}const n: string = String(Date.now());\nObject.defineProperty(p, n, {{ get(): any {{ return 7; }} }});\nconsole.log(p.__webglFramebuffer);\n"
    );
    let v = reads(&one(&src), "__webglFramebuffer");
    assert!(
        !v.is_empty() && !own_or_absent(&v),
        "an accessor may run: {v:?}"
    );
}

/// Soundness: a key the chain holds is not "own data or absent"
/// (absent, the read finds the prototype's member).
#[test]
fn ownabs1_a_deleted_key_the_chain_holds_keeps_refusing() {
    let src = format!("{MAP}p.toString = 5;\ndelete p.toString;\nconsole.log(p.toString);\n");
    let v = reads(&one(&src), "toString");
    assert!(
        !v.is_empty() && !own_or_absent(&v),
        "the chain holds toString: {v:?}"
    );
}
