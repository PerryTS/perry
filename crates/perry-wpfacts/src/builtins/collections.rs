//! Builtin summaries: the function protocol, iterators, arrays and other
//! builtin data structures.

mod arrays;
mod builtin_objects;
mod calls;
mod function_proto;
mod iteration;
mod species;

pub(in crate::builtins) use arrays::{array_method, array_method_on};
pub(in crate::builtins) use builtin_objects::{bobj_method, worker_post_message};
pub(crate) use builtin_objects::name_fold_own;
pub(crate) use calls::to_prim;
pub(in crate::builtins) use calls::{
    cb_call, cb_call_in, cb_call_spread_in, cb_construct_in, getter_call, setter_call,
};
pub(in crate::builtins) use function_proto::{bound_into_result, function_method};
pub(in crate::builtins) use iteration::{
    async_from_sync_call, async_from_sync_member, entry_pairs, iter_over, iterate,
    iterator_method,
};
pub(crate) use iteration::ASYNC_FROM_SYNC_MEMBERS;
pub(crate) use iteration::{WK_ASYNC_ITERATOR, WK_ITERATOR, WK_PREFIX};
pub(crate) use species::construct_into;
pub(in crate::builtins) use species::{regexp_species, species_from};
