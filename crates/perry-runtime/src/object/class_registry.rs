//! Class method vtable registry — enables runtime dispatch for
//! interface-typed and dynamically-typed method calls. Each class
//! registers its methods, getters, and setters at startup;
//! `js_native_call_method` / `js_dynamic_object_get_property` look up
//! the vtable by the object's `class_id` when static dispatch isn't
//! possible. Also home for `call_vtable_method` and the parent-chain
//! registration helpers used by codegen. A by-name call of a class
//! instance's string-keyed method does not consult the vtable: its
//! prototype chain's shapes answer it (`native_call_method::class_holder`).
//!
//! Split out of `object/mod.rs` (issue #1103). Pure relocation — no
//! logic changes.
//!
//! Further split into topical sub-modules (chore: split-large-files). The
//! implementation lives in the sibling modules declared below; this trunk
//! keeps the shared `class_handles` re-export and re-exports every item that
//! other modules reach via `crate::object::class_registry::<name>` (or via the
//! `pub use class_registry::*` glob in `object/mod.rs`). Pure relocation.

pub use super::class_handles::{
    FetchHandleKindProbeFn, HandleMethodDispatchFn, HandleOwnPropertyNamesDispatchFn,
    HandlePropertyDispatchFn, HandlePropertySetDispatchFn, HandlePrototypeDispatchFn,
    HttpClientHandleKindProbeFn, HttpServerHandleKind, HttpServerHandleKindProbeFn,
    NetSocketHandleProbeFn, StreamHandleKindProbeFn, StreamHandleProbeFn, TlsHandleKindProbeFn,
    fetch_handle_kind_probe, handle_method_dispatch, handle_own_property_names_dispatch,
    handle_property_dispatch, handle_property_set_dispatch, handle_prototype_dispatch,
    handle_receiver_value, http_client_handle_kind_probe, http_server_handle_kind_probe,
    js_register_fetch_handle_kind_probe, js_register_handle_method_dispatch,
    js_register_handle_own_property_names_dispatch, js_register_handle_property_dispatch,
    js_register_handle_property_set_dispatch, js_register_handle_prototype_dispatch,
    js_register_http_server_handle_kind_probe, js_register_net_socket_handle_probe,
    js_register_stream_handle_kind_probe, js_register_stream_handle_probe,
    js_register_tls_handle_kind_probe, net_socket_handle_probe, stream_expando_set,
    stream_handle_id, stream_handle_kind_probe, stream_handle_probe, tls_handle_kind_probe,
};
use super::*;

pub(crate) mod borrowed_method;
mod builtin_alias_construct;
mod class_meta;
mod construct;
pub(crate) use builtin_alias_construct::construct_weak;
pub(crate) use construct::allocate_plain_instance;
pub(crate) use construct::construct_collection;
#[cfg(feature = "regex-engine")]
pub(crate) use construct::construct_two_rooted;
pub(crate) use construct::{OrdinaryInstanceof, ordinary_compiled_function_has_instance};
pub(crate) use construct::{construct_rooted_arguments, scan_current_new_target_root_mut};
pub(crate) use construct::{construct_stream_family, constructor_prototype_bits};
pub(in crate::object) use construct::{
    web_text_construct, web_url_construct, web_webcrypto_construct, web_webfetch_construct,
};
mod decl_accessors;
pub(crate) mod declarations;
pub(crate) use decl_accessors::{
    class_chain_setter_apply, evaluation_static_accessor, install_decl_prototype_accessor_at,
    install_evaluation_static_accessor, instance_chain_getter_value, instance_chain_setter_apply,
    instance_chain_setter_apply_bytes, instance_proto_accessor_bytes, invoke_instance_getter,
};
pub use declarations::{
    CLASS_MEMBER_GETTER, CLASS_MEMBER_METHOD, CLASS_MEMBER_REST, CLASS_MEMBER_SETTER,
    CLASS_MEMBER_SYNTHETIC_ARGUMENTS, ClassDeclaration, ClassMemberDecl,
    js_register_class_declaration,
};
mod decl_prototype_birth;
pub(crate) mod dispatch;
pub(crate) mod evaluation_heritage;
pub(crate) mod inherited_evaluation;
pub(crate) use evaluation_heritage::{
    active_class_evaluation_parent, class_evaluation_is_active, instance_pinned_constructing_class,
    is_self_heritage_value, pin_instance_constructing_class, push_active_class_evaluation,
};
#[cfg(test)]
#[path = "class_registry/borrowed_method_tests.rs"]
mod borrowed_method_tests;
#[cfg(test)]
#[path = "class_registry/decl_method_slots_tests.rs"]
mod decl_method_slots_tests;
#[cfg(test)]
#[path = "class_registry/decl_prototype_birth_tests.rs"]
mod decl_prototype_birth_tests;
#[cfg(test)]
#[path = "class_registry/evaluation_dispatch_tests.rs"]
mod evaluation_dispatch_tests;
mod function_prototype;
mod gc_roots;
pub(crate) mod parent_static;
mod prototype_methods;
pub(crate) mod prototype_objects;
mod realm_forget;
#[cfg(test)]
pub(crate) use realm_forget::clear_class_identity_word;
#[cfg(test)]
#[path = "class_registry/realm_forget_tests.rs"]
mod realm_forget_tests;
mod registration;
mod state;
pub use realm_forget::perry_class_registry_forget_range_v1;
mod vm_brand;

// Static accessors are accessor properties of the class function object
// (`object::class_value`); the ClassBody defaults are shared with instance
// accessors.
pub(crate) use crate::object::class_value::CLASS_ACCESSOR_DEFAULT_ATTRS;

// ── state.rs ────────────────────────────────────────────────────────────────
pub use state::async_local_storage_prototype_value;
pub(crate) use state::async_resource_prototype_value;
#[cfg(test)]
pub(crate) use state::class_decl_prototype_object_root_store;
pub(crate) use state::retire_displaced_decl_prototype;
pub(crate) use state::stashed_dynamic_parent_value;
pub use state::{
    AccessorDecl, CLASS_DYNAMIC_PARENT_VALUE, CLASS_METHOD_BIND_LENGTHS, CLASS_OBJECT_VALUES,
    CLASS_PARENT_CLOSURES, CLASS_PROTOTYPE_OBJECTS, CLASS_STATIC_ACCESSORS,
    CLASS_STATIC_METHOD_BIND_LENGTHS, CLASS_STATIC_METHODS, CLASS_STRING_MEMBER_ORDERS,
    REGISTERED_CLASS_IDS,
};
pub(crate) use state::{
    CLASS_OBJECT_EVER, ClassDeclarationValueKind, builtin_parent_ctor_in_chain,
    class_decl_prototype_object, class_decl_prototype_value,
    class_decl_prototype_value_for_instance_class, class_decl_prototype_value_selected,
    class_declaration_value, class_declaration_value_known, class_declaration_value_store,
    class_declaration_value_store_known, class_delete_own_dynamic_prop,
    class_dynamic_prop_root_store, class_has_own_dynamic_prop, class_id_for_decl_prototype_object,
    class_method_entry_at, class_method_entry_bytes, class_object_value_for_cid,
    class_object_value_root_store, class_own_dynamic_prop_names, class_own_enumerable_field_names,
    class_own_static_field_value, class_own_static_field_value_bytes,
    class_own_string_member_names, class_parent_closure, class_parent_closure_root_store,
    class_proto_key_deleted, class_proto_key_deleted_bytes, class_prototype_member_names,
    class_prototype_object_addr_index_contains, class_prototype_object_addr_index_rekey,
    class_prototype_object_root_store, class_ref_dynamic_prop_root_store,
    class_register_declared_static_global_slot, class_static_alias_sync,
    class_static_clear_defined_attrs, class_static_defined_attrs, class_static_defined_attrs_bytes,
    class_static_key_deleted, class_static_key_deleted_bytes, class_static_prototype,
    class_static_prototype_root_clear, class_static_prototype_root_store,
    class_static_set_defined_attrs, class_static_set_defined_attrs_bytes,
    creation_realm_object_prototype_bits, decl_prototype_identity_id, global_object_prototype_bits,
    holder_class, holder_id, is_bound_native_constructor_closure_value,
    is_non_constructable_builtin_function_value, member_class_id, parent_closure_in_chain,
    proto_member_has_no_string_key_bytes, template_has_class_objects,
    throw_non_constructable_builtin_function,
};

// ── prototype_objects.rs ────────────────────────────────────────────────────
pub use prototype_objects::{
    NEXT_SYNTHETIC_CLASS_ID, js_set_function_prototype, js_set_prototype_property,
};
pub(crate) use prototype_objects::{
    SYNTHETIC_CLASS_ID_BASE, class_holder_prototype, class_holder_word, class_holder_word_selected,
    class_prototype_object, ensure_function_prototype_object, object_proto_chain_symbol_slot,
    resolve_proto_chain_field, resolve_proto_chain_field_noting_miss,
    resolve_proto_chain_field_with_receiver, resolve_proto_chain_symbol,
    synthetic_class_prototype_object,
};
#[cfg(test)]
pub(crate) use prototype_objects::{SYNTHETIC_CLASS_ID_END, test_alloc_synthetic_class_id};

// ── class_meta.rs ───────────────────────────────────────────────────────────
#[cfg(test)]
pub(crate) use class_meta::test_text_encoding_stream_new_with_constructor;
pub(crate) use class_meta::text_decoder_bool_option;
pub use class_meta::{
    CLASS_ID_COMPRESSION_STREAM, CLASS_ID_DECOMPRESSION_STREAM, CLASS_ID_TEXT_DECODER_STREAM,
    CLASS_ID_TEXT_ENCODER_STREAM,
};
pub use class_meta::{
    CLASS_LENGTHS, CLASS_NAMES, class_length_for_id, class_name_for_id, class_ref_inspect_label,
    class_ref_to_string, class_source_for_id, js_compression_stream_new,
    js_decompression_stream_new, js_register_class_length, js_register_class_source,
    js_register_class_source_static, js_text_decoder_stream_new, js_text_encoder_stream_new,
};
pub(crate) use class_meta::{
    identify_global_builtin_constructor, report_dispatch_miss,
    text_encoding_stream_new_with_constructor,
};
pub(crate) use class_meta::{js_register_class_id, js_register_class_name};
// ── prototype_methods.rs ────────────────────────────────────────────────────
#[cfg(test)]
pub(crate) use prototype_methods::class_prototype_set;
pub(crate) use prototype_methods::js_class_object_define_static_private;
#[cfg(test)]
pub(crate) use prototype_methods::{
    js_class_register_static_field, js_register_function_prototype_method,
};
pub(crate) use prototype_methods::{
    js_get_function_prototype_method, js_register_prototype_method,
};

// ── construct.rs / vm_brand.rs ──────────────────────────────────────────────
pub(crate) use construct::{
    extends_target_must_throw, is_callable_function_value, js_value_is_constructor,
    nm_ctor_child_process, nm_ctor_cluster, nm_ctor_events, nm_ctor_fs, nm_ctor_readline,
    nm_ctor_repl, nm_ctor_stream, nm_ctor_tls, nm_ctor_tty, nm_ctor_vm, nm_ctor_wasi,
    promise_parent_in_chain, unwrap_bound_construct_chain,
};
pub(crate) use construct::{
    js_class_value_super_construct_site, js_new_function_construct_with_new_target,
};
pub use construct::{js_ctor_return_override, js_new_function_construct, js_new_target_value};
pub use function_prototype::js_function_prototype_value_for_read;
pub(crate) use function_prototype::{
    function_would_have_own_prototype, ordinary_function_prototype_value_for_read,
};
pub(crate) use vm_brand::brand_vm_script_instance;

// ── gc_roots.rs ─────────────────────────────────────────────────────────────
pub(crate) use gc_roots::{
    new_class_side_table_root_scan_state, scan_class_side_table_roots_mut_step,
};
pub use gc_roots::{scan_class_side_table_roots, scan_class_side_table_roots_mut};
#[cfg(test)]
pub(crate) use gc_roots::{
    test_class_decl_prototype_object_root_addr, test_class_dynamic_prop_root_bits,
    test_class_parent_closure_root_addr, test_class_prototype_method_value_root_bits,
    test_class_prototype_object_root_addr, test_clear_class_side_table_roots,
    test_seed_class_decl_prototype_object_root, test_seed_class_dynamic_prop_root,
    test_seed_class_prototype_method_value_root, test_seed_class_prototype_object_root,
};

// ── registration.rs ─────────────────────────────────────────────────────────
pub use registration::is_class_id_registered;
pub(crate) use registration::{
    class_accessor_function_value, class_accessor_function_value_bytes,
    class_accessor_source_func_ptr, class_own_accessor_ptrs_at, class_own_accessor_ptrs_bytes,
    class_own_setter_length_at, class_own_setter_length_bytes,
    class_registered_static_accessor_ptrs, class_registered_static_accessor_ptrs_bytes,
    invalidate_class_string_member_order,
};
#[cfg(test)]
pub(crate) use registration::{
    js_register_class_getter, js_register_class_method, js_register_class_method_entry,
    js_register_class_method_with_entry, js_register_class_prototype_shape,
    js_register_class_setter,
};
#[cfg(test)]
pub(crate) use registration::{
    js_register_class_static_getter, js_register_class_string_member_order,
};

// ── dispatch.rs ─────────────────────────────────────────────────────────────
pub(crate) use dispatch::{
    call_vtable_method, call_vtable_method_value, call_vtable_method_with_private_brand,
    fetch_parent_kind_in_chain,
};

// ── parent_static.rs ────────────────────────────────────────────────────────
pub(crate) use parent_static::js_class_static_method_call;
pub(crate) use parent_static::{
    call_private_static_method_for_owner, call_registered_static_method,
    class_dynamic_static_accessor_descriptor, class_dynamic_static_accessor_descriptor_bytes,
    class_dynamic_static_accessor_getter_value_bytes, class_has_own_static_method,
    class_has_own_symbol_member, class_has_symbol_member_in_chain, class_method_bind_length_bytes,
    class_method_slot_owner, class_method_slot_target, class_method_slot_value,
    class_method_slot_value_bytes, class_object_birth_prototype, class_object_own_field_bytes,
    class_object_owns_key_bytes, class_object_pinned_parent, class_own_static_method_code,
    class_own_static_method_code_bytes, class_own_static_method_entry,
    class_private_instance_getter_value, class_private_instance_setter_apply,
    class_static_accessor_getter_value, class_static_accessor_getter_value_bytes,
    class_static_accessor_setter_apply, class_static_accessor_setter_apply_bytes,
    dynamic_value_class_id, get_parent_class_id, install_prototype_symbol_members,
    lookup_static_method_in_chain, lookup_static_method_in_chain_bytes, lookup_static_method_owner,
    lookup_static_method_owner_bytes, register_class, register_class_dynamic_static_accessor,
    static_accessor_in_chain,
};
pub use parent_static::{
    is_class_object_ptr, is_class_object_value, is_registered_class_prototype_object,
    js_get_dynamic_parent_value, js_object_mark_class, js_register_class_parent,
    js_register_class_parent_dynamic,
};
#[cfg(test)]
pub(crate) use parent_static::{
    js_register_class_computed_accessor, js_register_class_computed_method,
    js_register_class_static_method,
};

/// `PERRY_GC_CENSUS`: the class metadata family (names, vtables, static
/// members, prototype tables, parent edges). Estimated bytes include the
/// `String` keys the nested maps own.
pub(crate) fn class_registry_census() -> Vec<crate::gc::census::SideTableRow> {
    use crate::gc::census::{map_bytes, set_bytes};
    let mut rows: Vec<crate::gc::census::SideTableRow> = Vec::new();
    if let Ok(g) = class_meta::CLASS_NAMES.read()
        && let Some(m) = g.as_ref()
    {
        let inner: usize = m.values().map(|s| s.capacity()).sum();
        rows.push(("class.names", m.len(), map_bytes(m) + inner));
    }
    if let Ok(index) = declarations::CLASS_DECLARATIONS.read() {
        let (mut classes, mut members) = (0usize, 0usize);
        for decl in index.declarations() {
            classes += 1;
            members += decl.members().len();
        }
        // The declarations themselves are image constants; the index is one
        // address per class.
        rows.push((
            "class.declarations(members)",
            members,
            classes * std::mem::size_of::<usize>(),
        ));
    }
    if let Ok(g) = state::CLASS_STATIC_METHODS.read()
        && let Some(m) = g.as_ref()
    {
        let mut entries = 0usize;
        let mut inner = 0usize;
        for t in m.values() {
            entries += t.len();
            inner += map_bytes(t) + t.keys().map(|k| k.capacity()).sum::<usize>();
        }
        rows.push(("class.static_methods", entries, map_bytes(m) + inner));
    }
    if let Ok(g) = state::CLASS_METHOD_BIND_LENGTHS.read()
        && let Some(m) = g.as_ref()
    {
        let inner: usize = m.keys().map(|(_, k)| k.capacity()).sum();
        rows.push(("class.method_bind_lengths", m.len(), map_bytes(m) + inner));
    }
    if let Ok(g) = state::REGISTERED_CLASS_IDS.read()
        && let Some(m) = g.as_ref()
    {
        rows.push(("class.registered_ids", m.len(), set_bytes(m)));
    }
    state::CLASS_PROTOTYPE_OBJECTS.with(|lock| {
        if let Ok(g) = lock.read()
            && let Some(m) = g.as_ref()
        {
            rows.push(("class.prototype_objects", m.len(), map_bytes(m)));
        }
    });

    state::CLASS_DECLARED_STATIC_GLOBAL_SLOTS.with(|slots| {
        let slots = slots.borrow();
        let mut entries = 0usize;
        let mut inner = 0usize;
        for fields in slots.values() {
            entries += fields.len();
            inner += map_bytes(fields) + fields.keys().map(|key| key.capacity()).sum::<usize>();
        }
        rows.push((
            "class.declared_static_global_slots",
            entries,
            map_bytes(&slots) + inner,
        ));
    });
    if let Some((entries, bytes)) = super::class_meta_registry::parent_map_census() {
        rows.push(("class.parent_registry", entries, bytes));
    }
    rows
}

pub(crate) use state::{
    reserved_global_builtin_parent_name, reserved_native_parent_constructor_value,
    reserved_native_parent_prototype_bits, static_parent_prototype_bits,
};
