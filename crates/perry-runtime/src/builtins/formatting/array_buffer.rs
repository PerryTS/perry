pub(super) unsafe fn format_array_buffer_value(
    buf_ptr: *const crate::buffer::BufferHeader,
    label: &str,
    depth: usize,
) -> String {
    let scope = crate::gc::RuntimeHandleScope::new();
    let buffer = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(buf_ptr as i64));
    if super::past_depth(depth) {
        return super::special(super::tag::name_past_depth(&buffer, label));
    }
    let base = super::tag::builtin_name(&buffer, label, "").unwrap_or_else(|| label.to_string());
    // A limit of NaN hides every byte, and Node names no rest.
    let limit = super::settings::max_array_length();
    let mut parts = crate::buffer::bytes::no_gc(|scope| {
        let value = buffer.get_nanbox_f64();
        let bytes = crate::buffer::bytes::bytes(value, scope).unwrap_or(&[]);
        let len = bytes.len();
        // The cast of NaN is 0, and it leaves no rest.
        let display_len = len.min(limit as usize);
        let mut contents = String::new();
        for (i, b) in bytes[..display_len].iter().enumerate() {
            if i > 0 {
                contents.push(' ');
            }
            contents.push_str(&format!("{:02x}", b));
        }
        let rest = len as f64 - limit.max(0.0);
        if rest > 0.0 && !limit.is_nan() {
            let bytes = if rest > 1.0 { "bytes" } else { "byte" };
            let rest = super::value_repr::count_text(rest);
            contents.push_str(&format!(" ... {rest} more {bytes}"));
        }
        vec![
            format!("[Uint8Contents]: <{contents}>"),
            format!("[byteLength]: {len}"),
        ]
    });
    parts.extend(super::own_entries(&buffer, depth));
    super::props_body(base, parts, depth, 2)
}

pub(super) unsafe fn format_data_view_value(
    buf_ptr: *const crate::buffer::BufferHeader,
    depth: usize,
) -> String {
    let scope = crate::gc::RuntimeHandleScope::new();
    let view = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(buf_ptr as i64));
    if super::past_depth(depth) {
        return super::special(super::tag::name_past_depth(&view, "DataView"));
    }
    let base = super::tag::builtin_name(&view, "DataView", "");
    let read = |name: &str| {
        let value = view.get_nanbox_f64();
        crate::value::js_get_property(value, name.as_ptr() as i64, name.len() as i64)
    };
    let mut parts = Vec::new();
    for name in ["byteLength", "byteOffset", "buffer"] {
        let value = super::format_jsvalue(read(name), depth + 1);
        parts.push(format!("[{name}]: {value}"));
    }
    parts.extend(super::own_entries(&view, depth));
    super::props_body(
        base.unwrap_or_else(|| "DataView".to_string()),
        parts,
        depth,
        2,
    )
}
