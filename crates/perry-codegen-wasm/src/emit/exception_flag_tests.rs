//! Verification for exported `__perry_has_exc` / `__perry_arg_sp` Wasm globals,
//! replacement of `rt.has_exception` calls with `global.get`, arg-stack unwinding,
//! Wasm->JS->Wasm reentrancy, and async rejection semantics.

use super::*;
use perry_base64::{engine::general_purpose::STANDARD as BASE64, Engine as _};

struct Cursor<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> Cursor<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, pos: 0 }
    }

    fn remaining(&self) -> usize {
        self.bytes.len() - self.pos
    }

    fn read_u8(&mut self) -> u8 {
        let byte = self.bytes[self.pos];
        self.pos += 1;
        byte
    }

    fn read_bytes(&mut self, len: usize) -> &'a [u8] {
        let slice = &self.bytes[self.pos..self.pos + len];
        self.pos += len;
        slice
    }

    fn read_u32_leb(&mut self) -> u32 {
        let mut result = 0u32;
        let mut shift = 0u32;
        loop {
            let byte = self.read_u8();
            result |= ((byte & 0x7f) as u32) << shift;
            if (byte & 0x80) == 0 {
                return result;
            }
            shift += 7;
        }
    }

    fn read_i64_leb(&mut self) -> i64 {
        let mut result = 0i64;
        let mut shift = 0u32;
        loop {
            let byte = self.read_u8();
            result |= ((byte & 0x7f) as i64) << shift;
            shift += 7;
            if (byte & 0x80) == 0 {
                if shift < 64 && (byte & 0x40) != 0 {
                    result |= !0i64 << shift;
                }
                return result;
            }
        }
    }

    fn read_str(&mut self) -> &'a str {
        let len = self.read_u32_leb() as usize;
        std::str::from_utf8(self.read_bytes(len)).unwrap()
    }
}

struct GlobalMeta {
    val_type: u8,
    mutable: bool,
    init_i32: Option<i32>,
}

struct WasmExceptionInspection {
    has_exc_import_idx: Option<u32>,
    has_exc_global: Option<(u32, GlobalMeta)>,
    arg_sp_global: Option<(u32, GlobalMeta)>,
    has_exc_calls: usize,
    has_exc_global_gets: usize,
}

fn inspect_wasm_exception_wiring(wasm: &[u8]) -> WasmExceptionInspection {
    assert_eq!(&wasm[0..4], b"\0asm");
    assert_eq!(&wasm[4..8], &[1, 0, 0, 0]);
    let mut cursor = Cursor::new(&wasm[8..]);

    let mut has_exc_import_idx = None;
    let mut globals: Vec<GlobalMeta> = Vec::new();
    let mut has_exc_export_idx = None;
    let mut arg_sp_export_idx = None;
    let mut code_section: Option<&[u8]> = None;

    while cursor.remaining() > 0 {
        let section_id = cursor.read_u8();
        let section_len = cursor.read_u32_leb() as usize;
        let payload = cursor.read_bytes(section_len);
        let mut sec = Cursor::new(payload);
        match section_id {
            2 => {
                let count = sec.read_u32_leb();
                let mut func_import_idx = 0u32;
                for _ in 0..count {
                    let module = sec.read_str();
                    let name = sec.read_str();
                    let kind = sec.read_u8();
                    match kind {
                        0x00 => {
                            let _type_idx = sec.read_u32_leb();
                            if module == "rt" && name == "has_exception" {
                                has_exc_import_idx = Some(func_import_idx);
                            }
                            func_import_idx += 1;
                        }
                        0x01 => {
                            let _elem = sec.read_u8();
                            let flags = sec.read_u8();
                            let _min = sec.read_u32_leb();
                            if (flags & 1) != 0 {
                                let _max = sec.read_u32_leb();
                            }
                        }
                        0x02 => {
                            let flags = sec.read_u8();
                            let _min = sec.read_u32_leb();
                            if (flags & 1) != 0 {
                                let _max = sec.read_u32_leb();
                            }
                        }
                        0x03 => {
                            let _val_type = sec.read_u8();
                            let _mutable = sec.read_u8();
                        }
                        other => panic!("unexpected import kind 0x{other:02x}"),
                    }
                }
            }
            6 => {
                let count = sec.read_u32_leb();
                for _ in 0..count {
                    let val_type = sec.read_u8();
                    let mutable = sec.read_u8() == 1;
                    let init_op = sec.read_u8();
                    let init_i32 = match init_op {
                        0x41 => Some(sec.read_i64_leb() as i32),
                        0x42 => {
                            let _ = sec.read_i64_leb();
                            None
                        }
                        0x43 => {
                            sec.read_bytes(4);
                            None
                        }
                        0x44 => {
                            sec.read_bytes(8);
                            None
                        }
                        other => panic!("unexpected global init opcode 0x{other:02x}"),
                    };
                    assert_eq!(sec.read_u8(), 0x0b, "global init expr must end with 0x0b");
                    globals.push(GlobalMeta {
                        val_type,
                        mutable,
                        init_i32,
                    });
                }
            }
            7 => {
                let count = sec.read_u32_leb();
                for _ in 0..count {
                    let name = sec.read_str();
                    let kind = sec.read_u8();
                    let idx = sec.read_u32_leb();
                    if name == "__perry_has_exc" {
                        assert_eq!(kind, 0x03, "__perry_has_exc must export a global");
                        has_exc_export_idx = Some(idx);
                    } else if name == "__perry_arg_sp" {
                        assert_eq!(kind, 0x03, "__perry_arg_sp must export a global");
                        arg_sp_export_idx = Some(idx);
                    }
                }
            }
            10 => {
                code_section = Some(payload);
            }
            _ => {}
        }
    }

    let mut has_exc_calls = 0usize;
    let mut has_exc_global_gets = 0usize;

    if let Some(code) = code_section {
        let mut sec = Cursor::new(code);
        let body_count = sec.read_u32_leb();
        for _ in 0..body_count {
            let body_len = sec.read_u32_leb() as usize;
            let body_bytes = sec.read_bytes(body_len);
            let mut body = Cursor::new(body_bytes);
            let local_decl_count = body.read_u32_leb();
            for _ in 0..local_decl_count {
                let _n = body.read_u32_leb();
                let _ty = body.read_u8();
            }
            while body.remaining() > 0 {
                let opcode = body.read_u8();
                match opcode {
                    0x00 | 0x01 | 0x05 | 0x0b | 0x0f | 0x1a | 0x1b | 0x45..=0xc4 => {}
                    0x02..=0x04 => {
                        let _ = body.read_i64_leb();
                    }
                    0x0c | 0x0d => {
                        let _ = body.read_u32_leb();
                    }
                    0x0e => {
                        let targets = body.read_u32_leb();
                        for _ in 0..=targets {
                            let _ = body.read_u32_leb();
                        }
                    }
                    0x10 => {
                        let callee = body.read_u32_leb();
                        if has_exc_import_idx == Some(callee) {
                            has_exc_calls += 1;
                        }
                    }
                    0x11 => {
                        let _ = body.read_u32_leb();
                        let _ = body.read_u32_leb();
                    }
                    0x20..=0x22 | 0x24 => {
                        let _ = body.read_u32_leb();
                    }
                    0x23 => {
                        let global_idx = body.read_u32_leb();
                        if has_exc_export_idx == Some(global_idx) {
                            has_exc_global_gets += 1;
                        }
                    }
                    0x28..=0x3e => {
                        let _ = body.read_u32_leb();
                        let _ = body.read_u32_leb();
                    }
                    0x3f | 0x40 => {
                        let _ = body.read_u8();
                    }
                    0x41 | 0x42 => {
                        let _ = body.read_i64_leb();
                    }
                    0x43 => {
                        let _ = body.read_bytes(4);
                    }
                    0x44 => {
                        let _ = body.read_bytes(8);
                    }
                    0xfc => {
                        let sub = body.read_u32_leb();
                        match sub {
                            0..=7 => {}
                            8 => {
                                let _ = body.read_u32_leb();
                                let _ = body.read_u32_leb();
                            }
                            9 => {
                                let _ = body.read_u32_leb();
                            }
                            10 => {
                                let _ = body.read_bytes(2);
                            }
                            11 => {
                                let _ = body.read_u8();
                            }
                            other => panic!("unexpected 0xfc sub-opcode {other}"),
                        }
                    }
                    other => panic!("unexpected wasm opcode 0x{other:02x}"),
                }
            }
        }
    }

    let has_exc_global = has_exc_export_idx.map(|idx| {
        let meta = &globals[idx as usize];
        (
            idx,
            GlobalMeta {
                val_type: meta.val_type,
                mutable: meta.mutable,
                init_i32: meta.init_i32,
            },
        )
    });
    let arg_sp_global = arg_sp_export_idx.map(|idx| {
        let meta = &globals[idx as usize];
        (
            idx,
            GlobalMeta {
                val_type: meta.val_type,
                mutable: meta.mutable,
                init_i32: meta.init_i32,
            },
        )
    });

    WasmExceptionInspection {
        has_exc_import_idx,
        has_exc_global,
        arg_sp_global,
        has_exc_calls,
        has_exc_global_gets,
    }
}

fn compile_source_output(source: &str) -> crate::emit::WasmCompileOutput {
    let ast = perry_parser::parse_typescript(source, "exc_flag.ts").unwrap();
    let mut module = perry_hir::lower::lower_module(&ast, "exc_flag", "exc_flag.ts").unwrap();
    perry_transform::inline_finally_into_returns(&mut module);
    perry_transform::transform_generators_without_private_frames(&mut module);
    crate::emit::compile_to_wasm_with_async(&[("exc_flag.ts".to_string(), module)])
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

fn build_runtime_harness(
    source: &str,
    before_boot: &str,
    driver: &str,
) -> (crate::emit::WasmCompileOutput, String) {
    let output = compile_source_output(source);
    let b64 = BASE64.encode(&output.wasm_bytes);
    let async_inject = if output.async_js.is_empty() {
        String::new()
    } else {
        format!("const __asyncFuncImpls = {{\n{}\n}};\n", output.async_js)
    };
    let runtime = crate::WASM_RUNTIME_JS;
    let script = format!(
        r#"
globalThis.window = globalThis;
{STUB_DOM}
{before_boot}
(async () => {{
{runtime}
{async_inject}
const WASM_B64 = "{b64}";
{driver}
}})().catch(e => {{ console.error(e); process.exitCode = 1; }});
"#
    );
    (output, script)
}

#[test]
fn wasm_exports_mutable_exception_and_arg_sp_globals_without_has_exception_calls() {
    let source = r#"
function fail(tag: string): number {
  throw new Error(tag);
}
function run(): void {
  try {
    try {
      fail("inner");
    } catch (e) {
      console.log("caught:" + (e as Error).message);
      throw new Error("outer");
    } finally {
      console.log("inner-finally");
    }
  } catch (e) {
    console.log("outer:" + (e as Error).message);
  } finally {
    console.log("outer-finally");
  }
}
run();
"#;
    let (output, script) = build_runtime_harness(
        source,
        "",
        r#"
const assert = require('node:assert/strict');
const wasmBytes = Uint8Array.from(atob(WASM_B64), c => c.charCodeAt(0));
const imports = wrapImportsForI64(buildImports());
imports.rt.has_exception = () => {
  throw new Error('Wasm must read __perry_has_exc instead of calling rt.has_exception');
};
const { instance } = await WebAssembly.instantiate(wasmBytes, imports);
wasmInstance = instance;
wasmMemory = instance.exports.memory;
assert.ok(instance.exports.__perry_has_exc instanceof WebAssembly.Global);
assert.ok(instance.exports.__perry_arg_sp instanceof WebAssembly.Global);
assert.equal(instance.exports.__perry_has_exc.value, 0);
assert.equal(instance.exports.__perry_arg_sp.value, 0x10000);
instance.exports.__perry_has_exc.value = 1;
assert.equal(instance.exports.__perry_has_exc.value, 1);
instance.exports.__perry_has_exc.value = 0;
instance.exports._start();
assert.equal(tryDepth, 0);
assert.equal(__memDispatch.has_exception(), 0);
assert.equal(instance.exports.__perry_has_exc.value, 0);
assert.equal(instance.exports.__perry_arg_sp.value, 0x10000);
// Swapping `wasmInstance` to a fresh direct instantiation must lazily rebind the flag global.
const { instance: instance2 } = await WebAssembly.instantiate(wasmBytes, imports);
wasmInstance = instance2;
wasmMemory = instance2.exports.memory;
__memDispatch.throw_value(new Error('swap-check'));
assert.equal(instance2.exports.__perry_has_exc.value, 1);
assert.equal(instance.exports.__perry_has_exc.value, 0);
__memDispatch.get_exception();
assert.equal(instance2.exports.__perry_has_exc.value, 0);
"#,
    );

    let info = inspect_wasm_exception_wiring(&output.wasm_bytes);
    assert!(
        info.has_exc_import_idx.is_some(),
        "rt.has_exception import declaration should remain present for ABI compatibility"
    );
    let (_, has_exc) = info
        .has_exc_global
        .expect("__perry_has_exc global export must be present");
    assert_eq!(has_exc.val_type, 0x7f, "__perry_has_exc must be i32");
    assert!(has_exc.mutable, "__perry_has_exc must be mutable");
    assert_eq!(has_exc.init_i32, Some(0), "__perry_has_exc must init to 0");

    let (_, arg_sp) = info
        .arg_sp_global
        .expect("__perry_arg_sp global export must be present");
    assert_eq!(arg_sp.val_type, 0x7f, "__perry_arg_sp must be i32");
    assert!(arg_sp.mutable, "__perry_arg_sp must be mutable");
    assert_eq!(
        arg_sp.init_i32,
        Some(0x10000),
        "__perry_arg_sp must init to 0x10000"
    );
    assert_eq!(
        info.has_exc_calls, 0,
        "Wasm function bodies must not call rt.has_exception"
    );
    assert!(
        info.has_exc_global_gets > 0,
        "Wasm exception guards and handlers must read __perry_has_exc via global.get"
    );

    assert_eq!(
        run_node_script(&script),
        "caught:inner\ninner-finally\nouter:outer\nouter-finally"
    );
}

#[test]
fn sync_try_catch_finally_and_nested_try_keep_flag_and_sp_clean() {
    assert_eq!(
        run_web_source_then(
            r#"
function boom(msg: string): string {
  throw new Error(msg);
}
function nestedArgUnwind(prefix: string): string {
  // Forces an open outer argument frame in an unguarded helper when `boom` throws.
  return [prefix, boom("from-arg")].join(":");
}
function testAll(): void {
  try {
    console.log(nestedArgUnwind("p"));
  } catch (e) {
    console.log("unwind:" + (e as Error).message);
  }
  try {
    try {
      throw null;
    } finally {
      console.log("null-finally");
    }
  } catch (e) {
    console.log("null:" + String(e));
  }
  try {
    try {
      boom("first");
    } finally {
      boom("override");
    }
  } catch (e) {
    console.log("override:" + (e as Error).message);
  }
  try {
    JSON.parse("{bad");
    console.log("json-unreachable");
  } catch (e) {
    console.log("json-caught:" + (e instanceof SyntaxError));
  }
}
testAll();
"#,
            r#"
const assert = require('node:assert/strict');
assert.equal(tryDepth, 0);
assert.equal(__memDispatch.has_exception(), 0);
assert.equal(wasmInstance.exports.__perry_has_exc.value, 0);
assert.equal(wasmInstance.exports.__perry_arg_sp.value, 0x10000);
"#
        ),
        "unwind:from-arg\nnull-finally\nnull:null\noverride:override\njson-caught:true"
    );
}

#[test]
fn uncaught_exception_unwinds_arg_sp_and_clears_exc_flag() {
    let source = r#"
function boom(): string {
  throw new Error("uncaught-boom");
}
function ok(): string {
  return "still-alive";
}
console.log("before", boom());
console.log(ok());
"#;
    let (_, script) = build_runtime_harness(
        source,
        "",
        r#"
const assert = require('node:assert/strict');
let caught = null;
try {
  await bootPerryWasm(WASM_B64);
} catch (e) {
  caught = e;
}
assert.ok(caught instanceof Error);
assert.equal(caught.message, "uncaught-boom");
assert.equal(tryDepth, 0);
assert.equal(__memDispatch.has_exception(), 0);
assert.equal(wasmInstance.exports.__perry_has_exc.value, 0);
assert.equal(wasmInstance.exports.__perry_arg_sp.value, 0x10000);
console.log("sp-clean-throw");
"#,
    );
    assert_eq!(run_node_script(&script), "sp-clean-throw");

    let memcall_source = r#"
console.log("prefix", decodeURIComponent("%E0%A4%A"));
"#;
    let (_, memcall_script) = build_runtime_harness(
        memcall_source,
        "",
        r#"
const assert = require('node:assert/strict');
let caught = null;
try {
  await bootPerryWasm(WASM_B64);
} catch (e) {
  caught = e;
}
assert.ok(caught instanceof URIError);
assert.equal(tryDepth, 0);
assert.equal(__memDispatch.has_exception(), 0);
assert.equal(wasmInstance.exports.__perry_has_exc.value, 0);
assert.equal(wasmInstance.exports.__perry_arg_sp.value, 0x10000);
// Direct WebAssembly.instantiate without bootPerryWasm also restores `__perry_arg_sp` on throw.
const wasmBytes = Uint8Array.from(atob(WASM_B64), c => c.charCodeAt(0));
const { instance } = await WebAssembly.instantiate(wasmBytes, wrapImportsForI64(buildImports()));
wasmInstance = instance;
wasmMemory = instance.exports.memory;
assert.throws(() => instance.exports._start(), e => e instanceof URIError);
assert.equal(instance.exports.__perry_has_exc.value, 0);
assert.equal(instance.exports.__perry_arg_sp.value, 0x10000);
console.log("sp-clean-memcall");
"#,
    );
    assert_eq!(run_node_script(&memcall_script), "sp-clean-memcall");
}

#[test]
fn wasm_js_wasm_reentrant_exceptions_isolate_inner_and_deliver_outer() {
    let source = r#"
function runReentrant(): void {
  // 1. Inner Wasm try/catch inside JS array.map callback must not leak into outer try.
  try {
    const mapped = [1, 2, 3].map((x) => {
      try {
        if (x === 2) throw new Error("inner-handled");
        return x * 10;
      } catch (e) {
        return -1;
      }
    });
    console.log("inner-isolated:" + mapped.join(","));
  } catch (e) {
    console.log("unexpected-outer-1:" + (e as Error).message);
  }

  // 2. Uncaught throw from inner Wasm callback propagates through JS back to outer catch.
  try {
    [1, 2, 3].map((x) => {
      if (x === 2) throw new Error("propagate-2");
      return x;
    });
    console.log("unreachable-2");
  } catch (e) {
    console.log("outer-caught-map:" + (e as Error).message);
  }

  // 3. JS host catches inner Wasm throw and returns normally: outer Wasm try stays clean.
  try {
    const res = (globalThis as any).__hostSafeRun(() => {
      throw new Error("caught-in-host");
    });
    console.log("host-caught:" + res);
  } catch (e) {
    console.log("unexpected-outer-3:" + (e as Error).message);
  }

  // 4. JS host lets inner Wasm throw propagate while outer has an open arg frame.
  try {
    console.log(
      "pair",
      (globalThis as any).__hostPassThrough(() => {
        throw new Error("host-passthrough");
      })
    );
  } catch (e) {
    console.log("outer-caught-host:" + (e as Error).message);
  }
}

runReentrant();
"#;
    let (_, script) = build_runtime_harness(
        source,
        r#"
globalThis.__hostSafeRun = (fn) => {
  try {
    return fn();
  } catch (e) {
    return "js:" + e.message;
  }
};
globalThis.__hostPassThrough = (fn) => fn();
"#,
        r#"
const assert = require('node:assert/strict');
await bootPerryWasm(WASM_B64);
assert.equal(tryDepth, 0);
assert.equal(__memDispatch.has_exception(), 0);
assert.equal(wasmInstance.exports.__perry_has_exc.value, 0);
assert.equal(wasmInstance.exports.__perry_arg_sp.value, 0x10000);

// External host re-entering Wasm while an outer exception is pending must preserve
// both `currentException` and `__perry_has_exc.value`.
const pending = new Error("outer-pending");
__memDispatch.try_start();
__memDispatch.throw_value(pending);
assert.equal(wasmInstance.exports.__perry_has_exc.value, 1);
const preserved = __runWasmBoundary(() => {
  assert.equal(__memDispatch.has_exception(), 0);
  assert.equal(wasmInstance.exports.__perry_has_exc.value, 0);
  return "inner-ok";
});
assert.equal(preserved, "inner-ok");
assert.equal(__memDispatch.has_exception(), 1);
assert.equal(wasmInstance.exports.__perry_has_exc.value, 1);
assert.equal(__memDispatch.get_exception(), pending);
assert.equal(wasmInstance.exports.__perry_has_exc.value, 0);
__memDispatch.try_end();
console.log("boundary-preserved");
"#,
    );
    assert_eq!(
        run_node_script(&script),
        "inner-isolated:10,-1,30\nouter-caught-map:propagate-2\nhost-caught:js:caught-in-host\nouter-caught-host:host-passthrough\nboundary-preserved"
    );
}

#[test]
fn async_function_throw_and_calling_throwing_wasm_rejects_cleanly() {
    let source = r#"
function syncBoom(tag: string): number {
  throw new Error(tag);
}
async function directThrow(): Promise<number> {
  throw new Error("async-direct");
}
async function callsThrowingWasm(): Promise<number> {
  return syncBoom("wasm-sync-boom");
}
async function catchesWasmThrow(): Promise<string> {
  try {
    syncBoom("handled-in-async");
    return "unreachable";
  } catch (e) {
    return "async-caught:" + (e as Error).message;
  }
}
async function drive(): Promise<void> {
  try {
    await directThrow();
    console.log("direct-unreachable");
  } catch (e) {
    console.log("direct-rejected:" + (e as Error).message);
  }
  // Start an async function whose synchronous prefix throws from Wasm while
  // inside a sync try: the promise must reject without leaking into the sync catch.
  let pending: Promise<number>;
  try {
    pending = callsThrowingWasm();
    console.log("sync-try-clean");
  } catch (e) {
    console.log("unexpected-sync-catch:" + (e as Error).message);
    return;
  }
  try {
    await pending;
    console.log("wasm-unreachable");
  } catch (e) {
    console.log("wasm-rejected:" + (e as Error).message);
  }
  console.log(await catchesWasmThrow());
  try {
    await Promise.resolve(1).then(() => syncBoom("then-boom"));
    console.log("then-unreachable");
  } catch (e) {
    console.log("then-rejected:" + (e as Error).message);
  }
}
(globalThis as any).__driveDone = drive();
"#;
    let (_, script) = build_runtime_harness(
        source,
        "",
        r#"
const assert = require('node:assert/strict');
await bootPerryWasm(WASM_B64);
await globalThis.__driveDone;
assert.equal(tryDepth, 0);
assert.equal(__memDispatch.has_exception(), 0);
assert.equal(wasmInstance.exports.__perry_has_exc.value, 0);
assert.equal(wasmInstance.exports.__perry_arg_sp.value, 0x10000);
"#,
    );
    assert_eq!(
        run_node_script(&script),
        "direct-rejected:async-direct\nsync-try-clean\nwasm-rejected:wasm-sync-boom\nasync-caught:handled-in-async\nthen-rejected:then-boom"
    );
}

#[test]
fn bare_export_cross_function_throw_restores_outer_frame_sp() {
    let source = r#"
function inner(): string {
  return decodeURIComponent("%E0%A4%A");
}
function outer(): void {
  console.log("prefix", inner());
}
outer();
"#;
    let (_, script) = build_runtime_harness(
        source,
        "",
        r#"
const assert = require('node:assert/strict');
const wasmBytes = Uint8Array.from(atob(WASM_B64), c => c.charCodeAt(0));
const { instance } = await WebAssembly.instantiate(wasmBytes, wrapImportsForI64(buildImports()));
wasmInstance = instance;
wasmMemory = instance.exports.memory;
assert.throws(() => instance.exports._start(), e => e instanceof URIError);
assert.equal(tryDepth, 0);
assert.equal(__memDispatch.has_exception(), 0);
assert.equal(instance.exports.__perry_has_exc.value, 0);
assert.equal(instance.exports.__perry_arg_sp.value, 0x10000);
assert.throws(() => instance.exports._start(), e => e instanceof URIError);
assert.equal(instance.exports.__perry_arg_sp.value, 0x10000);
console.log("bare-cross-fn-clean");
"#,
    );
    assert_eq!(run_node_script(&script), "bare-cross-fn-clean");
}

#[test]
fn reentrant_host_catches_bare_export_cross_function_throw_and_returns_to_wasm() {
    let source = r#"
function innerFail(): string {
  return decodeURIComponent("%E0%A4%A");
}
function outerFail(): string {
  return ["lead", innerFail()].join(":");
}
function callHostUnguarded(): string {
  return (globalThis as any).hostCatchBare("tag", "val");
}
function callHostGuarded(): string {
  try {
    return (globalThis as any).hostCatchBare("tag", "val");
  } catch (e) {
    return "outer-caught:" + (e as Error).name;
  }
}
function runAll(): void {
  (globalThis as any).registerFail({ fn: () => outerFail() });
  if ((globalThis as any).shouldRun) {
    console.log("unguarded:" + callHostUnguarded());
    console.log("guarded:" + callHostGuarded());
  }
}
runAll();
"#;
    let (_, script) = build_runtime_harness(
        source,
        "globalThis.shouldRun = false; globalThis.registerFail = (box) => { globalThis.__failClosure = box.fn; };",
        r#"
const assert = require('node:assert/strict');
await bootPerryWasm(WASM_B64);
assert.equal(typeof globalThis.__failClosure.funcIdx, 'number');
const bareOuterFail = wasmInstance.exports.__indirect_function_table.get(globalThis.__failClosure.funcIdx | 0);
globalThis.hostCatchBare = (a, b) => {
  const spBefore = wasmInstance.exports.__perry_arg_sp.value;
  let saw = "none";
  try {
    bareOuterFail();
  } catch (e) {
    saw = e.name;
  }
  const spAfter = wasmInstance.exports.__perry_arg_sp.value;
  return `${a}:${b}:${saw}:${spAfter === spBefore}`;
};
globalThis.shouldRun = true;
wasmInstance.exports._start();
assert.equal(tryDepth, 0);
assert.equal(__memDispatch.has_exception(), 0);
assert.equal(wasmInstance.exports.__perry_has_exc.value, 0);
assert.equal(wasmInstance.exports.__perry_arg_sp.value, 0x10000);
assert.equal(wasmInstance.exports.__perry_wasm_depth.value, 0);
"#,
    );
    assert_eq!(
        run_node_script(&script),
        "unguarded:tag:val:URIError:true\nguarded:tag:val:URIError:true"
    );
}

#[test]
fn ffi_and_async_reentry_and_throwing_ffi_keep_wasm_depth_clean() {
    let source = r#"
declare function ffi_reenter(): string;
declare function ffi_reenter_raw(): number;
declare function ffi_throw(): void;

function innerFail(): string {
  return decodeURIComponent("%E0%A4%A");
}
function outerFail(): string {
  return ["lead", innerFail()].join(":");
}
function midReenter(): string {
  return ffi_reenter() + "|" + String(ffi_reenter_raw());
}
function midThrow(): void {
  ffi_throw();
}
async function asyncSyncPrefixReenter(): Promise<string> {
  return (globalThis as any).invokeBareAndCatch();
}
function midAsyncReenter(): Promise<string> {
  return asyncSyncPrefixReenter();
}
function init(): void {
  const g: any = globalThis;
  g.__boxes = {
    fail: () => outerFail(),
    reenter: () => midReenter(),
    throwFfi: () => midThrow(),
    asyncReenter: () => midAsyncReenter(),
  };
  if (g.__throwOnBoot) {
    console.log("lead", midThrow());
  }
}
init();
"#;
    let (_, script) = build_runtime_harness(
        source,
        r#"
globalThis.__throwOnBoot = false;
"#,
        r#"
const assert = require('node:assert/strict');
let bareFail = null;
globalThis.invokeBareAndCatch = () => {
  const spBefore = wasmInstance.exports.__perry_arg_sp.value;
  const depthInside = wasmInstance.exports.__perry_wasm_depth.value;
  let saw = "none";
  try {
    bareFail();
  } catch (e) {
    saw = e.name;
  }
  const spAfter = wasmInstance.exports.__perry_arg_sp.value;
  return `${depthInside}:${saw}:${spAfter === spBefore}`;
};
const rawReenter = () => {
  const info = globalThis.invokeBareAndCatch();
  globalThis.__rawInfo = info;
  return __jsValueToBits(7);
};
rawReenter.__rawBigint = true;
const ffi = {
  ffi_reenter: () => globalThis.invokeBareAndCatch(),
  ffi_reenter_raw: rawReenter,
  ffi_throw: () => {
    if (globalThis.__throwOnBoot) {
      globalThis.__bootThrowSp = wasmInstance.exports.__perry_arg_sp.value;
    }
    throw new RangeError("ffi-boom");
  },
};

await bootPerryWasm(WASM_B64, ffi);
bareFail = wasmInstance.exports.__indirect_function_table.get(globalThis.__boxes.fail.funcIdx | 0);
const reenterFn = wasmInstance.exports.__indirect_function_table.get(globalThis.__boxes.reenter.funcIdx | 0);
const throwFn = wasmInstance.exports.__indirect_function_table.get(globalThis.__boxes.throwFfi.funcIdx | 0);
const asyncReenterFn = wasmInstance.exports.__indirect_function_table.get(globalThis.__boxes.asyncReenter.funcIdx | 0);

// 1. Normal + __rawBigint FFI calls from nested Wasm reset depth to 0 so bare export throws into host catch.
const ffiOut = __bitsToJsValue(__invokeWasmCallback(reenterFn));
assert.equal(ffiOut, "0:URIError:true|7");
assert.equal(globalThis.__rawInfo, "0:URIError:true");
assert.equal(wasmInstance.exports.__perry_wasm_depth.value, 0);
assert.equal(wasmInstance.exports.__perry_has_exc.value, 0);
assert.equal(wasmInstance.exports.__perry_arg_sp.value, 0x10000);

// 2. Async import synchronous prefix from nested Wasm resets depth to 0 as well.
const asyncPromise = __bitsToJsValue(__invokeWasmCallback(asyncReenterFn));
assert.equal(await asyncPromise, "0:URIError:true");
assert.equal(wasmInstance.exports.__perry_wasm_depth.value, 0);

// 3. Direct FFI throw when savedDepth === 0 restores depth back to 0 in __runWasmBoundary.
assert.throws(() => __invokeWasmCallback(throwFn), e => e instanceof RangeError && e.message === "ffi-boom");
assert.equal(wasmInstance.exports.__perry_wasm_depth.value, 0);
assert.equal(wasmInstance.exports.__perry_has_exc.value, 0);
assert.throws(() => bareFail(), e => e instanceof URIError);
assert.equal(wasmInstance.exports.__perry_arg_sp.value, 0x10000);

// 4. Direct FFI throw through mem_call when savedDepth === 0 also restores depth to 0.
const closureCallId = stringTable.indexOf("closure_call_0");
assert.ok(closureCallId >= 0);
const u64 = new BigUint64Array(wasmMemory.buffer, 0x10000, 1);
u64[0] = __jsValueToBits(globalThis.__boxes.throwFfi);
buildImports().rt.mem_call(closureCallId, 1, 0x10000);
assert.equal(wasmInstance.exports.__perry_wasm_depth.value, 0);
const captured = __memDispatch.get_exception();
assert.ok(captured instanceof RangeError && captured.message === "ffi-boom");
assert.throws(() => bareFail(), e => e instanceof URIError);

// 5. Direct FFI throw during bootPerryWasm restores depth to 0 and SP to 0x10000.
globalThis.__throwOnBoot = true;
globalThis.__bootThrowSp = 0;
await assert.rejects(() => bootPerryWasm(WASM_B64, ffi), e => e instanceof RangeError && e.message === "ffi-boom");
assert.ok(globalThis.__bootThrowSp > 0x10000);
assert.equal(wasmInstance.exports.__perry_wasm_depth.value, 0);
assert.equal(wasmInstance.exports.__perry_arg_sp.value, 0x10000);
const bareFail2 = wasmInstance.exports.__indirect_function_table.get(globalThis.__boxes.fail.funcIdx | 0);
assert.throws(() => bareFail2(), e => e instanceof URIError);
console.log("ffi-async-depth-clean");
"#,
    );
    assert_eq!(run_node_script(&script), "ffi-async-depth-clean");
}
