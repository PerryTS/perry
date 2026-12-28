//! Builtin summaries: what runtime-provided objects and functions do with
//! the values they receive (design 3.2, "runtime builtin call").
//!
//! Every summary over-approximates the runtime entry it stands for. Anything
//! without a summary falls back to `unknown_method`: arguments escape to ⊤
//! and the result is ⊤. A missing summary costs precision, never soundness.
//!
//! This file only declares and re-exports. `call_effects/`, `promise_settle`
//! and `namespace_lookup` hold what every summary shares;
//! `namespace_calls/` and `namespace_members/` the calls and loads of
//! namespace members; `intrinsic/` and `proto_chain/` the realm's
//! prototypes and their members; the other modules the per-family models.

use crate::model::*;

mod accessor_lookup;
mod buffer_statics;
mod call_effects;
mod collections;
mod constructors;
mod effects;
mod esm_exports;
mod gen_members;
mod global_copy;
pub(crate) use global_copy::{global_copy_declared, global_own_copy, global_tokens};
mod builtin_resolver;
mod intrinsic;
mod loads;
pub(crate) use loads::typed_array_chain_absent;
pub(crate) mod members;
mod methods;
mod namespace_calls;
mod namespace_lookup;
pub(crate) use buffer_statics::{
    BufferStatic, buffer_static_call, folded_static as buffer_folded_static,
};
pub(crate) use builtin_resolver::{builtin_resolver_result, cjs_default_module_tok};
mod namespace_members;
mod native_parent_realm;
mod native_protocol;
mod program_events;
pub(crate) use program_events::once_wrapper_call;
pub(crate) mod object_statics;
mod reflect_statics;
mod stack;
pub(crate) use stack::{capture_stack_on, stack_frame_result, stack_get, stack_hook_escape};
mod promise_settle;
mod proto_chain;
mod realm_declared;
pub(crate) mod realm_shapes;
pub(crate) mod regex_tail;
pub(crate) mod string_methods;
pub(crate) mod typed_array_methods;
mod undeclared;

pub(crate) use accessor_lookup::{
    annexb_lookup, annexb_lookup_prim, is_realm_accessor, lookup_native_descriptor,
    lookup_own_native_descriptor, native_getter_call, realm_accessor_call, realm_getter_on,
    value_getter_key,
};
pub use call_effects::dynamic_code::{
    async_hook_may_run, async_resource, interpreted_code_runs, set_dyn_eval,
};
pub(crate) use call_effects::dynamic_code::{
    drain_ns_pair_replay, dynamic_function, dynamic_function_ctor, function_ctor_call,
    function_ctor_runs_code, indirect_eval, interp_replaced_pair_call, runs_source_text,
    source_text_site, vm_native,
};
pub(crate) use call_effects::host_events::{
    WorkerSite, dynamic_module_raise, host_report_readers, is_worker_constructor, worker_construct,
    worker_filename, worker_host, worker_options, worker_reports, worker_slot_atom,
    worker_value_on,
};
pub(crate) use call_effects::results::runtime_global_event;
use call_effects::results::{all_arg_values, arg, ret_prim, ret_tok, ret_undescribed};
pub(crate) use call_effects::site_births::{
    buffer_pool, native_new_instance, site_dense_arr_result, site_tmpl_born, site_tmpl_image,
    site_tmpl_result, slice_births_enabled, to_object, to_object_into, trap_args_array,
    trap_descriptor, viewed_buffer,
};
pub(crate) use call_effects::site_births::{clone_kinds, clone_site};
pub(crate) use call_effects::site_births::{clone_tree, json_reviver_walk, json_value};
use call_effects::site_births::{
    object_ctor_result, site_dense_arr, site_index_copy, site_new_array, site_slice_arr, site_tmpl,
    site_view,
};
use call_effects::unknown::{
    Recv, implicit_args, unknown_method, unknown_method_at, unknown_method_proto,
    unknown_method_reason, unknown_ns_method, unknown_prim_method,
};
pub(crate) use collections::construct_into;
pub(crate) use collections::name_fold_own;
pub(crate) use collections::{WK_ASYNC_ITERATOR, WK_CONCAT_SPREADABLE, WK_ITERATOR, WK_PREFIX};
use collections::{array_method, array_method_on, bobj_method, function_method, iterate};
pub use constructors::{construct_named, new_builtin_ns};
pub(crate) use constructors::{
    construct_realm, is_search_params_ctor, new_target_collection_adder, realm_global_constructor,
    search_params_own_iterator, super_collection_adder,
};
pub(crate) use effects::strkey_set;
pub(crate) use effects::{DeclaredArm, internal_atom};
pub(crate) use effects::{callback_channel, holds_pool_natives, reaches_pool, realm_reaches_pools};
pub(crate) use effects::{
    construct_layout, declared_initializer, declared_member, declared_member_receiver,
    declared_proto_getter, declared_proto_method, declared_receiver_method, declared_static,
    declared_static_receiver, declared_super_construct, run_construct, run_function,
    run_initializer, run_member, run_native, run_receiver, run_super_construct,
};
pub(crate) use effects::{declares_open, getter_load, interpretable, setter_run};
pub(crate) use effects::{host_construct_birth, run_host_construct};
pub(crate) use esm_exports::{SYNC_BUILTIN_ESM_EXPORTS, esm_sync_may_run};
pub(crate) use intrinsic::brand_this::primitive_this_throws;
pub(crate) use intrinsic::family::{NativeFamily, declared_box, declared_family, native_described};
#[cfg(test)]
pub(crate) use intrinsic::locked_chain::lock_key;
pub(crate) use intrinsic::locked_chain::{
    born_without_proto, chain_holder, family_chain_lacks, function_chain_lacks,
    locked_chain_defines, locked_chain_read, native_chain, native_locked, object_chain_locked,
    object_final_read, object_proto_lacks, object_proto_method, proto_read_final, url_attribute,
};
pub(crate) use intrinsic::member_native::{anyfall, canonical_native, native_model};
use intrinsic::member_native::{
    builtin_fn, declared_accessor, member_native, prototype_model, realm_accessor, realm_holder,
    undeclared_getter_result,
};
pub use intrinsic::prototype_calls::intrinsic_proto_own;
pub(crate) use intrinsic::prototype_calls::{
    ARRAY_BOXED_PRIMS, error_to_string, method_on_prim, native_prims, native_prototype_call,
    object_proto_method_to_object,
};
use intrinsic::prototype_calls::{opaque_member, undescribed_member};
pub(crate) use intrinsic::receivers::{
    native_receiver, never_callable, no_this_value, primitive_this_prim,
};
use intrinsic::typed_chain::lost_keys;
pub(crate) use intrinsic::typed_chain::{typed_array_holders, typed_length_written};
pub use intrinsic::writes::intrinsic_written;
use intrinsic::writes::{intrinsic_miss, intrinsic_unwritten, intrinsic_unwritten_for};
pub(crate) use intrinsic::writes::{intrinsic_miss_for, intrinsic_miss_on};
#[cfg(test)]
pub(crate) use loads::declared_any;
pub use loads::*;
pub use members::Family;
use members::Mem;
pub(crate) use members::{ns_ctor_lacks, realm_parent_constructor};
pub use methods::*;
pub(crate) use methods::{accessor_callable, accessor_receiver, annexb_define, proto_native};
use namespace_calls::dispatch::error_tok;
pub(crate) use namespace_calls::dispatch::is_extensible_ops;
pub use namespace_calls::dispatch::{
    MODULE_INSTANCE_REQUIRE, call_builtin_ns, call_builtin_tok, module_instance_require,
};
pub(crate) use namespace_calls::host_calls::ns_is_ordinary;
use namespace_calls::host_calls::{console_args, host_call, stream_write};
pub(super) use namespace_calls::modules::declaration_answers_keys;
pub(crate) use namespace_calls::modules::{
    import_by_spec, require_by_spec, solved_namespace_call, worker_global_call,
};
#[cfg(test)]
pub(crate) use namespace_calls::statics::PROCESS_EVENTS_WITH_ARGS;
use namespace_calls::statics::{ns_method, ns_method_inner};
pub(crate) use namespace_calls::statics::{process_emitter_call, process_listener_registered};
pub(crate) use namespace_lookup::{
    NATIVE_ERRORS, TYPED_ARRAYS, builtin_module_tok, node_module_ns, ns_by_name, ns_parent,
};
use namespace_lookup::{
    builtin_module_names, builtin_module_names_of, node_module, same_builtin, vm_member,
};
pub(crate) use namespace_members::natives::{
    constructs_this, declared_present, host_native, host_of, host_written, namespace_native,
    namespace_owns, native_constructible, native_namespace_call, ns_chain_unstored, ns_native,
    ns_pure_member,
};
use namespace_members::own_loads::namespace_getter_load;
pub(crate) use namespace_members::own_loads::{
    getter_only, global_function, host_prototype_any, host_prototype_escapes,
    namespace_receiver_getter, native_own_load,
};
pub(crate) use namespace_members::presence::{
    builtin_fn_own_length, builtin_fn_proto_method, builtin_value_absent, builtin_value_sets,
    fn_object_proto_member, global_declared_accessor_unreplaced, global_declared_unwritten,
    program_fn_chain_member,
};
pub(crate) use namespace_members::realm_accessors::{
    RealmSetter, realm_born_setter, realm_ctor_prototype, realm_getter_load, realm_proto_getter,
    realm_proto_getter_keys, realm_proto_named, realm_proto_of, realm_proto_setter,
    realm_proto_setter_keys, realm_proto_value, realm_setter_store,
};
pub use native_protocol::sentinel_user_global;
pub use native_protocol::{
    GlobalAnyRead, WriteValue, canonical_native_proto, cjs_linked, global_any_field,
    global_any_names, global_any_new, global_def_field, global_field, global_num_field,
    global_user_key, global_user_method, global_value_written, is_builtin_module,
    merged_realm_proto, native_accessor_known, native_accessor_written, native_nonplain_written,
    native_parent_ctor, native_parent_ctor_named, native_parent_keys, native_parent_of,
    native_parent_summarized, native_parent_value, native_proto, native_writers_why,
    native_written, native_written_but_program_accessor, native_written_by, note_foreign_holds,
    note_global_holder, note_global_in_top, note_handed_to_unknown, note_native_accessor,
    note_native_data_write, note_native_set_write, note_native_write, note_realm_held,
    program_global_fn, require_parts, runtime_global_call, settle_native_given,
    summarized_member_call,
};
pub(crate) use native_protocol::{anon_tmpl, ee_store, unresolved_namespace};
pub(crate) use native_protocol::{
    array_methods_writes, census_native_op_writes, census_native_written, typed_metadata_writes,
    write_covered,
};
use native_protocol::{native_method, native_skips, opaque_written};
pub use promise_settle::{adopt, adopt_r, rejecter, resolver};
use promise_settle::{adopt_with, promise_value};
pub(crate) use promise_settle::{
    plain_resolver, promise_reason, promise_reason_atom, promise_result_atom,
};
use proto_chain::enumeration::is_site_builtin;
pub(crate) use proto_chain::enumeration::{
    array_chain, builtin_proto_value, enum_error, enum_free_buffer, enum_free_fn,
    enum_free_instance, enum_free_link_obj, enum_free_ns, enum_free_proto_ns, enum_free_seed,
    enum_top_written, enum_top_written_any, error_kind_proto_values, given_chain,
    global_enumerable_keys, ordinary_box,
};
use proto_chain::family_any::any_written;
pub(crate) use proto_chain::family_any::chain_written_only;
pub(super) use proto_chain::family_any::family_any;
pub(crate) use proto_chain::family_any::{family_member_toks, summary_has, summary_natives};
use proto_chain::links::intrinsic_proto_seed;
pub(crate) use proto_chain::links::{
    born_links_above, bound_root, builtin_proto_tok, chain_link, chain_ns, generator_realm_proto,
};
pub(crate) use proto_chain::own_props::{
    bobj_may_be_array, error_own_props_are_stores, is_collection, iterates_indices,
    iterator_born_without_own_props, ns_may_be_array, own_values_filled,
    realm_born_without_own_props, realm_declares_own_props, realm_function_own_props_unenumerable,
    realm_object_own_props_unenumerable, realm_own_props_unenumerable, wrapper_may_wrap_string,
    wrapper_own_props_are_stores,
};
use proto_chain::seeds::seed_family;
pub(crate) use proto_chain::seeds::{
    born_with_function_proto, declared_proto, fn_kind_proto, intrinsic_proto_seeds,
    stand_in_proto_value,
};
pub use undeclared::{
    builtin_function, declared_data_global, global_object, global_store_escapes, native_may_be,
    plain_namespace_own_store, program_global_key, realm_reads_entry, realm_reads_every_key,
    realm_reads_store, undeclared,
};

/// The template kind of an array iterator (`%ArrayIteratorPrototype%`).
pub(crate) const ARRAY_ITERATOR_KIND: &str = members::ARRAY_ITERATOR;
pub(crate) use gen_members::{
    is_iterator_helper_or_self, is_protocol_identity, iterator_helper_call, protocol_call,
    protocol_call_undefined_this,
};

/// Is `identity` the realm member of a generator's protocol or a
/// CreateAsyncFromSyncIterator wrapper's own closure, read as a value
/// (`gen_members::load`, `collections::async_from_sync_member`)?
pub(crate) fn is_protocol_native(identity: &str) -> bool {
    is_protocol_identity(identity) || collections::ASYNC_FROM_SYNC_MEMBERS.contains(&identity)
}

/// A call of protocol native `identity` (`is_protocol_native`): a wrapper's
/// closure steps its `holder`; a generator member runs per receiver `r`.
pub(crate) fn protocol_native_call(
    m: &mut Model,
    identity: &str,
    holder: Option<Tok>,
    r: Option<Tok>,
    call: CallId,
) {
    match (holder, r) {
        (Some(h), _) => collections::async_from_sync_call(m, identity, h, call),
        (None, Some(r)) => protocol_call(m, identity, r, call),
        (None, None) => protocol_call_undefined_this(m, identity, call),
    }
}
/// The template kind of a CreateAsyncFromSyncIterator wrapper
/// (`%AsyncFromSyncIteratorPrototype%`).
pub(crate) const ASYNC_FROM_SYNC_ITERATOR_KIND: &str = members::ASYNC_FROM_SYNC_ITERATOR;

/// R-NS-PRIM-CALL: namespace `ns` declares member `name` as a primitive
/// (`Mem::Prim`): a call of it throws a TypeError unless a store replaced it.
pub(crate) fn ns_prim_member(ns: BuiltinNs, name: &str) -> bool {
    matches!(
        members::ns_member(ns, name),
        Some(Some(members::Mem::Prim(_)))
    )
}
#[cfg(test)]
pub(crate) mod effects_for_tests {
    pub(crate) use super::effects::{interpretable, run_native};
}
