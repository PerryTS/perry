//! KEY-SYM-CHAIN: a computed read or call whose key holds only Symbols
//! looks up those Symbols on each link of the chain (ECMA-262 7.1.19
//! ToPropertyKey keeps a Symbol; 10.1.8.1 OrdinaryGet), never a
//! number-named field: those are String-keyed (6.1.7). pino tools.js
//! asChindings: `instance[formattersSym]` on a child logger
//! (`Object.create(parent)`) read the parent's fields that levels.js wrote
//! under for-in String keys (`this[key] = noop`). A key that may hold a
//! String still reads them. `PERRY_FACTS_SYMCHAIN=0`: off.
use super::*;

fn v(src: &str) -> crate::derive::KindFact {
    let pf = facts_with(src, interp_cfg());
    field(tmpl(&pf, "R"), "v").kind.clone()
}

const PRE: &str = "class R { v: any; constructor(v: any) { this.v = v; } }\n\
function noop(): any { return undefined; }\n\
function mk(): any { return { tag: 1 }; }\n\
const K = Symbol('k');\n\
const values: any = { a: 1 };\n\
values[String(Date.now())] = 2;\n\
const parent: any = {};\n\
for (const key in values) { parent[key] = noop; }\n";

fn src(store: &str, read: &str) -> String {
    format!(
        "{PRE}{store}\nconst child: any = Object.create(parent);\nfunction pick(o: any, k: any): any {{ return {read}; }}\nconst r = new R(pick(child, K));\nconsole.log(r.v);\n"
    )
}

#[test]
fn a_symbol_key_reads_no_string_keyed_field_of_the_chain() {
    let k = v(&src("parent[K] = mk();", "o[k]"));
    eprintln!("load {k:?}");
    assert!(!k.top && k.funcs == 0 && k.builtin_objs == 0, "load {k:?}");
}

#[test]
fn a_symbol_key_calls_no_string_keyed_method_of_the_chain() {
    let k = v(&src("parent[K] = function () { return mk(); };", "o[k]()"));
    eprintln!("call {k:?}");
    assert!(
        !k.top && k.funcs == 0 && k.prims & crate::model::prim::UNDEF == 0,
        "call {k:?}"
    );
}

/// Control: a key that may be a String still reads the number-named
/// fields of the chain (a String may spell "0").
#[test]
fn a_string_key_still_reads_the_chain() {
    let s = format!(
        "{PRE}parent[K] = mk();\nconst child: any = Object.create(parent);\nfunction pick(o: any, k: any): any {{ return o[k]; }}\nconst r = new R(pick(child, String(Date.now())));\nconsole.log(r.v);\n"
    );
    let k = v(&s);
    eprintln!("string {k:?}");
    assert!(k.top || k.funcs > 0, "string {k:?}");
}
