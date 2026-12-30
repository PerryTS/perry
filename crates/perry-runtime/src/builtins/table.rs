//! `console.table` rendering machinery.
//!
//! Split out of the original monolithic `builtins.rs` (#topic: split-large-files).
//! Implements the box-drawing tabular view used by `console.table(value, properties?)`
//! across arrays of objects/arrays/primitives, Maps, Sets, typed arrays, and
//! single-object inputs.

use super::arithmetic::ValueTypeofTag;
#[cfg(feature = "ohos-napi")]
use super::println;
use super::*;

// === console.table ===
//
// Render a tabular view of an array of objects, array of arrays, or single object,
// matching Node.js' `util.inspect.table` output (box-drawing characters, single-quoted
// strings in cells, left-aligned everything).

/// Format a value as a table cell: Node inspects it at depth 0, or at depth -1
/// when it is an object of more than two keys (`[Object]`).
fn format_table_cell(value: f64) -> String {
    let scope = crate::gc::RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(value);
    let collapse = unsafe { crate::gc_type_is_object!(get_gc_type(value.get_nanbox_f64())) } && {
        let keys = crate::object::js_object_keys_value(value.get_nanbox_f64());
        crate::array::js_array_length(keys) > 2
    };
    inspect_table_cell(value.get_nanbox_f64(), collapse)
}

/// Get the GC type tag for a value's pointed-to allocation, if any.
/// Returns 0 if the value is not a GC-tracked pointer.
unsafe fn get_gc_type(value: f64) -> u8 {
    let jsval = JSValue::from_bits(value.to_bits());
    if !jsval.is_pointer() {
        return 0;
    }
    let ptr: *const u8 = jsval.as_pointer();
    if ptr.is_null() || (ptr as usize) < 0x10000 {
        return 0;
    }
    let gc_header = ptr.sub(crate::gc::GC_HEADER_SIZE) as *const crate::gc::GcHeader;
    (*gc_header).obj_type
}

/// Render a console.table given headers and rows.
/// `headers[0]` is always the (index) column. Each row's `cells[0]` is the
/// (index) value (row number for arrays, property name for single objects).
fn table_display_width(s: &str) -> usize {
    s.chars()
        .map(|c| {
            let cp = c as u32;
            if (0x1100..=0x115f).contains(&cp)
                || (0x2e80..=0xa4cf).contains(&cp)
                || (0xac00..=0xd7a3).contains(&cp)
                || (0xf900..=0xfaff).contains(&cp)
                || (0xfe10..=0xfe19).contains(&cp)
                || (0xfe30..=0xfe6f).contains(&cp)
                || (0xff00..=0xff60).contains(&cp)
                || (0xffe0..=0xffe6).contains(&cp)
            {
                2
            } else {
                1
            }
        })
        .sum()
}

fn render_table(headers: &[String], rows: &[Vec<String>]) {
    let num_cols = headers.len();
    if num_cols == 0 {
        return;
    }

    // Compute display widths, not scalar counts. Node's table rendering pads
    // East Asian/full-width code points as width 2, which matters for values
    // such as `￥` and `你好`.
    let mut widths: Vec<usize> = headers.iter().map(|h| table_display_width(h)).collect();
    for row in rows {
        for (i, cell) in row.iter().enumerate() {
            if i < widths.len() {
                let w = table_display_width(cell);
                if w > widths[i] {
                    widths[i] = w;
                }
            }
        }
    }

    // Helpers
    let dashes = |w: usize| -> String { "─".repeat(w + 2) };
    let pad_cell = |s: &str, w: usize| -> String {
        let count = table_display_width(s);
        let pad = w.saturating_sub(count);
        format!(" {}{} ", s, " ".repeat(pad))
    };

    // Top border: ┌────┬────┐
    let mut top = String::from("┌");
    for (i, w) in widths.iter().enumerate() {
        top.push_str(&dashes(*w));
        top.push_str(if i + 1 == num_cols { "┐" } else { "┬" });
    }
    println!("{}", top);

    // Header row: │ (index) │ a │
    let mut header_row = String::from("│");
    for (i, h) in headers.iter().enumerate() {
        header_row.push_str(&pad_cell(h, widths[i]));
        header_row.push('│');
    }
    println!("{}", header_row);

    // Separator: ├────┼────┤
    let mut sep = String::from("├");
    for (i, w) in widths.iter().enumerate() {
        sep.push_str(&dashes(*w));
        sep.push_str(if i + 1 == num_cols { "┤" } else { "┼" });
    }
    println!("{}", sep);

    // Data rows
    for row in rows {
        let mut line = String::from("│");
        for (i, _) in headers.iter().enumerate() {
            let cell = row.get(i).map(|s| s.as_str()).unwrap_or("");
            line.push_str(&pad_cell(cell, widths[i]));
            line.push('│');
        }
        println!("{}", line);
    }

    // Bottom border: └────┴────┘
    let mut bottom = String::from("└");
    for (i, w) in widths.iter().enumerate() {
        bottom.push_str(&dashes(*w));
        bottom.push_str(if i + 1 == num_cols { "┘" } else { "┴" });
    }
    println!("{}", bottom);
}

#[unsafe(no_mangle)]
pub extern "C" fn js_console_table(value: f64) {
    js_console_table_with_properties(value, f64::from_bits(JSValue::undefined().bits()))
}

/// The columns a `properties` array asks for. Naming one can run its `toString`.
fn table_properties_from_value(value: f64) -> Option<Vec<String>> {
    if crate::gc_type_is_not_array!(unsafe { get_gc_type(value) }) {
        return None;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let properties = scope.root_nanbox_f64(value);
    let array = || rooted_array(&properties);
    let mut names = Vec::new();
    // The names it began with: a `toString` that adds one would never end it.
    for i in 0..crate::array::js_array_length(array()) {
        let property = crate::array::js_array_get_f64(array(), i);
        let key = unsafe { crate::object::js_to_property_key(property) };
        // A symbol names no column.
        if let Some(name) = jsvalue_string_content(key)
            && !names.contains(&name)
        {
            names.push(name);
        }
    }
    Some(names)
}

/// The own enumerable string keys of `value`, as `Object.keys` lists them.
fn own_key_names(value: f64) -> Vec<String> {
    if is_key(value) {
        return Vec::new();
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let keys = scope.root_raw_const_ptr(crate::object::js_object_keys_value(value));
    let key_at = |i| keys.with_const_ptr(|keys| crate::array::js_array_get_f64(keys, i));
    (0..keys.with_const_ptr(crate::array::js_array_length))
        .filter_map(|i| jsvalue_string_content(key_at(i)))
        .collect()
}

/// `object[name]`, or `None` when `name` is not an own property.
fn own_property(object: &crate::gc::RuntimeHandle<'_>, name: &str) -> Option<f64> {
    let scope = crate::gc::RuntimeHandleScope::new();
    let key = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
    let key = scope.root_nanbox_f64(crate::value::js_nanbox_string(key as i64));
    let owned = crate::object::js_object_has_own(object.get_nanbox_f64(), key.get_nanbox_f64());
    // For a native handle that answers only for keys the program added; its
    // built-in ones (`StringDecoder.encoding`) are in the key list alone.
    let listed = || {
        JSValue::from_bits(object.get_nanbox_u64()).is_handle()
            && own_key_names(object.get_nanbox_f64())
                .iter()
                .any(|key| key == name)
    };
    (crate::value::js_is_truthy(owned) != 0 || listed())
        .then(|| crate::value::js_dyn_index_get(object.get_nanbox_f64(), key.get_nanbox_f64()))
}

/// `object[name]`.
fn property(object: &crate::gc::RuntimeHandle<'_>, name: &str) -> f64 {
    let key = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
    let key = crate::value::js_nanbox_string(key as i64);
    crate::value::js_dyn_index_get(object.get_nanbox_f64(), key)
}

/// A row that has columns: any object or function, but no primitive.
fn is_row_object(value: f64) -> bool {
    if is_key(value) {
        return true;
    }
    let value = JSValue::from_bits(value.to_bits());
    value.is_reference() && !crate::symbol::is_registered_symbol(value.reference_payload())
}

/// Node's walk of a table of rows: one line per own key of `data`, one column
/// per key of its rows, and a `Values` column for the rows that are primitives.
/// With `properties` the columns are those names, whatever the rows are.
/// Reading or formatting a cell can run a getter or an inspect hook that moves
/// `data` and its rows.
fn table_of_rows(data: &crate::gc::RuntimeHandle<'_>, properties: Option<Vec<String>>) {
    let indices = own_key_names(data.get_nanbox_f64());
    let mut columns: Vec<(String, Vec<(usize, String)>)> = Vec::new();
    let mut column_of = std::collections::HashMap::new();
    let mut values = Vec::new();
    for (line, index) in indices.iter().enumerate() {
        let scope = crate::gc::RuntimeHandleScope::new();
        let row = scope.root_nanbox_f64(property(data, index));
        let is_object = is_row_object(row.get_nanbox_f64());
        if !is_object && properties.is_none() {
            values.push((line, format_table_cell(row.get_nanbox_f64())));
            continue;
        }
        let names = properties
            .clone()
            .unwrap_or_else(|| own_key_names(row.get_nanbox_f64()));
        for name in names {
            let column = *column_of.entry(name.clone()).or_insert_with(|| {
                columns.push((name.clone(), Vec::new()));
                columns.len() - 1
            });
            if !is_object {
                continue;
            }
            if let Some(cell) = own_property(&row, &name) {
                columns[column].1.push((line, format_table_cell(cell)));
            }
        }
    }
    // Node keeps the columns as an object's keys: index keys first, ascending.
    crate::cold_sort::sort_by_key(&mut columns, |(name, _)| {
        crate::object::canonical_array_index(name).map_or(u64::MAX, u64::from)
    });
    if !values.is_empty() {
        columns.push(("Values".to_string(), values));
    }

    let mut headers = vec!["(index)".to_string()];
    let mut rows: Vec<Vec<String>> = indices
        .into_iter()
        .map(|index| {
            let mut row = vec![String::new(); columns.len() + 1];
            row[0] = index;
            row
        })
        .collect();
    for (column, (name, cells)) in columns.into_iter().enumerate() {
        headers.push(name);
        for (line, cell) in cells {
            rows[line][column + 1] = cell;
        }
    }
    render_table(&headers, &rows);
}

/// A Map's or Set's table. Its entries are read before any of them is
/// formatted, so a hook that adds one on each call does not extend it.
fn table_of_entries(entry_headers: &[&str], entries: &[Vec<crate::gc::RuntimeHandle<'_>>]) {
    let mut headers = vec!["(iteration index)".to_string()];
    headers.extend(entry_headers.iter().map(|header| header.to_string()));
    let rows: Vec<Vec<String>> = entries
        .iter()
        .enumerate()
        .map(|(i, entry)| {
            let mut row = vec![i.to_string()];
            row.extend(entry.iter().map(|v| format_table_cell(v.get_nanbox_f64())));
            row
        })
        .collect();
    render_table(&headers, &rows);
}

#[unsafe(no_mangle)]
pub extern "C" fn js_console_table_with_properties(value: f64, properties: f64) {
    unsafe {
        let is_array = crate::array::js_array_is_array(properties);
        if !JSValue::from_bits(properties.to_bits()).is_undefined()
            && crate::value::js_is_truthy(is_array) == 0
        {
            crate::fs::validate::throw_received_type_error(
                "The \"properties\" argument must be an instance of Array. Received ",
                properties,
            );
        }
        let jsval = JSValue::from_bits(value.to_bits());
        let kind = crate::builtins::arithmetic::classify_value_typeof(value);
        if !jsval.is_reference() && !is_key(value)
            || matches!(kind, ValueTypeofTag::Function | ValueTypeofTag::Symbol)
        {
            // Only an object has a table.
            js_console_log_dynamic(value);
            return;
        }
        let scope = crate::gc::RuntimeHandleScope::new();
        let data = scope.root_nanbox_f64(value);
        let only_properties = table_properties_from_value(properties);
        let value = data.get_nanbox_f64();
        let jsval = JSValue::from_bits(value.to_bits());
        if jsval.is_handle() {
            // An id, not an address: nothing below may read it.
            table_of_rows(&data, only_properties);
            return;
        }
        if is_key(value) {
            table_of_rows(&data, only_properties);
            return;
        }
        let raw_addr = jsval.as_pointer::<u8>() as usize;
        let is_typed_array =
            crate::typedarray_hook_slots::lookup_typed_array_kind(raw_addr).is_some();
        let is_view = is_typed_array || crate::buffer::is_uint8_view_buffer(raw_addr);
        if is_view && only_properties.is_some() {
            table_of_rows(&data, only_properties);
            return;
        }
        if is_typed_array {
            let ta = raw_addr as *const crate::typedarray_hook_slots::TypedArrayHeader;
            let length = crate::typedarray_hook_slots::js_typed_array_length(ta).max(0) as usize;
            let headers = vec!["(index)".to_string(), "Values".to_string()];
            let mut rows: Vec<Vec<String>> = Vec::with_capacity(length);
            for i in 0..length {
                rows.push(vec![
                    i.to_string(),
                    format_table_cell(crate::typedarray_hook_slots::js_typed_array_get(
                        ta, i as i32,
                    )),
                ]);
            }
            render_table(&headers, &rows);
            return;
        }
        if is_view {
            let buf = raw_addr as *const crate::buffer::BufferHeader;
            let length = crate::buffer::store::length(buf as usize);
            let headers = vec!["(index)".to_string(), "Values".to_string()];
            let mut rows: Vec<Vec<String>> = Vec::with_capacity(length);
            for i in 0..length {
                rows.push(vec![
                    i.to_string(),
                    crate::buffer::js_buffer_get(buf, i as i32).to_string(),
                ]);
            }
            render_table(&headers, &rows);
            return;
        }
        let gc_type = get_gc_type(value);

        if crate::gc_type_is_array!(gc_type) || crate::gc_type_is_object!(gc_type) {
            table_of_rows(&data, only_properties);
        } else if gc_type == crate::gc::GC_TYPE_MAP || crate::map::is_registered_map(raw_addr) {
            let map = raw_addr as *const crate::map::MapHeader;
            let entries: Vec<_> = (0..crate::map::js_map_size(map))
                .map(|i| {
                    let key = crate::collection_hook_slots::js_map_entry_key_at(map, i);
                    let value = crate::map::js_map_entry_value_at(map, i);
                    scope.root_nanbox_f64_slice(&[key, value])
                })
                .collect();
            table_of_entries(&["Key", "Values"], &entries);
        } else if crate::set::is_registered_set(raw_addr) {
            let set = raw_addr as *const crate::set::SetHeader;
            let entries: Vec<_> = (0..crate::set::js_set_size(set))
                .map(|i| {
                    scope.root_nanbox_f64_slice(&[crate::collection_hook_slots::js_set_value_at(
                        set, i,
                    )])
                })
                .collect();
            table_of_entries(&["Values"], &entries);
        } else {
            // A Date, a RegExp or an Error: its own keys, usually none.
            table_of_rows(&data, only_properties);
        }
    }
}

#[cfg(test)]
mod sso_tests_1781 {
    use super::*;

    /// #1781: a string of up to 5 bytes is an inline SSO value.
    #[test]
    fn format_table_cell_quotes_sso_string() {
        let v = JSValue::try_short_string(b"abc").expect("SSO");
        assert_eq!(format_table_cell(f64::from_bits(v.bits())), "'abc'");
        // empty SSO string renders as ''
        let empty = JSValue::try_short_string(b"").expect("SSO");
        assert_eq!(format_table_cell(f64::from_bits(empty.bits())), "''");
    }
}
