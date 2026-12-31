//! `externref` in export signatures, globals and tables (#17167). Every test
//! runs on its own thread, so it has its own store and its own places.

use super::externals::*;
use super::*;

fn module(text: &str) -> WasmModuleHandle {
    compile(&wat::parse_str(text).expect("wat")).expect("compile")
}

/// The payloads the host reports as held.
fn held() -> Vec<u64> {
    unsafe extern "C" fn collect(context: *mut c_void, payload: u64) {
        unsafe { (*(context as *mut Vec<u64>)).push(payload) };
    }
    let mut payloads = Vec::<u64>::new();
    let read = unsafe { perry_wasm_host_visit_externrefs(collect, (&raw mut payloads).cast()) };
    assert_ne!(read, usize::MAX);
    payloads.sort_unstable();
    payloads
}

#[test]
fn an_export_takes_and_returns_externrefs() {
    let module = module(
        r#"(module
          (func (export "id") (param externref) (result externref) local.get 0)
          (func (export "null") (param externref) (result i32) local.get 0 ref.is_null)
          (func (export "swap") (param externref i32) (result i32 externref)
            local.get 1 local.get 0))"#,
    );
    let mut inst = instantiate(&module).expect("instantiate");
    for payload in [0, 7, JS_NULL_BITS] {
        let value = WasmVal::ExternRef(payload);
        assert_eq!(call_export(&mut inst, "id", &[value]).unwrap(), [value]);
        assert_eq!(
            call_export(&mut inst, "null", &[value]).unwrap(),
            [WasmVal::I32((payload == JS_NULL_BITS) as i32)]
        );
        assert_eq!(
            call_export(&mut inst, "swap", &[value, WasmVal::I32(3)]).unwrap(),
            [WasmVal::I32(3), value]
        );
    }
    let error = call_export(&mut inst, "id", &[WasmVal::I32(1)]).unwrap_err();
    assert!(
        matches!(error, WasmHostError::UnsupportedSignature(_)),
        "{error}"
    );
}

#[test]
fn a_function_handle_reports_and_takes_its_externref_params() {
    let module = module(
        r#"(module (func (export "f") (param i32 externref f64 externref) (result externref)
          local.get 3))"#,
    );
    let inst = Box::into_raw(Box::new(instantiate(&module).expect("instantiate")));
    let func = perry_wasm_host_instance_export_extern(inst, c"f".as_ptr(), 1);
    assert_eq!(perry_wasm_host_func_externref_params(func), 0b1010);
    let kinds = [
        WASM_VAL_KIND_I32,
        WASM_VAL_KIND_EXTERNREF,
        WASM_VAL_KIND_F64,
        WASM_VAL_KIND_EXTERNREF,
    ];
    let bits = [1, 4, 0, 5];
    let (mut kind, mut value, mut count) = (0u8, 0u64, 0usize);
    let mut error = std::ptr::null_mut();
    let ok = perry_wasm_host_func_call(
        func,
        kinds.as_ptr(),
        bits.as_ptr(),
        4,
        &mut kind,
        &mut value,
        1,
        &mut count,
        &mut error,
    );
    assert_eq!((ok, kind, value, count), (1, WASM_VAL_KIND_EXTERNREF, 5, 1));
    perry_wasm_host_extern_drop(func);
    perry_wasm_host_instance_drop(inst);
}

#[test]
fn a_payload_is_reported_while_a_table_or_global_holds_it() {
    let module = module(
        r#"(module
          (import "e" "t" (table $in 1 externref))
          (table $own (export "own") 2 externref)
          (table (export "funcs") 1 funcref)
          (global $g (export "g") (export "g2") (mut externref) (ref.null extern))
          (func (export "keep") (param externref externref externref)
            (table.set $in (i32.const 0) (local.get 0))
            (table.set $own (i32.const 1) (local.get 1))
            (global.set $g (local.get 2)))
          (func (export "drop") (param externref)))"#,
    );
    thread_local!(static TABLE: std::cell::Cell<*mut c_void> = const { std::cell::Cell::new(std::ptr::null_mut()) });
    unsafe extern "C" fn resolve(
        _: u64,
        _: *const u8,
        _: usize,
        _: *const u8,
        _: usize,
        _: u8,
    ) -> *mut c_void {
        TABLE.get()
    }
    let table = perry_wasm_host_table_new(1, 1, u32::MAX);
    assert_eq!(perry_wasm_host_table_is_externref(table), 1);
    TABLE.set(table);
    let mut inst =
        instantiate_with_import_callbacks(&module, None, Some(resolve), 0).expect("instantiate");
    assert_eq!(held(), Vec::<u64>::new());

    let refs = [1, 2, 3].map(WasmVal::ExternRef);
    call_export(&mut inst, "keep", &refs).unwrap();
    call_export(&mut inst, "drop", &[WasmVal::ExternRef(4)]).unwrap();
    assert_eq!(held(), [1, 2, 3]);

    let global = perry_wasm_host_global_new(WASM_VAL_KIND_EXTERNREF, 1, 9);
    assert_eq!(held(), [1, 2, 3, 9]);
    let (mut kind, mut bits) = (0u8, 0u64);
    assert_eq!(
        perry_wasm_host_global_set(global, WASM_VAL_KIND_EXTERNREF, 8),
        1
    );
    assert_eq!(perry_wasm_host_global_get(global, &mut kind, &mut bits), 1);
    assert_eq!((kind, bits), (WASM_VAL_KIND_EXTERNREF, 8));

    let none = [WasmVal::ExternRef(JS_NULL_BITS); 3];
    call_export(&mut inst, "keep", &none).unwrap();
    assert_eq!(held(), [8]);
    perry_wasm_host_extern_drop(global);
    perry_wasm_host_extern_drop(table);
}

#[test]
fn places_that_a_module_does_not_export_are_read_and_not_listed() {
    let module = module(
        r#"(module
          (table $t 2 externref)
          (global $g (mut externref) (ref.null extern))
          (global (export "perry:mine") i32 (i32.const 3))
          (@custom "note" "text")
          (func (export "keep") (param externref externref)
            (table.set $t (i32.const 1) (local.get 0))
            (global.set $g (local.get 1))))"#,
    );
    let exposed = std::ptr::from_ref(&module).cast_mut();
    assert_eq!(perry_wasm_host_module_exports_len(exposed), 2);
    assert_eq!(
        perry_wasm_host_module_custom_sections_len(exposed, c"note".as_ptr(), 4),
        1
    );
    let mut inst = instantiate(&module).expect("instantiate");
    call_export(&mut inst, "keep", &[5, 6].map(WasmVal::ExternRef)).unwrap();
    assert_eq!(held(), [5, 6]);
}

/// A module without an export section, and one whose start function traps
/// after it kept a reference: its places are known all the same.
#[test]
fn a_start_function_runs_once_after_its_places_are_known() {
    thread_local!(static CALLS: std::cell::Cell<u32> = const { std::cell::Cell::new(0) });
    unsafe extern "C" fn give(
        _: u64,
        _: *const u8,
        _: usize,
        _: *const u8,
        _: usize,
        _: *const u8,
        _: *const u64,
        _: usize,
        _: *const u8,
        results: *mut u64,
        _: usize,
    ) -> i32 {
        CALLS.set(CALLS.get() + 1);
        unsafe { *results = u64::from(CALLS.get()) };
        1
    }
    let text = |end: &str| {
        format!(
            r#"(module
              (import "e" "give" (func $give (result externref)))
              (global $g (mut externref) (ref.null extern))
              (func $start (global.set $g (call $give)) {end})
              (start $start))"#
        )
    };
    let inst = instantiate_with_import_callback(&module(&text("")), Some(give), 0);
    assert!(inst.is_ok());
    assert_eq!((CALLS.get(), held()), (1, vec![1]));
    let trapped = instantiate_with_import_callback(&module(&text("unreachable")), Some(give), 0);
    assert!(trapped.is_err());
    assert_eq!((CALLS.get(), held()), (2, vec![1, 2]));
}

/// A link error leaves nothing behind; a segment that does not fit can.
#[test]
fn only_an_instantiation_that_began_stops_the_reports() {
    let read = || {
        unsafe extern "C" fn ignore(_: *mut c_void, _: u64) {}
        unsafe { perry_wasm_host_visit_externrefs(ignore, std::ptr::null_mut()) }
    };
    let unlinked = module(r#"(module (import "e" "g" (global i32)) (table 3 externref))"#);
    assert!(instantiate(&unlinked).is_err());
    assert_eq!(read(), 0);
    assert!(instantiate(&module("(module (table 3 externref))")).is_ok());
    assert_eq!(read(), 3);
    let plain = module(r#"(module (memory 1) (data (i32.const 65536) "x"))"#);
    assert!(instantiate(&plain).is_err());
    assert_eq!(read(), 3);
    for segment in [
        r#"(memory 1) (data (i32.const 65536) "x")"#,
        r#"(table $f 1 funcref) (func $g) (elem (table $f) (i32.const 1) func $g)"#,
    ] {
        let text = format!("(module (table 3 externref) {segment})");
        std::thread::spawn(move || {
            assert!(instantiate(&module(&text)).is_err());
            unsafe extern "C" fn ignore(_: *mut c_void, _: u64) {}
            let read = unsafe { perry_wasm_host_visit_externrefs(ignore, std::ptr::null_mut()) };
            assert_eq!(read, usize::MAX);
        })
        .join()
        .unwrap();
    }
}
