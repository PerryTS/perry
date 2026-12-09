//! The Store reference epoch lets the runtime skip re-publishing GC edge bags,
//! and `perry_wasm_host_call_owned_v2` skips the per-call callee graph walk.
//! Correctness: every operation that can change the precise resource graph
//! moves the epoch. Perf shape: numeric calls neither move it nor walk the
//! Store graph, however large the Store is.
use super::native_gc::SNAPSHOT_VISITS;
use super::native_v2::*;
use super::*;
use std::cell::Cell;

thread_local! {
    static BEGIN_WORDS: Cell<usize> = const { Cell::new(0) };
    static RETAINED_WORDS: Cell<usize> = const { Cell::new(0) };
}
unsafe extern "C" fn begin(_: *const native_gc::RootWord, count: usize) -> u64 {
    BEGIN_WORDS.with(|words| words.set(words.get() + count));
    1
}
unsafe extern "C" fn retain(_: u64, _: *const native_gc::RootWord, count: usize) {
    RETAINED_WORDS.with(|words| words.set(words.get() + count));
}
unsafe extern "C" fn end(_: u64) {}
unsafe extern "C" fn note_bytes(_: usize, _: usize) {}
static CUSTODY: native_gc::NativeWasmCustodyV2 = native_gc::NativeWasmCustodyV2 {
    version: 2,
    size: 40,
    begin,
    retain,
    end,
    note_bytes,
};
/// The import `env.cb` returns its i32 argument.
unsafe extern "C" fn invoke(
    _: u64,
    _: u32,
    _: *const u8,
    bits: *const u64,
    len: usize,
    _: *const u8,
    out: *mut u64,
    count: usize,
) -> u32 {
    if count == 1 {
        *out = if len == 0 { 0 } else { *bits };
    }
    1
}

/// `functions` extra functions fill a funcref table: Store size scales with it.
fn module_text(functions: usize, global0_ref: bool) -> String {
    let mut text = String::from(
        r#"(module
  (type $unary (func (param i32) (result i32)))
  (import "env" "cb" (func $cb (param i32) (result i32)))
  (memory (export "memory") 1)
"#,
    );
    if global0_ref {
        text.push_str("  (global $g0 (mut externref) (ref.null extern))\n");
    } else {
        text.push_str("  (global $sp (mut i32) (i32.const 4096))\n");
    }
    text.push_str(&format!(
        r#"  (global $r (mut externref) (ref.null extern))
  (table $t (export "t") {} funcref)
  (table $e (export "e") 8 externref)
  (elem $passive func $id)
  (func $id (param i32) (result i32) local.get 0)
"#,
        functions + 1
    ));
    let mut elems = String::from("  (elem (table $t) (i32.const 0) func $id");
    for index in 0..functions {
        text.push_str(&format!(
            "  (func $f{index} (param i32) (result i32) local.get 0 i32.const {index} i32.add)\n"
        ));
        elems.push_str(&format!(" $f{index}"));
    }
    elems.push_str(")\n");
    text.push_str(&elems);
    if !global0_ref {
        // Every C/Zig-style call: stack-pointer global 0 (the executor's cached
        // global), memory traffic, call_indirect, an import.
        text.push_str(
            r#"  (func (export "numeric") (param i32) (result i32)
    global.get $sp i32.const 16 i32.sub global.set $sp
    i32.const 64 local.get 0 i32.store
    i32.const 64 i32.load
    i32.const 0 call_indirect $t (type $unary)
    call $cb
    global.get $sp i32.const 16 i32.add global.set $sp)
"#,
        );
    } else {
        text.push_str(
            r#"  (func (export "set_g0") (param externref) local.get 0 global.set $g0)
"#,
        );
    }
    text.push_str(
        r#"  (func (export "table_set") (param externref) i32.const 0 local.get 0 table.set $e)
  (func (export "table_get") (result externref) i32.const 0 table.get $e)
  (func (export "global_set") (param externref) local.get 0 global.set $r)
  (func (export "global_get") (result externref) global.get $r)
  (func (export "elem_drop") elem.drop $passive)
  (func (export "table_grow") (result i32) ref.null func i32.const 1 table.grow $t)
  (func (export "table_fill") i32.const 0 ref.null extern i32.const 1 table.fill $e)
  (func (export "table_copy") i32.const 1 i32.const 0 i32.const 1 table.copy $e $e)
  (func (export "table_init") i32.const 0 i32.const 0 i32.const 0 table.init $t $passive)
)
"#,
    );
    text
}

struct Fixture {
    instance: *mut WasmInstanceHandle,
}
impl Fixture {
    fn new(functions: usize, global0_ref: bool) -> Self {
        assert_eq!(
            unsafe { native_gc::perry_wasm_host_install_custody_v2(&CUSTODY) },
            1
        );
        let bytes = wat::parse_str(module_text(functions, global0_ref)).expect("valid wat");
        let mut err = std::ptr::null_mut();
        let module = perry_wasm_host_module_new(bytes.as_ptr(), bytes.len(), &mut err);
        assert!(!module.is_null());
        let imports = [ImportV2 {
            external: std::ptr::null_mut(),
            slot: 0,
            flags: 1,
        }];
        let instance = unsafe {
            perry_wasm_host_instance_new_v2(module, imports.as_ptr(), 1, 0x1000, invoke, &mut err)
        };
        assert!(!instance.is_null(), "instantiation failed");
        perry_wasm_host_module_drop(module);
        Self { instance }
    }
    fn export(&self, name: &str) -> *mut c_void {
        let handle = externals::perry_wasm_host_instance_export_extern(
            self.instance,
            name.as_ptr().cast(),
            name.len(),
        );
        assert!(!handle.is_null(), "{name}");
        handle
    }
    /// Calls `name` through the owned entry (or the snapshotting one).
    fn call(&self, name: &str, args: &[(u8, u64)], owned: bool) -> Vec<u64> {
        let function = self.export(name);
        let kinds: Vec<u8> = args.iter().map(|a| a.0).collect();
        let bits: Vec<u64> = args.iter().map(|a| a.1).collect();
        let (mut out_kinds, mut out_bits, mut count) = ([0u8; 1], [0u64; 1], 0usize);
        let mut err = std::ptr::null_mut();
        let entry = if owned {
            perry_wasm_host_call_owned_v2
        } else {
            perry_wasm_host_call_v2
        };
        let ok = unsafe {
            entry(
                function,
                if kinds.is_empty() {
                    [0u8].as_ptr()
                } else {
                    kinds.as_ptr()
                },
                if bits.is_empty() {
                    [0u64].as_ptr()
                } else {
                    bits.as_ptr()
                },
                args.len(),
                out_kinds.as_mut_ptr(),
                out_bits.as_mut_ptr(),
                1,
                &mut count,
                &mut err,
            )
        };
        perry_wasm_host_extern_drop(function);
        assert_eq!(ok, 1, "{name} failed");
        out_bits[..count].to_vec()
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        perry_wasm_host_instance_drop(self.instance);
    }
}
fn epoch() -> u64 {
    let epoch = perry_wasm_host_ref_epoch_v2();
    assert_ne!(epoch, 0);
    epoch
}
fn visits() -> usize {
    SNAPSHOT_VISITS.with(Cell::get)
}
const JS_OBJECT: u64 = 0x7FFD_0000_0000_1230;

#[test]
fn numeric_calls_keep_the_reference_epoch() {
    let fixture = Fixture::new(64, false);
    let before = epoch();
    for value in 0..100u64 {
        let out = fixture.call("numeric", &[(WASM_VAL_KIND_I32, value)], true);
        assert_eq!(out, vec![value]);
    }
    fixture.call("table_get", &[], true);
    fixture.call("global_get", &[], true);
    assert_eq!(epoch(), before, "numeric execution moved the epoch");
}

#[test]
fn every_reference_mutation_moves_the_epoch() {
    let fixture = Fixture::new(4, false);
    let object = [(WASM_VAL_KIND_EXTERNREF, JS_OBJECT)];
    for (name, args) in [
        ("table_set", &object[..]),
        ("global_set", &object[..]),
        ("table_fill", &[][..]),
        ("table_copy", &[][..]),
        ("table_grow", &[][..]),
        ("table_init", &[][..]),
        ("elem_drop", &[][..]),
    ] {
        let before = epoch();
        fixture.call(name, args, true);
        assert_ne!(epoch(), before, "{name} did not move the epoch");
    }
    // Embedder API writes too (WebAssembly.Table.prototype.set path).
    let table = fixture.export("e");
    let before = epoch();
    assert_eq!(
        externals::perry_wasm_host_table_set(table, 1, JS_OBJECT, 0, std::ptr::null_mut()),
        1
    );
    assert_ne!(epoch(), before, "API table set did not move the epoch");
    perry_wasm_host_extern_drop(table);
}

#[test]
fn reference_global_zero_writes_move_the_epoch() {
    // Global 0 is written through the executor's cached pointer.
    let fixture = Fixture::new(1, true);
    let before = epoch();
    fixture.call("set_g0", &[(WASM_VAL_KIND_EXTERNREF, JS_OBJECT)], true);
    assert_ne!(epoch(), before);
}

#[test]
fn instantiation_moves_the_epoch() {
    let first = Fixture::new(1, false);
    let before = epoch();
    let second = Fixture::new(1, false);
    assert_ne!(epoch(), before);
    drop((first, second));
}

#[test]
fn owned_calls_do_not_walk_the_store_graph() {
    for functions in [8usize, 2_000] {
        let fixture = Fixture::new(functions, false);
        let walked = visits();
        let words = BEGIN_WORDS.with(Cell::get);
        for value in 0..200u64 {
            fixture.call("numeric", &[(WASM_VAL_KIND_I32, value)], true);
        }
        assert_eq!(
            visits(),
            walked,
            "owned call walked the graph ({functions})"
        );
        assert_eq!(BEGIN_WORDS.with(Cell::get), words);
        // The snapshotting entry walks the whole instance graph per call: the
        // cost the owned entry removes, and proof that the counter is live.
        fixture.call("numeric", &[(WASM_VAL_KIND_I32, 1)], false);
        assert!(visits() - walked > functions, "{functions}");
    }
}

#[test]
fn owned_calls_still_root_reference_arguments() {
    let fixture = Fixture::new(1, false);
    let words = BEGIN_WORDS.with(Cell::get);
    let retained = RETAINED_WORDS.with(Cell::get);
    fixture.call("table_set", &[(WASM_VAL_KIND_EXTERNREF, JS_OBJECT)], true);
    let rooted = BEGIN_WORDS.with(Cell::get) - words + RETAINED_WORDS.with(Cell::get) - retained;
    assert!(rooted >= 1, "externref argument was not given custody");
    // The stored reference is in the graph a snapshot publishes.
    let table = fixture.export("e");
    let words = with_host_runtime(|runtime| {
        native_gc::snapshot(
            &runtime.store,
            wasmi::perry_native_trace::Resource::Table(match extern_from_handle(table) {
                Some(Extern::Table(table)) => table,
                _ => unreachable!(),
            }),
        )
    })
    .unwrap()
    .unwrap();
    assert!(words.iter().any(|w| w.kind == 1 && w.bits == JS_OBJECT));
    perry_wasm_host_extern_drop(table);
}

#[test]
fn snapshot_words_are_unique() {
    let fixture = Fixture::new(1, false);
    fixture.call("table_set", &[(WASM_VAL_KIND_EXTERNREF, JS_OBJECT)], true);
    fixture.call("global_set", &[(WASM_VAL_KIND_EXTERNREF, JS_OBJECT)], true);
    let function = fixture.export("numeric");
    let words = with_host_runtime(|runtime| {
        native_gc::snapshot(
            &runtime.store,
            wasmi::perry_native_trace::Resource::Func(match extern_from_handle(function) {
                Some(Extern::Func(function)) => function,
                _ => unreachable!(),
            }),
        )
    })
    .unwrap()
    .unwrap();
    let objects = words
        .iter()
        .filter(|w| w.kind == 1 && w.bits == JS_OBJECT)
        .count();
    assert_eq!(objects, 1, "one externref held twice must be one root word");
    assert!(words.iter().any(|w| w.kind == 2 && w.bits == 0x1000));
    perry_wasm_host_extern_drop(function);
}
