//! A carried shape record's owned handle may name a record an earlier full
//! trace retired. `recompute_record_handle_carriers` followed such a word to
//! the shared read-only `EMPTY_RECORD` and wrote its carrier bit: a SIGSEGV
//! in the second full collection (found by WRT1's image fixture, reproduced
//! on main b8c7a9770 with an ordinary heap object).
use super::support::*;
use crate::gc::*;
use crate::object::ObjectHeader;

fn key(name: &str) -> *const crate::StringHeader {
    crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32)
}
