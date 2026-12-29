pub(super) unsafe fn format_array_buffer_value(
    buf_ptr: *const crate::buffer::BufferHeader,
    label: &str,
    depth: usize,
) -> String {
    if depth > super::inspect_settings().depth {
        return super::special(format!("[{label}]"));
    }
    let base = label.to_string();
    // A limit of NaN hides every byte, and Node names no rest.
    let limit = super::settings::max_array_length();
    let hides_all = limit == super::InspectSettings::NOT_A_NUMBER;
    let parts = crate::buffer::bytes::no_gc(|scope| {
        let value = crate::value::js_nanbox_pointer(buf_ptr as i64);
        let bytes = crate::buffer::bytes::bytes(value, scope).unwrap_or(&[]);
        let len = bytes.len();
        let display_len = if hides_all { 0 } else { len.min(limit) };
        let mut contents = String::new();
        for (i, b) in bytes[..display_len].iter().enumerate() {
            if i > 0 {
                contents.push(' ');
            }
            contents.push_str(&format!("{:02x}", b));
        }
        if len > display_len && !hides_all {
            let rest = len - display_len;
            let bytes = if rest == 1 { "byte" } else { "bytes" };
            contents.push_str(&format!(" ... {rest} more {bytes}"));
        }
        vec![
            format!("[Uint8Contents]: <{contents}>"),
            format!("[byteLength]: {len}"),
        ]
    });
    super::props_body(base, parts, depth, 2)
}

pub(super) unsafe fn format_data_view_value(
    buf_ptr: *const crate::buffer::BufferHeader,
    depth: usize,
) -> String {
    if depth > super::inspect_settings().depth {
        return super::special("[DataView]");
    }
    let len = crate::buffer::store::length(buf_ptr as usize);
    let buffer = format_array_buffer_value(buf_ptr, "ArrayBuffer", depth + 1);
    let parts = vec![
        format!("[byteLength]: {len}"),
        "[byteOffset]: 0".to_string(),
        format!("[buffer]: {buffer}"),
    ];
    super::props_body("DataView".to_string(), parts, depth, 2)
}
