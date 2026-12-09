//! CASCADE44 rule DEL-SYM-WALK (ECMA-262 7.1.19 ToPropertyKey keeps a
//! Symbol; 10.1.10 OrdinaryDelete removes only the own property the key
//! names; 14.7.5.9 EnumerateObjectProperties and 7.3.23 yield String keys
//! only): `delete o[k]` whose key holds Symbols only takes no key a for-in
//! or `Object.keys` walk of `o` gives, so the walk's enumerable read
//! `o[key]` keeps reading the enumerable keys alone (B-del, `enum_kept`).
//! pino-std-serializers err.js tags `err[seen] = undefined` (`seen` a
//! Symbol), copies `_err[key] = err[key]` in a for-in and ends with
//! `delete err[seen]`: the delete made the walk's read of an array `err`
//! read every Array.prototype method (E7DEL2 keeps no array), and
//! `_err.getTime()` called them. `PERRY_FACTS_DELSYM=0`: off.
use super::*;

fn one(src: &str) -> ProgramFacts {
    let path = "t.ts".to_string();
    let module = perry_parser::parse_typescript(src, &path).expect("parses");
    let hir = perry_hir::lower_module(&module, "t", &path).expect("lowers");
    crate::compute(&[(path, &hir)], &FactsConfig::default())
}

fn recv(pf: &ProgramFacts, key: &str) -> String {
    let v: Vec<String> = pf
        .sites
        .iter()
        .filter(|s| s.key == key)
        .map(|s| format!("{:?} {:?}", s.verdict, s.receivers))
        .collect();
    eprintln!("DELSYM {key}: {v:?}");
    assert!(!v.is_empty(), "no site of {key}");
    v.join(" | ")
}

fn has_member(r: &str) -> bool {
    r.contains("ArrayProto")
        || r.contains("Array.prototype.")
        || r.contains("ObjectProtoMethod")
        || r.contains("Object.prototype.")
}

/// err.js's shape on an array. Node v26.12.1: `number number object`.
fn src(key: &str) -> String {
    format!(
        "const seen = {key};\n\
         function ser(err: any) {{\n\
           err[seen] = undefined;\n\
           const out: any = {{}};\n\
           for (const k in err) {{ const val = err[k]; out[k] = val; console.log(typeof val, val.wq); }}\n\
           delete err[seen];\n\
           return out;\n\
         }}\n\
         ser([1, 2, {{ d: null }}]);\n"
    )
}

#[test]
fn a_symbol_keyed_delete_keeps_the_walk_read_of_an_array() {
    let pf = one(&src("Symbol(\"circular-ref-tag\")"));
    let r = recv(&pf, "wq");
    assert!(!has_member(&r), "{r}");
}

/// RED twin: a key of unknown String content may name an index the walk
/// gives: the read after the delete reads the chain.
#[test]
fn a_string_keyed_delete_still_reads_the_chain() {
    let pf = one(&src("String(Math.random())"));
    let r = recv(&pf, "wq");
    assert!(has_member(&r), "{r}");
}

/// A key that may be a Symbol or a String takes the delete under any key.
#[test]
fn a_symbol_or_string_key_still_reads_the_chain() {
    let pf = one(&src(
        "Math.random() < 2 ? Symbol(\"t\") : String(Math.random())",
    ));
    let r = recv(&pf, "wq");
    assert!(has_member(&r), "{r}");
}
