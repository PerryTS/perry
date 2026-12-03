//! Runtime value encoding and core JS semantics on the web target (`wasm_runtime.js`).

use super::{run_web_source, run_web_source_then, run_web_source_with_dom, STUB_DOM};
use crate::compile_modules_to_wasm_html;

// Non-canonical NaNs whose upper 16 bits match Perry NaN-box tags (0x7FFC..0x7FFF)
// canonicalize to quiet NaN 0x7FF8_0000_0000_0000 instead of impersonating undefined,
// null, booleans, handles, int32s, or strings; -0 and ±Infinity survive unchanged.
#[test]
fn nan_payloads_canonicalize_without_forging_tags_and_preserve_special_numbers() {
    assert_eq!(
        run_web_source_then(
            r#"
const buf = new ArrayBuffer(8);
const dv = new DataView(buf);
const f64 = new Float64Array(buf);
const payloads: [number, number][] = [
  [0x7ffc0000, 0x00000001], // TAG_UNDEFINED
  [0x7ffc0000, 0x00000002], // TAG_NULL
  [0x7ffc0000, 0x00000003], // TAG_FALSE
  [0x7ffc0000, 0x00000004], // TAG_TRUE
  [0x7ffd0000, 0x00000001], // POINTER_TAG handle 1
  [0x7ffe0000, 0x0000002a], // INT32_TAG 42
  [0x7fff0000, 0x00000000], // STRING_TAG 0
];
function id(x: any): any { return x; }
const results: string[] = [];
for (let i = 0; i < payloads.length; i++) {
  dv.setUint32(4, payloads[i][0], true);
  dv.setUint32(0, payloads[i][1], true);
  const v: any = id(f64[0]);
  const ok = typeof v === "number" && Number.isNaN(v) && v !== undefined && v !== null && v !== true && v !== false && Number.isNaN(v + 1);
  results.push(ok ? "nan" : "FORGED:" + typeof v + ":" + String(v));
}
const negZero: any = id(-0);
const posInf: any = id(Infinity);
const negInf: any = id(-Infinity);
const frac: any = id(3.25);
console.log(results.join(","));
console.log([Object.is(negZero, -0), Object.is(negZero, 0), posInf === Infinity, negInf === -Infinity, frac].join(","));
"#,
            r#"
const buf = new ArrayBuffer(8);
const u64 = new BigUint64Array(buf);
const f64 = new Float64Array(buf);
const tags = [
  0x7FFC_0000_0000_0001n,
  0x7FFC_0000_0000_0002n,
  0x7FFC_0000_0000_0003n,
  0x7FFC_0000_0000_0004n,
  0x7FFD_0000_0000_0001n,
  0x7FFE_0000_0000_002An,
  0x7FFF_0000_0000_0000n,
];
const canonBits = 0x7FF8_0000_0000_0000n;
let allCanon = true;
for (const raw of tags) {
  u64[0] = raw;
  const forged = f64[0];
  if (__jsValueToBits(forged) !== canonBits) allCanon = false;
  if (f64ToU64(fromJsValue(forged)) !== canonBits) allCanon = false;
  if (!Number.isNaN(__bitsToJsValue(__jsValueToBits(forged)))) allCanon = false;
  if (!Number.isNaN(toJsValue(fromJsValue(forged)))) allCanon = false;
}
const negZeroBits = __jsValueToBits(-0);
const specialsOk =
  negZeroBits === 0x8000_0000_0000_0000n &&
  Object.is(__bitsToJsValue(negZeroBits), -0) &&
  Object.is(fromJsValue(-0), -0) &&
  __bitsToJsValue(__jsValueToBits(Infinity)) === Infinity &&
  __bitsToJsValue(__jsValueToBits(-Infinity)) === -Infinity &&
  fromJsValue(Infinity) === Infinity &&
  fromJsValue(-Infinity) === -Infinity;
console.log("helpers", allCanon, specialsOk);
"#
        ),
        "nan,nan,nan,nan,nan,nan,nan\ntrue,false,true,true,3.25\nhelpers true true"
    );
}

// Worker bootstrap canonicalizes crafted NaNs (including through the Number(v) fallback)
// and filters with native JS truthiness (rejecting NaN and 0, keeping truthy values).
#[test]
fn worker_bootstrap_canonicalizes_nans_and_uses_js_truthiness() {
    let dom = format!(
        r#"{STUB_DOM}
const vm = require('node:vm');
const {{ resolveObjectURL }} = require('node:buffer');
const decode = atob;
globalThis.atob = s => {{ globalThis.__perryWasmB64 ??= s; return decode(s); }};
Object.defineProperty(navigator, 'hardwareConcurrency', {{ value: 4 }});
globalThis.Worker = class {{
  constructor(url) {{
    this.listeners = [];
    const self = {{ postMessage: data => setImmediate(() => [...this.listeners].forEach(l => l({{ data: structuredClone(data) }}))) }};
    this.scope = resolveObjectURL(url).text().then(src => {{
      const ctx = vm.createContext({{ self, TextDecoder }});
      vm.runInContext(src, ctx);
      const check = vm.runInContext(`(() => {{
        const b = new ArrayBuffer(8);
        const u = new BigUint64Array(b);
        const f = new Float64Array(b);
        u[0] = 0x7FFC_0000_0000_0001n;
        const forged = f[0];
        const viaNum = __jsValueToBits(forged) === 0x7FF8_0000_0000_0000n;
        const viaFallback = __jsValueToBits(() => {{}}) === 0x7FF8_0000_0000_0000n;
        const negZero = __jsValueToBits(-0) === 0x8000_0000_0000_0000n;
        const o = {{}};
        const reused = allocHandle(o) === allocHandle(o);
        return viaNum && viaFallback && negZero && reused;
      }})()`, ctx);
      globalThis.workerChecks = (globalThis.workerChecks ?? true) && check;
      return self;
    }});
  }}
  addEventListener(_, fn) {{ this.listeners.push(fn); }}
  removeEventListener(_, fn) {{ this.listeners = this.listeners.filter(l => l !== fn); }}
  postMessage(data) {{ this.scope.then(self => self.onmessage({{ data: structuredClone(data) }})); }}
}};
"#
    );
    assert_eq!(
        run_web_source_with_dom(
            r#"
import { parallelFilter } from "perry/thread";
const xs: any[] = [0, -0, NaN, "", false, null, undefined, 1, 2, "ok"];
for (let i = xs.length; i < 1024; i++) xs.push(NaN);
Promise.resolve(parallelFilter(xs, (v: any) => v)).then((out: any) => {
  console.log("filtered", out.join(","));
});
"#,
            &dom,
            "await new Promise(resolve => setTimeout(resolve, 200)); console.log('workerChecks', globalThis.workerChecks);"
        ),
        "filtered 1,2,ok\nworkerChecks true"
    );
}

// `is_truthy` matches native JS ToBoolean across BigInt 0n/1n, -0, NaN, empty string,
// objects, and symbols; `allocHandle` reuses handles with a single WeakMap/Map lookup.
#[test]
fn is_truthy_and_alloc_handle_match_js_semantics() {
    assert_eq!(
        run_web_source_then(
            r#"
const g: any = globalThis;
const cases: [string, any][] = [
  ["false", false],
  ["null", null],
  ["undef", undefined],
  ["zero", 0],
  ["negZero", -0],
  ["nan", NaN],
  ["empty", ""],
  ["zeroN", g.BigInt(0)],
  ["oneN", g.BigInt(1)],
  ["negOneN", g.BigInt(-1)],
  ["strZero", "0"],
  ["obj", {}],
  ["arr", []],
  ["sym", Symbol("s")],
];
const out: string[] = [];
for (let i = 0; i < cases.length; i++) {
  const v = cases[i][1];
  out.push(cases[i][0] + "=" + (v ? 1 : 0));
}
console.log(out.join(","));
"#,
            r#"
const rt = buildImports().rt;
const rtTruthyOk =
  rt.is_truthy(fromJsValue(0n)) === 0 &&
  rt.is_truthy(fromJsValue(1n)) === 1 &&
  rt.is_truthy(fromJsValue(-0)) === 0 &&
  rt.is_truthy(fromJsValue(NaN)) === 0 &&
  rt.is_truthy(fromJsValue("")) === 0 &&
  rt.is_truthy(fromJsValue({})) === 1;

let wmHas = 0;
let wmGet = 0;
let mHas = 0;
let mGet = 0;
const origWmHas = WeakMap.prototype.has;
const origWmGet = WeakMap.prototype.get;
const origMHas = Map.prototype.has;
const origMGet = Map.prototype.get;
WeakMap.prototype.has = function (...a) { wmHas++; return origWmHas.apply(this, a); };
WeakMap.prototype.get = function (...a) { wmGet++; return origWmGet.apply(this, a); };
Map.prototype.has = function (...a) { mHas++; return origMHas.apply(this, a); };
Map.prototype.get = function (...a) { mGet++; return origMGet.apply(this, a); };
try {
  const obj = { k: 1 };
  const fn = () => 1;
  const sym = Symbol("unique");
  const regSym = Symbol.for("perry.runtime.value.test");
  const o1 = allocHandle(obj), o2 = allocHandle(obj);
  const f1 = allocHandle(fn), f2 = allocHandle(fn);
  const s1 = allocHandle(sym), s2 = allocHandle(sym);
  const r1 = allocHandle(regSym), r2 = allocHandle(regSym);
  const bigId = allocHandle(0n);
  const reuseOk = o1 === o2 && f1 === f2 && s1 === s2 && r1 === r2 && handleStore.get(bigId) === 0n;
  const singleLookupOk = wmHas === 0 && mHas === 0 && wmGet === 4 && mGet === 5;
  const holdsOk = !__holdsProperties(undefined) && !__holdsProperties(null) && __holdsProperties(obj) && __holdsProperties(fn);
  console.log("bridge", rtTruthyOk, reuseOk, singleLookupOk, holdsOk);
} finally {
  WeakMap.prototype.has = origWmHas;
  WeakMap.prototype.get = origWmGet;
  Map.prototype.has = origMHas;
  Map.prototype.get = origMGet;
}
"#
        ),
        "false=0,null=0,undef=0,zero=0,negZero=0,nan=0,empty=0,zeroN=0,oneN=1,negOneN=1,strZero=1,obj=1,arr=1,sym=1\nbridge true true true true"
    );
}

// `string_len` reads `.length` directly (supporting custom getters and throwing on
// null/undefined), and `toLowerCase`/`toUpperCase`/`trim` dispatch to the receiver's own
// method instead of coercing arbitrary values with `String(...)`. Expected output is Node's.
#[test]
fn string_len_and_string_methods_follow_js_semantics() {
    assert_eq!(
        run_web_source(
            r#"
function catchType(f: () => any): string {
  try { return "ok:" + String(f()); } catch (e: any) { return e.name; }
}
const plainLen: any = { length: 42 };
const getterLen: any = { get length() { return 99; } };
class CustomLen { get length() { return 7; } }
const emptyObj: any = {};
const nul: any = null;
const undef: any = undefined;
console.log([
  "abc".length,
  [1, 2, 3].length,
  plainLen.length,
  getterLen.length,
  new CustomLen().length,
  String(emptyObj.length),
  catchType(() => nul.length),
  catchType(() => undef.length),
].join(","));

const customObj: any = {
  tag: "x",
  toLowerCase() { return "own-low:" + this.tag; },
  toUpperCase() { return "own-up:" + this.tag; },
  trim() { return "own-trim:" + this.tag; },
};
class CustomStr {
  toLowerCase() { return "cls-low"; }
  toUpperCase() { return "cls-up"; }
  trim() { return "cls-trim"; }
}
const num: any = 42;
console.log([
  "AbC".toLowerCase(),
  "AbC".toUpperCase(),
  "  hi  ".trim(),
  customObj.toLowerCase(),
  customObj.toUpperCase(),
  customObj.trim(),
  (new CustomStr() as any).toLowerCase(),
  (new CustomStr() as any).toUpperCase(),
  (new CustomStr() as any).trim(),
].join(","));
console.log([
  catchType(() => nul.toLowerCase()),
  catchType(() => undef.toUpperCase()),
  catchType(() => nul.trim()),
  catchType(() => num.toLowerCase()),
  catchType(() => num.toUpperCase()),
  catchType(() => num.trim()),
].join(","));
"#
        ),
        "3,3,42,99,7,undefined,TypeError,TypeError\nabc,ABC,hi,own-low:x,own-up:x,own-trim:x,cls-low,cls-up,cls-trim\nTypeError,TypeError,TypeError,TypeError,TypeError,TypeError"
    );
}

// `uint8array_length`, `uint8array_get`, and `uint8array_set` work on cross-realm and
// prototype-reparented Uint8Arrays without rejecting them via `instanceof Uint8Array`.
#[test]
fn uint8array_bridges_support_cross_realm_and_prototype_changed_views() {
    let dom = format!(
        r#"{STUB_DOM}
const vm = require('node:vm');
globalThis.crossRealmU8 = vm.runInNewContext('new Uint8Array([10, 20, 30])');
const clonedProtoU8 = new Uint8Array([5, 6]);
Object.setPrototypeOf(clonedProtoU8, Object.create(Object.getPrototypeOf(Uint8Array.prototype)));
globalThis.clonedProtoU8 = clonedProtoU8;
const nullProtoU8 = new Uint8Array([7, 8]);
Object.setPrototypeOf(nullProtoU8, null);
globalThis.nullProtoU8 = nullProtoU8;
"#
    );
    assert_eq!(
        run_web_source_with_dom(
            r#"
const g: any = globalThis;
const xr: Uint8Array = g.crossRealmU8;
const cp: Uint8Array = g.clonedProtoU8;
const np: Uint8Array = g.nullProtoU8;
const beforeXr = xr[1];
xr[1] = 99;
const oobXr = xr[9];
xr[9] = 123;
const beforeCp = cp[0];
cp[0] = 300;
const beforeNp = np[1];
np[1] = 55;
let nulErr = "";
try {
  const nul: Uint8Array = null as any;
  const _ = nul[0];
} catch (e: any) {
  nulErr = e.name;
}
console.log([
  xr instanceof Uint8Array,
  xr.length,
  beforeXr,
  xr[1],
  String(oobXr),
  cp instanceof Uint8Array,
  cp.length,
  beforeCp,
  cp[0],
  np instanceof Uint8Array,
  String(np.length),
  beforeNp,
  np[1],
  nulErr,
].join(","));
"#,
            &dom,
            r#"
console.log(
  __memDispatch.uint8array_length(globalThis.crossRealmU8),
  __memDispatch.uint8array_get(globalThis.crossRealmU8, 1),
  __memDispatch.uint8array_length(globalThis.clonedProtoU8),
  __memDispatch.uint8array_get(globalThis.nullProtoU8, 1),
);
"#
        ),
        "false,3,20,99,undefined,false,2,5,44,false,undefined,8,55,TypeError\n3 99 2 55"
    );
}

// Strict-mode writes and deletes on frozen, read-only, non-extensible, and
// non-configurable objects throw TypeError, while sloppy-mode writes remain silent.
#[test]
fn strict_mode_throws_type_error_on_frozen_readonly_and_nonconfigurable_mutations() {
    let dom = format!(
        r#"{STUB_DOM}
globalThis.makeFrozen = () => Object.freeze({{ a: 1, b: 2 }});
globalThis.makeReadOnly = () => Object.defineProperty({{}}, 'r', {{ value: 10, writable: false, configurable: false }});
globalThis.makeNonExt = () => Object.preventExtensions({{ a: 1 }});
globalThis.makeFrozenArr = () => Object.freeze([1, 2]);
"#
    );
    assert_eq!(
        run_web_source_with_dom(
            r#"
const g: any = globalThis;
function catchName(f: () => any): string {
  try { f(); return "no-throw"; } catch (e: any) { return e.name; }
}
function runStrict(): string {
  "use strict";
  const frozen: any = g.makeFrozen();
  const ro: any = g.makeReadOnly();
  const nonExt: any = g.makeNonExt();
  const dynKey = "a";
  const newKey = "z";
  return [
    catchName(() => { frozen.a = 9; }),
    catchName(() => { frozen[dynKey] = 9; }),
    catchName(() => { ro.r = 20; }),
    catchName(() => { nonExt.z = 1; }),
    catchName(() => { nonExt[newKey] = 1; }),
    catchName(() => { delete frozen.a; }),
    catchName(() => { delete frozen[dynKey]; }),
    catchName(() => { delete ro.r; }),
    frozen.a,
    ro.r,
  ].join(",");
}
class StrictClass {
  static check(): string {
    const frozen: any = g.makeFrozen();
    const k = "b";
    return [
      catchName(() => { frozen.a = 3; }),
      catchName(() => { frozen[k] = 3; }),
    ].join(",");
  }
}
// Sloppy-mode write on a read-only property ignores the write without throwing (matching Node).
const sloppyRo: any = g.makeReadOnly();
sloppyRo.r = 99;
console.log("strict", runStrict());
console.log("class", StrictClass.check());
console.log("sloppy", sloppyRo.r);
"#,
            &dom,
            r#"
function catchName(f) { try { f(); return "no-throw"; } catch (e) { return e.name; } }
const frozen = globalThis.makeFrozen();
const ro = globalThis.makeReadOnly();
const frozenArr = globalThis.makeFrozenArr();
console.log("direct", [
  catchName(() => __memDispatch.class_set_field(frozen, "a", 2)),
  catchName(() => __memDispatch.object_set_dynamic(frozen, "a", 2)),
  catchName(() => __memDispatch.object_delete(frozen, "a")),
  catchName(() => __memDispatch.object_delete_dynamic(ro, "r")),
  catchName(() => __memDispatch.array_set(frozenArr, 0, 9)),
  catchName(() => __memDispatch.uint8array_set(frozen, "a", 2)),
].join(","));
"#
        ),
        "strict TypeError,TypeError,TypeError,TypeError,TypeError,TypeError,TypeError,TypeError,1,10\nclass TypeError,TypeError\nsloppy 10\ndirect TypeError,TypeError,TypeError,TypeError,TypeError,TypeError"
    );
}

// Minifying `wasm_runtime.js` preserves the leading `'use strict';` directive and keeps
// strict-mode runtime syntax valid.
#[test]
fn minified_wasm_runtime_preserves_strict_mode() {
    let ast = perry_parser::parse_typescript("const x = 1;", "min.ts").unwrap();
    let module = perry_hir::lower::lower_module(&ast, "min", "min.ts").unwrap();
    let html = compile_modules_to_wasm_html(&[("min.ts".into(), module)], "min", true).unwrap();
    let runtime = html
        .split("<script>")
        .nth(1)
        .unwrap()
        .split("</script>")
        .next()
        .unwrap()
        .trim();
    assert!(
        runtime.starts_with("'use strict';"),
        "minified runtime should start with 'use strict'; got: {:?}",
        &runtime[..runtime.len().min(40)]
    );
}
