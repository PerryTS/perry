//! Connected managed owner / actual engine bridge. All authored operations
//! occur before borrowing Store; imports invoke the real realm-aware provider.
use super::{
    common::*,
    descriptors as d, ffi, owned_resource as owners,
    surface::{self, Family},
};
use crate::{
    closure::{ClosureHeader, JsFunctionInfo, JsThis},
    gc::RuntimeHandleScope,
    native_handle::NativeHandleHeader,
};
use std::ffi::c_void;
pub(super) unsafe fn handle(cell: *mut NativeHandleHeader) -> *mut c_void {
    owners::native_resource(cell).1
}
pub(super) unsafe fn module(source: f64, owner: f64, prototype: f64) -> f64 {
    let bytes = native_bytes(source);
    module_bytes(&bytes, owner, prototype)
}
pub(super) unsafe fn module_bytes(bytes: &[u8], owner: f64, prototype: f64) -> f64 {
    let scope = RuntimeHandleScope::new();
    let owner = scope.root_nanbox_f64(owner);
    let prototype = scope.root_nanbox_f64(prototype);
    let cell = scope.root_raw_mut_ptr(owners::new(
        owners::Kind::Module,
        undefined(),
        owner.get_nanbox_f64(),
        ffi::perry_wasm_host_module_drop,
    ));
    let mut reason = std::ptr::null_mut();
    let native = ffi::perry_wasm_host_module_new(bytes.as_ptr(), bytes.len(), &mut reason);
    if native.is_null() {
        crate::exception::throw_open(engine_error(owner.get_nanbox_f64(), 5, reason))
    }
    cell.with_mut_ptr(|cell| owners::adopt(cell, owners::Kind::Module, native));
    cell.with_mut_ptr(|cell| surface::new(Family::Module, cell, prototype.get_nanbox_f64()))
}
pub(super) fn value_type(kind: u32) -> d::ValueType {
    match kind {
        0 => d::ValueType::I32,
        1 => d::ValueType::I64,
        2 => d::ValueType::F32,
        3 => d::ValueType::F64,
        4 => d::ValueType::ExternRef,
        5 => d::ValueType::FuncRef,
        _ => fail(b"Unsupported WebAssembly value type"),
    }
}
pub(super) unsafe fn encode(value: f64, kind: u32) -> ffi::Value {
    let value = d::to_value(value, value_type(kind))
        .unwrap_or_else(|_| fail(b"Unsupported WebAssembly reference type"));
    let bits = match value {
        d::WireValue::Numeric {
            kind: wire_kind,
            bits,
        } => {
            debug_assert_eq!(u32::from(wire_kind), kind);
            bits
        }
        d::WireValue::Extern(v) => v.to_bits(),
        d::WireValue::NullFunc => 0,
        d::WireValue::Func(v) => function_handle(v) as u64,
    };
    ffi::Value {
        kind,
        reserved: 0,
        bits,
    }
}
pub(super) unsafe fn decode(owner: f64, kind: u32, bits: u64) -> f64 {
    match kind {
        0 => (bits as u32 as i32) as f64,
        1 => crate::value::js_nanbox_bigint(crate::bigint::js_bigint_from_i64(bits as i64) as i64),
        2 => crate::array::canonical_raw_f64(f32::from_bits(bits as u32) as f64),
        3 => crate::array::canonical_raw_f64(f64::from_bits(bits)),
        4 => f64::from_bits(bits),
        5 => {
            if bits == 0 {
                f64::from_bits(crate::value::TAG_NULL)
            } else {
                external(bits as *mut c_void, 0, owner)
            }
        }
        _ => fail(b"Unsupported WebAssembly result type"),
    }
}
const EXPORTED_FLAGS: u32 =
    crate::closure::FN_BUILTIN | crate::closure::FN_STRICT | crate::closure::FN_NON_CONSTRUCTOR;
const fn export_info() -> &'static JsFunctionInfo {
    unsafe {
        &*crate::fn_info!(native_args exported_call,0;with_declared(0),with_flags(EXPORTED_FLAGS))
    }
}
pub(super) unsafe fn function_handle(value: f64) -> *mut c_void {
    let bits = value.to_bits();
    if bits & crate::value::TAG_MASK != crate::value::POINTER_TAG {
        fail(b"WebAssembly funcref requires an exported Wasm function")
    }
    let closure = (bits & crate::value::POINTER_MASK) as *const ClosureHeader;
    if !crate::gc::host_header(closure as usize).is_some_and(|header| {
        let header = unsafe { header.as_ref() };
        header.obj_type == crate::gc::GC_TYPE_CLOSURE
            && (header.size as usize)
                >= crate::gc::GC_HEADER_SIZE + std::mem::size_of::<ClosureHeader>()
    }) || crate::closure::closure_info(closure)
        .is_none_or(|info| !std::ptr::eq(info, export_info()))
    {
        fail(b"WebAssembly funcref requires an exported Wasm function")
    }
    let cell = crate::closure::js_closure_get_capture_f64(closure, 0);
    let cell =
        crate::JSValue::from_bits(cell.to_bits()).as_pointer::<NativeHandleHeader>() as *mut _;
    if owners::current_generation(cell).is_none()
        || owners::native_resource(cell).0 != owners::Kind::External
    {
        fail(b"Invalid Wasm function owner")
    }
    let native = handle(cell);
    let (mut p, mut r) = (0, 0);
    if ffi::perry_wasm_host_function_signature_v2(
        native,
        std::ptr::null_mut(),
        0,
        &mut p,
        std::ptr::null_mut(),
        0,
        &mut r,
    ) != 1
    {
        fail(b"Invalid Wasm function resource")
    }
    native
}
pub(crate) unsafe fn is_owned_function(closure: *const ClosureHeader) -> bool {
    crate::closure::closure_info(closure).is_some_and(|info| std::ptr::eq(info, export_info()))
        && (*closure).capture_count == 1
}
pub(super) unsafe fn external(native: *mut c_void, kind: u8, owner: f64) -> f64 {
    assert!(!native.is_null());
    let scope = RuntimeHandleScope::new();
    let owner = scope.root_nanbox_f64(owner);
    let cell = scope.root_raw_mut_ptr(owners::new(
        owners::Kind::External,
        undefined(),
        owner.get_nanbox_f64(),
        ffi::perry_wasm_host_extern_drop,
    ));
    cell.with_mut_ptr(|cell| owners::adopt(cell, owners::Kind::External, native));
    let value = if kind == 0 {
        let function = scope.root_raw_mut_ptr(crate::closure::js_closure_alloc(export_info(), 1));
        function.with_mut_ptr(|function| {
            cell.with_mut_ptr::<NativeHandleHeader, _>(|cell| {
                crate::closure::js_closure_set_capture_f64(function, 0, boxed(cell))
            })
        });
        let function = scope
            .root_nanbox_f64(function.with_mut_ptr::<ClosureHeader, _>(|function| boxed(function)));
        crate::closure::closure_set_static_prototype(
            (function.get_nanbox_u64() & crate::value::POINTER_MASK) as usize,
            prototype(owner.get_nanbox_f64(), 1).to_bits(),
        );
        let (mut p, mut r) = (0, 0);
        assert_eq!(
            ffi::perry_wasm_host_function_signature_v2(
                native,
                std::ptr::null_mut(),
                0,
                &mut p,
                std::ptr::null_mut(),
                0,
                &mut r
            ),
            1
        );
        define(
            function.get_nanbox_f64(),
            "name",
            text(""),
            false,
            false,
            true,
        );
        define(
            function.get_nanbox_f64(),
            "length",
            p as f64,
            false,
            false,
            true,
        );
        crate::object::native_module::set_builtin_closure_non_constructable(
            (function.get_nanbox_u64() & crate::value::POINTER_MASK) as usize,
        );
        function.get_nanbox_f64()
    } else {
        let family = match kind {
            1 => Family::Table,
            2 => Family::Memory,
            3 => Family::Global,
            _ => fail(b"Invalid WebAssembly external kind"),
        };
        let prototype = prototype(owner.get_nanbox_f64(), 30 + family as u32);
        cell.with_mut_ptr(|cell| surface::new(family, cell, prototype))
    };
    let value = scope.root_nanbox_f64(value);
    if kind == 2 {
        super::memory_buffer::initialize(value.get_nanbox_f64());
    }
    refresh();
    value.get_nanbox_f64()
}
unsafe extern "C" fn invoke(
    context: u64,
    slot: u32,
    kinds: *const u8,
    bits: *const u64,
    len: usize,
    out_kinds: *const u8,
    out: *mut u64,
    count: usize,
) -> u32 {
    let scope = RuntimeHandleScope::new();
    let cell = scope.root_raw_mut_ptr(context as *mut NativeHandleHeader);
    let imports = scope.root_nanbox_f64(cell.with_mut_ptr(|cell| owners::imports(cell)));
    let callback = scope.root_nanbox_f64(crate::array::js_array_get_f64(
        crate::JSValue::from_bits(imports.get_nanbox_u64()).as_pointer(),
        slot,
    ));
    let result = crate::object::global_this::host_core_intrinsics::protected(|| {
        let mut args = Vec::with_capacity(len);
        for i in 0..len {
            let kind = *kinds.add(i);
            let raw = *bits.add(i);
            let raw = if kind == 5 && raw != 0 {
                ffi::perry_wasm_host_external_clone_v2(raw as *mut c_void) as u64
            } else {
                raw
            };
            args.push(scope.root_nanbox_f64(decode(callback.get_nanbox_f64(), kind as u32, raw)));
        }
        let args = RuntimeHandleScope::refreshed_nanbox_f64_slice(&args);
        let returned = scope.root_nanbox_f64(super::common::invoke(
            callback.get_nanbox_f64(),
            undefined(),
            &args,
        ));
        if count == 1 {
            *out = encode(returned.get_nanbox_f64(), *out_kinds as u32).bits;
        } else if count > 1 {
            // Multi-value imports require an iterable with exactly the declared arity.
            let values =
                scope.root_nanbox_f64(crate::array::js_for_of_to_array(returned.get_nanbox_f64()));
            let values = crate::JSValue::from_bits(values.get_nanbox_u64())
                .as_pointer::<crate::array::ArrayHeader>();
            let values: Vec<_> = (0..crate::array::js_array_length(values))
                .map(|i| scope.root_nanbox_f64(crate::array::js_array_get_f64(values, i)))
                .collect();
            if values.len() != count {
                fail(b"WebAssembly imported function returned wrong result count")
            }
            // Every iterable result is already rooted before coercing any item.
            for i in 0..count {
                *out.add(i) = encode(values[i].get_nanbox_f64(), *out_kinds.add(i) as u32).bits;
            }
        }
        refresh();
        undefined()
    });
    match result {
        Ok(_) => 1,
        Err(reason) => {
            cell.with_mut_ptr(|cell| owners::park_abrupt(cell, reason));
            2
        }
    }
}
pub(super) unsafe fn instance(module: f64, imports: f64, owner: f64, prototype: f64) -> f64 {
    let scope = RuntimeHandleScope::new();
    let module = scope.root_nanbox_f64(module);
    let imports = scope.root_nanbox_f64(imports);
    let owner = scope.root_nanbox_f64(owner);
    let prototype = scope.root_nanbox_f64(prototype);
    let module_cell =
        scope.root_raw_mut_ptr(surface::cell(module.get_nanbox_f64(), Family::Module));
    let native_module = module_cell.with_mut_ptr(|cell| handle(cell));
    let count = ffi::perry_wasm_host_module_imports_len(native_module);
    if count != 0 && !crate::object::value_is_object_like(imports.get_nanbox_f64()) {
        fail(b"WebAssembly imports argument must be an object")
    }
    let values = scope.root_raw_mut_ptr(crate::array::js_array_alloc_with_length(count as u32));
    let mut records = Vec::with_capacity(count);
    for i in 0..count {
        let (mut module_name, mut name) = (std::ptr::null(), std::ptr::null());
        let (mut module_len, mut name_len, mut kind) = (0, 0, 0);
        assert_eq!(
            ffi::perry_wasm_host_module_import_at(
                native_module,
                i,
                &mut module_name,
                &mut module_len,
                &mut name,
                &mut name_len,
                &mut kind
            ),
            1
        );
        let module_name =
            std::str::from_utf8(std::slice::from_raw_parts(module_name.cast(), module_len))
                .expect("Wasm UTF8 import module");
        let name = std::str::from_utf8(std::slice::from_raw_parts(name.cast(), name_len))
            .expect("Wasm UTF8 import name");
        let namespace = scope.root_nanbox_f64(get(imports.get_nanbox_f64(), module_name));
        if !crate::object::value_is_object_like(namespace.get_nanbox_f64()) {
            fail(b"WebAssembly import module must be an object")
        }
        let value = scope.root_nanbox_f64(get(namespace.get_nanbox_f64(), name));
        values.with_mut_ptr(|values| {
            crate::array::js_array_set_f64(values, i as u32, value.get_nanbox_f64())
        });
        let (external, flags) = if kind == 0 {
            if is_exported(value.get_nanbox_f64()) {
                (function_handle(value.get_nanbox_f64()), 2)
            } else {
                if value.get_nanbox_u64() & crate::value::TAG_MASK != crate::value::POINTER_TAG
                    || !crate::collection_iter::is_callable(value.get_nanbox_f64())
                {
                    crate::exception::throw_open(error(
                        owner.get_nanbox_f64(),
                        6,
                        "Imported function is not callable",
                    ))
                }
                (std::ptr::null_mut(), 1)
            }
        } else {
            let family = match kind {
                1 => Family::Table,
                2 => Family::Memory,
                3 => Family::Global,
                _ => fail(b"Unsupported WebAssembly import kind"),
            };
            (handle(surface::cell(value.get_nanbox_f64(), family)), 2)
        };
        records.push(ffi::Import {
            external,
            slot: i as u32,
            flags,
        });
    }
    let cell = scope.root_raw_mut_ptr(owners::new(
        owners::Kind::Instance,
        values.with_mut_ptr::<crate::array::ArrayHeader, _>(|values| boxed(values)),
        owner.get_nanbox_f64(),
        ffi::perry_wasm_host_instance_drop,
    ));
    let mut reason = std::ptr::null_mut();
    let native = cell.with_mut_ptr::<NativeHandleHeader, _>(|cell| {
        ffi::perry_wasm_host_instance_new_v2(
            native_module,
            records.as_ptr(),
            records.len(),
            cell as u64,
            invoke,
            &mut reason,
        )
    });
    drop(records);
    if let Some(abrupt) = cell.with_mut_ptr(|cell| owners::take_abrupt(cell)) {
        if !reason.is_null() {
            ffi::perry_wasm_host_string_free(reason)
        }
        crate::exception::throw_open(abrupt)
    }
    if native.is_null() {
        crate::exception::throw_open(engine_error(owner.get_nanbox_f64(), 6, reason))
    }
    cell.with_mut_ptr(|cell| owners::adopt(cell, owners::Kind::Instance, native));
    let result = scope.root_nanbox_f64(
        cell.with_mut_ptr(|cell| surface::new(Family::Instance, cell, prototype.get_nanbox_f64())),
    );
    let exports = scope.root_raw_mut_ptr(crate::object::js_object_alloc_null_proto(0, 0));
    for i in 0..ffi::perry_wasm_host_module_exports_len(native_module) {
        let (mut name, mut length, mut kind) = (std::ptr::null(), 0, 0);
        assert_eq!(
            ffi::perry_wasm_host_module_export_at(
                native_module,
                i,
                &mut name,
                &mut length,
                &mut kind
            ),
            1
        );
        let external = ffi::perry_wasm_host_instance_export_extern(native, name, length);
        let value = scope.root_nanbox_f64(self::external(external, kind, owner.get_nanbox_f64()));
        let name = std::str::from_utf8(std::slice::from_raw_parts(name.cast(), length))
            .expect("Wasm UTF8 export name");
        exports.with_mut_ptr::<crate::ObjectHeader, _>(|exports| {
            define(
                boxed(exports),
                name,
                value.get_nanbox_f64(),
                false,
                true,
                false,
            )
        });
    }
    let exports = scope
        .root_nanbox_f64(exports.with_mut_ptr::<crate::ObjectHeader, _>(|exports| boxed(exports)));
    crate::object::js_object_prevent_extensions(exports.get_nanbox_f64());
    surface::set_exports(result.get_nanbox_f64(), exports.get_nanbox_f64());
    refresh();
    result.get_nanbox_f64()
}
pub(super) unsafe fn is_exported(value: f64) -> bool {
    let bits = value.to_bits();
    if bits & crate::value::TAG_MASK != crate::value::POINTER_TAG {
        return false;
    }
    let pointer = (bits & crate::value::POINTER_MASK) as *const ClosureHeader;
    crate::gc::host_header(pointer as usize).is_some_and(|header| {
        let header = unsafe { header.as_ref() };
        header.obj_type == crate::gc::GC_TYPE_CLOSURE
            && (header.size as usize)
                >= crate::gc::GC_HEADER_SIZE + std::mem::size_of::<ClosureHeader>()
    }) && crate::closure::closure_info(pointer)
        .is_some_and(|info| std::ptr::eq(info, export_info()))
        && (*pointer).capture_count == 1
}
extern "C" fn exported_call(
    closure: *const ClosureHeader,
    _receiver: JsThis,
    args: *const f64,
    len: usize,
) -> f64 {
    unsafe {
        let scope = RuntimeHandleScope::new();
        let function = scope.root_nanbox_f64(boxed(closure));
        let args = scope.root_nanbox_f64_slice(if len == 0 {
            &[]
        } else {
            assert!(!args.is_null());
            std::slice::from_raw_parts(args, len)
        });
        let cell = scope.root_nanbox_f64(crate::closure::js_closure_get_capture_f64(closure, 0));
        let cell = scope.root_raw_mut_ptr(
            crate::JSValue::from_bits(cell.get_nanbox_u64()).as_pointer::<NativeHandleHeader>()
                as *mut NativeHandleHeader,
        );
        let native = cell.with_mut_ptr(|cell| handle(cell));
        // Custody of the callee's graph for the whole call: `cell` is rooted
        // above, its edge bag is made exact for the current reference epoch
        // here (O(1) when unchanged), and any bag a nested refresh supersedes
        // is retained by the outermost frame (custody::retain_superseded).
        refresh();
        let (mut pc, mut rc) = (0, 0);
        assert_eq!(
            ffi::perry_wasm_host_function_signature_v2(
                native,
                std::ptr::null_mut(),
                0,
                &mut pc,
                std::ptr::null_mut(),
                0,
                &mut rc
            ),
            1
        );
        let (mut params, mut results) = (vec![0; pc], vec![0; rc]);
        assert_eq!(
            ffi::perry_wasm_host_function_signature_v2(
                native,
                params.as_mut_ptr(),
                pc,
                &mut pc,
                results.as_mut_ptr(),
                rc,
                &mut rc
            ),
            1
        );
        let mut words = Vec::with_capacity(pc);
        for (i, kind) in params.iter().enumerate() {
            words.push(
                encode(
                    args.get(i).map_or_else(undefined, |v| v.get_nanbox_f64()),
                    *kind as u32,
                )
                .bits,
            )
        }
        let mut output = vec![0u64; rc];
        let mut result_count = 0;
        let mut reason = std::ptr::null_mut();
        let ok = ffi::perry_wasm_host_call_owned_v2(
            native,
            params.as_ptr(),
            words.as_ptr(),
            pc,
            results.as_mut_ptr(),
            output.as_mut_ptr(),
            rc,
            &mut result_count,
            &mut reason,
        );
        drop(words);
        drop(params);
        // Root ALL returned externrefs and function-origin contexts before the
        // first snapshot publication or boxed BigInt/exported-function birth.
        // Native result words alone are not managed roots after engine return.
        let mut output_roots = Vec::new();
        if ok == 1 {
            for i in 0..result_count {
                if results[i] == 4 {
                    output_roots.push(scope.root_nanbox_u64(output[i]));
                }
                if results[i] == 5 && output[i] != 0 {
                    for word in snapshot_words(output[i] as *mut c_void) {
                        output_roots.push(scope.root_nanbox_u64(if word.kind == 2 {
                            boxed(word.bits as *const u8).to_bits()
                        } else {
                            word.bits
                        }));
                    }
                }
            }
        }
        refresh();
        // A JS abrupt completion is parked only by an import whose failure
        // also failed this call; a successful call never consumes one.
        let abrupt = if ok != 1 {
            cell.with_mut_ptr(|cell| owners::take_reachable_abrupt(cell))
        } else {
            None
        };
        if let Some(abrupt) = abrupt {
            if !reason.is_null() {
                ffi::perry_wasm_host_string_free(reason)
            }
            drop(output);
            drop(results);
            crate::exception::throw_open(abrupt)
        }
        if ok != 1 {
            drop(output);
            drop(results);
            crate::exception::throw_open(engine_error(function.get_nanbox_f64(), 7, reason))
        }
        let mut values = Vec::with_capacity(result_count);
        for (i, bits) in output.into_iter().take(result_count).enumerate() {
            values.push(scope.root_nanbox_f64(decode(
                function.get_nanbox_f64(),
                results[i] as u32,
                bits,
            )))
        }
        drop(results);
        refresh();
        if values.is_empty() {
            undefined()
        } else if values.len() == 1 {
            values[0].get_nanbox_f64()
        } else {
            let array = scope
                .root_raw_mut_ptr(crate::array::js_array_alloc_with_length(values.len() as u32));
            for (i, v) in values.iter().enumerate() {
                array.with_mut_ptr(|array| {
                    crate::array::js_array_set_f64(array, i as u32, v.get_nanbox_f64())
                })
            }
            array.with_mut_ptr::<crate::array::ArrayHeader, _>(|array| boxed(array))
        }
    }
}
