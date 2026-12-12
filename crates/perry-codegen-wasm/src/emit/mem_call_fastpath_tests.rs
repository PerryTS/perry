//! Tests for the `mem_call` / `mem_call_i32` fastpath: cached linear-memory views,
//! BigInt-free slot codec, dense post-`_start()` dispatch cache, 0..4 arity unrolling,
//! `memory.grow` re-entrancy safety, startup path coverage, and address/bounds guards.

use std::io::Write;
use std::process::{Command, Stdio};

use super::{run_web_source_then, run_web_source_with_dom, STUB_DOM};

fn compile_ts_html(source: &str, minify: bool) -> String {
    let ast = perry_parser::parse_typescript(source, "fastpath.ts").unwrap();
    let mut module = perry_hir::lower::lower_module(&ast, "fastpath", "fastpath.ts").unwrap();
    perry_transform::inline_finally_into_returns(&mut module);
    perry_transform::transform_generators_without_private_frames(&mut module);
    crate::compile_modules_to_wasm_html(&[("fastpath.ts".into(), module)], "fastpath", minify)
        .unwrap()
}

fn run_node_script(script: &str) -> String {
    let mut child = Command::new("node")
        .arg("-")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("Node is required for WASM semantics tests");
    child
        .stdin
        .take()
        .unwrap()
        .write_all(script.as_bytes())
        .unwrap();
    let result = child.wait_with_output().unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    String::from_utf8(result.stdout).unwrap().trim().to_string()
}

#[test]
fn mem_call_and_mem_call_i32_handle_arities_0_through_6() {
    let out = run_web_source_then(
        r#"
console.log("ts:" + Math.max(3, 1, 9, 4, 7, 2) + ":" + String.fromCharCode(65, 66, 67, 68, 69, 70));
"#,
        r#"
const assert = require('node:assert/strict');
const rt = wrapImportsForI64(buildImports()).rt;
const base = 0x10000;

__memDispatch.__test_arity_val = (...xs) => xs.map(x => String(x)).join('|');
__memDispatch.__test_arity_i32 = (...xs) => {
  let acc = 100;
  for (let i = 0; i < xs.length; i++) acc += xs[i] * (i + 1);
  return acc;
};
__memDispatch.__test_throw_val = (...xs) => { throw new Error('boom:' + xs.length); };
__memDispatch.__test_throw_i32 = (...xs) => { throw new Error('boom32:' + xs.length); };

const valId = stringTable.length;
stringTable.push('__test_arity_val');
const i32Id = stringTable.length;
stringTable.push('__test_arity_i32');
const throwValId = stringTable.length;
stringTable.push('__test_throw_val');
const throwI32Id = stringTable.length;
stringTable.push('__test_throw_i32');

// Exercise both cached (dense ID table) and uncached (dynamic string ID) paths.
__buildMemDispatchCache();
const dynValId = stringTable.length;
stringTable.push('__test_arity_val');
const dynI32Id = stringTable.length;
stringTable.push('__test_arity_i32');

__refreshMem();
const cachedU32 = _memU32;
const cachedF64 = _memF64;

for (const [label, vId, nId] of [['cached', valId, i32Id], ['dynamic', dynValId, dynI32Id]]) {
  for (let argc = 0; argc <= 6; argc++) {
    const expected = [];
    for (let i = 0; i < argc; i++) {
      const v = i === 1 ? 's' + i : i + 10;
      __writeSlot(base + i * 8, v);
      expected.push(String(v));
    }
    assert.equal(rt.mem_call(vId, argc, base), 0);
    assert.equal(__readSlot(base), expected.join('|'), `${label} mem_call argc=${argc}`);

    let sum = 100;
    for (let i = 0; i < argc; i++) {
      const v = i + 2;
      __writeSlot(base + i * 8, v);
      sum += v * (i + 1);
    }
    assert.equal(rt.mem_call_i32(nId, argc, base), sum | 0, `${label} mem_call_i32 argc=${argc}`);
  }
}

// Verify signed i32 truncation (`| 0`) for values above 2^31 - 1 and negative numbers.
__memDispatch.__test_i32_wrap = () => 0x80000001;
const wrapId = stringTable.length;
stringTable.push('__test_i32_wrap');
assert.equal(rt.mem_call_i32(wrapId, 0, base), -2147483647);

// Repeated calls without memory.grow reuse the exact same TypedArray views.
assert.equal(_memU32, cachedU32);
assert.equal(_memF64, cachedF64);

// Exceptions: rethrow when tryDepth === 0, capture when tryDepth > 0 across arities 0..6.
// Call `propagate_exception()` after the direct `rt.mem_call*` invocation so the check
// covers both synchronous rethrows and deferred Wasm-guard propagation uniformly.
for (const argc of [0, 1, 2, 3, 4, 5, 6]) {
  for (let i = 0; i < argc; i++) __writeSlot(base + i * 8, i);
  assert.throws(() => {
    rt.mem_call(throwValId, argc, base);
    __memDispatch.propagate_exception();
  }, new RegExp('boom:' + argc));
  assert.equal(__memDispatch.has_exception(), 0);
  assert.throws(() => {
    rt.mem_call_i32(throwI32Id, argc, base);
    __memDispatch.propagate_exception();
  }, new RegExp('boom32:' + argc));
  assert.equal(__memDispatch.has_exception(), 0);

  __memDispatch.try_start();
  assert.equal(rt.mem_call(throwValId, argc, base), 0);
  assert.equal(__readSlot(base), undefined);
  assert.equal(__memDispatch.has_exception(), 1);
  assert.equal(__memDispatch.get_exception().message, 'boom:' + argc);

  for (let i = 0; i < argc; i++) __writeSlot(base + i * 8, i);
  assert.equal(rt.mem_call_i32(throwI32Id, argc, base), 0);
  assert.equal(__memDispatch.has_exception(), 1);
  assert.equal(__memDispatch.get_exception().message, 'boom32:' + argc);
  __memDispatch.try_end();
}

console.log('arities-ok');
"#,
    );
    assert_eq!(out, "ts:9:ABCDEF\narities-ok");
}

#[test]
fn slot_codec_round_trips_all_value_types_and_endian_paths() {
    let out = run_web_source_then(
        "console.log('boot');",
        r#"
const assert = require('node:assert/strict');
const rt = wrapImportsForI64(buildImports()).rt;
const base = 0x10000;

__memDispatch.__test_id = (v) => v;
const idFn = stringTable.length;
stringTable.push('__test_id');
__buildMemDispatchCache();

const obj = { a: 1, nested: [2, 3] };
const fnVal = function sample() { return 7; };
const localSym = Symbol('local');
const globalSym = Symbol.for('perry.memcall.fastpath.sym');
const posBig = 900719925474099312345n;
const negBig = -42n;

function runCodecSuite(littleEndianFlag) {
  const prevEndian = _isLittleEndian;
  _isLittleEndian = littleEndianFlag;
  try {
    __refreshMem();

    // 1) Special singletons and exact NaN-box bit patterns
    const singletons = [
      [undefined, 0x7FFC0000, 1],
      [null, 0x7FFC0000, 2],
      [false, 0x7FFC0000, 3],
      [true, 0x7FFC0000, 4],
    ];
    for (const [val, expHi, expLo] of singletons) {
      __writeSlot(base, val);
      assert.equal(_memDV.getUint32(base, true), expLo);
      assert.equal(_memDV.getUint32(base + 4, true), expHi);
      assert.equal(__readSlot(base), val);
      assert.equal(rt.mem_call(idFn, 1, base), 0);
      assert.equal(__readSlot(base), val);
    }

    // 2) Signed zeroes, infinities, finite numbers
    __writeSlot(base, +0);
    assert.equal(Object.is(__readSlot(base), +0), true);
    assert.equal(rt.mem_call(idFn, 1, base), 0);
    assert.equal(Object.is(__readSlot(base), +0), true);

    __writeSlot(base, -0);
    assert.equal(Object.is(__readSlot(base), -0), true);
    assert.equal(rt.mem_call(idFn, 1, base), 0);
    assert.equal(Object.is(__readSlot(base), -0), true);

    for (const num of [Infinity, -Infinity, 42, -3.141592653589793, Number.MAX_SAFE_INTEGER, Number.MIN_VALUE]) {
      __writeSlot(base, num);
      assert.equal(Object.is(__readSlot(base), num), true);
      assert.equal(rt.mem_call(idFn, 1, base), 0);
      assert.equal(Object.is(__readSlot(base), num), true);
    }

    // 3) Canonical and non-canonical NaNs: writing canonicalizes to 0x7FF80000_00000000;
    // reading raw non-canonical NaN bit patterns yields JS NaN without forging a tag.
    const rawNaNs = [
      [0x7FF80000, 0x00000000],
      [0x7FF80001, 0x12345678],
      [0xFFF80000, 0x00000001],
      [0x7FFBFFFF, 0xFFFFFFFF],
      [0x7FFC0000, 0x00000000],
      [0x7FFC0001, 0x00000001],
    ];
    for (const [hi, lo] of rawNaNs) {
      _memDV.setUint32(base, lo, true);
      _memDV.setUint32(base + 4, hi, true);
      assert.equal(Number.isNaN(__readSlot(base)), true);
      assert.equal(rt.mem_call(idFn, 1, base), 0);
      assert.equal(_memDV.getUint32(base, true), 0);
      assert.equal(_memDV.getUint32(base + 4, true), 0x7FF80000);
      assert.equal(Number.isNaN(__readSlot(base)), true);
    }

    // Non-canonical JS NaN value written directly must canonicalize to (0x7FF80000, 0).
    const forgedNaN = u64ToF64(0x7FF8_0001_1234_5678n);
    __writeSlot(base, forgedNaN);
    assert.equal(_memDV.getUint32(base, true), 0);
    assert.equal(_memDV.getUint32(base + 4, true), 0x7FF80000);

    // 4) INT32_TAG (0x7FFE) sign extension for positive, zero, and negative 32-bit integers
    const int32Cases = [
      [0x00000000, 0],
      [0x0000002A, 42],
      [0x7FFFFFFF, 2147483647],
      [0xFFFFFFFF, -1],
      [0xFFFFFFD6, -42],
      [0x80000000, -2147483648],
    ];
    for (const [lo, expected] of int32Cases) {
      _memDV.setUint32(base, lo, true);
      _memDV.setUint32(base + 4, 0x7FFE0000, true);
      assert.equal(__readSlot(base), expected);
      assert.equal(rt.mem_call(idFn, 1, base), 0);
      assert.equal(__readSlot(base), expected);
    }

    // 5) Strings, objects, arrays, functions, symbols, and BigInts
    for (const str of ['', 'hello', '你好🚀']) {
      __writeSlot(base, str);
      assert.equal(__readSlot(base), str);
      assert.equal(rt.mem_call(idFn, 1, base), 0);
      assert.equal(__readSlot(base), str);
    }

    for (const handleVal of [obj, obj.nested, fnVal, localSym, globalSym, posBig, negBig]) {
      __writeSlot(base, handleVal);
      assert.equal(__readSlot(base), handleVal);
      assert.equal(rt.mem_call(idFn, 1, base), 0);
      assert.equal(__readSlot(base), handleVal);
    }
  } finally {
    _isLittleEndian = prevEndian;
  }
}

runCodecSuite(true);
runCodecSuite(false);
console.log('codec-ok');
"#,
    );
    assert_eq!(out, "boot\ncodec-ok");
}

#[test]
fn memory_grow_before_and_inside_mem_call_callback_refreshes_views() {
    let out = run_web_source_then(
        "console.log('boot');",
        r#"
const assert = require('node:assert/strict');
const rt = wrapImportsForI64(buildImports()).rt;
const base = 0x10000;

__memDispatch.__test_grow_and_return = (tag, pages) => {
  const prevBuf = wasmMemory.buffer;
  wasmMemory.grow(pages);
  assert.equal(prevBuf.byteLength, 0, 'old ArrayBuffer must detach on memory.grow');
  return 'grown:' + tag + ':' + wasmMemory.buffer.byteLength;
};

__memDispatch.__test_grow_reentrant = (nestedId, nestedBase) => {
  wasmMemory.grow(1);
  // Invoke a nested mem_call into the freshly grown page before returning.
  __refreshMem();
  __writeSlot(nestedBase, 'inner');
  __writeSlot(nestedBase + 8, 1);
  assert.equal(rt.mem_call(nestedId, 2, nestedBase), 0);
  const innerRes = __readSlot(nestedBase);
  return { nested: innerRes, len: wasmMemory.buffer.byteLength };
};

__memDispatch.__test_grow_and_throw = () => {
  wasmMemory.grow(1);
  throw new Error('grew-before-throw');
};

__memDispatch.__test_i32_len = (a, b) => (a + b) | 0;

const growId = stringTable.length;
stringTable.push('__test_grow_and_return');
const reentrantId = stringTable.length;
stringTable.push('__test_grow_reentrant');
const throwGrowId = stringTable.length;
stringTable.push('__test_grow_and_throw');
const i32LenId = stringTable.length;
stringTable.push('__test_i32_len');
__buildMemDispatchCache();

// 1) memory.grow BEFORE mem_call and mem_call_i32; read/write inside newly grown page.
const initialLen = wasmMemory.buffer.byteLength;
wasmMemory.grow(1);
const highBase = initialLen + 64;
assert.equal(_memBuf.byteLength, 0);

// mem_call refreshes detached view automatically before reading/writing.
__refreshMem();
__writeSlot(highBase, 17);
__writeSlot(highBase + 8, 25);
assert.equal(rt.mem_call_i32(i32LenId, 2, highBase), 42);

// Trigger another grow right before mem_call WITHOUT manual __refreshMem().
const prevBufBefore = wasmMemory.buffer;
wasmMemory.grow(1);
assert.equal(prevBufBefore.byteLength, 0);
new DataView(wasmMemory.buffer).setFloat64(highBase, 30, true);
new DataView(wasmMemory.buffer).setFloat64(highBase + 8, 12, true);
assert.equal(rt.mem_call_i32(i32LenId, 2, highBase), 42);
assert.equal(_memBuf, wasmMemory.buffer);

// 2) memory.grow INSIDE a mem_call callback: writeback must refresh views and persist result.
__writeSlot(base, 'outer');
__writeSlot(base + 8, 2);
const beforeGrowLen = wasmMemory.buffer.byteLength;
assert.equal(rt.mem_call(growId, 2, base), 0);
assert.equal(_memBuf, wasmMemory.buffer);
assert.equal(__readSlot(base), 'grown:outer:' + (beforeGrowLen + 2 * 65536));

// 3) Re-entrant mem_call + memory.grow inside callback.
const nestedTarget = wasmMemory.buffer.byteLength + 128;
__writeSlot(base, growId);
__writeSlot(base + 8, nestedTarget);
assert.equal(rt.mem_call(reentrantId, 2, base), 0);
const reentrantOut = __readSlot(base);
assert.equal(reentrantOut.nested, 'grown:inner:' + reentrantOut.len);

// 4) Callback grows memory and then throws under tryDepth > 0: writeback of TAG_UNDEFINED
// still refreshes views cleanly.
__memDispatch.try_start();
assert.equal(rt.mem_call(throwGrowId, 0, base), 0);
assert.equal(_memBuf, wasmMemory.buffer);
assert.equal(__readSlot(base), undefined);
assert.equal(__memDispatch.get_exception().message, 'grew-before-throw');
__memDispatch.try_end();

// 5) Writeback bounds guard: if callback replaces wasmMemory with a smaller buffer, throw RangeError.
const savedMem = wasmMemory;
__memDispatch.__test_shrink_mem = () => {
  wasmMemory = { buffer: new ArrayBuffer(16) };
  return 123;
};
const shrinkId = stringTable.length;
stringTable.push('__test_shrink_mem');
try {
  assert.throws(() => rt.mem_call(shrinkId, 0, base), RangeError);
} finally {
  wasmMemory = savedMem;
  __refreshMem();
}

console.log('grow-ok');
"#,
    );
    assert_eq!(out, "boot\ngrow-ok");
}

#[test]
fn dispatch_cache_covers_boot_dynamic_fallback_class_dispatch_and_core_only_i32() {
    let out = run_web_source_then(
        r#"
class Greeter {
  prefix: string;
  constructor(prefix: string) { this.prefix = prefix; }
  greet(who: string, punct: string): string { return this.prefix + " " + who + punct; }
  label(): string { return this.prefix; }
}
const g = new Greeter("hi");
console.log(g.greet("world", "!"));
globalThis.testGreeter = g;
globalThis.runPostBoot = (x: number): string => {
  const ok = x > 0 ? "yes" : "no";
  return g.greet(ok, "!") + ":" + Math.max(1, 2, 3, 4, x, 5);
};
"#,
        r#"
const assert = require('node:assert/strict');
const rt = wrapImportsForI64(buildImports()).rt;
const base = 0x10000;

// 1) bootPerryWasm populated the dense dispatch caches right after _start().
assert.ok(__staticStrCount > 0);
assert.equal(__memFnById.length, __staticStrCount);
assert.equal(__i32FnById.length, __staticStrCount);
// Real WASM->JS mem_call & mem_call_i32 executed AFTER _start() with dense cache active.
assert.equal(callWasmClosure(globalThis.runPostBoot, 9), 'hi yes!:9');
assert.equal(callWasmClosure(globalThis.runPostBoot, 0), 'hi no!:5');

// Static core entry exists in both __memFnById and __i32FnById.
const isTruthyId = stringTable.indexOf('is_truthy');
assert.ok(isTruthyId >= 0 && isTruthyId < __staticStrCount);
assert.equal(__memFnById[isTruthyId], __memDispatch.is_truthy);
assert.equal(__i32FnById[isTruthyId], __memDispatch.is_truthy);

// Static UI entry exists in __memFnById only; __i32FnById stays core-only.
const uiStaticId = stringTable.length;
stringTable.push('perry_ui_text_create');
const protoNameId = stringTable.length;
stringTable.push('isPrototypeOf');
__buildMemDispatchCache();
assert.equal(__memFnById[uiStaticId], __perryUiDispatch.perry_ui_text_create);
assert.equal(__i32FnById[uiStaticId], null);
// Object.prototype names stay null in both null-prototype caches.
assert.equal(__memFnById[protoNameId], null);
assert.equal(__i32FnById[protoNameId], null);

// mem_call_i32 must ignore UI dispatch functions and return 0 without invoking them.
let uiCalled = false;
const origUi = __perryUiDispatch.perry_ui_spacer_create;
__perryUiDispatch.perry_ui_spacer_create = () => { uiCalled = true; return 99; };
const uiSpacerId = stringTable.length;
stringTable.push('perry_ui_spacer_create');
__buildMemDispatchCache();
assert.equal(__memFnById[uiSpacerId], __perryUiDispatch.perry_ui_spacer_create);
assert.equal(__i32FnById[uiSpacerId], null);
assert.equal(rt.mem_call_i32(uiSpacerId, 0, base), 0);
assert.equal(uiCalled, false);
assert.equal(rt.mem_call(uiSpacerId, 0, base), 0);
assert.equal(uiCalled, true);
assert.equal(__readSlot(base), 99);
__perryUiDispatch.perry_ui_spacer_create = origUi;

// 2) Dynamic strings appended AFTER __buildMemDispatchCache() fall back to stringTable[id].
const dynCoreId = stringTable.length;
stringTable.push('is_truthy');
assert.ok(dynCoreId >= __staticStrCount);
__writeSlot(base, 'non-empty');
assert.equal(rt.mem_call_i32(dynCoreId, 1, base), 1);
__writeSlot(base, '');
assert.equal(rt.mem_call_i32(dynCoreId, 1, base), 0);

const dynUiId = stringTable.length;
stringTable.push('perry_ui_spacer_create');
assert.equal(rt.mem_call_i32(dynUiId, 0, base), 0);

// 3) Unknown method names fall back to __classDispatch in mem_call (both static and dynamic IDs),
//    and return 0 in mem_call_i32.
const staticGreetId = stringTable.indexOf('greet');
assert.ok(staticGreetId >= 0 && staticGreetId < __staticStrCount);
assert.equal(__memFnById[staticGreetId], null);
__writeSlot(base, globalThis.testGreeter);
__writeSlot(base + 8, 'cache');
__writeSlot(base + 16, '?');
assert.equal(rt.mem_call(staticGreetId, 3, base), 0);
assert.equal(__readSlot(base), 'hi cache?');
assert.equal(rt.mem_call_i32(staticGreetId, 3, base), 0);

// Zero extra args (argc === 1 -> empty tail) via __classDispatch.
const staticLabelId = stringTable.indexOf('label');
assert.ok(staticLabelId >= 0 && staticLabelId < __staticStrCount);
__writeSlot(base, globalThis.testGreeter);
assert.equal(rt.mem_call(staticLabelId, 1, base), 0);
assert.equal(__readSlot(base), 'hi');

// Unknown method with dynamic string ID (>= __staticStrCount) also hits __classDispatch.
const dynGreetId = stringTable.length;
stringTable.push('greet');
__writeSlot(base, globalThis.testGreeter);
__writeSlot(base + 8, 'dynamic');
__writeSlot(base + 16, '!');
assert.equal(rt.mem_call(dynGreetId, 3, base), 0);
assert.equal(__readSlot(base), 'hi dynamic!');

// Unknown method with argc === 0 yields undefined without invoking __classDispatch.
assert.equal(rt.mem_call(dynGreetId, 0, base), 0);
assert.equal(__readSlot(base), undefined);

// Host Object.prototype method name (`isPrototypeOf`) falls through to __classDispatch.
const protoObj = {};
const childObj = Object.create(protoObj);
__writeSlot(base, protoObj);
__writeSlot(base + 8, childObj);
assert.equal(rt.mem_call(protoNameId, 2, base), 0);
assert.equal(__readSlot(base), true);

// Negative nameId safely skips dense table and returns undefined / 0.
assert.equal(rt.mem_call(-1, 0, base), 0);
assert.equal(__readSlot(base), undefined);
assert.equal(rt.mem_call_i32(-1, 0, base), 0);

console.log('dispatch-ok');
"#,
    );
    assert_eq!(out, "hi world!\ndispatch-ok");
}

#[test]
fn direct_instantiate_and_minified_runtime_work_without_boot_cache() {
    let source = r#"
class Box {
  n: number;
  constructor(n: number) { this.n = n; }
  add(x: number): number { return this.n + x; }
}
const b = new Box(40);
console.log("sum=" + b.add(2));
"#;

    // 1) Direct WebAssembly.instantiate path (without bootPerryWasm):
    //    __staticStrCount stays 0 and every mem_call/mem_call_i32 runs cleanly via fallback.
    let html = compile_ts_html(source, false);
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

    let direct_script = format!(
        r#"
const assert = require('node:assert/strict');
globalThis.window = globalThis;
{STUB_DOM}
(async () => {{
{runtime}
const bytes = Uint8Array.from(atob("{b64}"), c => c.charCodeAt(0));
const imports = wrapImportsForI64(buildImports());
const {{ instance }} = await WebAssembly.instantiate(bytes, imports);
wasmInstance = instance;
wasmMemory = instance.exports.memory;
assert.equal(__staticStrCount, 0);
assert.equal(__memFnById, null);
assert.equal(__i32FnById, null);
instance.exports._start();
assert.equal(__staticStrCount, 0);
assert.equal(__memFnById, null);
assert.equal(__i32FnById, null);
assert.equal(_memBuf, wasmMemory.buffer);

// Direct post-_start calls still work without calling __buildMemDispatchCache().
const base = 0x10000;
const truthyId = stringTable.indexOf('is_truthy');
__writeSlot(base, 1);
assert.equal(imports.rt.mem_call_i32(truthyId, 1, base), 1);

// Calling __buildMemDispatchCache() later activates the dense cache seamlessly.
__buildMemDispatchCache();
assert.equal(__staticStrCount, stringTable.length);
__writeSlot(base, 0);
assert.equal(imports.rt.mem_call_i32(truthyId, 1, base), 0);
console.log('direct-ok');
}})().catch(e => {{ console.error(e); process.exitCode = 1; }});
"#
    );
    assert_eq!(run_node_script(&direct_script), "sum=42\ndirect-ok");

    // 2) Minified runtime HTML also boots cleanly through bootPerryWasm.
    let min_html = compile_ts_html(source, true);
    let min_runtime = min_html
        .split("<script>")
        .nth(1)
        .unwrap()
        .split("</script>")
        .next()
        .unwrap();
    let min_b64 = min_html
        .split("window.__perryWasmB64 = \"")
        .nth(1)
        .unwrap()
        .split('"')
        .next()
        .unwrap();
    let min_script = format!(
        r#"
globalThis.window = globalThis;
{STUB_DOM}
(async () => {{
{min_runtime}
await bootPerryWasm("{min_b64}");
console.log('minified-ok:' + (__staticStrCount > 0));
}})().catch(e => {{ console.error(e); process.exitCode = 1; }});
"#
    );
    assert_eq!(run_node_script(&min_script), "sum=42\nminified-ok:true");
}

#[test]
fn worker_bootstrap_path_stays_isolated_and_functional() {
    let dom_with_worker = format!(
        r#"{STUB_DOM}
const vm = require('node:vm');
const {{ resolveObjectURL }} = require('node:buffer');
const decode = atob;
globalThis.atob = s => {{ globalThis.__perryWasmB64 ??= s; return decode(s); }};
Object.defineProperty(navigator, 'hardwareConcurrency', {{ value: 2 }});
globalThis.workerMaps = 0;
globalThis.Worker = class {{
  constructor(url) {{
    this.listeners = [];
    const self = {{ postMessage: data => setImmediate(() => [...this.listeners].forEach(l => l({{ data: structuredClone(data) }}))) }};
    this.scope = resolveObjectURL(url).text().then(src => {{ vm.runInNewContext(src, {{ self, TextDecoder }}); return self; }});
  }}
  addEventListener(_, fn) {{ this.listeners.push(fn); }}
  removeEventListener(_, fn) {{ this.listeners = this.listeners.filter(l => l !== fn); }}
  postMessage(data) {{ if (data.type === 'map') workerMaps++; this.scope.then(self => self.onmessage({{ data: structuredClone(data) }})); }}
}};
"#
    );
    let out = run_web_source_with_dom(
        r#"
import { parallelMap } from "perry/thread";
const data: number[] = [];
for (let i = 0; i < 1024; i++) data.push(i);
Promise.resolve(parallelMap(data, (n: number) => n * 3 - 1)).then((res: number[]) => {
  console.log(res.length + ":" + res[0] + ":" + res[1023]);
});
"#,
        &dom_with_worker,
        "await new Promise(resolve => setTimeout(resolve, 200)); console.log('workers=' + (workerMaps > 0) + ':cache=' + (__staticStrCount > 0));",
    );
    assert_eq!(out, "1024:-1:3068\nworkers=true:cache=true");
}

#[test]
fn invalid_address_misaligned_and_out_of_bounds_throw_range_error() {
    let out = run_web_source_then(
        "console.log('boot');",
        r#"
const assert = require('node:assert/strict');
const wrappedRt = wrapImportsForI64(buildImports()).rt;
const rawRt = buildImports().rt;
const truthyId = stringTable.indexOf('is_truthy');
const unknownId = stringTable.length;
stringTable.push('__definitely_unknown_bridge__');

__refreshMem();
const len = _memLen;
assert.ok(len >= 65536 && (len & 7) === 0);

// Exact valid boundary: last 8-byte slot for argc=0 and argc=1 succeeds.
__writeSlot(len - 8, 1);
assert.equal(wrappedRt.mem_call_i32(truthyId, 1, len - 8), 1);
assert.equal(wrappedRt.mem_call(unknownId, 0, len - 8), 0);
assert.equal(__readSlot(len - 8), undefined);

const badCases = [
  // Negative baseAddr
  [truthyId, 0, -8],
  [truthyId, 1, -1],
  // Unaligned baseAddr
  [truthyId, 0, 1],
  [truthyId, 1, 2],
  [truthyId, 1, 4],
  [truthyId, 2, 7],
  [truthyId, 1, 0xFF04],
  // Out-of-bounds baseAddr
  [truthyId, 0, len],
  [truthyId, 1, len],
  [truthyId, 1, len + 8],
  [truthyId, 2, len - 8],
  [truthyId, 3, len - 16],
  [truthyId, 5, len - 32],
  // Unknown fn with bad address must still throw RangeError before dispatch
  [unknownId, 0, -8],
  [unknownId, 0, 4],
  [unknownId, 0, len],
  // Non-integer / non-finite baseAddr
  [truthyId, 1, NaN],
  [truthyId, 1, Infinity],
  [truthyId, 1, -Infinity],
  [truthyId, 1, 8.5],
  [truthyId, 1, 0x100000000],
  // Invalid argCount
  [truthyId, -1, 0x10000],
  [truthyId, NaN, 0x10000],
  [truthyId, 1.5, 0x10000],
];

for (const rt of [wrappedRt, rawRt]) {
  for (const [id, argc, addr] of badCases) {
    assert.throws(() => rt.mem_call(id, argc, addr), RangeError, `mem_call(${id}, ${argc}, ${addr})`);
    assert.throws(() => rt.mem_call_i32(id, argc, addr), RangeError, `mem_call_i32(${id}, ${argc}, ${addr})`);
  }
}

// RangeError on invalid baseAddr is NOT swallowed by tryDepth > 0.
__memDispatch.try_start();
try {
  assert.throws(() => wrappedRt.mem_call(truthyId, 1, 4), RangeError);
  assert.throws(() => wrappedRt.mem_call_i32(truthyId, 1, len), RangeError);
  assert.equal(__memDispatch.has_exception(), 0);
} finally {
  __memDispatch.try_end();
}

// Null wasmMemory triggers RangeError cleanly.
const savedMem = wasmMemory;
wasmMemory = null;
try {
  assert.throws(() => wrappedRt.mem_call(truthyId, 0, 0), RangeError);
  assert.throws(() => wrappedRt.mem_call_i32(truthyId, 0, 0), RangeError);
} finally {
  wasmMemory = savedMem;
  __refreshMem();
}

console.log('bounds-ok');
"#,
    );
    assert_eq!(out, "boot\nbounds-ok");
}
