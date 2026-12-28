//! CASCADE12 rule CJS-FRESH-KEY: the record `require` makes for a value the
//! runtime loads itself (a `.json` read from disk, a text module, an addon)
//! is cached under a file name the path registry does not answer, never
//! under a compiled module's path. pino/lib/proto.js reads its static edge
//! `require("./symbols")` from that module's `require.cache` slot; the
//! computed `require` of thread-stream's `./package.json` stored its JSON
//! record under any key, so `setLevelSym` also held JSON values and the
//! computed call `this[setLevelSym](lvl)` read every String member.

use super::*;

const SRC: &str = r#"
    class A { x = 1; }
    const cache = __perry_declared_keys("/cjsf-a.js");
    const ra = { exports: new A(), __perry_cjs_record: true };
    cache["/cjsf-a.js"] = ra;
    __perry_register_path_module("/cjsf-a.js", ra);
    __perry_cjs_install(cache, undefined);
    const { createRequire } = require("node:module");
    const req = createRequire("/cjsf-main.js");
    const j = req("/data-" + Date.now() + ".json");
    console.log(j);
"#;

/// The compiled module's slot holds its own record only: the JSON record
/// the computed `require` cached does not reach `cached.exports.x`.
#[test]
fn a_loaded_json_record_is_not_cached_under_a_compiled_path() {
    let pf = cjs_facts(&format!(
        "{SRC}    const cached = cache[\"/cjsf-a.js\"];\n    console.log(cached.exports.x);\n"
    ));
    let site = pf.sites.iter().find(|s| s.key == "x").expect("site");
    assert_eq!(site.receivers.len(), 1, "{}", pf.dump_text());
    assert_eq!(site.verdict, Verdict::T0Mono, "{}", pf.dump_text());
}

/// Control: a file name no compiled module has still reads that record.
#[test]
fn a_loaded_json_record_is_cached_under_another_name() {
    let pf = cjs_facts(&format!(
        "{SRC}    const other = cache[\"/data-1.json\"];\n    if (other !== undefined) console.log(other.loaded);\n"
    ));
    let site = pf.sites.iter().find(|s| s.key == "loaded").expect("site");
    assert!(!site.receivers.is_empty(), "{}", pf.dump_text());
}

/// The excluded names are the program text's: the module below is
/// registered by a function the solve reaches only after the computed
/// `require` ran, and its slot still holds its own record only.
#[test]
fn a_module_walked_after_the_computed_require_is_excluded() {
    let pf = cjs_facts(
        r#"
    class B { x = 1; }
    const cache = __perry_declared_keys("/cjsf-b.js");
    __perry_cjs_install(cache, undefined);
    const { createRequire } = require("node:module");
    const req = createRequire("/cjsf-main.js");
    const j = req("/data-" + Date.now() + ".json");
    console.log(j);
    function late() {
        const rb = { exports: new B(), __perry_cjs_record: true };
        cache["/cjsf-b.js"] = rb;
        __perry_register_path_module("/cjsf-b.js", rb);
    }
    const steps = { one: () => steps.two, two: () => steps.three, three: () => late };
    steps.one()()()();
    const cached = cache["/cjsf-b.js"];
    console.log(cached.exports.x);
"#,
    );
    let site = pf.sites.iter().find(|s| s.key == "x").expect("site");
    assert_eq!(site.receivers.len(), 1, "{}", pf.dump_text());
    assert_eq!(site.verdict, Verdict::T0Mono, "{}", pf.dump_text());
}

/// A compiled JSON module's slot holds two records: the one it registered,
/// which `require_path` stores there (the module stores none), and the one
/// the runtime makes when it reads the file before the module ran.
#[test]
fn a_compiled_json_modules_slot_holds_both_records() {
    let pf = cjs_facts(
        r#"
    const cache = __perry_declared_keys("/cjsf-d.json");
    const rd = { exports: { x: 1 }, __perry_cjs_record: true, loaded: false };
    __perry_register_path_module("/cjsf-d.json", rd);
    __perry_cjs_install(cache, undefined);
    const { createRequire } = require("node:module");
    const req = createRequire("/cjsf-main.js");
    const j = req("/data-" + Date.now() + ".json");
    console.log(j);
    const cached = cache["/cjsf-d.json"];
    if (cached !== undefined) console.log(cached.loaded);
"#,
    );
    let site = pf.sites.iter().find(|s| s.key == "loaded").expect("site");
    assert_eq!(site.receivers.len(), 2, "{}", pf.dump_text());
}
