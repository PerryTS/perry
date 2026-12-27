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
        assert!(
            !r.is_empty() && r.iter().all(|(v, _)| proven(v)),
            ".{key}: {r:?}"
        );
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
    assert!(
        !r.is_empty()
            && r.iter()
                .all(|(_, rs)| rs.iter().any(|x| x.contains("a.ts:W"))),
        ".y: {r:?}"
    );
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
    assert!(
        !r.is_empty()
            && r.iter()
                .all(|(v, rs)| proven(v) && rs.iter().any(|x| x.contains("a.ts:W"))),
        ".y: {r:?}"
    );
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
    assert!(
        !r.is_empty()
            && r.iter()
                .all(|(v, rs)| proven(v) && rs.iter().any(|x| x.contains("a.ts:W"))),
        ".y: {r:?}"
    );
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
    let id = h[0]
        .1
        .functions
        .iter()
        .find(|f| f.name == "gen")
        .expect("gen")
        .id;
    assert!(
        pf.body_reach.bodies.iter().any(|(_, i, _)| *i == id),
        "gen must run"
    );
}

// Rule KEY-SYM (defines): `Object.defineProperty(globalThis, s, desc)` with
// `s` a Symbol and nothing else (undici's global dispatcher,
// next/dist/compiled/@edge-runtime/primitives/load.js:
// `var t=Symbol.for("undici.globalDispatcher.1"); ...
// Object.defineProperty(globalThis,t,{value:e,writable:true,enumerable:false,configurable:false})`)
// defines one Symbol-keyed property (ECMA-262 7.1.19, 20.1.2.4 -> 10.1.6.3),
// no global binding. Before, it took the computed-key path: E5 HARD and the
// value under any key, a write of every global binding.

const UNDICI: &str = "var t = Symbol.for(\"undici.globalDispatcher.1\");\n\
function setGlobalDispatcher(e: any) { Object.defineProperty(globalThis, t, { value: e, writable: true, enumerable: false, configurable: false }); }\n\
function getGlobalDispatcher(): any { const g: any = globalThis; return g[t]; }\n";

#[test]
fn keysym_define_symbol_key_keeps_global_bindings() {
    global_reads_proven(&format!("{UNDICI}setGlobalDispatcher(new W());"));
}

/// The value call (`const dp = Object.defineProperty`) takes the same path.
#[test]
fn keysym_define_value_call_symbol_key_keeps_global_bindings() {
    global_reads_proven(
        "var t = Symbol.for(\"undici.globalDispatcher.1\");\n\
const dp = Object.defineProperty;\n\
function setGlobalDispatcher(e: any) { dp(globalThis, t, { value: e, writable: true, enumerable: false, configurable: false }); }\n\
setGlobalDispatcher(new W());",
    );
}

/// A getter under a Symbol-only key: no binding read calls it.
#[test]
fn keysym_define_symbol_key_getter_keeps_global_bindings() {
    global_reads_proven(
        "var t = Symbol.for(\"u.g.1\");\n\
Object.defineProperty(globalThis, t, { get() { return new W(); }, configurable: true });",
    );
}

/// KEEP: the defined value reaches the Symbol-keyed read (`globalThis[t]`).
#[test]
fn keysym_define_symbol_key_value_reaches_read() {
    let src = format!(
        "{HEAD}{UNDICI}setGlobalDispatcher(new W());\n\
function use() {{ const w = getGlobalDispatcher(); console.log(w.y); }}\n\
use();\n"
    );
    let pf = facts(&src);
    let r = reads(&pf, &src, "y");
    assert!(
        !r.is_empty()
            && r.iter()
                .all(|(v, rs)| !proven(v) || rs.iter().any(|x| x.contains("a.ts:W"))),
        ".y: {r:?}"
    );
}

/// KEEP: what the getter returns reaches the Symbol-keyed read.
#[test]
fn keysym_define_symbol_key_getter_reaches_read() {
    let src = format!(
        "{HEAD}var t = Symbol.for(\"u.g.1\");\n\
Object.defineProperty(globalThis, t, {{ get() {{ return new W(); }}, configurable: true }});\n\
function use() {{ const g: any = globalThis; const w = g[t]; console.log(w.y); }}\n\
use();\n"
    );
    let pf = facts(&src);
    let r = reads(&pf, &src, "y");
    assert!(
        !r.is_empty()
            && r.iter()
                .all(|(v, rs)| !proven(v) || rs.iter().any(|x| x.contains("a.ts:W"))),
        ".y: {r:?}"
    );
}

/// KEEP: a key that may be a String or a Symbol still names every binding:
/// the read of `Object` sees the defined value or stays unproven.
#[test]
fn keysym_define_string_or_symbol_key_still_names_bindings() {
    let src = format!(
        "{HEAD}function pick(n: string): any {{ return n.length > 3 ? n : Symbol.for(n); }}\n\
function def(n: string) {{ Object.defineProperty(globalThis, pick(n), {{ value: new W(), writable: true, configurable: true }}); }}\n\
def(\"Object\");\n\
function use() {{ const o: any = Object; console.log(o.y); }}\n\
use();\n"
    );
    let pf = facts(&src);
    let r = reads(&pf, &src, "y");
    assert!(
        !r.is_empty()
            && r.iter()
                .all(|(v, rs)| !proven(v) || rs.iter().any(|x| x.contains("a.ts:W"))),
        ".y: {r:?}"
    );
}

/// graceful-fs (`var gracefulQueue; ... gracefulQueue = Symbol.for('graceful-fs.queue')`
/// or `'___graceful-fs.queue'`; `Object.defineProperty(context, gracefulQueue,
/// { get: function () { return queue } })` on `global` and `fs`): a key that
/// may be a Symbol, one String constant or `undefined` (the hoisted `var`
/// read before its assignment) defines by name and under the any-Symbol
/// shape; no global binding is written.
const GRACEFUL: &str = "var gracefulQueue: any;\n\
if (typeof Symbol === 'function' && typeof Symbol.for === 'function') { gracefulQueue = Symbol.for('graceful-fs.queue'); } else { gracefulQueue = '___graceful-fs.queue'; }\n\
function publishQueue(context: any, queue: any) { Object.defineProperty(context, gracefulQueue, { get: function () { return queue; } }); }\n\
const g: any = globalThis;\n";

#[test]
fn keysym_define_symbol_or_string_key_keeps_global_bindings() {
    global_reads_proven(&format!(
        "{GRACEFUL}if (!g[gracefulQueue]) {{ publishQueue(g, [new W()]); }}"
    ));
}

/// KEEP: the getter's result reaches a read under the String spelling.
#[test]
fn keysym_define_symbol_or_string_key_string_read_sees_getter() {
    let src = format!(
        "{HEAD}{GRACEFUL}publishQueue(g, new W());\n\
function use() {{ const w = g['___graceful-fs.queue']; console.log(w.y); }}\n\
use();\n"
    );
    let pf = facts(&src);
    let r = reads(&pf, &src, "y");
    assert!(
        !r.is_empty()
            && r.iter()
                .all(|(v, rs)| !proven(v) || rs.iter().any(|x| x.contains("a.ts:W"))),
        ".y: {r:?}"
    );
}

// Rule KEY-SYM (stores): a key that may be a Symbol or `undefined` (a
// hoisted `var`, or a captured binding read before its assignment:
// next-server's `tk[t_] = new Map` with `t_ = Symbol.for("@next/cache-handlers-map")`)
// writes the `undefined` name and the Symbol-keyed property, no other
// global binding.
const MAYBE_UNDEF: &str = "var k: any;\n\
function put() { const g: any = globalThis; g[k] = new W(); }\n\
k = Symbol.for(\"@app/map\");\n\
put();\n";

#[test]
fn keysym_symbol_or_undefined_key_store_keeps_global_bindings() {
    global_reads_proven(MAYBE_UNDEF);
}

/// KEEP: the stored value reaches the registry-symbol read.
#[test]
fn keysym_symbol_or_undefined_key_value_reaches_symbol_read() {
    let src = format!(
        "{HEAD}{MAYBE_UNDEF}function use() {{ const g: any = globalThis; const w = g[Symbol.for(\"@app/map\")]; console.log(w.y); }}\n\
use();\n"
    );
    let pf = facts(&src);
    let r = reads(&pf, &src, "y");
    assert!(
        !r.is_empty()
            && r.iter()
                .all(|(v, rs)| !proven(v) || rs.iter().any(|x| x.contains("a.ts:W"))),
        ".y: {r:?}"
    );
}

#[test]
fn keysym_symbol_setter_keeps_global_bindings() {
    global_reads_proven(
        "const s = Symbol.for('setter'); const dp = Object.defineProperty;
         dp(globalThis, s, { set(v) { console.log(v); } });",
    );
}

#[test]
fn keysym_define_survives_global_any_disable() {
    global_reads_proven(&format!(
        "{UNDICI}setGlobalDispatcher(new W()); new TextEncoderStream();"
    ));
}

const REPLACE_OBJECT: &str = "const key = Symbol.for('setter');
const g: any = globalThis;
const dp = Object.defineProperty;
dp(g, key, { set(v) { g.Object = v; } });";

#[test]
fn keysym_string_store_does_not_run_symbol_setter() {
    global_reads_proven(&format!("{REPLACE_OBJECT}\ng.unrelated = new W();"));
}

#[test]
fn keysym_symbol_store_runs_symbol_setter() {
    let src = format!(
        "{HEAD}let seen: any; const g: any = globalThis;
         const key = Symbol.for('setter'); const dp = Object.defineProperty;
         dp(g, key, {{ set(v: any) {{ seen = v; }} }});
         g[key] = new W();
         function use() {{ console.log(seen.y); }}
         use();"
    );
    let pf = facts(&src);
    let r = reads(&pf, &src, "y");
    assert!(
        r.iter()
            .any(|(_, receivers)| receivers.iter().any(|name| name.contains("a.ts:W"))),
        "setter argument did not reach seen: {r:?}"
    );
}

#[test]
fn keysym_unrelated_read_does_not_run_symbol_getter() {
    global_reads_proven(
        "const g: any = globalThis;
         const key = Symbol.for('getter');
         const dp = Object.defineProperty;
         dp(g, key, { get() { g.Object = new W(); return 1; } });
         console.log(g.unrelated);",
    );
}

/// OrdinarySetWithOwnDescriptor calls an inherited setter with the
/// original receiver. Its argument must survive projection onto Symbol.
#[test]
fn keysym_inherited_setter_keeps_receiver_and_argument() {
    let src = format!(
        "{HEAD}const g: any = globalThis; const k = Symbol.for('inherited');
         const dp = Object.defineProperty;
         dp(g, k, {{ set(v: any) {{ this.seen = v; }} }});
         const child = Object.create(g);
         child[k] = new W();
         function use() {{ const value = child.seen; console.log(value.y); }}
         use();"
    );
    let pf = facts(&src);
    let r = reads(&pf, &src, "y");
    assert!(
        r.iter()
            .any(|(_, receivers)| receivers.iter().any(|name| name.contains("a.ts:W"))),
        "inherited setter receiver: {r:?}"
    );
}

/// A descriptor query exposes the installed function without invoking it.
#[test]
fn keysym_descriptor_query_preserves_setter() {
    let src = format!(
        "{HEAD}let seen: any; const g: any = globalThis;
         const k = Symbol.for('descriptor'); const dp = Object.defineProperty;
         dp(g, k, {{ set(v: any) {{ seen = v; }} }});
         const desc = Object.getOwnPropertyDescriptor(g, k);
         if (desc && desc.set) {{ desc.set(new W()); }}
         function use() {{ console.log(seen.y); }}
         use();"
    );
    let pf = facts(&src);
    let r = reads(&pf, &src, "y");
    assert!(
        r.iter()
            .any(|(_, receivers)| receivers.iter().any(|name| name.contains("a.ts:W"))),
        "descriptor setter identity: {r:?}"
    );
}

/// A definition installs its setter. Only a later [[Set]] can call it.
#[test]
fn keysym_define_does_not_run_its_setter() {
    global_reads_proven(
        "const g: any = globalThis; const k = Symbol.for('setter');
         const dp = Object.defineProperty;
         dp(g, k, { set(v: any) { this.Object = new W(); } });",
    );
}

#[test]
fn keysym_store_survives_global_any_disable() {
    global_reads_proven(
        "const g: any = globalThis; let k = Symbol.for('store-before-disable');
         g[k] = new W(); new TextEncoderStream();",
    );
}

fn check_seen(src: &str, w: bool) {
    let src = format!(
        "class V {{ x = 1 }} class W {{ x = 2 }} let seen = new V();\n{src}\nfunction use() {{ console.log(seen.x); }} use();"
    );
    let r = reads(&facts(&src), &src, "x");
    assert_eq!(r.len(), 1, "{r:?}");
    assert!(proven(&r[0].0), "{r:?}");
    let names = &r[0].1;
    assert!(names.iter().any(|name| name.ends_with("a.ts:V")), "{r:?}");
    assert_eq!(
        names.iter().any(|name| name.ends_with("a.ts:W")),
        w,
        "{r:?}"
    );
}

#[test]
fn keysym_proxy_setter_forwards_value() {
    check_seen(
        "const k = Symbol.for('setter'); const dp = Object.defineProperty;
        function setSeen(v) { seen = v; }
        dp(globalThis, k, {set: new Proxy(setSeen, {})});
        globalThis[k] = new W();",
        true,
    );
}

#[test]
fn keysym_proxy_getter_runs_apply_trap() {
    check_seen(
        "const k = Symbol.for('getter'); const dp = Object.defineProperty;
        const getter = new Proxy(function() { return 1; }, {apply() { seen = new W(); }});
        dp(globalThis, k, {get: getter}); void globalThis[k];",
        true,
    );
}

#[test]
fn keysym_proxy_getter_over_function_prototype_is_callable() {
    check_seen(
        "const k = Symbol.for('prototype'); const dp = Object.defineProperty;
        const get = new Proxy(Function.prototype, {apply() { seen = new W(); return 1; }});
        dp(globalThis, k, {get}); console.log(globalThis[k]);",
        true,
    );
}

#[test]
fn keysym_proxy_getter_over_math_is_not_callable() {
    check_seen(
        "const k = Symbol.for('namespace'); const dp = Object.defineProperty;
        const get = new Proxy(Math, {apply() { seen = new W(); return 1; }});
        try { dp(globalThis, k, {get}); console.log(globalThis[k]); } catch (e) {}",
        false,
    );
}

#[test]
fn keysym_string_descriptor_query_excludes_symbol_setter() {
    let src = format!(
        "{HEAD}let seen: any = new V(); const g: any = globalThis;
         const k = Symbol.for('descriptor'); const dp = Object.defineProperty;
         dp(g, k, {{ set(v: any) {{ seen = v; }} }});
         dp(g, 'plain', {{ value: 1 }});
         const desc = Object.getOwnPropertyDescriptor(g, 'plain');
         if (desc && desc.set) {{ desc.set(new W()); }}
         function use() {{ console.log(seen.x); }}
         use();"
    );
    let pf = facts(&src);
    let r = reads(&pf, &src, "x");
    assert!(
        !r.is_empty()
            && r.iter()
                .all(|(v, receivers)| proven(v)
                    && receivers.iter().all(|name| !name.contains("a.ts:W"))),
        "String descriptor acquired the Symbol setter: {r:?}"
    );
}

#[test]
fn keysym_descriptor_query_does_not_invoke_getter() {
    check_seen(
        "const k = Symbol.for('getter'); const dp = Object.defineProperty;
        dp(globalThis, k, {get() { seen = new W(); }});
        Object.getOwnPropertyDescriptor(globalThis, k);",
        false,
    );
}

#[test]
fn keysym_plural_descriptor_returns_getter_without_running_it() {
    check_seen(
        "const o = { get item() { seen = new W(); return 1; } };
        Object.getOwnPropertyDescriptors(o);",
        false,
    );
}

#[test]
fn keysym_reflect_descriptor_value_call_excludes_unrelated_setter() {
    check_seen(
        "const o = { set other(v) { seen = v; }, plain: 0 };
        const describe = Reflect.getOwnPropertyDescriptor;
        const d = describe(o, 'plain'); if (d.set) d.set(new W());",
        false,
    );
}

#[test]
fn keysym_singular_descriptor_skips_proxy_own_keys() {
    check_seen(
        "const p = new Proxy({ plain: 1 }, {
        ownKeys() { seen = new W(); return ['plain']; }
    }); Object.getOwnPropertyDescriptor(p, 'plain');",
        false,
    );
}

#[test]
fn keysym_plural_descriptor_runs_proxy_own_keys() {
    check_seen(
        "const p = new Proxy({ plain: 1 }, {
        ownKeys() { seen = new W(); return ['plain']; }
    }); Object.getOwnPropertyDescriptors(p);",
        true,
    );
}

#[test]
fn keysym_descriptor_reads_getter_on_proxy_trap_result() {
    check_seen(
        "const p = new Proxy({}, { getOwnPropertyDescriptor() {
        return { configurable: true, get value() { seen = new W(); return 1; } };
    } }); Object.getOwnPropertyDescriptor(p, 'plain');",
        true,
    );
}

#[test]
fn keysym_ordinary_descriptor_excludes_inherited_data() {
    check_seen(
        "const p = { value: new W() }; const o = Object.create(p);
        const d = Object.getOwnPropertyDescriptor(o, 'value'); if (d) seen = d.value;",
        false,
    );
}

#[test]
fn descriptor_symbol_query_excludes_string_setter() {
    check_seen(
        "const dp = Object.defineProperty;
        dp(globalThis, 'plain', {set(v) { seen = v; }});
        const k = Symbol.for('descriptor');
        dp(globalThis, k, {value: 1});
        const d = Object.getOwnPropertyDescriptor(globalThis, k);
        if (d && d.set) d.set(new W());",
        false,
    );
}

fn check_descriptor_data(src: &str, expected: &[&str]) {
    let src = format!(
        "class V {{ x = 1 }} class W {{ x = 2 }}\n{src}
        function use() {{ console.log(d.value.x); }} use();"
    );
    let pf = facts(&src);
    let at = src.find("function use").unwrap();
    let sites: Vec<_> = pf
        .sites
        .iter()
        .filter(|s| s.key == "x" && !s.is_call && s.byte_offset as usize >= at)
        .collect();
    assert_eq!(sites.len(), 1);
    let site = sites[0];
    assert!(!site.top, "{:?}", site.verdict);
    // FromPropertyDescriptor represents data and accessor descriptors in
    // the same box. Reading its value may also take the undefined arm.
    assert!(
        site.receivers
            .iter()
            .all(|r| r == "primitive:undefined (TypeError)"
                || expected.iter().any(|suffix| r.ends_with(suffix))),
        "{:?}",
        site.receivers
    );
    for suffix in expected {
        assert!(
            site.receivers.iter().any(|r| r.ends_with(suffix)),
            "{:?}",
            site.receivers
        );
    }
}

#[test]
fn descriptor_string_data_excludes_ordinary_symbol_value() {
    check_descriptor_data(
        "const k = Symbol.for('descriptor');
        const o = {text: new V()};
        Object.defineProperty(o, k, {value: new W()});
        const d = Object.getOwnPropertyDescriptor(o, 'text');",
        &["a.ts:V"],
    );
}

#[test]
fn descriptor_ordinary_symbol_accessor_keeps_receiver_and_key() {
    let source = "const k = Symbol.for('descriptor');
        const o = { text: 0 };
        Object.defineProperty(o, k, {set(v) { seen = v; }});";
    check_seen(
        &format!(
            "{source} const d = Object.getOwnPropertyDescriptor(o, 'text');
        if (d && d.set) d.set(new W());"
        ),
        false,
    );
    check_seen(
        &format!(
            "{source} const d = Object.getOwnPropertyDescriptor(o, k);
        if (d && d.set) d.set(new W());"
        ),
        true,
    );
}

#[test]
fn descriptor_global_symbol_data_keeps_key() {
    let source = "const k = Symbol.for('descriptor');
        Object.defineProperty(globalThis, 'plain', {value: new V()});
        Object.defineProperty(globalThis, k, {value: new W()});";
    check_descriptor_data(
        &format!("{source} const d = Object.getOwnPropertyDescriptor(globalThis, 'plain');"),
        &["a.ts:V"],
    );
    check_descriptor_data(
        &format!("{source} const d = Object.getOwnPropertyDescriptor(globalThis, k);"),
        &["a.ts:W"],
    );
}

#[test]
fn require_coercion_member_observes_program_write() {
    check_seen(
        "import { createRequire } from 'node:module';
        const req: any = createRequire('/a.js');
        req[Symbol.toPrimitive] = function() { seen = new W(); return 'ok'; };
        const target = {};
        Object.getOwnPropertyDescriptor(target, req);",
        true,
    );
}

#[test]
fn require_object_tag_member_tracks_own_write() {
    let source = "import { createRequire } from 'node:module';
        const req: any = createRequire('/a.js');";
    let query = "const f = req[Symbol.toStringTag]; if (f) f();";
    check_seen(&format!("{source} {query}"), false);
    check_seen(
        &format!(
            "{source}
        req[Symbol.toStringTag] = function() {{ seen = new W(); }};
        {query}"
        ),
        true,
    );
}

#[test]
fn descriptor_data_preserves_explicit_undefined() {
    check_descriptor_data(
        "const key = Symbol.for('descriptor');
        Object.defineProperty(globalThis, key, {value: Date.now() ? new V() : undefined});
        const d = Object.getOwnPropertyDescriptor(globalThis, key);",
        &["a.ts:V", "primitive:undefined (TypeError)"],
    );
}

#[test]
fn keysym_capture_stack_preserves_unrelated_global_bindings() {
    global_reads_proven("Error.captureStackTrace(globalThis);");
}

#[test]
fn capture_stack_locked_ordinary_replacement_includes_formatter_value() {
    let src = "class V { x = 1 } class W { x = 2 }
        const t: any = {};
        Object.defineProperty(t, 'stack', { value: new V(), writable: false, configurable: false });
        Error.prepareStackTrace = function () { return new W(); };
        try { Error.captureStackTrace(t); } catch (e) {}
        function use() { console.log(t.stack.x); } use();";
    let r = reads(&facts(src), src, "x");
    assert_eq!(r.len(), 1, "{r:?}");
    assert!(r[0].1.iter().any(|name| name.ends_with("a.ts:W")), "{r:?}");
}

#[test]
fn capture_stack_ordinary_descriptor_does_not_format_until_read() {
    check_seen(
        "const t = {};
        Error.prepareStackTrace = function () { seen = new W(); return 1; };
        Error.captureStackTrace(t); Object.getOwnPropertyDescriptor(t, 'stack');",
        false,
    );
}

#[test]
fn capture_stack_ordinary_getter_uses_its_call_receiver() {
    check_seen(
        "const t = {}; const alternate = { slot: new W() };
        Error.prepareStackTrace = function(receiver, frames) { return receiver.slot; };
        Error.captureStackTrace(t);
        const d = Object.getOwnPropertyDescriptor(t, 'stack'); seen = d.get.call(alternate);",
        true,
    );
}

#[test]
fn capture_stack_error_subclass_reaches_formatter() {
    check_seen(
        "class E extends Error {}
        Error.prepareStackTrace = function () { seen = new W(); return 1; };
        const e = new E(m); console.log(e.stack);",
        true,
    );
}
