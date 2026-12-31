//! Phase B object operations (extracted from runtime_decls.rs).

use super::*;

/// Phase B object operations (basic object literals + property get/set).
///
/// - `js_object_alloc(class_id, field_count) -> *mut ObjectHeader` —
///   allocate with class_id=0 for anonymous object literals. The runtime
///   pre-allocates at least 8 inline slots regardless of field_count
///   (`crates/perry-runtime/src/object.rs:500`) to prevent buffer
///   overflow on later set_field calls.
/// - `js_object_set_field_by_name(obj, key, value)` — set field by string
///   key. Both `obj` and `key` are raw i64 pointers; `value` is a
///   NaN-boxed double.
/// - `js_object_get_field_by_name_f64(obj, key) -> f64` — read field by
///   string key, returning the raw f64 (or the NaN-boxed value for
///   non-number fields — same bit pattern, just interpreted differently).
///
/// Field name strings are sourced from the same StringPool the literal
/// strings use, so `obj.x` and `obj["x"]` and `let s = "x"; obj[s]` all
/// share one allocation per unique key.
///
/// The inline bump allocator now handles most object allocation directly;
/// `js_object_alloc(0, N)` is the fallback for dynamic cases.
pub fn declare_phase_b_objects(module: &mut LlModule) {
    module.declare_function("js_class_method_home", DOUBLE, &[DOUBLE, I32]);
    module.declare_function("js_class_constructor_home", DOUBLE, &[I32]);
    module.declare_function("perry_class_value_dir_cell", PTR, &[]);
    // A class's instance members: its image declaration constant.
    module.declare_function(
        "js_register_class_declaration",
        crate::types::VOID,
        &[I32, PTR],
    );
    module.declare_function(
        "js_literal_shape_initialize",
        VOID,
        &[DOUBLE, PTR, PTR, I32],
    );
    // #11791: one bit per private-class template (low 16 bits of the class
    // id), set once a fresh evaluation of it exists. A compiled private-access
    // site trusts its cached ShapeId only while its template's bit is clear.
    // perry-runtime: `ic_miss::private_guard_fast::PERRY_PRIVATE_TEMPLATE_EVALUATED`.
    module.add_external_global("PERRY_PRIVATE_TEMPLATE_EVALUATED", "[1024 x i64]");
    // #7834/#7873: process-global count of threads with per-object records.
    // `0` proves both per-object side tables are empty everywhere, so a
    // construction site can skip `js_gc_forget_object_layout` outright.
    // perry-runtime: `gc::layout_tables::PERRY_PER_OBJECT_LAYOUTS_ANY`.
    module.add_external_global("PERRY_PER_OBJECT_LAYOUTS_ANY", I32);
    // Process-global 4,096-bit address sketch of every per-object layout
    // record ever installed (`gc::layout_tables::PERRY_LAYOUT_ADDR_FILTER`).
    // An armed count only says SOME thread holds records; a clear sketch bit
    // for this address proves none of them is about this object, so the
    // construction site skips the call without a thread-local access.
    module.add_external_global("PERRY_LAYOUT_ADDR_FILTER", "[64 x i64]");
    // perry-runtime: `gc::layout_tables::PERRY_YOUNG_LAYOUT_RECORDS` — records
    // keyed by an address the inline bump allocator could recycle.
    module.add_external_global("PERRY_YOUNG_LAYOUT_RECORDS", I32);
    // Sticky summary of indexed Array/Object prototype pollution and custom
    // Array [[Prototype]] installation. Normal compiled programs read this
    // byte directly in the inline plain-array index guard.
    module.add_external_global("PERRY_ARRAY_INDEX_FAST_PATH_INVALIDATED", I8);
    // #7760: set when `Array.prototype[Symbol.iterator]` is replaced.

    // GCCONC slice 3: non-zero while a cycle marks (the SATB pre-store gate).
    module.add_external_global("PERRY_GC_SATB_MARKING", I8);
    // Object model step 3: the accessor of a builtin family's intrinsic
    // prototype slot, for targets that cannot read the agent block inline.
    module.declare_function("perry_intrinsic_proto", PTR, &[I32]);
    // Sticky worker-start gate for process-global method sites. After it
    // becomes nonzero, emitted sites use ordinary dispatch without touching
    // primary-heap holder entries.
    module.add_external_global("PERRY_METHOD_SITE_WORKERS_PRESENT", I8);
    module.add_external_global("PERRY_STORE_CENSUS", I64);
    // #10943: has ANY named property ever been installed on a non-ordinary
    // cell in this process? Zero is the own-override guard's own proof that a
    // proven Map/Set/Date receiver cannot be shadowing its builtin, and the
    // emitted guard reads it inline so the common case costs a load and a
    // not-taken branch instead of a call -- measured at +38.000 instructions
    // per proven-Map builtin call when the call was paid to learn the same
    // thing. An array answers the same question from its own header bit and
    // does not read this.
    module.add_external_global("PERRY_OWN_NAMED_PROP_INSTALLED", I32);
    // tls_hot::darwin_tsd — the pthread key of the per-thread hot cache, read
    // by the inline lookup in `expr::hot_tls` (Apple aarch64 targets only;
    // the declaration is unreferenced, and therefore inert, elsewhere).
    module.add_external_global("PERRY_HOT_TSD_KEY", I64);
    // shapes_store — the never-written empty shape directory, a generic read
    // site's front operand for `length` and where the agent's own directory
    // is not readable inline (`property_get/generic_dispatch.rs`).
    module.add_external_global("PERRY_EMPTY_SHAPE_DIR", I64);
    // #5525 follow-up: the process-global typed-array kind cache + the
    // exported from perry-runtime so the codegen
    // can emit a guarded *inline* typed-array element load at the access site
    // (cache probe + bounds check + direct slot load) instead of an out-of-line
    // `js_dyn_index_get` call. The cache is a fixed `[64 x i64]` array of
    // `(addr << 8) | tag` words. The tag of an inline-storage typed array is
    // its bare kind; an external-storage one (a view) carries `kind | 0x80`
    // (#10516), so a guard comparing the tag with the expected kind admits
    // only receivers whose `header + 16 + idx*elem_size` is the runtime
    // `data_ptr`.
    // #9342: Uint8Array inline-read admission cache (buffer/header.rs).
    module.add_external_global("PERRY_TYPED_NAMED_PROPS_INVALIDATED", I8);
    module.add_external_global(crate::expr::instance_capture::BORROWED_METHOD_ARMED, I32);
    module.add_external_global(crate::codegen::direct_body::BORROWED_RECEIVER, I32);
    module.declare_function("js_direct_body_enter", I32, &[DOUBLE, I32]);
    module.declare_function("js_direct_body_leave", VOID, &[I32]);
    module.declare_function("js_object_alloc", I64, &[I32, I32]);
    module.declare_function("js_object_alloc_plain", I64, &[I32]);
    module.declare_function("js_object_literal_prototype_birth", DOUBLE, &[]);
    module.declare_function("js_event_target_subclass_init", DOUBLE, &[DOUBLE, I32]);
    // #3149: `Object(value)` plain-call coercion. Takes & returns a NaN-boxed
    // JSValue (DOUBLE): nullish/primitive -> fresh {}, object passes through.
    module.declare_function("js_object_coerce", DOUBLE, &[DOUBLE]);
    // #1789: stamp a class-expression's heap object as a class object
    // (ShapeObjectKind::Class) so typeof → "function" and
    // new/instanceof read class_id from it.
    module.declare_function("js_object_mark_class", VOID, &[I64]);
    // #6438: pin a per-evaluation class object's own parent edge.
    module.declare_function("js_class_evaluation_object", I64, &[I32, I32, I32, PTR]);
    module.declare_function(
        "js_class_evaluation_parent_prototype",
        DOUBLE,
        &[I32, DOUBLE],
    );
    module.declare_function(
        "js_class_evaluation_object_with_prototype",
        I64,
        &[I32, I32, I32, PTR, DOUBLE, DOUBLE],
    );
    // A class with computed instance members: the evaluation's object first,
    // its prototype once the definition named them.
    module.declare_function(
        "js_class_evaluation_object_with_parent",
        I64,
        &[I32, I32, I32, PTR, DOUBLE],
    );
    module.declare_function(
        "js_class_evaluation_finish_prototype",
        VOID,
        &[I64, I32, DOUBLE, DOUBLE],
    );
    module.declare_function("js_class_object_set_ctor_caps", VOID, &[I64, DOUBLE, PTR]);
    // Shape-cache-aware variant: pre-populates keys_array via SHAPE_INLINE_CACHE,
    // so subsequent field stores can use index-based set_field (skipping the
    // per-call linear key-search done by js_object_set_field_by_name).
    module.declare_function("js_object_alloc_with_shape", I64, &[I32, I32, PTR, I32]);
    module.declare_function(
        "js_object_alloc_literal_key_attrs",
        I64,
        &[PTR, I32, PTR, I32],
    );
    module.declare_function(
        "js_object_literal_store_accessor",
        VOID,
        &[I64, I32, DOUBLE, DOUBLE],
    );
    // Index-based field setter (no key lookup). Hot-path target for object
    // literals with statically-known keys; the i-th field directly maps to
    // the i-th packed-keys entry above.
    //
    // Issue #448: third arg is `JSValue` on the runtime side (a
    // `#[repr(transparent)] u64` wrapper). On AArch64 / x86_64 SysV / Win64
    // ABIs, integer and floating-point arguments use disjoint register
    // classes — declaring the slot as DOUBLE put the NaN-boxed value in
    // an FP register while the Rust function read its `value: JSValue`
    // arg from a GP register, so closure pointers stored into generator
    // iter objects (`{ next, return, throw }` literals built via the
    // shape-cache fast path) read back as `0` and the iterator-protocol
    // loop hung forever. Declaring the slot as I64 routes through the
    // same register class the runtime actually reads.
    module.declare_function("js_object_set_field", VOID, &[I64, I32, I64]);
    module.declare_function("js_object_get_field", I64, &[I64, I32]);
    module.declare_function("js_object_set_field_by_name", VOID, &[I64, I64, DOUBLE]);
    module.declare_function(
        "js_object_set_field_by_property_id",
        VOID,
        &[I64, I64, DOUBLE],
    );
    module.declare_function(
        "js_object_set_field_by_name_nonenum",
        VOID,
        &[I64, I64, DOUBLE],
    );
    // #6469/#9440: spec default Error-init for the synthesized standalone ctor
    // of a no-own-ctor `class X extends Error {}` (this, message). `name`
    // remains inherited from the terminating Error-family prototype.
    module.declare_function(
        "js_error_subclass_default_init_with_options",
        VOID,
        &[DOUBLE, DOUBLE, DOUBLE],
    );
    module.declare_function(
        "js_object_set_field_by_name_nonconfigurable",
        VOID,
        &[I64, I64, DOUBLE],
    );
    // #5127: apply ES2022 `cause` from a `super(message, options)` forward to
    // a user Error-subclass instance (a generic object). (this_handle, options)
    module.declare_function("js_error_apply_cause_to_object", VOID, &[I64, DOUBLE]);
    // #9410: install the own, lazily-formatted `stack` accessor Node gives an
    // `Error` subclass instance, capturing the frame at the construction site.
    // (this)
    module.declare_function("js_error_subclass_capture_stack", VOID, &[DOUBLE]);
    module.declare_function("js_with_has_binding", I32, &[DOUBLE, I64]);
    module.declare_function("js_with_get_binding", DOUBLE, &[DOUBLE, I64]);
    module.declare_function("js_with_set_binding", DOUBLE, &[DOUBLE, I64, DOUBLE, I32]);
    module.declare_function("js_with_delete_binding", I32, &[DOUBLE, I64]);
    module.declare_function("js_pod_scalar_write_compatible", I32, &[DOUBLE, I32]);
    module.declare_function(
        "js_typed_feedback_register_site",
        VOID,
        &[
            I64, I32, PTR, I64, PTR, I64, PTR, I64, PTR, I64, PTR, I64, PTR, I64,
        ],
    );
    module.declare_function("js_typed_feedback_record_guard_pass", VOID, &[I64]);
    module.declare_function("js_typed_feedback_record_guard_fail", VOID, &[I64]);
    module.declare_function("js_typed_feedback_record_fallback_call", VOID, &[I64]);
    module.declare_function(
        "js_typed_feedback_observe_property_get",
        VOID,
        &[I64, I64, I64],
    );
    module.declare_function(
        "js_typed_feedback_observe_property_set",
        VOID,
        &[I64, I64, I64],
    );
    module.declare_function(
        "js_typed_feedback_object_get_field_by_name_f64",
        DOUBLE,
        &[I64, I64, I64],
    );
    module.declare_function(
        "js_typed_feedback_object_set_field_by_name",
        VOID,
        &[I64, I64, I64, DOUBLE],
    );
    module.declare_function(
        "js_typed_feedback_object_set_field_by_name_fast",
        VOID,
        &[I64, I64, I64, DOUBLE],
    );
    // The class-field store's cold arm (a shape-proven raw-f64 store of a
    // value that is not a plain finite number): record the fallback, then
    // store by name. Args: (site_id, obj_bits, key_raw, value).
    module.declare_function(
        "js_class_field_set_fallback",
        VOID,
        &[I64, I64, I64, DOUBLE],
    );
    module.declare_function(
        "js_typed_feedback_class_field_get_guard",
        I32,
        &[I64, DOUBLE, I32, I32, I64, I32, I32],
    );
    module.declare_function(
        "js_typed_feedback_native_call_method",
        DOUBLE,
        &[I64, DOUBLE, PTR, I64, PTR, I64],
    );
    module.declare_function(
        "js_typed_feedback_native_call_method_by_id",
        DOUBLE,
        &[I64, DOUBLE, I64, PTR, I64],
    );
    module.declare_function(
        "js_typed_feedback_native_call_method_by_id_text",
        DOUBLE,
        &[I64, DOUBLE, I64, PTR, I64, PTR],
    );
    module.declare_function(
        "js_typed_feedback_native_call_method_apply",
        DOUBLE,
        &[I64, DOUBLE, PTR, I64, I64],
    );
    module.declare_function(
        "js_typed_feedback_native_call_method_apply_by_id",
        DOUBLE,
        &[I64, DOUBLE, I64, I64],
    );
    module.declare_function(
        "js_typed_feedback_method_direct_call_guard",
        I32,
        &[I64, DOUBLE, I32, I32, PTR, I64, PTR],
    );
    module.declare_function(
        "js_class_accessor_shape_guard",
        I32,
        &[DOUBLE, I32, I64, PTR, I64],
    );
    module.declare_function("js_method_direct_shape_guard", I32, &[DOUBLE, I32, I32]);
    module.declare_function("js_method_direct_shape_class", I32, &[DOUBLE, PTR]);
    module.declare_function(
        "js_typed_feedback_closure_direct_call_guard",
        I32,
        &[I64, DOUBLE, PTR, I32, I32],
    );
    module.declare_function("js_closure_exact_func_guard", I64, &[DOUBLE, PTR]);
    module.declare_function(
        "js_typed_feedback_object_set_unboxed_f64_field",
        VOID,
        &[I64, I64, I32, I64, DOUBLE],
    );
    module.declare_function(
        "js_typed_feedback_observe_helper_return",
        DOUBLE,
        &[I64, DOUBLE],
    );
    // Closes #471: polymorphic numeric-key set/get used by the IndexSet/Get
    // fallback when the receiver type isn't statically narrowed to an array.
    // Dispatches by GC type to either the array setter/getter (preserving
    // forwarding-chain follow + lazy-array materialize) or the object
    // setter/getter (after stringifying the index).
    module.declare_function(
        "js_object_set_index_polymorphic",
        VOID,
        &[I64, DOUBLE, DOUBLE],
    );
    module.declare_function("js_object_get_index_polymorphic", DOUBLE, &[I64, DOUBLE]);
    module.declare_function("js_object_get_field_by_name_f64", DOUBLE, &[I64, I64]);
    // Boxed receiver: validates it is an object and returns undefined for a
    // non-object instead of dereferencing (Response.json(x, <non-object>)).
    module.declare_function("js_object_get_field_by_name_boxed", DOUBLE, &[DOUBLE, I64]);
    module.declare_function(
        "js_object_get_field_by_property_id_f64",
        DOUBLE,
        &[I64, I64],
    );
    // Issue #649: PropertyGet on `NativeModuleRef("fs"/"os"/"crypto"/...)`
    // routes through this — codegen passes (module_name, property_name)
    // and the runtime returns the constant value (or a sub-namespace
    // ObjectHeader for `.constants`-style chains).
    module.declare_function(
        "js_native_module_property_by_name",
        DOUBLE,
        &[PTR, I64, PTR, I64],
    );
    module.declare_function("js_native_module_default_namespace", DOUBLE, &[PTR, I64]);
    module.declare_function(
        "js_native_namespace_member",
        DOUBLE,
        &[DOUBLE, PTR, I64, PTR, I64, PTR],
    );
    module.declare_function(
        "js_native_module_esm_export_value",
        DOUBLE,
        &[DOUBLE, DOUBLE],
    );
    module.declare_function(
        "js_native_module_named_esm_export_value",
        DOUBLE,
        &[DOUBLE, DOUBLE],
    );
    for &(source, properties) in perry_dispatch::native_callable_exports::CALLABLE_EXPORT_TABLE {
        for &property in properties {
            if let Some(symbol) =
                perry_dispatch::native_callable_exports::export_value_symbol(source, property)
            {
                module.declare_function(&symbol, DOUBLE, &[I32]);
            }
        }
    }
    for entry in perry_api_manifest::API_MANIFEST {
        if entry.name != "default"
            && perry_api_manifest::is_node_core_module(entry.module)
            && perry_api_manifest::module_has_public_named_export(entry.module, entry.name)
            && perry_dispatch::native_callable_exports::export_bucket(entry.module).is_some()
            && perry_dispatch::native_callable_exports::export_value_symbol(
                entry.module,
                entry.name,
            )
            .is_none()
        {
            let symbol = perry_dispatch::native_callable_exports::constant_value_symbol(
                entry.module,
                entry.name,
            );
            module.declare_function(&symbol, DOUBLE, &[I32]);
        }
    }
    for (_, _, exports) in perry_dispatch::native_submodule_exports::SUBMODULE_EXPORTS {
        for (_, symbol) in *exports {
            module.declare_function(symbol, DOUBLE, &[I32]);
        }
    }
    // Issue #894: materialize a NATIVE_MODULE_CLASS_ID-tagged namespace
    // object for `Expr::NativeModuleRef` when it reaches the value-form
    // fallback path (the require-call-result-then-member-access shape
    // produced by `compilePackages` CJS wrapping). Pre-fix the value
    // lowered to `0.0` and any subsequent member access returned
    // undefined, tripping the spec property-access throw.
    module.declare_function("js_create_native_module_namespace", DOUBLE, &[PTR, I64]);
    // Per-module native-module dispatch-install symbols (devirt). Codegen emits
    // the matching one at each js_create_native_module_namespace site.
    module.declare_function("js_nm_install_assert", VOID, &[]);
    module.declare_function("js_nm_install_async_hooks", VOID, &[]);
    module.declare_function("js_nm_install_bigint", VOID, &[]);
    module.declare_function("js_nm_install_buffer", VOID, &[]);
    module.declare_function("js_bun_tcp_nm_install", VOID, &[]);
    // #6562: bun:ffi dispatch bucket.
    module.declare_function("js_nm_install_bun", VOID, &[]);
    module.declare_function("js_nm_install_bun_ffi", VOID, &[]);
    module.declare_function("js_nm_install_child_process", VOID, &[]);
    module.declare_function("js_nm_install_cluster", VOID, &[]);
    module.declare_function("js_nm_install_console", VOID, &[]);
    module.declare_function("js_nm_install_constants", VOID, &[]);
    module.declare_function("js_nm_install_crypto", VOID, &[]);
    module.declare_function("js_nm_install_dgram", VOID, &[]);
    module.declare_function("js_nm_install_dns", VOID, &[]);
    module.declare_function("js_nm_install_domain", VOID, &[]);
    module.declare_function("js_nm_install_events", VOID, &[]);
    module.declare_function("js_nm_install_fs", VOID, &[]);
    module.declare_function("js_nm_install_http", VOID, &[]);
    module.declare_function("js_nm_install_inspector", VOID, &[]);
    module.declare_function("js_nm_install_module", VOID, &[]);
    module.declare_function("js_nm_install_net", VOID, &[]);
    // Wrapper install hooks (`crate::native_routing` emits the one serving a
    // routed module in place of its runtime bucket install).
    for hook in crate::ext_registry::wrapper_install_hooks() {
        module.declare_function(hook, VOID, &[]);
    }
    // perry-ext-net's `tls.connect` provider, beside `net`'s hook for a `tls`
    // import (perry `run_pipeline`).
    module.declare_function("js_ext_net_tls_install", VOID, &[]);
    module.declare_function("js_nm_install_node_pty", VOID, &[]);
    module.declare_function("js_nm_install_os", VOID, &[]);
    module.declare_function("js_nm_install_path", VOID, &[]);
    module.declare_function("js_nm_install_perf", VOID, &[]);
    module.declare_function("js_nm_install_process", VOID, &[]);
    module.declare_function("js_install_global_value_surfaces", VOID, &[]);
    module.declare_function("js_nm_install_punycode", VOID, &[]);
    module.declare_function("js_nm_install_querystring", VOID, &[]);
    module.declare_function("js_nm_install_readline", VOID, &[]);
    module.declare_function("js_nm_install_repl", VOID, &[]);
    module.declare_function("js_nm_install_sea", VOID, &[]);
    module.declare_function("js_nm_install_sqlite", VOID, &[]);
    module.declare_function("js_nm_install_stream", VOID, &[]);
    module.declare_function("js_nm_install_timers", VOID, &[]);
    module.declare_function("js_nm_install_tls", VOID, &[]);
    module.declare_function("js_nm_install_tty", VOID, &[]);
    module.declare_function("js_nm_install_url", VOID, &[]);
    module.declare_function("js_nm_install_util", VOID, &[]);
    module.declare_function("js_nm_install_v8", VOID, &[]);
    module.declare_function("js_nm_install_vm", VOID, &[]);
    module.declare_function("js_nm_install_wasi", VOID, &[]);
    module.declare_function("js_nm_install_zlib", VOID, &[]);
    module.declare_function("js_nm_install_worker_threads", VOID, &[]);
    module.declare_function("js_nm_install_all", VOID, &[]);
    module.declare_function("js_nm_install_all_constants", VOID, &[]);
    module.declare_function("js_nm_enable_install_all", VOID, &[]);
    module.declare_function("js_dns_install_exports", VOID, &[]);
    // The named read's entries behind the probe (`object/field_get_set/
    // get_slow.rs`): the complete read of a heap receiver the probe declined
    // (payload, key handle); the complete read of any value (bits, key handle,
    // site id); the non-pointer tag ladder (bits, key handle, site id); and a
    // global environment reference's binding read.
    module.declare_function("js_object_get_field_slow", DOUBLE, &[I64, I64]);
    module.declare_function("js_object_get_field_value", DOUBLE, &[I64, I64, I64]);
    module.declare_function("js_object_get_field_nonptr", DOUBLE, &[I64, I64, I64]);
    module.declare_function("js_global_get_field_slow", DOUBLE, &[I64, I64]);
    // An accessor global's read (declared position, key atom bits, the
    // site's (ShapeId, slot) word): its getter's value, or `TAG_HOLE` when
    // the slot is no longer that accessor.
    module.declare_function("js_global_accessor_get", DOUBLE, &[I32, I64, PTR]);
    // R-PERF-NOW-UNBORN / R-STDOUT-WRITE-UNBORN (`lower_call/unborn_site.rs`).
    module.declare_function("js_performance_now_site", DOUBLE, &[I32, I64, PTR]);
    module.declare_function("js_process_stdout_write_callee", DOUBLE, &[]);
    module.declare_function("js_process_stdout_write_unborn", DOUBLE, &[PTR, I64]);
    module.declare_function(
        "js_process_stdout_write_call",
        DOUBLE,
        &[DOUBLE, PTR, I64, PTR],
    );
    module.declare_function("js_process_stdout_on_discard", DOUBLE, &[I64, I64]);
    module.declare_function("js_global_unbuilt_get", DOUBLE, &[I32]);
    module.declare_function("perry_shape_dir_cell", PTR, &[]);
    module.declare_function("perry_spreads_cell", PTR, &[]);
    // Object model step 5: the unknown-receiver probe (agent directory,
    // receiver payload minus the handle floor, key atom bits, atom hash).
    // A GC leaf; `TAG_HOLE` = declined.
    module.declare_function("perry_probe_family_method", I64, &[PTR, I64, I64, I64, I32]);
    module.declare_function("perry_probe_get", DOUBLE, &[PTR, I64, I64, I64]);
    module.declare_function("perry_probe_get_memo", DOUBLE, &[PTR, I64, I64, PTR]);
    module.declare_function("perry_probe_get_value_memo", DOUBLE, &[PTR, I64, I64, PTR]);
    module.declare_function("perry_probe_get_site", DOUBLE, &[PTR, I64, I64, I64, PTR]);
    module.declare_function("js_object_get_field_site_slow", DOUBLE, &[I64, I64, PTR]);
    module.declare_function(
        "perry_probe_get_value_site",
        DOUBLE,
        &[PTR, I64, I64, I64, PTR],
    );
    module.declare_function(
        "js_object_get_field_value_site",
        DOUBLE,
        &[I64, I64, I64, PTR],
    );
    // The store probe (`expr/put_value_store_ic.rs`): 1 when it stored.
    module.declare_function("perry_probe_set", I32, &[PTR, I64, I64, I64, DOUBLE]);
    // A colour-slot store on a hole (`expr/layout_read.rs`): may the site
    // fill it (object, record, slot)? A GC leaf.
    module.declare_function("perry_hole_fill_admits", I32, &[I64, PTR, I32]);
    // The static-key store site (`expr/put_value_store_ic.rs`): the store
    // probe, else the complete `[[Set]]`; returns the assignment's value.
    module.declare_function(
        "perry_store_or_put",
        DOUBLE,
        &[PTR, I64, I64, I64, DOUBLE, I32],
    );
    module.declare_function(
        "perry_family_run_admits",
        I32,
        &[PTR, I64, I64, I32, I32, I32],
    );
    // A function constructor's run of `this` stores
    // (`layout_desc::function_families::run_arm`).
    module.declare_function("perry_function_run_admits", I32, &[PTR, PTR, I64, I32]);
    // `PERRY_PROBE_VERIFY` compiles: a family slot access's witness
    // (object, key atom bits, compiled slot). A GC leaf.
    module.declare_function("perry_family_slot_verify", VOID, &[I64, I64, I32]);
    // `Function.prototype.bind` (`expr/function_bind.rs`).
    module.declare_function("js_function_bind", DOUBLE, &[DOUBLE, PTR, I64]);
    module.declare_function("perry_probe_get_value", DOUBLE, &[PTR, I64, I64, I64]);
    module.declare_function("perry_probe_get_length", DOUBLE, &[PTR, I64, I64, I64]);
    module.declare_function("perry_typed_array_proto_get", DOUBLE, &[PTR, I64, I64, I64]);
    module.declare_function("perry_probe_get_binding", DOUBLE, &[PTR, I64, I64, I64]);
    module.declare_function("perry_probe_get_keyed", DOUBLE, &[PTR, I64, I64]);
    // Object rest destructuring: copy all properties from src except excluded keys.
    // Takes any source value and an array of NaN-boxed strings (the excluded keys),
    // returns a new object pointer.
    module.declare_function("js_object_rest", I64, &[DOUBLE, I64]);
    module.declare_function("js_object_rest_keys", DOUBLE, &[DOUBLE, PTR]);
    // RequireObjectCoercible for object destructuring (throws on null/undefined).
    module.declare_function("js_require_object_coercible", DOUBLE, &[DOUBLE]);
    module.declare_function("js_require_object_coercible_at", DOUBLE, &[DOUBLE, PTR]);
    // Next.js wall 53: runtime `require(absolutePath.json)` disk fallback.
    module.declare_function("js_require_json_disk", DOUBLE, &[DOUBLE]);
    module.declare_function("js_require_resolve_node_modules", DOUBLE, &[DOUBLE, DOUBLE]);
    module.declare_function("js_import_meta_resolve", DOUBLE, &[DOUBLE, DOUBLE, DOUBLE]);
    module.declare_function("js_import_meta_resolve_value", DOUBLE, &[DOUBLE]);
    module.declare_function("js_globalthis_seed_async_local_storage", VOID, &[]);
    // Next.js wall 54: runtime `require(absolutePath.js)` -> AOT-compiled module.
    module.declare_function(
        "js_register_path_module_partial",
        VOID,
        &[DOUBLE, DOUBLE, DOUBLE],
    );
    module.declare_function("js_register_path_module", VOID, &[DOUBLE, DOUBLE]);
    // #6769: parent linking, emitted in the preamble ahead of the body.
    module.declare_function("js_link_path_module_parent", VOID, &[DOUBLE]);
    module.declare_function("js_run_module_init_catching", VOID, &[I64]);
    module.declare_function("js_run_entry", VOID, &[I64, I32]);
    module.declare_function("js_run_module_init_guarded", VOID, &[I64, I64]);
    module.declare_function("js_create_deferred_namespace", DOUBLE, &[I64]);
    module.declare_function("js_deferred_namespace_not_ready", DOUBLE, &[]);
    module.declare_function("js_deferred_module_ready", I32, &[I64, I64, I32]);
    module.declare_function("js_require_path_module", DOUBLE, &[DOUBLE]);
    module.declare_function("js_has_path_module", DOUBLE, &[DOUBLE]);
    // #10360: `--platform bun` marker (see `__perry_runtime.setBunPlatform`).
    module.declare_function("js_set_bun_platform", VOID, &[]);
    // The CommonJS support module hands the runtime its cache and main
    // record and receives `require.extensions` (`__perry_runtime.cjsInstall`).
    module.declare_function("js_cjs_install", DOUBLE, &[DOUBLE, DOUBLE]);
    // A declared-keys record's birth when no family layout exists.
    module.declare_function("js_object_alloc_null_proto_ordinary", I64, &[I32]);
    // Next.js wall 54 (part 2): register a Deferred module's `__init` address by
    // path so a runtime `require(absolutePath)` can trigger its lazy init.
    module.declare_function("js_register_path_module_table", VOID, &[PTR, I64]);
    // Array alloc variant that pre-sets length to N (for exclude_keys array filling).
    module.declare_function("js_array_alloc_with_length", I64, &[I32]);
    // Unchecked array set (plain array, no buffer/Set/Map dispatch).
    module.declare_function("js_array_set_f64_unchecked", VOID, &[I64, I32, DOUBLE]);
    module.declare_function("js_typed_feedback_array_get_f64", DOUBLE, &[I64, I64, I32]);
    module.declare_function(
        "js_typed_feedback_plain_array_index_get_guard",
        I32,
        &[I64, DOUBLE, I32, I32],
    );
    module.declare_function(
        "js_typed_feedback_numeric_array_index_get_guard",
        I32,
        &[I64, DOUBLE, I32, I32],
    );
    module.declare_function(
        "js_typed_feedback_packed_f64_array_loop_guard",
        I32,
        &[I64, DOUBLE],
    );
    module.declare_function("js_string_array_range_loop_guard", I32, &[DOUBLE, I32, I32]);
    // #6011: range-preguarded packed-f64 loop — validates a whole
    // [min_idx, max_idx_exclusive) index window (hole-tolerant) at loop entry.
    module.declare_function(
        "js_typed_feedback_packed_f64_range_loop_guard",
        I32,
        &[I64, DOUBLE, I32, I32],
    );
    // Dense-window variant for the read-only masked-index range loop: the
    // window must be hole-free (loads carry no hole check / side exit).
    module.declare_function(
        "js_typed_feedback_packed_f64_range_loop_guard_dense",
        I32,
        &[I64, DOUBLE, I32, I32],
    );
    module.declare_function(
        "js_typed_feedback_packed_f64_range_loop_guard_dense_i32",
        I32,
        &[I64, DOUBLE, I32, I32],
    );
    // #6750 follow-up: masked-window typed-array tier probe (returns the
    // MASKED_WINDOW_TA_KIND_* code) and the preheader element-0 data-pointer
    // hoist consumed by the guarded typed-array fast copies.
    module.declare_function(
        "js_typed_feedback_masked_window_ta_kind",
        I32,
        &[I64, DOUBLE, I32, I32],
    );
    module.declare_function("js_typed_array_masked_window_data_ptr", I64, &[DOUBLE]);
    module.declare_function(
        "js_packed_ecs_u32_loop_guard",
        I64,
        &[DOUBLE, DOUBLE, DOUBLE, DOUBLE, DOUBLE, DOUBLE, I32, PTR],
    );
    module.declare_function(
        "js_typed_feedback_packed_u32_array_loop_guard",
        I32,
        &[I64, DOUBLE],
    );
    module.declare_function(
        "js_typed_feedback_array_index_get_fallback_boxed",
        DOUBLE,
        &[I64, DOUBLE, DOUBLE],
    );
    module.declare_function(
        "js_typed_feedback_array_set_f64",
        VOID,
        &[I64, I64, I32, DOUBLE],
    );
    module.declare_function(
        "js_typed_feedback_array_set_f64_extend",
        I64,
        &[I64, I64, I32, DOUBLE],
    );
    module.declare_function(
        "js_typed_feedback_array_set_f64_extend_sloppy",
        I64,
        &[I64, I64, I32, DOUBLE],
    );
    module.declare_function(
        "js_typed_feedback_plain_array_index_set_guard",
        I32,
        &[I64, DOUBLE, I32, DOUBLE, I32],
    );
    module.declare_function(
        "js_typed_feedback_numeric_array_index_set_guard",
        I32,
        &[I64, DOUBLE, I32, DOUBLE, I32],
    );
    module.declare_function(
        "js_typed_feedback_numeric_array_push_guard",
        I32,
        &[I64, DOUBLE, DOUBLE],
    );
    // Trailing I32: the assignment's own strict/`Throw` flag (#9394).
    module.declare_function(
        "js_typed_feedback_array_index_set_fallback_boxed",
        DOUBLE,
        &[I64, DOUBLE, DOUBLE, DOUBLE, I32],
    );
    module.declare_function(
        "js_typed_feedback_observe_array_element",
        VOID,
        &[I64, I64, I32],
    );
    module.declare_function(
        "js_typed_feedback_array_set_string_key",
        VOID,
        &[I64, DOUBLE, I64, DOUBLE],
    );
    // Trailing I32: the assignment's own strict/`Throw` flag (#9394).
    module.declare_function(
        "js_typed_feedback_array_set_index_or_string",
        DOUBLE,
        &[I64, DOUBLE, DOUBLE, DOUBLE, I32],
    );
    module.declare_function(
        "js_typed_feedback_object_set_index_polymorphic",
        VOID,
        &[I64, DOUBLE, DOUBLE, DOUBLE],
    );

    // --- Proxy / Reflect ---
    module.declare_function("js_proxy_new", DOUBLE, &[DOUBLE, DOUBLE]);
    module.declare_function("js_proxy_revocable", DOUBLE, &[DOUBLE, DOUBLE]);
    module.declare_function("js_proxy_revoke", VOID, &[DOUBLE]);
    module.declare_function("js_proxy_is_revoked", I32, &[DOUBLE]);
    module.declare_function("js_proxy_is_proxy", I32, &[DOUBLE]);
    module.declare_function("js_proxy_target", DOUBLE, &[DOUBLE]);
    module.declare_function("js_proxy_get", DOUBLE, &[DOUBLE, DOUBLE]);
    module.declare_function("js_proxy_set", DOUBLE, &[DOUBLE, DOUBLE, DOUBLE]);
    module.declare_function("js_proxy_has", DOUBLE, &[DOUBLE, DOUBLE]);
    module.declare_function("js_proxy_delete", DOUBLE, &[DOUBLE, DOUBLE]);
    module.declare_function("js_proxy_apply", DOUBLE, &[DOUBLE, DOUBLE, DOUBLE]);
    module.declare_function("js_function_apply_proxy", DOUBLE, &[DOUBLE, DOUBLE, DOUBLE]);
    module.declare_function("js_proxy_construct", DOUBLE, &[DOUBLE, DOUBLE, DOUBLE]);
    module.declare_function("js_reflect_construct", DOUBLE, &[DOUBLE, DOUBLE, DOUBLE]);
    module.declare_function("js_reflect_get", DOUBLE, &[DOUBLE, DOUBLE, DOUBLE]);
    module.declare_function("js_reflect_set", DOUBLE, &[DOUBLE, DOUBLE, DOUBLE, DOUBLE]);
    module.declare_function(
        "js_reflect_set_literal_key",
        DOUBLE,
        &[DOUBLE, DOUBLE, DOUBLE, DOUBLE],
    );
    module.declare_function(
        "js_put_value_set",
        DOUBLE,
        &[DOUBLE, DOUBLE, DOUBLE, DOUBLE, I32],
    );
    // A same-receiver dynamic-key store (`expr/proxy_reflect.rs`).
    module.declare_function(
        "js_put_value_set_dynamic",
        DOUBLE,
        &[PTR, DOUBLE, DOUBLE, DOUBLE, I32],
    );
    module.declare_function(
        "js_put_value_set_dynamic_named",
        DOUBLE,
        &[PTR, DOUBLE, DOUBLE, DOUBLE, I32],
    );
    // The per-agent pointer block (`expr/agent_ptr.rs`), read inline on ELF
    // executables (where `use_local_exec_tls` turns this model into
    // local-exec); its slot-1 accessor, and the method-call site's miss entry
    // (`expr/method_site.rs`).
    // Android's program is a dlopened shared object: bionic refuses
    // initial-exec there, so the block is named in the general-dynamic model
    // (`agent_ptr::agent_ptr_access`).
    let agent_ptrs_model = if module.target_triple.contains("android") {
        ""
    } else {
        "initialexec"
    };
    module.add_external_tls_global(
        crate::expr::agent_ptr::AGENT_PTRS_SYMBOL,
        &format!("[{} x ptr]", crate::expr::agent_ptr::AGENT_PTR_SLOTS),
        agent_ptrs_model,
    );
    // Windows x86-64 reaches the same block through the TEB (`agent_ptr.rs`,
    // `WindowsTeb`): the image TLS index and the block offset in that image's
    // TLS block. Declarations only; no other target references them.
    module.add_external_global(crate::expr::agent_ptr::TLS_INDEX_SYMBOL, I32);
    module.add_external_global(crate::expr::agent_ptr::AGENT_PTRS_SECREL_SYMBOL, I32);
    // #10812: the prologue stack check (`expr/stack_guard.rs`): the stack
    // pointer it compares, and the overflow arm's (`cold`) throw.
    module.declare_function("llvm.read_register.i64", I64, &["metadata"]);
    module.declare_function("js_stack_overflow", VOID, &[]);
    // The method call (`expr/method_site.rs`, perry-runtime
    // `object/method_call.rs`): the slow call, and #11910's split lookup and
    // call halves.
    module.declare_function(
        "js_method_call_slow",
        DOUBLE,
        &[I64, DOUBLE, I64, I64, PTR, I64],
    );
    module.declare_function(
        "js_method_call_slow_text",
        DOUBLE,
        &[I64, DOUBLE, I64, I64, PTR, I64, PTR],
    );
    module.declare_function("js_method_lookup", DOUBLE, &[PTR, DOUBLE, I64, I64, I64]);
    module.declare_function(
        "js_function_member_lookup",
        DOUBLE,
        &[PTR, DOUBLE, PTR, I64, I64, PTR],
    );
    module.declare_function("js_bm_lookup", DOUBLE, &[PTR, DOUBLE, I64, I64, I64, I64]);
    // The call half of a `call`/`apply` site (`builtin_method/function_receiver.rs`):
    // (value read, receiver, arguments.., callee text); past the register
    // forms the arguments go in a buffer. The proven forms take no value.
    for argc in 0..=4usize {
        let mut params = vec![DOUBLE; argc + 2];
        params.push(PTR);
        module.declare_function(&format!("js_call_value{argc}"), DOUBLE, &params);
        if argc <= 2 {
            module.declare_function(&format!("js_apply_value{argc}"), DOUBLE, &params);
        }
        module.declare_function(
            &format!("js_function_call{argc}"),
            DOUBLE,
            &vec![DOUBLE; argc + 1],
        );
    }
    // The fused site (`lower_fused_function_member_call`): (directory,
    // receiver, arguments.., key handle, dispatch id, callee text).
    for argc in 0..=4usize {
        let mut params = vec![PTR];
        params.extend(std::iter::repeat_n(DOUBLE, argc + 1));
        params.extend([PTR, I64, PTR]);
        module.declare_function(&format!("js_call_member{argc}"), DOUBLE, &params);
        if argc <= 2 {
            module.declare_function(&format!("js_apply_member{argc}"), DOUBLE, &params);
        }
    }
    for stem in ["js_call_member_n", "js_apply_member_n"] {
        module.declare_function(stem, DOUBLE, &[PTR, DOUBLE, PTR, I64, PTR, I64, PTR]);
    }
    module.declare_function("js_call_value_n", DOUBLE, &[DOUBLE, DOUBLE, PTR, I64, PTR]);
    module.declare_function("js_apply_value_n", DOUBLE, &[DOUBLE, DOUBLE, PTR, I64, PTR]);
    module.declare_function("js_function_call_n", DOUBLE, &[DOUBLE, PTR, I64]);
    module.declare_function("js_function_apply", DOUBLE, &[DOUBLE, DOUBLE, DOUBLE]);
    module.declare_function("js_function_member_is_intrinsic", I32, &[DOUBLE, I32]);
    // A class method site's own-override check by the site's key atom
    // (`object/layout_probe.rs`).
    module.declare_function("perry_probe_own_method", DOUBLE, &[PTR, DOUBLE, I64, I64]);
    module.declare_function("js_method_prepare", DOUBLE, &[DOUBLE, I64]);
    module.declare_function("js_method_key", DOUBLE, &[DOUBLE, DOUBLE]);
    module.declare_function(
        "js_array_slice_method",
        DOUBLE,
        &[DOUBLE, DOUBLE, DOUBLE, I64],
    );
    // Object model step 3: the prototype-constant contract witness
    // (`PERRY_CHECK_CONTRACTS` builds only).
    module.declare_function(
        "js_proto_constant_contract_check",
        VOID,
        &[DOUBLE, I64, I32, I64],
    );
    module.declare_function(
        "js_proto_holder_contract_check",
        VOID,
        &[DOUBLE, DOUBLE, I64],
    );
    module.declare_function("js_proto_shadow_contract_check", VOID, &[I32, DOUBLE, I64]);
    module.declare_function(
        "js_method_call_split",
        DOUBLE,
        &[DOUBLE, I64, DOUBLE, I64, PTR, I64],
    );
    module.declare_function(
        "js_method_call_split_text",
        DOUBLE,
        &[DOUBLE, I64, DOUBLE, I64, PTR, I64, PTR],
    );
    module.declare_function("js_method_call_value", DOUBLE, &[DOUBLE, DOUBLE, PTR, I64]);
    module.declare_function("js_method_call_value_apply", DOUBLE, &[DOUBLE, DOUBLE, I64]);
    module.declare_function(
        "js_method_call_value_text",
        DOUBLE,
        &[DOUBLE, DOUBLE, PTR, I64, PTR],
    );
    module.declare_function(
        "js_method_call_value_apply_text",
        DOUBLE,
        &[DOUBLE, DOUBLE, I64, PTR],
    );
    module.declare_function(
        "js_object_array_numeric_write_guard",
        I64,
        &[DOUBLE, DOUBLE, DOUBLE, DOUBLE, DOUBLE, I32, I32],
    );
    module.declare_function(
        "js_object_array_numeric_write_range_guard",
        I64,
        &[DOUBLE, DOUBLE, DOUBLE, DOUBLE, DOUBLE, I32, I32, I32],
    );
    module.declare_function(
        "js_super_put_value_set",
        DOUBLE,
        &[I32, DOUBLE, DOUBLE, DOUBLE, I32],
    );
    module.declare_function("js_super_accessor_get", DOUBLE, &[I32, DOUBLE, DOUBLE]);
    module.declare_function("js_reflect_has", DOUBLE, &[DOUBLE, DOUBLE]);
    module.declare_function("js_reflect_delete", DOUBLE, &[DOUBLE, DOUBLE]);
    module.declare_function("js_reflect_own_keys", DOUBLE, &[DOUBLE]);
    module.declare_function("js_reflect_apply", DOUBLE, &[DOUBLE, DOUBLE, DOUBLE]);
    #[cfg(feature = "native-frontend-host")]
    module.declare_function(
        "js_native_language_call",
        DOUBLE,
        &[DOUBLE, DOUBLE, PTR, I64],
    );
    #[cfg(feature = "native-frontend-host")]
    module.declare_function("js_native_import_meta", DOUBLE, &[PTR]);
    #[cfg(feature = "native-frontend-host")]
    module.declare_function("js_global_binding_probe", DOUBLE, &[I64, I64]);
    module.declare_function(
        "js_reflect_define_property",
        DOUBLE,
        &[DOUBLE, DOUBLE, DOUBLE],
    );
    module.declare_function(
        "js_reflect_get_own_property_descriptor",
        DOUBLE,
        &[DOUBLE, DOUBLE],
    );
    module.declare_function("js_reflect_get_prototype_of", DOUBLE, &[DOUBLE]);
    module.declare_function("js_reflect_set_prototype_of", DOUBLE, &[DOUBLE, DOUBLE]);
    module.declare_function("js_reflect_is_extensible", DOUBLE, &[DOUBLE]);
    module.declare_function("js_reflect_prevent_extensions", DOUBLE, &[DOUBLE]);
    module.declare_function(
        "js_reflect_define_metadata",
        DOUBLE,
        &[DOUBLE, DOUBLE, DOUBLE, DOUBLE],
    );
    module.declare_function("js_reflect_install_metadata", DOUBLE, &[DOUBLE]);
    module.declare_function("js_reflect_get_metadata", DOUBLE, &[DOUBLE, DOUBLE, DOUBLE]);
    module.declare_function(
        "js_reflect_get_own_metadata",
        DOUBLE,
        &[DOUBLE, DOUBLE, DOUBLE],
    );
    module.declare_function("js_reflect_has_metadata", DOUBLE, &[DOUBLE, DOUBLE, DOUBLE]);
    module.declare_function(
        "js_reflect_has_own_metadata",
        DOUBLE,
        &[DOUBLE, DOUBLE, DOUBLE],
    );
    module.declare_function("js_reflect_get_metadata_keys", DOUBLE, &[DOUBLE, DOUBLE]);
    module.declare_function(
        "js_reflect_get_own_metadata_keys",
        DOUBLE,
        &[DOUBLE, DOUBLE],
    );
    module.declare_function(
        "js_reflect_delete_metadata",
        DOUBLE,
        &[DOUBLE, DOUBLE, DOUBLE],
    );

    // #4973: util.inherits-era `http(s).Server.call(this, handler)` + real
    // `socket.setEncoding(enc)`. Declared here (rather than in stdlib_ffi.rs)
    // to keep that file under the 2000-line CI gate. The server-ctor pair
    // lives in perry-runtime (routes through JS_NATIVE_HTTP_DISPATCH) so it
    // links for every program; args are NaN-boxed JSValues.
    let server_ctor_args = &[DOUBLE, DOUBLE, DOUBLE];
    module.declare_function(
        "js_http_server_construct_with_this",
        DOUBLE,
        server_ctor_args,
    );
    module.declare_function(
        "js_https_server_construct_with_this",
        DOUBLE,
        server_ctor_args,
    );

    declare_stdlib_ffi(module);
    declare_stdlib_ffi_part2(module);
}

#[cfg(test)]
mod tests {
    #[test]
    fn s7b_direct_method_shape_guards_use_the_runtime_arity() {
        let mut module = crate::module::LlModule::new("x86_64-unknown-linux-gnu");
        super::declare_phase_b_objects(&mut module);
        for (name, parameters) in [
            ("js_method_direct_shape_guard", "double, i32, i32"),
            ("js_method_direct_shape_class", "double, ptr"),
        ] {
            let declaration = module
                .declaration_lines()
                .find(|(n, _)| *n == name)
                .unwrap()
                .1;
            let actual = declaration
                .split_once('(')
                .unwrap()
                .1
                .split_once(')')
                .unwrap()
                .0;
            assert_eq!(actual, parameters, "runtime ABI for {name}");
        }
    }
}
