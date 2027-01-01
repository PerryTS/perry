//! Object representation for Perry
//!
//! Objects are heap-allocated with a header containing:
//! - Class ID (for type checking and vtable lookup)
//! - Parent/shape ID (for inheritance and descriptor lookup)
//! - Metadata pointer (for overflow storage and descriptor overrides)
//! - Fields array (inline)
use crate::ArrayHeader;
use crate::JSValue;
use crate::arena::arena_alloc_gc;
use std::cell::{Cell, RefCell};
use std::ptr;
use std::sync::RwLock;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering};
/// Minimum number of inline field slots an ordinary allocation (`js_object_alloc`
/// and the inline `new`) reserves, even when it has fewer fields. A birth on a
/// compiler-fixed layout (`object/layout_desc.rs`) has exactly its declared
/// slots, so no reader may assume the floor: a positional slot read or write is
/// bounded by the object's own allocation, `object_inline_capacity` (a read
/// past it walks into the next arena object). It is centralized here so the
/// allocators move in lockstep. (Also mirrored in
/// perry-codegen `lower_call/new_alloc.rs` MIN_FIELD_SLOTS for the inline-`new`
/// path and `expr::inline_slot_floor::INLINE_SLOT_FLOOR` for the emitted bounds
/// checks; paired by `inline_slot_floor_matches_codegen` here and
/// `inline_slot_floor_matches_runtime` there.)
///
/// # Why this number is a footprint dial, not a safety one (#7916)
///
/// It is *the* padding term in a small object's size:
/// `8 (GcHeader) + 16 (ObjectHeader) + 8 * max(field_count, INLINE_SLOT_FLOOR)`.
/// At 4, a two-field literal `{a, b}` costs **56 bytes to store 16 bytes of
/// payload**, of which 16 bytes are slots 2–3 that the shape can never use —
/// `gc-handoff/bench/retain.ts` writes 216 MB to store 48 MB of doubles.
///
/// Lowering it is sound at any value because `field_count` is *capped* by the
/// same expression it feeds: the by-name append path
/// (`field_set_by_name/tail.rs`) only advances the descriptor's live count for a slot it placed
/// INLINE, and anything at or past `alloc_limit` spills to overflow storage
/// instead. So `alloc_limit` is a fixed point of the allocation — it can never
/// grow past the physical slot count — and the floor is purely a
/// *growth-headroom* dial for objects that gain properties by name after birth.
/// (#6712 moved it 8 → 4 on the same reasoning; #7916 moved it 4 → 2.)
///
/// 2 rather than 1 or 0: those three are indistinguishable in footprint for
/// every shape in the perf corpus (a 2-field literal allocates 2 slots under
/// all of them), so 2 is chosen as the one that keeps the most inline headroom
/// for a dynamically-grown `{}` at zero byte cost.
pub(crate) const INLINE_SLOT_FLOOR: usize = 2;
// Submodules (issue #1103): behavior-preserving split of the former
// 11.2k-line object.rs. Public re-exports keep FFI symbols stable.
mod image_keys;
#[cfg(test)]
mod test_root_helpers;
#[cfg(test)]
pub(crate) use test_root_helpers::*;
pub(crate) mod alloc;
mod alloc_basic;
pub(crate) mod alloc_plain;
mod assign;
pub(crate) mod spread;
pub use spread::js_object_spread_fresh;
pub(crate) use spread::{plain_data_entry, plain_data_len};
#[cfg(test)]
mod own_body_tests;
#[cfg(test)]
mod plain_data_tests;
#[cfg(test)]
mod pointer_shaped_number_tests;
#[cfg(test)]
mod raw_ptr_from_value_tests;
#[cfg(test)]
mod spread_tests;
pub use alloc::{
    js_object_alloc, js_object_alloc_fast, js_object_alloc_fast_with_parent,
    js_object_alloc_null_proto, js_object_alloc_null_proto_entries,
    js_object_alloc_null_proto_ordinary, js_object_alloc_plain, js_object_alloc_with_parent,
    js_object_coerce,
};
pub(crate) use alloc_basic::object_alloc_plain_born;
pub(crate) use alloc_basic::{
    object_alloc_born, object_alloc_branded, object_alloc_plain, object_alloc_unpublished,
};
pub(crate) use alloc_basic::{object_alloc_prototype_old, object_alloc_prototype_old_null_proto};
#[allow(unused_imports)]
pub(crate) use alloc_plain::mark_object_plain_ordinary;
pub(crate) use assign::*;
mod json_construction;
pub(crate) use json_construction::{
    object_from_inline_json_fields, object_from_json_fields_preinstalled,
    try_empty_json_object_preinstalled, try_object_from_inline_json_fields,
    try_object_from_prevalidated_one_field,
};
pub(crate) mod arg_cells;
mod arguments;
#[cfg(test)]
mod arguments_bundle_tests;
#[cfg(test)]
mod arguments_forward_tests;
#[cfg(test)]
mod arguments_latch_tests;
pub(crate) mod array_field_head;
pub use array_field_head::js_own_data_or_undefined;
#[cfg(test)]
mod array_field_head_tests;
mod array_object_ops;
pub(crate) mod assert;
mod bigint_dispatch;
pub(crate) mod buffer_dispatch;
mod class_accessor_guard;
pub(crate) mod class_changes;
mod class_constructors;
pub(crate) mod class_env;
mod class_gc_roots;
mod class_handles;
pub mod class_image;
pub(crate) mod class_registry;
#[cfg(test)]
mod rooted_args_tests;
#[cfg(test)]
pub(crate) use class_registry::clear_class_identity_word;
/// A perry/thread worker realm inheriting its spawner's class evaluations.
pub(crate) use class_registry::inherited_evaluation;
mod class_super_chain;
pub(crate) mod class_value;
pub(crate) mod default_derived_constructor;
#[cfg(test)]
mod zeroed_cache_tests;
use crate::codegen_abi::LayoutWord;
pub use class_registry::async_local_storage_prototype_value;
pub(crate) use class_registry::async_resource_prototype_value;
pub(crate) use class_registry::class_registry_census;
#[cfg(feature = "regex-engine")]
pub(crate) use class_registry::construct_two_rooted;
pub(crate) use class_registry::{
    ClassDeclarationValueKind, construct_rooted_arguments, scan_current_new_target_root_mut,
};
pub(crate) mod accessor_pair;
#[cfg(feature = "attr-census")]
pub(crate) mod attr_census;
pub(crate) mod canonical_keys;
mod census;
mod constfn_key_add;
pub(crate) mod field_rep;
pub(crate) mod field_rep_store;
pub(crate) mod key_attrs;
pub(crate) mod key_view;
pub mod slot_value;
pub(crate) use census::object_tables_census;
#[cfg(test)]
mod bound_method_receiver_tests;
mod collection_proto_thunks;
mod data_view_registry;
mod dataview_proto_thunks;
pub(crate) mod date_proto_thunks;
pub(crate) mod decl_fill_members;
pub(crate) mod delete_last_key;
mod delete_rest;
pub(crate) mod descriptors;
mod disposable_proto_thunks;
pub(crate) mod exotic_expando;
pub(crate) mod field_get_set;
pub(crate) mod overflow;
pub(crate) use field_get_set::scan_accessor_receiver_override_root_mut;
mod field_set_by_name;
pub(crate) mod function_own_put;
mod gc_slots;
pub(crate) use gc_slots::{
    gc_field_slot_count, gc_field_slot_range, gc_shape_keys_edge_slot,
    gc_shape_prototype_edge_slot, rebuild_array_layout_from_slots, rebuild_object_field_layout,
};
pub mod blob_options;
pub(crate) mod fetch_prototypes;
pub(crate) mod global_fetch;
pub(crate) use global_fetch::scan_pending_fetch_signal_root_mut;
pub(crate) mod global_this;
/// Lane 3: the (receiver shape, key) -> (holder, slot) cache that gives an
/// INHERITED read an inline-cache hit. See the module docs for the guard and
/// the GC contract.
pub(crate) mod store_key;
#[cfg(feature = "dyn-eval")]
pub(crate) use global_this::install_dyn_eval;
pub(crate) use global_this::{
    bind_without_realm_global, birth_lazy_family, birth_unborn_family_of,
    birth_without_realm_global, family_is_unborn, namespace_without_realm_global,
    unborn_declared_statics_of,
};
#[cfg(feature = "temporal")]
pub(crate) use global_this::{
    install_temporal_namespace as global_this_install_temporal_namespace,
    temporal_ctor_kind_impl as global_this_temporal_ctor_kind,
    temporal_kind_prototype as global_this_temporal_kind_prototype,
    temporal_subclass_super as global_this_temporal_subclass_super,
};
// Generated and compared byte for byte by `builtin_chain_image_is_current`.
#[rustfmt::skip]
#[path = "runtime_layouts/builtin_chain_image.rs"]
pub(crate) mod builtin_chain_image;
mod builtin_method;
pub(crate) use builtin_method::{call_enters, enters_body};
pub(crate) mod builtin_namespace;
pub mod builtin_proto;
pub(crate) mod builtin_proto_entries;
#[cfg(feature = "native-host-objects")]
pub mod builtin_proto_host;
pub(crate) mod chain_desc;
pub mod handle_expando;
pub(crate) mod http_handle_prototype;
pub(crate) mod owned_state_bag;
pub(crate) mod prop_plan;
pub(crate) mod proto_validity;
pub(crate) mod shape_store;
pub(crate) mod ui_state_handle;
pub(crate) use global_this::{
    ERROR_CONSTRUCTOR_PTR, default_prepare_stack_trace_func_ptr, is_array_prototype_method_value,
    scan_error_constructor_root_mut,
};
mod global_this_tables;
mod groupby;
pub(crate) mod has_own_helpers;
pub(crate) mod instanceof;
#[cfg(test)]
mod keys_walk_accessor_tests;
mod live_slots;
mod null_stub;
mod side_table_roots;
pub(crate) mod string_wrapper;
pub(crate) use live_slots::object_live_slot_count;
pub use live_slots::{js_object_live_slot_count, perry_object_header_abi_revision};
pub(crate) use live_slots::{
    object_inline_capacity, object_physical_capacity, set_object_live_slot_count,
};
pub(crate) use null_stub::null_stub_value;
pub use null_stub::{js_unresolved_default_call, js_unresolved_namespace_stub};
#[cfg(test)]
pub(crate) use side_table_roots::test_transition_cache_insert;
pub(crate) use side_table_roots::{
    prune_dead_transition_cache_entries, prune_dead_transition_cache_entries_young,
};
pub use side_table_roots::{
    scan_shape_cache_roots, scan_shape_cache_roots_mut, scan_transition_cache_roots,
    scan_transition_cache_roots_mut,
};
#[cfg(test)]
pub(crate) use side_table_roots::{
    test_seed_transition_cache_entry, test_transition_cache_occupancy,
};
#[cfg(test)]
mod class_birth_rep_tests;
#[cfg(test)]
mod field_rep_store_tests;
pub(crate) mod iterator_ctor;
pub(crate) mod iterator_prototypes;
pub(crate) mod map_set_subclass;
pub mod method_call;
pub mod method_site;
pub(crate) mod slot_store;
pub(crate) use slot_store::{store_object_field_slot, store_object_field_slot_layout_deferred};
pub(crate) mod deferred_namespace;
#[cfg(test)]
mod deferred_namespace_tests;
mod namespace_create;
pub(crate) mod native_call_method;
pub(crate) mod native_get;
// `pub(crate)` (#340/#341): a family that owns its prototypes outside this
// module (`timer.rs`) installs their method names and `.length` through here.
pub(crate) mod native_method_install;
pub(crate) mod native_module;
mod nm_namespace_hooks;
pub(crate) use native_module::class_ref_id;
#[cfg(feature = "native-host-objects")]
pub use native_module::host_method::{
    bound_method_authored_code_v1, existing_class_method_body_code_v2,
    runtime_function_body_code_v1,
};
pub(crate) use native_module::install_native_module_vtable;
pub(crate) use native_module::{
    SYMBOL_BOUND_METHOD_NAME, class_method_entry_source_func_ptr, class_method_home_id,
};
pub(crate) use native_module::{class_instance_has_method, class_method_value_target};
mod native_module_crypto_key_object;
pub mod native_module_crypto_random;
mod native_module_dispatch;
pub(crate) mod native_module_registry;
pub(crate) use native_module_registry::install_readline_constructor_metadata;
pub(crate) use native_module_registry::js_nm_enable_install_all;
pub(crate) use native_module_registry::js_nm_install_v8;
pub(crate) use native_module_registry::nm_attach_lookup;
pub(crate) use native_module_registry::nm_ctor_lookup;
pub(crate) use native_module_registry::nm_util_installed;
pub(crate) use native_module_registry::nm_v8_subclass_init;
// Re-exported for submodule installers that delegate to a native module.
#[cfg(test)]
pub(crate) use native_module_registry::js_nm_install_events;
pub(crate) use native_module_registry::{
    js_install_global_value_surfaces, js_nm_install_fs, js_nm_install_module, js_nm_install_perf,
    js_nm_install_process, js_nm_install_tls, js_nm_install_util,
};
mod literal_constructor;
mod native_module_stream;
pub(crate) mod native_this_alias;
pub(crate) mod node_http2;
mod node_http_known_headers;
pub(crate) mod node_http_plain_fields;
pub(crate) mod node_http_prototypes;
mod node_http_server;
mod object_literal_ops;
pub(crate) mod object_ops;
pub(crate) mod own_override;
#[cfg(test)]
mod own_override_array_site_tests;
#[cfg(test)]
mod own_override_builtin_install_tests;
#[cfg(test)]
mod own_override_push_tests;
mod server_async_dispose;
pub(crate) use object_ops::{
    ensure_key_in_keys_array, install_builtin_accessor, install_builtin_accessor_with_attrs,
    install_builtin_getter, install_own_builtin_accessor,
};
mod object_ops_frozen;
mod polymorphic_index;
#[cfg(test)]
mod polymorphic_index_sso_tests;
#[cfg(test)]
mod polymorphic_index_symbol_tests;
mod primitive_proto_thunks;
mod property_key;
pub(crate) mod prototype_chain;
pub(crate) mod shape_carriers;
// The MODULE is always compiled, so its unit tests always run and the
// classifier cannot bit-rot behind a feature nobody builds. Every CALL SITE is
// `#[cfg(any(test, feature = "shape-mint-diag"))]` at the mint funnel (the
// other hooks are feature-only), so a stock non-test build never
// reaches it and the linker drops it: the shipped runtime pays nothing.
mod class_family_birth;
mod function_family_birth;
pub mod layout_desc;
pub(crate) mod native_instance_layout;
pub(crate) use shapes::layout_probe;
pub(crate) use shapes::shapes_store::key_add_edge;
#[cfg(test)]
mod layout_desc_tests;
pub mod runtime_layouts;
pub(crate) mod shadow;
#[cfg(any(test, feature = "shape-mint-diag"))]
pub(crate) mod shape_mint_census;
pub(crate) mod shapes;
pub(crate) mod static_shapes;
pub(crate) use shapes::ShapeTable;
mod prototype_helpers;
mod reflect_support;
mod reserved_floor;
pub(crate) use reserved_floor::{
    ensure_reserved_floor_keys, reserved_slot_floor_for_class_id, reserved_slot_floor_for_object,
    runtime_receiver_declines_key_add,
};
pub(crate) mod regex_proto_thunks;
#[cfg(feature = "regex-engine")]
pub(crate) mod regex_read_sites;
// Object-owned overflow storage.
// Split out of this file to stay under the 2000-line CI cap; the sibling
// `object::*` modules reach these through `use super::*`, so re-export the
// names they use (the rest stay internal to `spill`).
mod spill;
#[cfg(test)]
pub(crate) use spill::{
    SpillSafepointHook, TEST_LAYOUT_NOTE_SLOT_CALLS, test_set_spill_safepoint_hook,
};
pub(crate) use spill::{
    learned_inline_field_count, learned_inline_fields_hot_addr, overflow_get, overflow_set,
    reserve_object_spill, spill_reserve_claimed, spill_store_would_be_in_capacity,
};
mod string_proto_thunks;
#[cfg(feature = "temporal")]
mod temporal_proto;
pub(crate) mod typed_array_chain;
mod typed_array_define;
pub(crate) mod typed_array_proto_thunks;
mod util_types;
pub(crate) mod view_brand;
mod weakref_proto_thunks;
mod websocket_global;
pub(crate) use websocket_global::js_web_socket_new;
mod with_env;
// Issue #1103 follow-up: behavior-preserving split of the residual top-level
// helpers that lived directly in `object/mod.rs`.
mod class_meta_registry;
pub(crate) mod descriptor_state;
pub(crate) mod this_binding;
mod to_string_tag;
pub use alloc::*;
pub use arguments::*;
pub(crate) use array_object_ops::*;
pub use assert::*;
pub(crate) use bigint_dispatch::*;
pub use buffer_dispatch::*;
pub use class_constructors::*;
pub use class_env::*;
pub use class_gc_roots::scan_class_inheritance_roots_mut;
#[cfg(test)]
pub(crate) use class_gc_roots::{
    test_class_parent_closure_root, test_class_prototype_object_root,
    test_clear_class_inheritance_roots, test_seed_class_inheritance_roots,
    test_seed_class_parent_closure_root,
};
pub use class_registry::*;
pub(crate) use collection_proto_thunks::{
    is_builtin_map_set_value, is_builtin_set_add_value, render_incompatible_receiver,
    throw_incompatible_receiver,
};
pub(crate) use data_view_registry::{extends_builtin_data_view, extends_builtin_typed_array};
pub(crate) use date_proto_thunks::date_to_json_value;
pub use delete_rest::*;
pub use descriptors::*;
pub use field_get_set::*;
pub use field_set_by_name::*;
pub(crate) use global_this::is_async_generator_instance_value;
pub use global_this::*;
pub use global_this_tables::BuiltinConstructorIdentity;
pub(crate) use global_this_tables::*;
pub use groupby::*;
pub use instanceof::*;
pub(crate) use iterator_prototypes::{
    attach_iterator_prototype, attach_wrap_for_valid_iterator_prototype,
    call_overridden_iterator_next, ensure_url_search_params_iterator_prototype,
    iterator_next_property_owner, iterator_prototype_for_class_id,
    iterator_prototypes_materialized, iterator_step_method_is_builtin,
};
pub use namespace_create::*;
pub use native_call_method::*;
pub use native_module::*;
pub(crate) use native_module_dispatch::*;
pub(crate) use native_module_stream::*;
pub(crate) use nm_namespace_hooks::{
    NmEeOps, NmMember, NmNamespaceOps, arm_nm_ee_ops, arm_nm_namespace_ops, nm_delete_member,
    nm_ee_ops, nm_namespace_ops,
};
pub use object_literal_ops::*;
pub use object_ops::*;
pub use object_ops_frozen::*;
pub use polymorphic_index::*;
pub(crate) use primitive_proto_thunks::primitive_proto_method_value;
pub use property_key::*;
pub(crate) use prototype_helpers::*;
pub(crate) use reflect_support::*;
pub(crate) use typed_array_define::{
    TypedArrayDefineOutcome, TypedArrayOwnIndex, typed_array_define_own_property,
    typed_array_own_index,
};
pub use util_types::*;
// #7947: weak-wrapper method dispatch (moved out of `weakref.rs`, which is at
// the 2000-line gate) plus the WeakRef/FinalizationRegistry arms and thunks.
pub(crate) use weakref_proto_thunks::install_weakref_proto_methods;
pub use weakref_proto_thunks::{
    delegate_if_not_weak_collection, dispatch_foreign_weak_receiver, is_weak_wrapper,
    try_weak_method_dispatch, weak_class_id_from_receiver, weak_wrapper_class_id,
};
pub use with_env::*;
// Re-exports for the residual-helper split (issue #1103 follow-up). Explicit
// named re-exports keep existing `crate::object::X` / bare-name call sites in
// the object submodules resolving unchanged.
#[cfg(test)]
pub(crate) use class_meta_registry::js_register_class_has_instance;
pub(crate) use class_meta_registry::js_register_class_to_string_tag;
pub(crate) use class_meta_registry::{
    builtin_error_prototype_name, class_generic_origin, extends_builtin_error, fetch_parent_kind,
    lookup_has_instance_hook, lookup_to_string_tag_hook, register_fetch_parent_kind,
};
pub use class_meta_registry::{js_register_class_extends_error, js_register_class_generic_origin};
pub(crate) use class_registry::borrowed_method::enter_borrowed_method;
pub(crate) use class_registry::evaluation_heritage::{
    active_class_evaluations_check_marks, active_class_evaluations_unwind_to,
};
#[cfg(test)]
pub(crate) use descriptor_state::test_may_have_descriptor_entry;
pub(crate) use descriptor_state::{
    AccessorDescriptor, PropertyAttrs, accessor_descriptor_keys_for_obj,
    class_instance_set_may_intercept, clear_accessor_descriptor, clear_accessor_descriptor_bytes,
    clear_property_attrs, clear_property_attrs_bytes, define_builtin_data_property,
    get_accessor_descriptor, get_accessor_descriptor_bytes, get_property_attrs,
    get_property_attrs_bytes, install_fresh_accessor_property, json_object_getter_value,
    mark_all_keys, object_has_descriptors, object_proto_may_intercept_key,
    own_descriptors_skip_key, owner_has_property_descriptors, owner_may_have_descriptor_entries,
    plain_custom_prototype_may_intercept, plain_data_write_may_intercept, reflect_getter,
    set_accessor_descriptor, set_accessor_descriptor_bytes, set_builtin_accessor_descriptor,
    set_builtin_property_attrs, set_property_attrs, set_property_attrs_bytes,
};
pub use fetch_prototypes::register_fetch_prototypes;
pub(crate) use field_get_set::FieldLookupCaches;
#[cfg(test)]
pub(crate) use field_get_set::private_lexical_brand_depth;
#[cfg(test)]
pub(crate) use field_get_set::private_lexical_brand_push;
#[cfg(test)]
pub(crate) use field_get_set::private_member_access_hints_depth;
pub(crate) use field_get_set::{
    class_object_default_to_string, class_object_registry_serves_static,
    private_evaluation_brand_value, private_lexical_brand_check_marks, private_lexical_brand_pop,
    private_lexical_brand_push_at, private_lexical_brand_push_for, private_lexical_brand_unwind_to,
    private_member_access_hints_check_marks, private_member_access_hints_unwind_to,
    scan_private_lexical_brand_roots_mut, static_lexical_brand_push,
};
pub use global_fetch::register_blob_prototype;
#[cfg(test)]
pub(crate) use this_binding::derived_super_scope_push_at;
#[cfg(test)]
pub(crate) use this_binding::static_private_owner_depth;
#[cfg(test)]
pub(crate) use this_binding::static_private_owner_push_at;
pub(crate) use this_binding::{
    SuperNewTargetScope, derived_super_binding_check_marks, derived_super_binding_len,
    derived_super_binding_truncate, derived_super_binding_unwind_to,
    new_target_restore_after_throw, own_new_target, scan_dispatch_binding_roots_mut,
    set_construct_callee, static_private_owner_check_marks, static_private_owner_current,
    static_private_owner_for, static_private_owner_pop, static_private_owner_push,
    static_private_owner_unwind_to, static_this_arm, static_this_arm_if_unarmed,
    static_this_disarm, take_construct_callee,
};
pub use this_binding::{
    js_new_target_enter, js_new_target_get, js_new_target_leave, js_new_target_own,
    js_new_target_set, js_static_this_arm_classref, js_static_this_arm_value,
    js_static_this_resolve, js_static_this_resolve_class, js_this_coerce_sloppy,
};
pub(crate) use to_string_tag::fetch_handle_constructor_value;
pub(crate) use to_string_tag::host_builtin_to_string_tag;
pub(crate) use to_string_tag::js_object_to_string;
pub use to_string_tag::object_prototype_to_string;
pub(crate) use to_string_tag::typed_array_to_string_tag_name;
pub(crate) use to_string_tag::web_stream_interface_name;
pub use to_string_tag::{fetch_handle_property, web_stream_prototype_value};
/// An atomic GC root whose backing slot belongs to the calling Perry agent.
///
/// The public handle stays process-global and contains no heap address. Every
/// load, store and scanner visit resolves through `perry_thread_local!` to the
/// current thread's real atomic. This preserves the explicit atomic API at the
/// call sites while making it impossible to publish one arena's raw pointer to
/// another realm (#8002/#8003).
///
/// The handle names its slot's key type `R`, so a first touch on a thread
/// calls that key's own resolver directly. Helpers that must stay GC leaves
/// read these roots (`perry_family_run_admits` reads the generator
/// prototypes); a resolver behind a function pointer is a call the GC
/// call-effects graph cannot close. A holder that picks one of several roots
/// at run time takes the erased [`RealmAtomicI64Ref`] instead.
pub(crate) struct RealmAtomicI64<R: crate::tls_hot::HotResolve> {
    slot: &'static crate::tls_hot::HotKey<AtomicI64, R>,
}
impl<R: crate::tls_hot::HotResolve> RealmAtomicI64<R> {
    // `pub(crate)` so a family that owns its own prototype singletons can
    // declare them in its own module (`timer.rs`) instead of parking them here.
    pub(crate) const fn new(slot: &'static crate::tls_hot::HotKey<AtomicI64, R>) -> Self {
        Self { slot }
    }
    #[inline(always)]
    pub(crate) fn load(&self, ordering: Ordering) -> i64 {
        self.slot.with(|slot| slot.load(ordering))
    }
    #[inline(always)]
    pub(crate) fn store(&self, value: i64, ordering: Ordering) {
        self.slot.with(|slot| {
            crate::gc::runtime_store_root_atomic_raw_i64(slot, value, ordering);
        });
    }
    #[inline(always)]
    pub(crate) fn with_slot<T>(&self, f: impl FnOnce(&AtomicI64) -> T) -> T {
        self.slot.with(f)
    }
    /// This root behind a handle that does not name its key type.
    pub(crate) const fn erase(&self) -> RealmAtomicI64Ref {
        RealmAtomicI64Ref {
            slot: self.slot.erase(),
        }
    }
}
/// [`RealmAtomicI64`] with its key type erased, for holders that pick a root
/// at run time (the root scanners, a family's per-kind prototype). Its first
/// touch on a thread resolves through a function pointer.
#[derive(Clone, Copy)]
pub(crate) struct RealmAtomicI64Ref {
    slot: crate::tls_hot::HotRef<AtomicI64>,
}
impl RealmAtomicI64Ref {
    #[inline(always)]
    pub(crate) fn load(&self, ordering: Ordering) -> i64 {
        self.slot.with(|slot| slot.load(ordering))
    }
    #[inline(always)]
    pub(crate) fn store(&self, value: i64, ordering: Ordering) {
        self.slot.with(|slot| {
            crate::gc::runtime_store_root_atomic_raw_i64(slot, value, ordering);
        });
    }
    #[inline(always)]
    pub(crate) fn with_slot<T>(&self, f: impl FnOnce(&AtomicI64) -> T) -> T {
        self.slot.with(f)
    }
    #[cfg(test)]
    pub(crate) fn test_slot_addr(&self) -> usize {
        self.slot.with(|slot| slot as *const AtomicI64 as usize)
    }
}
/// `u64` twin of [`RealmAtomicI64`] for NaN-boxed root words.
pub(crate) struct RealmAtomicU64<R: crate::tls_hot::HotResolve> {
    slot: &'static crate::tls_hot::HotKey<AtomicU64, R>,
}
impl<R: crate::tls_hot::HotResolve> RealmAtomicU64<R> {
    const fn new(slot: &'static crate::tls_hot::HotKey<AtomicU64, R>) -> Self {
        Self { slot }
    }

    #[inline(always)]
    pub(crate) fn load(&self, ordering: Ordering) -> u64 {
        self.slot.with(|slot| slot.load(ordering))
    }

    #[inline(always)]
    pub(crate) fn with_slot<T>(&self, f: impl FnOnce(&AtomicU64) -> T) -> T {
        self.slot.with(f)
    }

    /// This root behind a handle that does not name its key type.
    pub(crate) const fn erase(&self) -> RealmAtomicU64Ref {
        RealmAtomicU64Ref {
            slot: self.slot.erase(),
        }
    }
}
/// `u64` twin of [`RealmAtomicI64Ref`].
#[derive(Clone, Copy)]
pub(crate) struct RealmAtomicU64Ref {
    slot: crate::tls_hot::HotRef<AtomicU64>,
}
impl RealmAtomicU64Ref {
    #[inline(always)]
    pub(crate) fn load(&self, ordering: Ordering) -> u64 {
        self.slot.with(|slot| slot.load(ordering))
    }

    #[inline(always)]
    pub(crate) fn with_slot<T>(&self, f: impl FnOnce(&AtomicU64) -> T) -> T {
        self.slot.with(f)
    }

    #[cfg(test)]
    pub(crate) fn test_slot_addr(&self) -> usize {
        self.slot.with(|slot| slot as *const AtomicU64 as usize)
    }
}

crate::perry_thread_local! {
    static HTTP_METHODS_CACHE_SLOT: AtomicU64 = const { AtomicU64::new(0) };
    static FS_CONSTANTS_CACHE_SLOT: AtomicU64 = const { AtomicU64::new(0) };
    static OS_CONSTANTS_CACHE_SLOT: AtomicU64 = const { AtomicU64::new(0) };
    static OS_CONSTANTS_SIGNALS_CACHE_SLOT: AtomicU64 = const { AtomicU64::new(0) };
    static OS_CONSTANTS_ERRNO_CACHE_SLOT: AtomicU64 = const { AtomicU64::new(0) };
    static OS_CONSTANTS_PRIORITY_CACHE_SLOT: AtomicU64 = const { AtomicU64::new(0) };
    static OS_CONSTANTS_DLOPEN_CACHE_SLOT: AtomicU64 = const { AtomicU64::new(0) };
    pub(crate) static TYPED_ARRAY_INTRINSIC_PTR_SLOT: AtomicI64 = const { AtomicI64::new(0) };
    pub(crate) static TYPED_ARRAY_INTRINSIC_PROTO_PTR_SLOT: AtomicI64 = const { AtomicI64::new(0) };
    pub(crate) static ASYNC_FUNCTION_INTRINSIC_PTR_SLOT: AtomicI64 = const { AtomicI64::new(0) };
    pub(crate) static ASYNC_FUNCTION_INTRINSIC_PROTO_PTR_SLOT: AtomicI64 =
        const { AtomicI64::new(0) };
    pub(crate) static GENERATOR_FUNCTION_INTRINSIC_PTR_SLOT: AtomicI64 =
        const { AtomicI64::new(0) };
    pub(crate) static GENERATOR_INTRINSIC_PROTO_PTR_SLOT: AtomicI64 = const { AtomicI64::new(0) };
    pub(crate) static GENERATOR_PROTOTYPE_PTR_SLOT: AtomicI64 = const { AtomicI64::new(0) };
    pub(crate) static ASYNC_GENERATOR_FUNCTION_INTRINSIC_PTR_SLOT: AtomicI64 =
        const { AtomicI64::new(0) };
    pub(crate) static ASYNC_GENERATOR_INTRINSIC_PROTO_PTR_SLOT: AtomicI64 =
        const { AtomicI64::new(0) };
    pub(crate) static ASYNC_GENERATOR_PROTOTYPE_PTR_SLOT: AtomicI64 = const { AtomicI64::new(0) };
    pub(crate) static LOCAL_STORAGE_PTR_SLOT: AtomicI64 = const { AtomicI64::new(0) };
    pub(crate) static SESSION_STORAGE_PTR_SLOT: AtomicI64 = const { AtomicI64::new(0) };
    pub(crate) static URL_INTRINSIC_PROTO_PTR_SLOT: AtomicI64 = const { AtomicI64::new(0) };
    pub(crate) static OBJECT_INTRINSIC_PTR_SLOT: AtomicI64 = const { AtomicI64::new(0) };
    pub(crate) static OBJECT_INTRINSIC_PROTO_PTR_SLOT: AtomicI64 = const { AtomicI64::new(0) };
}

static HTTP_METHODS_CACHE: RealmAtomicU64<HTTP_METHODS_CACHE_SLOT> =
    RealmAtomicU64::new(&HTTP_METHODS_CACHE_SLOT);
static FS_CONSTANTS_CACHE: RealmAtomicU64<FS_CONSTANTS_CACHE_SLOT> =
    RealmAtomicU64::new(&FS_CONSTANTS_CACHE_SLOT);
static OS_CONSTANTS_CACHE: RealmAtomicU64<OS_CONSTANTS_CACHE_SLOT> =
    RealmAtomicU64::new(&OS_CONSTANTS_CACHE_SLOT);
static OS_CONSTANTS_SIGNALS_CACHE: RealmAtomicU64<OS_CONSTANTS_SIGNALS_CACHE_SLOT> =
    RealmAtomicU64::new(&OS_CONSTANTS_SIGNALS_CACHE_SLOT);
static OS_CONSTANTS_ERRNO_CACHE: RealmAtomicU64<OS_CONSTANTS_ERRNO_CACHE_SLOT> =
    RealmAtomicU64::new(&OS_CONSTANTS_ERRNO_CACHE_SLOT);
static OS_CONSTANTS_PRIORITY_CACHE: RealmAtomicU64<OS_CONSTANTS_PRIORITY_CACHE_SLOT> =
    RealmAtomicU64::new(&OS_CONSTANTS_PRIORITY_CACHE_SLOT);
static OS_CONSTANTS_DLOPEN_CACHE: RealmAtomicU64<OS_CONSTANTS_DLOPEN_CACHE_SLOT> =
    RealmAtomicU64::new(&OS_CONSTANTS_DLOPEN_CACHE_SLOT);

pub(crate) static TYPED_ARRAY_INTRINSIC_PTR: RealmAtomicI64<TYPED_ARRAY_INTRINSIC_PTR_SLOT> =
    RealmAtomicI64::new(&TYPED_ARRAY_INTRINSIC_PTR_SLOT);
pub(crate) static TYPED_ARRAY_INTRINSIC_PROTO_PTR: RealmAtomicI64<
    TYPED_ARRAY_INTRINSIC_PROTO_PTR_SLOT,
> = RealmAtomicI64::new(&TYPED_ARRAY_INTRINSIC_PROTO_PTR_SLOT);
pub(crate) static ASYNC_FUNCTION_INTRINSIC_PTR: RealmAtomicI64<ASYNC_FUNCTION_INTRINSIC_PTR_SLOT> =
    RealmAtomicI64::new(&ASYNC_FUNCTION_INTRINSIC_PTR_SLOT);
pub(crate) static ASYNC_FUNCTION_INTRINSIC_PROTO_PTR: RealmAtomicI64<
    ASYNC_FUNCTION_INTRINSIC_PROTO_PTR_SLOT,
> = RealmAtomicI64::new(&ASYNC_FUNCTION_INTRINSIC_PROTO_PTR_SLOT);
pub(crate) static GENERATOR_FUNCTION_INTRINSIC_PTR: RealmAtomicI64<
    GENERATOR_FUNCTION_INTRINSIC_PTR_SLOT,
> = RealmAtomicI64::new(&GENERATOR_FUNCTION_INTRINSIC_PTR_SLOT);
pub(crate) static GENERATOR_INTRINSIC_PROTO_PTR: RealmAtomicI64<
    GENERATOR_INTRINSIC_PROTO_PTR_SLOT,
> = RealmAtomicI64::new(&GENERATOR_INTRINSIC_PROTO_PTR_SLOT);
pub(crate) static GENERATOR_PROTOTYPE_PTR: RealmAtomicI64<GENERATOR_PROTOTYPE_PTR_SLOT> =
    RealmAtomicI64::new(&GENERATOR_PROTOTYPE_PTR_SLOT);
pub(crate) static ASYNC_GENERATOR_FUNCTION_INTRINSIC_PTR: RealmAtomicI64<
    ASYNC_GENERATOR_FUNCTION_INTRINSIC_PTR_SLOT,
> = RealmAtomicI64::new(&ASYNC_GENERATOR_FUNCTION_INTRINSIC_PTR_SLOT);
pub(crate) static ASYNC_GENERATOR_INTRINSIC_PROTO_PTR: RealmAtomicI64<
    ASYNC_GENERATOR_INTRINSIC_PROTO_PTR_SLOT,
> = RealmAtomicI64::new(&ASYNC_GENERATOR_INTRINSIC_PROTO_PTR_SLOT);
pub(crate) static ASYNC_GENERATOR_PROTOTYPE_PTR: RealmAtomicI64<
    ASYNC_GENERATOR_PROTOTYPE_PTR_SLOT,
> = RealmAtomicI64::new(&ASYNC_GENERATOR_PROTOTYPE_PTR_SLOT);
/// `%URL.prototype%`, recorded when the `URL` builtin's prototype is built.
/// `new URL(...)` links instances to THIS object rather than to whatever
/// `globalThis.URL.prototype` currently is: a program may shadow or replace
/// the global binding (a module-level `function URL`), and the instances the
/// native constructor builds must keep the real component accessors (#11585).
pub(crate) static URL_INTRINSIC_PROTO_PTR: RealmAtomicI64<URL_INTRINSIC_PROTO_PTR_SLOT> =
    RealmAtomicI64::new(&URL_INTRINSIC_PROTO_PTR_SLOT);
/// `%Object%` and `%Object.prototype%`, built by `ensure_object_intrinsics`
/// without the realm global and adopted by it.
pub(crate) static OBJECT_INTRINSIC_PTR: RealmAtomicI64<OBJECT_INTRINSIC_PTR_SLOT> =
    RealmAtomicI64::new(&OBJECT_INTRINSIC_PTR_SLOT);
pub(crate) static OBJECT_INTRINSIC_PROTO_PTR: RealmAtomicI64<OBJECT_INTRINSIC_PROTO_PTR_SLOT> =
    RealmAtomicI64::new(&OBJECT_INTRINSIC_PROTO_PTR_SLOT);
pub(crate) static LOCAL_STORAGE_PTR: RealmAtomicI64<LOCAL_STORAGE_PTR_SLOT> =
    RealmAtomicI64::new(&LOCAL_STORAGE_PTR_SLOT);
pub(crate) static SESSION_STORAGE_PTR: RealmAtomicI64<SESSION_STORAGE_PTR_SLOT> =
    RealmAtomicI64::new(&SESSION_STORAGE_PTR_SLOT);

per_test_global! {
    static GLOBAL_THIS_PTR: AtomicI64 = AtomicI64::new(0);
    static GLOBAL_THIS_READY: AtomicBool = AtomicBool::new(false);
}

/// #11471: `GLOBAL_THIS_PTR` is a process-global root slot that every thread
/// overwrites with its own `globalThis` on first use (readers go through the
/// per-thread `THREAD_GLOBAL_THIS`, so the slot only feeds the root scanner).
/// When the last writer exits, clear the slot if it still names that thread's
/// object, so no collection keeps marking (or rewriting) a freed address.
pub(crate) fn release_global_this_ptr_in_freed_ranges(
    freed: &crate::arena::thread_exit::FreedRanges,
) {
    let cached = GLOBAL_THIS_PTR.load(Ordering::Acquire);
    if cached != 0 && freed.holds_i64(cached) {
        let _ = GLOBAL_THIS_PTR.compare_exchange(cached, 0, Ordering::AcqRel, Ordering::Acquire);
    }
}

/// #11471 test probe: the raw `GLOBAL_THIS_PTR` root slot (0 when unset).
#[doc(hidden)]
pub fn global_this_root_slot_for_test() -> i64 {
    GLOBAL_THIS_PTR.load(Ordering::Acquire)
}

// Overflow field storage for objects that exceed their pre-allocated inline slot count.
// Keyed by (obj_ptr as usize) -> Vec<JSValue bits> indexed by absolute field_index
// (inline slots 0..alloc_limit remain `TAG_UNDEFINED` placeholders in the Vec;
// they're never read since the inline slots are checked first).
//
// Was a `HashMap<usize, HashMap<usize, u64>>` through v0.5.29 — the inner HashMap
// dominated the row-decode hot path: a 20-property row object touches the overflow
// storage on each of its 12 post-8-slot writes, and HashMap ops (hash + probe +
// mut insert) cost ~40-50ns each. Flat `Vec<u64>` is ~5ns per append + index;
// removes most of the residual gap after the shape-transition cache landed.
//
// This handles cases like Object.assign() adding many fields to an object
// that was allocated with only 8 slots (e.g., @noble/curves Fp field with 21 properties).

/// #6759 Phase A: object field-storage side tables and the shape/transition
/// caches, grouped as the `object_hot` field of
/// [`crate::state::RuntimeState`]; reach them via `crate::state::state().object_hot`
/// (one TLS fetch for the whole group).
pub(crate) struct ObjectHotTables {
    /// Direct-mapped inline shape cache. Empty entries have shape_id == 0
    /// and keys_array == null.
    pub(crate) shape_inline_cache:
        std::cell::UnsafeCell<[ShapeCacheEntry; SHAPE_INLINE_CACHE_SIZE]>,
    /// Overflow map for shape_ids that collide in the inline cache. Values
    /// are `(keys_array, runtime_shape_id, key_count)` — see
    /// [`ShapeCacheEntry`].
    ///
    /// `PtrHasher`, not SipHash. The inline cache above is 256 entries,
    /// direct-mapped on `shape_id & 255`, and `shape_id` steps by
    /// `10007 mod 256 == 23` per class id — so any image with more than 256
    /// live shapes collides constantly and `shape_cache_get_with_id` falls
    /// through to this map. Every `shape_cache_insert` writes it too. The key
    /// is a runtime-minted shape id (`class_id * 10007 + field_count * 100003
    /// + 1_000_000`), never external input.
    ///
    /// A `u32` key's SipHash is small enough that LLVM inlines it into the
    /// caller, so this cost does NOT appear under a `RandomState` frame in a
    /// sampled profile — it is charged to `js_build_class_keys_array` and
    /// friends. Every sibling field of this struct is already either a fast
    /// hash table or an `UnsafeCell` array; this one was the exception.
    ///
    /// Iteration-order safe: the only iteration is `scan_shape_cache_roots_mut`
    /// (`.values_mut()`, GC root marking — commutative). Nothing else iterates.
    pub(crate) shape_cache_overflow:
        RefCell<crate::fast_hash::PtrHashMap<u32, (*mut ArrayHeader, u32, u32)>>,
    /// This agent's class_id -> (keys array address, field count, key count)
    /// memo,
    /// read by `alloc::registered_class_keys_array`.
    ///
    /// PER AGENT, because the addresses are. A class id names the same
    /// compiled class in every agent, but each agent runs its own module
    /// init and builds its own keys array in its own heap. When this was a
    /// process-global `RwLock` (#10969 review, finding 3), a worker's module
    /// init overwrote the main thread's entry with a foreign-heap address,
    /// and each agent's weak prune then dropped the other's entry because it
    /// could not attribute the address to its own heap. Here a foreign address
    /// cannot be in the table at all.
    ///
    /// WEAK, per #6759 phase 3 and the discipline `canonical_keys` uses: the
    /// address is old and never moves (I3). The entry is dropped on death by
    /// `alloc::prune_dead_class_keys_entries` after full traces.
    ///
    /// `PtrHasher`, not SipHash: the key is a codegen-minted class id, never
    /// external input, and `js_object_alloc_class_with_keys` remembers on
    /// every construction (a `claude-code --help` profile put SipHash under
    /// `remember_class_keys_array` at 0.175% of samples).
    ///
    /// Iteration-order safe: the two mutating passes rewrite independent
    /// values and drop entries by a per-entry predicate.
    pub(crate) class_keys_by_id: RefCell<crate::fast_hash::PtrHashMap<u32, (usize, u32, u32, u32)>>,
    /// Per-thread shape-transition cache for the dynamic-key write path;
    /// see the doc block above `with_transition_cache`. HEAP-allocated
    /// (`Box`) — oversized inline storage overflowed the arm64_32 ILP32
    /// TLS layout when this lived in a `thread_local!`, and keeping it
    /// boxed inside the heap-allocated `RuntimeState` preserves that.
    /// Slots are drawn from a live prefix that grows with the edges
    /// published (`zeroed_cache::PrefixPages`).
    pub(crate) transition_cache:
        crate::zeroed_cache::PrefixPages<TransitionEntry, TRANSITION_CACHE_SIZE>,
    /// Bidirectional index over learned sequential numeric property appends.
    /// Array-subclass `push`/`pop` uses it to restore an exact historical
    /// ShapeId without cloning or compacting the ordered-keys array.
    pub(crate) array_tail_forward: crate::zeroed_cache::ZeroPages<
        array_tail_transition::ArrayTailTransitionEntry,
        { array_tail_transition::ARRAY_TAIL_TRANSITION_CACHE_SIZE },
    >,
    pub(crate) array_tail_reverse: crate::zeroed_cache::ZeroPages<
        array_tail_transition::ArrayTailTransitionEntry,
        { array_tail_transition::ARRAY_TAIL_TRANSITION_CACHE_SIZE },
    >,
    /// Exact-ShapeId -> authoritative forward/reverse table indices. This is
    /// an accelerator only: collisions and stale indices revalidate the full
    /// entry and fall back to the complete open-addressed tables.
    pub(crate) array_tail_direct: crate::zeroed_cache::ZeroPages<
        array_tail_transition::ArrayTailDirectIndex,
        { array_tail_transition::ARRAY_TAIL_TRANSITION_CACHE_SIZE },
    >,
    /// Set before the first entry is published into either tail table; while
    /// false every slot of both is `EMPTY`, so the GC scan and the prune have
    /// nothing to visit (see `array_tail_transition::tables_may_hold_entries`).
    pub(crate) array_tail_occupied: Cell<bool>,
}

impl ObjectHotTables {
    /// Initializes the tables in place. The inline shape cache is not
    /// written: its empty entry (`shape_id` 0, `runtime_shape_id` 0,
    /// `key_count` 0, null `keys_array`) is all-zero bits, which the slot
    /// already holds.
    ///
    /// # Safety
    ///
    /// `slot` is valid for writes and zero-filled.
    pub(crate) unsafe fn init_in(slot: *mut Self) {
        (&raw mut (*slot).shape_cache_overflow)
            .write(RefCell::new(crate::fast_hash::new_ptr_hash_map()));
        (&raw mut (*slot).class_keys_by_id)
            .write(RefCell::new(crate::fast_hash::new_ptr_hash_map()));
        // Zero pages mapped by the first use: a thread that never takes
        // a dynamic transition maps none of them.
        (&raw mut (*slot).transition_cache).write(crate::zeroed_cache::PrefixPages::new());
        (&raw mut (*slot).array_tail_forward).write(crate::zeroed_cache::ZeroPages::new());
        (&raw mut (*slot).array_tail_reverse).write(crate::zeroed_cache::ZeroPages::new());
        (&raw mut (*slot).array_tail_direct).write(crate::zeroed_cache::ZeroPages::new());
        (&raw mut (*slot).array_tail_occupied).write(Cell::new(false));
    }
}

/// When keys_array length exceeds this, build the sidecar hash index
/// on the next lookup. Below this threshold, the linear scan is
/// faster than the hash overhead (memory access, cache footprint).
const KEYS_INDEX_THRESHOLD: u32 = 32;

/// From this many keys on, a lookup builds the index of an OWNED list too: a
/// scan per key takes quadratic time. A shared list is indexed from
/// [`KEYS_INDEX_THRESHOLD`] on (`keys_lookup::key_list_position`).
const KEYS_INDEX_BUILD_THRESHOLD: u32 = 1024;

pub(crate) mod key_owner;
#[path = "keys_lookup.rs"]
mod keys_lookup;
mod object_keys;
pub(crate) mod shaped_symbols;
pub(crate) use object_keys::ObjectKeys;
pub(crate) mod define_own_data;
pub(crate) mod dynamic_key_read;
pub(crate) mod named_setter;
pub(crate) mod read_stub;
pub(crate) use keys_lookup::*;

#[cfg(test)]
mod a1_death_tests;
pub(crate) mod array_tail_transition;
pub(crate) mod header;
pub(crate) use header::*;
mod meta_accessors;
pub(crate) use meta_accessors::*;

/// Fast direct-mapped inline cache for class shape keys arrays.
/// Indexed by `shape_id mod CACHE_SIZE`. Each slot stores
/// `(shape_id, keys_array_ptr)`. A 256-entry direct-mapped cache costs
/// 4KB, fits in L1d, and gives ~99% hit rate for typical Perry programs
/// (each class has a unique shape_id, and most programs use <50 classes).
///
/// Misses fall through to the SHAPE_CACHE_OVERFLOW HashMap, which is
/// the original lazy-allocated map for the long tail.
const SHAPE_INLINE_CACHE_SIZE: usize = 256;

#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct ShapeCacheEntry {
    shape_id: u32,
    /// #6804: the RUNTIME ShapeId (`shapes::layout_for_keys_ensure`) of
    /// `keys_array`, computed once at insert so the literal-allocation path
    /// can stamp newborn plain objects without a per-allocation table
    /// probe. Distinct from `shape_id`, which is the CODEGEN packed-keys
    /// hash used as this cache's lookup key.
    runtime_shape_id: LayoutWord,
    /// The cached list's key count. The keys array can be a canonical
    /// backing shared with longer lists, so its header length is not it.
    key_count: u32,
    keys_array: *mut ArrayHeader,
}

// Storage: `ObjectHotTables::{shape_inline_cache, shape_cache_overflow}`.

/// Look up a static shape's keys by shape_id. `ObjectKeys::NONE` on miss.
/// Hot-path: ~3 ALU ops + 1 load + 1 cmp + 1 branch (no RefCell, no HashMap).
#[inline(always)]
fn shape_cache_get(shape_id: u32) -> ObjectKeys {
    shape_cache_get_with_id(shape_id).0
}

/// #6804: `shape_cache_get` plus the keys' RUNTIME ShapeId (0 on miss), so
/// the literal-allocation birth-stamp costs no extra probe.
#[inline(always)]
fn shape_cache_get_with_id(shape_id: u32) -> (ObjectKeys, u32) {
    let st = crate::state::state();
    let slot = (shape_id as usize) & (SHAPE_INLINE_CACHE_SIZE - 1);
    // Safety: the state is per-thread by construction; the UnsafeCell
    // allows zero-overhead reads on the hot path.
    let entry = unsafe { (*st.object_hot.shape_inline_cache.get())[slot] };
    if entry.shape_id == shape_id {
        return (
            ObjectKeys::new(entry.keys_array, entry.key_count),
            entry.runtime_shape_id.0,
        );
    }
    // Miss — check the overflow map.
    st.object_hot
        .shape_cache_overflow
        .borrow()
        .get(&shape_id)
        .map(|&(keys, runtime_shape_id, key_count)| {
            (ObjectKeys::new(keys, key_count), runtime_shape_id)
        })
        .unwrap_or((ObjectKeys::NONE, 0))
}

/// Insert a keys_array into the cache. Updates the inline slot
/// (evicting any prior entry there) and also writes to the overflow
/// map so misses on the inline cache still find the value.
/// #10868 step 2.5 stage 1c: this call CAN COLLECT, because `canonicalize`
/// allocates, so it takes the caller's live object BY VALUE and hands back
/// the post-collection one. A caller that keeps its old binding no longer
/// compiles. That is not hypothetical: stage 1b introduced the allocation and
/// `js_object_alloc_class_with_keys` wrote its keys edge at the stale address,
/// which `descriptor_trap_collection_preserves_for_in_target_and_keys` caught
/// because its trap collects once per key — fourteen collections through one
/// enumeration, where the `ownKeys` sibling collects once and saw nothing.
///
/// `rep` is the birth rep of the shape bound beside the keys (charter step 5):
/// a class's module-init entry carries the class's, every other entry
/// `REP_ANY`.
#[must_use]
fn shape_cache_insert(
    shape_id: u32,
    live: canonical_keys::LiveObject,
    keys: ObjectKeys,
    rep: u64,
) -> (canonical_keys::LiveObject, ObjectKeys) {
    // #10868 step 2.5 stage 1b: the cache holds the CANONICAL array for this
    // static shape's key list, so two compile-time shapes that spell the same
    // ordered key list are one layout rather than two. The canonical array is
    // RETURNED rather than swapped in silently — every caller here keeps
    // using the pointer afterwards (`remember_class_keys_array`, and the
    // value it hands back to codegen), and a cache holding one array while
    // the caller holds another is exactly the divergence this stage exists to
    // remove.
    let (live, keys) = live.across(|| unsafe {
        canonical_keys::canonicalize_keys(&canonical_keys::SharedLayout::shape_cache_entry(), keys)
            .view()
    });
    let keys_array = keys.arr();
    // Mark the array as shape-shared so `js_object_set_field_by_name`
    // knows it must clone before mutating. The clone path was firing
    // every time *any* fresh object literal added a property beyond
    // the first (because `key_count == field_count` with both
    // counting up in lockstep); that's ~19 throwaway clones per
    // 20-property row × 10k rows = 190k clones of growing size on a
    // standard bulk decode. Gating the clone on this flag turns that
    // into zero for locally-owned arrays.
    if !keys_array.is_null() {
        unsafe {
            let gc_header = (keys_array as *const u8).sub(crate::gc::GC_HEADER_SIZE)
                as *mut crate::gc::GcHeader;
            // Store only a clear bit: an image key list carries the flag from
            // the image (KEY_LIST_FLAGS), and an image header is never written
            // at run time (workers read it concurrently).
            if (*gc_header).gc_flags & crate::gc::GC_FLAG_SHAPE_SHARED == 0 {
                #[cfg(perry_gc_instruments)]
                crate::arena::alloc_life::shape_shared(gc_header);
                (*gc_header).gc_flags |= crate::gc::GC_FLAG_SHAPE_SHARED;
            }
        }
    }
    // #6804: bind the runtime ShapeId once at insert (one probe per shape
    // BIRTH), so every later allocation of this shape reads it from the
    // cache entry it already touches.
    // The plain (prototype-default) shape of these keys with `rep`: for an
    // anonymous literal class it IS the literal's birth shape, for a named
    // class its all-default-prototype sibling.
    let runtime_shape_id = if keys_array.is_null() {
        LayoutWord(0)
    } else {
        shapes::publish_shape_result(shapes::class_birth_shape_ensure(
            keys,
            keys.count(),
            keys.count(),
            0,
            rep,
            None,
        ))
    };
    let st = crate::state::state();
    let slot = (shape_id as usize) & (SHAPE_INLINE_CACHE_SIZE - 1);
    unsafe {
        // GC_STORE_AUDIT(ROOT): shape_inline_cache entries are scanned by scan_shape_cache_roots_mut.
        let entry = &mut (*st.object_hot.shape_inline_cache.get())[slot];
        entry.shape_id = shape_id;
        entry.runtime_shape_id = runtime_shape_id;
        entry.key_count = keys.count();
        crate::gc::runtime_store_root_raw_mut_ptr_slot(&mut entry.keys_array, keys_array);
    }
    st.object_hot
        .shape_cache_overflow
        .borrow_mut()
        .insert(shape_id, (keys_array, runtime_shape_id.0, keys.count()));
    shape_carriers::note_shape_id(runtime_shape_id);
    (live, keys)
}

/// Thread-local shape-transition cache for the dynamic-key write path
/// (`obj[name] = value`). One entry per `(predecessor ShapeId, key_id)` edge
/// in the shape lattice.
///
/// When `js_object_set_field_by_name` would otherwise do a linear scan
/// over `keys_array` to locate-or-append a key, it first looks up
/// `(predecessor ShapeId, key)` here. A hit tells us directly which
/// keys_array and exact successor ShapeId to transition the object to and
/// which slot the field lives in — no scan, clone, push, or descriptor hash.
///
/// The cache is populated on the slow (append) path: after the scan
/// confirms the key is new and a new keys_array is built, the
/// transition `(prev_shape_id, key_id) → (target_shape_id, new_keys,
/// slot_idx)` is stored
/// here and `new_keys` is stamped `GC_FLAG_SHAPE_SHARED` so any future
/// extension clones before mutating (same invariant as the SHAPE_CACHE
/// for compile-time object literals).
///
/// Direct-mapped, 16384 entries, each a self-describing record (full
/// key identity included) so a collision just misses instead of returning
/// the wrong slot. `next_keys` is WEAK (#6759 phase 3):
/// `scan_transition_cache_roots_mut` rewrites a surviving target's address
/// on move and `prune_dead_transition_cache_entries` clears entries whose
/// target died, so at mutator time a nonzero `next_keys` still names the
/// same live array it did at insert — without pinning 16384 dead shapes.
///
/// ShapeIds are process-stable metadata rather than moving heap addresses.
/// Keying on the full predecessor identity also keeps semantic generations,
/// object kinds, and live-slot bounds from borrowing one another's target.
#[derive(Clone, Copy)]
#[repr(C)]
pub(crate) struct TransitionEntry {
    key_id: u64,      // offset 0 — key id: content bytes, interned ptr or spread source
    next_keys: usize, // offset 8 — WEAK target edge (rewritten on move, pruned on death)
    prev_shape_id: LayoutWord, // offset 16
    target_shape_id: LayoutWord, // offset 20 — exact successor learned on the slow path
    slot_idx: u32,    // offset 24 — slot | key byte_len << 24 (namespace marker)
    target_len: u32,  // offset 28, nonzero when target was validated at insert
}

// SAFETY: all integer fields; `key_id == 0` is the miss (#11507).
unsafe impl crate::zeroed_cache::ZeroEmpty for TransitionEntry {}

impl TransitionEntry {
    /// The interned key address of a pointer-namespace entry (length marker
    /// 0), or `None` when the key id is content or a spread source id, which
    /// are not addresses and must never be classified, rewritten or
    /// death-tested as one.
    #[inline(always)]
    fn interned_key(&self) -> Option<usize> {
        ((self.slot_idx >> 24) == 0 && self.key_id != 0).then(|| interned_key_addr(self.key_id))
    }
}

/// The key id of an interned-pointer key (namespace 0).
///
/// A transition key id is a `u64` on every target: the content namespace
/// packs up to 8 payload bytes, which a 32-bit `usize` cannot hold (wasm32
/// kept bytes 0..4, so `field_7` and `field_8` shared one id and evicted each
/// other). An address widens losslessly into it.
#[inline(always)]
fn interned_key_id(addr: usize) -> u64 {
    addr as u64
}

/// The address a namespace-0 key id holds. Such ids are written only by
/// [`interned_key_id`], so the narrowing cannot fail.
#[inline(always)]
fn interned_key_addr(key_id: u64) -> usize {
    usize::try_from(key_id).unwrap_or(0)
}

/// Transition-entry layout and packed-key contract.
///
/// The entry layout is fixed (`#[repr(C)]`, 32 bytes, offsets 0/8/16/20/24/28).
/// Packed 6..=8-byte keys retain their existing little-endian identity and a
/// length marker. Slot placement mixes all payload bytes and the marker;
/// interned-pointer keys use their content hash. Every hit still checks the
/// full identity. The earlier emitted inline transition probe has been
/// replaced by runtime dispatch; no generated pointer-bit hash remains.
pub const TRANSITION_HASH_MUL_SHAPE: u64 = 0x9E3779B97F4A7C15;
pub const TRANSITION_HASH_MUL_KEY: u64 = 0xC6BC279692B5C323;
pub const TRANSITION_ENTRY_SIZE: usize = 32;

/// Exported for native callers that report transition hits via `js_transition_ic_probe_report`.
#[unsafe(no_mangle)]
pub static PERRY_TRANSITION_IC_HITS: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(0);

#[unsafe(no_mangle)]
pub extern "C" fn js_transition_ic_probe_report() {
    let hits = PERRY_TRANSITION_IC_HITS.load(std::sync::atomic::Ordering::Relaxed);
    eprintln!("[transition-ic] hits: {hits}");
}

const TRANSITION_CACHE_SIZE: usize = 16384;
crate::perry_thread_local! {
    /// #9754: transition-cache slots whose `key_id` / `next_keys` may still be
    /// acted on by a minor (see `gc/young_log.rs`); a minor-scoped
    /// `scan_transition_cache_roots_mut` visits only these.
    static TRANSITION_CACHE_YOUNG: RefCell<crate::gc::young_log::YoungLog<u32>> =
        const { RefCell::new(crate::gc::young_log::YoungLog::new()) };
}

const TRANSITION_CACHE_YOUNG_LOG_NAME: &str = "object.transition_cache";

/// Is a transition-cache entry still something a minor can act on?
#[inline]
fn transition_entry_is_minor_relevant(entry: &TransitionEntry) -> bool {
    use crate::gc::young_log::addr_is_minor_relevant;
    entry.next_keys != 0
        && (addr_is_minor_relevant(entry.next_keys)
            || entry.interned_key().is_some_and(addr_is_minor_relevant))
}

// Per-thread transition cache (`ObjectHotTables::transition_cache`). Was a
// process-wide `static mut`, but with `perry/thread` user code allocating
// objects on worker threads each thread has its own arena — cached
// `next_keys` / interned key pointers from another thread are use-after-free
// in our address space. The one-time `#[unsafe(no_mangle)]` exposed the symbol for
// inline LLVM lookups but a grep across crates/perry-codegen confirms no
// codegen path ever resolved against it, so the export was dead.
//
// arm64_32 note: the cache stays HEAP-allocated (Box, now inside the
// heap-allocated `RuntimeState`). Oversized `#[thread_local]` storage
// overflowed the ILP32 TLS layout and its writes corrupted adjacent
// thread-locals (confirmed on a real Series 7: shrinking OR boxing removes
// the corruption). `vec!` builds directly on the heap (no 320KB stack
// temporary).

#[inline]
fn with_transition_cache<R>(
    f: impl FnOnce(*mut [TransitionEntry; TRANSITION_CACHE_SIZE]) -> R,
) -> R {
    f(crate::state::state().object_hot.transition_cache.get())
}

/// [`with_transition_cache`] for a scan or prune: `None` when this thread
/// never used the cache (nothing to visit, and nothing to map).
#[inline]
fn with_used_transition_cache<R>(
    f: impl FnOnce(*mut [TransitionEntry; TRANSITION_CACHE_SIZE]) -> R,
) -> Option<R> {
    crate::state::state()
        .object_hot
        .transition_cache
        .mapped()
        .map(f)
}

/// The transition cache's live width: no slot at or above it was ever
/// written, so a scan or prune stops there.
#[inline]
fn transition_cache_live_len() -> usize {
    crate::state::state().object_hot.transition_cache.live_len()
}

/// FNV-1a content hash for a property-name string.
/// Exported as `perry_key_content_hash` for the codegen write-PIC to
/// call without going through the full `js_object_set_field_by_name`.
#[unsafe(no_mangle)]
pub extern "C" fn perry_key_content_hash(key: *const crate::StringHeader) -> u64 {
    key_content_hash_impl(key)
}

#[inline(always)]
pub(crate) fn key_content_hash(key: *const crate::StringHeader) -> u64 {
    key_content_hash_impl(key)
}

/// Resolve `key` to its canonical interned `StringHeader` pointer (as a
/// `usize`), the identity the `prop_plan` store/read caches key on. Returns 0
/// for a null / handle-band key. Mirrors the inline interning both field
/// stores do, so a plan recorded on one store path is found by another.
#[inline]
pub(crate) unsafe fn interned_key_ptr(key: *const crate::StringHeader) -> usize {
    if key.is_null() || !crate::value::addr_class::is_above_handle_band(key as usize) {
        return 0;
    }
    let gc_hdr = (key as *const u8).sub(crate::gc::GC_HEADER_SIZE) as *const crate::gc::GcHeader;
    if (*gc_hdr).gc_flags & crate::gc::GC_FLAG_INTERNED != 0 {
        key as usize
    } else {
        crate::string::js_string_intern(key, key_content_hash(key)) as usize
    }
}

#[inline(always)]
fn key_content_hash_impl(key: *const crate::StringHeader) -> u64 {
    unsafe {
        let len = (*key).byte_len as usize;
        let data = keys_lookup::string_header_payload(key);
        let mut h: u64 = 0xcbf29ce484222325;
        for i in 0..len {
            h ^= *data.add(i) as u64;
            h = h.wrapping_mul(0x100000001b3);
        }
        h
    }
}

/// Cache key namespaces (#9287 inline transition IC).
///
/// A dynamic-key site usually builds its key STRING fresh every write
/// (`o["field_" + j]`), so an interned-pointer-keyed cache can never hit from
/// emitted code without an intern call — and the inline hit path must be
/// call-free. For keys of 6..=8 bytes the identity IS the content: the first
/// `byte_len` payload bytes as a little-endian u64 (zero-extended) plus the
/// length are an EXACT match, not a hash (perry strings are WTF-8, one
/// encoding — equal bytes + equal byte_len ⇒ equal string). Keys outside
/// 6..=8 bytes (SSO immediates arrive at sites tagged 0x7FF9 and bail before
/// the probe) keep interned-pointer identity, marked by len 0.
///
/// The namespace marker lives in `slot_idx`'s high byte (`slot | len << 24`):
/// the GC scanner and prune must NOT treat a content id as an address, and
/// the probe compares the marker so the namespaces never cross-match.
///
/// The emitted probe replicates `transition_key_id` for the content
/// namespace as: `load i64 @ key+20` masked by `!0 >> ((8-len)*8)` — a
/// little-endian load, so bit-identical to `from_le_bytes` here. In-bounds:
/// payload is always inline at +20 (`string_data`) and a 20+6-byte string
/// occupies a ≥28-byte cell, so the 8-byte load stays inside the allocation.
#[inline]
fn transition_key_id(key: *const crate::StringHeader) -> (u64, u32) {
    // A null key is part of the insert contract (`transition_edge_places_key`
    // rejects one on lookup); it takes the pointer namespace as id 0.
    if key.is_null() {
        return (0, 0);
    }
    unsafe {
        let blen = (*key).byte_len;
        if (6..=8).contains(&blen) {
            let mut w = [0u8; 8];
            std::ptr::copy_nonoverlapping(
                crate::string::string_data(key),
                w.as_mut_ptr(),
                blen as usize,
            );
            (u64::from_le_bytes(w), blen)
        } else {
            (interned_key_id(key as usize), 0)
        }
    }
}

const TRANSITION_SLOT_IDX_MASK: u32 = 0x00FF_FFFF;

/// The longest property name, in bytes, that a cache keeps alive: the
/// transition cache here, and the key and shape caches of `JSON.parse`. Each
/// bounds its entries, and this bounds the bytes of one. An edge with a longer
/// key takes the full path at each add.
pub(crate) const CACHED_KEY_MAX_BYTES: u32 = 1024;

/// Hash only stable key properties. The namespace changes how identity is
/// checked, but an interned address must never select a table slot.
#[inline(always)]
#[cfg(test)]
fn transition_cache_slot(prev_shape_id: LayoutWord, key_id: u64, namespace: u32) -> usize {
    let bits = crate::state::state().object_hot.transition_cache.bits();
    transition_cache_slot_in(prev_shape_id, key_id, namespace, bits)
}

/// [`transition_cache_slot`] under a live width the caller already read.
#[inline(always)]
fn transition_cache_slot_in(
    prev_shape_id: LayoutWord,
    key_id: u64,
    namespace: u32,
    bits: u32,
) -> usize {
    let hash = match namespace {
        0 => interned_key_slot_hash(interned_key_addr(key_id)),
        // Packed keys have no alignment bits. Include the length so a
        // zero-padded shorter name is not forced to alias a longer one.
        _ => key_id ^ (u64::from(namespace) << 56),
    };
    let mixed = (prev_shape_id.0 as u64).wrapping_mul(TRANSITION_HASH_MUL_SHAPE)
        ^ hash.wrapping_mul(TRANSITION_HASH_MUL_KEY);
    // Multiplicative hashing selects the high bits: low-bit masking would
    // ignore a packed key's later bytes (e.g. literal/literals), forcing
    // those edges to evict one another at every construction.
    (mixed >> (64 - bits)) as usize
}

/// The way of the two-way bucket (`slot`, `slot ^ 1`) an insert writes: the
/// edge's own entry if either way holds it, else an empty way, else the
/// primary. A direct-mapped table made two hot edges whose slots collide
/// evict each other on every store, so each one re-published its edge
/// through the slow path forever (Effect `Schema.make`: `rebuild` and
/// `makeEffect`, ~4k republishes; which pair collides depends only on the
/// ids, so it moved whenever the id numbering did). The pair now shares a
/// bucket; lookups probe the primary first, so a primary hit costs the same.
#[inline(always)]
fn transition_cache_way(prev_shape_id: u32, kid: u64, len_marker: u32) -> usize {
    let cache = &crate::state::state().object_hot.transition_cache;
    let slot = transition_cache_slot_in(
        crate::codegen_abi::LayoutWord(prev_shape_id),
        kid,
        len_marker,
        cache.bits(),
    );
    let t = cache.get();
    unsafe {
        let holds = |i: usize| {
            let e = &(*t)[i];
            e.next_keys != 0
                && e.prev_shape_id == crate::codegen_abi::LayoutWord(prev_shape_id)
                && e.key_id == kid
                && (e.slot_idx >> 24) == len_marker
        };
        if holds(slot) {
            slot
        } else if holds(slot ^ 1) {
            slot ^ 1
        } else if (*t)[slot].next_keys == 0 || (*t)[slot ^ 1].next_keys != 0 {
            slot
        } else {
            slot ^ 1
        }
    }
}

/// A content hash selects a bucket; canonical-pointer equality still proves
/// the key. Property atoms use the hash stored after their payload. Legacy
/// interned strings hash every immutable byte in full-width chunks: replaying
/// byte-at-a-time FNV at each slot probe dominates their transition fast path.
#[inline(always)]
fn interned_key_slot_hash(key_ptr: usize) -> u64 {
    if key_ptr == 0 {
        return 0;
    }
    unsafe {
        let key = key_ptr as *const crate::StringHeader;
        let hash = if crate::string::is_property_atom(key) {
            crate::string::property_atom_hash(key)
        } else {
            legacy_key_slot_hash(key)
        };
        hash ^ (hash >> 32)
    }
}

/// A slot digest for legacy strings, which have no stored creation hash.
/// Word and tail reads stay within byte_len; the length and every payload
/// byte participate. This does not change interning or key identity.
#[inline]
unsafe fn legacy_key_slot_hash(key: *const crate::StringHeader) -> u64 {
    let len = (*key).byte_len as usize;
    let data = crate::string::string_data(key);
    let mut h = 0xcbf29ce484222325u64 ^ len as u64;
    let mut offset = 0;
    while len - offset >= 8 {
        let word = u64::from_le(std::ptr::read_unaligned(data.add(offset).cast::<u64>()));
        h = (h ^ word).wrapping_mul(0x100000001b3);
        offset += 8;
    }
    while offset < len {
        h = (h ^ u64::from(*data.add(offset))).wrapping_mul(0x100000001b3);
        offset += 1;
    }
    h
}

/// #6006: verify the cached transition edge really adds `key` at `slot_idx`,
/// i.e. `next_keys[slot_idx]` string-matches `key`. Guards against a stale
/// pointer-keyed cache entry (freed keys_array address recycled by GC) that
/// pointer-matches but describes a different shape. Returns false on any
/// structural mismatch so the caller falls back to the (correct) slow path.
#[inline]
fn transition_edge_places_key(
    next_keys: usize,
    slot_idx: u32,
    key: *const crate::StringHeader,
) -> bool {
    if next_keys < crate::gc::GC_HEADER_SIZE || key.is_null() {
        return false;
    }
    unsafe {
        let gc_header = (next_keys as *const u8).wrapping_sub(crate::gc::GC_HEADER_SIZE)
            as *const crate::gc::GcHeader;
        if crate::gc_type_is_not_array!((*gc_header).obj_type) {
            return false;
        }
        let keys = next_keys as *const ArrayHeader;
        // A single-key transition edge (prev + key) always produces a target
        // list of exactly `slot_idx + 1` keys, with `key` at the last slot.
        // The target is `(next_keys, slot_idx + 1)`: its count comes from the
        // edge, never from the array. A cached array can be a canonical
        // backing whose tip has grown past the target since; its first
        // `slot_idx + 1` keys never change (a shape-shared array is appended
        // only at its tip, past every published count), so it still holds the
        // target as long as it is at least that long.
        if (*keys).length <= slot_idx {
            return false;
        }
        // #10724: one raw dense-slot read, not the JS-facing element accessor
        // (3.6 M `js_array_get_f64` calls on a native `tsc`). The cached address
        // is not from a live descriptor, so resolve it (forwarding, validation).
        let (slots, slot_len) = keys_array_dense_slots(keys);
        if slot_idx as usize >= slot_len {
            return false;
        }
        let stored = crate::JSValue::from_bits((*slots.add(slot_idx as usize)).to_bits());
        crate::string::js_string_key_matches(stored, key)
    }
}

/// Transition cache lookup using interned string pointer identity.
///
/// On HIT we ensure the returned keys_array has
/// `GC_FLAG_SHAPE_SHARED` because the caller is about to reuse it for
/// a SECOND object — any future extension on either object must now
/// clone-before-mutate. We eagerly stabilize small dynamic shapes on
/// insert so repeated row-object builders get valid cache targets;
/// larger shapes stay lazy to avoid O(N²) prefix cloning for one-off
/// dictionaries and are validated on lookup.
///
/// The cache holds `next_keys` weakly and a hit hands that list out with no
/// read barrier (unlike the canonical-keys trie's `weak_hit`). That is sound
/// only because every consumer installs the hit's target by stamping a shape
/// through `stamp_object_shape_id_with_carrier_note` (or its birth, same-keys
/// and key-add forms), whose SATB log of the new shape's keys slot keeps the
/// list for the cycle that is marking. A consumer that publishes the target
/// any other way must keep the list itself (`closure_shape_key_added` takes
/// only a target naming the list its bag already carries).
#[inline(always)]
fn transition_cache_lookup(
    prev_shape_id: LayoutWord,
    interned_key: *const crate::StringHeader,
) -> Option<(ObjectKeys, u32, LayoutWord)> {
    let (kid, len_marker) = transition_key_id(interned_key);
    let cache = &crate::state::state().object_hot.transition_cache;
    let slot = transition_cache_slot_in(prev_shape_id, kid, len_marker, cache.bits());
    let edge_is = |e: &TransitionEntry| {
        e.next_keys != 0
            && e.prev_shape_id == prev_shape_id
            && e.key_id == kid
            && (e.slot_idx >> 24) == len_marker
    };
    // A two-way bucket (`slot`, `slot ^ 1`): see `transition_cache_way`.
    // The table pointer is resolved once; both ways are read in place.
    let table = cache.get();
    let entry = unsafe {
        let primary = &(*table)[slot];
        if edge_is(primary) {
            *primary
        } else {
            (*table)[slot ^ 1]
        }
    };
    if edge_is(&entry) {
        let entry_slot_idx = entry.slot_idx & TRANSITION_SLOT_IDX_MASK;
        // `key_ptr` is weak address metadata and the target array may still
        // have grown unexpectedly after insertion. Content-validate that the
        // cached transition places THIS key at `slot_idx`; ShapeId identity
        // handles predecessor semantics while this check handles target bytes.
        if !transition_edge_places_key(entry.next_keys, entry_slot_idx, interned_key) {
            #[cfg(feature = "shape-mint-diag")]
            shape_mint_census::note_transition_miss(shape_mint_census::TcMiss::PlacesKey);
            return None;
        }
        let expected_len = entry_slot_idx.checked_add(1)?;
        // A single-key edge's target list is exactly `slot_idx + 1` keys.
        let target_keys = ObjectKeys::new(entry.next_keys as *mut ArrayHeader, expected_len);
        if entry.target_len == expected_len {
            #[cfg(feature = "shape-mint-diag")]
            shape_mint_census::note_transition_hit();
            return Some((target_keys, entry_slot_idx, entry.target_shape_id));
        }
        // Stamp SHAPE_SHARED on the returned keys_array — this is the
        // moment we observe that a SECOND object is reusing the
        // pre-existing shape. Both this caller and the original
        // owner (whose keys_array points at the same memory) must
        // now treat the array as shared.
        unsafe {
            // Only a SHARED array's prefix is immutable. An array that was
            // still owned until this stamp may have been rewritten in place by
            // its owner since the insert, so it must still be exactly the
            // target's length (the rule before shared backings); a shared one
            // may have grown past it at its tip.
            // `transition_edge_places_key` above already proved this address
            // is a tracked array header.
            let was_shared = (*((entry.next_keys as *const u8)
                .wrapping_sub(crate::gc::GC_HEADER_SIZE)
                as *const crate::gc::GcHeader))
                .gc_flags
                & crate::gc::GC_FLAG_SHAPE_SHARED
                != 0;
            if !transition_cache_stamp_shape_shared(entry.next_keys) {
                #[cfg(feature = "shape-mint-diag")]
                shape_mint_census::note_transition_miss(shape_mint_census::TcMiss::Unshared);
                return None;
            }
            let keys = entry.next_keys as *const ArrayHeader;
            if (*keys).length < expected_len
                || (!was_shared && (*keys).length != expected_len)
                || (*keys).length > (*keys).capacity
            {
                #[cfg(feature = "shape-mint-diag")]
                shape_mint_census::note_transition_miss(shape_mint_census::TcMiss::TargetLen);
                return None;
            }
        }
        // A weak, unstabilized entry must not publish a retired id.
        if !shape_carriers::unstable_target_resolves(entry) {
            #[cfg(feature = "shape-mint-diag")]
            shape_mint_census::note_transition_miss(shape_mint_census::TcMiss::Unstable);
            return None;
        }
        #[cfg(feature = "shape-mint-diag")]
        shape_mint_census::note_transition_hit();
        Some((target_keys, entry_slot_idx, entry.target_shape_id))
    } else {
        // The one distinction that matters: an EMPTY slot is a cold miss, an
        // occupied one that does not match is a direct-mapped COLLISION with a
        // different live edge.
        #[cfg(feature = "shape-mint-diag")]
        shape_mint_census::note_transition_miss(if entry.next_keys == 0 {
            shape_mint_census::TcMiss::Empty
        } else {
            shape_mint_census::TcMiss::Collide
        });
        None
    }
}

/// [`transition_cache_lookup`] for a key-add of a value of known class
/// (`None` = a key-only add): a hit whose target's field representation does
/// not admit the value is a miss (charter step 5, T2; the target is the
/// class guard, so the cache key carries no class bit).
#[inline(always)]
fn transition_cache_lookup_for_value(
    prev_shape_id: LayoutWord,
    interned_key: *const crate::StringHeader,
    value_bits: Option<u64>,
) -> Option<(ObjectKeys, u32, LayoutWord)> {
    let hit = transition_cache_lookup(prev_shape_id, interned_key)?;
    if field_rep_store::cached_key_add_admits(hit.2, hit.1, value_bits) {
        return Some(hit);
    }
    #[cfg(feature = "shape-mint-diag")]
    shape_mint_census::note_transition_rep_refused();
    None
}

const TRANSITION_CACHE_EAGER_SHARE_MAX_SLOT: u32 = 64;

#[inline(always)]
unsafe fn transition_cache_stamp_shape_shared(next_keys: usize) -> bool {
    if next_keys < crate::gc::GC_HEADER_SIZE {
        return false;
    }
    let gc_header = (next_keys as *const u8).wrapping_sub(crate::gc::GC_HEADER_SIZE)
        as *mut crate::gc::GcHeader;
    if crate::gc_type_is_not_array!((*gc_header).obj_type) {
        return false;
    }
    // Store only a clear bit: an image key list already carries it, and an
    // image header is never written at run time.
    if (*gc_header).gc_flags & crate::gc::GC_FLAG_SHAPE_SHARED == 0 {
        #[cfg(perry_gc_instruments)]
        crate::arena::alloc_life::shape_shared(gc_header);
        (*gc_header).gc_flags |= crate::gc::GC_FLAG_SHAPE_SHARED;
    }
    true
}

/// Rule 1 of `gc/young_log.rs` for the transition cache: log `slot` BEFORE the
/// entry becomes findable.
///
/// `kid` is only an address when `len_marker == 0`; with a length marker set
/// it is a packed length, not a pointer, so classifying it would be a category
/// error. Both writers — `transition_cache_insert` and the `#[cfg(test)]` seed
/// seam — arm through here, so that distinction cannot be dropped in one and
/// kept in the other (it was: the seam classified `key_ptr` unconditionally).
#[inline]
pub(super) fn arm_transition_cache_young(slot: usize, next_keys: usize, kid: u64, len_marker: u32) {
    if crate::gc::young_log::addr_is_minor_relevant(next_keys)
        || (len_marker == 0 && crate::gc::young_log::addr_is_minor_relevant(interned_key_addr(kid)))
    {
        TRANSITION_CACHE_YOUNG.with(|log| log.borrow_mut().note(slot as u32));
    }
}

/// Double the transition cache's live prefix and re-file the edges it held
/// under the new width. The young log names slots, so it is rebuilt from the
/// re-filed entries: an edge a minor can act on is logged at its new slot.
///
/// Only content-namespace edges are re-filed: their slot hash is the key id
/// itself. A pointer-namespace edge's slot hash is read from its key string,
/// and that key is WEAK: a lookup only compares addresses, so the cache never
/// needs the key to be readable, and an entry may still name a key that a
/// collection moved or freed until a scan or prune reaches its slot. Reading
/// through it here would turn a stale weak key into a wild read, so such an
/// edge is dropped; the next miss on it re-learns it under the new width.
#[cold]
fn grow_transition_cache() {
    TRANSITION_CACHE_YOUNG.with(|log| log.borrow_mut().clear());
    let cache = &crate::state::state().object_hot.transition_cache;
    cache.grow(|edge| {
        let len_marker = edge.slot_idx >> 24;
        if edge.next_keys == 0 || len_marker == 0 {
            return;
        }
        let slot = transition_cache_way(edge.prev_shape_id.0, edge.key_id, len_marker);
        arm_transition_cache_young(slot, edge.next_keys, edge.key_id, len_marker);
        with_transition_cache(|t| unsafe {
            let entry = &mut (*t)[slot];
            let filled_empty = entry.next_keys == 0;
            *entry = edge;
            if filled_empty {
                cache.note_filled();
            }
        });
    });
}

fn transition_cache_insert(
    array_tail_owner: *const ObjectHeader,
    prev_shape_id: LayoutWord,
    interned_key: *const crate::StringHeader,
    next_keys: usize,
    slot_idx: u32,
    target_shape_id: LayoutWord,
) {
    if next_keys == 0 {
        return;
    }
    // Generated hits skip the layout note: never learn from a numeric proof.
    if shapes::shape_object_kind_for_word(prev_shape_id)
        == Some(shapes::ShapeObjectKind::OrdinaryNumericProof)
    {
        return;
    }
    if slot_idx > TRANSITION_SLOT_IDX_MASK {
        return;
    }
    // SAFETY: a key is null or a live string, as `transition_key_id` needs.
    if !interned_key.is_null() && unsafe { (*interned_key).byte_len } > CACHED_KEY_MAX_BYTES {
        return;
    }
    let (kid, len_marker) = transition_key_id(interned_key);
    let slot = transition_cache_way((prev_shape_id).0, kid, len_marker);
    let mut target_len = 0;
    unsafe {
        if slot_idx < TRANSITION_CACHE_EAGER_SHARE_MAX_SLOT
            && transition_cache_stamp_shape_shared(next_keys)
        {
            let expected_len = slot_idx.saturating_add(1);
            let keys = next_keys as *const ArrayHeader;
            // The target is the array's first `expected_len` keys (see
            // `transition_edge_places_key`).
            if (*keys).length >= expected_len && (*keys).length <= (*keys).capacity {
                target_len = expected_len;
            }
        }
    }
    // #9754: log BEFORE publishing if either address can matter to a minor.
    arm_transition_cache_young(slot, next_keys, kid, len_marker);
    let grow = with_transition_cache(|t| unsafe {
        // GC_STORE_AUDIT(ROOT): TRANSITION_CACHE_GLOBAL entries are scanned by scan_transition_cache_roots_mut.
        let entry = &mut (*t)[slot];
        let filled_empty = entry.next_keys == 0;
        // Gated at the call site: the `evicted` argument is three compares
        // that would otherwise be paid on every insert with the census off,
        // and the whole probe is compiled out without `shape-mint-diag`.
        #[cfg(feature = "shape-mint-diag")]
        if shape_mint_census::armed() {
            shape_mint_census::note_transition_insert(
                entry.next_keys != 0
                    && (entry.prev_shape_id != prev_shape_id
                        || entry.key_id != kid
                        || (entry.slot_idx >> 24) != len_marker),
            );
        }
        entry.key_id = kid;
        crate::gc::runtime_store_root_usize_slot(&mut entry.next_keys, next_keys);
        entry.prev_shape_id = prev_shape_id;
        entry.target_shape_id = target_shape_id;
        entry.slot_idx = slot_idx | (len_marker << 24);
        entry.target_len = target_len;
        filled_empty
            && crate::state::state()
                .object_hot
                .transition_cache
                .note_filled()
    });
    if grow {
        grow_transition_cache();
    }
    // Only a call-free publisher owns its target (`entry_owns_target`); the
    // runtime path revalidates an unstable target before publishing it. The
    // predecessor is the lookup key, weak by design: an entry whose
    // predecessor retires is dropped by `transition_entry_is_dead`, and a
    // retired row is never reissued, so no live receiver can match it
    // meanwhile. `recompute_after_full_trace` notes the same set.
    if target_len != 0 {
        shape_carriers::note_shape_id(target_shape_id);
        shapes::note_last_key_parent(target_shape_id, prev_shape_id);
        unsafe { key_add_edge::publish(prev_shape_id, interned_key, target_shape_id) };
    }
    if !array_tail_owner.is_null() {
        array_tail_transition::record_numeric_tail_transition(
            array_tail_owner,
            prev_shape_id,
            target_shape_id,
            interned_key,
            next_keys,
            slot_idx,
        );
    }
    // Eagerly stabilize small shapes so growth cannot invalidate a cached
    // target. Large one-off dictionaries stay lazy to avoid prefix copies.
}

pub fn scan_object_cache_roots_mut(visitor: &mut crate::gc::RuntimeRootVisitor<'_>) {
    // Object-owned weak layout caches: rewrite moves without retaining keys.
    for slot in [
        HTTP_METHODS_CACHE.erase(),
        FS_CONSTANTS_CACHE.erase(),
        OS_CONSTANTS_CACHE.erase(),
        OS_CONSTANTS_SIGNALS_CACHE.erase(),
        OS_CONSTANTS_ERRNO_CACHE.erase(),
        OS_CONSTANTS_PRIORITY_CACHE.erase(),
        OS_CONSTANTS_DLOPEN_CACHE.erase(),
    ] {
        slot.with_slot(|slot| {
            visitor.visit_atomic_nanbox_u64_slot(slot, Ordering::Relaxed, Ordering::Relaxed);
        });
    }
    visitor.visit_atomic_i64_slot(&GLOBAL_THIS_PTR, Ordering::Acquire, Ordering::Release);
    // Realm intrinsic towers and Web Storage brands point into the calling
    // thread's arena, so visit only this agent's backing atomics.
    for slot in [
        TYPED_ARRAY_INTRINSIC_PTR.erase(),
        TYPED_ARRAY_INTRINSIC_PROTO_PTR.erase(),
        ASYNC_FUNCTION_INTRINSIC_PTR.erase(),
        ASYNC_FUNCTION_INTRINSIC_PROTO_PTR.erase(),
        GENERATOR_FUNCTION_INTRINSIC_PTR.erase(),
        GENERATOR_INTRINSIC_PROTO_PTR.erase(),
        GENERATOR_PROTOTYPE_PTR.erase(),
        ASYNC_GENERATOR_FUNCTION_INTRINSIC_PTR.erase(),
        ASYNC_GENERATOR_INTRINSIC_PROTO_PTR.erase(),
        ASYNC_GENERATOR_PROTOTYPE_PTR.erase(),
        LOCAL_STORAGE_PTR.erase(),
        SESSION_STORAGE_PTR.erase(),
        URL_INTRINSIC_PROTO_PTR.erase(),
        OBJECT_INTRINSIC_PTR.erase(),
        OBJECT_INTRINSIC_PROTO_PTR.erase(),
    ] {
        slot.with_slot(|slot| {
            visitor.visit_atomic_i64_slot(slot, Ordering::Acquire, Ordering::Release);
        });
    }
    collection_proto_thunks::scan_builtin_collection_method_roots_mut(visitor);
    // Shared `%IteratorPrototype%`-style singletons for builtin iterator
    // objects. Each iterator instance's `[[Prototype]]` points here, so these
    // must stay live for the lifetime of any iterator.
    for slot in [
        iterator_prototypes::ITERATOR_PROTOTYPE_PTR.erase(),
        iterator_prototypes::ARRAY_ITERATOR_PROTOTYPE_PTR.erase(),
        iterator_prototypes::MAP_ITERATOR_PROTOTYPE_PTR.erase(),
        iterator_prototypes::SET_ITERATOR_PROTOTYPE_PTR.erase(),
        iterator_prototypes::STRING_ITERATOR_PROTOTYPE_PTR.erase(),
        iterator_prototypes::REGEXP_STRING_ITERATOR_PROTOTYPE_PTR.erase(),
        iterator_prototypes::ITERATOR_HELPER_PROTOTYPE_PTR.erase(),
        iterator_prototypes::WRAP_FOR_VALID_ITERATOR_PROTOTYPE_PTR.erase(),
        iterator_prototypes::URL_SEARCH_PARAMS_ITERATOR_PROTOTYPE_PTR.erase(),
    ] {
        slot.with_slot(|slot| {
            visitor.visit_atomic_i64_slot(slot, Ordering::Acquire, Ordering::Release);
        });
    }
    // #340/#341: `Timeout.prototype` / `Immediate.prototype`. Every timer
    // handle's `[[Prototype]]` points at one of these, so they must stay live
    // and be rewritten when they move — the same contract as the iterator
    // tower above.
    crate::timer::scan_timer_prototype_roots_mut(visitor);
    // #11919 P0: the native-payload families' prototypes (crypto `Hash`,
    // `Hmac`, `Cipheriv`, `Decipheriv`, ...). Same contract as the timers'.
    crate::native_payload::scan_payload_prototype_roots_mut(visitor);
    // #340/#341: the five `perry/tui` prototypes and the three singleton
    // handles (`useApp` / `useStdout` / `useFocusManager`). The singletons are
    // a resource -> object mapping, not just a prototype: `useApp()` must be
    // the SAME object on every call, so the object lives here rather than
    // being re-minted.
    crate::tui::handle_object::scan_tui_handle_roots_mut(visitor);
    // #340/#341 row 4: the unresolved-namespace stub. It was a `.data`
    // static with no `GcHeader`; it is an ordinary object now, so the slot
    // holding it is a real GC root that a moving collection must rewrite.
    null_stub::scan_null_stub_roots_mut(visitor);
    crate::closure::shape::scan_function_prototype_roots_mut(visitor);
}

/// Drive the PRODUCTION shape-cache writer from a test. Deliberately nothing
/// but a call: a seam with logic of its own can drift from the writer it
/// stands in for, which is exactly what let a deleted arm site stay green.
#[cfg(test)]
pub(crate) fn test_shape_cache_insert(
    shape_id: u32,
    keys_array: *mut ArrayHeader,
) -> *mut ArrayHeader {
    // A test hands in a freshly built, exclusively owned list.
    let keys = unsafe { ObjectKeys::owned(keys_array) };
    shape_cache_insert(
        shape_id,
        canonical_keys::LiveObject::none(),
        keys,
        field_rep::REP_ANY,
    )
    .1
    .arr()
}

#[cfg(test)]
pub(crate) fn test_seed_shape_cache_root(shape_id: u32, keys_array: *mut ArrayHeader) {
    let st = crate::state::state();
    let slot = (shape_id as usize) & (SHAPE_INLINE_CACHE_SIZE - 1);
    unsafe {
        // GC_STORE_AUDIT(ROOT): test seed mirrors shape_inline_cache roots scanned by scan_shape_cache_roots_mut.
        let entry = &mut (*st.object_hot.shape_inline_cache.get())[slot];
        entry.shape_id = shape_id;
        entry.key_count = ObjectKeys::owned(keys_array).count();
        crate::gc::runtime_store_root_raw_mut_ptr_slot(&mut entry.keys_array, keys_array);
    }
    {
        let mut cache = st.object_hot.shape_cache_overflow.borrow_mut();
        cache.clear();
        let count = unsafe { ObjectKeys::owned(keys_array).count() };
        cache.insert(shape_id, (keys_array, 0, count));
    }
}

// `is_valid_obj_ptr` moved to `value/addr_class.rs` (the centralized
// handle-vs-heap-pointer classification module); re-exported here so the
// existing `crate::object::is_valid_obj_ptr` call sites keep compiling
// unchanged.
pub(crate) use crate::value::addr_class::is_valid_obj_ptr;

/// Object header - precedes the fields in memory
///
/// # #8047: all derivable words are gone
///
/// The header carries no `object_type: u32` (an ABI mirror of `error::ErrorHeader`'s first
/// word), no `field_count: u32` (the live inline-slot bound) and no derived `keys_array`
/// mirror. All are derivable, and neither of the first two alone would save a byte (the
/// struct re-pads), so the header is 16 bytes and a two-slot object 40. The kind comes
/// from `GcHeader.obj_type` plus
/// [`shapes::ShapeObjectKind`] ([`object_is_regular`],
/// [`crate::error::ptr_is_native_error`]); the bound from
/// [`object_live_slot_count`]. See `object/live_slots.rs` for the consequence
/// every allocator has to honour.
#[repr(C)]
pub struct ObjectHeader {
    /// Class ID for this object (used for instanceof, vtable lookup).
    /// MUST stay first: codegen guards load it at header offset 0.
    pub class_id: u32,
    /// Compatibility word: the parent class ID during allocation, then the
    /// runtime `ShapeId` after shape stamping. Parent lookup must use the class
    /// registry; direct reads of this word are not authoritative parent data.
    pub parent_class_id: u32,
    /// Keep the 8-byte JSValue slot region aligned on ILP32 targets. The pad
    /// sits before `meta` so the pointer remains the last semantic field and
    /// codegen can derive its offset as `header_size - pointer_size`.
    #[cfg(target_pointer_width = "32")]
    pub(crate) _slot_alignment_padding: u32,
    /// #6759 Phase B: per-object metadata record — null for ordinary
    /// objects (the common case). MUST stay the LAST field: codegen reads
    /// the earlier header fields at fixed offsets (0/4), and the
    /// field-slot region begins at `size_of::<ObjectHeader>()`, mirrored
    /// by `perry-codegen/src/target_layout.rs::object_slot_base_bytes`.
    /// See [`ObjectMeta`].
    pub meta: *mut ObjectMeta,
}

/// Return the receiver's ordered keys, derived from its authoritative ShapeId
/// descriptor: the keys array and the shape's key count. #8047 removed the
/// per-object header mirror; this is the sole runtime spelling for consumers
/// that need the keys rather than the complete descriptor.
#[inline]
pub(crate) unsafe fn object_keys(obj: *const ObjectHeader) -> ObjectKeys {
    object_keys_and_live_slot_count(obj).0
}

/// Receiver keys and inline bound, read from one borrowed shape record.
/// Dictionary shapes delegate the key list to their receiver.
#[inline]
pub(crate) unsafe fn object_keys_and_live_slot_count(
    obj: *const ObjectHeader,
) -> (ObjectKeys, u32) {
    let Some(record) = shapes::object_shape_record(obj) else {
        return (ObjectKeys::NONE, 0);
    };
    (
        object_keys_from_shape_record(obj, record),
        record.live_inline_slot_count(),
    )
}

/// Ordered keys from the receiver's already borrowed, current shape record.
/// The caller must keep `obj` and `record` current across this non-collecting read.
#[inline]
pub(crate) unsafe fn object_keys_from_shape_record(
    obj: *const ObjectHeader,
    record: shapes::ShapeRecordRef,
) -> ObjectKeys {
    let overflow = overflow::keys_array(obj);
    if !overflow.is_null() {
        return ObjectKeys::owned(overflow);
    }

    if record.keys() != 0 {
        return record.keys_view();
    }
    ObjectKeys::NONE
}

/// Return the two shape facts needed together by callback-free serializers.
/// Resolving them as one descriptor avoids a second ShapeId slab probe for the
/// live inline-slot bound after the ordered-keys identity was already checked.
#[inline]
pub(crate) unsafe fn object_keys_and_live_slots(
    obj: *const ObjectHeader,
) -> Option<(ObjectKeys, u32)> {
    if overflow::has_overflow(obj) {
        return None;
    }

    shapes::object_shape_record(obj)
        .map(|record| (record.keys_view(), record.live_inline_slot_count()))
}

pub(crate) mod meta_flags;
pub(crate) use meta_flags::OBJECT_META_FLAG_NATIVE_ALIAS;
pub(crate) use meta_flags::{
    OBJECT_META_FLAG_EXOTIC_READ_RECEIVER, OBJECT_META_FLAG_IS_PROTOTYPE,
    OBJECT_META_FLAG_PLAIN_ELEMENTS,
};

pub(crate) mod meta_record;
pub use meta_record::ObjectMeta;

/// True when the receiver's ShapeId describes an ordinary layout.
/// Class-expression objects carry `ShapeObjectKind::Class` and return false.
#[inline]
pub(crate) unsafe fn object_is_regular(obj: *const ObjectHeader) -> bool {
    if obj.is_null() {
        return false;
    }
    let Some(header) = crate::value::addr_class::try_read_gc_header(obj as usize) else {
        return false;
    };
    crate::gc_type_is_object!(header.obj_type)
        && header.gc_flags & crate::gc::GC_FLAG_FORWARDED == 0
        && shapes::shape_object_kind_of_receiver((*obj).shape_word())
            .is_some_and(|kind| kind.is_ordinary_layout())
}

#[inline]
pub(crate) unsafe fn object_is_shaped(obj: *const ObjectHeader) -> bool {
    if obj.is_null() {
        return false;
    }
    let Some(header) = crate::value::addr_class::try_read_gc_header(obj as usize) else {
        return false;
    };
    crate::gc_type_is_object!(header.obj_type)
        && header.gc_flags & crate::gc::GC_FLAG_FORWARDED == 0
}

// 16-byte header with `meta` last (target_layout.rs): offset 8 LP64, 12 ILP32.
const _: () = assert!(std::mem::offset_of!(ObjectHeader, meta) == 16 - size_of::<usize>());
const _: () = assert!(
    std::mem::offset_of!(ObjectHeader, parent_class_id) == crate::codegen_abi::OBJECT_SHAPE_OFFSET
);
const _: () = assert!(std::mem::size_of::<crate::array::ArrayHeader>() == 24);

pub(crate) mod cell_meta;
pub(crate) use cell_meta::{
    cell_expando_birth, cell_expando_ensure, cell_expando_get, cell_meta_slot,
};
// `cell_has_meta_edge` is `#[cfg(test)]` in `cell_meta`, so its re-export
// must be too or the import is unresolved in a non-test build.
#[cfg(test)]
pub(crate) use cell_meta::cell_has_meta_edge;

/// Materialise the metadata record for ANY cell that has a metadata edge,
/// allocating one on first use. `None` for a cell type not yet unified.
///
/// The allocation can trigger a collection that MOVES the owner, so the slot
/// is re-resolved from the rooted address afterwards rather than reusing the
/// pointer taken before the allocation.
#[inline]
#[cfg_attr(feature = "shape-mint-diag", track_caller)]
unsafe fn set_object_keys(obj: *mut ObjectHeader, keys: ObjectKeys) {
    let live = object_live_slot_count(obj);
    set_object_keys_with_live(obj, keys, live);
}

/// `set_object_keys_array` for a receiver whose live inline-slot bound is not
/// yet published — i.e. the allocators (#8113). Pass the birth count here: deriving it from
/// the (absent) predecessor instead would mint a
/// spurious `live = 0` intermediate for every allocation.
#[inline]
#[cfg_attr(feature = "shape-mint-diag", track_caller)]
unsafe fn set_object_keys_with_live(
    obj: *mut ObjectHeader,
    keys: ObjectKeys,
    live_inline_slot_count: u32,
) {
    set_object_keys_with_live_rep(obj, keys, live_inline_slot_count, field_rep::REP_ANY);
}

/// [`set_object_keys_with_live`] for an unstamped null-prototype newborn: its
/// first shape names `PROTO_ID_NULL` (`shapes::publish_object_shape_from_rep_born`).
#[cfg_attr(feature = "shape-mint-diag", track_caller)]
pub(crate) unsafe fn set_object_keys_with_live_born_null(
    obj: *mut ObjectHeader,
    keys: ObjectKeys,
    live_inline_slot_count: u32,
) {
    debug_assert!(shapes::object_shape_descriptor(obj).is_none());
    shapes::publish_object_shape_from_rep_born(
        obj,
        None,
        keys,
        live_inline_slot_count,
        field_rep::REP_ANY,
        Some(shapes::PROTO_ID_NULL),
    );
}

/// `set_object_keys_with_live` publishing the successor with field
/// representation `rep` (charter step 5, T2: `field_rep_store::publish_key_add_edge`).
#[cfg_attr(feature = "shape-mint-diag", track_caller)]
unsafe fn set_object_keys_with_live_rep(
    obj: *mut ObjectHeader,
    keys: ObjectKeys,
    live_inline_slot_count: u32,
    rep: u64,
) {
    let keys_array = keys.arr();
    // #6759 C3c: a stamped shape id (carried in the `parent_class_id` word)
    // describes the OLD keys array on a pointer CHANGE. A same-pointer append is
    // versioned inside the publication helper; an immutable old descriptor is
    // never silently changed in place.
    //
    // #8113 MINT-THEN-STAMP — never CLEAR the stamp and re-mint after the header store: the
    // descriptor is the only record of the live inline-slot bound, so an unstamped window is a
    // window in which the collector traces ZERO payload slots, and the window
    // contains both a write barrier and a `HashMap` insert. Instead the
    // successor descriptor for the NEW edge is published FIRST (the predecessor
    // still describes the header's current edge across every allocation inside),
    // and the header store follows with nothing allocating in between.
    //
    // #6759 C3 rung 1: no `class_id == 0` gate. The word is a ShapeId iff
    // `is_layout_word` says so, for class instances too, so an instance still
    // carrying its allocation-time `parent_class_id` (never in the ShapeId
    // range) is left alone.
    // Case 2c: a static family object keeps its layout word for life; the
    // first key its layout does not hold goes to its overflow
    // (`layout_desc::route_family_add`).
    if layout_desc::route_family_add(obj, keys, live_inline_slot_count) {
        return;
    }
    let predecessor = shapes::object_shape_descriptor(obj);
    // #8067/#8113: every visible ShapeId resolves to the exact rooted
    // ordered-keys/live-slot descriptor. Same-pointer appends are versioned
    // inside the helper.
    // An old receiver is invisible to an ordinary minor root walk (#8256).
    // #9200: arming happens in the stamp funnel
    // (`shapes::stamp_object_shape_id_with_carrier_note`), which `publish_object_shape_from`
    // and every other post-birth publish route through, so this call site need not remember
    // the note.
    shapes::publish_object_shape_from_rep(obj, predecessor, keys, live_inline_slot_count, rep);
    // A receiver whose key list grows unique to it stops minting layouts:
    // its overflow becomes the order authority and takes every later key.
    // The run is nonzero only when the append that produced `keys` created
    // the list.
    if !keys_array.is_null()
        && canonical_keys::take_unique_run(keys) >= overflow::UNIQUE_RUN_TO_OVERFLOW
        && object_is_regular(obj)
        && shapes::object_shape_descriptor(obj).is_some_and(|d| d.hole_count == 0)
    {
        layout_desc::note_install_cause(layout_desc::install_cause::UNIQUE_RUN);
        // The key just appended is being added: its value is stored after
        // this publication, so its slot may still hold the hole.
        overflow::ensure_adding(obj, Some(keys.count() - 1));
        canonical_keys::note_latched_away(keys);
    }
}

/// #9180: the receiver `[[Set]]` own-key probe, split out to keep `tests.rs`
/// under the 2000-line cap.
#[cfg(test)]
mod builtin_value_tests;
#[cfg(test)]
mod key_list_position_tests;
#[cfg(test)]
mod keys_front_offset_tests;
#[cfg(test)]
mod native_module_namespace_keys_tests;
#[cfg(test)]
mod native_module_namespace_proto_tests;
#[cfg(test)]
mod own_key_probe_tests;
#[cfg(test)]
mod restricted_function_store_tests;
pub(crate) mod shape_rule3;
#[cfg(test)]
mod shape_rules_tests;
#[cfg(test)]
mod test_root_accessors;
#[cfg(test)]
pub(crate) use test_root_accessors::*;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tombstone_tests;
#[cfg(test)]
mod transition_ic_tests;
#[cfg(test)]
mod value_of_placeholder_tests;
#[cfg(test)]
mod wide_field_read_tests;
#[cfg(test)]
mod wide_object_membership_tests;

mod packed_keys;
pub(crate) use packed_keys::packed_key_names;

pub(crate) use iterator_prototypes::array_record_close_is_absent;
#[cfg(test)]
mod record_layout_tests;

#[cfg(test)]
mod address_free_slots_tests;

pub(crate) mod property_ops;

pub(crate) mod url_layout;

#[cfg(any(target_os = "wasi", all(test, not(windows))))]
pub(crate) use class_registry::evaluation_heritage::active_class_evaluations_restore_depth;
#[cfg(test)]
pub(crate) use class_registry::evaluation_heritage::{
    active_class_evaluations_depth, push_active_class_evaluation_at,
};

#[cfg(any(target_os = "wasi", all(test, not(windows))))]
pub(crate) use this_binding::{
    derived_super_binding_restore_depth, static_private_owner_restore_depth,
};

#[cfg(any(target_os = "wasi", all(test, not(windows))))]
pub(crate) use field_get_set::{
    private_lexical_brand_restore_depth, private_member_access_hints_restore_depth,
};

// Optional native exotic receivers (embedder host heap). These modules retain only
// callback code pointers; managed state lives in ordinary object/closure fields or
// in the traced native peer.
#[cfg(feature = "native-host-objects")]
pub(crate) mod host_objects;
#[cfg(feature = "native-host-objects")]
mod shapes_native_host;
#[cfg(feature = "native-host-objects")]
pub use host_objects::*;
#[cfg(feature = "native-host-objects")]
pub(crate) mod host_mutation;
#[cfg(feature = "native-host-objects")]
pub use host_mutation::*;
#[cfg(feature = "native-host-objects")]
pub(crate) mod host_structure;
#[cfg(feature = "native-host-objects")]
pub(crate) mod host_structured_clone;
#[cfg(feature = "native-host-objects")]
pub use host_structure::*;
#[cfg(feature = "native-host-objects")]
mod host_functions;
#[cfg(feature = "native-host-objects")]
mod host_ordinary_prototype;
#[cfg(feature = "native-host-objects")]
pub use host_functions::*;
#[cfg(feature = "native-host-objects")]
pub(crate) mod host_global;

#[cfg(feature = "native-host-objects")]
pub(crate) mod host_date_properties;
#[cfg(feature = "native-host-objects")]
pub use host_global::*;
