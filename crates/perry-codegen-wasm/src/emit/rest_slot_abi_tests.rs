//! Table-slot rest-parameter ABI (`__wasm_rest_slot_<table_idx>`) tests.

use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};

use perry_base64::{engine::general_purpose::STANDARD as BASE64, Engine as _};

use super::{run_web_source_then, run_web_source_with_dom, STUB_DOM};

static TEMP_COUNTER: AtomicUsize = AtomicUsize::new(0);

/// Wraps `WebAssembly.instantiate` before boot so every `__indirect_function_table.get`
/// returns a function whose `.name` does not match any Wasm function index.
const RENUMBER_TABLE_PRELUDE: &str = r#"
const __origInstantiate = WebAssembly.instantiate;
WebAssembly.instantiate = async (...args) => {
  const res = await __origInstantiate(...args);
  const inst = res.instance || res;
  const table = inst.exports.__indirect_function_table;
  if (table) {
    const origGet = table.get.bind(table);
    table.get = (slot) => {
      const fn = origGet(slot);
      if (!fn) return fn;
      const renamed = (...callArgs) => fn(...callArgs);
      Object.defineProperty(renamed, 'length', { value: fn.length });
      Object.defineProperty(renamed, 'name', { value: String(90000 + (slot | 0)) });
      return renamed;
    };
  }
  return res;
};
"#;

/// In-process `Worker` shim so `perry/thread` runs its worker script under Node.
const IN_PROCESS_WORKER: &str = r#"
const vm = require('node:vm');
const { resolveObjectURL } = require('node:buffer');
const __decodeB64 = atob;
globalThis.atob = (encoded) => { globalThis.__perryWasmB64 ??= encoded; return __decodeB64(encoded); };
Object.defineProperty(navigator, 'hardwareConcurrency', { value: 4 });
globalThis.workerMaps = 0;
globalThis.Worker = class {
  constructor(url) {
    this.listeners = [];
    const self = { postMessage: (data) => setImmediate(() => [...this.listeners].forEach((listener) => listener({ data: structuredClone(data) }))) };
    this.scope = resolveObjectURL(url).text().then((src) => { vm.runInNewContext(src, { self, TextDecoder }); return self; });
  }
  addEventListener(_, listener) { this.listeners.push(listener); }
  removeEventListener(_, listener) { this.listeners = this.listeners.filter((item) => item !== listener); }
  postMessage(data) {
    if (data.type === 'map') workerMaps++;
    this.scope.then((self) => self.onmessage({ data: structuredClone(data) }));
  }
};
"#;

fn compile_web_bundle(source: &str) -> (String, Vec<u8>) {
    let path = "rest_slot_abi.ts".to_string();
    let ast = perry_parser::parse_typescript(source, &path).unwrap();
    let mut module = perry_hir::lower::lower_module(&ast, "rest_slot_abi", &path).unwrap();
    perry_transform::inline_finally_into_returns(&mut module);
    perry_transform::transform_generators_without_private_frames(&mut module);
    let modules = vec![(path, module)];
    let html = crate::compile_modules_to_wasm_html(&modules, "rest_slot_abi", false).unwrap();
    let runtime = html
        .split("<script>")
        .nth(1)
        .unwrap()
        .split("</script>")
        .next()
        .unwrap()
        .to_string();
    let b64 = html
        .split("window.__perryWasmB64 = \"")
        .nth(1)
        .unwrap()
        .split('"')
        .next()
        .unwrap();
    let wasm_bytes = BASE64.decode(b64).unwrap();
    (runtime, wasm_bytes)
}

fn run_bundle_in_node(runtime: &str, wasm_bytes: &[u8], dom: &str, after_boot: &str) -> String {
    let b64 = BASE64.encode(wasm_bytes);
    let script = format!(
        r#"
globalThis.window = globalThis;
{dom}
(async () => {{
{runtime}
await bootPerryWasm("{b64}");
{after_boot}
}})().catch(err => {{ console.error(err); process.exitCode = 1; }});
"#
    );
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
    let output = child.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap().trim().to_string()
}

fn run_wasm_opt_oz(wasm_bytes: &[u8]) -> Option<Vec<u8>> {
    if Command::new("wasm-opt")
        .arg("--version")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_err()
    {
        return None;
    }
    let seq = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir: PathBuf = std::env::temp_dir().join(format!(
        "perry-wasm-rest-slot-abi-{}-{}",
        std::process::id(),
        seq
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let input_path = dir.join("input.wasm");
    let output_path = dir.join("output.wasm");
    std::fs::write(&input_path, wasm_bytes).unwrap();
    let status = Command::new("wasm-opt")
        .args([
            "-Oz",
            "--enable-bulk-memory",
            "--enable-nontrapping-float-to-int",
            "--enable-sign-ext",
            "--enable-mutable-globals",
            "--enable-reference-types",
            "--enable-multivalue",
        ])
        .arg(&input_path)
        .arg("-o")
        .arg(&output_path)
        .output()
        .expect("failed to invoke wasm-opt");
    assert!(
        status.status.success(),
        "wasm-opt failed: {}",
        String::from_utf8_lossy(&status.stderr)
    );
    let optimized = std::fs::read(&output_path).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    Some(optimized)
}

#[test]
fn rest_exports_are_keyed_by_indirect_table_slot() {
    let output = run_web_source_then(
        r#"
function fnRest(a: number, ...rest: number[]) { return a + rest.length; }
function makeClosure(cap1: number, cap2: number) {
  return (a: number, ...rest: number[]) => cap1 + cap2 + a + rest.length;
}
class Box {
  val: number;
  constructor(a: number, ...rest: number[]) { this.val = a + rest.length; }
  inst(a: number, ...rest: number[]) { return this.val + a + rest.length; }
  static stat(a: number, ...rest: number[]) { return a + rest.length; }
}
function makeArrCb(cap: number) {
  return (...rest: any[]) => cap + rest.length;
}
const arrCb = makeArrCb(7);
(globalThis as any).__probe = {
  fnRest,
  closure: makeClosure(1, 2),
  arrCb,
  boxVal: new Box(10, 1, 2).inst(5, 6, 7),
  statVal: Box.stat(3, 4, 5),
  mapVal: [10, 20].map(arrCb).join(","),
};
"#,
        r#"
const exports = wasmInstance.exports;
const exportNames = Object.keys(exports);
const legacyRest = exportNames.filter((name) => /^__wasm_rest_\d+$/.test(name));
const slotRest = exportNames.filter((name) => /^__wasm_rest_slot_\d+$/.test(name));
const table = exports.__indirect_function_table;
const allValidSlots = slotRest.every((name) => {
  const slot = Number(name.slice('__wasm_rest_slot_'.length));
  return typeof table.get(slot) === 'function';
});
const probe = globalThis.__probe;
const fnSlot = probe.fnRest.funcIdx | 0;
const closureSlot = probe.closure.funcIdx | 0;
const arrCbSlot = probe.arrCb.funcIdx | 0;
const ctorSlot = __classTemplate('Box').ctor.funcIdx | 0;
const instSlot = classMethodTable.Box.inst.funcIdx | 0;
const statSlot = classStaticMethodTable.Box.stat.funcIdx | 0;
console.log(JSON.stringify({
  legacyCount: legacyRest.length,
  allValidSlots,
  fnRestExport: exports['__wasm_rest_slot_' + fnSlot]?.value,
  closureExport: exports['__wasm_rest_slot_' + closureSlot]?.value,
  arrCbExport: exports['__wasm_rest_slot_' + arrCbSlot]?.value,
  ctorExport: exports['__wasm_rest_slot_' + ctorSlot]?.value,
  instExport: exports['__wasm_rest_slot_' + instSlot]?.value,
  statExport: exports['__wasm_rest_slot_' + statSlot]?.value,
  boxVal: probe.boxVal,
  statVal: probe.statVal,
  mapVal: probe.mapVal,
}));
"#,
    );
    assert_eq!(
        output,
        r#"{"legacyCount":0,"allValidSlots":true,"fnRestExport":1,"closureExport":3,"arrCbExport":1,"ctorExport":2,"instExport":2,"statExport":1,"boxVal":19,"statVal":5,"mapVal":"10,10"}"#
    );
}

#[test]
fn simulated_renumbering_and_merging_preserve_rest_param_packing() {
    let dom = format!("{STUB_DOM}{RENUMBER_TABLE_PRELUDE}");
    let output = run_web_source_with_dom(
        r#"
function fnRest(a: number, ...rest: number[]) { return a + ":" + rest.join(","); }
const fnVal: any = fnRest;
function makeAdder(base: number) {
  return (first: number, ...more: number[]) => base + first + ":" + more.join(",");
}
const adder: any = makeAdder(10);
class Item {
  tag: string;
  constructor(prefix: string, ...parts: number[]) { this.tag = prefix + ":" + parts.join(","); }
  fmt(sep: string, ...parts: number[]) { return this.tag + sep + parts.join(","); }
  static joinAll(sep: string, ...parts: string[]) { return parts.join(sep); }
}
const CtorRef: any = Item;
const item: any = new CtorRef("p", 1, 2, 3);
const dynMethod: any = item.fmt;
const dynStatic: any = Item.joinAll;
const factor = 2;
const mapped = [5, 6].map((...args: any[]) => factor * args[0] + "/" + args.length);
const filtered = [1, 2, 3].filter((...args: any[]) => args[0] > 1 && args.length === 3);
let reduced = [1, 2, 3].reduce((...args: any[]) => args[0] + args[1] + args.length, 0);
console.log([
  fnVal(1, 2, 3),
  adder(5, 7, 8),
  adder(5),
  item.fmt("|", 4, 5),
  dynMethod.call(item, "-", 9),
  dynStatic(":", "a", "b", "c"),
  mapped.join(","),
  filtered.join(","),
  String(reduced),
].join(" | "));
(globalThis as any).__cbForHost = adder;
"#,
        &dom,
        r#"
console.log("host " + callWasmClosure(globalThis.__cbForHost, 2, 3, 4));
"#,
    );
    assert_eq!(
        output,
        "1:2,3 | 15:7,8 | 15: | p:1,2,3|4,5 | p:1,2,3-9 | a:b:c | 10/3,12/3 | 2,3 | 18\nhost 12:3,4"
    );
}

#[test]
fn merged_identical_body_rest_and_non_rest_functions_stay_distinct() {
    // Two functions with identical Wasm bodies (`(a, b) => b` vs `(a, ...r) => r`) can be
    // merged into a single Wasm function by `wasm-opt -Oz`. Even when `table.get` returns
    // the exact same JS function object for both slots, explicit `tableSlot` dispatch keeps
    // the non-rest slot unpacked and the rest slot packed.
    let merge_prelude = format!(
        r#"{STUB_DOM}
const __origInstantiate = WebAssembly.instantiate;
WebAssembly.instantiate = async (...args) => {{
  const res = await __origInstantiate(...args);
  const inst = res.instance || res;
  const table = inst.exports.__indirect_function_table;
  if (table) {{
    const origGet = table.get.bind(table);
    const restSlots = Object.keys(inst.exports)
      .filter((name) => /^__wasm_rest_slot_\d+$/.test(name))
      .map((name) => Number(name.slice('__wasm_rest_slot_'.length)));
    const sharedRef = restSlots.length > 0 ? origGet(restSlots[0]) : null;
    const wrapped = sharedRef ? (...callArgs) => sharedRef(...callArgs) : null;
    if (wrapped && sharedRef) {{
      Object.defineProperty(wrapped, 'length', {{ value: sharedRef.length }});
      Object.defineProperty(wrapped, 'name', {{ value: '77777' }});
    }}
    table.get = (slot) => {{
      const fn = origGet(slot);
      if (wrapped && fn && fn.length === sharedRef.length) return wrapped;
      return fn;
    }};
  }}
  return res;
}};
"#
    );
    let output = run_web_source_with_dom(
        r#"
const nonRest: any = (first: any, second: any) => second;
const withRest: any = (first: any, ...rest: any[]) => rest;
console.log(JSON.stringify([
  nonRest(1, 2),
  nonRest(1, 2, 3),
  withRest(1, 2),
  withRest(1, 2, 3),
  withRest(1),
]));
"#,
        &merge_prelude,
        "",
    );
    assert_eq!(output, "[2,2,[2],[2,3],[]]");
}

#[test]
fn rest_param_edge_cases_under_renumbering() {
    let dom = format!("{STUB_DOM}{RENUMBER_TABLE_PRELUDE}");
    let output = run_web_source_with_dom(
        r#"
const optRest: any = (a?: number, b?: string, ...rest: any[]) => [a === undefined ? "u" : a, b === undefined ? "u" : b, rest];
console.log("opt " + JSON.stringify([
  optRest(),
  optRest(1),
  optRest(1, "x"),
  optRest(1, "x", 2, 3, 4, 5),
]));

const cap = "K";
const obj: any = {
  tag: "OBJ",
  method: function (this: any, a?: number, ...rest: any[]) {
    return [this.tag, cap, a === undefined ? "u" : a, rest];
  },
  makeArrow() {
    return (a?: number, ...rest: any[]) => [this.tag, cap, a === undefined ? "u" : a, rest];
  },
};
const arrowFromMethod: any = obj.makeArrow();
console.log("this " + JSON.stringify([
  obj.method(),
  obj.method(7),
  obj.method(7, 8, 9, 10),
  arrowFromMethod(),
  arrowFromMethod(3, 4, 5),
]));

function makeCapturedClass(secret: string) {
  return class {
    data: any;
    constructor(a?: number, b?: string, ...rest: any[]) {
      this.data = [secret, a === undefined ? "u" : a, b === undefined ? "u" : b, rest];
    }
    show(lead?: number, ...rest: any[]) {
      return [secret, this.data[1], lead === undefined ? "u" : lead, rest];
    }
  };
}
const Captured: any = makeCapturedClass("S");
const inst0 = new Captured();
const inst1 = new Captured(4);
const instMany = new Captured(4, "b", 10, 20, 30);
console.log("class " + JSON.stringify([
  inst0.data,
  inst1.data,
  instMany.data,
  instMany.show(),
  instMany.show(9, 11, 12),
]));
"#,
        &dom,
        "",
    );
    assert_eq!(
        output,
        concat!(
            r#"opt [["u","u",[]],[1,"u",[]],[1,"x",[]],[1,"x",[2,3,4,5]]]"#,
            "\n",
            r#"this [["OBJ","K","u",[]],["OBJ","K",7,[]],["OBJ","K",7,[8,9,10]],["OBJ","K","u",[]],["OBJ","K",3,[4,5]]]"#,
            "\n",
            r#"class [["S","u","u",[]],["S",4,"u",[]],["S",4,"b",[10,20,30]],["S",4,"u",[]],["S",4,9,[11,12]]]"#,
        )
    );
}

// The emitter exports rest slots only by table slot, so a name-keyed export is never read.
#[test]
fn a_negative_table_slot_packs_no_rest_parameter() {
    let output = run_web_source_then(
        r#"
const nonRest: any = (a: number, b: number) => a + b;
(globalThis as any).__nonRest = nonRest;
"#,
        r#"
const slot = globalThis.__nonRest.funcIdx | 0;
const realFn = wasmInstance.exports.__indirect_function_table.get(slot);
const syntheticExports = Object.assign(Object.create(null), wasmInstance.exports, {
  __wasm_rest_legacy_only: { value: 1 },
});
const fakeFn = (...args) => args;
Object.defineProperty(fakeFn, 'length', { value: 2 });
Object.defineProperty(fakeFn, 'name', { value: 'legacy_only' });
const savedInstance = wasmInstance;
wasmInstance = { exports: syntheticExports };
try {
  const withNegative = __padBigintArgs(fakeFn, 0, [__jsValueToBits(1), __jsValueToBits(2), __jsValueToBits(3)], 0, -1);
  const withOmitted = __padBigintArgs(fakeFn, 0, [__jsValueToBits(1), __jsValueToBits(2), __jsValueToBits(3)]);
  const withValidNonRestSlot = __padBigintArgs(fakeFn, 0, [__jsValueToBits(1), __jsValueToBits(2)], 0, slot);
  console.log(JSON.stringify({
    neg: withNegative.map(__bitsToJsValue),
    omitted: withOmitted.map(__bitsToJsValue),
    nonRestSlot: withValidNonRestSlot.map(__bitsToJsValue),
    realCall: __bitsToJsValue(realFn(...__padBigintArgs(realFn, 0, [__jsValueToBits(4), __jsValueToBits(5)], 0, slot))),
  }));
} finally {
  wasmInstance = savedInstance;
}
"#,
    );
    assert_eq!(
        output,
        r#"{"neg":[1,2,3],"omitted":[1,2,3],"nonRestSlot":[1,2],"realCall":9}"#
    );
}

#[test]
#[ignore = "needs Binaryen's wasm-opt on PATH; run with --ignored"]
fn wasm_opt_oz_preserves_rest_params_across_all_dispatch_paths() {
    let source = r#"
import { parallelFilter, parallelMap, spawn } from "perry/thread";

function fnRest(a: number, ...rest: number[]) { return a + ":" + rest.join(","); }
const nonRestPair: any = (a: any, b: any) => b;
const restPair: any = (a: any, ...rest: any[]) => rest;

function makeClosure(cap: number) {
  return (first?: number, ...rest: number[]) => [cap, first === undefined ? "u" : first, rest];
}
const cl: any = makeClosure(42);

class Base {
  info: any;
  constructor(a?: number, ...rest: number[]) { this.info = [a === undefined ? "u" : a, rest]; }
  method(a?: number, ...rest: number[]) { return [this.info[0], a === undefined ? "u" : a, rest]; }
  static stat(a?: number, ...rest: number[]) { return [a === undefined ? "u" : a, rest]; }
}
class Sub extends Base {
  constructor(...args: number[]) { super(...args); }
}
function makeEvalClass(secret: number) {
  return class {
    v: any;
    constructor(a?: number, ...rest: number[]) { this.v = [secret, a === undefined ? "u" : a, rest]; }
  };
}

const key = "dyn" + "M";
class Comp {
  [key](...rest: number[]) { return rest.length + ":" + rest.join(","); }
}

const CtorVal: any = Base;
const EvalCls: any = makeEvalClass(9);
const subInst: any = new Sub(1, 2, 3);
const baseInst: any = new CtorVal(5, 6, 7);
const evalInst: any = new EvalCls(8, 9, 10);
const compInst: any = new Comp();

const mapped = [10, 20].map((...args: any[]) => args[0] + ":" + args.length);
const pMap = parallelMap([1, 2], (...rest: number[]) => rest.length + ":" + rest[0]);
const pFilter = parallelFilter([1, 2, 3], (...rest: number[]) => rest.length === 1 && rest[0] > 1);

console.log("sync " + JSON.stringify({
  pair: [nonRestPair(1, 2), restPair(1, 2, 3), restPair(1)],
  cl: [cl(), cl(1), cl(1, 2, 3, 4)],
  sub: subInst.info,
  base: [baseInst.info, baseInst.method(), baseInst.method(4, 8, 9), Base.stat(3, 4, 5)],
  eval: [evalInst.v, new EvalCls().v],
  comp: compInst.dynM(1, 2, 3),
  mapped,
  pMap,
  pFilter,
}));

async function fromAsync(xs: number[]) {
  const asyncObj = new Base(7, 8, 9);
  return fnRest(1, 2, 3) + "|" + fnRest(...(xs as [number, ...number[]])) + "|" + JSON.stringify(asyncObj.info);
}
const pAsync = fromAsync([4, 5, 6]).then((val) => console.log("async " + val));
const pThen = Promise.resolve(11).then((...rest: any[]) => console.log("then " + JSON.stringify(rest)));
setTimeout((...rest: any[]) => {
  console.log("timer " + rest.length);
  (globalThis as any).__resolveTimer();
}, 0);
const pSpawn = spawn((...rest: number[]) => rest).then((val: any) => {
  console.log("spawn " + JSON.stringify(val));
  const big: number[] = [];
  for (let idx = 0; idx < 1024; idx++) big.push(idx);
  return Promise.resolve(parallelMap(big, (...rest: number[]) => rest)).then((out: any) => {
    console.log("worker " + out.length + ":" + out[7].length + ":" + out[7][0]);
  });
});
(globalThis as any).__done = Promise.all([pAsync, pThen, (globalThis as any).__timerDone, pSpawn]);
"#;

    let (runtime, raw_wasm) = compile_web_bundle(source);
    let opt_wasm = run_wasm_opt_oz(&raw_wasm).expect("wasm-opt is not on PATH");

    let dom = format!(
        "{STUB_DOM}{IN_PROCESS_WORKER}\n\
globalThis.__timerDone = new Promise((resolve) => {{ globalThis.__resolveTimer = resolve; }});\n"
    );
    let probe_names = r#"
await globalThis.__done;
const restSlots = Object.keys(wasmInstance.exports)
  .filter((name) => /^__wasm_rest_slot_\d+$/.test(name))
  .sort();
const fnNames = restSlots.map((name) => {
  const slot = Number(name.slice('__wasm_rest_slot_'.length));
  return name + '=' + wasmInstance.exports.__indirect_function_table.get(slot).name;
});
console.log('NAMES ' + fnNames.join(','));
console.log('WORKER_USED ' + (workerMaps > 0));
"#;

    let raw_out = run_bundle_in_node(&runtime, &raw_wasm, &dom, probe_names);
    let opt_out = run_bundle_in_node(&runtime, &opt_wasm, &dom, probe_names);

    let split_names = |output: &str| -> (Vec<String>, String) {
        let mut lines = Vec::new();
        let mut names_line = String::new();
        for line in output.lines() {
            if let Some(rest) = line.strip_prefix("NAMES ") {
                names_line = rest.to_string();
            } else {
                lines.push(line.to_string());
            }
        }
        lines.sort();
        (lines, names_line)
    };

    let (raw_lines, raw_names) = split_names(&raw_out);
    let (opt_lines, opt_names) = split_names(&opt_out);

    assert!(
        !raw_names.is_empty(),
        "expected __wasm_rest_slot_* exports to exist"
    );
    assert_ne!(
        raw_names, opt_names,
        "expected wasm-opt -Oz to renumber Wasm function indices so the test exercises optimizer resilience"
    );
    assert_eq!(
        opt_lines, raw_lines,
        "wasm-opt -Oz output diverged from unoptimized WASM"
    );
    assert!(opt_lines.iter().any(|line| line == "WORKER_USED true"));
    assert!(opt_lines.iter().any(|line| line == "worker 1024:1:7"));
    assert!(opt_lines
        .iter()
        .any(|line| line == r#"async 1:2,3|4:5,6|[7,[8,9]]"#));
    assert!(opt_lines.iter().any(|line| line == "then [11]"));
    assert!(opt_lines.iter().any(|line| line == "timer 0"));
    assert!(opt_lines.iter().any(|line| line == "spawn []"));
    assert!(opt_lines.iter().any(|line| {
        line == r#"sync {"pair":[2,[2,3],[]],"cl":[[42,"u",[]],[42,1,[]],[42,1,[2,3,4]]],"sub":[1,[2,3]],"base":[[5,[6,7]],[5,"u",[]],[5,4,[8,9]],[3,[4,5]]],"eval":[[9,8,[9,10]],[9,"u",[]]],"comp":"3:1,2,3","mapped":["10:3","20:3"],"pMap":["1:1","1:2"],"pFilter":[2,3]}"#
    }));
}
