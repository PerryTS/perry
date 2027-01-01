mod alloc;
mod allocation_pacing;
mod arena_right_size;
mod arguments_objects;
mod array_field_head;
mod array_from_async_roots;
mod array_named_props;
mod array_pointer_slot_enumeration;
mod assign_old_target;
mod barrier;
mod barrier_arming;
mod barrier_decoded_parent;
#[cfg(all(target_arch = "x86_64", target_os = "linux", target_env = "gnu"))]
mod biased_malloc;
mod block_persist_precise_point;
mod block_persist_scan_window;
mod block_pool_pressure;
mod boxes;
mod budgeted_step_api;
mod buffer_bound_method_name;
mod buffer_side_tables;
mod builtin_namespace;
mod bulk_closure_captures;
mod burst_pacing;
mod canonical_keys_holders;
pub(super) mod canonical_keys_minor_prune;
mod census;
mod cjs_main_module;
mod classifier_membership;
mod cmark_end;
mod cmark_handle_ids;
mod cmark_leaves;
mod cmark_malloc_cells;
mod cmark_outside;
mod cmark_requests;
mod cmark_slots;
mod cmark_weak_asks;
mod cmark_weak_reads;
mod cmark_weak_young;
mod cmark_words;
#[cfg(all(target_arch = "x86_64", target_os = "linux", target_env = "gnu"))]
mod compiled_entry;
mod concat_site;
mod conservative_resolve;
mod contract;
mod copying;
mod copying_side_tables;
#[cfg(not(target_arch = "wasm32"))]
mod cycle_births;
mod cycle_state;
mod dead_owner_side_tables;
mod debt_pacer;
mod env_knob_parse;
mod env_reads;
mod error_own_props;
mod fetch_handle_trace;
mod filehandle_owner_fd;
mod frame_closure_root;
mod full_mark_remembered;
mod full_mark_word;
mod function_birth_satb;
mod function_prototype_ownership;
mod function_shape_rows;
mod gc_counts;
mod gc_log_direct;
mod global_bootstrap;
mod global_sink_isolation;
mod growing_string;
mod handle_bound_method_name;
mod heap_generation;
mod helper_stores;
mod hook_window;
mod host_safepoints;
mod idle_full;
mod idle_reclaim;
mod image_cells;
pub(in crate::gc) mod image_seeds;
mod incremental_sweep_reclaim;
mod inline_generation_gate_contract;
mod inline_pointer_bearing_contract;
mod json_parse_scalar;
mod json_stringify_output;
mod key_add_edge_satb;
mod keys_attrs;
mod landing_guards;
mod large_array_layout_notes;
mod large_extent_not_bump_target;
mod layout_inline_mask;
mod layout_pointer_free_hazard;
mod layout_trace;
mod lazy_birth_satb;
mod lazy_intrinsic_towers;
mod lazy_tape_side_alloc;
mod leaf_marks;
mod literal_accessor_birth_satb;
mod loop_births;
mod malloc_parent_remembering;
mod map_store;
mod mark_slot_hoists;
mod minor_fixed_cost;
mod native_birth_satb;
mod native_object_handles;
mod native_payload;
mod native_payload_buffer;
mod native_payload_callbacks;
mod native_payload_streams;
mod native_this_alias;
#[cfg(not(target_arch = "wasm32"))]
mod net_transport;
mod noncollecting_root_lock;
mod object_create;
mod old_birth_tenured;
mod old_free_large_extent;
mod old_room;
mod oldgen;
mod one_trace;
mod os_tag;
mod overflow_growth_barrier;
mod owed_release;
mod page_heap_costs;
mod parse_args_roots;
mod pin_sites;
mod pinned_roots;
mod pool_handle_weak_keys;
mod precise_root_contract;
mod precise_root_ownership;
mod promise_owner_all;
mod promise_owner_context;
mod promise_owner_listener;
mod promise_owner_overflow;
mod proxy_registry;
mod raw_stamp_satb;
mod receiver_kind_stores;
mod record_array;
mod remembered_slots;
mod residual_prototype_relocation;
mod restore_coverage;
mod restore_walk;
mod retention_9628_9629;
mod retired_handle_carrier;
mod root_words;
mod rooted_container_values;
mod rooted_define_property;
mod rooted_for_in;
mod rooted_object_super_get;
mod roots;
mod runtime_root_table;
mod runtime_roots;
mod satb_droppers;
mod satb_first_store;
mod satb_log;
mod satb_moved_words;
mod satb_nonpointer_store;
mod satb_numeric_loop_guard;
mod satb_young_root;
mod scan_fallback;
mod scan_service;
mod schedule;
mod scrub_dead_stack;
mod shadow_stack_ops;
mod shape_descriptor_authority;
mod shape_keys_descriptor_edge;
mod slow_arm_birth;
mod smoke;
mod split_producer;
mod spread_birth;
mod stamped_shape_keys_satb;
mod static_scan;
mod static_seed_keys;
mod stdout_write_birth;
mod step_bounds;
mod stream_state_record;
mod string_char_array_roots;
pub(super) mod support;
mod suppressed_trigger_owed;
mod survival_diag;
mod sweep_hole_rebuild;
mod sweep_page_tally;
mod sweep_whole_block;
#[cfg(perry_gc_instruments)]
mod sweep_window_births;
mod symbol_owner_accessors;
mod symbol_owner_attrs;
mod symbol_owner_data;
mod teardown;
mod telemetry_verifier;
mod temp_roots;
mod tiny_parse_pressure;
mod tls_fill_reentrancy;
mod trace_front;
mod trigfull;
mod trigger_path_tls;
mod trigger_watermark;
mod triggers;
mod u8_inline_cache;
mod weak_canonical_keys_read_barrier;
mod weak_dead;
mod weak_name_satb;
mod weak_pairs_young;
mod weak_read_barrier;
mod young_large;
mod young_large_containers;
mod young_leaf_route;
mod young_log_tests;
mod zero_slot_fixture;
mod zero_slot_skip;

#[cfg(feature = "dyn-eval")]
mod dyn_eval_registry;

mod private_evaluation_storage;

mod event_internal_slots;
mod external_buffer;

mod buffer_bytes;

mod buffer_b4;

mod shared_slot_custody;

mod als_snapshot_owner;
mod persistent_symbol_description_owner;
mod set_compaction_owner;
mod sole_root_words;
mod symbol_description_owner;
mod vm_context_owner;
mod vm_function_source_owner;
mod vm_script_owner;

mod symbol_owner_brand;

mod node_api_metadata_owner;

mod wasm_funcref_owner;

mod set_store;

mod owned_holder_class;
mod page_heap_accounting;

mod wasm_instance_owner;

mod wasm_memory_owner;

mod async_resource_state;
mod wasm_wrapper_state;

mod owned_state_bag;

mod native_handle_props;

mod young_collection_stores;
mod young_dynamic_growth;

mod object_descriptor_walk;

mod stamp_guard_tests;
