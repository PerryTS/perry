//! NXGROW7 rule D3: `Object.defineProperty(o, "k", d)` with an accessor
//! descriptor `d` (only get / set / enumerable / configurable) under a NAMED
//! key changes that one own property of `o` (ECMA-262 20.1.2.4 -> 10.1.6.3)
//! and writes no other key: `o` is HARD, but no unknown write reaches its
//! fields (`mark_hard_as` with no seed, as rule D1 for a data descriptor).
//! The getter is installed under `k` (`Cons::Accessor`) and runs on a read
//! of `k`. Before, the define seeded every primitive into `o`'s any-key
//! field and through it into every named field (nextjs: each
//! next/dist/client/components module's `_export(exports, { name: getter })`
//! made `exports.default` any primitive, and the trailer's
//! `module.exports = exports.default` fed it back into `exports`).
//! RED: after a named accessor define (direct and through the for-in
//! `_export` helper) the other fields keep their own values. KEEP: the
//! getter runs and its result reaches the read of its key; a computed key
//! keeps the unknown write of every field.
use super::*;
use perry_hir::Module;

fn hirs(src: &str) -> Vec<(String, Module)> {
    let path = "a.ts".to_string();
    let module = perry_parser::parse_typescript(src, &path).expect("parses");
    let hir = perry_hir::lower_module(&module, "a", &path).expect("lowers");
    vec![(path, hir)]
}

fn facts(src: &str) -> (ProgramFacts, Module) {
    let mut h = hirs(src);
    let list: Vec<(String, &Module)> = h.iter().map(|(p, m)| (p.clone(), m)).collect();
    let cfg = FactsConfig {
        max_work: Some(50_000_000),
        ..Default::default()
    };
    let pf = crate::compute(&list, &cfg);
    (pf, h.remove(0).1)
}

/// The verdicts of the reads of `key` at or after byte `from` (the reads in
/// `use`, not the for-in's own `__keys.length`).
fn verdicts(pf: &ProgramFacts, key: &str, from: usize) -> Vec<(u32, crate::Verdict, Vec<String>)> {
    let mi = pf
        .module_paths
        .iter()
        .position(|p| p == "a.ts")
        .expect("a.ts") as u32;
    pf.sites
        .iter()
        .filter(|s| s.module == mi && s.key == key && !s.is_call && s.byte_offset as usize >= from)
        .map(|s| (s.byte_offset, s.verdict.clone(), s.receivers.clone()))
        .collect()
}

fn proven(v: &crate::Verdict) -> bool {
    !matches!(v, crate::Verdict::No(_) | crate::Verdict::Throws)
}

fn all_proven(src: &str, keys: &[&str]) {
    let (pf, _) = facts(src);
    let from = src.find("function use").expect("use");
    for key in keys {
        let v = verdicts(&pf, key, from);
        assert!(!v.is_empty() && v.iter().all(|(_, v, _)| proven(v)), ".{key}: {v:?}");
    }
}

fn some_unproven(src: &str, key: &str) {
    let (pf, _) = facts(src);
    let from = src.find("function use").expect("use");
    let v = verdicts(&pf, key, from);
    assert!(v.iter().any(|(_, v, _)| !proven(v)), ".{key} must stay unproven: {v:?}");
}

fn runs(src: &str, name: &str) -> bool {
    let (pf, hir) = facts(src);
    let id = hir.functions.iter().find(|f| f.name == name).expect("fn").id;
    pf.body_reach.bodies.iter().any(|(_, i, _)| *i == id)
}

/// An object with a key `k` at birth, the definition `def`, then reads of
/// its other keys.
fn prog(def: &str) -> String {
    format!(
        r#"class V {{ x: number; constructor() {{ this.x = 1; }} }}
function _export(target: any, all: any) {{
  for (var name in all) Object.defineProperty(target, name, {{ enumerable: true, get: all[name] }});
}}
function make(): any {{ return {{ k: 0, name: 'b', v: new V() }}; }}
const o = make();
{def}
function use(p: any) {{ console.log(p.name.length); console.log(p.v.x); }}
use(o);
"#
    )
}

#[test]
fn d3_red_named_accessor_define_writes_no_other_field() {
    let p = prog("Object.defineProperty(o, 'k', { enumerable: true, get: function () { return 2; } });");
    all_proven(&p, &["length", "x"]);
}

#[test]
fn d3_red_export_helper_accessors_write_no_other_field() {
    let p = prog("_export(o, { k: function () { return 2; } });");
    all_proven(&p, &["length", "x"]);
}

#[test]
fn d3_keep_getter_runs_on_read() {
    let p = prog(
        "function kget() { return new V(); }\nObject.defineProperty(o, 'k', { configurable: true, get: kget });\nconsole.log(o.k.x);",
    );
    assert!(runs(&p, "kget"), "the installed getter runs on a read of its key");
}

#[test]
fn d3_keep_export_getter_runs_on_read() {
    let p = prog(
        "function kget() { return new V(); }\n_export(o, { k: kget });\nconsole.log(o.k.x);",
    );
    assert!(runs(&p, "kget"), "the getter _export installs runs on a read of its key");
}

#[test]
fn d3_keep_computed_key_writes_every_field() {
    let p = prog(
        "const key = String(Math.random());\nObject.defineProperty(o, key, { get: function () { return 2; } });",
    );
    some_unproven(&p, "x");
}
