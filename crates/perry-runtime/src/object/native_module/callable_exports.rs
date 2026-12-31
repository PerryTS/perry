use super::callable_export_arity_table::native_callable_export_arity;
use super::*;
mod buffer_constructor;
mod buffer_species;
pub(crate) use buffer_constructor::{
    buffer_constructor_value, buffer_intrinsic_prototype_parent, buffer_intrinsic_prototype_value,
    buffer_original_prototype_value, buffer_prototype_method_value,
    cached_buffer_intrinsic_prototype_value, install_buffer_prototype_members,
    installed_buffer_constructor, is_buffer_constructor_value,
};
mod builtin_closure_metadata;
mod module_cjs;
pub(crate) use builtin_closure_metadata::*;
use module_cjs::attach_module_cjs_constructor_statics;
pub(crate) use module_cjs::{
    install_module_cjs_cache_value, module_builtin_modules_value, module_cjs_cache_value,
    module_cjs_extensions_value, module_cjs_global_paths_value, module_cjs_path_cache_value,
    module_cjs_prototype_for_instance, module_constants_value,
};

#[cfg(test)]
thread_local! {
    static TEST_COLLECT_NATIVE_EXPORT_AFTER_ALLOC: Cell<bool> = const { Cell::new(false) };
}

#[cfg(test)]
pub(crate) fn test_collect_native_export_after_alloc() {
    TEST_COLLECT_NATIVE_EXPORT_AFTER_ALLOC.with(|armed| armed.set(true));
}

/// The bound export already minted under its exact cache key
/// (`"<module>\0<property>"`, canonical names only), without minting one or
/// formatting a key: `None` when it has not been minted yet.
pub(crate) fn minted_native_callable_export(canonical_key: &str) -> Option<f64> {
    NATIVE_CALLABLE_EXPORTS
        .with(|c| c.borrow().get(canonical_key).copied())
        .map(f64::from_bits)
}

pub fn bound_native_callable_export_value(module_name: &str, property_name: &str) -> f64 {
    super::global_hooks::EXPORT_VALUE
        .get()
        .map_or_else(super::global_hooks::undefined, |value| {
            value(module_name, property_name)
        })
}

pub(super) fn installed_export_value(module_name: &str, property_name: &str) -> f64 {
    if super::native_namespace_member_absent(module_name, property_name) {
        return f64::from_bits(crate::value::TAG_UNDEFINED);
    }
    // Bound-native closures carry (module, method) metadata that the
    // generic property/call paths resolve through the vtable — and they
    // can be minted via the codegen NativeModuleRef fast path without any
    // namespace object existing. Install here too.
    install_native_module_vtable();
    let module_name = if module_name == "wasi.default" {
        "wasi"
    } else {
        cjs_default_base_module(module_name).unwrap_or(module_name)
    };
    let module_name = assert_instance_base_module(module_name).unwrap_or(module_name);
    let property_name = canonical_native_callable_property(module_name, property_name);
    // Codegen can request a callable directly, bypassing namespace lookup.
    #[cfg(windows)]
    if module_name == "process"
        && matches!(
            property_name,
            "getuid"
                | "geteuid"
                | "getgid"
                | "getegid"
                | "getgroups"
                | "setuid"
                | "seteuid"
                | "setgid"
                | "setegid"
                | "setgroups"
                | "initgroups"
        )
    {
        return f64::from_bits(crate::value::TAG_UNDEFINED);
    }
    // A module the submodule registry implements (`stream/promises`,
    // `timers/promises`, `stream/web`, ...) has no dispatch bucket: a
    // BOUND_METHOD closure minted below would dispatch through a module with no
    // bucket and resolve `undefined` without running anything. The module value
    // is the registry namespace, so hand out its own export.
    if let Some(value) =
        crate::node_submodules::registry_backed_module_callable(module_name, property_name)
    {
        return value;
    }
    // node:inspector/promises is the callback namespace with Session replaced.
    if module_name == "inspector/promises" && property_name != "Session" {
        return bound_native_callable_export_value("inspector", property_name);
    }
    let export_module_name =
        if matches!(property_name, "Assert" | "AssertionError") && module_name == "assert/strict" {
            "assert"
        } else {
            module_name
        };
    let callable_module_name = if export_module_name == "util.types" {
        "util/types"
    } else {
        export_module_name
    };
    // `node:module`'s attach handler (Module statics, SourceMap prototype) is
    // registered by `js_nm_install_module()`, which codegen emits for every
    // import form — named, default, namespace and `require("module")` — and
    // the dynamic `require`/`getBuiltinModule` paths reach through the
    // install-all hook. Calling it from here as well made this always-live
    // hub the retainer of the whole `module` bucket (~130 KB in every
    // binary). The one runtime-internal path that reaches a `module` export
    // without an import, `MODULE_CJS` instance `.constructor`, is armed by the
    // instance constructor (`process::node_module::js_module_module_new`).
    let key = [callable_module_name, property_name].join("\0");
    if let Some(bits) = NATIVE_CALLABLE_EXPORTS.with(|c| c.borrow().get(&key).copied()) {
        return f64::from_bits(bits);
    }
    // The export's one callable, minted on its first read whichever init
    // reads it first: the SNAP census counts it as the runtime's.
    let _census = crate::snap_census::first_use();

    let method_bytes: &'static [u8] = property_name.as_bytes().to_vec().leak();
    let scope = crate::gc::RuntimeHandleScope::new();
    let ns = scope.root_nanbox_f64(js_create_native_module_namespace(
        callable_module_name.as_ptr(),
        callable_module_name.len(),
    ));
    // Export resolution already publishes the native class identity used by
    // instanceof and super. Carry that fact on the canonical constructor;
    // invocation must not resolve names again or consult a side table.
    let constructor_class =
        crate::native_payload::export_class_id(export_module_name, property_name).filter(|class| {
            matches!(
                *class,
                crate::native_class_ids::NET_SOCKET | crate::native_class_ids::NET_SERVER
            )
        });
    let info = if constructor_class.is_some() {
        &crate::closure::BOUND_NATIVE_CONSTRUCTOR_INFO
    } else {
        &crate::closure::BOUND_NATIVE_EXPORT_INFO
    };
    let captures = if constructor_class.is_some() {
        4
    } else {
        crate::object::native_module_dispatch::BOUND_EXPORT_CAPTURES
    };
    let closure = crate::closure::js_closure_alloc(info, captures);
    let closure = scope.root_raw_mut_ptr(closure);
    closure.with_mut_ptr(|c: *mut crate::closure::ClosureHeader| {
        crate::closure::js_closure_set_capture_f64(c, 0, ns.get_nanbox_f64());
    });
    closure.with_mut_ptr(|c: *mut crate::closure::ClosureHeader| {
        crate::closure::closure_set_capture_word(c, 1, method_bytes.as_ptr() as i64);
    });
    closure.with_mut_ptr(|c: *mut crate::closure::ClosureHeader| {
        crate::closure::closure_set_capture_word(c, 2, method_bytes.len() as i64);
    });
    if let Some(class) = constructor_class {
        closure.with_mut_ptr(|c: *mut crate::closure::ClosureHeader| {
            crate::closure::js_closure_set_capture_f64(c, 3, class as f64);
        });
    } else {
        closure.with_mut_ptr(|c: *mut crate::closure::ClosureHeader| unsafe {
            crate::object::native_module_dispatch::set_bound_export_target(c, callable_module_name)
        });
    }
    // A bound export declared `constructable = false` is born with the
    // per-instance bit; every other export's birth word has no bit to add.
    if bound_export_is_non_constructable(export_module_name, property_name) {
        closure.with_mut_ptr(|c: *mut crate::closure::ClosureHeader| {
            builtin_closure_metadata::publish_bound_export_birth(c as usize, false)
        });
    }
    #[cfg(test)]
    TEST_COLLECT_NATIVE_EXPORT_AFTER_ALLOC.with(|armed| {
        if armed.replace(false) {
            crate::gc::gc_collect_minor();
        }
    });
    let exposed_name = native_callable_export_display_name(export_module_name, property_name);
    closure.with_mut_ptr(|c: *mut crate::closure::ClosureHeader| {
        set_bound_native_closure_name(c, exposed_name);
    });
    if let Some(length) = native_callable_export_arity(export_module_name, property_name) {
        // Re-read: naming the closure allocates its name string, so the
        // address above can be stale for the address-keyed length table.
        closure.with_mut_ptr(|c: *mut crate::closure::ClosureHeader| {
            set_builtin_closure_length(c as usize, length);
        });
    }
    let value = scope.root_nanbox_f64(closure.with_mut_ptr(
        |c: *mut crate::closure::ClosureHeader| crate::value::js_nanbox_pointer(c as i64),
    ));

    if crate::process::worker_restrictions::worker_process_callable_disabled(
        module_name,
        property_name,
    ) {
        closure.with_mut_ptr(|c: *mut crate::closure::ClosureHeader| {
            crate::closure::closure_define_data_with_attrs(
                c as usize,
                "disabled",
                f64::from_bits(crate::value::TAG_TRUE),
                crate::object::PropertyAttrs::new(true, true, true),
            );
        });
    }

    // Publish the rooted constructor before resolving its children/parent.
    // Stream.Readable forms a cycle with its constructor parent;
    // recursive materialization must reuse this exact constructor shape.
    NATIVE_CALLABLE_EXPORTS.with(|c| {
        c.borrow_mut().insert(key, value.get_nanbox_u64());
    });

    // Per-module prototype/statics decoration, routed through the attach
    // registry (see `native_module_registry::nm_attach_lookup`): each
    // module's handler is registered by its `js_nm_install_<module>()`, and
    // this path is only reachable through that module's namespace — so a
    // binary links exactly the attach machinery of the modules it imports.
    if export_module_name == "perf_hooks" {
        // These constructors are also installed as globals during realm
        // bootstrap, before an explicit perf_hooks import necessarily arms the
        // optional module hook. Their prototypes are intrinsic constructor
        // state, so install them at this common callable-creation seam.
        unsafe {
            crate::perf_hook_slots::attach_perf_hooks_constructor(
                property_name,
                value.get_nanbox_f64(),
                crate::value::js_nanbox_get_pointer(value.get_nanbox_f64()) as usize,
            );
        }
    } else if export_module_name == "process" {
        let decorated = unsafe { nm_attach_process(property_name, value.get_nanbox_f64(), 0) };
        value.set_nanbox_f64(decorated);
    } else if export_module_name == "bun" && property_name == "plugin" {
        // Decorate once at creation so named imports, namespaces, and saved
        // Bun.plugin values share the same callable and clearAll property.
        crate::bun_hook_slots::decorate_bun_plugin(value.get_nanbox_f64());
    } else if let Some(attach) =
        super::super::native_module_registry::nm_attach_lookup(export_module_name)
    {
        // SAFETY: registry only ever holds the `nm_attach_*` handlers below.
        unsafe {
            attach(
                property_name,
                value.get_nanbox_f64(),
                crate::value::js_nanbox_get_pointer(value.get_nanbox_f64()) as usize,
            )
        };
    }

    // R-STDLIB-BIRTH: what the stdlib births with this export (its
    // prototype) exists from the export's first read on, whichever path
    // minted it. `value` is rooted across the birth.
    super::super::class_handles::native_export_born(
        export_module_name,
        property_name,
        value.get_nanbox_f64(),
    );
    // The sealed layout is the decorated constructor's. Reached by a run-time
    // key, the module can come without its handler: the bag stays ordinary.
    if super::super::native_module_registry::nm_attach_lookup(export_module_name).is_some() {
        crate::closure::native_constructor::seal(
            export_module_name,
            property_name,
            value.get_nanbox_f64(),
        );
    }
    value.get_nanbox_f64()
}

/// #6692: install `stream.pipeline[util.promisify.custom]` (or `.finished`'s)
/// pointing at the promise-based `stream/promises` export, matching Node. With
/// the hook present, `promisify(stream.pipeline)` resolves through
/// `custom_promisified_value` to the promise implementation instead of the
/// generic wrapper (whose appended callback the `promisify.custom`-aware caller
/// in `pi`'s bundled node-fetch never provides). `property_name` is `"pipeline"`
/// or `"finished"` — the matching `stream/promises` export name.
///
/// Returns the (possibly relocated) receiver value: the allocations below can
/// trigger a GC that evacuates the closure, and only the `scope` handle tracks
/// the move, so the caller must adopt the returned pointer.
fn attach_stream_promisify_custom(pipeline_value: f64, property_name: &str) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let target = scope.root_nanbox_f64(pipeline_value);
    let promise_impl = crate::node_submodules::stream_promises_export_callable(property_name);
    // The submodule may be unavailable (returns the `TAG_TRUE` sentinel); only
    // wire the hook when it resolved to a real callable closure, otherwise leave
    // the generic promisify fallback in place.
    let impl_bits = promise_impl.to_bits();
    let impl_addr = (impl_bits & crate::value::POINTER_MASK) as usize;
    if (impl_bits & crate::value::TAG_MASK) == crate::value::POINTER_TAG
        && crate::closure::is_closure_ptr(impl_addr)
    {
        let impl_handle = scope.root_nanbox_f64(promise_impl);
        let custom_symbol = crate::util_promisify::promisify_custom_symbol();
        let symbol_handle = scope.root_nanbox_f64(custom_symbol);
        unsafe {
            crate::symbol::js_object_set_symbol_property(
                target.get_nanbox_f64(),
                symbol_handle.get_nanbox_f64(),
                impl_handle.get_nanbox_f64(),
            );
        }
    }
    target.get_nanbox_f64()
}

/// `info` is the rest body's (`with_rest(fixed)`); `.length` is `length`.
fn async_hooks_static_method_value(
    info: *const crate::closure::JsFunctionInfo,
    name: &str,
    length: u32,
) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let closure = crate::closure::js_closure_alloc(info, 0);
    if closure.is_null() {
        return f64::from_bits(crate::value::TAG_UNDEFINED);
    }
    let closure_handle = scope.root_raw_mut_ptr(closure);
    closure_handle.with_mut_ptr::<crate::closure::ClosureHeader, _>(|closure_handle_ptr| {
        set_bound_native_closure_name(closure_handle_ptr, name)
    });
    closure_handle.with_mut_ptr::<crate::closure::ClosureHeader, _>(|closure_handle_ptr| {
        set_builtin_closure_length(closure_handle_ptr as usize, length)
    });
    closure_handle.with_mut_ptr::<crate::closure::ClosureHeader, _>(|closure_handle_ptr| {
        set_builtin_closure_non_constructable(closure_handle_ptr as usize)
    });
    closure_handle.with_mut_ptr::<crate::closure::ClosureHeader, _>(|closure_handle_ptr| {
        crate::value::js_nanbox_pointer(closure_handle_ptr as i64)
    })
}

extern "C" fn fs_namespace_descriptor_getter_thunk(
    closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    unsafe {
        let property_ptr = crate::closure::js_closure_get_capture_ptr(closure, 0) as *const u8;
        let property_len = crate::closure::js_closure_get_capture_ptr(closure, 1) as usize;
        // A restored descriptor must resolve the builtin value, not consult its
        // own accessor override and recursively invoke this getter again.
        native_module_property_by_name_impl(b"fs".as_ptr(), 2, property_ptr, property_len, false)
    }
}

extern "C" fn fs_namespace_descriptor_setter_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    _value: f64,
) -> f64 {
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

pub(crate) fn fs_namespace_descriptor_getter_value(property_name: &str) -> f64 {
    let key = format!("fs\0get\0{property_name}");
    if let Some(bits) = NATIVE_MODULE_ACCESSOR_EXPORTS.with(|c| c.borrow().get(&key).copied()) {
        return f64::from_bits(bits);
    }

    let property_bytes: &'static [u8] = property_name.as_bytes().to_vec().leak();
    let func_ptr = crate::fn_info!(#[realm(realm_decl! { "node:fs.default.FileReadStream.<get>", effects = { stores(fresh); returns(native("node:fs.FileReadStream")) }, capture = property_key; "node:fs.default.FileWriteStream.<get>", effects = { stores(fresh); returns(native("node:fs.FileWriteStream")) }, capture = property_key; "node:fs.default.ReadStream.<get>", effects = { stores(fresh); returns(native("node:fs.FileReadStream")) }, capture = property_key; "node:fs.default.Utf8Stream.<get>", effects = { stores(fresh); returns(native("node:fs.Utf8Stream")) }, capture = property_key; "node:fs.default.WriteStream.<get>", effects = { stores(fresh); returns(native("node:fs.FileWriteStream")) }, capture = property_key; "node:fs.default.promises.<get>", effects = { stores(fresh); returns(namespace("node:fs.promises")) }, capture = property_key, spec = {name = "get"}, emit = metadata(realm_fs_promises_get_name); })] export crate::object::native_module::callable_exports::fs_namespace_descriptor_getter_thunk, 0; with_declared(0), with_flags(crate::closure::FN_NON_CONSTRUCTOR));
    let closure = crate::closure::js_closure_alloc(func_ptr, 2);
    crate::closure::closure_set_capture_word(closure, 0, property_bytes.as_ptr() as i64);
    crate::closure::closure_set_capture_word(closure, 1, property_bytes.len() as i64);
    let name = if property_name == "promises" {
        realm_fs_promises_get_name!(name).to_string()
    } else {
        format!("get {property_name}")
    };
    set_bound_native_closure_name(closure, &name);
    let value = crate::value::js_nanbox_pointer(closure as i64);

    NATIVE_MODULE_ACCESSOR_EXPORTS.with(|c| {
        c.borrow_mut().insert(key, value.to_bits());
    });
    value
}

pub(crate) fn fs_namespace_descriptor_setter_value(property_name: &str) -> f64 {
    let key = format!("fs\0set\0{property_name}");
    if let Some(bits) = NATIVE_MODULE_ACCESSOR_EXPORTS.with(|c| c.borrow().get(&key).copied()) {
        return f64::from_bits(bits);
    }

    let func_ptr = crate::fn_info!(#[realm(realm_decl! { "node:fs.default.FileReadStream.<set>"; "node:fs.default.FileWriteStream.<set>"; "node:fs.default.ReadStream.<set>"; "node:fs.default.WriteStream.<set>"; })] export crate::object::native_module::callable_exports::fs_namespace_descriptor_setter_thunk, 1; with_declared(1), with_flags(crate::closure::FN_NON_CONSTRUCTOR));
    let closure = crate::closure::js_closure_alloc(func_ptr, 0);
    let name = format!("set {property_name}");
    set_bound_native_closure_name(closure, &name);
    let value = crate::value::js_nanbox_pointer(closure as i64);

    NATIVE_MODULE_ACCESSOR_EXPORTS.with(|c| {
        c.borrow_mut().insert(key, value.to_bits());
    });
    value
}

/// The EventEmitter method names `node:cluster`'s default import exposes
/// (#3687). Kept narrow so a typo'd `cluster.foo` still reads `undefined`.
pub(crate) fn is_cluster_emitter_method(prop: &str) -> bool {
    matches!(
        prop,
        "on" | "addListener"
            | "once"
            | "prependListener"
            | "prependOnceListener"
            | "off"
            | "removeListener"
            | "removeAllListeners"
            | "emit"
            | "eventNames"
            | "listenerCount"
            | "listeners"
            | "rawListeners"
            | "getMaxListeners"
            | "setMaxListeners"
    )
}

pub(super) fn native_callable_export_display_name<'a>(module: &str, prop: &'a str) -> &'a str {
    if module == "fs" {
        match prop {
            "_toUnixTimestamp" => realm_native_fs_toUnixTimestamp_metadata!(name),
            "Stats" => realm_native_fs_Stats_metadata!(name),
            _ => prop,
        }
    } else if module == "sqlite" {
        // node 26: the classes are `Database` / `Statement`; `DatabaseSync`
        // and `StatementSync` are aliases of them.
        match prop {
            "DatabaseSync" => "Database",
            "StatementSync" => "Statement",
            _ => prop,
        }
    } else {
        match (module, prop) {
            ("url", "parse") => realm_native_url_parse_metadata!(name),
            ("url", "resolve") => realm_native_url_resolve_metadata!(name),
            ("url", "resolveObject") => realm_native_url_resolveObject_metadata!(name),
            ("http", "_connectionListener") => realm_native_http_connectionListener_metadata!(name),
            ("module", "runMain") => realm_native_module_runMain_metadata!(name),
            ("process", "hrtime.bigint") => "bigint",
            _ => prop,
        }
    }
}

extern "C" fn buffer_constructor_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    value: f64,
    encoding_or_offset: f64,
    length: f64,
) -> f64 {
    // Node's deprecated `Buffer(value, ..)`: a size, or `Buffer.from`.
    let buf = if crate::value::JSValue::from_bits(value.to_bits()).is_number() {
        if crate::value::JSValue::from_bits(encoding_or_offset.to_bits()).is_any_string() {
            crate::validators::throw_invalid_arg_type("string", "of type string", value);
        }
        crate::buffer::js_buffer_alloc(crate::buffer::js_buffer_validate_size(value), 0)
    } else {
        crate::buffer::js_buffer_from_args(value, encoding_or_offset, length)
    };
    crate::value::js_nanbox_pointer(buf as i64)
}

/// `Buffer.prototype.toString(encoding, start, end)` as a value
/// (`Buffer.prototype.toString.call(buf, ..)`): the decode `buf.toString(..)`
/// runs, on a Buffer or a plain `Uint8Array` (Node decodes any Uint8Array
/// receiver's bytes). Any other receiver throws Node's TypeError
/// (`argument must be a buffer`). Node also decodes the other typed arrays
/// and (without arguments) a DataView; perry throws there.
pub(crate) extern "C" fn buffer_prototype_to_string(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    args: *const f64,
    argc: usize,
) -> f64 {
    let this_bits = this.bits();
    let addr = (this_bits & crate::value::POINTER_MASK) as usize;
    if !(crate::value::JSValue::from_bits(this_bits).is_pointer()
        && addr != 0
        && crate::buffer::is_uint8_view_buffer(addr))
    {
        crate::collection_iter::throw_type_error("argument must be a buffer");
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let _receiver = scope.root_nanbox_f64(f64::from_bits(this.bits()));
    let _buffer = unsafe { scope.hold_buffer(args, argc) };
    let args = unsafe { scope.root_args_raw(args, argc) };
    unsafe {
        crate::object::buffer_dispatch::buffer_to_string_call(
            addr as *mut crate::buffer::BufferHeader,
            args,
        )
    }
}

/// A builtin `Buffer.prototype` member called with an explicit `this`
/// (`Buffer.prototype.copy.call(src, dst)`, `.apply`, `.bind`,
/// `Reflect.apply`): the member's name is its closure's capture 0 (its index
/// in `BUFFER_PROTOTYPE_METHODS`), the receiver must be a `Uint8Array` view
/// (a Buffer, a plain `Uint8Array` or a subclass instance; anything else is
/// Node's TypeError), and the body is the builtin method of that name. The
/// member was chosen by the caller, so the receiver's prototype chain is not
/// consulted again.
extern "C" fn buffer_prototype_method_thunk(
    closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    args: *const f64,
    argc: usize,
) -> f64 {
    let index = crate::closure::js_closure_get_capture_f64(closure, 0) as usize;
    let Some((method, _)) = BUFFER_PROTOTYPE_METHODS.get(index) else {
        return f64::from_bits(crate::value::TAG_UNDEFINED);
    };
    let this_bits = this.bits();
    let addr = (this_bits & crate::value::POINTER_MASK) as usize;
    if !(crate::value::JSValue::from_bits(this_bits).is_pointer()
        && addr != 0
        && crate::buffer::is_uint8_view_buffer(addr))
    {
        crate::collection_iter::throw_type_error(
            "The \"this\" argument must be an instance of Buffer or Uint8Array.",
        );
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let _receiver = scope.root_nanbox_f64(f64::from_bits(this.bits()));
    let _buffer = unsafe { scope.hold_buffer(args, argc) };
    let args = unsafe { scope.root_args_raw(args, argc) };
    // The search methods keep `Buffer.prototype`'s arguments on a plain
    // `Uint8Array` receiver too.
    if matches!(*method, "indexOf" | "lastIndexOf" | "includes") {
        return unsafe { crate::object::buffer_dispatch::node_buffer_search(addr, method, args) };
    }
    // The [[Get]] that produced this closure already passed the receiver's
    // own members, so the body runs without consulting them again.
    unsafe {
        crate::object::buffer_dispatch::dispatch_builtin_buffer_body(addr, method, args, false)
            .unwrap_or_else(|| crate::object::buffer_dispatch::throw_missing(method))
    }
}

/// `this` for a `Buffer.prototype.offset`/`.parent` accessor read, resolved
/// from the getter's `this` argument (the same mechanism `require_webcrypto_this` in
/// `ctor_thunks.rs` uses for Web Crypto getters). `None` for a non-buffer
/// receiver — Node's real getters answer `undefined` rather than throwing
/// (`isInstance(this, Buffer) ? … : undefined`), and ordinary Buffer/typed-
/// array instance reads never reach this getter at all (they resolve
/// `.offset`/`.parent` directly — see `get_field_by_name_tail.rs`); this only
/// matters for reflection (`Object.getOwnPropertyDescriptor(Buffer.prototype,
/// "offset").get.call(x)`) and enumeration.
fn buffer_prototype_this_addr(this: crate::closure::JsThis) -> Option<usize> {
    let this_bits = this.bits();
    let jv = crate::value::JSValue::from_bits(this_bits);
    if !jv.is_pointer() {
        return None;
    }
    let addr = (this_bits & crate::value::POINTER_MASK) as usize;
    if addr == 0 || crate::buffer::js_buffer_is_buffer(addr as i64) == 0 {
        return None;
    }
    Some(addr)
}

/// #10426: `Buffer.prototype.parent` — deprecated legacy alias for
/// `.buffer` (the backing `ArrayBuffer`), still a real own accessor on
/// Node's `Buffer.prototype`.
extern "C" fn buffer_prototype_parent_getter_thunk(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
) -> f64 {
    match buffer_prototype_this_addr(this) {
        Some(addr) => {
            crate::value::js_nanbox_pointer(crate::buffer::buffer_backing_array_buffer(addr) as i64)
        }
        None => f64::from_bits(crate::value::TAG_UNDEFINED),
    }
}

/// #10426: `Buffer.prototype.offset` — deprecated legacy alias for
/// `.byteOffset`, still a real own accessor on Node's `Buffer.prototype`.
extern "C" fn buffer_prototype_offset_getter_thunk(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
) -> f64 {
    match buffer_prototype_this_addr(this) {
        Some(addr) => crate::buffer::buffer_byte_offset(addr) as f64,
        None => f64::from_bits(crate::value::TAG_UNDEFINED),
    }
}

/// Install a `Buffer.prototype` accessor (`offset`/`parent`) — `{
/// enumerable: true, configurable: false }`, matching Node's
/// `ObjectDefineProperty(Buffer.prototype, name, { enumerable: true, get()
/// {…} })` (no `configurable: true`, so it defaults false). Mirrors
/// `install_webcrypto_proto_getter`'s shape for a `*mut ObjectHeader` proto.
fn install_buffer_prototype_getter(
    proto_obj: *mut ObjectHeader,
    name: &str,
    info: *const crate::closure::JsFunctionInfo,
) {
    if proto_obj.is_null() {
        return;
    }
    let closure = crate::closure::js_closure_alloc(info, 0);
    let value = if closure.is_null() {
        f64::from_bits(crate::value::TAG_UNDEFINED)
    } else {
        set_bound_native_closure_name(closure, &format!("get {name}"));
        crate::value::js_nanbox_pointer(closure as i64)
    };
    let key = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
    js_object_set_field_by_name(proto_obj, key, f64::from_bits(crate::value::TAG_UNDEFINED));
    super::set_builtin_accessor_descriptor(
        proto_obj as usize,
        name.to_string(),
        super::AccessorDescriptor {
            get: value.to_bits(),
            set: 0,
        },
        super::PropertyAttrs::new(true, true, false),
    );
}

const BUFFER_STATIC_METHODS: &[&str] = &[
    "from",
    "alloc",
    "allocUnsafe",
    "allocUnsafeSlow",
    "concat",
    "of",
    "isBuffer",
    "isEncoding",
    "byteLength",
    "compare",
    "copyBytesFrom",
];

/// Node's actual `Buffer.prototype` own-property surface — checked
/// property-by-property against `Object.getOwnPropertyNames(Buffer.prototype)`
/// on Node 26.5.1 (96 names there; 93 real callable methods here, plus
/// `constructor` and the `offset`/`parent` accessors installed separately
/// below = 96). The full list matters to code that walks the prototype: mysql2 sizes
/// every outgoing packet by no-op'ing the write methods of a zero-length Buffer
/// (`for (const k in Buffer.prototype) if (typeof mock[k] === "function") mock[k] = noop`),
/// so a write method missing from the list (`writeUInt32LE`) stays live, writes into the
/// empty measuring buffer, and kills the MySQL handshake with RangeError [ERR_OUT_OF_RANGE].
///
/// #10426: this list is DELIBERATELY NOT the same as
/// `buffer_dispatch::is_buffer_method_name`, and must not be generated from it.
/// `is_buffer_method_name` answers a different question — "does
/// a property read on a Buffer *instance* need to synthesize a bound-method
/// closure" — and is deliberately broad: it also recognizes names Buffer
/// instances answer only by INHERITANCE (`Uint8Array.prototype.at`/`set`/
/// `entries`/`keys`/`values`/`copyWithin`/`toBase64`/`toHex`/`setFromBase64`/
/// `setFromHex`), by DataView accessors on a DataView-marked buffer
/// (`getInt32`/`setFloat64`/…), and by `Object.prototype`
/// (`hasOwnProperty`/`isPrototypeOf`/`propertyIsEnumerable`/`valueOf`) so
/// duck-type probes on an INSTANCE keep working (see that table's own
/// comments). None of those belong on `Buffer.prototype` itself as OWN
/// properties — Node inherits them further up the chain, or in the DataView case has them
/// only on `DataView.prototype` — so installing this list from
/// that one would add 36 names Node never puts here.
///
/// Each name carries the `length` Node reports for it: the members share one
/// native body, whose arity cannot supply it.
const BUFFER_PROTOTYPE_METHODS: &[(&str, u32)] = &[
    ("toString", 3),
    ("inspect", 2),
    ("slice", 2),
    ("subarray", 2),
    ("copy", 4),
    ("write", 4),
    ("toJSON", 0),
    ("fill", 4),
    ("equals", 1),
    ("compare", 5),
    ("indexOf", 4),
    ("lastIndexOf", 4),
    ("includes", 4),
    ("swap16", 0),
    ("swap32", 0),
    ("swap64", 0),
    ("toLocaleString", 3),
    ("readUInt8", 1),
    ("readUint8", 1),
    ("readInt8", 1),
    ("readUInt16BE", 1),
    ("readUint16BE", 1),
    ("readUInt16LE", 1),
    ("readUint16LE", 1),
    ("readInt16BE", 1),
    ("readInt16LE", 1),
    ("readUInt32BE", 1),
    ("readUint32BE", 1),
    ("readUInt32LE", 1),
    ("readUint32LE", 1),
    ("readInt32BE", 1),
    ("readInt32LE", 1),
    ("readFloatBE", 0),
    ("readFloatLE", 0),
    ("readDoubleBE", 0),
    ("readDoubleLE", 0),
    ("readBigInt64BE", 0),
    ("readBigInt64LE", 0),
    ("readBigUInt64BE", 0),
    ("readBigUint64BE", 0),
    ("readBigUInt64LE", 0),
    ("readBigUint64LE", 0),
    ("readUIntBE", 2),
    ("readUintBE", 2),
    ("readUIntLE", 2),
    ("readUintLE", 2),
    ("readIntBE", 2),
    ("readIntLE", 2),
    ("writeUInt8", 1),
    ("writeUint8", 1),
    ("writeInt8", 1),
    ("writeUInt16BE", 1),
    ("writeUint16BE", 1),
    ("writeUInt16LE", 1),
    ("writeUint16LE", 1),
    ("writeInt16BE", 1),
    ("writeInt16LE", 1),
    ("writeUInt32BE", 1),
    ("writeUint32BE", 1),
    ("writeUInt32LE", 1),
    ("writeUint32LE", 1),
    ("writeInt32BE", 1),
    ("writeInt32LE", 1),
    ("writeFloatBE", 1),
    ("writeFloatLE", 1),
    ("writeDoubleBE", 1),
    ("writeDoubleLE", 1),
    ("writeBigInt64BE", 1),
    ("writeBigInt64LE", 1),
    ("writeBigUInt64BE", 1),
    ("writeBigUint64BE", 1),
    ("writeBigUInt64LE", 1),
    ("writeBigUint64LE", 1),
    ("writeUIntBE", 3),
    ("writeUintBE", 3),
    ("writeUIntLE", 3),
    ("writeUintLE", 3),
    ("writeIntBE", 3),
    ("writeIntLE", 3),
    ("asciiSlice", 2),
    ("asciiWrite", 3),
    ("base64Slice", 2),
    ("base64Write", 3),
    ("base64urlSlice", 2),
    ("base64urlWrite", 3),
    ("hexSlice", 2),
    ("hexWrite", 3),
    ("latin1Slice", 2),
    ("latin1Write", 3),
    ("ucs2Slice", 2),
    ("ucs2Write", 3),
    ("utf8Slice", 2),
    ("utf8Write", 3),
];

/// Index of `name` in `BUFFER_PROTOTYPE_METHODS`, if it is an own builtin
/// member of `Buffer.prototype`.
pub(super) fn buffer_prototype_method_index(name: &str) -> Option<usize> {
    BUFFER_PROTOTYPE_METHODS
        .iter()
        .position(|&(member, _)| member == name)
}

/// Is `name` an own builtin member of `Buffer.prototype`
/// (`BUFFER_PROTOTYPE_METHODS`)?
pub(crate) fn is_buffer_prototype_member(name: &str) -> bool {
    buffer_prototype_method_index(name).is_some()
}

/// Is `value` the very function the realm installed as
/// `Buffer.prototype.<name>`? Only the realm makes closures of these bodies,
/// and a thunk's capture 0 says which member it was born as.
pub(crate) fn is_born_buffer_method(value: crate::value::JSValue, name: &str) -> bool {
    if buffer_prototype_thunk_method(value) == Some(name) {
        return true;
    }
    // `toString` has a body of its own.
    name == "toString"
        && value.is_pointer()
        && crate::closure::is_closure_ptr(value.as_pointer::<u8>() as usize)
        && crate::closure::js_closure_get_func(value.as_pointer())
            == buffer_prototype_to_string as *const u8
}

/// The builtin `Buffer.prototype` method `value` is, when it is a closure of
/// the shared [`buffer_prototype_method_thunk`]: the member its capture 0
/// names, whatever property it is now stored under.
pub(crate) fn buffer_prototype_thunk_method(value: crate::value::JSValue) -> Option<&'static str> {
    if !value.is_pointer() {
        return None;
    }
    let addr = value.as_pointer::<u8>() as usize;
    let header = unsafe { crate::value::addr_class::try_read_gc_header(addr) }?;
    let closure = addr as *const crate::closure::ClosureHeader;
    if header.obj_type != crate::gc::GC_TYPE_CLOSURE
        || crate::closure::js_closure_get_func(closure)
            != buffer_prototype_method_thunk as *const u8
    {
        return None;
    }
    let index = crate::closure::js_closure_get_capture_f64(closure, 0) as usize;
    BUFFER_PROTOTYPE_METHODS.get(index).map(|&(name, _)| name)
}

const ASSERT_PROTOTYPE_METHODS: &[&str] = &[
    "fail",
    "ok",
    "equal",
    "notEqual",
    "deepEqual",
    "notDeepEqual",
    "deepStrictEqual",
    "notDeepStrictEqual",
    "strictEqual",
    "notStrictEqual",
    "partialDeepStrictEqual",
    "throws",
    "rejects",
    "doesNotThrow",
    "doesNotReject",
    "ifError",
    "match",
    "doesNotMatch",
];

/// Materialize Node's CommonJS `assert` export: a callable alias for `ok`
/// carrying the rest of the assert namespace as properties. Static ESM
/// namespace imports stay ordinary namespace objects; this shape is used by
/// dynamic `require` / `module.createRequire` resolution (#4975).
pub(crate) fn assert_cjs_export_value(module_name: &str) -> f64 {
    let module_name = if module_name == "assert/strict" {
        "assert/strict"
    } else {
        "assert"
    };
    let scope = crate::gc::RuntimeHandleScope::new();
    let callable = scope.root_nanbox_f64(bound_native_callable_export_value(module_name, "ok"));
    // The `ok` cell is shared, so its members are installed once: a later read
    // must not overwrite what the program assigned. `default` is set last.
    let ok = crate::value::JSValue::from_bits(callable.get_nanbox_f64().to_bits())
        .as_pointer::<crate::closure::ClosureHeader>() as usize;
    if crate::closure::closure_has_own_dynamic_prop(ok, "default") {
        return callable.get_nanbox_f64();
    }

    for method in ASSERT_PROTOTYPE_METHODS {
        let method_value = bound_native_callable_export_value(module_name, method);
        let closure = crate::value::JSValue::from_bits(callable.get_nanbox_f64().to_bits())
            .as_pointer::<crate::closure::ClosureHeader>() as usize;
        crate::closure::closure_set_dynamic_prop(closure, method, method_value);
    }

    let strict = if module_name == "assert/strict" {
        callable.get_nanbox_f64()
    } else {
        assert_cjs_export_value("assert/strict")
    };
    let closure = crate::value::JSValue::from_bits(callable.get_nanbox_f64().to_bits())
        .as_pointer::<crate::closure::ClosureHeader>() as usize;
    crate::closure::closure_set_dynamic_prop(closure, "strict", strict);
    // The constructors are the `assert` module's own, shared by `assert/strict`.
    let constructors: [(&str, extern "C" fn(i32) -> f64); 2] = [
        ("AssertionError", super::assert_assertion_error_export),
        ("Assert", super::assert_assert_export),
    ];
    for (constructor, export) in constructors {
        let value = export(0);
        let closure = crate::value::JSValue::from_bits(callable.get_nanbox_f64().to_bits())
            .as_pointer::<crate::closure::ClosureHeader>() as usize;
        crate::closure::closure_set_dynamic_prop(closure, constructor, value);
    }
    crate::closure::closure_set_dynamic_prop(ok, "default", callable.get_nanbox_f64());
    callable.get_nanbox_f64()
}

/// `assert.AssertionError.prototype`: `constructor`, and `Error.prototype` as
/// its [[Prototype]] (node: `class AssertionError extends Error`). Every
/// AssertionError, thrown by an assert helper or constructed, is born linked
/// to this object, so `instanceof Error` / `instanceof AssertionError` are
/// answered by the prototype chain.
fn attach_assertion_error_prototype(constructor_value: f64) {
    let constructor_js = JSValue::from_bits(constructor_value.to_bits());
    if !constructor_js.is_pointer() {
        return;
    }
    let closure = constructor_js.as_pointer::<crate::closure::ClosureHeader>() as usize;
    if closure == 0 {
        return;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let constructor = scope.root_nanbox_f64(constructor_value);
    // `%Error%`, not the global binding: node's AssertionError extends the
    // realm's original Error whatever `globalThis.Error` holds.
    let error = scope.root_nanbox_f64(crate::object::builtin_constructor_value("Error"));
    let error_prototype = {
        scope.root_nanbox_f64(unsafe {
            crate::value::js_dynamic_object_get_property(
                error.get_nanbox_f64(),
                b"prototype".as_ptr().cast(),
                9,
            )
        })
    };
    let proto = scope.root_raw_mut_ptr(crate::realm_decl! { birth js_object_alloc(0, 0); realm { "node:assert.AssertionError.prototype", members = { constructor; toString; }; } });
    if proto.get_raw_mut_ptr::<ObjectHeader>().is_null() {
        return;
    }
    if JSValue::from_bits(error_prototype.get_nanbox_f64().to_bits()).is_pointer() {
        proto.with_mut_ptr::<ObjectHeader, _>(|proto_ptr| {
            crate::object::prototype_chain::object_set_static_prototype(
                proto_ptr as usize,
                error_prototype.get_nanbox_u64(),
            )
        });
    }
    let key = "constructor";
    let constructor_key = crate::string::js_string_from_bytes(key.as_ptr(), key.len() as u32);
    proto.with_mut_ptr::<ObjectHeader, _>(|proto_ptr| {
        super::define_builtin_data_property(
            proto_ptr,
            constructor_key,
            constructor.get_nanbox_f64(),
            key.to_string(),
            super::PropertyAttrs::new(true, false, true),
        )
    });
    // node: `AssertionError.prototype.toString()` is
    // `${this.name} [${this.code}]: ${this.message}`.
    let to_string = scope.root_nanbox_f64(async_hooks_static_method_value(
        crate::fn_info!(#[realm("node:assert.AssertionError.prototype.toString")] export crate::object::assert::js_assert_assertion_error_to_string, 0),
        "toString",
        0,
    ));
    let key = "toString";
    let to_string_key = crate::string::js_string_from_bytes(key.as_ptr(), key.len() as u32);
    proto.with_mut_ptr::<ObjectHeader, _>(|proto_ptr| {
        super::define_builtin_data_property(
            proto_ptr,
            to_string_key,
            to_string.get_nanbox_f64(),
            key.to_string(),
            super::PropertyAttrs::new(true, false, true),
        )
    });
    let proto_value = proto.with_mut_ptr::<ObjectHeader, _>(|proto_ptr| {
        crate::value::js_nanbox_pointer(proto_ptr as i64)
    });
    let closure = JSValue::from_bits(constructor.get_nanbox_f64().to_bits())
        .as_pointer::<crate::closure::ClosureHeader>() as usize;
    crate::closure::closure_set_dynamic_prop(closure, "prototype", proto_value);
    super::set_builtin_property_attrs(
        closure,
        "prototype".to_string(),
        super::PropertyAttrs::new(false, false, false),
    );
    // The constructor's own [[Prototype]] is `Error` (statics and
    // `Object.getPrototypeOf(AssertionError) === Error`).
    if JSValue::from_bits(error.get_nanbox_f64().to_bits()).is_pointer() {
        let closure = JSValue::from_bits(constructor.get_nanbox_f64().to_bits())
            .as_pointer::<crate::closure::ClosureHeader>() as usize;
        crate::closure::closure_set_static_prototype(closure, error.get_nanbox_u64());
    }
}

fn attach_assert_prototype(constructor_value: f64) {
    let constructor_js = JSValue::from_bits(constructor_value.to_bits());
    if !constructor_js.is_pointer() {
        return;
    }
    let closure = constructor_js.as_pointer::<crate::closure::ClosureHeader>() as usize;
    if closure == 0 {
        return;
    }

    let proto = crate::realm_decl! { birth js_object_alloc(0, 0); realm { "node:assert.Assert.prototype", members = { constructor; fail = ref("node:assert.fail"); ok = ref("node:assert.default"); equal = ref("node:assert.equal"); notEqual = ref("node:assert.notEqual"); deepEqual = ref("node:assert.deepEqual"); notDeepEqual = ref("node:assert.notDeepEqual"); deepStrictEqual = ref("node:assert.deepStrictEqual"); notDeepStrictEqual = ref("node:assert.notDeepStrictEqual"); strictEqual = ref("node:assert.strictEqual"); notStrictEqual = ref("node:assert.notStrictEqual"); partialDeepStrictEqual = ref("node:assert.partialDeepStrictEqual"); throws = ref("node:assert.throws"); rejects = ref("node:assert.rejects"); doesNotThrow = ref("node:assert.doesNotThrow"); doesNotReject = ref("node:assert.doesNotReject"); ifError = ref("node:assert.ifError"); match = ref("node:assert.match"); doesNotMatch = ref("node:assert.doesNotMatch"); }; } };
    if proto.is_null() {
        return;
    }

    let constructor = "constructor";
    let constructor_key =
        crate::string::js_string_from_bytes(constructor.as_ptr(), constructor.len() as u32);
    super::define_builtin_data_property(
        proto,
        constructor_key,
        constructor_value,
        constructor.to_string(),
        super::PropertyAttrs::new(true, false, true),
    );

    for method in ASSERT_PROTOTYPE_METHODS {
        let method_value = bound_native_callable_export_value("assert", method);
        let key = crate::string::js_string_from_bytes(method.as_ptr(), method.len() as u32);
        super::define_builtin_data_property(
            proto,
            key,
            method_value,
            (*method).to_string(),
            super::PropertyAttrs::new(true, false, true),
        );
    }

    let proto_value = crate::value::js_nanbox_pointer(proto as i64);
    crate::closure::closure_set_dynamic_prop(closure, "prototype", proto_value);
    super::set_builtin_property_attrs(
        closure,
        "prototype".to_string(),
        super::PropertyAttrs::new(true, false, false),
    );
}

fn attach_crypto_key_object_shape(closure_addr: usize, constructor_value: f64) {
    // The export and a key that is made first both attach it. A program can
    // delete `from`, but not `prototype`.
    let prototype = crate::closure::closure_get_dynamic_prop(closure_addr, "prototype");
    if prototype.to_bits() != crate::value::TAG_UNDEFINED {
        return;
    }
    // Raw locals stay stable across the allocating installs below.
    let _no_move = crate::gc::GcSuppressScope::new();
    // Its own body: a program that names only `KeyObject` installs no crypto
    // dispatch bucket for a generic one to call.
    let from_value =
        super::static_exports::js_native_export_63727970746f2e4b65794f626a656374_66726f6d(0);
    crate::closure::closure_set_dynamic_prop(closure_addr, "from", from_value);
    super::set_builtin_property_attrs(
        closure_addr,
        "from".to_string(),
        super::PropertyAttrs::new(true, false, true),
    );

    let proto = crate::realm_decl! { birth js_object_alloc(0, 0); realm { "node:crypto.KeyObject.prototype", members = { constructor; type = accessor(get = "node:crypto.KeyObject.prototype.type.<get>"); toCryptoKey; equals; [Symbol.toStringTag] = "KeyObject"; }; } };
    if proto.is_null() {
        return;
    }
    let constructor = "constructor";
    let constructor_key =
        crate::string::js_string_from_bytes(constructor.as_ptr(), constructor.len() as u32);
    super::define_builtin_data_property(
        proto,
        constructor_key,
        constructor_value,
        constructor.to_string(),
        super::PropertyAttrs::new(true, false, true),
    );

    crate::key_object::install_base_prototype(proto);

    let proto_value = crate::value::js_nanbox_pointer(proto as i64);
    crate::closure::closure_set_dynamic_prop(closure_addr, "prototype", proto_value);
    super::set_builtin_property_attrs(
        closure_addr,
        "prototype".to_string(),
        super::PropertyAttrs::new(true, false, false),
    );
}

extern "C" fn x509_issuer_certificate_getter_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

fn attach_crypto_x509_certificate_shape(closure_addr: usize, constructor_value: f64) {
    let proto = crate::realm_decl! { birth js_object_alloc(0, 0); realm { "node:crypto.X509Certificate.prototype", members = { constructor; issuerCertificate = accessor(get = "node:crypto.X509Certificate.prototype.issuerCertificate.<get>"); }; } };
    if proto.is_null() {
        return;
    }
    let constructor = "constructor";
    let constructor_key =
        crate::string::js_string_from_bytes(constructor.as_ptr(), constructor.len() as u32);
    super::define_builtin_data_property(
        proto,
        constructor_key,
        constructor_value,
        constructor.to_string(),
        super::PropertyAttrs::new(true, false, true),
    );

    unsafe {
        let getter = crate::closure::js_closure_alloc(
            crate::fn_info!(#[realm("node:crypto.X509Certificate.prototype.issuerCertificate.<get>", provider = intrinsic_closure, effects = { returns(prim(undefined)) })] export crate::object::native_module::callable_exports::x509_issuer_certificate_getter_thunk, 0; with_name("get issuerCertificate"), with_declared(0), with_flags(crate::closure::FN_NON_CONSTRUCTOR)),
            0,
        );
        if !getter.is_null() {
            let getter_bits = crate::value::js_nanbox_pointer(getter as i64).to_bits();
            super::object_ops::install_builtin_getter(proto, "issuerCertificate", getter_bits);
        }
    }

    let proto_value = crate::value::js_nanbox_pointer(proto as i64);
    crate::closure::closure_set_dynamic_prop(closure_addr, "prototype", proto_value);
    super::set_builtin_property_attrs(
        closure_addr,
        "prototype".to_string(),
        super::PropertyAttrs::new(true, false, false),
    );
}

pub(crate) fn native_string_value(value: &str) -> f64 {
    let ptr = crate::string::js_string_from_bytes(value.as_ptr(), value.len() as u32);
    f64::from_bits(JSValue::string_ptr(ptr).bits())
}

fn native_bool_value(value: bool) -> f64 {
    f64::from_bits(JSValue::bool(value).bits())
}

fn native_object_value(obj: *mut ObjectHeader) -> f64 {
    crate::value::js_nanbox_pointer(obj as i64)
}

fn native_set_field(obj: *mut ObjectHeader, name: &str, value: f64) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let obj = scope.root_nanbox_f64(native_object_value(obj));
    let value = scope.root_nanbox_f64(value);
    let key = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
    js_object_set_field_by_name(
        crate::value::js_nanbox_get_pointer(obj.get_nanbox_f64()) as *mut ObjectHeader,
        key,
        value.get_nanbox_f64(),
    );
}

fn native_color_tuple(open: i32, close: i32) -> f64 {
    let arr = crate::array::js_array_alloc_with_length(2);
    crate::array::js_array_set_f64(arr, 0, open as f64);
    crate::array::js_array_set_f64(arr, 1, close as f64);
    f64::from_bits(JSValue::array_ptr(arr).bits())
}

fn util_inspect_custom_symbol() -> f64 {
    unsafe { crate::symbol::js_symbol_for(native_string_value("nodejs.util.inspect.custom")) }
}

/// `inspect.defaultOptions`, unless nothing has read it yet: then no program
/// has changed it.
pub(crate) fn util_inspect_default_options_if_made() -> Option<f64> {
    let bits = UTIL_INSPECT_DEFAULT_OPTIONS.with(|slot| slot.get());
    (bits != 0).then(|| f64::from_bits(bits))
}

pub(crate) fn util_inspect_default_options_value() -> f64 {
    UTIL_INSPECT_DEFAULT_OPTIONS.with(|slot| {
        let bits = slot.get();
        if bits != 0 {
            return f64::from_bits(bits);
        }

        crate::realm_decl! { object "node:sys.inspect.defaultOptions", obj;
        "showHidden" => boolean(false);
        "depth" => number(2.0);
        "colors" => boolean(false);
        "customInspect" => boolean(true);
        "showProxy" => boolean(false);
        "maxArrayLength" => number(100.0);
        "maxStringLength" => number(10000.0);
        "breakLength" => number(80.0);
        "compact" => number(3.0);
        "sorted" => boolean(false);
        "getters" => boolean(false);
        "numericSeparator" => boolean(false); }

        let value = native_object_value(obj);
        slot.set(value.to_bits());
        value
    })
}

pub(crate) fn util_inspect_styles() -> f64 {
    UTIL_INSPECT_STYLES.with(|slot| {
        let bits = slot.get();
        if bits != 0 {
            return f64::from_bits(bits);
        }

        crate::realm_decl! { object "node:sys.inspect.styles", obj;
        "special" => string("cyan");
        "number" => string("yellow");
        "bigint" => string("yellow");
        "boolean" => string("yellow");
        "undefined" => string("grey");
        "null" => string("bold");
        "string" => string("green");
        "symbol" => string("green");
        "date" => string("magenta");
        "regexp" => string("red");
        "module" => string("underline"); }

        let value = native_object_value(obj);
        // Node's style and color tables are `Object.create(null)`-shaped.
        crate::object::js_object_set_prototype_of(value, f64::from_bits(crate::value::TAG_NULL));
        let scope = crate::gc::RuntimeHandleScope::new();
        let styles = scope.root_nanbox_f64(value);
        let regexp = scope.root_nanbox_f64(util_inspect_highlight_regexp_value());
        let key = crate::string::js_string_from_bytes(b"regexp".as_ptr(), 6);
        js_object_set_field_by_name(
            crate::value::js_nanbox_get_pointer(styles.get_nanbox_f64()) as *mut ObjectHeader,
            key,
            regexp.get_nanbox_f64(),
        );
        let value = styles.get_nanbox_f64();
        slot.set(value.to_bits());
        value
    })
}

/// Node's `styles.regexp`: `highlightRegExp`, whose `colors` lists the
/// palette it cycles through for nested groups.
fn util_inspect_highlight_regexp_value() -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let function = scope.root_nanbox_f64(async_hooks_static_method_value(
        crate::fn_info!(util_inspect_highlight_regexp, 1; with_declared(1)),
        "highlightRegExp",
        1,
    ));
    let colors = ["green", "red", "yellow", "cyan", "magenta"];
    let arr = scope.root_raw_mut_ptr(crate::array::js_array_alloc(colors.len() as u32));
    for color in colors {
        let string = native_string_value(color);
        arr.set_raw_mut_ptr(arr.with_mut_ptr(|a| crate::array::js_array_push_f64(a, string)));
    }
    let colors = arr.with_mut_ptr(|a: *mut crate::array::ArrayHeader| {
        crate::value::js_nanbox_pointer(a as i64)
    });
    let function = function.get_nanbox_f64();
    crate::closure::closure_set_dynamic_prop(
        crate::value::js_nanbox_get_pointer(function) as usize,
        "colors",
        colors,
    );
    function
}

/// shortcut: returns the source unstyled, so `colors: true` leaves a RegExp
/// uncoloured; colour its groups if a program relies on that output.
extern "C" fn util_inspect_highlight_regexp(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    source: f64,
) -> f64 {
    source
}

pub(crate) fn util_inspect_colors() -> f64 {
    UTIL_INSPECT_COLORS.with(|slot| {
        let bits = slot.get();
        if bits != 0 {
            return f64::from_bits(bits);
        }
        crate::realm_decl! { "node:sys.inspect.colors", provider = ansi_colors; }
        let obj = crate::object::js_object_alloc_null_proto_ordinary(0);
        for style in crate::util_style_text::INSPECT_COLOR_STYLES {
            native_set_field(obj, style.name, native_color_tuple(style.open, style.close));
        }

        let value = native_object_value(obj);
        slot.set(value.to_bits());
        value
    })
}

pub(crate) fn zlib_codes_object() -> f64 {
    /// A `zlib.codes` member: a return code by its name, or a code's name.
    #[derive(Clone, Copy)]
    enum ZlibCode {
        Code(f64),
        Name(&'static str),
    }
    /// `zlib.codes` in Node's order: each code's name by its value for the
    /// index keys (which enumerate first), each return code by name, then
    /// the names of the negative codes. The birth writes these rows in order.
    const ZLIB_CODES: &[(&str, ZlibCode)] = &[
        ("0", ZlibCode::Name("Z_OK")),
        ("1", ZlibCode::Name("Z_STREAM_END")),
        ("2", ZlibCode::Name("Z_NEED_DICT")),
        ("Z_OK", ZlibCode::Code(0.0)),
        ("Z_STREAM_END", ZlibCode::Code(1.0)),
        ("Z_NEED_DICT", ZlibCode::Code(2.0)),
        ("Z_ERRNO", ZlibCode::Code(-1.0)),
        ("Z_STREAM_ERROR", ZlibCode::Code(-2.0)),
        ("Z_DATA_ERROR", ZlibCode::Code(-3.0)),
        ("Z_MEM_ERROR", ZlibCode::Code(-4.0)),
        ("Z_BUF_ERROR", ZlibCode::Code(-5.0)),
        ("Z_VERSION_ERROR", ZlibCode::Code(-6.0)),
        ("-1", ZlibCode::Name("Z_ERRNO")),
        ("-2", ZlibCode::Name("Z_STREAM_ERROR")),
        ("-3", ZlibCode::Name("Z_DATA_ERROR")),
        ("-4", ZlibCode::Name("Z_MEM_ERROR")),
        ("-5", ZlibCode::Name("Z_BUF_ERROR")),
        ("-6", ZlibCode::Name("Z_VERSION_ERROR")),
    ];

    ZLIB_CODES_OBJECT.with(|slot| {
        let bits = slot.get();
        if bits != 0 {
            return f64::from_bits(bits);
        }

        let scope = crate::gc::RuntimeHandleScope::new();
        let obj = scope.root_nanbox_f64(native_object_value(crate::realm_decl! { birth js_object_alloc(0, 0); realm { "node:zlib.codes", kind = namespace, members_source = ZLIB_CODES, integrity = frozen } }));
        let current_object =
            || crate::value::js_nanbox_get_pointer(obj.get_nanbox_f64()) as *mut ObjectHeader;
        for &(key, value) in ZLIB_CODES {
            let value = match value {
                ZlibCode::Code(code) => code,
                ZlibCode::Name(name) => native_string_value(name),
            };
            native_set_field(current_object(), key, value);
        }

        // Freeze actual properties, not only the namespace's descriptor view.
        super::super::js_object_freeze(obj.get_nanbox_f64());
        let value = obj.get_nanbox_f64();
        slot.set(value.to_bits());
        value
    })
}

pub(crate) fn timers_promises_parent_namespace() -> f64 {
    TIMERS_PROMISES_PARENT_NAMESPACE.with(|slot| {
        let bits = slot.get();
        if bits != 0 {
            return f64::from_bits(bits);
        }

        let value = crate::node_submodules::commonjs_value("timers_promises");
        slot.set(value.to_bits());
        value
    })
}

fn attach_tty_stream_prototype(constructor_value: f64, name: &str) {
    crate::tty::attach_tty_constructor_prototype(constructor_value, name);
}

fn attach_tls_secure_context_prototype(constructor_value: f64) {
    crate::tls::attach_secure_context_constructor_prototype(constructor_value);
}

pub(super) const TLS_SOCKET_PROTOTYPE_METHODS: &[(&str, u32)] = &[
    ("setKeyCert", realm_tls_setkey_public!(length)),
    ("getSharedSigalgs", 0),
    ("getX509Certificate", 0),
    ("getPeerX509Certificate", 0),
];

thread_local! {
    static TLS_DERIVED_PROTOTYPES: RefCell<Vec<(u64, u8)>> = const { RefCell::new(Vec::new()) };
}

const TLS_PARENT_EVENT_EMITTER: u8 = 1;
const TLS_PARENT_DUPLEX: u8 = 2;

pub(crate) fn scan_tls_derived_prototype_roots_mut(
    visitor: &mut crate::gc::RuntimeRootVisitor<'_>,
) {
    TLS_DERIVED_PROTOTYPES.with(|prototypes| {
        for (bits, _) in prototypes.borrow_mut().iter_mut() {
            visitor.visit_nanbox_u64_slot(bits);
        }
    });
}

extern "C" fn tls_prototype_method_thunk(
    closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    rest: f64,
) -> f64 {
    unsafe {
        let name_ptr = crate::closure::js_closure_get_capture_ptr(closure, 0) as *const u8;
        let name_len = crate::closure::js_closure_get_capture_ptr(closure, 1) as usize;
        let scope = crate::gc::RuntimeHandleScope::new();
        let receiver = scope.root_nanbox_f64(this.as_f64());
        let rest = scope.root_nanbox_f64(rest);
        if !is_tls_socket(receiver.get_nanbox_f64()) {
            // Node's methods ask the socket's `_handle` and do without one.
            let proxy = std::slice::from_raw_parts(name_ptr, name_len) == b"getSharedSigalgs";
            return f64::from_bits(if proxy {
                crate::value::TAG_NULL
            } else {
                crate::value::TAG_UNDEFINED
            });
        }
        // The handle dispatch, not a lookup by name: that finds this method on
        // the prototype of a client socket again.
        let Some(dispatch) = crate::object::class_handles::handle_method_dispatch_primary() else {
            return f64::from_bits(crate::value::TAG_UNDEFINED);
        };
        let args = crate::value::js_nanbox_get_pointer(rest.get_nanbox_f64())
            as *const crate::array::ArrayHeader;
        let args: Vec<f64> = (0..crate::array::js_array_length(args))
            .map(|i| crate::array::js_array_get_f64(args, i))
            .collect();
        let cells = crate::object::arg_cells::ArgCells::copy(args.as_ptr(), args.len());
        drop(args);
        let _args = scope.root_cells(cells.cells());
        let handle = crate::value::js_nanbox_get_pointer(receiver.get_nanbox_f64());
        crate::object::class_handles::handle_method_result(dispatch(
            handle,
            name_ptr,
            name_len,
            cells.as_ptr(),
            cells.len(),
        ))
    }
}

/// Whether the handle dispatch knows `value` as a TLSSocket: a server's by its
/// id, a client's by the address of the object.
unsafe fn is_tls_socket(value: f64) -> bool {
    if !JSValue::from_bits(value.to_bits()).is_reference() {
        return false;
    }
    let handle = crate::value::js_nanbox_get_pointer(value);
    if crate::value::addr_class::is_small_handle(handle as usize) {
        return crate::object::tls_handle_kind_probe().is_some_and(|kind| kind(handle) == 2);
    }
    crate::native_payload::attached_family_class_id(value)
        == Some(crate::native_class_ids::NET_SOCKET)
        && crate::tls::is_tls_client_handle(handle)
}

fn attach_tls_constructor_prototype(constructor_value: f64, constructor_name: &str) -> f64 {
    let methods = if constructor_name == "TLSSocket" {
        TLS_SOCKET_PROTOTYPE_METHODS
    } else {
        &[]
    };
    let constructor_js = JSValue::from_bits(constructor_value.to_bits());
    if !constructor_js.is_pointer() {
        return constructor_value;
    }
    let constructor = constructor_js.as_pointer::<crate::closure::ClosureHeader>() as usize;
    if constructor == 0 {
        return constructor_value;
    }

    // Every allocator below can move objects. Hold only updateable handles
    // across allocations and reload the current address at each use.
    let scope = crate::gc::RuntimeHandleScope::new();
    let constructor_handle =
        scope.root_raw_mut_ptr(constructor as *mut crate::closure::ClosureHeader);
    let prototype = crate::realm_decl! { birth js_object_alloc(0, 0); realm { "node:tls.TLSSocket.prototype", extends = "node:net.Socket.prototype", members = { constructor; setKeyCert; getSharedSigalgs; getX509Certificate; getPeerX509Certificate; }; } };
    if prototype.is_null() {
        return constructor_handle.with_mut_ptr::<crate::closure::ClosureHeader, _>(
            |constructor_handle_ptr| crate::value::js_nanbox_pointer(constructor_handle_ptr as i64),
        );
    }
    let prototype_handle = scope.root_raw_mut_ptr(prototype);
    let constructor_key =
        crate::string::js_string_from_bytes(b"constructor".as_ptr(), "constructor".len() as u32);
    let constructor_key_handle = scope.root_string_ptr(constructor_key);
    prototype_handle.with_mut_ptr(|prototype_handle_ptr| {
        constructor_key_handle.with_mut_ptr(|constructor_key_handle_ptr| {
            super::super::define_builtin_data_property(
                prototype_handle_ptr,
                constructor_key_handle_ptr,
                constructor_handle.with_mut_ptr::<crate::closure::ClosureHeader, _>(
                    |constructor_handle_ptr| {
                        crate::value::js_nanbox_pointer(constructor_handle_ptr as i64)
                    },
                ),
                "constructor".to_string(),
                super::super::PropertyAttrs::new(true, false, true),
            )
        })
    });

    let thunk = crate::fn_info!(#[realm(realm_decl! { "node:tls.TLSSocket.prototype.getPeerX509Certificate", capture = property_key, constructible = true; "node:tls.TLSSocket.prototype.getSharedSigalgs", capture = property_key, constructible = true; "node:tls.TLSSocket.prototype.getX509Certificate", capture = property_key, constructible = true; "node:tls.TLSSocket.prototype.setKeyCert", capture = property_key, constructible = true, spec = {length = 1}, emit = metadata(realm_tls_setkey_public); })] export crate::object::native_module::callable_exports::tls_prototype_method_thunk, 1; with_rest(0));
    for &(name, length) in methods {
        let method = crate::closure::js_closure_alloc(thunk, 2);
        if method.is_null() {
            continue;
        }
        let method_handle = scope.root_raw_mut_ptr(method);
        method_handle.with_mut_ptr(|method_handle_ptr| {
            crate::closure::closure_set_capture_word(method_handle_ptr, 0, name.as_ptr() as i64)
        });
        method_handle.with_mut_ptr(|method_handle_ptr| {
            crate::closure::closure_set_capture_word(method_handle_ptr, 1, name.len() as i64)
        });
        let name_string = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
        let name_handle = scope.root_string_ptr(name_string);
        method_handle.with_mut_ptr::<crate::closure::ClosureHeader, _>(|method_handle_ptr| {
            crate::closure::closure_define_dynamic_prop(
                method_handle_ptr as usize,
                "name",
                f64::from_bits(name_handle.with_mut_ptr(JSValue::string_ptr).bits()),
            )
        });
        method_handle.with_mut_ptr::<crate::closure::ClosureHeader, _>(|method_handle_ptr| {
            super::super::set_builtin_property_attrs(
                method_handle_ptr as usize,
                "name".to_string(),
                super::super::PropertyAttrs::new(false, false, true),
            )
        });
        method_handle.with_mut_ptr::<crate::closure::ClosureHeader, _>(|method_handle_ptr| {
            set_builtin_closure_length(method_handle_ptr as usize, length)
        });
        prototype_handle.with_mut_ptr(|prototype_handle_ptr| {
            name_handle.with_mut_ptr(|name_handle_ptr| {
                js_object_set_field_by_name(
                    prototype_handle_ptr,
                    name_handle_ptr,
                    method_handle.with_mut_ptr::<crate::closure::ClosureHeader, _>(
                        |method_handle_ptr| {
                            crate::value::js_nanbox_pointer(method_handle_ptr as i64)
                        },
                    ),
                )
            })
        });
        prototype_handle.with_mut_ptr::<ObjectHeader, _>(|prototype_handle_ptr| {
            super::super::set_builtin_property_attrs(
                prototype_handle_ptr as usize,
                name.to_string(),
                super::super::PropertyAttrs::new(true, false, true),
            )
        });
    }

    constructor_handle.with_mut_ptr::<crate::closure::ClosureHeader, _>(|constructor_handle_ptr| {
        crate::closure::closure_set_dynamic_prop(
            constructor_handle_ptr as usize,
            "prototype",
            prototype_handle.with_mut_ptr::<ObjectHeader, _>(|prototype_handle_ptr| {
                crate::value::js_nanbox_pointer(prototype_handle_ptr as i64)
            }),
        )
    });
    let parent_kind = match constructor_name {
        "Server" => TLS_PARENT_EVENT_EMITTER,
        "TLSSocket" => TLS_PARENT_DUPLEX,
        _ => 0,
    };
    if parent_kind != 0 {
        let bits = prototype_handle
            .with_mut_ptr::<ObjectHeader, _>(|prototype_handle_ptr| {
                crate::value::js_nanbox_pointer(prototype_handle_ptr as i64)
            })
            .to_bits();
        TLS_DERIVED_PROTOTYPES.with(|prototypes| {
            let mut prototypes = prototypes.borrow_mut();
            if !prototypes.iter().any(|(existing, _)| *existing == bits) {
                prototypes.push((bits, parent_kind));
            }
        });
    }
    constructor_handle.with_mut_ptr::<crate::closure::ClosureHeader, _>(|constructor_handle_ptr| {
        super::super::set_builtin_property_attrs(
            constructor_handle_ptr as usize,
            "prototype".to_string(),
            super::super::PropertyAttrs::new(true, false, false),
        )
    });
    constructor_handle.with_mut_ptr::<crate::closure::ClosureHeader, _>(|constructor_handle_ptr| {
        crate::value::js_nanbox_pointer(constructor_handle_ptr as i64)
    })
}

pub(crate) fn tls_constructor_prototype_is_instance_of(value: f64, parent_name: &str) -> bool {
    let parent_kind = match parent_name {
        "EventEmitter" => TLS_PARENT_EVENT_EMITTER,
        "Duplex" => TLS_PARENT_DUPLEX,
        _ => return false,
    };
    TLS_DERIVED_PROTOTYPES.with(|prototypes| {
        prototypes
            .borrow()
            .iter()
            .any(|(bits, kind)| *bits == value.to_bits() && *kind == parent_kind)
    })
}

/// One validated parent fact for super dispatch. Native net constructors carry
/// class identity; other native exports keep their existing dispatch metadata.
pub(crate) enum BoundNativeParent {
    NativeClass(u32),
    Export(String, String),
}

pub(crate) unsafe fn bound_native_parent(value: f64) -> Option<BoundNativeParent> {
    let closure = bound_native_callable_closure(value)?;
    if std::ptr::eq(
        (*closure).info,
        &crate::closure::BOUND_NATIVE_CONSTRUCTOR_INFO,
    ) && crate::closure::real_capture_count((*closure).capture_count) == 4
    {
        return Some(BoundNativeParent::NativeClass(
            crate::closure::js_closure_get_capture_f64(closure, 3) as u32,
        ));
    }
    let (module, method) = bound_native_export_metadata(closure)?;
    Some(BoundNativeParent::Export(module, method))
}

pub(crate) unsafe fn bound_native_callable_module_and_method(
    value: f64,
) -> Option<(String, String)> {
    bound_native_export_metadata(bound_native_callable_closure(value)?)
}

unsafe fn bound_native_callable_closure(
    value: f64,
) -> Option<*const crate::closure::ClosureHeader> {
    let jv = JSValue::from_bits(value.to_bits());
    if !jv.is_pointer() {
        return None;
    }
    let closure = jv.as_pointer::<crate::closure::ClosureHeader>();
    // A POINTER-tagged value is not necessarily a heap closure: a Proxy is
    // POINTER-tagged over a SMALL encoded id that lands in the handle band
    // (`class X extends new Proxy(fn, …)`). Dereferencing its `type_tag` would
    // read offset 0xc of a bogus ~handle-sized address and segfault. Classify
    // through `is_closure_ptr`, which rejects the handle band AND every
    // non-heap address on EVERY platform (the macOS-only `is_valid_obj_ptr`
    // heap floor lets a `0xf0000`-band id through on Linux — the #5592 sweep
    // host) before probing `CLOSURE_MAGIC`. Refs test262
    // class/subclass/superclass-{arrow,async,generator,async-generator}-function.
    // Every closure user code can reach carries an info record; only a heap
    // walker can see a header whose info is not written yet.
    #[cfg(debug_assertions)]
    if crate::closure::is_closure_ptr(closure as usize) {
        assert!(
            !(*closure).info.is_null(),
            "a reachable closure carries an info record"
        );
    }
    if !crate::closure::is_closure_ptr(closure as usize)
        || ((*closure).code() != crate::closure::BOUND_METHOD_FUNC_PTR
            && (*(*closure).info).flags & crate::codegen_abi::FN_NATIVE_EXPORT == 0)
    {
        return None;
    }
    Some(closure)
}

unsafe fn bound_native_export_metadata(
    closure: *const crate::closure::ClosureHeader,
) -> Option<(String, String)> {
    let ns = crate::closure::js_closure_get_capture_f64(closure, 0);
    let module = get_module_name_from_namespace(ns);
    let method_ptr = crate::closure::js_closure_get_capture_ptr(closure, 1) as *const u8;
    let method_len = crate::closure::js_closure_get_capture_ptr(closure, 2) as usize;
    if method_ptr.is_null() {
        return None;
    }
    let method = std::str::from_utf8(std::slice::from_raw_parts(method_ptr, method_len))
        .ok()?
        .to_string();
    Some((module, method))
}

#[rustfmt::skip] pub(crate) unsafe fn bound_native_callable_value_arity(value: f64) -> Option<u32> {
    let (module, method) = bound_native_callable_module_and_method(value)?;
    let module = normalize_native_module_alias(&module);
    match (module, method.as_str()) {
        ("console", "Console") => Some(realm_native_console_Console_metadata!(length)),
        ("util", "isArray") => Some(realm_native_util_isArray_metadata!(length)),
        ("module", "isBuiltin") => Some(realm_native_module_isBuiltin_metadata!(length)),
        ("process", "getBuiltinModule") => Some(realm_native_process_getBuiltinModule_metadata!(length)),
        _ => native_callable_export_arity(module, method.as_str()),
    }
}

/// A runtime-native non-constructor closure: a reified builtin (the GC header
/// bit) or a body whose info is a runtime builtin without `[[Construct]]`.
/// Compiled user bodies never carry `FN_BUILTIN`, so a user method (also a
/// non-constructor) is not one: a slot holding it can never be a borrowed
/// intrinsic such as `Array.prototype[method]`.
pub(crate) fn builtin_closure_is_native_non_constructor_value(value: f64) -> bool {
    let jv = JSValue::from_bits(value.to_bits());
    if !jv.is_pointer() {
        return false;
    }
    let closure = jv.as_pointer::<crate::closure::ClosureHeader>() as usize;
    let Some(header) = (unsafe { crate::value::addr_class::try_read_gc_header(closure) }) else {
        return false;
    };
    if header.obj_type != crate::gc::GC_TYPE_CLOSURE {
        return false;
    }
    const NATIVE: u32 = crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR;
    header._reserved & crate::gc::GC_CLOSURE_NON_CONSTRUCTABLE != 0
        || crate::closure::closure_info(closure as *const crate::closure::ClosureHeader)
            .is_some_and(|info| info.flags & NATIVE == NATIVE)
}

pub(crate) fn builtin_closure_is_non_constructable_value(value: f64) -> bool {
    let jv = JSValue::from_bits(value.to_bits());
    if !jv.is_pointer() {
        return false;
    }
    let ptr = jv.as_pointer::<crate::closure::ClosureHeader>();
    if ptr.is_null() {
        return false;
    }
    builtin_closure_is_non_constructable(ptr as usize)
}

// ---------------------------------------------------------------------------
// Per-module attach handlers (bodies moved verbatim from the former inline
// ladder). Referenced ONLY from the attach registry via each module's
// `js_nm_install_<module>()`, so unimported modules' machinery dead-strips.
// ---------------------------------------------------------------------------

#[inline(always)]
pub(crate) unsafe fn nm_attach_module(
    property_name: &str,
    mut value: f64,
    _closure_addr: usize,
) -> f64 {
    if property_name == "Module" {
        value = attach_module_cjs_constructor_statics(value);
    }
    if property_name == "SourceMap" {
        // SourceMap's prototype is intrinsic constructor state; every import
        // form installs this handler before the callable can be minted.
        crate::process::module_source_map_attach_constructor(crate::value::js_nanbox_get_pointer(
            value,
        ) as usize);
    }
    // Born non-constructable (`publish_bound_export_birth`).
    debug_assert!(
        !bound_export_is_non_constructable("module", property_name)
            || builtin_closure_is_non_constructable(
                crate::value::js_nanbox_get_pointer(value) as usize
            )
    );
    value
}

/// The bound exports declared `constructable = false` (the per-instance bit;
/// `closure/registry.rs` declares the same facts).
fn bound_export_is_non_constructable(module: &str, property: &str) -> bool {
    module == "module" && matches!(property, "flushCompileCache" | "isBuiltin")
}

#[allow(unused_mut)]
#[inline(always)]
pub(crate) unsafe fn nm_attach_tty(
    property_name: &str,
    mut value: f64,
    _closure_addr: usize,
) -> f64 {
    if matches!(property_name, "ReadStream" | "WriteStream") {
        attach_tty_stream_prototype(value, property_name);
    }
    value
}

#[inline(always)]
pub(crate) unsafe fn nm_attach_tls(
    property_name: &str,
    mut value: f64,
    _closure_addr: usize,
) -> f64 {
    if property_name == "SecureContext" {
        attach_tls_secure_context_prototype(value);
    } else if matches!(property_name, "Server" | "TLSSocket") {
        value = attach_tls_constructor_prototype(value, property_name);
    }
    value
}

/// node:http's `OutgoingMessage`, `ServerResponse` and `IncomingMessage`
/// prototypes, born on their static layouts (`object::node_http_prototypes`),
/// so `util.inherits` / `setPrototypeOf` / `extends` subclasses inherit node's
/// surface (#10454).
#[inline(always)]
pub(crate) unsafe fn nm_attach_http(property_name: &str, value: f64, _closure_addr: usize) -> f64 {
    let module = bound_native_callable_module_and_method(value).map(|(module, _)| module);
    if module.as_deref() == Some("http") {
        return crate::object::node_http_prototypes::attach_http_prototype(value, property_name);
    }
    value
}

#[allow(unused_mut)]
#[inline(always)]
pub(crate) unsafe fn nm_attach_wasi(
    property_name: &str,
    mut value: f64,
    _closure_addr: usize,
) -> f64 {
    if property_name == "WASI" {
        crate::wasi_hook_slots::attach_wasi_constructor_prototype(value);
    }
    value
}

#[inline(always)]
pub(crate) unsafe fn nm_attach_stream(
    property_name: &str,
    mut value: f64,
    _closure_addr: usize,
) -> f64 {
    if property_name == "Stream" {
        attach_stream_legacy_prototype(value);
    }
    if true
        && matches!(
            property_name,
            "Readable" | "Writable" | "Duplex" | "Transform" | "PassThrough"
        )
    {
        attach_stream_constructor_prototype(value, property_name);
    }
    // #6692: Node defines `stream.pipeline[util.promisify.custom]` and
    // `stream.finished[util.promisify.custom]` pointing at the promise-based
    // `stream/promises` implementations, so `promisify(stream.pipeline)` returns
    // that impl rather than the generic callback-appending wrapper. Wire the
    // same hooks so `custom_promisified_value` (util_promisify.rs) honors them.
    if matches!(property_name, "pipeline" | "finished") {
        // Reassign: the attach helper roots `value` and allocates (which may
        // evacuate the closure), so it returns the possibly-relocated pointer.
        value = attach_stream_promisify_custom(value, property_name);
    }
    value
}

/// The `process` members' own properties, at both places a `process`
/// callable is minted (`bound_native_callable_export_value` and the
/// statically named export declarations).
pub(crate) unsafe fn nm_attach_process(property_name: &str, value: f64, _addr: usize) -> f64 {
    match property_name {
        "hrtime" => attach_process_hrtime_bigint(value),
        "memoryUsage" => {
            with_function_member(value, "rss", crate::process::memory_usage_rss_info())
        }
        _ => value,
    }
}

/// `value` with the function `info` as its member `name`: writable,
/// enumerable and configurable, as Node assigns it.
fn with_function_member(
    value: f64,
    name: &'static str,
    info: *const crate::closure::JsFunctionInfo,
) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let function = scope.root_nanbox_f64(value);
    let member = crate::closure::js_closure_alloc(info, 0);
    crate::closure::closure_define_data_with_attrs(
        crate::value::js_nanbox_get_pointer(function.get_nanbox_f64()) as usize,
        name,
        crate::value::js_nanbox_pointer(member as i64),
        crate::object::PropertyAttrs::new(true, true, true),
    );
    function.get_nanbox_f64()
}

/// `process.hrtime` carries `bigint` as an own function member, as in Node
/// (`hrtime.bigint = hrtimeBigInt`: writable, enumerable, configurable), so a
/// `process.hrtime` read as a value (`const p = process; p.hrtime.bigint()`)
/// holds what the direct `process.hrtime.bigint()` lowering calls. Decorated
/// where the one `hrtime` callable is minted ([`nm_attach_process`]). A program
/// reaches that without the `process` dispatch bucket, so `bigint` is a static
/// export, which needs none.
fn attach_process_hrtime_bigint(value: f64) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let hrtime = scope.root_nanbox_f64(value);
    let bigint = scope.root_nanbox_f64(
        super::static_exports::js_native_export_70726f63657373_687274696d652e626967696e74(0),
    );
    crate::closure::closure_define_data_with_attrs(
        crate::value::js_nanbox_get_pointer(hrtime.get_nanbox_f64()) as usize,
        "bigint",
        bigint.get_nanbox_f64(),
        crate::object::PropertyAttrs::new(true, true, true),
    );
    hrtime.get_nanbox_f64()
}

/// Ensure the public `ChildProcess` constructor has its prototype. The direct
/// codegen path can create the bound constructor without installing the module
/// attach hook first.
pub(crate) unsafe fn ensure_child_process_prototype(value: f64) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let constructor = scope.root_nanbox_f64(value);
    let closure_addr =
        (constructor.get_nanbox_f64().to_bits() & crate::value::POINTER_MASK) as usize;
    if closure_addr == 0 || !crate::closure::is_closure_ptr(closure_addr) {
        return constructor.get_nanbox_f64();
    }
    if crate::value::JSValue::from_bits(
        crate::closure::closure_get_dynamic_prop(closure_addr, "prototype").to_bits(),
    )
    .is_pointer()
    {
        return constructor.get_nanbox_f64();
    }
    let proto = crate::realm_decl! { birth js_object_alloc_with_shape(
        0x7FFF_FDA0,
        1,
        c"constructor".as_ptr().cast(),
        b"constructor\0".len() as u32,
    ); realm { "node:child_process.ChildProcess.prototype", extends = "node:events.EventEmitter.prototype", members = { constructor; }; } };
    js_object_set_field(
        proto,
        0,
        JSValue::from_bits(constructor.get_nanbox_f64().to_bits()),
    );
    let closure_addr =
        (constructor.get_nanbox_f64().to_bits() & crate::value::POINTER_MASK) as usize;
    crate::closure::closure_set_dynamic_prop(
        closure_addr,
        "prototype",
        crate::value::js_nanbox_pointer(proto as i64),
    );
    constructor.get_nanbox_f64()
}

/// Attach the public `ChildProcess.prototype` so low-level constructed
/// instances participate in ordinary `instanceof ChildProcess` checks, and the
/// promise forms of `exec` and `execFile`.
#[inline(always)]
pub(crate) unsafe fn nm_attach_child_process(
    property_name: &str,
    value: f64,
    _closure_addr: usize,
) -> f64 {
    match property_name {
        "ChildProcess" => ensure_child_process_prototype(value),
        "exec" | "execFile" => with_promise_form(value, || {
            crate::child_process::make_promisified_child_process(property_name)
        }),
        _ => value,
    }
}

/// `fs.exists` calls back with the answer alone, so it carries a promise form;
/// `realpath` and `realpathSync` carry `native`.
#[inline(always)]
pub(crate) fn attach_fs_members(property_name: &str, value: f64) -> f64 {
    match property_name {
        "exists" => with_promise_form(value, crate::fs::exists_promise_form),
        "realpath" => with_function_member(value, "native", crate::fs::realpath_native_info()),
        "realpathSync" => {
            with_function_member(value, "native", crate::fs::realpath_sync_native_info())
        }
        _ => value,
    }
}

fn with_promise_form(value: f64, promise_form: impl FnOnce() -> f64) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let function = scope.root_nanbox_f64(value);
    let promise_form = promise_form();
    crate::util_promisify::define_promisify_custom(function.get_nanbox_f64(), promise_form);
    function.get_nanbox_f64()
}

#[inline(always)]
pub(crate) unsafe fn nm_attach_cluster(
    property_name: &str,
    value: f64,
    _closure_addr: usize,
) -> f64 {
    if property_name == "Worker" {
        crate::cluster::ensure_worker_constructor(value)
    } else {
        value
    }
}

#[allow(unused_mut)]
#[inline(always)]
pub(crate) unsafe fn nm_attach_sqlite(
    property_name: &str,
    mut value: f64,
    _closure_addr: usize,
) -> f64 {
    // `DatabaseSync` / `StatementSync` / `Session` are native-payload
    // families (#11919): materialize the family prototype now, so the export
    // carries its `prototype` (with the methods) before any instance exists.
    // The family installs it on this very export value.
    if matches!(property_name, "DatabaseSync" | "StatementSync" | "Session") {
        let ptr = crate::value::JS_NATIVE_SQLITE_DISPATCH.load(std::sync::atomic::Ordering::SeqCst);
        if !ptr.is_null() {
            let dispatch: crate::value::JsNativeSqliteDispatchFn = std::mem::transmute(ptr);
            dispatch(
                property_name.as_ptr(),
                property_name.len(),
                std::ptr::null(),
                0,
                crate::value::NATIVE_SQLITE_DISPATCH_PROTOTYPE,
            );
        }
    }
    value
}

#[allow(unused_mut)]
#[inline(always)]
pub(crate) unsafe fn nm_attach_assert(
    property_name: &str,
    mut value: f64,
    _closure_addr: usize,
) -> f64 {
    if property_name == "Assert" {
        attach_assert_prototype(value);
    }
    if property_name == "AssertionError" {
        attach_assertion_error_prototype(value);
    }
    value
}

#[allow(unused_mut)]
#[inline(always)]
pub(crate) unsafe fn nm_attach_crypto(
    property_name: &str,
    mut value: f64,
    closure_addr: usize,
) -> f64 {
    if property_name == "KeyObject" {
        attach_crypto_key_object_shape(closure_addr, value);
    }
    if property_name == "X509Certificate" {
        attach_crypto_x509_certificate_shape(closure_addr, value);
    }
    if property_name == "Certificate" {
        let scope = crate::gc::RuntimeHandleScope::new();
        let ctor = scope.root_nanbox_f64(value);
        let proto =
            scope.root_nanbox_f64(crate::object::js_function_prototype_value_for_read(value));
        // Static and prototype members share the same callable, including
        // when no dynamic crypto dispatch bucket has been installed.
        let verify = scope.root_nanbox_f64(super::static_exports::js_native_export_63727970746f2e4365727469666963617465_76657269667953706b6163(0));
        let public = scope.root_nanbox_f64(super::static_exports::js_native_export_63727970746f2e4365727469666963617465_6578706f72745075626c69634b6579(0));
        let challenge = scope.root_nanbox_f64(super::static_exports::js_native_export_63727970746f2e4365727469666963617465_6578706f72744368616c6c656e6765(0));
        let on_prototype = |name: &str, method: f64, length: u32| {
            let method = scope.root_nanbox_f64(method);
            set_builtin_closure_length(
                crate::value::js_nanbox_get_pointer(method.get_nanbox_f64()) as usize,
                length,
            );
            let name_key = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
            crate::object::js_object_set_field_by_name(
                crate::value::js_nanbox_get_pointer(proto.get_nanbox_f64())
                    as *mut crate::ObjectHeader,
                name_key,
                method.get_nanbox_f64(),
            );
        };
        on_prototype(
            "verifySpkac",
            verify.get_nanbox_f64(),
            realm_native_crypto_Certificate_verifySpkac_metadata!(length),
        );
        on_prototype(
            "exportPublicKey",
            public.get_nanbox_f64(),
            realm_native_crypto_Certificate_exportPublicKey_metadata!(length),
        );
        on_prototype(
            "exportChallenge",
            challenge.get_nanbox_f64(),
            realm_native_crypto_Certificate_exportChallenge_metadata!(length),
        );
        let on_constructor = |name: &str, method: f64| {
            crate::closure::closure_define_data_with_attrs(
                crate::value::js_nanbox_get_pointer(ctor.get_nanbox_f64()) as usize,
                name,
                method,
                super::PropertyAttrs::new(true, true, true),
            );
        };
        on_constructor("exportChallenge", challenge.get_nanbox_f64());
        on_constructor("exportPublicKey", public.get_nanbox_f64());
        on_constructor("verifySpkac", verify.get_nanbox_f64());
        return ctor.get_nanbox_f64();
    }
    value
}

/// A perf_hooks constructor minted by its static export body (a member read
/// such as `perf_hooks.PerformanceObserver.supportedEntryTypes` before any
/// `new`) gets the prototype and statics `bound_native_callable_export_value`
/// gives it: whichever path mints the constructor first is the only one that
/// decorates it (#15223).
#[inline(always)]
pub(crate) unsafe fn nm_attach_perf_hooks(
    property_name: &str,
    value: f64,
    closure_addr: usize,
) -> f64 {
    crate::perf_hook_slots::attach_perf_hooks_constructor(property_name, value, closure_addr);
    value
}

#[inline(always)]
pub(crate) unsafe fn nm_attach_async_hooks(
    property_name: &str,
    mut value: f64,
    _closure_addr: usize,
) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let constructor_handle = scope.root_nanbox_f64(value);
    if property_name == "AsyncLocalStorage" {
        constructor_handle.set_nanbox_f64(
            super::async_hooks_exports::attach_async_local_storage_prototype(
                constructor_handle.get_nanbox_f64(),
            ),
        );
        let bind = scope.root_nanbox_f64(async_hooks_static_method_value(
            crate::fn_info!(#[realm("node:async_hooks.AsyncLocalStorage.bind")] export crate::async_hook_slots::js_async_local_storage_static_bind_method, 2; with_rest(1)),
            "bind",
            1,
        ));
        crate::closure::closure_set_dynamic_prop(
            crate::value::js_nanbox_get_pointer(constructor_handle.get_nanbox_f64()) as usize,
            "bind",
            bind.get_nanbox_f64(),
        );
        super::set_builtin_property_attrs(
            crate::value::js_nanbox_get_pointer(constructor_handle.get_nanbox_f64()) as usize,
            "bind".to_string(),
            super::PropertyAttrs::new(true, false, true),
        );
        let snapshot = scope.root_nanbox_f64(async_hooks_static_method_value(
            crate::fn_info!(#[realm("node:async_hooks.AsyncLocalStorage.snapshot")] export crate::async_hook_slots::js_async_local_storage_static_snapshot_method, 1; with_rest(0)),
            "snapshot",
            0,
        ));
        crate::closure::closure_set_dynamic_prop(
            crate::value::js_nanbox_get_pointer(constructor_handle.get_nanbox_f64()) as usize,
            "snapshot",
            snapshot.get_nanbox_f64(),
        );
        super::set_builtin_property_attrs(
            crate::value::js_nanbox_get_pointer(constructor_handle.get_nanbox_f64()) as usize,
            "snapshot".to_string(),
            super::PropertyAttrs::new(true, false, true),
        );
    }

    if property_name == "AsyncResource" {
        constructor_handle.set_nanbox_f64(
            super::async_hooks_exports::attach_async_resource_prototype(
                constructor_handle.get_nanbox_f64(),
            ),
        );
        let bind = scope.root_nanbox_f64(async_hooks_static_method_value(
            crate::fn_info!(#[realm("node:async_hooks.AsyncResource.bind")] export crate::async_hook_slots::js_async_resource_static_bind_method, 4; with_rest(3)),
            "bind",
            3,
        ));
        crate::closure::closure_set_dynamic_prop(
            crate::value::js_nanbox_get_pointer(constructor_handle.get_nanbox_f64()) as usize,
            "bind",
            bind.get_nanbox_f64(),
        );
        super::set_builtin_property_attrs(
            crate::value::js_nanbox_get_pointer(constructor_handle.get_nanbox_f64()) as usize,
            "bind".to_string(),
            super::PropertyAttrs::new(true, false, true),
        );
    }
    value = constructor_handle.get_nanbox_f64();
    value
}

#[inline(always)]
pub(crate) unsafe fn nm_attach_events(name: &str, value: f64, _addr: usize) -> f64 {
    if name == "EventEmitter" {
        super::constructor_shapes::install_event_emitter_statics(value)
    } else {
        value
    }
}

/// The function properties of `bun.hash` and `bun.plugin`.
pub(crate) unsafe fn nm_attach_bun(property_name: &str, value: f64, _closure_addr: usize) -> f64 {
    if property_name == "hash" {
        crate::bun_compat::decorate_bun_hash(value)
    } else {
        crate::bun_hook_slots::decorate_bun_plugin(value)
    }
}

#[allow(unused_mut)]
#[inline(always)]
pub(crate) unsafe fn nm_attach_util(
    property_name: &str,
    mut value: f64,
    closure_addr: usize,
) -> f64 {
    if property_name == "promisify" {
        crate::closure::closure_set_dynamic_prop(
            closure_addr,
            "custom",
            crate::util_promisify::promisify_custom_symbol(),
        );
    }
    if property_name == "inspect" {
        crate::closure::closure_set_dynamic_prop(
            closure_addr,
            "custom",
            util_inspect_custom_symbol(),
        );
        crate::closure::closure_set_dynamic_prop(
            closure_addr,
            "defaultOptions",
            util_inspect_default_options_value(),
        );
        crate::closure::closure_set_dynamic_prop(closure_addr, "styles", util_inspect_styles());
        crate::closure::closure_set_dynamic_prop(closure_addr, "colors", util_inspect_colors());
    }
    value
}

#[cfg(test)]
#[path = "buffer_proto_call_tests.rs"]
mod buffer_proto_call_tests;

#[cfg(test)]
#[path = "callable_export_name_tests.rs"]
mod callable_export_name_tests;
