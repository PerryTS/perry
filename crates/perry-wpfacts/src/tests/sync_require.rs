//! A synchronous CommonJS `require(expr)` (HIR `DynamicImport { synchronous:
//! true }`, codegen `lower_dynamic_require`) returns the target value itself:
//! no promise and no `then` adoption (node's CJS loader never calls `then` on
//! `module.exports`). The model wrapped it as an `import()` promise, so its
//! no-match fallback's ⊤ got `then(resolve, reject)` with the program-wide
//! rejecter: the rejecter escaped and every `catch` in the program read ⊤
//! (tssrc `compiler/sys.ts` `require(modulePath)`: the THROWN blocker).

use super::*;
use crate::SiteFacts;

/// A module whose namespace has an own `then`.
const T: &str = r#"
export const V = 1;
export function then(resolve: any) { return resolve; }
"#;
/// A module whose body throws a program object.
const BOOM: &str = r#"
export class Boom { why = "init"; }
throw new Boom();
"#;

/// `load` has a `require(p)` (or, `synchronous` false, an ESM `import(p)`)
/// in a try; `f` is an unrelated catch.
const FIXTURE: &str = r#"
function load(p: any) { try { return import(p); } catch (e: any) { return e.message; } }
function f(o: any) { try { return o.k; } catch (e: any) { return e.message; } }
load(process.argv[2]); f({ k: 1 });
"#;
const THEN: &str = r#"
function load(p: any) { try { return import(p); } catch (e: any) { return undefined; } }
const m = load("./t.js");
console.log(m.V);
"#;
const INIT_THROWS: &str = r#"
function load(p: any) { try { return import(p); } catch (e: any) { return e.why; } }
console.log(load("./boom.js"));
"#;

/// The program as the compile driver hands it over (as in
/// `dynamic_import::program`): each `import()` site's `paths` filled, each
/// target an `is_dynamic` import entry resolved to `<name>.ts`, and every
/// site made a synchronous require when `sync`.
fn program(main: &str, paths: &[&str], sync: bool) -> ProgramFacts {
    let hirs: Vec<(String, perry_hir::Module)> = [("t", T), ("boom", BOOM), ("main", main)]
        .iter()
        .map(|(name, src)| {
            let path = format!("{name}.ts");
            let module = perry_parser::parse_typescript(src, &path).expect("parses");
            let mut hir = perry_hir::lower_module(&module, name, &path).expect("lowers");
            let mut sites = 0;
            perry_hir::for_each_dynamic_import_mut(&mut hir, &mut |e| {
                if let perry_hir::Expr::DynamicImport {
                    paths: p,
                    synchronous,
                    ..
                } = e
                {
                    *p = paths.iter().map(|s| s.to_string()).collect();
                    *synchronous = sync;
                    sites += 1;
                }
            });
            if sites > 0 {
                for source in paths {
                    hir.imports.push(perry_hir::Import {
                        is_deferred: false,
                        source: source.to_string(),
                        specifiers: Vec::new(),
                        is_native: false,
                        module_kind: Default::default(),
                        resolved_path: Some(format!(
                            "{}.ts",
                            source.trim_start_matches("./").trim_end_matches(".js")
                        )),
                        type_only: false,
                        runtime_erased: false,
                        is_dynamic: true,
                        is_dynamic_target: false,
                        is_deferred_require: false,
                        is_adopted_require: false,
                    });
                }
            }
            (path, hir)
        })
        .collect();
    let list: Vec<(String, &perry_hir::Module)> =
        hirs.iter().map(|(p, h)| (p.clone(), h)).collect();
    let cfg = FactsConfig {
        sabotage: std::env::var("WPFACTS_TEST_SABOTAGE").ok(),
        ..Default::default()
    };
    crate::compute(&list, &cfg)
}

/// The `key` read sites of main.ts, in source order.
fn reads<'p>(pf: &'p ProgramFacts, key: &str) -> Vec<&'p SiteFacts> {
    let main = pf
        .module_paths
        .iter()
        .position(|p| p == "main.ts")
        .expect("main.ts") as u32;
    let mut v: Vec<&SiteFacts> = pf
        .sites
        .iter()
        .filter(|s| s.module == main && s.key == key && !s.is_call)
        .collect();
    v.sort_by_key(|s| s.byte_offset);
    v
}

/// Whether t.ts's `then` body ran.
fn then_runs(pf: &ProgramFacts) -> bool {
    let module = perry_parser::parse_typescript(T, "t.ts").expect("parses");
    let hir = perry_hir::lower_module(&module, "t", "t.ts").expect("lowers");
    let id = hir
        .functions
        .iter()
        .find(|f| f.name == "then")
        .expect("then")
        .id;
    pf.body_reach
        .bodies
        .iter()
        .any(|(p, i, _)| p == "t.ts" && *i == id)
}

/// Red on main: the unrelated catch in `f` reads ⊤ (the require's ⊤
/// fallback got `then(resolve, reject)` with the program-wide rejecter).
#[test]
fn a_sync_require_leaves_unrelated_catches_known() {
    let pf = program(FIXTURE, &[], true);
    let m = reads(&pf, "message");
    assert_eq!(m.len(), 2, "two e.message sites\n{}", pf.dump_text());
    let f = m[1];
    assert!(
        !f.top && f.receivers.iter().all(|r| r == "obj:runtime:Error"),
        "f's catch: {:?} top={}\n{}",
        f.receivers,
        f.top,
        pf.dump_text()
    );
}

/// The require's own failure (MODULE_NOT_FOUND) reaches its catch: `e` in
/// `load` holds the realm error (red on main: ⊤).
#[test]
fn a_failing_sync_require_throws_a_runtime_error_into_its_catch() {
    let pf = program(FIXTURE, &[], true);
    let l = reads(&pf, "message")[0];
    assert!(
        !l.top && l.receivers.iter().any(|r| r == "obj:runtime:Error"),
        "load's catch: {:?} top={}\n{}",
        l.receivers,
        l.top,
        pf.dump_text()
    );
}

/// A required module's body runs at the site: what it throws reaches the
/// site's catch (node: `require` rethrows the module's evaluation error
/// synchronously).
#[test]
fn a_sync_required_module_body_throw_reaches_the_catch() {
    let pf = program(INIT_THROWS, &["./boom.js"], true);
    let w = reads(&pf, "why");
    assert_eq!(w.len(), 1, "one e.why site\n{}", pf.dump_text());
    assert!(
        !w[0].top && w[0].receivers.iter().any(|r| r.contains("Boom")),
        "load's catch: {:?} top={}\n{}",
        w[0].receivers,
        w[0].top,
        pf.dump_text()
    );
}

/// node: `require` never calls `then` on the module value. Red on main
/// (the adoption called the namespace's `then`).
#[test]
fn a_sync_require_never_calls_the_modules_then() {
    let pf = program(THEN, &["./t.js"], true);
    assert!(pf.body_reach.complete, "activated");
    assert!(!then_runs(&pf), "t.then ran\n{:?}", pf.body_reach.bodies);
    // The value is the namespace itself.
    let v = reads(&pf, "V");
    assert!(
        v.iter()
            .any(|s| s.receivers.iter().any(|r| r.starts_with("ns:"))),
        "m.V reads t's namespace: {:?}",
        v.iter().map(|s| &s.receivers).collect::<Vec<_>>()
    );
}

/// Control: the same program with an ESM `import(p)`: its no-match
/// fallback resolves per specifier (`builtins::import_by_spec`), so no ⊤
/// value is adopted and the unrelated catch reads only the realm Error.
#[test]
fn an_esm_import_of_the_fallback_still_adopts() {
    let pf = program(FIXTURE, &[], false);
    let m = reads(&pf, "message");
    assert_eq!(m.len(), 2, "two e.message sites\n{}", pf.dump_text());
    assert!(
        !m[1].top && m[1].receivers == ["obj:runtime:Error"],
        "f's catch: {:?}\n{}",
        m[1].receivers,
        pf.dump_text()
    );
}

/// Control: an ESM `import()` of a module exporting `then` adopts it (node:
/// the namespace is a thenable, `then` runs).
#[test]
fn an_esm_import_calls_the_modules_then() {
    let pf = program(THEN, &["./t.js"], false);
    assert!(
        then_runs(&pf),
        "t.then did not run\n{:?}",
        pf.body_reach.bodies
    );
}

// REQFALL1: the no-match fallback of a computed synchronous `require(expr)`
// is `js_module_ambient_require_apply` -> `require_thunk`: a builtin module,
// a `require.cache` record's exports, a registered record, an embedded text
// module, a parsed JSON file, or (only with an approved Node-API addon) an
// addon's exports; a `require.extensions` handler may run; else it throws.
// Only an addon's exports are ⊤ (`addon_exports.rs`); these programs have
// none.

/// A computed require of a non-literal path, its result read.
const COMPUTED: &str = r#"
function load(p: any) { return import(p); }
const m: any = load(process.argv[2]);
console.log(m.V);
"#;

/// The program's `require.cache` holds a record whose exports is a `K`.
const CACHED: &str = r#"
import { createRequire } from "node:module";
class K { kk = 1; }
const req: any = createRequire(import.meta.url);
req.cache["/abs/k.js"] = { exports: new K() };
function load(p: any) { return import(p); }
const m: any = load(process.argv[2]);
console.log(m.kk);
"#;

/// The program's `require.extensions` handler for `.txt`.
const HOOKED: &str = r#"
import { createRequire } from "node:module";
const req: any = createRequire(import.meta.url);
function hook(mod: any, file: string) { mod.seen = file; }
req.extensions[".txt"] = hook;
function load(p: any) { return import(p); }
console.log(load(process.argv[2]));
"#;

/// The same through the require function itself (`BuiltinNs::Require`).
const VIA_REQUIRE: &str = r#"
import { createRequire } from "node:module";
const req: any = createRequire(import.meta.url);
const m: any = req(process.argv[2]);
console.log(m.V);
"#;

/// Whether main.ts's function `name` ran.
fn main_body_runs(pf: &ProgramFacts, src: &str, name: &str) -> bool {
    let module = perry_parser::parse_typescript(src, "main.ts").expect("parses");
    let hir = perry_hir::lower_module(&module, "main", "main.ts").expect("lowers");
    let id = hir
        .functions
        .iter()
        .find(|f| f.name == name)
        .expect("function")
        .id;
    pf.body_reach
        .bodies
        .iter()
        .any(|(p, i, _)| p == "main.ts" && *i == id)
}

/// Red on main: the fallback's result was ⊤.
#[test]
fn a_computed_sync_require_yields_no_top() {
    let pf = program(COMPUTED, &[], true);
    let v = reads(&pf, "V");
    assert_eq!(v.len(), 1, "one m.V site\n{}", pf.dump_text());
    assert!(
        !v[0].top,
        "m.V: {:?} top\n{}",
        v[0].receivers,
        pf.dump_text()
    );
}

/// The same through `createRequire`'s require: no ⊤.
#[test]
fn a_computed_require_call_yields_no_top() {
    let pf = program(VIA_REQUIRE, &[], true);
    let v = reads(&pf, "V");
    assert_eq!(v.len(), 1, "one m.V site\n{}", pf.dump_text());
    assert!(
        !v[0].top,
        "m.V: {:?} top\n{}",
        v[0].receivers,
        pf.dump_text()
    );
}

/// Control: a record the program stored into `require.cache` is what a
/// computed require may return (`cached_record`).
#[test]
fn a_computed_sync_require_reads_the_programs_cache() {
    let pf = program(CACHED, &[], true);
    let v = reads(&pf, "kk");
    assert_eq!(v.len(), 1, "one m.kk site\n{}", pf.dump_text());
    assert!(
        !v[0].top && v[0].receivers.iter().any(|r| r.contains('K')),
        "m.kk: {:?} top={}\n{}",
        v[0].receivers,
        v[0].top,
        pf.dump_text()
    );
}

/// Control: the program's `require.extensions` handler runs
/// (`run_custom_extension`).
#[test]
fn a_computed_sync_require_runs_the_extension_handler() {
    let pf = program(HOOKED, &[], true);
    assert!(
        main_body_runs(&pf, HOOKED, "hook"),
        "hook did not run\n{:?}",
        pf.body_reach.bodies
    );
}

/// `Module._cache` is `require.cache`: a record the program stored through
/// node:module is what a computed require may return (red on main: the
/// node:module namespace sank the cache, and the require read ⊤).
const VIA_MODULE_CACHE: &str = r#"
import * as Mod from "node:module";
class K { kk = 1; }
(Mod as any)._cache["/abs/k.js"] = { exports: new K() };
function load(p: any) { return import(p); }
const m: any = load(process.argv[2]);
console.log(m.kk);
"#;

#[test]
fn a_record_stored_through_module_cache_is_required() {
    let pf = program(VIA_MODULE_CACHE, &[], true);
    let v = reads(&pf, "kk");
    assert_eq!(v.len(), 1, "one m.kk site\n{}", pf.dump_text());
    assert!(
        !v[0].top && v[0].receivers.iter().any(|r| r.contains('K')),
        "m.kk: {:?} top={}\n{}",
        v[0].receivers,
        v[0].top,
        pf.dump_text()
    );
}

// REQFALL2: every way program code reaches `require.cache` through
// node:module (runtime: the namespace's `_cache`, constants.rs; the Module
// function's static `_cache`, module_cjs.rs attach_module_cjs_constructor_statics;
// createRequire's `cache`) is the program's require cache: a record stored
// there is what a computed require may return.
fn cache_reached(store: &str) {
    let src = format!(
        "class K {{ kk = 1; }}\n{store}\nfunction load(p: any) {{ return import(p); }}\nconst m: any = load(process.argv[2]);\nconsole.log(m.kk);\n"
    );
    let pf = program(&src, &[], true);
    let v = reads(&pf, "kk");
    assert_eq!(v.len(), 1, "one m.kk site\n{}", pf.dump_text());
    // Sound: the stored record's `K` is among the receivers, or the read is
    // ⊤ (an unmodeled host own value elsewhere, never proven).
    assert!(
        v[0].top || v[0].receivers.iter().any(|r| r.contains('K')),
        "m.kk: {:?} top={}\n{}",
        v[0].receivers,
        v[0].top,
        pf.dump_text()
    );
}

#[test]
fn the_cache_through_module_function_static_is_required() {
    cache_reached(
        r#"import * as Mod from "node:module";
    (Mod as any).Module._cache["/abs/k.js"] = { exports: new K() };"#,
    );
}

#[test]
fn the_cache_through_default_import_is_required() {
    cache_reached(
        r#"import Module from "node:module";
    (Module as any)._cache["/abs/k.js"] = { exports: new K() };"#,
    );
}

#[test]
fn the_cache_through_computed_namespace_key_is_required() {
    cache_reached(
        r#"import * as Mod from "node:module";
    (Mod as any)[process.argv[3]]["/abs/k.js"] = { exports: new K() };"#,
    );
}

#[test]
fn the_cache_through_computed_module_function_key_is_required() {
    cache_reached(
        r#"import * as Mod from "node:module";
    (Mod as any).Module[process.argv[3]]["/abs/k.js"] = { exports: new K() };"#,
    );
}

#[test]
fn the_cache_through_reflect_get_is_required() {
    cache_reached(
        r#"import * as Mod from "node:module";
    Reflect.get(Mod, process.argv[3])["/abs/k.js"] = { exports: new K() };"#,
    );
}

#[test]
fn the_cache_through_for_in_keys_is_required() {
    cache_reached(
        r#"import * as Mod from "node:module";
    for (const k in Mod) { (Mod as any)[k]["/abs/k.js"] = { exports: new K() }; }"#,
    );
}

#[test]
fn the_cache_through_object_keys_is_required() {
    cache_reached(
        r#"import * as Mod from "node:module";
    for (const k of Object.keys(Mod)) { (Mod as any)[k]["/abs/k.js"] = { exports: new K() }; }"#,
    );
}

#[test]
fn the_cache_through_object_values_is_required() {
    cache_reached(
        r#"import * as Mod from "node:module";
    for (const v of Object.values(Mod)) { (v as any)["/abs/k.js"] = { exports: new K() }; }"#,
    );
}

#[test]
fn the_cache_through_own_property_descriptor_is_required() {
    cache_reached(
        r#"import * as Mod from "node:module";
    (Object.getOwnPropertyDescriptor(Mod, "_cache") as any).value["/abs/k.js"] = { exports: new K() };"#,
    );
}

#[test]
fn the_cache_through_prototype_constructor_is_required() {
    cache_reached(
        r#"import * as Mod from "node:module";
    (Mod as any).Module.prototype.constructor._cache["/abs/k.js"] = { exports: new K() };"#,
    );
}

#[test]
fn the_cache_through_create_require_cache_is_required() {
    cache_reached(
        r#"import { createRequire } from "node:module";
    const rq: any = createRequire(import.meta.url);
    rq.cache["/abs/k.js"] = { exports: new K() };"#,
    );
}

#[test]
fn the_cache_through_object_spread_is_required() {
    cache_reached(
        r#"import * as Mod from "node:module";
    ({ ...Mod } as any)._cache["/abs/k.js"] = { exports: new K() };"#,
    );
}

#[test]
fn the_cache_through_object_assign_is_required() {
    cache_reached(
        r#"import * as Mod from "node:module";
    (Object.assign({}, Mod) as any)._cache["/abs/k.js"] = { exports: new K() };"#,
    );
}

#[test]
fn the_cache_through_object_entries_is_required() {
    cache_reached(
        r#"import * as Mod from "node:module";
    for (const [k, v] of Object.entries(Mod)) { (v as any)["/abs/k.js"] = { exports: new K() }; }"#,
    );
}

#[test]
fn the_cache_through_module_function_values_is_required() {
    cache_reached(
        r#"import * as Mod from "node:module";
    for (const v of Object.values((Mod as any).Module)) { (v as any)["/abs/k.js"] = { exports: new K() }; }"#,
    );
}

// REQFALL3: a record the program stores in `require.cache` is touched by
// the runtime only as `module_require.rs` does (premise 2026-11-23): a
// computed require returns its `exports` (`cached_record`) and
// `link_parent` writes `record.parent` (the requiring module's cache entry
// or a fresh `{ id, children }`) and pushes the record onto the parent's
// `children`. It does not escape.
const CACHED_AND_LINKED: &str = r#"
import * as Mod from "node:module";
class K { kk = 1; }
class R { rr = 2; exports = new K(); }
const rec = new R();
(Mod as any)._cache["/abs/k.js"] = rec;
function load(p: any) { return import(p); }
const m: any = load(process.argv[2]);
console.log(m.kk);
const par: any = rec.parent;
console.log(par.pid);
const kids: any = par.children;
console.log(kids[0].rr);
"#;

#[test]
fn a_cached_record_is_required_and_linked_by_the_runtime() {
    let pf = program(CACHED_AND_LINKED, &[], true);
    let one = |key: &str| {
        let v = reads(&pf, key);
        assert_eq!(v.len(), 1, "one {key} site\n{}", pf.dump_text());
        assert!(!v[0].top, "{key}: top\n{}", pf.dump_text());
        v[0].receivers.clone()
    };
    // The computed require's result is the stored record's exports.
    assert!(
        one("kk").iter().any(|r| r.contains('K')),
        "kk\n{}",
        pf.dump_text()
    );
    // The runtime's `parent`: the fresh parent object (or a cache entry).
    assert!(
        one("pid").iter().any(|r| r.contains("CjsParent")),
        "pid\n{}",
        pf.dump_text()
    );
    // The parent's `children` holds the linked record.
    assert!(
        one("rr").iter().any(|r| r.contains('R')),
        "rr\n{}",
        pf.dump_text()
    );
    assert!(tmpl(&pf, "R").escape.is_none(), "R\n{}", pf.dump_text());
}
