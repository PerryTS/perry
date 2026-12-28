//! Serialization through internal operations, never the object's storage:
//! a Proxy (its traps) and an Error cell (own properties in the exotic
//! property bag, not an ObjectHeader). SerializeJSONObject reads such an
//! object only through EnumerableOwnProperties / the PropertyList, [[Get]]
//! and the toJSON lookup, in every mode (compact, indent, replacer function,
//! property list).

use super::*;

/// Run SerializeJSONProperty's toJSON lookup on a proxy. Even a missing
/// method is observable through `get`, so pass that verdict to the value walk,
/// keyed by the proxy's address after the lookup (its `get` trap can move it).
pub(super) unsafe fn to_json(value: f64) -> ToJson<f64> {
    let Some(ptr) = extract_pointer(value.to_bits()) else {
        return ToJson::Absent(value);
    };
    let scope = crate::gc::RuntimeHandleScope::new();
    let receiver = scope.root_nanbox_f64(value);
    match object_get_to_json(ptr) {
        ToJson::Called(result) => {
            // A `toJSON` that returned its own receiver: that walk must not
            // look it up again.
            let live = receiver.get_nanbox_f64();
            if result.to_bits() == live.to_bits() {
                TO_JSON_RESOLVED_FOR.with(|c| c.set((live.to_bits() & POINTER_MASK) as usize));
            }
            ToJson::Called(result)
        }
        ToJson::Absent(live) => {
            TO_JSON_RESOLVED_FOR.with(|c| c.set(live as usize));
            ToJson::Absent(f64::from_bits(make_pointer_bits(live)))
        }
    }
}

#[derive(Clone, Copy)]
pub(super) enum Replacer<'a> {
    None,
    Function(*const crate::ClosureHeader),
    Keys(&'a [Vec<u8>]),
}

/// The object kinds whose members are read through internal operations.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Members {
    /// A Proxy: `ownKeys`/`getOwnPropertyDescriptor` and `get` traps.
    Proxy,
    /// An Error cell (`GC_TYPE_ERROR`): own properties live in the exotic
    /// property bag (`io_error::attach_fs_error_props`, user expandos);
    /// `name`/`message`/`toJSON` may be inherited.
    Error,
    /// A typed array, Buffer, ArrayBuffer or DataView.
    View,
}

/// Whether the plain writers of `ptr`, one of [`Members::View`], miss
/// something: they only know its bytes.
#[inline]
pub(super) unsafe fn view_has_own_names(ptr: *const u8) -> bool {
    !crate::buffer::store::bag(ptr as usize).is_null()
        && !crate::buffer::buffer_own_prop_names(ptr as usize).is_empty()
}

/// Serialize a typed array, Buffer, ArrayBuffer or DataView by its properties
/// when it has some of its own, or when a replacer sees them. `false` leaves it
/// to the writer of its bytes.
pub(super) unsafe fn try_stringify_view(
    ptr: *const u8,
    buf: &mut String,
    indent: &str,
    depth: usize,
    replacer: Replacer<'_>,
    prepared: bool,
) -> bool {
    if matches!(replacer, Replacer::None) && !view_has_own_names(ptr) {
        return false;
    }
    stringify_members(
        f64::from_bits(make_pointer_bits(ptr)),
        Members::View,
        buf,
        indent,
        depth,
        replacer,
        prepared,
    );
    true
}

/// Dispatch a proxy before the native-handle rejection in the ordinary walks.
/// `prepared` means toJSON and the function replacer have already run.
pub(super) unsafe fn try_stringify(
    value: f64,
    buf: &mut String,
    indent: &str,
    depth: usize,
    replacer: Replacer<'_>,
    prepared: bool,
) -> bool {
    if crate::proxy_hooks::proxy_is_proxy(value) == 0 {
        return false;
    }
    stringify_members(
        value,
        Members::Proxy,
        buf,
        indent,
        depth,
        replacer,
        prepared,
    );
    true
}

/// Serialize an Error cell (the caller read `GC_TYPE_ERROR` from its header):
/// an ordinary object to JSON, whose own enumerable properties (an fs error's
/// `errno`/`code`/`syscall`/`path`, user expandos) and inherited `toJSON`
/// are visible only through internal operations.
pub(super) unsafe fn stringify_error(
    value: f64,
    buf: &mut String,
    indent: &str,
    depth: usize,
    replacer: Replacer<'_>,
    prepared: bool,
) {
    stringify_members(
        value,
        Members::Error,
        buf,
        indent,
        depth,
        replacer,
        prepared,
    );
}

unsafe fn stringify_members(
    value: f64,
    members: Members,
    buf: &mut String,
    indent: &str,
    depth: usize,
    replacer: Replacer<'_>,
    prepared: bool,
) {
    check_stringify_nesting_depth(depth);
    let scope = crate::gc::RuntimeHandleScope::new();
    let receiver = scope.root_nanbox_f64(value);
    let replacer_root = match replacer {
        Replacer::Function(f) => Some(scope.root_raw_const_ptr(f)),
        _ => None,
    };
    let resolved =
        TO_JSON_RESOLVED_FOR.with(|c| c.replace(0)) == (value.to_bits() & POINTER_MASK) as usize;
    let suppressed = SUPPRESS_NEXT_TO_JSON.with(|c| c.replace(false));
    if !prepared && !resolved && !suppressed {
        let receiver_ptr = (receiver.get_nanbox_f64().to_bits() & POINTER_MASK) as *const u8;
        let looked_up = if members == Members::View {
            super::stringify::call_to_json(receiver.get_nanbox_f64())
        } else {
            object_get_to_json(receiver_ptr)
        };
        if let ToJson::Called(result) = looked_up {
            // The caller's `replacer` is the pre-lookup address; its root is live.
            match replacer_root.as_ref() {
                Some(root) => root.with_const_ptr(|f: *const crate::ClosureHeader| {
                    emit_prepared(result, buf, indent, depth, Replacer::Function(f))
                }),
                None => emit_prepared(result, buf, indent, depth, replacer),
            }
            return;
        }
    }
    // The lookup can have run a getter or trap and moved the proxy: from here
    // on it is read from its root, never as the `value` the caller passed.
    let value = receiver.get_nanbox_f64();
    let id = (value.to_bits() & POINTER_MASK) as usize;
    if members == Members::Proxy && crate::proxy_hooks::proxy_wraps_callable(value) {
        buf.push_str("null");
        return;
    }
    let is_array =
        members == Members::Proxy && crate::array::js_array_is_array(value).to_bits() == TAG_TRUE;
    if STRINGIFY_STACK.with(|s| s.borrow().contains(&id)) {
        let msg = "Converting circular structure to JSON";
        let key = crate::js_string_from_bytes(msg.as_ptr(), msg.len() as u32);
        crate::exception::throw_core(crate::error::CoreError::type_error(key));
    }
    STRINGIFY_STACK.with(|s| s.borrow_mut().push(id));

    let mut keys = crate::gc::RootedValues::new(&scope);
    let len = if is_array {
        let key = crate::string::canonical_key(b"length");
        // `canonical_key` can allocate: the proxy is read from its root after it.
        let length =
            crate::object::native_get::get_by_canonical_key(receiver.get_nanbox_f64(), key);
        let number = crate::builtins::js_number_coerce(length);
        // LengthOfArrayLike / ToLength, including a trapped length.
        if number.is_nan() || number <= 0.0 {
            0
        } else {
            number.floor().min(9_007_199_254_740_991.0) as u64
        }
    } else {
        match replacer {
            Replacer::Keys(names) => {
                for name in names {
                    let key = crate::js_string_from_bytes(name.as_ptr(), name.len() as u32);
                    keys.push(nanbox_string_f64(key));
                }
            }
            _ if members == Members::Error => {
                // EnumerableOwnProperties: the same enumeration `Object.keys`
                // reads on an error, snapshotted before any value Get.
                // The Error's address, read from its root at the call.
                let names = crate::object::exotic_expando::exotic_own_keys(
                    crate::object::exotic_expando::ExoticKind::Error,
                    (receiver.get_nanbox_f64().to_bits() & POINTER_MASK) as usize,
                    true,
                );
                for name in names {
                    let key = crate::js_string_from_bytes(name.as_ptr(), name.len() as u32);
                    keys.push(nanbox_string_f64(key));
                }
            }
            _ => {
                // EnumerableOwnProperties snapshots keys and descriptors before
                // any value Get; this also validates ownKeys trap invariants.
                let names = if members == Members::View {
                    let ptr = (receiver.get_nanbox_f64().to_bits() & POINTER_MASK) as *const u8;
                    let names = if crate::buffer::is_non_indexed_buffer_view(ptr as usize) {
                        crate::typedarray_props::named_keys(ptr as usize)
                    } else {
                        crate::object::js_object_keys_value(receiver.get_nanbox_f64())
                    };
                    f64::from_bits(make_pointer_bits(names as *const u8))
                } else {
                    crate::proxy_hooks::proxy_enum_own_keys(receiver.get_nanbox_f64())
                };
                let names = scope.root_nanbox_f64(names);
                let arr =
                    (names.get_nanbox_f64().to_bits() & POINTER_MASK) as *const crate::ArrayHeader;
                for i in 0..(*arr).length {
                    keys.push(f64::from_bits(crate::array::js_array_get(arr, i).bits()));
                }
            }
        }
        keys.len() as u64
    };
    buf.push(if is_array { '[' } else { '{' });
    let mut first = true;
    for i in 0..len {
        let member_scope = crate::gc::RuntimeHandleScope::new();
        let key = if is_array {
            let index = i.to_string();
            nanbox_string_f64(crate::js_string_from_bytes(
                index.as_ptr(),
                index.len() as u32,
            ))
        } else {
            keys.get(i as usize)
        };
        let key = member_scope.root_nanbox_f64(key);
        let member = match members {
            Members::Proxy => {
                crate::proxy_hooks::proxy_get(receiver.get_nanbox_f64(), key.get_nanbox_f64())
            }
            Members::Error | Members::View => crate::proxy::js_reflect_get(
                receiver.get_nanbox_f64(),
                key.get_nanbox_f64(),
                receiver.get_nanbox_f64(),
            ),
        };
        let member = super::replacer::apply_to_json_keyed(member, key.get_nanbox_f64());
        let member = member_scope.root_nanbox_f64(member);
        let member = match replacer_root.as_ref() {
            Some(root) => root.with_const_ptr(|f: *const crate::ClosureHeader| {
                super::replacer::call_replacer(
                    f,
                    key.get_nanbox_f64(),
                    member.get_nanbox_f64(),
                    receiver.get_nanbox_f64(),
                )
            }),
            None => member.get_nanbox_f64(),
        };
        // The replacer result is the value emitted below; keep it rooted across
        // the key write and any allocation in the emit.
        let member = member_scope.root_nanbox_f64(member);
        let member_bits = member.get_nanbox_f64();
        if !is_array && omitted(member_bits) {
            continue;
        }
        if !first {
            buf.push(',');
        }
        first = false;
        newline(buf, indent, depth + 1);
        if !is_array {
            stringify_value(key.get_nanbox_f64(), TYPE_UNKNOWN, buf);
            buf.push(':');
            if !indent.is_empty() {
                buf.push(' ');
            }
        }
        let member = member.get_nanbox_f64();
        match replacer_root.as_ref() {
            Some(root) => root.with_const_ptr(|f: *const crate::ClosureHeader| {
                emit_prepared(member, buf, indent, depth + 1, Replacer::Function(f))
            }),
            None => emit_prepared(member, buf, indent, depth + 1, replacer),
        }
    }
    if !first {
        newline(buf, indent, depth);
    }
    buf.push(if is_array { ']' } else { '}' });
    STRINGIFY_STACK.with(|s| s.borrow_mut().pop());
}

unsafe fn omitted(value: f64) -> bool {
    value.to_bits() == TAG_UNDEFINED
        || is_symbol_value(value.to_bits())
        || crate::proxy::is_callable_function(value)
}

unsafe fn emit_prepared(
    value: f64,
    buf: &mut String,
    indent: &str,
    depth: usize,
    replacer: Replacer<'_>,
) {
    if omitted(value) {
        buf.push_str("null");
        return;
    }
    if try_stringify(value, buf, indent, depth, replacer, true) {
        return;
    }
    match replacer {
        Replacer::Function(f) => {
            if !super::replacer::write_replaced_scalar(buf, value) {
                super::replacer::dispatch_pointer_with_replacer(
                    extract_pointer(value.to_bits()).unwrap(),
                    value,
                    f,
                    buf,
                    indent,
                    depth,
                );
            }
        }
        Replacer::Keys(keys) => super::replacer::stringify_value_with_array_replacer(
            value,
            keys,
            buf,
            indent,
            depth,
            !indent.is_empty(),
        ),
        Replacer::None => {
            arm_to_json_result_guard(value);
            if indent.is_empty() {
                super::stringify::stringify_value_depth(value, TYPE_UNKNOWN, buf, depth as u32);
            } else {
                super::replacer::stringify_value_pretty(value, TYPE_UNKNOWN, buf, indent, depth);
            }
            SUPPRESS_NEXT_TO_JSON.with(|c| c.set(false));
        }
    }
}

fn newline(buf: &mut String, indent: &str, depth: usize) {
    if !indent.is_empty() {
        buf.push('\n');
        for _ in 0..depth {
            buf.push_str(indent);
        }
    }
}

#[cfg(test)]
#[path = "stringify_error_tests.rs"]
mod stringify_error_tests;
