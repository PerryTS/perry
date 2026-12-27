//! CJSLINK4: the model of perry's own CommonJS loader cache, held to what
//! perry-runtime `module_require.rs` does.
//! - CJS-NULLPROTO-CTOR: a declared-keys record (`__perry_declared_keys`,
//!   the program's `require.cache`) is a plain runtime allocation: no class
//!   object, no `constructor`; a read under any key finds only its slots.
//! - Every computed `require` reads the same cache, the same records'
//!   `exports` and the same `require.extensions` handlers: one program node
//!   each (`modules.rs` `cjs_cached`).
//! - CJS-FRESH-ONE: the record `cache_exports` makes for a value the runtime
//!   loads itself (a `.json`, a text module, an addon) is one allocation
//!   site, so one token; its `exports` holds every call's value.

use super::*;

/// A program with one compiled module record (`/cx-a.js`, exports an `A`)
/// in the program's cache, installed as `require.cache`, plus `body`.
fn with_cache(body: &str) -> ProgramFacts {
    cjs_facts(&format!(
        r#"
        class A {{ x = 1; }}
        class B {{ y = 2; }}
        const cache = __perry_declared_keys("/cx-a.js", "/cx-b.js");
        const ra = {{ exports: new A(), __perry_cjs_record: true }};
        cache["/cx-a.js"] = ra;
        __perry_register_path_module("/cx-a.js", ra);
        __perry_cjs_install(cache, undefined);
        const {{ createRequire }} = require("node:module");
        const req = createRequire("/cx-main.js");
        const k = String(Math.random());
        {body}
        req("/cx-" + Date.now() + ".js");
        console.log(cache["/cx-a.js"].exports.x);
    "#
    ))
}

/// The cache object is stable (`order.rs` `cjs_cache_stable`): its layout
/// neither HARD nor escaped.
fn cache_stable(pf: &ProgramFacts) -> bool {
    pf.templates
        .iter()
        .filter(|t| t.display.contains("__PerryDeclaredKeys"))
        .all(|t| t.escape.is_none() && t.hard.is_none())
}

fn a_escapes(pf: &ProgramFacts) -> bool {
    let t = tmpl(pf, "A");
    t.escape.is_some() || t.hard.is_some()
}

fn receivers<'a>(pf: &'a ProgramFacts, key: &str) -> &'a [String] {
    &pf.sites
        .iter()
        .find(|s| s.key == key)
        .unwrap_or_else(|| panic!("no site .{key}\n{}", pf.dump_text()))
        .receivers
}

fn records(r: &[String]) -> usize {
    r.iter().filter(|r| r.contains("CjsRecord")).count()
}

/// CJS-NULLPROTO-CTOR: a linked record's parent (a value of the cache, or
/// the loader's fresh `{ id, children }`) is never a class object of the
/// cache's layout, which the runtime never makes.
#[test]
fn m1_a_linked_parent_is_no_class_object_of_the_cache() {
    let pf = with_cache("const p: any = (ra as any).parent;\n        if (p) console.log(p.id);");
    let r = receivers(&pf, "id");
    assert!(
        pf.templates
            .iter()
            .any(|t| t.display.contains("__PerryDeclaredKeys")),
        "no cache template"
    );
    assert!(
        !r.iter()
            .any(|r| r.contains("PerryDeclaredKeys") || r.contains("class")),
        "{r:?}"
    );
}

/// CJS-NULLPROTO-CTOR: a read of the cache under any key finds the record
/// stored there, and the cache stays stable.
#[test]
fn a_read_of_the_cache_under_any_key_finds_no_class_object() {
    let pf = with_cache(
        "const r: any = cache[k];\n        if (r !== undefined) console.log(r.exports);",
    );
    let r = receivers(&pf, "exports");
    assert!(
        !r.iter()
            .any(|r| r.contains("PerryDeclaredKeys") || r.contains("class")),
        "{r:?}"
    );
    assert!(cache_stable(&pf), "{}", pf.dump_text());
    assert!(!a_escapes(&pf), "{}", pf.dump_text());
}

/// Negative: a program that deletes a cache key makes the cache unstable.
#[test]
fn a_deleted_cache_key_keeps_the_cache_unstable() {
    let pf = with_cache("delete (cache as any)[k];");
    assert!(!cache_stable(&pf), "{}", pf.dump_text());
}

/// CJS-FRESH-ONE: the records two computed requires cache are one token.
#[test]
fn computed_requires_share_one_runtime_record() {
    let pf = with_cache(
        "const j1: any = req(\"/d1-\" + Date.now() + \".json\");\n        const j2: any = req(\"/d2-\" + Date.now() + \".json\");\n        console.log(j1, j2);\n        const r: any = cache[k];\n        if (r !== undefined) console.log(r.loaded);",
    );
    let r = receivers(&pf, "loaded");
    assert_eq!(records(r), 1, "{r:?}");
    // The cache slot no compiled module is registered under holds the
    // runtime's records: one token (not one per computed-require body).
    let cache = pf
        .templates
        .iter()
        .find(|t| t.display.contains("__PerryDeclaredKeys"))
        .expect("cache template");
    let slot = field(cache, &format!("{CJS_ROOT}cx-b.js"));
    assert_eq!(slot.kind.builtin_objs, 1, "{:?}", slot.kind.objs);
}

/// CJS-FRESH-ONE: that record's `exports` holds every call's value, and
/// each computed require may return any of them (any cached file).
#[test]
fn the_runtime_record_holds_every_calls_value() {
    let pf = with_cache(
        "const j1: any = req(\"/d1-\" + Date.now() + \".json\");\n        const j2: any = req(\"/d2-\" + Date.now() + \".json\");\n        console.log(j1.p1, j2.p2);\n        const r: any = cache[k];\n        if (r !== undefined) console.log(r.exports.pc);",
    );
    let (r1, r2, rc) = (
        receivers(&pf, "p1"),
        receivers(&pf, "p2"),
        receivers(&pf, "pc"),
    );
    eprintln!("CJSLINK4 p1={r1:?}\np2={r2:?}\npc={rc:?}");
    // The cached exports: `A` and one parse per computed require (three).
    let parses: Vec<&String> = rc.iter().filter(|r| !r.ends_with(":A")).collect();
    assert!(parses.len() >= 3, "{rc:?}");
    for x in rc.iter().filter(|x| x.starts_with("obj:")) {
        assert!(
            r1.contains(x) && r2.contains(x),
            "{x} not in a call's result\n{r1:?}\n{r2:?}"
        );
    }
}

/// A literal require of a compiled module still resolves to exactly that
/// module's exports beside computed requires.
#[test]
fn a_literal_require_resolves_to_its_module_only() {
    let pf = with_cache(
        "const j: any = req(\"/d1-\" + Date.now() + \".json\");\n        console.log(j);\n        console.log(req(\"/cx-a.js\").x);",
    );
    let site = pf
        .sites
        .iter()
        .filter(|s| s.key == "x")
        .find(|s| s.receivers.len() != 0)
        .expect("site");
    for s in pf.sites.iter().filter(|s| s.key == "x") {
        let objs = s.receivers.iter().filter(|r| !r.starts_with("primitive:"));
        assert!(objs.clone().all(|r| r.ends_with(":A")), "{:?}", s.receivers);
    }
    let objs = site
        .receivers
        .iter()
        .filter(|r| !r.starts_with("primitive:"))
        .count();
    assert_eq!(objs, 1, "{:?}", site.receivers);
}

/// A record the program stores into `require.cache[k]` is what a computed
/// require may return the exports of.
#[test]
fn a_record_stored_into_the_cache_reaches_computed_require_results() {
    let pf = with_cache(
        "(cache as any)[k] = { exports: new B(), __perry_cjs_record: true };\n        const r: any = req(\"/cy-\" + Date.now() + \".js\");\n        console.log(r.y);",
    );
    let r = receivers(&pf, "y");
    assert!(r.iter().any(|r| r.ends_with(":B")), "{r:?}");
}

/// `link_parent`: the record a computed require caches is pushed onto its
/// parent's `children` (one token for every such record), and `module.parent`
/// of a linked record is a cache value or the loader's fresh stand-in.
#[test]
fn linked_records_reach_module_children() {
    let pf = with_cache(
        "const j: any = req(\"/d1-\" + Date.now() + \".json\");\n        console.log(j);\n        const p: any = (ra as any).parent;\n        if (p && p.children) console.log(p.children[0].loaded);",
    );
    let r = receivers(&pf, "loaded");
    assert_eq!(records(r), 1, "{r:?}");
    assert!(cache_stable(&pf), "{}", pf.dump_text());
}

/// `require.main` (`process.mainModule`) is the installed main record only:
/// the records computed requires cache never reach it.
#[test]
fn the_main_record_stays_one_record_beside_computed_requires() {
    let pf = cjs_facts(
        r#"
        class M { m = 1; }
        __perry_cjs_install(__perry_declared_keys("/cm-a.js"), { exports: new M(), __perry_cjs_record: true });
        const { createRequire } = require("node:module");
        const req = createRequire("/cm-main.js");
        const j: any = req("/d1-" + Date.now() + ".json");
        const k: any = req("/d2-" + Date.now() + ".json");
        console.log(j, k);
        console.log(process.mainModule.exports.m);
    "#,
    );
    let r = receivers(&pf, "m");
    assert!(r.iter().all(|r| r.ends_with(":M")), "{r:?}");
}

fn tmpl_with<'a>(pf: &'a ProgramFacts, key: &str) -> &'a crate::TemplateFacts {
    pf.templates
        .iter()
        .find(|t| {
            t.fields
                .iter()
                .any(|f| f.key == key && f.writers_ctor + f.writers_post > 0)
        })
        .unwrap_or_else(|| panic!("no template stores .{key}\n{}", pf.dump_text()))
}

/// CJSLINK4 shape 1 (r02: systeminformation `network.js`, the `{ mac }`
/// entries stored into `os.networkInterfaces()`; storage `codes.js`): a read
/// of a key an object never has (`d.address`) adds no key to its layout.
/// Such a read may leave a field node on the object's template (no writer,
/// no slot, not definite) only when the read's receiver set holds the
/// object before it holds ⊤: which of the two arrives first is the order of
/// the solve, not a fact (one runtime record instead of one per call changes
/// it on r02 both ways, sites and stores equal).
#[test]
fn a_read_of_an_absent_key_adds_no_key() {
    let pf = with_cache(
        "const os = require(\"node:os\");\n        const ifaces: any = os.networkInterfaces();\n        ifaces[k] = [{ mac: String(Math.random()) }];\n        for (const dev in ifaces) ifaces[dev].forEach((d: any) => console.log(d.address, d.family));\n        console.log(req(\"/d1-\" + Date.now() + \".json\"));",
    );
    let t = tmpl_with(&pf, "mac");
    for f in t.fields.iter().filter(|f| f.key != "mac") {
        assert_eq!(
            f.writers_ctor + f.writers_post,
            0,
            "{} .{}",
            t.display,
            f.key
        );
        assert!(f.slot.is_none() && !f.definite, "{} .{}", t.display, f.key);
    }
}

/// CJSLINK4 shape 2 (r02: protobufjs `enum.js`/`object.js` literals, the
/// receiver of a call of an unknown function value): the layout's fields
/// are the keys the program stores; `adds_keys` counts store and escape
/// events per object of the layout, so its size is no key count (only
/// `adds_keys != 0` is a fact).
#[test]
fn an_escaped_receiver_keeps_its_stored_keys() {
    let pf = with_cache(
        "const o: any = {};\n        o.pa = 1;\n        o.pb = \"x\";\n        const f: any = new Function(process.argv[4]);\n        f.call(o);\n        console.log(req(\"/d1-\" + Date.now() + \".json\"));",
    );
    let t = tmpl_with(&pf, "pa");
    assert!(
        t.fields
            .iter()
            .any(|f| f.key == "pb" && f.writers_ctor + f.writers_post > 0),
        "{}",
        pf.dump_text()
    );
    assert!(t.escape.is_some() && t.adds_keys != 0, "{}", pf.dump_text());
}
