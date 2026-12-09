use super::*;

#[test]
fn module_const() {
    let pf = facts(
        r#"import { Module } from "node:module";
class Box { v: any = 0; }
const box = new Box();
const p: any = Module.prototype;
p.rtobj15Data = "observed";
const result: any = require("node:module");
function read(o: any) { return o.prototype.rtobj15Data; }
box.v = read(result);
console.log("result", result === Module, typeof result, box.v);
"#,
    );
    let v = &field(tmpl(&pf, "Box"), "v").kind;
    eprintln!("Box.v top={} prims={:#x}", v.top, v.prims);
    assert!(
        !v.top && v.prims & crate::model::prim::STR != 0,
        "expected the concrete prototype store"
    );
}

#[test]
fn module_loader() {
    let pf = facts(
        r#"import { Module } from "node:module";
import { createRequire } from "node:module";
class Box { v: any = 0; }
const box = new Box();
const p: any = Module.prototype;
p.rtobj15Data = "observed";
function through(load: any): any { return load("node:module"); }
const result = through(createRequire("/tmp/example.cjs"));
function read(o: any) { return o.prototype.rtobj15Data; }
box.v = read(result);
console.log("result", result === Module, typeof result, box.v);
"#,
    );
    let v = &field(tmpl(&pf, "Box"), "v").kind;
    eprintln!("Box.v top={} prims={:#x}", v.top, v.prims);
    assert!(
        !v.top && v.prims & crate::model::prim::STR != 0,
        "expected the concrete prototype store"
    );
}

#[test]
fn module_process() {
    let pf = facts(
        r#"import { Module } from "node:module";
class Box { v: any = 0; }
const box = new Box();
const p: any = Module.prototype;
p.rtobj15Data = "observed";
const result = process.getBuiltinModule("node:module");
function read(o: any) { return o.prototype.rtobj15Data; }
box.v = read(result);
console.log("result", result === Module, typeof result, box.v);
"#,
    );
    let v = &field(tmpl(&pf, "Box"), "v").kind;
    eprintln!("Box.v top={} prims={:#x}", v.top, v.prims);
    assert!(
        !v.top && v.prims & crate::model::prim::STR != 0,
        "expected the concrete prototype store"
    );
}

#[test]
fn stream_namespace() {
    let pf = facts(
        r#"import { Stream } from "node:stream";
class Box { v: any = 0; }
const box = new Box();
const p: any = Stream.prototype;
p.rtobj15Data = "observed";
function folded() { return require("node:stream"); }
const result = folded();
function read(o: any) { return o.prototype.rtobj15Data; }
box.v = read(result);
console.log("result", result === Stream, typeof result, box.v);
"#,
    );
    let v = &field(tmpl(&pf, "Box"), "v").kind;
    eprintln!("Box.v top={} prims={:#x}", v.top, v.prims);
    assert!(
        !v.top && v.prims & crate::model::prim::STR != 0,
        "expected the concrete prototype store"
    );
}

#[test]
fn stream_const() {
    let pf = facts(
        r#"import { Stream } from "node:stream";
class Box { v: any = 0; }
const box = new Box();
const p: any = Stream.prototype;
p.rtobj15Data = "observed";
const result: any = require("node:stream");
function read(o: any) { return o.prototype.rtobj15Data; }
box.v = read(result);
console.log("result", result === Stream, typeof result, box.v);
"#,
    );
    let v = &field(tmpl(&pf, "Box"), "v").kind;
    eprintln!("Box.v top={} prims={:#x}", v.top, v.prims);
    assert!(
        !v.top && v.prims & crate::model::prim::STR != 0,
        "expected the concrete prototype store"
    );
}

#[test]
fn module_self() {
    let pf = facts(
        r#"import { Module } from "node:module";
class Box { v: any = 0; }
const box = new Box();
const p: any = Module.prototype;
p.rtobj15Data = "observed";
const result: any = Module.Module;
function read(o: any) { return o.prototype.rtobj15Data; }
box.v = read(result);
console.log("result", result === Module, typeof result, box.v);
"#,
    );
    let v = &field(tmpl(&pf, "Box"), "v").kind;
    eprintln!("Box.v top={} prims={:#x}", v.top, v.prims);
    assert!(
        !v.top && v.prims & crate::model::prim::STR != 0,
        "expected the concrete prototype store"
    );
}

#[test]
fn const_module_reads_the_current_default_export() {
    let pf = facts(
        r#"
class Box { v: any = 0; }
const box = new Box();
const result: any = require("node:module");
function ns() { return require("node:module"); }
function replace(o: any) { o.default = { prototype: { observed: "replacement" } }; }
replace(ns());
function read(v: any) { return v.prototype.observed; }
box.v = read(result);
console.log(box.v);
"#,
    );
    let kind = &field(tmpl(&pf, "Box"), "v").kind;
    assert!(
        kind.prims & crate::model::prim::STR != 0,
        "missing the replacement default export"
    );
}

#[test]
fn stream_namespace_forwards_a_replaced_prototype() {
    let pf = facts(
        r#"
import { Stream } from "node:stream";
class Box { v: any = 0; }
const box = new Box();
function replace(ctor: any) { ctor.prototype = { observed: "replacement" }; }
function namespace() { return require("node:stream"); }
function read(o: any) { return o.prototype.observed; }
replace(Stream);
box.v = read(namespace());
console.log(box.v);
"#,
    );
    let kind = &field(tmpl(&pf, "Box"), "v").kind;
    assert!(
        kind.prims & crate::model::prim::STR != 0,
        "missing the replacement prototype"
    );
}

#[test]
fn registry_shared_and_installed_objects() {
    let pf = facts(
        r#"
class Box { shared: any = 0; installed: any = 0; }
const box = new Box();
function fsValue(load: any): any { return load("fs/promises"); }
function timersValue(load: any): any { return load("timers/promises"); }
function fsParent(): any { return require("node:fs").promises; }
function markShared(o: any) { o.sharedMarker = "shared"; }
function markInstalled(o: any) { o.installedMarker = "installed"; }
function shared(o: any) { return o.sharedMarker; }
function installed(o: any) { return o.installedMarker; }
const load = Reflect.get(process, "getBuiltinModule");
markShared(fsValue(load));
box.shared = shared(timersValue(load));
if (process.argv[3] === "arm") markInstalled(fsParent());
box.installed = installed(fsValue(load));
console.log("registry", box.shared, box.installed);
"#,
    );
    for key in ["shared", "installed"] {
        let kind = &field(tmpl(&pf, "Box"), key).kind;
        assert!(
            !kind.top && kind.prims & crate::model::prim::STR != 0,
            "Box.{key} top={} prims={:#x}",
            kind.top,
            kind.prims
        );
    }
}

#[test]
fn deep_dispatch_returns_the_method_result_not_the_registry_stub() {
    let pf = facts(
        r#"
class Box { v: any = 0; }
const seen = new Box();
const loader = Reflect.get(process, "getBuiltinModule");
function missing(load: any) { return load("fs/promises"); }
const key = missing(loader);
key.numberOrMarker = "registry";
const ended = { numberOrMarker: 17 };
const obj = new Proxy({ step(n: number): any {
    if (n === 0) return ended;
    return walk(n - 1);
} }, {});
function walk(n: number): any { return obj.step(n); }
const shallow = walk(2);
const deep = walk(550);
seen.v = deep.numberOrMarker;
console.log("shallow", shallow === ended, shallow.numberOrMarker);
console.log("deep", deep === ended, deep === key, seen.v);
"#,
    );
    // The runtime dispatches at any depth (no shared stub past 512 nested
    // calls), so the deep result is `ended` and never the registry's object.
    let kind = &field(tmpl(&pf, "Box"), "v").kind;
    assert!(
        !kind.top && kind.objs.is_empty() && kind.builtin_objs == 0,
        "{kind:?}"
    );
    assert_eq!(kind.prims, crate::model::prim::NUM, "{kind:?}");
}

#[test]
fn handle_constructor_pause() {
    let pf = facts(
        r#"
class Box { v: any = 0; }
const seen = new Box();
const loader = Reflect.get(process, "getBuiltinModule");
function missing(load: any) { return load("fs/promises"); }
const shared = missing(loader);
const handle: any = process.stdin.pause();
function readConstructor(h: any) { return h.constructor; }
const ctor = readConstructor(handle);
console.log("ctor", typeof ctor, ctor === shared);
if (ctor) ctor.laneMarker19 = "handle-read";
seen.v = shared.laneMarker19;
console.log("read", seen.v);
"#,
    );
    let kind = &field(tmpl(&pf, "Box"), "v").kind;
    eprintln!("Box.v top={} prims={:#x}", kind.top, kind.prims);
    assert!(kind.top || kind.prims & crate::model::prim::STR != 0);
}

#[test]
fn handle_constructor_rl() {
    let pf = facts(
        r#"import { createInterface } from "node:readline";
class Box { v: any = 0; }
const seen = new Box();
const loader = Reflect.get(process, "getBuiltinModule");
function missing(load: any) { return load("fs/promises"); }
const shared = missing(loader);
const handle: any = createInterface({ input: process.stdin });
function readConstructor(h: any) { return h.constructor; }
const ctor = readConstructor(handle);
console.log("ctor", typeof ctor, ctor === shared);
if (ctor) ctor.laneMarker19 = "handle-read";
seen.v = shared.laneMarker19;
console.log("read", seen.v);
handle.close();
"#,
    );
    let kind = &field(tmpl(&pf, "Box"), "v").kind;
    eprintln!("Box.v top={} prims={:#x}", kind.top, kind.prims);
    assert!(kind.top || kind.prims & crate::model::prim::STR != 0);
}

#[test]
fn handle_constructor_headers() {
    let pf = facts(
        r#"
class Box { v: any = 0; }
const seen = new Box();
const loader = Reflect.get(process, "getBuiltinModule");
function missing(load: any) { return load("fs/promises"); }
const shared = missing(loader);
const handle: any = new Headers();
function readConstructor(h: any) { return h.constructor; }
const ctor = readConstructor(handle);
console.log("ctor", typeof ctor, ctor === shared);
if (ctor) ctor.laneMarker19 = "handle-read";
seen.v = shared.laneMarker19;
console.log("read", seen.v);
"#,
    );
    let kind = &field(tmpl(&pf, "Box"), "v").kind;
    eprintln!("Box.v top={} prims={:#x}", kind.top, kind.prims);
}

#[test]
fn via_handle_object_marker() {
    let pf = facts(
        r#"class Marker19 { n: number = 19; }

class Box { v: any = 0; }
const seen = new Box();
const loader = Reflect.get(process, "getBuiltinModule");
function missing(load: any) { return load("fs/promises"); }
const shared = missing(loader);
const handle: any = process.stdin.pause();
function readConstructor(h: any) { return h.constructor; }
const ctor = readConstructor(handle);
console.log("ctor", typeof ctor, ctor === shared);
const marker = new Marker19();
ctor.laneMarker19 = marker;
seen.v = shared.laneMarker19;
console.log("read", seen.v === marker, seen.v.n);
"#,
    );
    let kind = &field(tmpl(&pf, "Box"), "v").kind;
    eprintln!(
        "Box.v top={} prims={:#x} objs={:?} builtin_objs={}",
        kind.top, kind.prims, kind.objs, kind.builtin_objs
    );
    assert!(kind.top || kind.objs.contains(&tmpl(&pf, "Marker19").display));
}

#[test]
fn via_shared_object_marker() {
    let pf = facts(
        r#"class Marker19 { n: number = 19; }

class Box { v: any = 0; }
const seen = new Box();
const loader = Reflect.get(process, "getBuiltinModule");
function missing(load: any) { return load("fs/promises"); }
const shared = missing(loader);
const handle: any = process.stdin.pause();
function readConstructor(h: any) { return h.constructor; }
const ctor = readConstructor(handle);
console.log("ctor", typeof ctor, ctor === shared);
const marker = new Marker19();
shared.laneMarker19 = marker;
seen.v = shared.laneMarker19;
console.log("read", seen.v === marker, seen.v.n);
"#,
    );
    let kind = &field(tmpl(&pf, "Box"), "v").kind;
    eprintln!(
        "Box.v top={} prims={:#x} objs={:?} builtin_objs={}",
        kind.top, kind.prims, kind.objs, kind.builtin_objs
    );
    assert!(kind.top || kind.objs.contains(&tmpl(&pf, "Marker19").display));
}

#[test]
fn namespace_objects_keep_symbol_fields_and_share_string_overrides() {
    let pf = facts(
        r#"class Marker { n = 21; }
class Box { fs: any; first: any; second: any; stringKey: any; }
const seen = new Box();
const load = Reflect.get(process, "getBuiltinModule");
function fsA() { return load("fs"); }
function fsB() { return load("node:fs"); }
function cryptoA() { return load("crypto"); }
function cryptoB() { return load("node:crypto"); }
const fs1 = fsA(), fs2 = fsB();
const a = cryptoA(), b = cryptoB();
const marker = new Marker();
const sym = Symbol.for("rtobj21-marker");
fs1[sym] = marker;
a[sym] = marker;
a.rtobj21Value = marker;
seen.fs = fs2[sym];
seen.first = a[sym];
seen.second = b[sym];
seen.stringKey = b.rtobj21Value;
console.log("cached", fs1 === fs2, seen.fs === marker);
console.log("site", a === b, seen.first === marker, seen.second === undefined);
console.log("override", seen.stringKey === marker);
"#,
    );
    let box_template = tmpl(&pf, "Box");
    let marker = &tmpl(&pf, "Marker").display;
    for name in ["fs", "first", "stringKey"] {
        let kind = &field(box_template, name).kind;
        assert!(!kind.top && kind.objs.contains(marker), "{name}: {kind:?}");
    }
    // `crypto` is not cached (name_tables.rs): each load mints a fresh
    // namespace object, so the symbol store on `a` is absent on `b`. The
    // solver has one token per module namespace, the join of those objects:
    // `b[sym]` may read the marker beside `undefined` (a superset, sound).
    let separate = &field(box_template, "second").kind;
    assert!(
        !separate.top && separate.prims & crate::model::prim::UNDEF != 0,
        "{separate:?}"
    );
}

/// `Symbol.for(s)` and the String `"@@__perry_sf_" + s` are one key shape
/// (`SF_PREFIX`, key_shape.rs): the solver joins the two keys, so a read
/// under either sees a store under both. That is a superset of either
/// run-time key, sound; distinct storage is not required of the shape.
#[test]
fn registered_symbol_and_its_spelling_share_a_key_shape() {
    use crate::model::KeyShape;
    use perry_hir::Expr;

    let symbol = KeyShape::symbol_for("rtobj22");
    let string = KeyShape::of(&Expr::String("@@__perry_sf_rtobj22".into())).unwrap();
    assert!(symbol.meets(&string));
}
