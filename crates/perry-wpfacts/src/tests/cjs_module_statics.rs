//! N-MODULE-STATICS: `node:module` statics the program's own CommonJS
//! loader code calls, held to what perry-runtime process/node_module.rs
//! does. `Module._resolveFilename(request, parent)` reads the parent's
//! `filename`, `path` and `paths` and returns a string or throws
//! MODULE_NOT_FOUND; `Module.isBuiltin(id)` returns a boolean. Neither
//! keeps its argument.

use super::*;

/// A program with one compiled module record (`/cx-a.js`, exports an `A`)
/// in the program's cache, installed as `require.cache`, plus `body`.
fn with_cache(body: &str) -> ProgramFacts {
    facts(&format!(
        r#"
        class A {{ x = 1; }}
        const cache = __perry_declared_keys("/cx-a.js", "/cx-b.js");
        const ra = {{ exports: new A(), __perry_cjs_record: true }};
        cache["/cx-a.js"] = ra;
        __perry_register_path_module("/cx-a.js", ra);
        __perry_cjs_install(cache, undefined);
        const {{ createRequire }} = require("node:module");
        const req = createRequire("/cx-main.js");
        {body}
        req("/cx-" + Date.now() + ".js");
        console.log(cache["/cx-a.js"].exports.x);
    "#
    ))
}

fn a_escapes(pf: &ProgramFacts) -> bool {
    let t = tmpl(pf, "A");
    t.escape.is_some() || t.hard.is_some()
}

/// `_resolveFilename` given a record reads its path fields and keeps
/// nothing of it.
#[test]
fn resolve_filename_keeps_the_record() {
    let pf = with_cache(
        "const Module = require(\"module\");\n        console.log(Module._resolveFilename(\"./cx-b.js\", ra));",
    );
    assert!(!a_escapes(&pf), "{}", pf.dump_text());
}

/// `isBuiltin` of any value keeps nothing of it.
#[test]
fn is_builtin_keeps_its_argument() {
    let pf = with_cache(
        "const Module = require(\"module\");\n        console.log(Module.isBuiltin(ra.exports));",
    );
    assert!(!a_escapes(&pf), "{}", pf.dump_text());
}

/// Negative: the parent's `filename` getter is program code
/// `_resolveFilename` runs ([[Get]]): what it hands to unknown code escapes.
#[test]
fn resolve_filename_runs_the_parent_filename_getter() {
    let pf = with_cache(
        "const Module = require(\"module\");\n        const p = { get filename() { new Function(process.argv[4])(ra); return \"/cx-p.js\"; } };\n        console.log(Module._resolveFilename(\"./cx-b.js\", p));",
    );
    assert!(a_escapes(&pf), "{}", pf.dump_text());
}

/// Negative: a record really handed to unknown code escapes.
#[test]
fn a_record_passed_to_unknown_code_escapes() {
    let pf = with_cache("new Function(process.argv[4])(ra);");
    assert!(a_escapes(&pf), "{}", pf.dump_text());
}
