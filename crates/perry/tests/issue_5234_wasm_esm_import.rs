//! End-to-end regression test for #5234: a static `.wasm` ESM import is
//! embedded and instantiated during module initialization, and its exports are
//! available through namespace, named, and default import forms.

use std::path::PathBuf;
use std::process::Command;
use std::sync::Once;

fn perry_bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_perry"))
}

fn workspace_root() -> PathBuf {
    // Not canonicalized: on Windows that gives a `\\?\` path, which `cl.exe` cannot open.
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .expect("workspace root")
        .to_path_buf()
}

/// Dedicated target dir for this suite's runtime and wasm host archives
/// (`libperry_wasm_host.a` is linked for every WebAssembly program, and perry
/// does not build it while compiling one), kept apart from the shared
/// `target/debug` other suites link (#8547).
fn wasm_host_target_dir() -> PathBuf {
    std::env::var_os("CARGO_TARGET_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| workspace_root().join("target"))
        .join("perry-wasm-host-test")
}

fn target_debug_dir() -> PathBuf {
    wasm_host_target_dir().join("debug")
}

fn ensure_runtime_archives() {
    static BUILD_RUNTIME: Once = Once::new();
    BUILD_RUNTIME.call_once(|| {
        let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
        let runtime_build = Command::new(&cargo)
            .current_dir(workspace_root())
            .env("CARGO_TARGET_DIR", wasm_host_target_dir())
            .arg("build")
            .arg("--profile=dev")
            .arg("-p")
            .arg("perry-runtime-static")
            .arg("-p")
            .arg("perry-wasm-host")
            .output()
            .expect("build the static runtime and wasm host archives");
        assert!(
            runtime_build.status.success(),
            "static runtime build failed\nstdout:\n{}\nstderr:\n{}",
            String::from_utf8_lossy(&runtime_build.stdout),
            String::from_utf8_lossy(&runtime_build.stderr)
        );
        // The GC effects sidecar beside the archives just built: perry reads it
        // before codegen and refuses archives without one in the workspace.
        assert!(
            std::process::Command::new("bash")
                .arg(concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/../../scripts/gc_call_effects/sidecars.sh"
                ))
                .args(["--cargo-profile", "debug"])
                .env("CARGO_TARGET_DIR", wasm_host_target_dir())
                .status()
                .is_ok_and(|status| status.success()),
            "scripts/gc_call_effects/sidecars.sh failed"
        );
    });
}

fn runtime_dir() -> PathBuf {
    ensure_runtime_archives();
    target_debug_dir()
}

const ADD_WASM_BASE64: &str = "AGFzbQEAAAABBwFgAn9/AX8DAgEABwcBA2FkZAAACgkBBwAgACABags=";

/// `(module
///    (import "./glue" "inc" (func $inc (param i32) (result i32)))
///    (func (export "call") (param i32) (result i32)
///      local.get 0
///      call $inc))`
const IMPORTED_WASM: &[u8] = &[
    0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00, 0x01, 0x06, 0x01, 0x60, 0x01, 0x7f, 0x01, 0x7f,
    0x02, 0x0e, 0x01, 0x06, 0x2e, 0x2f, 0x67, 0x6c, 0x75, 0x65, 0x03, 0x69, 0x6e, 0x63, 0x00, 0x00,
    0x03, 0x02, 0x01, 0x00, 0x07, 0x08, 0x01, 0x04, 0x63, 0x61, 0x6c, 0x6c, 0x00, 0x01, 0x0a, 0x08,
    0x01, 0x06, 0x00, 0x20, 0x00, 0x10, 0x00, 0x0b,
];

/// `(module (memory (export "memory") 1))`
const MEMORY_WASM: &[u8] = &[
    0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00, 0x05, 0x03, 0x01, 0x00, 0x01, 0x07, 0x0a, 0x01,
    0x06, 0x6d, 0x65, 0x6d, 0x6f, 0x72, 0x79, 0x02, 0x00,
];

/// A module with live memory reads/writes and a wasm-bindgen-style
/// multi-value result `(i32, f64)`.
const LIVE_MEMORY_MULTI_WASM: &[u8] = &[
    0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00, 0x01, 0x0f, 0x03, 0x60, 0x00, 0x01, 0x7f, 0x60,
    0x01, 0x7f, 0x00, 0x60, 0x01, 0x7c, 0x02, 0x7f, 0x7c, 0x03, 0x04, 0x03, 0x00, 0x01, 0x02, 0x05,
    0x03, 0x01, 0x00, 0x01, 0x07, 0x20, 0x04, 0x06, 0x6d, 0x65, 0x6d, 0x6f, 0x72, 0x79, 0x02, 0x00,
    0x04, 0x6c, 0x6f, 0x61, 0x64, 0x00, 0x00, 0x05, 0x73, 0x74, 0x6f, 0x72, 0x65, 0x00, 0x01, 0x04,
    0x70, 0x61, 0x69, 0x72, 0x00, 0x02, 0x0a, 0x1a, 0x03, 0x07, 0x00, 0x41, 0x00, 0x2d, 0x00, 0x00,
    0x0b, 0x09, 0x00, 0x41, 0x00, 0x20, 0x00, 0x3a, 0x00, 0x00, 0x0b, 0x06, 0x00, 0x41, 0x07, 0x20,
    0x00, 0x0b,
];

/// A module with an exported memory it grows from inside wasm, plus byte
/// load/store helpers at a caller-chosen offset:
///
/// ```wat
/// (module
///   (memory (export "memory") 1)
///   (func (export "load")  (param i32) (result i32) local.get 0 i32.load8_u)
///   (func (export "store") (param i32 i32) local.get 0 local.get 1 i32.store8)
///   (func (export "grow")  (param i32) (result i32) local.get 0 memory.grow))
/// ```
const GROW_MEMORY_WASM: &[u8] = &[
    0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00, 0x01, 0x0b, 0x02, 0x60, 0x01, 0x7f, 0x01, 0x7f,
    0x60, 0x02, 0x7f, 0x7f, 0x00, 0x03, 0x04, 0x03, 0x00, 0x01, 0x00, 0x05, 0x03, 0x01, 0x00, 0x01,
    0x07, 0x20, 0x04, 0x06, 0x6d, 0x65, 0x6d, 0x6f, 0x72, 0x79, 0x02, 0x00, 0x04, 0x6c, 0x6f, 0x61,
    0x64, 0x00, 0x00, 0x05, 0x73, 0x74, 0x6f, 0x72, 0x65, 0x00, 0x01, 0x04, 0x67, 0x72, 0x6f, 0x77,
    0x00, 0x02, 0x0a, 0x1a, 0x03, 0x07, 0x00, 0x20, 0x00, 0x2d, 0x00, 0x00, 0x0b, 0x09, 0x00, 0x20,
    0x00, 0x20, 0x01, 0x3a, 0x00, 0x00, 0x0b, 0x06, 0x00, 0x20, 0x00, 0x40, 0x00, 0x0b,
];

/// Grows the memory and THEN calls a JS import, so the import runs with the
/// previously published buffer already freed — the boundary
/// `rebind_active_wasm_memories` exists for:
///
/// ```wat
/// (module
///   (import "./grow-glue" "peek" (func $peek (param i32) (result i32)))
///   (memory (export "memory") 1)
///   (func (export "store") (param i32 i32) local.get 0 local.get 1 i32.store8)
///   (func (export "load")  (param i32) (result i32) local.get 0 i32.load8_u)
///   (func (export "growThenPeek") (param i32) (result i32)
///     i32.const 1 memory.grow drop
///     local.get 0 call $peek))
/// ```
const GROW_THEN_IMPORT_WASM: &[u8] = &[
    0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00, 0x01, 0x0b, 0x02, 0x60, 0x01, 0x7f, 0x01, 0x7f,
    0x60, 0x02, 0x7f, 0x7f, 0x00, 0x02, 0x14, 0x01, 0x0b, 0x2e, 0x2f, 0x67, 0x72, 0x6f, 0x77, 0x2d,
    0x67, 0x6c, 0x75, 0x65, 0x04, 0x70, 0x65, 0x65, 0x6b, 0x00, 0x00, 0x03, 0x04, 0x03, 0x01, 0x00,
    0x00, 0x05, 0x03, 0x01, 0x00, 0x01, 0x07, 0x28, 0x04, 0x06, 0x6d, 0x65, 0x6d, 0x6f, 0x72, 0x79,
    0x02, 0x00, 0x05, 0x73, 0x74, 0x6f, 0x72, 0x65, 0x00, 0x01, 0x04, 0x6c, 0x6f, 0x61, 0x64, 0x00,
    0x02, 0x0c, 0x67, 0x72, 0x6f, 0x77, 0x54, 0x68, 0x65, 0x6e, 0x50, 0x65, 0x65, 0x6b, 0x00, 0x03,
    0x0a, 0x1f, 0x03, 0x09, 0x00, 0x20, 0x00, 0x20, 0x01, 0x3a, 0x00, 0x00, 0x0b, 0x07, 0x00, 0x20,
    0x00, 0x2d, 0x00, 0x00, 0x0b, 0x0b, 0x00, 0x41, 0x01, 0x40, 0x00, 0x1a, 0x20, 0x00, 0x10, 0x00,
    0x0b,
];

/// `(module (table (export "refs") 2 externref))`
const EXTERNREF_TABLE_WASM: &[u8] = &[
    0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00, 0x04, 0x04, 0x01, 0x6f, 0x00, 0x02, 0x07, 0x08,
    0x01, 0x04, 0x72, 0x65, 0x66, 0x73, 0x01, 0x00,
];

/// A wasm-bindgen-style cycle: the exported function calls JS glue which
/// mutates the module's exported externref table while Wasm is on the stack.
const EXTERNREF_TABLE_CYCLE_WASM: &[u8] = &[
    0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00, 0x01, 0x04, 0x01, 0x60, 0x00, 0x00, 0x02, 0x15,
    0x01, 0x0c, 0x2e, 0x2f, 0x74, 0x61, 0x62, 0x6c, 0x65, 0x2d, 0x67, 0x6c, 0x75, 0x65, 0x04, 0x69,
    0x6e, 0x69, 0x74, 0x00, 0x00, 0x03, 0x02, 0x01, 0x00, 0x04, 0x04, 0x01, 0x6f, 0x00, 0x02, 0x07,
    0x10, 0x02, 0x04, 0x72, 0x65, 0x66, 0x73, 0x01, 0x00, 0x05, 0x73, 0x74, 0x61, 0x72, 0x74, 0x00,
    0x01, 0x0a, 0x06, 0x01, 0x04, 0x00, 0x10, 0x00, 0x0b,
];

/// Main module for #10102's Emscripten-style shared-resource graph. Its
/// memory, funcref table, mutable global and function are all imported by
/// `SHARED_SIDE_WASM` through a Proxy-backed namespace.
const SHARED_MAIN_WASM: &[u8] = &[
    0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00, 0x01, 0x06, 0x01, 0x60, 0x01, 0x7f, 0x01, 0x7f,
    0x03, 0x02, 0x01, 0x00, 0x04, 0x05, 0x01, 0x70, 0x01, 0x02, 0x0a, 0x05, 0x03, 0x01, 0x00, 0x01,
    0x06, 0x06, 0x01, 0x7f, 0x01, 0x41, 0x07, 0x0b, 0x07, 0x1f, 0x04, 0x06, 0x6d, 0x65, 0x6d, 0x6f,
    0x72, 0x79, 0x02, 0x00, 0x05, 0x74, 0x61, 0x62, 0x6c, 0x65, 0x01, 0x00, 0x04, 0x62, 0x61, 0x73,
    0x65, 0x03, 0x00, 0x03, 0x69, 0x6e, 0x63, 0x00, 0x00, 0x0a, 0x09, 0x01, 0x07, 0x00, 0x20, 0x00,
    0x41, 0x01, 0x6a, 0x0b,
];

const SHARED_SIDE_WASM: &[u8] = &[
    0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00, 0x01, 0x12, 0x04, 0x60, 0x01, 0x7f, 0x01, 0x7f,
    0x60, 0x00, 0x01, 0x7f, 0x60, 0x00, 0x00, 0x60, 0x02, 0x7f, 0x7f, 0x00, 0x02, 0x34, 0x04, 0x03,
    0x65, 0x6e, 0x76, 0x06, 0x6d, 0x65, 0x6d, 0x6f, 0x72, 0x79, 0x02, 0x00, 0x01, 0x03, 0x65, 0x6e,
    0x76, 0x05, 0x74, 0x61, 0x62, 0x6c, 0x65, 0x01, 0x70, 0x01, 0x02, 0x0a, 0x03, 0x65, 0x6e, 0x76,
    0x04, 0x62, 0x61, 0x73, 0x65, 0x03, 0x7f, 0x01, 0x03, 0x65, 0x6e, 0x76, 0x03, 0x69, 0x6e, 0x63,
    0x00, 0x00, 0x03, 0x06, 0x05, 0x01, 0x02, 0x00, 0x03, 0x00, 0x07, 0x30, 0x05, 0x08, 0x72, 0x65,
    0x61, 0x64, 0x42, 0x61, 0x73, 0x65, 0x00, 0x01, 0x08, 0x62, 0x75, 0x6d, 0x70, 0x42, 0x61, 0x73,
    0x65, 0x00, 0x02, 0x07, 0x63, 0x61, 0x6c, 0x6c, 0x49, 0x6e, 0x63, 0x00, 0x03, 0x05, 0x73, 0x74,
    0x6f, 0x72, 0x65, 0x00, 0x04, 0x04, 0x6c, 0x6f, 0x61, 0x64, 0x00, 0x05, 0x0a, 0x29, 0x05, 0x04,
    0x00, 0x23, 0x00, 0x0b, 0x09, 0x00, 0x23, 0x00, 0x41, 0x01, 0x6a, 0x24, 0x00, 0x0b, 0x06, 0x00,
    0x20, 0x00, 0x10, 0x00, 0x0b, 0x09, 0x00, 0x20, 0x00, 0x20, 0x01, 0x3a, 0x00, 0x00, 0x0b, 0x07,
    0x00, 0x20, 0x00, 0x2d, 0x00, 0x00, 0x0b,
];

/// Tree-sitter query exports use more than four parameters. Keep the wasm
/// wrapper aligned with Perry's existing dynamic closure ABI (0..=16 args).
const SUM11_WASM: &[u8] = &[
    0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00, 0x01, 0x10, 0x01, 0x60, 0x0b, 0x7f, 0x7f, 0x7f,
    0x7f, 0x7f, 0x7f, 0x7f, 0x7f, 0x7f, 0x7f, 0x7f, 0x01, 0x7f, 0x03, 0x02, 0x01, 0x00, 0x07, 0x09,
    0x01, 0x05, 0x73, 0x75, 0x6d, 0x31, 0x31, 0x00, 0x00, 0x0a, 0x24, 0x01, 0x22, 0x00, 0x20, 0x00,
    0x20, 0x01, 0x6a, 0x20, 0x02, 0x6a, 0x20, 0x03, 0x6a, 0x20, 0x04, 0x6a, 0x20, 0x05, 0x6a, 0x20,
    0x06, 0x6a, 0x20, 0x07, 0x6a, 0x20, 0x08, 0x6a, 0x20, 0x09, 0x6a, 0x20, 0x0a, 0x6a, 0x0b,
];

const MAIN_FIXTURE: &str = r#"
import wasmDefault, { add } from "./add.wasm";
import * as wasmNamespace from "./add.wasm";
import { call as importedCall } from "./imported.wasm";
import { throughGlue } from "./glue";
import memoryDefault, { memory } from "./memory.wasm";
import liveDefault, { load, store, pair, memory as liveMemory } from "./live-memory.wasm";
import { refs } from "./externref-table.wasm";
import {
    grow,
    load as growLoad,
    store as growStore,
    memory as growMemory,
} from "./grow-memory.wasm";
import { growThenPeek, load as peekLoad, store as peekStore } from "./grow-then-import.wasm";
import { runTableCycle } from "./table-glue";
import addWasmPath from "./file-add.wasm" with { type: "file" };
import importedWasmPath from "./file-imported.wasm" with { type: "file" };
import sharedMainPath from "./shared-main.wasm" with { type: "file" };
import sharedSidePath from "./shared-side.wasm" with { type: "file" };
import sum11Path from "./sum11.wasm" with { type: "file" };
import { readFileSync } from "node:fs";

console.log("namespace=" + wasmNamespace.add(2, 3));
console.log("named=" + add(7, 8));
console.log("default=" + wasmDefault.add(20, 22));
console.log("imported=" + importedCall(41));
console.log("circular=" + throughGlue(8));
console.log("memory=" + memory.buffer.byteLength);
console.log("defaultMemory=" + memoryDefault.memory.buffer.byteLength);

// wasm-bindgen writes arguments through memory.buffer before calling an
// export, then reads returned bytes after the call. Both directions must stay
// coherent with the host engine, and multi-value returns must remain arrays.
new Uint8Array(liveMemory.buffer)[0] = 42;
console.log("liveLoad=" + load());
store(99);
console.log("liveStore=" + new Uint8Array(liveDefault.memory.buffer)[0]);
const pairResult = pair(3);
console.log("multi=" + pairResult[0] + ":" + pairResult[1]);
const oldTableLength = refs.grow(3);
refs.set(4, true);
console.log("table=" + oldTableLength + ":" + refs.length + ":" + refs.get(4));
console.log("tableCycle=" + runTableCycle());

// #8508: wasm-bindgen's Node loader compiles file-backed bytes first, then
// synchronously constructs an Instance with its glue imports object.
const fileModule = new WebAssembly.Module(readFileSync(addWasmPath));
const fileInstance = new WebAssembly.Instance(fileModule);
console.log("fileInstance=" + fileInstance.exports.add(9, 12));
WebAssembly.instantiate(fileModule).then((instance) => {
    console.log("moduleThen=" + instance.exports.add(10, 11));
});

const importedModule = new WebAssembly.Module(readFileSync(importedWasmPath));
const importedInstance = new WebAssembly.Instance(importedModule, {
    "./glue": { inc: (value: number) => value + 1 },
});
console.log("fileImported=" + importedInstance.exports.call(20));
console.log("instanceLength=" + WebAssembly.Instance.length);

// #10102: Emscripten side modules import the main module's live externals via
// a Proxy. These must remain the exact same wasmi memory/table/global/function,
// not JS snapshots or placeholder resources from a second store.
const sharedMain = new WebAssembly.Instance(
    new WebAssembly.Module(readFileSync(sharedMainPath)),
);
const sharedEnv = new Proxy({}, {
    get(_target: object, name: string) {
        return sharedMain.exports[name];
    },
});
const sharedSide = new WebAssembly.Instance(
    new WebAssembly.Module(readFileSync(sharedSidePath)),
    { env: sharedEnv },
);
console.log("sharedGlobal=" + sharedSide.exports.readBase());
sharedSide.exports.bumpBase();
console.log("sharedGlobalAfter=" + sharedMain.exports.base.value);
console.log("sharedFunction=" + sharedSide.exports.callInc(41));
sharedSide.exports.store(3, 99);
console.log("sharedMemory=" + new Uint8Array(sharedMain.exports.memory.buffer)[3]);
console.log("sharedTable=" + sharedMain.exports.table.length);
WebAssembly.instantiate(readFileSync(sharedSidePath), { env: sharedEnv }).then(({ instance }) => {
    console.log("sharedThen=" + instance.exports.callInc(8));
});
const sum11 = new WebAssembly.Instance(new WebAssembly.Module(readFileSync(sum11Path)));
console.log("sum11=" + sum11.exports.sum11(1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11));

// Emscripten creates its table in JS and stores wasm-wrapped callbacks in it.
const jsTable = new WebAssembly.Table({ initial: 2, maximum: 4, element: "anyfunc" });
jsTable.set(0, fileInstance.exports.add);
console.log("tableFunction=" + jsTable.get(0)(18, 24));
console.log("tableGrow=" + jsTable.grow(1) + ":" + jsTable.length);

const jsGlobal = new WebAssembly.Global({ value: "i32", mutable: true }, 7);
jsGlobal.value = 9;
console.log("globalCtor=" + jsGlobal.value);
const jsMemory = new WebAssembly.Memory({ initial: 1, maximum: 2 });
new Uint8Array(jsMemory.buffer)[0] = 17;
console.log("memoryCtor=" + jsMemory.buffer.byteLength + ":" + new Uint8Array(jsMemory.buffer)[0]);
try {
    jsMemory.grow(2);
} catch (error) {
    console.log("memoryMaximum=" + error.name);
}

// #9611: `memory.buffer` exposes the engine's linear memory itself rather than
// a copy synchronised around each call, so a view built BEFORE a call observes
// what that call wrote, and a write through that view is what the next call
// reads. This is the views-observability contract the zero-copy binding must
// not break.
const liveView = new Uint8Array(liveMemory.buffer);
liveView[0] = 21;
console.log("viewToWasm=" + load());
store(77);
console.log("wasmToView=" + liveView[0]);

// A `memory.grow` executed inside wasm reallocates the engine's linear memory.
// The buffer that was published before the grow is detached, exactly as node
// does, and `memory.buffer` is a fresh view over the grown span whose earlier
// bytes survived.
growStore(5, 65);
const beforeGrow = growMemory.buffer;
console.log("growOldPages=" + grow(1));
console.log("growByteLength=" + growMemory.buffer.byteLength);
console.log("growDetached=" + beforeGrow.byteLength);
console.log("growKept=" + growLoad(5));
new Uint8Array(growMemory.buffer)[70000] = 3;
console.log("growTail=" + growLoad(70000));

// The other boundary: wasm grows the memory and THEN calls a JS import, so the
// import handler runs inside the call with the previously published buffer
// already freed. The handler reads and writes `memory.buffer`, which must have
// been re-pointed at the grown span rather than left on the freed one.
peekStore(5, 65);
console.log("peekLength=" + growThenPeek(70000));
console.log("peekWrote=" + peekLoad(70000));
console.log("peekKept=" + peekLoad(5));
"#;

const GLUE_FIXTURE: &str = r#"
import { call } from "./imported.wasm";

export function inc(value: number): number {
    return value + 1;
}

export function throughGlue(value: number): number {
    return call(value);
}
"#;

const GROW_GLUE_FIXTURE: &str = r#"
import { memory } from "./grow-then-import.wasm";

// Called from inside a wasm function that grew the memory one instruction
// earlier. Reading `memory.buffer` here is what a wasm-bindgen glue import
// does; it must see the grown span, not the allocation the grow freed.
export function peek(offset: number): number {
    const view = new Uint8Array(memory.buffer);
    if (offset >= view.length) {
        return -1;
    }
    view[offset] = 42;
    return view.length;
}
"#;

const TABLE_GLUE_FIXTURE: &str = r#"
import { refs, start } from "./externref-table-cycle.wasm";

export function init(): void {
    refs.grow(2);
    refs.set(3, true);
}

export function runTableCycle(): string {
    start();
    return refs.length + ":" + refs.get(3);
}
"#;

fn write_fixture(root: &std::path::Path) {
    use perry_codec::base64::Engine;
    let bytes = perry_codec::base64::engine::general_purpose::STANDARD
        .decode(ADD_WASM_BASE64)
        .expect("decode add.wasm");
    assert_eq!(bytes.len(), 41);
    std::fs::write(root.join("add.wasm"), &bytes).expect("write add.wasm");
    std::fs::write(root.join("imported.wasm"), IMPORTED_WASM).expect("write imported.wasm");
    std::fs::write(root.join("file-add.wasm"), bytes).expect("write file add.wasm");
    std::fs::write(root.join("file-imported.wasm"), IMPORTED_WASM)
        .expect("write file imported.wasm");
    std::fs::write(root.join("memory.wasm"), MEMORY_WASM).expect("write memory.wasm");
    std::fs::write(root.join("live-memory.wasm"), LIVE_MEMORY_MULTI_WASM)
        .expect("write live memory wasm");
    std::fs::write(root.join("grow-memory.wasm"), GROW_MEMORY_WASM)
        .expect("write grow memory wasm");
    std::fs::write(root.join("grow-then-import.wasm"), GROW_THEN_IMPORT_WASM)
        .expect("write grow-then-import wasm");
    std::fs::write(root.join("grow-glue.ts"), GROW_GLUE_FIXTURE).expect("write grow glue ts");
    std::fs::write(root.join("externref-table.wasm"), EXTERNREF_TABLE_WASM)
        .expect("write externref table wasm");
    std::fs::write(
        root.join("externref-table-cycle.wasm"),
        EXTERNREF_TABLE_CYCLE_WASM,
    )
    .expect("write externref table cycle wasm");
    std::fs::write(root.join("shared-main.wasm"), SHARED_MAIN_WASM)
        .expect("write shared main wasm");
    std::fs::write(root.join("shared-side.wasm"), SHARED_SIDE_WASM)
        .expect("write shared side wasm");
    std::fs::write(root.join("sum11.wasm"), SUM11_WASM).expect("write sum11 wasm");
    std::fs::write(root.join("glue.ts"), GLUE_FIXTURE).expect("write glue.ts");
    std::fs::write(root.join("table-glue.ts"), TABLE_GLUE_FIXTURE).expect("write table glue ts");
    std::fs::write(root.join("main.ts"), MAIN_FIXTURE).expect("write main.ts");
}

#[test]
fn wasm_esm_import_instantiates_and_exposes_exports() {
    let dir = tempfile::tempdir().expect("tempdir");
    write_fixture(dir.path());
    let output_path = dir.path().join("main_bin");

    let compile = Command::new(perry_bin())
        .current_dir(dir.path())
        .arg("compile")
        .arg(dir.path().join("main.ts"))
        .arg("-o")
        .arg(&output_path)
        .arg("--no-cache")
        .arg("--strict-dynamic-import")
        .env("PERRY_NO_AUTO_OPTIMIZE", "1")
        .env("PERRY_RUNTIME_DIR", runtime_dir())
        .env("PERRY_WORKSPACE_ROOT", workspace_root())
        .output()
        .expect("compile wasm ESM fixture");
    assert!(
        compile.status.success(),
        "compile failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&compile.stdout),
        String::from_utf8_lossy(&compile.stderr)
    );
    let stderr = String::from_utf8_lossy(&compile.stderr);
    assert!(
        !stderr.contains("ahead-of-time-unsupported site")
            && !stderr.contains("full .wasm ESM instantiation is tracked"),
        "a real wasm import must not be reported as deferred:\n{stderr}"
    );

    let run = Command::new(&output_path)
        .output()
        .expect("run wasm ESM fixture");
    assert!(
        run.status.success(),
        "binary failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&run.stdout),
        String::from_utf8_lossy(&run.stderr)
    );
    let stdout = String::from_utf8_lossy(&run.stdout);
    assert!(stdout.contains("namespace=5"), "stdout:\n{stdout}");
    assert!(stdout.contains("named=15"), "stdout:\n{stdout}");
    assert!(stdout.contains("default=42"), "stdout:\n{stdout}");
    assert!(stdout.contains("imported=42"), "stdout:\n{stdout}");
    assert!(stdout.contains("circular=9"), "stdout:\n{stdout}");
    assert!(stdout.contains("memory=65536"), "stdout:\n{stdout}");
    assert!(stdout.contains("defaultMemory=65536"), "stdout:\n{stdout}");
    assert!(stdout.contains("liveLoad=42"), "stdout:\n{stdout}");
    assert!(stdout.contains("liveStore=99"), "stdout:\n{stdout}");
    assert!(stdout.contains("multi=7:3"), "stdout:\n{stdout}");
    assert!(stdout.contains("table=2:5:true"), "stdout:\n{stdout}");
    assert!(stdout.contains("tableCycle=4:true"), "stdout:\n{stdout}");
    assert!(stdout.contains("fileInstance=21"), "stdout:\n{stdout}");
    assert!(stdout.contains("moduleThen=21"), "stdout:\n{stdout}");
    assert!(stdout.contains("fileImported=21"), "stdout:\n{stdout}");
    assert!(stdout.contains("instanceLength=1"), "stdout:\n{stdout}");
    assert!(stdout.contains("sharedGlobal=7"), "stdout:\n{stdout}");
    assert!(stdout.contains("sharedGlobalAfter=8"), "stdout:\n{stdout}");
    assert!(stdout.contains("sharedFunction=42"), "stdout:\n{stdout}");
    assert!(stdout.contains("sharedMemory=99"), "stdout:\n{stdout}");
    assert!(stdout.contains("sharedTable=2"), "stdout:\n{stdout}");
    assert!(stdout.contains("sharedThen=9"), "stdout:\n{stdout}");
    assert!(stdout.contains("sum11=66"), "stdout:\n{stdout}");
    assert!(stdout.contains("tableFunction=42"), "stdout:\n{stdout}");
    assert!(stdout.contains("tableGrow=2:3"), "stdout:\n{stdout}");
    assert!(stdout.contains("globalCtor=9"), "stdout:\n{stdout}");
    assert!(stdout.contains("memoryCtor=65536:17"), "stdout:\n{stdout}");
    assert!(
        stdout.contains("memoryMaximum=RangeError"),
        "stdout:\n{stdout}"
    );
    // #9611 — zero-copy linear memory.
    assert!(stdout.contains("viewToWasm=21"), "stdout:\n{stdout}");
    assert!(stdout.contains("wasmToView=77"), "stdout:\n{stdout}");
    assert!(stdout.contains("growOldPages=1"), "stdout:\n{stdout}");
    assert!(
        stdout.contains("growByteLength=131072"),
        "stdout:\n{stdout}"
    );
    assert!(stdout.contains("growDetached=0"), "stdout:\n{stdout}");
    assert!(stdout.contains("growKept=65"), "stdout:\n{stdout}");
    assert!(stdout.contains("growTail=3"), "stdout:\n{stdout}");
    assert!(stdout.contains("peekLength=131072"), "stdout:\n{stdout}");
    assert!(stdout.contains("peekWrote=42"), "stdout:\n{stdout}");
    assert!(stdout.contains("peekKept=65"), "stdout:\n{stdout}");
}
