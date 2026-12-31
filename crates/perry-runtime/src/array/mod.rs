//! Array representation for Perry — split into topical sub-modules.
mod alloc;
mod append;
#[cfg(test)]
pub(crate) use append::js_array_append_set;
pub(crate) use append::{try_append, try_fill_hole};
#[cfg(test)]
mod append_tests;
mod buffer_receiver;
/// The length floor's capacity-write classification (wpfacts `solve::arr_len`).
#[cfg(test)]
mod capacity_writes_tests;
mod concat_reverse;
/// #10593: a retargeted array's prototype is a per-array fact.
#[cfg(test)]
mod custom_proto_scope_tests;
mod dense_append;
#[cfg(test)]
mod dense_append_tests;
mod element_kind;
#[cfg(test)]
mod element_kind_tests;
pub(crate) use element_kind::{
    ek_birth_prefix, ek_debug_verify, ek_debug_verify_read, ek_lower_prefix,
    ek_note_descriptor_edits, ek_note_published, ek_note_slot, ek_prefix_after_copy_within,
    ek_prefix_after_splice, ek_set_prefix,
};
mod element_shape;
mod exotic_snapshot;
pub(crate) use exotic_snapshot::{
    array_for_each_own_element, array_for_each_own_element_at, array_for_each_own_slot_at,
    array_own_data_element,
};
mod fill_birth;
pub use fill_birth::js_array_fill_birth;
mod fill_extend;
#[cfg(test)]
pub(crate) use self::fill_extend::{js_array_fill_f64_const_extend, js_array_fill_f64_iota_extend};
mod flat_clone;
mod forwarding;
mod from_concat;
mod generic;
pub(crate) use generic::{al_get as arraylike_get, al_length as arraylike_length};
mod generic_copy;
pub use self::generic_copy::{js_arraylike_toReversed, js_arraylike_toSorted, js_arraylike_with};
#[cfg(test)]
mod generic_callback_tests;
mod generic_mutators;
mod generic_object;
mod header;
mod header_gc_slots;
mod honest_word;
mod immutable;
mod indexing;
/// Keys-array length-cap bounds tests, split out of `indexing.rs` for the
/// 2000-line cap.
#[cfg(test)]
mod keys_len_cap_tests;
#[cfg(test)]
mod large_dense_tests;
/// #9371: lazy dense growth for large pre-sized holey arrays.
#[cfg(test)]
mod large_presized_tests;
pub(crate) mod literal_descriptor;
/// Test-only strict-dense store helpers, split out of `indexing.rs` for the
/// 2000-line cap.
#[cfg(test)]
mod strict_dense_test_helpers;
#[cfg(test)]
pub(crate) use indexing::test_element_accessor_calls;
#[cfg(test)]
pub(crate) use indexing::test_strict_dense_number_store;
/// Arrays born on a native host heap take the default chain once the realm is published.
#[cfg(all(test, feature = "native-host-objects"))]
mod host_born_tests;
mod indexing_support;
mod is_array;
mod iter_methods;
mod rooted_iter;
pub(crate) use rooted_iter::RootedIterArray;
mod iter_object;
mod iterator;
#[cfg(feature = "native-host-objects")]
pub(crate) use iterator::is_async_from_sync_method;
#[cfg(feature = "native-host-jobs")]
pub(crate) use iterator::native_promise_internal_shape as async_from_sync_internal_shape;
mod iterator_brand;
pub(crate) use iterator_brand::{has_materialized_iterator_brand, mark_materialized_iterator};
#[cfg(test)]
mod callback_element_tests;
#[cfg(test)]
mod growth_in_place_tests;
mod join;
pub(crate) mod join_receivers;
mod jsvalue_api;
/// Own named (non-index) properties stored with the array (#10166 brief 4).
pub(crate) mod named_props;
mod private_slots;
pub(crate) use private_slots::{
    listed_element, private_slot, set_collected, set_private_number, undefined_array,
};
#[cfg(test)]
mod named_props_tests;
#[cfg(test)]
pub(crate) use self::named_props::test_named_props_state;
mod numeric_range;
mod prototype_addr;
mod push_pop;
mod reduce_right;
mod search;
#[cfg(test)]
mod shift_queue_tests;
#[cfg(test)]
mod small_capacity_tests;
mod sort;
pub(crate) use sort::{ComparatorCall, ScratchWorkspace, sort_lanes, sort_numbers};
mod sort_numeric;
pub use sort_numeric::{js_array_sort_key_order, js_array_sort_numeric_order};
#[cfg(test)]
mod sparse_reader_tests;
pub(crate) mod species;
#[cfg(test)]
mod species_tests;
mod splice_slice;
mod storage;
#[cfg(test)]
#[path = "tagged_template_tests.rs"]
mod tagged_template_tests;
pub use storage::array_elements_ptr;
pub(crate) use storage::{array_front_offset, array_physical_capacity, array_truncate_length};
pub(crate) use storage::{js_array_queue_push, shift_dense, shift_is_dense};
pub(crate) mod plain_elements;
mod subclass;
pub(crate) mod subclass_elements;
pub(crate) mod subclass_init;

#[cfg(test)]
mod callback_rooting_tests;
#[cfg(test)]
mod collection_tag_tests;
#[cfg(test)]
mod dense_move_tests;
#[cfg(test)]
mod dynamic_numeric_key_tests;
#[cfg(test)]
mod forwarding_tests;
#[cfg(test)]
mod from_primitive_tests;
#[cfg(test)]
mod hole_tail_tests;
#[cfg(test)]
mod identity_growth_tests;
#[cfg(test)]
mod index_get_exit_tests;
#[cfg(test)]
mod numeric_write_value_tests;
#[cfg(test)]
mod push_pop_tests;
#[cfg(test)]
mod record_lazy_tests;
#[cfg(test)]
mod refresh_traversal_evidence_tests;
#[cfg(test)]
mod spread_bulk_append_tests;
#[cfg(test)]
mod spread_dense_tests;
#[cfg(test)]
mod strict_store_tests;
#[cfg(test)]
mod subclass_elements_tests;
#[cfg(test)]
mod subclass_stamp_tests;
#[cfg(test)]
mod subclass_tests;
#[cfg(test)]
mod tests;
/// #2879: the in-place mutators against a %TypedArray% receiver — the shape
/// codegen actually emits for a statically-typed `Int32Array` local.
#[cfg(test)]
mod typed_array_receiver_tests;

pub(crate) use self::alloc::{
    array_alloc_literal_no_collect, array_length_range_error, fill_capacity_with_holes_from,
    fill_newborn_array, is_ordinary_number, js_array_alloc_canonical_keys, js_array_alloc_key_list,
    js_array_alloc_key_list_reserved, js_array_alloc_pointer_elements, js_array_alloc_tag_scanned,
    js_array_alloc_with_length_exact, js_array_try_alloc_tag_scanned_unfilled,
    publish_newborn_elements,
};
pub use self::alloc::{
    js_array_alloc, js_array_alloc_literal, js_array_alloc_with_length,
    js_array_alloc_with_length_longlived, js_array_constructor_single, js_array_create,
    js_array_from_arraylike_holey_value, js_array_from_f64, realm_array_alloc, realm_string_array,
};
pub(crate) use self::buffer_receiver::{
    buffer_receiver_dispatch, callback_arg, dispatch_result_as_array,
};
pub use self::concat_reverse::{
    js_array_concat, js_array_fill, js_array_fill_generic, js_array_fill_range, js_array_reverse,
    js_array_reverse_value,
};
pub(crate) use self::element_shape::{
    forget_element_shape, forget_element_shape_after_full_prune, invalidate_all_element_shapes,
    note_element_store_resolved_flags, prune_dead_element_shape_owners, transfer_element_shape,
};
pub use self::element_shape::{
    js_array_element_shape_check, js_array_element_shape_class, js_array_element_shape_epoch,
    js_array_element_shape_version, js_array_ensure_element_shape,
};
#[cfg(test)]
pub(crate) use self::element_shape::{
    test_element_shape_record_exists, test_seed_element_shape_record, test_serialize,
};
pub use self::flat_clone::{
    js_array_clone, js_array_clone_for_spread, js_array_destructure_needs_iterator,
    js_array_entries, js_array_flat, js_array_flat_depth, js_array_keys, js_array_values,
    js_arraylike_flat,
};
pub(crate) use self::forwarding::clean_owned_arr_ptr;
pub use self::forwarding::js_array_forwarded_head;
pub(crate) use self::forwarding::{
    array_growth_epoch, array_identity_token, arrays_share_identity, is_array_value_bits,
};
pub use self::from_concat::{
    array_from_full, array_of_full, js_array_concat_variadic, js_array_from_mapped,
    js_array_from_value,
};
pub(crate) use self::from_concat::{
    array_like_length_f64, boxed_primitive_source, define_constructed_index,
    finish_constructed_length,
};
pub use self::generic::array_proto_mutator;
pub use self::generic::{
    dispatch_arraylike_read_method, js_arraylike_at, js_arraylike_every, js_arraylike_filter,
    js_arraylike_find, js_arraylike_findIndex, js_arraylike_findLast, js_arraylike_findLastIndex,
    js_arraylike_flatMap, js_arraylike_forEach, js_arraylike_includes, js_arraylike_indexOf,
    js_arraylike_join, js_arraylike_lastIndexOf, js_arraylike_map, js_arraylike_reduce,
    js_arraylike_reduceRight, js_arraylike_slice, js_arraylike_some, try_array_proto_chain_method,
    try_object_arraylike_mutator,
};
pub(crate) use self::generic::{
    non_array_object_receiver, object_owns_user_method, plain_object_value,
    value_is_own_user_method,
};
pub use self::generic_mutators::{
    js_arraylike_pop, js_arraylike_push, js_arraylike_shift, js_arraylike_unshift,
};
pub use self::generic_object::{js_arraylike_concat, js_arraylike_sort, js_arraylike_splice};
pub(crate) use self::generic_object::{
    object_pop as generic_object_pop, object_reverse as generic_object_reverse,
    object_shift as generic_object_shift, object_sort, object_splice, restricted_array_value,
};
pub(crate) use self::header::canonical_raw_f64;
pub use self::header::{
    ArrayHeader, js_array_clear_numeric_layout, js_array_declare_all_pointer_elements,
    js_array_is_numeric_f64_layout, js_array_mark_arguments_object,
    js_array_mark_numeric_f64_layout, js_array_note_numeric_write,
    js_array_note_numeric_write_value, js_tagged_template_get_or_init, js_template_raw,
};
pub(crate) use self::header::{
    array_has_arguments_object_flag, array_window_is_numeric_raw_f64_allow_holes,
    js_array_is_numeric_f64_layout_resolved, mark_array_as_arguments_object,
    rebuild_array_numeric_raw_f64_allow_holes, rebuild_array_numeric_raw_f64_dense_window,
    rebuild_array_numeric_raw_f64_dense_window_i32,
};
pub use self::immutable::{
    js_array_copy_within, js_array_copy_within_value, js_array_to_reversed,
    js_array_to_sorted_default, js_array_to_sorted_with_comparator, js_array_to_spliced,
    js_array_with, js_arraylike_copy_within,
};
#[cfg(all(target_os = "linux", target_arch = "x86_64", target_env = "gnu"))]
pub(crate) use self::indexing::cteval_read_runs_no_code;
pub(crate) use self::indexing::{
    array_custom_prototype, array_has_own_index, array_holes_are_absent, array_iteration_is_exotic,
    array_iteration_is_exotic_cleaned, array_iteration_is_exotic_resolved, array_own_index_present,
    array_spec_get, array_spec_has_index, array_spec_set, array_step_get, array_value_length,
    try_strict_dense_index_set,
};
pub use self::indexing::{
    js_array_get_element, js_array_get_element_f64, js_array_get_f64, js_array_get_f64_unchecked,
    js_array_get_index_or_string, js_array_get_length, js_array_length,
    js_array_numeric_get_f64_unboxed, js_array_numeric_set_f64_unboxed, js_array_set_f64,
    js_array_set_f64_extend, js_array_set_f64_extend_strict, js_array_set_f64_unchecked,
    js_array_set_index_or_string, js_array_set_string_key,
};
pub(crate) use self::indexing::{
    js_array_set_f64_extend_sloppy, js_array_set_index_or_string_with_strictness,
    perry_array_read_cold_shared,
};
#[cfg(test)]
pub(crate) use self::indexing_support::ARRAY_METHODS_MODIFIED;
#[cfg(test)]
pub(crate) use self::indexing_support::test_keys_array_slot_fallbacks;
pub(crate) use self::indexing_support::{
    INDEX_INVALIDATED, ITERATION_MEMBER_WRITABLE, ITERATION_NEXT_REACHABLE,
    PERRY_ARRAY_INDEX_FAST_PATH_INVALIDATED, array_index_fast_path_invalid_for,
    array_iteration_facts, invalidate_array_index_fast_path, keys_array_len_capped_to_capacity,
    keys_array_slot, note_array_index_write, note_array_methods_modified,
    note_object_prototype_index_write, object_prototype_has_index_flag,
};
pub use self::is_array::js_array_is_array;
pub(crate) use self::iter_methods::{
    array_like_to_locale_string, render_callback_plain, throw_reduce_of_empty,
    throw_value_not_a_function,
};
pub use self::iter_methods::{
    js_array_at, js_array_callback_element, js_array_every, js_array_filter, js_array_find,
    js_array_find_last, js_array_find_last_index, js_array_findIndex, js_array_flatMap,
    js_array_forEach, js_array_map, js_array_map_discard, js_array_reduce, js_array_some,
    js_array_to_locale_string, js_validate_array_callback, js_validate_array_map_callback,
};
pub(crate) use self::iter_object::dispatch_array_iterator_method;
pub(crate) use self::iter_object::dispatch_array_iterator_method_builtin;
pub(crate) use self::iter_object::typed_view_iter;
pub use self::iter_object::{
    ARRAY_ITERATOR_CLASS_ID, arguments_values_iter, array_entries_iter, array_keys_iter,
    array_values_iter, js_array_entries_iter_obj, js_array_keys_iter_obj, js_array_values_iter_obj,
};
pub(crate) use self::iterator::iter_bt_dump;
pub(crate) use self::iterator::{
    entries_array_for_small_handle_value, intrinsic_array_like_iteration,
    is_builtin_iterator_class_id, spread_values,
};
pub use self::iterator::{
    js_array_spread_append, js_array_spread_append_iterator, js_for_of_to_array,
    js_get_async_iterator, js_iterator_close_if_not_done, js_iterator_close_on_throw,
    js_iterator_delegate_kind, js_iterator_delegate_return, js_iterator_delegate_step,
    js_iterator_delegate_throw, js_iterator_to_array,
};
pub use self::join::{js_array_join, js_array_join_value};
/// The element kind a realm array birth declares.
pub use perry_abi::realm_header::ArrayElements;

pub use self::numeric_range::{js_array_numeric_range_add, js_array_numeric_range_add_len};
pub(crate) use self::prototype_addr::birth_writes_thread_entries;
pub use self::prototype_addr::scan_prototype_addr_cache_roots_mut;
pub(crate) use self::prototype_addr::{
    RealmBirthScope, RealmIntrinsics, array_prototype_addr, array_prototype_addr_if_resolved,
    forget_object_prototype_intrinsic, forget_unpublished_birth, function_prototype_addr,
    intrinsic_constructor_addr, intrinsic_constructor_addr_if_bound, intrinsic_pair_addr_if_bound,
    intrinsic_prototype_addr, intrinsic_prototype_addr_if_bound, is_realm_namespace,
    note_object_prototype_intrinsic, note_prototype_addr_row, note_realm_array_to_string,
    note_realm_array_values, note_realm_function, note_realm_instance_layout, note_realm_intrinsic,
    note_realm_namespace, note_realm_restricted_callee_pair, object_prototype_addr,
    object_prototype_addr_if_resolved, object_prototype_addr_matches, object_prototype_cell,
    prime_prototype_addr_cache, primitive_wrapper_prototype_addr,
    primitive_wrapper_prototype_addr_if_resolved, realm_array_to_string_addr,
    realm_array_values_addr, realm_array_values_addr_inline, realm_array_values_unbuilt,
    realm_function_value, realm_instance_layout, realm_namespace_value,
    realm_restricted_callee_pair_addr,
};
#[cfg(feature = "native-host-objects")]
pub(crate) use self::prototype_addr::{
    forget_host_realm_prototype_rows, note_array_prototype_intrinsic,
};
#[cfg(test)]
pub(crate) use self::prototype_addr::{
    test_memoized_prototype_addr, test_prototype_addr_cache_wiring, test_prototype_addr_cell_count,
    test_rewrite_prototype_addr_slot,
};
pub(crate) use self::push_pop::throw_non_extensible_array_push;
pub(crate) use self::sort::object_prototype_has_index_prop;
pub(crate) use self::sort::object_prototype_index_get as sort_object_prototype_index_get;
pub(crate) use self::sort::object_prototype_index_get_with_receiver as sort_object_prototype_index_get_with_receiver;
#[cfg(test)]
pub(crate) use self::subclass::js_packed_arraylike_index_get;
pub use self::subclass::{
    array_subclass_dense_snapshot, array_subclass_has_iterator_override, is_array_subclass_instance,
};
#[cfg(test)]
pub(crate) use indexing_support::perry_array_iteration_init;
#[cfg(test)]
pub(crate) use indexing_support::test_swap_array_index_fast_path_invalidated;
// #7574 — array-like OBJECT receiver resolution for the raw `js_array_*` entry
// points, plus the Array-exotic `length` maintenance the generic OBJECT index
// store needs for a `class X extends Array` receiver.
pub(crate) use self::iterator::{
    async_from_sync_wrap_iterator, call_symbol_async_iterator, entries_array_for_small_handle_id,
    has_iterator_next,
};
pub use self::jsvalue_api::{
    js_array_from_jsvalue, js_array_get, js_array_get_jsvalue, js_array_push,
    js_array_push_jsvalue, js_array_remove_value, js_array_set, js_array_set_jsvalue,
    js_array_set_jsvalue_extend,
};
#[cfg(test)]
pub(crate) use self::push_pop::GrowInPlaceTestGuard;
pub(crate) use self::push_pop::array_set_length_reflect;
pub(crate) use self::push_pop::push_guard;
pub(crate) use self::push_pop::reserve_capacity;
pub use self::push_pop::{
    js_array_delete, js_array_grow, js_array_grow_for_push, js_array_numeric_push_f64_unboxed,
    js_array_pop_f64, js_array_push_f64, js_array_push_f64_spec, js_array_push_hole,
    js_array_push_list, js_array_push_u31_with_length, js_array_push_variadic, js_array_set_length,
    js_array_set_length_strict, js_array_shift_f64, js_array_unshift_f64,
    js_array_unshift_variadic,
};
pub(crate) use self::push_pop::{push_spec_declined, push_spec_if_plain};
pub use self::reduce_right::js_array_reduce_right;
pub use self::search::{
    js_array_includes_f64, js_array_includes_jsvalue, js_array_indexOf_f64,
    js_array_indexOf_jsvalue, js_array_last_index_of_jsvalue,
};
pub use self::sort::{
    js_array_sort_default, js_array_sort_with_comparator, js_validate_array_comparator,
};
#[cfg(test)]
pub(crate) use self::splice_slice::test_collect_after_splice_roots_once;
pub(crate) use self::splice_slice::{
    array_slice_value_to_index, index_operand_across, splice_with_object_operand,
};
pub use self::splice_slice::{
    js_array_slice, js_array_slice_values, js_array_splice, js_array_splice_delete_count,
    js_array_splice_values,
};
pub(crate) use self::subclass::{
    ARRAY_EXOTIC_BRAND, array_object_set_length, array_subclass_fast_index_get,
    array_subclass_fast_index_set, array_subclass_fast_length,
    array_subclass_tail_descriptors_are_plain, clear_packed_subclass_numeric_proof,
    drop_packed_subclass_numeric_proof_record, is_array_subclass_class_id, is_array_subclass_value,
    note_array_subclass_index_write, note_packed_subclass_spill_store,
};

pub(crate) use self::alloc::array_length_from_property_value_or_throw;
#[cfg(feature = "regex-engine")]
pub(crate) use self::alloc::js_array_alloc_named_props_reserved;
pub(crate) use self::alloc::{
    arraylike_has_no_indexed_properties, js_array_from_arraylike, js_array_from_string_codepoints,
};
pub(crate) use self::flat_clone::{
    dense_number_prefix, dense_spread_copy, dense_spread_source, dense_value_prefix,
    flattenable_array_ptr, number_prefix_resolved, plain_call_spread_source,
};
pub(crate) use self::header::{
    MIN_ARRAY_CAPACITY, NumericArrayLayout, array_byte_size, array_byte_size_within_ceiling,
    array_gc_header, array_has_default_prototype_resolved, array_has_element_accessors_resolved,
    array_has_element_descriptors, array_has_element_descriptors_resolved, array_has_named_layout,
    array_has_plain_shape_resolved, array_has_raw_f64_layout_flag, array_is_frozen,
    array_is_sealed_or_no_extend, array_is_sparse, array_numeric_layout_resolved,
    array_numeric_raw_f64_get, array_numeric_raw_f64_push_inbounds_resolved,
    array_numeric_raw_f64_set_inbounds, array_object_flags, array_object_flags_from_tag,
    array_object_flags_resolved, array_ptr_as_proxy, array_receiver_addr, array_receiver_gc_tag,
    buffer_receiver_as_uint8_typed_array, canonicalize_array_numeric_store_value_from_flags,
    clean_arr_ptr, clean_arr_ptr_mut, clean_headed_arr_ptr, clear_array_numeric_layout,
    clear_array_numeric_layout_ptr, fill_resolved_array_slot, finish_array_dense_move_layout,
    gc_element_slot_range, mark_array_layout_unknown, mark_array_raw_f64_holes_fresh,
    normalize_array_receiver, note_array_slot, note_array_slot_layout_only,
    note_array_slot_resolved_flags, rebuild_array_layout, rebuild_array_layout_exact,
    reclassify_array_numeric_layout_from_slots, refresh_array_numeric_layout,
    replay_array_growth_write_barriers, set_array_numeric_layout, store_array_slot,
    store_array_slot_resolved, typed_array_receiver, value_bits_to_number,
};
#[cfg(test)]
pub(crate) use self::named_props::array_has_sparse_index_properties_resolved;
pub(crate) use self::named_props::{
    array_has_named_properties_resolved, array_named_property_delete,
    array_named_property_delete_by_name, array_named_property_enumeration_names,
    array_named_property_get, array_named_property_get_by_name, array_named_property_has,
    array_named_property_has_by_name, array_named_property_names, array_named_property_set,
    array_property_bag, array_property_bag_ensure, array_property_bag_ensure_with_room,
    array_property_bag_resolved, array_prototype_property_bag_ensure, carry_key_attrs_reserve,
    ensure_key_attrs_slot, key_attrs_reserve, key_attrs_slot, store_key_attrs_word,
};

// Sole caller is the regex-engine-gated `regex::perex_results`, so the helpers
// and these re-exports are gated with it (same cross-gate shape as regex/utf16.rs).
#[cfg(feature = "regex-engine")]
pub(crate) use self::named_props::{NamedPropertyKeys, array_named_props_install};

pub(crate) use iter_object::dispatch_array_iterator_step;

mod iterator_method;
mod iterator_record_cleanup;
mod iterator_stack_record;
#[cfg(test)]
pub(crate) use iterator_stack_record::ArrayStackRecord;
mod iterator_step;
pub use iterator_record_cleanup::{js_array_record_abrupt, js_array_record_finish};
pub use iterator_step::{
    js_array_record_close, js_array_record_close_absent, js_array_record_enter,
    js_array_record_enter_counted, js_array_record_literal, js_array_record_literal_needs_iterator,
    js_array_record_needs_iterator, js_array_record_stack_enter, js_array_walk_is_born,
    js_iterator_next_method, js_iterator_step, js_iterator_step_rest_to_array,
};

pub(crate) use iterator_method::{
    array_iteration_unwritten, array_shape_iterator, note_array_iteration_write,
};
pub(crate) use iterator_step::array_record_needs_iterator;
#[cfg(test)]
pub(crate) use iterator_step::js_array_record_iterator_at;
#[cfg(test)]
mod fill_descriptor_tests;

mod refresh_head;
pub use refresh_head::js_array_refresh_local_head;
// Precise generic primitives shared by the native realm-owned Array adapters.
#[cfg(feature = "native-host-objects")]
pub(crate) use generic::{
    al_get as native_arraylike_get, al_has as native_arraylike_has,
    al_length as native_arraylike_length, to_object as native_arraylike_to_object,
};
#[cfg(feature = "native-host-objects")]
pub(crate) use species::array_species_create_in_realm as native_array_species_create_in_realm;
