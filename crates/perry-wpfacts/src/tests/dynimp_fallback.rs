//! DYNIMP1: the no-match fallback of an async `import(spec)` (codegen
//! `js_module_dynamic_import_fallback` / `_deferred`, perry-runtime
//! `dynamic_import_fallback_promise`) is a realm Promise resolved with an
//! import attribute loader's namespace, a builtin module object or (with
//! the interpreter linked) a data: URL module, per value of the specifier,
//! as a loader hook may rewrite it; else rejected with a realm Error. It
//! loads no compiled module outside the site's `paths` and runs no program
//! code: no ⊤ (nextjs `[turbopack]_runtime.js` `externalImport`).

use super::*;
use crate::SiteFacts;

const LIB: &str = r#"
export const V = 1;
export class L { lv = 1; }
"#;

/// A computed specifier, the namespace read after the await.
const COMPUTED: &str = r#"
async function load(p: any) { const m: any = await import(p); return m.V; }
load(process.argv[2]);
"#;

/// The rejection reaches the await's catch.
const REJECTS: &str = r#"
async function load(p: any) { try { return await import(p); } catch (e: any) { return e.message; } }
load(process.argv[2]);
"#;

/// Two constants, neither a builtin nor a listed path.
const CONSTANTS: &str = r#"
const s: any = process.argv.length > 9 ? "./nope.js" : "./gone.js";
async function load(p: any) { const m: any = await import(p); return m.V; }
load(s);
"#;

/// A constant that names a builtin module.
const BUILTIN: &str = r#"
const s: any = process.argv.length > 9 ? "node:os" : "./gone.js";
async function load(p: any) { const m: any = await import(p); return m.cpus; }
load(s);
"#;

/// A resolve hook rewrites the specifier to any URL: the program after one
/// way of calling `registerHooks` (`HOOK_CALLS`).
const HOOKED: &str = r#"
const H: any = { resolve(s: any, c: any, next: any) { return { url: "node:os", shortCircuit: true }; } };
const s: any = process.argv.length > 9 ? "./nope.js" : "./gone.js";
async function load(p: any) { const m: any = await import(p); return m.cpus; }
load(s);
"#;

/// Every way a program calls `module.registerHooks`: a named import (the
/// HIR calls the member directly), aliased, through the namespace, the
/// default export, and the `require`d module object.
const HOOK_CALLS: &[&str] = &[
    "import { registerHooks } from \"node:module\";\nregisterHooks(H);",
    "import { registerHooks as rh } from \"module\";\nrh(H);",
    "import * as M from \"node:module\";\nM.registerHooks(H);",
    "import module from \"node:module\";\nmodule.registerHooks(H);",
    "const M: any = require(\"node:module\");\nM.registerHooks(H);",
];

/// An import attribute loader on a computed path.
const JSON_ATTR: &str = r#"
async function load(p: any) { const m: any = await import(p, { with: { type: "json" } }); return m.default; }
load(process.argv[2]);
"#;

/// As `sync_require::program`: each `import()` site's `paths` filled, each
/// an `is_dynamic` import entry resolved to `<name>.ts`.
fn program(main: &str, paths: &[&str]) -> ProgramFacts {
    let hirs: Vec<(String, perry_hir::Module)> = [("lib", LIB), ("main", main)]
        .iter()
        .map(|(name, src)| {
            let path = format!("{name}.ts");
            let module = perry_parser::parse_typescript(src, &path).expect("parses");
            let mut hir = perry_hir::lower_module(&module, name, &path).expect("lowers");
            let mut sites = 0;
            perry_hir::for_each_dynamic_import_mut(&mut hir, &mut |e| {
                if let perry_hir::Expr::DynamicImport { paths: p, .. } = e {
                    *p = paths.iter().map(|s| s.to_string()).collect();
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
    crate::compute(&list, &FactsConfig::default())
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

fn one<'p>(pf: &'p ProgramFacts, key: &str) -> &'p SiteFacts {
    let v = reads(pf, key);
    assert_eq!(v.len(), 1, "one m.{key} site\n{}", pf.dump_text());
    v[0]
}

/// Red on base: the fallback's ⊤ reached the namespace read.
#[test]
fn an_awaited_computed_import_yields_no_top() {
    let pf = program(COMPUTED, &["./lib.js"]);
    let v = one(&pf, "V");
    assert!(
        !v.top && !v.receivers.is_empty(),
        "m.V: {:?} top={}\n{}",
        v.receivers,
        v.top,
        pf.dump_text()
    );
}

/// Red on base: the await's catch read ⊤; it reads the realm Error.
#[test]
fn a_failed_computed_import_rejects_with_the_realm_error() {
    let pf = program(REJECTS, &["./lib.js"]);
    let m = one(&pf, "message");
    assert!(
        !m.top && m.receivers.iter().any(|r| r == "obj:runtime:Error"),
        "e.message: {:?} top={}\n{}",
        m.receivers,
        m.top,
        pf.dump_text()
    );
}

/// Control: constants that name no builtin and no listed path add nothing
/// to the listed module's namespace.
#[test]
fn constants_naming_no_builtin_add_nothing() {
    let pf = program(CONSTANTS, &["./lib.js"]);
    let v = one(&pf, "V");
    assert!(
        !v.top && v.receivers.len() == 1,
        "m.V: {:?} top={}\n{}",
        v.receivers,
        v.top,
        pf.dump_text()
    );
}

/// Control: a constant naming a builtin resolves to that module object only.
#[test]
fn a_constant_builtin_resolves_to_its_module_object() {
    let pf = program(BUILTIN, &[]);
    let v = one(&pf, "cpus");
    assert!(
        !v.top && v.receivers.len() == 1,
        "m.cpus: {:?} top={}\n{}",
        v.receivers,
        v.top,
        pf.dump_text()
    );
}

/// Control: with a resolve hook registered the fallback's specifier is any
/// string: the constants no longer bound it (every builtin module).
#[test]
fn a_registered_resolve_hook_makes_the_specifier_any_string() {
    for call in HOOK_CALLS {
        // The hooks object is declared before the call: `H` is in scope.
        let (imports, rest) = match call.split_once('\n') {
            Some((head, tail)) if head.starts_with("import") => (head, tail),
            _ => ("", *call),
        };
        let src = format!("{imports}\n{HOOKED}\n{rest}\n");
        let pf = program(&src, &[]);
        let v = one(&pf, "cpus");
        assert!(
            !v.top && v.receivers.len() > 1,
            "{call}: m.cpus: {:?} top={}\n{}",
            v.receivers,
            v.top,
            pf.dump_text()
        );
    }
}

/// An import attribute loader's namespace (a null-prototype record born at
/// the site; no `then`, so the promise fulfils with it): `default` holds
/// parsed data.
#[test]
fn an_import_attribute_loader_yields_its_namespace() {
    let pf = program(JSON_ATTR, &[]);
    let v = one(&pf, "default");
    assert!(
        !v.top && v.receivers.iter().any(|r| r.contains("nullrecord")),
        "m.default: {:?} top={}\n{}",
        v.receivers,
        v.top,
        pf.dump_text()
    );
}

/// A getter of the options (`options.with`, or a value of the attributes
/// `with` holds) that throws: the runtime's `check_options` turns the throw
/// into the promise's rejection, so the await's catch reads it
/// (`an_options_getter_throw_rejects_the_promise`) and a catch around the
/// call itself does not (`an_options_getter_throw_skips_the_calls_catch`).
const OPTIONS_THROW: &str = r#"
class Boom { why = 1; how = 2; }
const o1: any = { get with() { throw new Boom(); } };
const o2: any = { with: { get type() { throw new Boom(); } } };
async function load(p: any, o: any) { try { return await import(p, o); } catch (e: any) { return e.why; } }
function call(p: any, o: any) { try { return import(p, o); } catch (e: any) { return e.how; } }
load(process.argv[2], o1); load(process.argv[2], o2);
call(process.argv[2], o1); call(process.argv[2], o2);
"#;

#[test]
fn an_options_getter_throw_rejects_the_promise() {
    let pf = program(OPTIONS_THROW, &[]);
    let why = one(&pf, "why");
    assert!(
        !why.top && why.receivers.iter().any(|r| r.ends_with("Boom")),
        "e.why: {:?} top={}\n{}",
        why.receivers,
        why.top,
        pf.dump_text()
    );
}

#[test]
#[ignore = "ACCREGION step 2: a Cons::Load carries no region yet, so a getter it runs still throws into THROWN"]
fn an_options_getter_throw_skips_the_calls_catch() {
    let pf = program(OPTIONS_THROW, &[]);
    let how = one(&pf, "how");
    assert!(
        !how.top && !how.receivers.iter().any(|r| r.ends_with("Boom")),
        "e.how: {:?} top={}\n{}",
        how.receivers,
        how.top,
        pf.dump_text()
    );
}
