//! Builtin summaries: the function protocol, iterators, arrays and other
//! builtin data structures.

mod arrays;
mod builtin_objects;
pub(crate) mod calls;
mod function_proto;
mod iteration;
mod species;

pub(in crate::builtins) use arrays::{array_method, array_method_on};
pub(in crate::builtins) use builtin_objects::{bobj_method, transfer_list, worker_post_message};
pub(crate) use builtin_objects::{dataview_access, name_fold_own};
pub(crate) use calls::to_prim;
pub(in crate::builtins) use calls::{
    accessor_call, cb_call, cb_call_in, cb_call_read, cb_call_spread_in, cb_construct_in,
    cb_run_in, maybe_absent, shared_result_to_prim,
};
pub(in crate::builtins) use function_proto::{bound_into_result, function_method};
pub(crate) use iteration::ASYNC_FROM_SYNC_MEMBERS;
pub(crate) use iteration::{WK_ASYNC_ITERATOR, WK_CONCAT_SPREADABLE, WK_ITERATOR, WK_PREFIX};
pub(in crate::builtins) use iteration::{
    async_from_sync_call, async_from_sync_member, entry_pairs, iter_elems, iter_over, iterate,
    iterate_async, iterate_in, iterator_method,
};
pub(crate) use species::construct_into;
pub(in crate::builtins) use species::{capability_executor, regexp_species, species_from};
