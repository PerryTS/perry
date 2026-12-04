//! Versioned object-array write loops: a counted loop that stores numbers into fields of the objects of one or two Arrays.

mod lower;
mod matcher;
mod number;

pub(super) use lower::lower_object_array_write_versioned_for;
use matcher::{match_object_array_write_loop, MAX_OBJECT_ARRAY_WRITE_FIELDS};
use number::{
    emit_object_array_write_index_i64, emit_object_array_write_number,
    match_object_array_write_number, object_array_write_number_finite_range,
    object_array_write_number_integer_valued, object_array_write_number_node_count,
    ObjectArrayWriteNumber, MAX_OBJECT_ARRAY_WRITE_NUMBER_NODES,
};

use super::*;
