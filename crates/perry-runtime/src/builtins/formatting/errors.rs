//! `util.inspect` formatting for native Errors and ordinary-layout Error
//! subclasses.

use super::*;

unsafe fn string_header_to_string(ptr: *mut StringHeader, fallback: &str) -> String {
    if ptr.is_null() {
        return fallback.to_string();
    }
    let len = (*ptr).byte_len as usize;
    let data = (ptr as *const u8).add(std::mem::size_of::<StringHeader>());
    let bytes = std::slice::from_raw_parts(data, len);
    std::str::from_utf8(bytes).unwrap_or(fallback).to_string()
}

unsafe fn format_error_headline(error_ptr: *const crate::error::ErrorHeader) -> String {
    let scope = crate::gc::RuntimeHandleScope::new();
    let error_h = scope.root_raw_const_ptr(error_ptr);
    let own_name_h = error_h
        .with_const_ptr::<crate::error::ErrorHeader, _>(|error_ptr| {
            crate::node_submodules::error_user_prop(error_ptr as usize, "name")
        })
        .map(|value| scope.root_nanbox_f64(value));
    let (own_message_h, _) = error_h.across_const::<crate::error::ErrorHeader, _>(|| {
        error_h
            .with_const_ptr::<crate::error::ErrorHeader, _>(|error_ptr| {
                crate::node_submodules::error_user_prop(error_ptr as usize, "message")
            })
            .map(|value| scope.root_nanbox_f64(value))
    });
    let (code, error_ptr) = error_h.across_const::<crate::error::ErrorHeader, _>(|| {
        error_h.with_const_ptr::<crate::error::ErrorHeader, _>(|error_ptr| {
            crate::node_submodules::error_code_for_error(error_ptr)
        })
    });
    let display_part = |value: Option<&crate::gc::RuntimeHandle<'_>>,
                        header: *mut StringHeader,
                        fallback: &str| {
        value
            .and_then(|handle| jsvalue_string_content(handle.get_nanbox_f64()))
            .unwrap_or_else(|| string_header_to_string(header, fallback))
    };
    // `ErrorHeader.name` is internal backing storage for the inherited
    // Error-family prototype value. An explicit `error.name = ...` is an own
    // expando and must drive inspection without being redundantly printed as
    // a body property (#9440).
    let mut name_str = display_part(own_name_h.as_ref(), (*error_ptr).name, "Error");
    if let Some(code) = code {
        name_str = format!("{name_str} [{code}]");
    }
    let message_str = display_part(own_message_h.as_ref(), (*error_ptr).message, "");
    if message_str.is_empty() {
        name_str
    } else {
        format!("{}: {}", name_str, message_str)
    }
}

unsafe fn format_error_stack_frame(error_ptr: *const crate::error::ErrorHeader) -> Option<String> {
    // #9486 made Error stacks lazy: `ErrorHeader.stack` stays null until the
    // first observable read materializes the captured frame payload. Inspect
    // is one of those reads. Looking at the slot directly made Errors with a
    // cause or AggregateError.errors print a standalone `{` where Node keeps
    // it attached to the final stack line.
    let stack_ptr = crate::error::materialize_error_stack(error_ptr.cast_mut());
    let stack = string_header_to_string(stack_ptr, "");
    stack
        .lines()
        .skip(1)
        .find(|line| !line.trim().is_empty())
        .map(str::to_string)
}

unsafe fn format_error_array(arr_ptr: *const crate::array::ArrayHeader, depth: usize) -> String {
    if arr_ptr.is_null() {
        return "[]".to_string();
    }
    let arr_ptr = crate::array::clean_arr_ptr(arr_ptr);
    if arr_ptr.is_null() || (*arr_ptr).length == 0 {
        return "[]".to_string();
    }
    // The same entries (hole runs included) as any inspected Array, one per
    // line; a sparse Array's far elements come from its named layout.
    let scope = crate::gc::RuntimeHandleScope::new();
    let arr = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(arr_ptr as i64));
    let parts = super::value_repr::array_entries(&arr, depth, |elem| {
        super::value_repr::ArrayEntry::new(format_jsvalue_for_json(elem, depth + 1), false)
    });
    let mut out = String::from("[");
    for part in parts {
        out.push('\n');
        out.push_str("    ");
        out.push_str(&part.text);
    }
    out.push('\n');
    out.push_str("  ]");
    out
}

pub(super) unsafe fn format_error_value(
    error_ptr: *const crate::error::ErrorHeader,
    depth: usize,
) -> String {
    match circular::enter(error_ptr as usize) {
        Err(back_edge) => back_edge,
        Ok(()) => circular::finish(format_error_body(error_ptr, depth)),
    }
}

/// Whether the program neither wrote, defined nor deleted the Error's `stack`.
unsafe fn has_captured_stack(error_ptr: *const crate::error::ErrorHeader) -> bool {
    let has_slot = crate::error::js_error_has_builtin_own_property(error_ptr.cast_mut(), "stack");
    // Every own property and descriptor of the program's is in that bag.
    if crate::object::cell_expando_get(error_ptr as usize).is_none() {
        return has_slot;
    }
    if !has_slot {
        // Deleted, and perhaps captured again.
        return crate::error::has_captured_subclass_stack(error_ptr as usize);
    }
    let key = f64::from_bits(JSValue::string_ptr(crate::string::static_key_atom(b"stack")).bits());
    crate::object::is_builtin_error_stack(crate::value::js_nanbox_pointer(error_ptr as i64), key)
        || crate::error::has_captured_subclass_stack(error_ptr as usize)
}

/// The properties of an Error that Node lists also when they are not enumerable.
pub(super) const WRAPPED: [&str; 2] = ["cause", "errors"];

/// An Error with a `stack` of the program's, and its other properties.
unsafe fn format_written_stack(error: &crate::gc::RuntimeHandle<'_>, depth: usize) -> String {
    let scope = crate::gc::RuntimeHandleScope::new();
    let ptr = || {
        crate::value::js_nanbox_get_pointer(error.get_nanbox_f64())
            as *const crate::error::ErrorHeader
    };
    let class_name = string_header_to_string((*ptr()).name, "Error");
    let stack = super::error_stack::written_stack(error, &class_name, depth);
    let show_hidden = inspect_settings().show_hidden;
    let props: Vec<_> = crate::node_submodules::error_user_props(ptr() as usize)
        .into_iter()
        .map(|(key, _)| key)
        .filter(|key| show_hidden || !stack.hides(key))
        .collect();
    let lists_errors = !stack.is_tag_only && super::error_stack::lists_errors(error);
    let mut parts = Vec::new();
    // Node lists these also when they are not enumerable, last.
    let mut wrapped = WRAPPED.map(|_| None);
    for key in &props {
        let name = scope.root_nanbox_f64(crate::value::boxed_text::create_string_f64(key));
        let has_own =
            crate::object::js_object_has_own(error.get_nanbox_f64(), name.get_nanbox_f64());
        if crate::value::js_is_truthy(has_own) == 0 {
            // The name of a symbol key.
            continue;
        }
        let is_enumerable = crate::object::own_property_is_enumerable(
            error.get_nanbox_f64(),
            name.get_nanbox_f64(),
        );
        let wrapped = if is_enumerable || show_hidden {
            None
        } else {
            let at = WRAPPED.iter().position(|it| it == key);
            let is_listed = !stack.is_tag_only && (key != "errors" || lists_errors);
            let Some(at) = at.filter(|_| is_listed) else {
                continue;
            };
            Some(&mut wrapped[at])
        };
        let shown = match crate::object::get_accessor_descriptor(ptr() as usize, key) {
            Some(accessor) => format_accessor_property(accessor, error.get_nanbox_f64(), depth),
            None => {
                let (owner, key) = (error.get_nanbox_f64(), name.get_nanbox_f64());
                let value = crate::object::js_object_get_property_key(owner, key);
                format_jsvalue_for_json(value, depth + 1)
            }
        };
        let entry = property_entry(key, is_enumerable, &shown);
        match wrapped {
            Some(wrapped) => *wrapped = Some(entry),
            None => parts.push(entry),
        }
    }
    parts.extend(super::symbol_entries(error, depth));
    for (key, entry) in WRAPPED.into_iter().zip(wrapped) {
        if entry.is_some() {
            parts.extend(entry);
            continue;
        }
        if stack.is_tag_only || props.iter().any(|listed| listed == key) {
            continue;
        }
        if let Some(value) = crate::error::builtin_slot_value(ptr().cast_mut(), key) {
            let shown = format_jsvalue_for_json(value, depth + 1);
            parts.push(property_entry(key, false, &shown));
        }
    }
    if parts.is_empty() {
        circular::finish_without_reference();
    }
    props_body(stack.text, parts, depth, 1)
}

unsafe fn format_error_body(error_ptr: *const crate::error::ErrorHeader, depth: usize) -> String {
    // Headline lookup consults the ordinary expando bag and may allocate.
    // Keep the native Error live and re-read its address for every later slot.
    let scope = crate::gc::RuntimeHandleScope::new();
    let error_h = scope.root_raw_const_ptr(error_ptr);
    if !has_captured_stack(error_ptr) {
        let error = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(error_ptr as i64));
        return format_written_stack(&error, depth);
    }
    let headline = error_h.with_const_ptr::<crate::error::ErrorHeader, _>(|error_ptr| {
        format_error_headline(error_ptr)
    });
    let mut props_keep = crate::gc::RootedSlice::new();
    let props: Vec<_> = error_h
        .with_const_ptr::<crate::error::ErrorHeader, _>(|error_ptr| {
            crate::node_submodules::error_user_props(error_ptr as usize)
        })
        .into_iter()
        .filter(|(key, _)| !["cause", "errors", "name", "stack"].contains(&key.as_str()))
        .map(|(key, value)| (key, scope.root_nanbox_f64(value).held(&mut props_keep)))
        .collect();
    let mut entries: Vec<(String, String)> = props
        .into_iter()
        .map(|(key, value)| {
            let addr = error_h.with_const_ptr::<crate::error::ErrorHeader, _>(|e| e as usize);
            let value = if let Some(acc) = crate::object::get_accessor_descriptor(addr, &key) {
                let receiver = crate::value::js_nanbox_pointer(addr as i64);
                format_accessor_property(acc, receiver, depth)
            } else {
                format_jsvalue_for_json(value.get_nanbox_f64(), depth + 1)
            };
            (key, value)
        })
        .collect();

    let cause =
        error_h.with_const_ptr::<crate::error::ErrorHeader, _>(|error_ptr| (*error_ptr).cause);
    if !crate::value::JSValue::from_bits(cause.to_bits()).is_undefined() {
        entries.push((
            "[cause]".to_string(),
            format_jsvalue_for_json(cause, depth + 1),
        ));
    }

    let errors =
        error_h.with_const_ptr::<crate::error::ErrorHeader, _>(|error_ptr| (*error_ptr).errors);
    if !errors.is_null() {
        entries.push((
            "[errors]".to_string(),
            format_error_array(errors, depth + 1),
        ));
    }

    if entries.is_empty() {
        return headline;
    }

    let mut out = headline;
    if let Some(frame) = error_h.with_const_ptr::<crate::error::ErrorHeader, _>(|error_ptr| {
        format_error_stack_frame(error_ptr)
    }) {
        out.push('\n');
        out.push_str(&frame);
        out.push_str(" {");
    } else {
        out.push_str("\n{");
    }

    let last = entries.len().saturating_sub(1);
    for (idx, (label, value)) in entries.into_iter().enumerate() {
        out.push('\n');
        out.push_str("  ");
        out.push_str(&label);
        out.push_str(": ");
        out.push_str(&value);
        if idx != last {
            out.push(',');
        }
    }
    out.push('\n');
    out.push('}');
    out
}

/// Build Node's Error headline for a user class whose instances use the
/// ordinary object layout. The class registry supplies the Error-family
/// prototype name; own `message` and explicitly assigned `name` values come
/// from the instance slots (#9440).
pub(super) unsafe fn format_error_subclass_headline(
    obj_ptr: *const crate::object::ObjectHeader,
    class_id: u32,
    class_name: &str,
) -> (String, *const crate::object::ObjectHeader) {
    // String coercion below can collect. Keep both the receiver and the two
    // values which can participate in the headline live across either
    // conversion, and return the receiver's refreshed address to the caller.
    let scope = crate::gc::RuntimeHandleScope::new();
    let obj_h = scope.root_raw_const_ptr(obj_ptr);
    let keys = obj_h.with_const_ptr::<crate::object::ObjectHeader, _>(|obj_ptr| {
        crate::object::object_keys(obj_ptr)
    });
    let mut own_name: Option<f64> = None;
    let mut own_message: Option<f64> = None;
    if !keys.is_null() {
        let len = keys.count();
        for index in 0..len {
            let key = keys.get(index);
            if !key.is_string() {
                continue;
            }
            let mut short = [0u8; crate::value::SHORT_STRING_MAX_LEN];
            let key = crate::string::js_string_key_bytes(key, &mut short);
            if key == Some(b"name") {
                own_name = Some(obj_h.with_const_ptr::<crate::object::ObjectHeader, _>(
                    |obj_ptr| crate::object::key_attrs::object_slot_data_f64(obj_ptr, index),
                ));
            } else if key == Some(b"message") {
                own_message = Some(obj_h.with_const_ptr::<crate::object::ObjectHeader, _>(
                    |obj_ptr| crate::object::key_attrs::object_slot_data_f64(obj_ptr, index),
                ));
            }
        }
    }

    let own_name_h = own_name.map(|value| scope.root_nanbox_f64(value));
    let own_message_h = own_message.map(|value| scope.root_nanbox_f64(value));
    // The string coercions below can collect; compute the headline inside
    // `across_const` so the receiver address handed back is re-read afterwards.
    let (headline, obj_ptr) = obj_h.across_const::<crate::object::ObjectHeader, _>(|| {
        let value_string = |value: &crate::gc::RuntimeHandle<'_>, fallback: &str| {
            let value = value.get_nanbox_f64();
            let js = JSValue::from_bits(value.to_bits());
            if js.is_undefined() {
                return fallback.to_string();
            }
            jsvalue_string_content(value).unwrap_or_else(|| {
                let string = crate::value::js_jsvalue_to_string(value);
                string_header_to_string(string, fallback)
            })
        };
        let prototype_name = crate::object::builtin_error_prototype_name(class_id);
        let name = own_name_h
            .as_ref()
            .map(|value| value_string(value, prototype_name))
            .unwrap_or_else(|| prototype_name.to_string());
        let message = own_message_h
            .as_ref()
            .map(|value| value_string(value, ""))
            .unwrap_or_default();
        let display_name = if own_name_h.is_none() && class_name != name {
            format!("{class_name} [{name}]")
        } else {
            name
        };
        if display_name.is_empty() {
            message
        } else if message.is_empty() {
            display_name
        } else {
            format!("{display_name}: {message}")
        }
    });
    (headline, obj_ptr)
}
