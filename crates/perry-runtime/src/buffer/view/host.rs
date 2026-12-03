/// Whether a live byte view tracks its backing buffer's length.
/// Other values, including native handles, have no length-tracking flag.
pub fn is_length_tracking(addr: usize) -> bool {
    let Some(header) = (unsafe { crate::value::addr_class::try_read_tracked_gc_header(addr) })
    else {
        return false;
    };
    let header = unsafe { header.as_ref() };
    crate::gc::is_byte_view_type(header.obj_type)
        && header._reserved & crate::codegen_abi::BYTES_LENGTH_TRACKING != 0
}
