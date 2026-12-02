//! EXPTOP1 rule KEY-SYM (with SYMKEY-VAL): a computed store whose key is a
//! Symbol and nothing else (`globalThis[Symbol.for(`@next/${name}`)] = v`,
//! next/dist/server/app-render/async-local-storage.js) writes the one
//! Symbol-keyed property (ECMA-262 7.1.19 ToPropertyKey keeps a Symbol,
//! 10.1.9 OrdinarySet), which no String name spells. `Symbol.for(key)` is
//! a Symbol (20.4.2.2). Before, the key read as any primitive, the store
//! took the any-key path, and on the global object that is a write of every
//! global binding by unmodeled code: `Object`, `Math`, ... read ⊤ (nextjs:
//! the `Object.defineProperty(exports, ...)` of every CJS module was a call
//! of ⊤, so every module's `exports` escaped and its trailer's
//! `Object.assign(exports.default, exports)` spread ⊤ and the realm's
//! `Object` into ~470 targets).
//! RED: global binding reads after such a store stay the realm's. KEEP: the
//! stored value reaches a read under an unknown key and under a registry
//! symbol it may be; a String key of no shape still names every binding.
use super::*;
use perry_hir::Module;

fn hirs(src: &str) -> Vec<(String, Module)> {
    let path = "a.ts".to_string();
    let module = perry_parser::parse_typescript(src, &path).expect("parses");
    let hir = perry_hir::lower_module(&module, "a", &path).expect("lowers");
    vec![(path, hir)]
}

fn facts(src: &str) -> ProgramFacts {
    let h = hirs(src);
    let list: Vec<(String, &Module)> = h.iter().map(|(p, m)| (p.clone(), m)).collect();
    let cfg = FactsConfig {
        max_work: Some(50_000_000),
        ..Default::default()
    };
    crate::compute(&list, &cfg)
}

/// The reads of `key` in `use` (at or after its byte offset).
fn reads(pf: &ProgramFacts, src: &str, key: &str) -> Vec<(crate::Verdict, Vec<String>)> {
    let from = src.find("function use").expect("use");
    let mi = pf
        .module_paths
        .iter()
        .position(|p| p == "a.ts")
        .expect("a.ts") as u32;
    pf.sites
        .iter()
        .filter(|s| s.module == mi && s.key == key && !s.is_call && s.byte_offset as usize >= from)
        .map(|s| (s.verdict.clone(), s.receivers.clone()))
        .collect()
}

fn proven(v: &crate::Verdict) -> bool {
    !matches!(v, crate::Verdict::No(_) | crate::Verdict::Throws)
}

const HEAD: &str = "class V { x: number; constructor() { this.x = 1; } }\n\
class W { y: number; constructor() { this.y = 2; } }\n";

fn global_reads_proven(store: &str) {
    let src = format!(
        "{HEAD}{store}\n\
function use() {{ const ks = Object.keys; console.log(ks.length); const ma = Math.abs; console.log(ma.length); }}\n\
use();\n"
    );
    let pf = facts(&src);
    for key in ["keys", "abs"] {
        let r = reads(&pf, &src, key);
        assert!(!r.is_empty() && r.iter().all(|(v, _)| proven(v)), ".{key}: {r:?}");
    }
}

#[test]
fn keysym_symbol_for_template_store_keeps_global_bindings() {
    global_reads_proven(
        "function reg(name: string): any {\n\
  const key = Symbol.for(`@app/${name}@1`);\n\
  const g: any = globalThis;\n\
  return g[key] ??= new V();\n\
}\n\
reg(\"a\");",
    );
}

#[test]
fn keysym_returned_symbol_store_keeps_global_bindings() {
    global_reads_proven(
        "function sk(n: string) { return Symbol.for(n); }\n\
function put(n: string, v: any) { const g: any = globalThis; g[sk(n)] = v; }\n\
put(\"a\", new W());",
    );
}

/// The stored value reaches a read under the same unknown Symbol key.
#[test]
fn keysym_value_reaches_unknown_key_read() {
    let src = format!(
        "{HEAD}function put(n: string) {{ const g: any = globalThis; g[Symbol.for(`t${{n}}`)] = new W(); }}\n\
put(\"a\");\n\
function get(n: string): any {{ const g: any = globalThis; return g[Symbol.for(`t${{n}}`)]; }}\n\
function use() {{ const w = get(\"a\"); console.log(w.y); }}\n\
use();\n"
    );
    let pf = facts(&src);
    let r = reads(&pf, &src, "y");
    assert!(!r.is_empty() && r.iter().all(|(_, rs)| rs.iter().any(|x| x.contains("a.ts:W"))), ".y: {r:?}");
}

/// The stored value reaches a read under a registry symbol the unknown
/// Symbol key may be (`Symbol.for("ta")`).
#[test]
fn keysym_value_reaches_registry_symbol_read() {
    let src = format!(
        "{HEAD}function put(n: string) {{ const g: any = globalThis; g[Symbol.for(`t${{n}}`)] = new W(); }}\n\
put(\"a\");\n\
function use() {{ const g: any = globalThis; const w = g[Symbol.for(\"ta\")]; console.log(w.y); }}\n\
use();\n"
    );
    let pf = facts(&src);
    let r = reads(&pf, &src, "y");
    assert!(!r.is_empty() && r.iter().all(|(v, rs)| proven(v) && rs.iter().any(|x| x.contains("a.ts:W"))), ".y: {r:?}");
}

/// A String key of no shape still names every global binding: the value it
/// stores reaches the read of `Object`.
#[test]
fn keysym_string_key_store_still_names_bindings() {
    let src = format!(
        "{HEAD}function put(n: string) {{ const g: any = globalThis; g[n] = new W(); }}\n\
put(\"Object\");\n\
function use() {{ const o: any = Object; console.log(o.y); }}\n\
use();\n"
    );
    let pf = facts(&src);
    let r = reads(&pf, &src, "y");
    assert!(!r.is_empty() && r.iter().all(|(v, rs)| proven(v) && rs.iter().any(|x| x.contains("a.ts:W"))), ".y: {r:?}");
}

/// A Symbol key that may be `Symbol.iterator` names the iteration
/// protocol's lookup (a named read of a well-known symbol): `for-of` over
/// the object calls the generator stored under it.
#[test]
fn keysym_store_may_be_well_known_symbol() {
    let src = format!(
        "{HEAD}function pick(n: string): symbol {{ return n.length > 1 ? Symbol.iterator : Symbol.for(n); }}\n\
function* gen() {{ yield new W(); }}\n\
const o: any = {{}};\n\
o[pick(\"ab\")] = gen;\n\
function use() {{ for (const w of o) {{ console.log(w); }} }}\n\
use();\n"
    );
    let h = hirs(&src);
    let pf = facts(&src);
    let id = h[0].1.functions.iter().find(|f| f.name == "gen").expect("gen").id;
    assert!(pf.body_reach.bodies.iter().any(|(_, i, _)| *i == id), "gen must run");
}
