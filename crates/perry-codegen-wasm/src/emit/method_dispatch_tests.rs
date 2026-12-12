//! Method-call dispatch, ES evaluation order, exception propagation, and
//! zero-argument `toString()` on the web target.

use super::{
    run_web_source, run_web_source_then, run_web_source_with_dom, run_web_ui_source_then, STUB_DOM,
};

// User methods whose names match internal `__memDispatch` or `__perryUiDispatch`
// bridge opcodes run the user's method instead of being hijacked by the bridge.
#[test]
fn user_methods_do_not_collide_with_bridge_opcode_names() {
    assert_eq!(
        run_web_source(
            r#"
const obj: any = {
  base: 100,
  js_add(n: number) { return this.base + n; },
  is_truthy() { return "obj-truthy"; },
  string_len() { return "obj-len"; },
  method_get() { return "obj-get"; },
  method_invoke() { return "obj-invoke"; },
  perry_ui_text_create() { return "obj-ui"; },
};
class BridgeNamed {
  base = 10;
  js_add(n: number): number { return this.base + n; }
  is_truthy(): string { return "cls-truthy"; }
  string_len(): number { return this.base * 2; }
}
const inst: any = new BridgeNamed();
const key = "js_add";
console.log([
  obj.js_add(1),
  obj.is_truthy(),
  obj.string_len(),
  obj.method_get(),
  obj.method_invoke(),
  obj.perry_ui_text_create(),
  obj[key](5),
  inst.js_add(2),
  inst.is_truthy(),
  inst.string_len(),
].join(","));
"#
        ),
        "101,obj-truthy,obj-len,obj-get,obj-invoke,obj-ui,105,12,cls-truthy,20"
    );
}

// Method lookup happens after receiver evaluation and before argument evaluation:
// getters run before args, nullish receivers throw before args, an argument mutating
// the property does not change the already-looked-up callee, and a non-callable
// looked-up property throws TypeError only after args are evaluated.
#[test]
fn method_call_evaluates_lookup_before_arguments() {
    assert_eq!(
        run_web_source(
            r#"
const log: string[] = [];
function record(tag: string, val: any) { log.push(tag); return val; }

const withGetter: any = {
  tag: "recv",
  get run() {
    log.push("get");
    return function (this: any, a: number, b: number) {
      log.push("call:" + this.tag + ":" + a + ":" + b);
      return a + b;
    };
  },
};
const sum = withGetter.run(record("a1", 2), record("a2", 3));

let nilArgRan = false;
let nilErr = "";
const nil: any = null;
try {
  nil.missing((nilArgRan = true, 1));
} catch (e: any) {
  nilErr = e.name;
}

let undefArgRan = false;
let undefErr = "";
const undef: any = undefined;
try {
  undef.missing((undefArgRan = true, 1));
} catch (e: any) {
  undefErr = e.name;
}

let throwGetterArgRan = false;
let throwGetterErr = "";
const badGetter: any = {
  get boom() { throw new Error("getter-boom"); },
};
try {
  badGetter.boom((throwGetterArgRan = true, 1));
} catch (e: any) {
  throwGetterErr = e.message;
}

class Runner {
  go(x: string): string { return "proto:" + x; }
}
const r: any = new Runner();
const firstGo = r.go((r.go = 5, "ok"));
let secondGoErr = "";
try {
  r.go();
} catch (e: any) {
  secondGoErr = e.name;
}

const nonCallLog: string[] = [];
const nonCallable: any = {
  get notFn() { nonCallLog.push("get"); return 42; },
};
let nonCallErr = "";
try {
  nonCallable.notFn((nonCallLog.push("arg"), 1));
} catch (e: any) {
  nonCallErr = e.name;
}

const spreadLog: string[] = [];
const spreadObj: any = {
  get f() {
    spreadLog.push("sget");
    return (x: number, y: number) => x + y;
  },
};
const spreadRes = spreadObj.f(...(spreadLog.push("sarg"), [4, 5]));
let nilSpreadArgRan = false;
let nilSpreadErr = "";
try {
  nil.f(...(nilSpreadArgRan = true, [1]));
} catch (e: any) {
  nilSpreadErr = e.name;
}

console.log(log.join(",") + "=" + sum);
console.log([nilErr, nilArgRan, undefErr, undefArgRan, throwGetterErr, throwGetterArgRan].join(","));
console.log([firstGo, secondGoErr, nonCallLog.join(",") + ":" + nonCallErr].join("|"));
console.log([spreadLog.join(",") + "=" + spreadRes, nilSpreadErr, nilSpreadArgRan].join("|"));

class Parent { m(): number { return 1; } }
class Child extends Parent { get m(): () => number { return () => 2; } }
const child: any = new Child();
const getterOverride = child.m();
(Parent.prototype as any).m = () => 99;
const patchedProto = (new Parent() as any).m();
console.log(getterOverride + "," + patchedProto);
"#
        ),
        "get,a1,a2,call:recv:2:3=5\nTypeError,false,TypeError,false,getter-boom,false\nproto:ok|TypeError|get,arg:TypeError\nsget,sarg=9|TypeError|false\n2,99"
    );
}

// Zero-argument `x.toString()` looks up and invokes `x.toString` directly instead of
// coercing with `String(x)` (which probes `Symbol.toPrimitive`).
#[test]
fn zero_arg_to_string_calls_method_without_probing_to_primitive() {
    assert_eq!(
        run_web_source(
            r#"
const HostFn: any = (globalThis as any).Function;
const makeStrictProxy: any = new HostFn(
  "seen",
  `return new Proxy({}, {
    get(_target, prop) {
      seen.push(String(prop));
      if (prop === "toString") return () => "from-proxy";
      throw new Error("unexpected access: " + String(prop));
    },
  });`,
);
const seen: string[] = [];
const strictProxy: any = makeStrictProxy(seen);
const proxyOut = strictProxy.toString();

const both: any = {
  label: "custom",
  toString() { return "toString:" + this.label; },
  [Symbol.toPrimitive]: new HostFn('throw new Error("toPrimitive-called");'),
};
const customOut = both.toString();
let coerceErr = "";
try {
  String(both);
} catch (e: any) {
  coerceErr = e.message;
}

class Base { toString(): string { return "base-cls"; } }
class Sub extends Base {}
class Plain {}
const nullProto: any = Object.create(null);
const nil: any = null;
const undef: any = undefined;
function catchName(fn: () => any): string {
  try { fn(); return "no-throw"; } catch (e: any) { return e.name; }
}

console.log([
  proxyOut,
  seen.join("+"),
  customOut,
  coerceErr,
  (42).toString(),
  (-7).toString(),
  true.toString(),
  "hi".toString(),
  Symbol("s").toString(),
  new Base().toString(),
  new Sub().toString(),
  new Plain().toString(),
  catchName(() => nil.toString()),
  catchName(() => undef.toString()),
  catchName(() => nullProto.toString()),
].join("|"));
async function asyncProxyToString(): Promise<string> {
  return strictProxy.toString();
}
asyncProxyToString().then((v) => console.log("async:" + v + ":" + seen.join("+")));
"#
        ),
        "from-proxy|toString|toString:custom|toPrimitive-called|42|-7|true|hi|Symbol(s)|base-cls|base-cls|[object Object]|TypeError|TypeError|TypeError\nasync:from-proxy:toString+toString"
    );
}

// Exceptions thrown during `method_get` or `method_invoke` integrate with nested WASM
// `try`/`catch`/`finally` without escaping or corrupting pending exceptions, while
// async bodies still reject when a compiled method throws inside an enclosing sync `try`.
#[test]
fn method_dispatch_exceptions_respect_nested_try_catch_and_finally() {
    assert_eq!(
        run_web_source(
            r#"
class Nested {
  fail(msg: string): string { throw new Error(msg); }
  failUndef(): string { throw undefined; }
  recover(): string {
    try {
      return this.fail("inner");
    } catch (e: any) {
      return "caught:" + e.message;
    }
  }
  rethrow(): string {
    try {
      return this.fail("first");
    } catch (_e: any) {
      throw new Error("second");
    }
  }
  ping(): string { return "pong"; }
}

const inst = new Nested();
const closureObj: any = {
  boom() { throw new Error("closure-boom"); },
};

const out: string[] = [];
try {
  out.push(inst.recover());
} catch (e: any) {
  out.push("unexpected:" + e.message);
}
try {
  inst.rethrow();
} catch (e: any) {
  out.push("rethrow:" + e.message);
}
try {
  inst.failUndef();
} catch (e: any) {
  out.push("undef:" + String(e));
}
try {
  closureObj.boom();
} catch (e: any) {
  out.push("closure:" + e.message);
}
try {
  (1).toString(999);
} catch (e: any) {
  out.push("host:" + e.name);
}
let finallyRan = "";
try {
  try {
    inst.fail("outer-fin");
  } finally {
    finallyRan = inst.ping();
  }
} catch (e: any) {
  out.push("fin:" + finallyRan + ":" + e.message);
}

async function asyncFail(): Promise<string> {
  return inst.fail("async-err");
}
try {
  asyncFail()
    .then((v) => console.log("async-ok:" + v))
    .catch((e: any) => console.log("async-rejected:" + e.message));
} catch (_e: any) {
  console.log("sync-caught-async");
}
console.log(out.join("|"));
"#
        ),
        "caught:inner|rethrow:second|undef:undefined|closure:closure-boom|host:RangeError|fin:pong:outer-fin\nasync-rejected:async-err"
    );
}

// Registered UI widget/state handles still dispatch through `__uiMethodMap`, while
// ordinary numbers that are not UI handles throw `TypeError`.
#[test]
fn ui_handles_keep_ui_method_fallback_and_plain_numbers_throw() {
    assert_eq!(
        run_web_ui_source_then(
            r#"
import { Button } from "perry/ui";
function rename(widget: any, title: string) {
  widget.setTitle(title);
}
const btn: any = Button("Initial", () => {});
rename(btn, "Updated");
let plainErr = "";
try {
  const n: any = 999999;
  n.setTitle("Nope");
} catch (e: any) {
  plainErr = e.name;
}
console.log("plain:" + plainErr);
"#,
            r#"
const buttons = [...uiHandles.values()].filter(el => el.tagName === "BUTTON");
console.log("title:" + buttons[0].textContent);
const state = uiStateCreate(42);
console.log("state:" + __jsMethodInvoke(__jsMethodGet(state, "get"), []));
"#
        ),
        "plain:TypeError\ntitle:Updated\nstate:42"
    );
}

// Repeated caught argument errors and spread-iteration failures do not grow
// `handleStore`, and an enclosing call's looked-up receiver and callee survive
// an inner caught throw.
#[test]
fn caught_argument_errors_do_not_leak_method_handles_and_preserve_outer_call() {
    assert_eq!(
        run_web_source_then(
            r#"
const boom = new Error("arg-boom");
function fail(): number { throw boom; }
function failArr(): number[] { throw boom; }
const badIterator: any = { next() { throw boom; } };
const badIter: any = {
  [Symbol.iterator]() {
    return badIterator;
  },
};
const target: any = {
  tag: "ok",
  run(x: number): string { return this.tag + ":" + x; },
};
const outer: any = {
  tag: "outer",
  wrap(v: string): string { return this.tag + "(" + v + ")"; },
};
let keyReads = 0;
const nonCallable: any = { notFn: 42 };
const keyObj: any = {
  toString() {
    keyReads++;
    return "notFn";
  },
};

// Warm up handles for `target`, `target.run`, and `boom` once before measuring.
const warm = target.run(1);
try { target.run(fail()); } catch (_e) {}
try { target.run(...failArr()); } catch (_e) {}
try { target.run(...badIter); } catch (_e) {}
const g: any = globalThis;
g.__runLeakCheck = () => {
  for (let i = 0; i < 50; i++) {
    try { target.run(fail()); } catch (_e) {}
    target.run(i);
  }
};
g.__runSpreadIterLeakCheck = () => {
  for (let i = 0; i < 50; i++) {
    try { target.run(...failArr()); } catch (_e) {}
    try { target.run(...badIter); } catch (_e) {}
  }
};
const nested = outer.wrap((() => {
  try { target.run(fail()); } catch (_e) {}
  return "inner-recovered";
})());
let nonCallErr = "";
try {
  nonCallable[keyObj](1);
} catch (e: any) {
  nonCallErr = e.name;
}
console.log([warm, nested, nonCallErr, keyReads].join("|"));
"#,
            r#"
const beforeSize = handleStore.size;
__memDispatch.closure_call_0(globalThis.__runLeakCheck);
const directDelta = handleStore.size - beforeSize;
const beforeIterKeys = new Set(handleStore.keys());
__memDispatch.closure_call_0(globalThis.__runSpreadIterLeakCheck);
const nonArrayAdded = [...handleStore.entries()]
  .filter(([k, v]) => !beforeIterKeys.has(k) && !Array.isArray(v)).length;
console.log("delta:" + directDelta + ",nonArray:" + nonArrayAdded);
"#
        ),
        "ok:1|outer(inner-recovered)|TypeError|1\ndelta:0,nonArray:0"
    );
}

// Primitive method lookup reads own string indices before `String.prototype`,
// passes an unboxed primitive receiver to strict prototype getters, and ignores
// inherited `Object.prototype.ui` during invocation.
#[test]
fn primitive_string_index_strict_getter_and_inherited_ui_field() {
    let dom = format!(
        r#"{STUB_DOM}
globalThis.installStrictNumGetter = () => {{
  Object.defineProperty(Number.prototype, "strictGetterMethod", {{
    get() {{
      "use strict";
      const seenType = typeof this;
      const seenVal = this;
      return function (suffix) {{
        "use strict";
        return seenType + ":" + String(seenVal) + ":" + typeof this + ":" + suffix;
      }};
    }},
    configurable: true,
  }});
}};
"#
    );
    assert_eq!(
        run_web_source_with_dom(
            r#"
const g: any = globalThis;
function catchName(fn: () => any): string {
  try { return "ok:" + String(fn()); } catch (e: any) { return e.name; }
}
const protoStr: any = String.prototype;
const protoNum: any = Number.prototype;
const protoObj: any = Object.prototype;
const key0 = "0";
const obj: any = {
  tag: "clean",
  run(v: number): string { return this.tag + ":" + v; },
};
let out = "";
try {
  Object.defineProperty(protoStr, "0", {
    value: () => "proto-zero",
    configurable: true,
    writable: true,
  });
  g.installStrictNumGetter();
  const strDirect = catchName(() => ("x" as any)[key0]());
  const strSpread = catchName(() => ("x" as any)[key0](...[]));
  const numGetter = (42 as any).strictGetterMethod("ok");
  const uiDirect = obj.run((protoObj.ui = 1, 7));
  delete protoObj.ui;
  const uiSpread = obj.run(...(protoObj.ui = 1, [8]));
  delete protoObj.ui;
  out = [strDirect, strSpread, numGetter, uiDirect, uiSpread].join("|");
} finally {
  delete protoStr["0"];
  delete protoNum.strictGetterMethod;
  delete protoObj.ui;
}
async function runAsync(): Promise<string> {
  try {
    Object.defineProperty(protoStr, "0", {
      value: () => "proto-zero",
      configurable: true,
      writable: true,
    });
    const aStr = catchName(() => ("x" as any)[key0]());
    const aUi = obj.run((protoObj.ui = 1, 9));
    return aStr + "|" + aUi;
  } finally {
    delete protoStr["0"];
    delete protoObj.ui;
  }
}
g.__asyncCheck = runAsync().then((res: string) => console.log("async:" + res));
console.log(out);
"#,
            &dom,
            "await globalThis.__asyncCheck;"
        ),
        "TypeError|TypeError|number:42:number:ok|clean:7|clean:8\nasync:TypeError|clean:9"
    );
}

// Transient `externref` method refs keep fresh getter callees out of `handleStore`
// and non-callable fresh getter strings out of `stringTable`, preserve escaped callees,
// support arbitrary nesting and generator `yield` inside arguments, and do not leak
// argument-stack space on repeated host-caught depth-0 `null.toString()` throws.
#[test]
fn fresh_getter_callees_and_strings_do_not_leak_and_survive_nesting_and_yield() {
    let dom = format!(
        r#"{STUB_DOM}
let freshSeq = 0;
globalThis.freshTarget = {{
  tag: "fresh",
  get run() {{
    const id = ++freshSeq;
    return function (x) {{ return this.tag + ":" + x + ":" + (id > 0); }};
  }},
  get runNum() {{
    const id = ++freshSeq;
    return function (x) {{ return x + (id > 0 ? 1 : 0); }};
  }},
  get escape() {{
    const fn = function (v) {{ return "escaped:" + v; }};
    return function () {{ return fn; }};
  }},
  get badStr() {{
    return "non-callable-" + (++freshSeq);
  }},
}};
globalThis.nestedOuter = {{
  combine(a, b) {{ return a + "+" + b; }},
}};
"#
    );
    assert_eq!(
        run_web_source_with_dom(
            r#"
const g: any = globalThis;
const boom = new Error("boom");
function fail(): number { throw boom; }
let keyReads = 0;
const badStrKey: any = {
  toString() {
    keyReads++;
    return "badStr";
  },
};

// Warm up steady handles before measuring.
g.freshTarget.run(0);
g.freshTarget.runNum(0);
try { g.freshTarget.run(fail()); } catch (_e) {}
let badMsg = "";
try { g.freshTarget[badStrKey](); } catch (e: any) { badMsg = e.message; }

const escaped = g.freshTarget.escape();
const nested = g.nestedOuter.combine(
  g.freshTarget.run(1),
  g.nestedOuter.combine(g.freshTarget.run(2), (() => {
    try { g.freshTarget.run(fail()); } catch (_e) {}
    return g.freshTarget.run(3);
  })()),
);
function* genCall() {
  const out = g.freshTarget.run(yield 10);
  return out;
}
const it = genCall();
const step1 = it.next();
const step2 = it.next(99);

g.__freshLoop = () => {
  let sum = 0;
  for (let i = 0; i < 60; i++) {
    sum += g.freshTarget.runNum(i);
    try { g.freshTarget.runNum(fail()); } catch (_e) {}
  }
  return sum;
};
g.__badStrLoop = () => {
  for (let i = 0; i < 60; i++) {
    try { g.freshTarget.badStr(); } catch (_e) {}
  }
};
g.__nullToString = () => (null as any).toString();
console.log([escaped(42), nested, step1.value, step2.value, badMsg, keyReads].join("|"));
"#,
            &dom,
            r#"
const hBefore = handleStore.size;
const sBefore = stringTable.length;
const loopSum = __memDispatch.closure_call_0(globalThis.__freshLoop);
const hDelta = handleStore.size - hBefore;
const sDelta = stringTable.length - sBefore;
const sBeforeBad = stringTable.length;
__memDispatch.closure_call_0(globalThis.__badStrLoop);
const badStrDelta = stringTable.length - sBeforeBad;
const leakedBadStr = stringTable.some(s => typeof s === "string" && s.startsWith("non-callable-"));
// 10,000 depth-0 throws would exceed the 64 KiB (8,192-slot) arg stack if lookup leaked SP.
let nullThrows = 0;
for (let i = 0; i < 10000; i++) {
  try {
    __memDispatch.closure_call_0(globalThis.__nullToString);
  } catch (e) {
    if (e instanceof TypeError) nullThrows++;
  }
}
console.log(`sum:${loopSum}|hDelta:${hDelta}|sDelta:${sDelta}|badStrDelta:${badStrDelta}|leakedBad:${leakedBadStr}|nullThrows:${nullThrows}`);
"#
        ),
        "escaped:42|fresh:1:true+fresh:2:true+fresh:3:true|10|fresh:99:true|badStr is not a function|1\n\
sum:1830|hDelta:0|sDelta:0|badStrDelta:0|leakedBad:false|nullThrows:10000"
    );
}

#[test]
fn externref_method_dispatch_survives_wasm_opt_oz() {
    use std::io::Write;
    use std::process::{Command, Stdio};
    if Command::new("wasm-opt")
        .arg("--version")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| !s.success())
        .unwrap_or(true)
    {
        return;
    }
    let source = r#"
const g: any = globalThis;
const res = g.box.pair(g.box.inc(1), g.box.inc(...[2]));
let caught = "";
try { g.box.inc((() => { throw new Error("arg"); })()); } catch (e: any) { caught = e.message; }
console.log(res + "|" + caught);
"#;
    let ast = perry_parser::parse_typescript(source, "opt_method.ts").unwrap();
    let mut module = perry_hir::lower::lower_module(&ast, "opt_method", "opt_method.ts").unwrap();
    perry_transform::inline_finally_into_returns(&mut module);
    perry_transform::transform_generators_without_private_frames(&mut module);
    let html = crate::compile_modules_to_wasm_html(
        &[("opt_method.ts".into(), module)],
        "opt_method",
        true,
    )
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
    let dir = std::env::temp_dir().join(format!("perry_opt_method_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let in_path = dir.join("in.wasm");
    let out_path = dir.join("out.wasm");
    let mut decode = Command::new("node")
        .args([
            "-e",
            "const fs=require('fs');const d=fs.readFileSync(0,'utf8');fs.writeFileSync(process.argv[1],Buffer.from(d,'base64'));",
            in_path.to_str().unwrap(),
        ])
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    decode
        .stdin
        .as_mut()
        .unwrap()
        .write_all(b64.as_bytes())
        .unwrap();
    assert!(decode.wait().unwrap().success());
    let opt_status = Command::new("wasm-opt")
        .args([
            "-Oz",
            "--enable-bulk-memory",
            "--enable-nontrapping-float-to-int",
            "--enable-sign-ext",
            "--enable-mutable-globals",
            "--enable-reference-types",
            "--enable-multivalue",
        ])
        .arg(&in_path)
        .arg("-o")
        .arg(&out_path)
        .output()
        .unwrap();
    assert!(
        opt_status.status.success(),
        "wasm-opt failed: {}",
        String::from_utf8_lossy(&opt_status.stderr)
    );
    let script = format!(
        r#"
const fs = require('node:fs');
globalThis.window = globalThis;
{STUB_DOM}
globalThis.box = {{
  get inc() {{ return (n) => n + 10; }},
  pair(a, b) {{ return a + ":" + b; }},
}};
(async () => {{
{runtime}
const optB64 = fs.readFileSync(process.argv[2]).toString('base64');
await bootPerryWasm(optB64);
}})().catch(e => {{ console.error(e); process.exitCode = 1; }});
"#,
    );
    let mut child = Command::new("node")
        .args(["-", out_path.to_str().unwrap()])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .as_mut()
        .unwrap()
        .write_all(script.as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        out.status.success(),
        "node failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "11:12|arg");
}
