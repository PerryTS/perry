//! Store-site verdicts: the verdict of one store (`judge`), the receivers on
//! which a store of the key is a plain set (`sets`), and the object-literal
//! and known-object targets whose store adds or overwrites a data key
//! (`targets`).

use super::*;

mod judge;
mod sets;
mod targets;
pub(super) use judge::judge_store;
use sets::{
    array_length_sets, builtin_chain_plain, builtin_store_sets, global_user_sets, instance_sets,
    proto_data_sets, value_free_layout, value_free_sets,
};
use targets::{known_object_store, literal_store};
