//! Runtime value encoding and core JS semantics on the web target (`wasm_runtime.js`).

use super::{run_web_source, run_web_source_then, run_web_source_with_dom, STUB_DOM};
use crate::compile_modules_to_wasm_html;
use std::io::Write;
use std::process::{Command, Stdio};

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

// `parallelFilter` sequential fallback (small arrays or no Worker) uses native JS
// truthiness, rejecting `NaN` and `0n` consistently with the worker path.
#[test]
fn parallel_filter_sequential_fallback_uses_js_truthiness() {
    let dom = format!("{STUB_DOM}\nglobalThis.Worker = undefined;\n");
    assert_eq!(
        run_web_source_with_dom(
            r#"
import { parallelFilter } from "perry/thread";
const g: any = globalThis;
const xs: any[] = [0, -0, NaN, g.BigInt(0), "", false, null, undefined, 1, 2, "ok", g.BigInt(1), true];
Promise.resolve(parallelFilter(xs, (v: any) => v)).then((out: any) => {
  console.log("seq", out.map((x: any) => typeof x === "bigint" ? `${x}n` : String(x)).join(","));
});
"#,
            &dom,
            "await new Promise(resolve => setTimeout(resolve, 100));"
        ),
        "seq 1,2,ok,1n,true"
    );
}

// Sloppy vs strict semantics for `delete`, `++`/`--`, compound writes, closures,
// Proxies, primitive setters, and async functions share the same runtime bridges.
#[test]
fn sloppy_and_strict_delete_update_proxy_primitive_and_async() {
    let dom = format!(
        r#"{STUB_DOM}
globalThis.makeFrozen = () => Object.freeze({{ a: 1, b: 2 }});
globalThis.makeReadOnly = () => Object.defineProperty({{}}, 'r', {{ value: 10, writable: false, configurable: false }});
globalThis.makeRejectProxy = () => new Proxy({{ a: 5 }}, {{
  set() {{ return false; }},
  deleteProperty() {{ return false; }},
}});
globalThis.makeThrowProxy = () => new Proxy({{ a: 5 }}, {{
  set() {{ throw new RangeError('trap-set'); }},
  deleteProperty() {{ throw new RangeError('trap-del'); }},
}});
globalThis.primSetterLog = [];
Object.defineProperty(Number.prototype, 'pSet', {{
  set(v) {{ 'use strict'; globalThis.primSetterLog.push(typeof this + ':' + this + ':' + v); }},
  configurable: true,
}});
"#
    );
    assert_eq!(
        run_web_source_with_dom(
            r#"
const g: any = globalThis;
function catchName(f: () => any): string {
  try { return "ok:" + String(f()); } catch (e: any) { return e.name; }
}

// Sloppy top-level script: delete returns false, ++/-- returns old/new without throwing.
const sloppyFrozen: any = g.makeFrozen();
const sloppyRo: any = g.makeReadOnly();
const sloppyProxy: any = g.makeRejectProxy();
const throwProxy: any = g.makeThrowProxy();
const dynA = "a";
const dynR = "r";
let side = 0;
const delNonMember = delete (side = 7);
(42 as any).pSet = 9;
const sloppyClosure = () => [
  delete sloppyFrozen.a,
  delete sloppyFrozen[dynA],
  sloppyFrozen.a++,
  ++sloppyFrozen.a,
  sloppyFrozen[dynA]++,
  ++sloppyFrozen[dynA],
].join(",");

console.log("sloppy-del", [
  delete sloppyFrozen.a,
  delete sloppyFrozen[dynA],
  delete ("ab" as any)[0],
  delete (1 as any).x,
  delNonMember,
  side,
  delete sloppyProxy.a,
  catchName(() => delete throwProxy.a),
].join(","));
console.log("sloppy-upd", [
  sloppyFrozen.a++,
  ++sloppyFrozen.a,
  sloppyFrozen[dynA]++,
  ++sloppyFrozen[dynA],
  sloppyFrozen.a,
  (sloppyRo.r += 5),
  (sloppyRo[dynR] += 5),
  sloppyRo.r,
  (sloppyProxy.a = 99),
  catchName(() => { throwProxy.a = 99; }),
  g.primSetterLog.join("|"),
].join(","));
console.log("sloppy-closure", sloppyClosure());

function strictSuite(): string {
  "use strict";
  const frozen: any = g.makeFrozen();
  const rej: any = g.makeRejectProxy();
  const thr: any = g.makeThrowProxy();
  const k = "a";
  const strictClosure = () => [
    catchName(() => delete frozen.a),
    catchName(() => frozen.a++),
  ].join(",");
  return [
    catchName(() => delete frozen.a),
    catchName(() => delete frozen[k]),
    catchName(() => delete ("ab" as any)[0]),
    catchName(() => delete (1 as any).x),
    catchName(() => frozen.a++),
    catchName(() => ++frozen.a),
    catchName(() => frozen[k]++),
    catchName(() => ++frozen[k]),
    catchName(() => { rej.a = 1; }),
    catchName(() => delete rej.a),
    catchName(() => { thr.a = 1; }),
    catchName(() => delete thr.a),
    strictClosure(),
  ].join("|");
}
console.log("strict", strictSuite());

async function asyncSloppy(): Promise<string> {
  const frozen: any = g.makeFrozen();
  const k = "a";
  let evals = 0;
  const box: any = { x: 0 };
  const assignRes = (box["x"] = (++evals, 55));
  return [
    delete frozen.a,
    delete frozen[k],
    delete ("ab" as any)[0],
    frozen.a++,
    ++frozen.a,
    frozen[k]++,
    ++frozen[k],
    (frozen.a = 9),
    (frozen[k] = 9),
    frozen.a,
    assignRes,
    evals,
  ].join(",");
}
async function asyncStrict(): Promise<string> {
  "use strict";
  const frozen: any = g.makeFrozen();
  const k = "a";
  return [
    catchName(() => delete frozen.a),
    catchName(() => delete frozen[k]),
    catchName(() => delete ("ab" as any)[0]),
    catchName(() => frozen.a++),
    catchName(() => ++frozen[k]),
    catchName(() => { frozen.a = 9; }),
    catchName(() => { frozen[k] = 9; }),
  ].join(",");
}
Promise.all([asyncSloppy(), asyncStrict()]).then((res: any) => {
  console.log("async-sloppy", res[0]);
  console.log("async-strict", res[1]);
});
"#,
            &dom,
            "await new Promise(resolve => setTimeout(resolve, 100));"
        ),
        "sloppy-del false,false,false,true,true,7,false,RangeError\n\
sloppy-upd 1,2,1,2,1,15,15,10,99,RangeError,number:42:9\n\
sloppy-closure false,false,1,2,1,2\n\
strict TypeError|TypeError|TypeError|ok:true|TypeError|TypeError|TypeError|TypeError|TypeError|TypeError|RangeError|RangeError|TypeError,TypeError\n\
async-sloppy false,false,false,1,2,1,2,9,9,1,55,1\n\
async-strict TypeError,TypeError,TypeError,TypeError,TypeError,TypeError,TypeError"
    );
}

// Direct HIR `PropertySet` and `IndexSet` nodes obey `module.init_is_strict`,
// evaluate receiver and RHS once, and return the assigned value.
#[test]
fn hir_property_set_and_index_set_respect_strictness_and_eval_once() {
    use perry_hir::ir::{Expr, Module, Stmt};

    fn run_hir_case(init_is_strict: bool) -> String {
        let mut module = Module::new("hir_set");
        module.init_is_strict = init_is_strict;
        let call_global = |name: &str| Expr::Call {
            callee: Box::new(Expr::PropertyGet {
                object: Box::new(Expr::GlobalThisExpr),
                property: name.to_string(),
                byte_offset: 0,
                byte_end: 0,
            }),
            args: vec![],
            type_args: vec![],
            byte_offset: 0,
            byte_end: 0,
        };
        let record = |tag: &str, expr: Expr| {
            Stmt::Expr(Expr::Call {
                callee: Box::new(Expr::PropertyGet {
                    object: Box::new(Expr::GlobalThisExpr),
                    property: "rec".to_string(),
                    byte_offset: 0,
                    byte_end: 0,
                }),
                args: vec![Expr::String(tag.to_string()), expr],
                type_args: vec![],
                byte_offset: 0,
                byte_end: 0,
            })
        };
        module.init = vec![
            record(
                "prop",
                Expr::PropertySet {
                    object: Box::new(call_global("getObj")),
                    property: "x".to_string(),
                    value: Box::new(call_global("getVal")),
                    byte_offset: 0,
                    byte_end: 0,
                },
            ),
            record(
                "idx",
                Expr::IndexSet {
                    object: Box::new(call_global("getObj")),
                    index: Box::new(Expr::String("y".to_string())),
                    value: Box::new(call_global("getVal")),
                    byte_offset: 0,
                    byte_end: 0,
                    element_offset: 0,
                },
            ),
        ];
        let html = compile_modules_to_wasm_html(&[("hir_set.ts".into(), module)], "hir_set", false)
            .unwrap();
        let runtime = html
            .split("<script>")
            .nth(1)
            .unwrap()
            .split("</script>")
            .next()
            .unwrap();
        let b64 = html
            .split("window.__perryWasmB64 = \"")
            .nth(1)
            .unwrap()
            .split('"')
            .next()
            .unwrap();
        let script = format!(
            r#"
globalThis.window = globalThis;
{STUB_DOM}
const frozen = Object.freeze({{ x: 1, y: 2 }});
let objCalls = 0;
let valCalls = 0;
const log = [];
globalThis.getObj = () => {{ objCalls++; return frozen; }};
globalThis.getVal = () => {{ valCalls++; return 77; }};
globalThis.rec = (tag, v) => log.push(tag + ':' + v);
(async () => {{
{runtime}
try {{
  await bootPerryWasm("{b64}");
  console.log("ok", log.join(","), objCalls, valCalls, frozen.x, frozen.y);
}} catch (e) {{
  console.log("err", e.name, objCalls, valCalls);
}}
}})();
"#
        );
        let mut child = Command::new("node")
            .arg("-")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("Node is required");
        child
            .stdin
            .as_mut()
            .unwrap()
            .write_all(script.as_bytes())
            .unwrap();
        let out = child.wait_with_output().unwrap();
        assert!(
            out.status.success(),
            "node failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    }

    assert_eq!(run_hir_case(false), "ok prop:77,idx:77 2 2 1 2");
    assert_eq!(run_hir_case(true), "err TypeError 1 1");
}

// `object_update_prop`, `__setProp`, and `__deleteProp` share `__toPropertyKey` and
// cached `Reflect.*` intrinsics: `BigInt` updates preserve type (including
// `BigInt64Array`), Perry-closure `valueOf` runs, primitive receivers expose own and
// prototype properties, and object keys convert strictly once per operation.
// Note: V8 in Node v26.13.1 diverges from ES2025/2026 by calling `toString` twice on
// native `obj[key]++`, so these assertions verify the ECMAScript spec directly.
#[test]
fn member_updates_preserve_bigint_primitive_reads_and_convert_keys_once() {
    let dom = format!(
        r#"{STUB_DOM}
globalThis.makeBigObj = () => ({{ n: 1n }});
globalThis.makeBigArr = () => new BigInt64Array([10n]);
globalThis.makeFrozenWithSym = (sym) => Object.freeze({{ x: 1, [sym]: 3 }});
globalThis.tamperReflect = () => {{
  const orig = {{
    set: Reflect.set,
    del: Reflect.deleteProperty,
    own: Reflect.ownKeys,
    String: globalThis.String,
    Object: globalThis.Object,
  }};
  Reflect.set = () => true;
  Reflect.deleteProperty = () => true;
  Reflect.ownKeys = () => ["hijacked"];
  globalThis.String = () => "other";
  globalThis.Object = () => null;
  return () => {{
    Reflect.set = orig.set;
    Reflect.deleteProperty = orig.del;
    Reflect.ownKeys = orig.own;
    globalThis.String = orig.String;
    globalThis.Object = orig.Object;
  }};
}};
globalThis.makeAccessorBox = () => {{
  let cur = 7;
  const log = [];
  return {{
    log,
    get n() {{ return cur; }},
    set n(v) {{ log.push(v); cur = v; }},
  }};
}};
globalThis.makeThrowOnSecondKey = (first) => {{
  let count = 0;
  return {{
    count: () => count,
    toString() {{
      count++;
      if (count > 1) throw new RangeError("converted-twice");
      return first;
    }},
  }};
}};
globalThis.makeSwitchingKey = () => {{
  let count = 0;
  return {{
    count: () => count,
    toString() {{
      count++;
      return count === 1 ? "a" : "b";
    }},
  }};
}};
globalThis.makeSymKey = (sym) => ({{
  [Symbol.toPrimitive]() {{ return sym; }},
}});
globalThis.primUpdLog = [];
Object.defineProperty(Number.prototype, "primCnt", {{
  get() {{ "use strict"; globalThis.primUpdLog.push("g:" + typeof this + ":" + this); return 4; }},
  set(v) {{ "use strict"; globalThis.primUpdLog.push("s:" + typeof this + ":" + this + ":" + v); }},
  configurable: true,
}});
"#
    );
    assert_eq!(
        run_web_source_with_dom(
            r#"
const g: any = globalThis;
function fmt(v: any): string {
  return typeof v === "bigint" ? `${v}n` : `${typeof v}:${String(v)}`;
}
function catchName(fn: () => any): string {
  try { return "ok:" + String(fn()); } catch (e: any) { return e.name; }
}

// Sync BigInt property + BigInt64Array + Perry closure valueOf
const syncBig: any = g.makeBigObj();
const syncPost = syncBig.n++;
const syncPre = ++syncBig.n;
const syncDec = syncBig.n--;
const syncArr: any = g.makeBigArr();
const syncArrOld = syncArr[0]++;
const syncArrPre = --syncArr[0];
const closureHolder: any = { v: { valueOf: () => 5 } };
const closureOld = closureHolder.v++;
const bigClosureHolder: any = { v: { valueOf: () => g.BigInt(8) } };
const bigClosureOld = bigClosureHolder.v++;
console.log("sync-big", [
  fmt(syncPost), fmt(syncPre), fmt(syncDec), fmt(syncBig.n),
  fmt(syncArrOld), fmt(syncArrPre), fmt(syncArr[0]),
  fmt(closureOld), fmt(closureHolder.v),
  fmt(bigClosureOld), fmt(bigClosureHolder.v),
].join(","));

// Sync single key conversion (switching key, Symbol key, "__proto__", primitive receiver)
const swSync: any = g.makeSwitchingKey();
const targetSync: any = { a: 7, b: 30 };
const swSyncOld = targetSync[swSync]++;
const sym = Symbol("cnt");
const symObj: any = { [sym]: 2 };
const symKey: any = g.makeSymKey(sym);
const symOld = symObj[symKey]++;
const protoTarget: any = Object.create(null);
protoTarget["__proto__"] = 9;
const protoKey: any = g.makeThrowOnSecondKey("__proto__");
const protoOld = protoTarget[protoKey]++;
const strLenOld = ("abc" as any).length++;
const primCntOld = (42 as any).primCnt++;
console.log("sync-key", [
  swSyncOld, swSync.count(), targetSync.a, targetSync.b,
  symOld, symObj[sym],
  protoOld, protoKey.count(), protoTarget["__proto__"],
  strLenOld, primCntOld, g.primUpdLog.join("|"),
].join(","));

// Strict write/delete error messages convert dynamic keys once (never RangeError) and resist intrinsic tampering.
function strictKeySuite(): string {
  "use strict";
  const frozen: any = g.makeFrozenWithSym(sym);
  const setKey: any = g.makeThrowOnSecondKey("x");
  const delKey: any = g.makeThrowOnSecondKey("x");
  const updKey: any = g.makeThrowOnSecondKey("x");
  const numBox: any = { 0: 5, other: 99 };
  const delBox: any = { 0: 1, other: 2 };
  const accBox: any = g.makeAccessorBox();
  const isTypeErr = (err: any, needle: string): boolean => {
    if (!err) return false;
    const msg = err.name + ":" + err.message;
    return msg.startsWith("TypeError:") && msg.includes(needle);
  };
  let setErr: any = null;
  let delErr: any = null;
  let updErr: any = null;
  let symErr: any = null;
  let strErr: any = null;
  let numOld: any;
  let accOld: any;
  const restore = g.tamperReflect();
  try {
    try { frozen[setKey] = 2; } catch (e: any) { setErr = e; }
    try { delete frozen[delKey]; } catch (e: any) { delErr = e; }
    try { frozen[updKey]++; } catch (e: any) { updErr = e; }
    try { frozen[sym] = 9; } catch (e: any) { symErr = e; }
    try { ("abc" as any).length++; } catch (e: any) { strErr = e; }
    const zeroKey: any = 0;
    numOld = numBox[zeroKey]++;
    delete delBox[zeroKey];
    accOld = accBox.n++;
  } finally {
    restore();
  }
  return [
    isTypeErr(setErr, "read only property 'x'"), setKey.count(),
    isTypeErr(delErr, "delete property 'x'"), delKey.count(),
    isTypeErr(updErr, "read only property 'x'"), updKey.count(),
    isTypeErr(symErr, "read only property 'Symbol(cnt)'"),
    isTypeErr(strErr, "read only property 'length'"),
    numOld, numBox[0], numBox.other,
    0 in delBox, delBox.other,
    accOld, accBox.n, accBox.log.join("|"),
  ].join(",");
}
console.log("strict-key", strictKeySuite());

// Async fallback shares the exact same bridge semantics.
async function asyncSuite(): Promise<string> {
  const big: any = g.makeBigObj();
  const p1 = big.n++;
  const p2 = ++big.n;
  const arr: any = g.makeBigArr();
  const a1 = arr[0]++;
  const sw: any = g.makeSwitchingKey();
  const obj: any = { a: 7, b: 30 };
  const s1 = obj[sw]++;
  const lenOld = ("abcd" as any).length++;
  const cv: any = { v: { valueOf: () => g.BigInt(20) } };
  const c1 = cv.v++;
  return [
    fmt(p1), fmt(p2), fmt(big.n),
    fmt(a1), fmt(arr[0]),
    s1, sw.count(), obj.a, obj.b,
    lenOld, fmt(c1), fmt(cv.v),
  ].join(",");
}
g.__asyncDone = asyncSuite().then((line: string) => console.log("async", line));
"#,
            &dom,
            "await globalThis.__asyncDone;"
        ),
        "sync-big 1n,3n,3n,2n,10n,10n,10n,number:5,number:6,8n,9n\n\
sync-key 7,1,8,30,2,3,9,1,10,3,4,g:number:42|s:number:42:5\n\
strict-key true,1,true,1,true,1,true,true,5,6,99,false,2,7,8,8\n\
async 1n,3n,3n,10n,11n,7,1,8,30,4,20n,21n"
    );
}
