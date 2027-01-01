//! Closure runtime support for Perry
//!
//! A closure is a function pointer plus captured environment.
//! Layout:
//!   - ClosureHeader at the start
//!   - Followed by captured values (as f64 or i64 pointers)

mod alloc;
pub(crate) mod births;
pub(crate) mod body_call;
mod dispatch;
pub(crate) use dispatch::bound_intrinsic::{
    packed_apply_slice, packed_apply_values, try_native_apply,
};
mod dynamic_props;
mod entry_bundle;
pub(crate) mod native_constructor;
pub(crate) mod props;
mod registry;
pub(crate) mod shape;
mod unbox;
mod v8_stubs;
pub(crate) mod wasm_funcref;
mod wide_call;

#[cfg(test)]
mod generator_prototype_read_tests;
#[cfg(test)]
mod receiver_param_tests;
#[cfg(test)]
mod tests;

#[cfg(test)]
pub(crate) use alloc::closure_allocs_on_this_thread;
pub use alloc::closure_set_capture_word;
pub use alloc::perry_closure_forget_singletons_v1;
pub use alloc::{
    CLOSURE_ALLOC_COUNT, CLOSURE_CAP_SINGLETON_HIT, CLOSURE_CAP_SINGLETON_MISS,
    CLOSURE_SHAPE_OFFSET, ClosureHeader, closure_alloc_storage, closure_own_slot_count,
    closure_payload_size, js_closure_alloc, js_closure_alloc_empty, js_closure_alloc_fixed,
    js_closure_alloc_init, js_closure_alloc_init_boxed, js_closure_alloc_singleton,
    js_closure_alloc_small, js_closure_alloc_with_captures_singleton, js_closure_get_capture_bits,
    js_closure_get_capture_f64, js_closure_get_capture_ptr, js_closure_get_func,
    js_closure_set_box_capture_ptr, js_closure_set_capture_bits, js_closure_set_capture_f64,
    js_closure_set_capture_ptr, scan_singleton_closure_roots_mut,
};
pub use alloc::{closure_capture_ref, closure_set_capture_ref};
pub(crate) use alloc::{closure_capture_slots_mut, rebuild_closure_layout_and_barriers};
pub(crate) use alloc::{
    closure_install_boxed_captures, closure_set_code_word, forget_captured_singletons,
    gc_capture_slot_range, returned_capture_bits, singleton_closure_if_cached,
};
pub use body_call::{JsThis, call_value, plain_call_receiver};
pub use shape::closure_kind_probe;

pub(crate) use registry::DispatchKind;
pub(crate) use wide_call::dispatch_wide_abi;

/// `PERRY_GC_CENSUS`: every closure-keyed side table outside the registries.
pub(crate) fn closure_side_table_census() -> Vec<crate::gc::census::SideTableRow> {
    alloc::singleton_closure_census()
}
pub use registry::{
    BOUND_FUNCTION_FUNC_PTR, BOUND_FUNCTION_INFO, BOUND_METHOD_FUNC_PTR, BOUND_METHOD_INFO,
    BOUND_NATIVE_CONSTRUCTOR_INFO, BOUND_NATIVE_EXPORT_INFO, CAPTURES_THIS_FLAG, DispatchStrategy,
    FN_ARROW, FN_ASYNC, FN_ASYNC_GENERATOR, FN_BUILTIN, FN_GENERATOR, FN_HAS_DECLARED,
    FN_HAS_LENGTH, FN_NON_CONSTRUCTOR, FN_REST_MASK, FN_REST_SYNTHETIC_ARGUMENTS, FN_REST_USER,
    FN_REST_USER_AND_ARGUMENTS, FN_STRICT, JsFunctionInfo, NO_THIS_REBIND_FLAG, RestDispatchKind,
    closure_arity, closure_info, closure_is_arrow, closure_is_bound_method, closure_length,
    info_arity, info_has, info_length, info_rest, real_capture_count, resolve_strategy,
};
pub(crate) use registry::{build_rest_array, dispatch_rest_bundled, dispatch_with_arity};
pub(crate) use registry::{
    closure_body_is_non_constructor, has_direct_call_body, info_receives_primitive_this,
    info_trusted_direct, info_versioned_loop_direct, plain_admits,
};

pub(crate) use dispatch::js_function_bind;
#[cfg(feature = "native-host-objects")]
pub(crate) use dispatch::rebind_explicit_this;
pub use dispatch::{
    DirectCall1, DirectCall2, DirectCall3, DirectCall4, clean_closure_ptr, get_valid_func_ptr,
    get_valid_info, js_closure_call_array, js_closure_call0, js_closure_call1, js_closure_call2,
    js_closure_call3, js_closure_call4, js_closure_call5, js_closure_call6, js_closure_call7,
    js_closure_call8, js_closure_call9, js_closure_call10, js_closure_call11, js_closure_call12,
    js_closure_call13, js_closure_call14, js_closure_call15, js_closure_call16,
    js_native_call_value, throw_not_callable, throw_not_callable_named,
};
pub(crate) use dispatch::{
    ReceiverBinding, call_with_explicit_this, forward_with_explicit_this, receiver_may_box,
};
pub(crate) use dispatch::{
    bound_function_args, bound_function_lazy_name, bound_function_length, bound_length_of,
    bound_method_source_func_ptr, call_loop_callback, coerce_call_this,
    reify_function_method_value, reset_throw_not_callable_counter,
};
pub(crate) use dispatch::{
    call_compiled_body_this, call_direct_body, is_primitive_never_callable, native_call_value_this,
};
#[cfg(test)]
pub(crate) use dispatch::{dispatch_bound_function, js_closure_call_apply_with_spread};
pub use unbox::{
    js_closure_unbox_callee_checked, js_closure_unbox_callee_checked_rebind,
    js_closure_unbox_callee_checked_text,
};

pub(crate) use dynamic_props::{
    clone_closure_rebind_this, closure_get_dynamic_prop_keyed, closure_reads_this_from_capture,
    closure_set_via_function_prototype_descriptor, closure_static_prototype_proven,
    debug_assert_flagged_is_no_arrow, function_prototype_inherited_get,
};
pub(crate) use dynamic_props::{
    closure_chain_ends_in_null, closure_define_data_with_attrs,
    closure_define_data_with_attrs_bytes, closure_define_first_props_with_attrs,
    closure_install_born_bag,
};
pub use dynamic_props::{
    closure_define_dynamic_prop, closure_define_first_props, closure_delete_own_dynamic_prop,
    closure_dynamic_props_snapshot, closure_get_dynamic_prop, closure_get_own_dynamic_prop,
    closure_has_own_dynamic_prop, closure_is_key_deleted, closure_mark_key_deleted,
    closure_set_dynamic_prop, closure_set_static_prototype, closure_static_prototype,
    is_closure_bits, is_closure_ptr,
};
pub(crate) use props::bag_own_key_names_bytes;

// v8_stubs re-exports the AOT stubs + non-macOS Rust V8-interop stubs.
#[cfg(not(target_os = "macos"))]
pub use v8_stubs::{
    js_await_js_promise, js_call_function, js_create_callback, js_get_export, js_load_module,
    js_new_from_handle, js_new_instance, js_runtime_init, js_set_property,
};

#[cfg(test)]
pub(crate) use alloc::{
    test_captured_singleton_closure_cache_entries, test_clear_singleton_closure_caches,
    test_seed_captured_singleton_closure_cache, test_seed_singleton_closure_cache,
    test_singleton_closure_cache_entry,
};

/// The address of a callback value, null when it is not callable. A Proxy
/// around a function has no closure header: hand its address to
/// `js_closure_call*`, which runs the apply trap, and read no field of it.
pub fn extract_closure_ptr(v: f64) -> *const ClosureHeader {
    let bits = v.to_bits();
    // The header of a `POINTER_TAG` value answers for most callbacks without a
    // search for the address.
    if is_closure_bits(bits) {
        return (bits & crate::value::POINTER_MASK) as *const ClosureHeader;
    }
    let top16 = bits >> 48;
    // An inline SSO string (0x7FF9) carries characters, not an address: its
    // masked bits used to reach `is_closure_ptr` as a pointer (#11519).
    let raw = if (0x7FF8..=0x7FFF).contains(&top16)
        && !crate::value::is_short_string_bits(bits)
        && !crate::value::is_growing_string_bits(bits)
    {
        (bits & 0x0000_FFFF_FFFF_FFFF) as usize
    } else {
        return std::ptr::null();
    };
    if raw < 0x1000 {
        return std::ptr::null();
    }
    // Only a word without a header of its own needs the search.
    let callable = bits & crate::value::TAG_MASK != crate::value::POINTER_TAG
        && crate::closure::is_closure_ptr(raw)
        || crate::proxy_hooks::proxy_address(v).is_some()
            && crate::proxy_hooks::proxy_wraps_callable(v);
    if callable {
        raw as *const ClosureHeader
    } else {
        std::ptr::null()
    }
}
