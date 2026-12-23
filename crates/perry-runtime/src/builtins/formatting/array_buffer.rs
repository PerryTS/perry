pub(super) unsafe fn format_array_buffer_value(
    buf_ptr: *const crate::buffer::BufferHeader,
    label: &str,
) -> String {
    if buf_ptr.is_null() {
        return format!("{label} {{ [Uint8Contents]: <>, [byteLength]: 0 }}");
    }
    crate::buffer::bytes::no_gc(|scope| {
        let value = crate::value::js_nanbox_pointer(buf_ptr as i64);
        let bytes = crate::buffer::bytes::bytes(value, scope).unwrap_or(&[]);
        let len = bytes.len();
        let max = super::inspect_settings().max_array_length;
        let display_len = len.min(max.unwrap_or(50));
        let mut contents = String::new();
        for (i, b) in bytes[..display_len].iter().enumerate() {
            if i > 0 {
                contents.push(' ');
            }
            contents.push_str(&format!("{:02x}", b));
        }
        if len > display_len {
            let rest = len - display_len;
            let bytes = if rest == 1 { "byte" } else { "bytes" };
            contents.push_str(&format!(" ... {rest} more {bytes}"));
        }
        format!("{label} {{ [Uint8Contents]: <{contents}>, [byteLength]: {len} }}")
    })
}

pub(super) unsafe fn format_data_view_value(buf_ptr: *const crate::buffer::BufferHeader) -> String {
    if buf_ptr.is_null() {
        return "DataView {\n  [byteLength]: 0,\n  [byteOffset]: 0,\n  [buffer]: ArrayBuffer { [Uint8Contents]: <>, [byteLength]: 0 }\n}".to_string();
    }
    let len = crate::buffer::store::raw_length(buf_ptr as usize) as usize;
    let buffer = format_array_buffer_value(buf_ptr, "ArrayBuffer");
    format!("DataView {{\n  [byteLength]: {len},\n  [byteOffset]: 0,\n  [buffer]: {buffer}\n}}")
}
