//! Serialization through internal operations, never the object's storage:
//! a Proxy (its traps) and an Error, a Map, a Set or a Promise (own properties in
//! the exotic property bag, not an ObjectHeader). SerializeJSONObject reads such an
//! object only through EnumerableOwnProperties / the PropertyList, [[Get]]
//! and the toJSON lookup, in every mode (compact, indent, replacer function,
//! property list).

use super::*;

/// Run SerializeJSONProperty's toJSON lookup on a proxy, on a view or on a cell
/// with a property bag. The holder runs it, once, before it writes the member's key.
/// Even a missing method is observable through `get` or a getter, so pass that
/// verdict to the value walk, keyed by the value's address after the lookup
/// (user code can move it).
pub(super) unsafe fn to_json(value: f64) -> ToJson<f64> {
    let Some(ptr) = extract_pointer(value.to_bits()) else {
        return ToJson::Absent(value);
    };
    let scope = crate::gc::RuntimeHandleScope::new();
    let receiver = scope.root_nanbox_f64(value);
    let is_view = super::replacer::is_buffer_family(ptr);
    // Its payload is no address that a heap pointer can be built from.
    let is_id = is_native_id(value);
    // A verdict that no walk takes would answer for a later occurrence of the
    // value. The bytes of a view without properties of its own have their own
    // writer, and a callable proxy has no JSON text.
    let is_walked = if is_view {
        view_has_own_names(ptr)
    } else {
        !crate::proxy_hooks::proxy_wraps_callable(value)
    };
    let hand_over = |live: usize| {
        if is_walked {
            TO_JSON_RESOLVED_FOR.with(|c| c.set(live));
        }
    };
    let looked_up = if is_view || is_id {
        super::stringify::call_to_json(value)
    } else {
        object_get_to_json(ptr)
    };
    match looked_up {
        ToJson::Called(result) => {
            // A `toJSON` that returned its own receiver: that walk must not
            // look it up again.
            let live = receiver.get_nanbox_f64();
            if result.to_bits() == live.to_bits() {
                hand_over((live.to_bits() & POINTER_MASK) as usize);
            }
            ToJson::Called(result)
        }
        ToJson::Absent(live) => {
            hand_over(live as usize);
            ToJson::Absent(if is_id {
                value
            } else {
                f64::from_bits(make_pointer_bits(live))
            })
        }
    }
}

/// [`to_json`] for the cell with a property bag at `ptr`, the payload of `value`.
pub(super) unsafe fn bagged_to_json(value: f64, ptr: *const u8) -> ToJson<f64> {
    if to_json_provably_absent(ptr) {
        TO_JSON_RESOLVED_FOR.with(|c| c.set(ptr as usize));
        return ToJson::Absent(value);
    }
    to_json(value)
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
    /// An Error, a Map, a Set or a Promise: own properties live in the exotic
    /// property bag (`io_error::attach_fs_error_props`, user expandos);
    /// `name`/`message`/`toJSON` may be inherited.
    Bag,
    /// A typed array, Buffer, ArrayBuffer or DataView.
    View,
}

/// Can the Map, the Set or the Promise at `ptr` have no `toJSON`: it has none of
/// its own, its [[Prototype]] is the intrinsic one, and neither that prototype
/// nor `%Object.prototype%` was written? `false` for every other cell: the
/// lookup answers. Allocates nothing.
///
/// # Safety
/// `ptr` is a live cell.
pub(super) unsafe fn to_json_provably_absent(ptr: *const u8) -> bool {
    use crate::object::builtin_proto::{BuiltinProto, pristine};
    use crate::object::exotic_expando::{ExoticKind, value_lookup};
    let (kind, family) = match gc_obj_type(ptr) {
        crate::gc::GC_TYPE_MAP => (ExoticKind::Map, BuiltinProto::Map),
        crate::gc::GC_TYPE_SET => (ExoticKind::Set, BuiltinProto::Set),
        crate::gc::GC_TYPE_PROMISE => (ExoticKind::Promise, BuiltinProto::Promise),
        _ => return false,
    };
    // An own key and an own [[Prototype]] both live in the cell's record.
    let no_record = || {
        crate::object::cell_meta::cell_meta_slot(ptr as usize).is_some_and(|slot| (*slot).is_null())
    };
    pristine(family)
        && (no_record()
            || crate::object::prototype_chain::object_static_prototype(ptr as usize).is_none()
                && value_lookup(kind, ptr as usize, "toJSON").is_none())
}

/// Is `obj_type` a cell whose members [`stringify_bagged`] reads?
pub(super) fn keeps_properties_in_bag(obj_type: u8) -> bool {
    matches!(
        obj_type,
        crate::gc::GC_TYPE_ERROR
            | crate::gc::GC_TYPE_MAP
            | crate::gc::GC_TYPE_SET
            | crate::gc::GC_TYPE_PROMISE
    )
}

/// Whether the plain writers of `ptr`, one of [`Members::View`], miss
/// something: they only know its bytes.
#[inline]
pub(super) unsafe fn view_has_own_names(ptr: *const u8) -> bool {
    !crate::buffer::store::bag(ptr as usize).is_null()
        && !crate::buffer::buffer_own_prop_names(ptr as usize).is_empty()
}

/// Serialize a typed array, Buffer, ArrayBuffer or DataView by its properties
/// when it has some of its own, or when a replacer sees them. So is one whose
/// `toJSON` was looked up: the getter can have deleted the last of them, and the
/// writer of a Buffer's bytes would apply the inherited `toJSON`. `false` leaves
/// it to the writer of its bytes.
pub(super) unsafe fn try_stringify_view(
    ptr: *const u8,
    buf: &mut String,
    indent: &str,
    depth: usize,
    replacer: Replacer<'_>,
    prepared: bool,
) -> bool {
    if matches!(replacer, Replacer::None)
        && !view_has_own_names(ptr)
        && TO_JSON_RESOLVED_FOR.with(|c| c.get()) != ptr as usize
    {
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

/// A native id, which has no heap layout to probe. A Proxy is a heap cell.
#[inline]
pub(super) fn is_native_id(value: f64) -> bool {
    crate::value::JSValue::from_bits(value.to_bits()).is_handle()
}

/// The `toJSON` that the class of a native id gives it. The ordinary read of an
/// id finds a native method before one that a subclass overrides it with.
/// `None` for any other value, and for an id with an own `toJSON` or no class.
pub(super) unsafe fn subclass_to_json(
    value: f64,
    key: *const crate::string::StringHeader,
) -> Option<f64> {
    if !is_native_id(value) {
        return None;
    }
    let id = (value.to_bits() & POINTER_MASK) as usize;
    if crate::object::handle_expando::handle_expando_has(id as i64, "toJSON") {
        return None;
    }
    let prototype = crate::object::prototype_chain::object_static_prototype(id)?;
    if !JSValue::from_bits(prototype).is_pointer() {
        return None;
    }
    let key = f64::from_bits(crate::value::nanbox_string_key(key).to_bits());
    let method = crate::proxy::js_reflect_get(f64::from_bits(prototype), key, value);
    (!JSValue::from_bits(method.to_bits()).is_undefined()).then_some(method)
}

/// Write what the `toJSON` of the native id `value` returns. `false` when it has
/// none or it has run: the caller writes `null`.
unsafe fn stringify_native_id(value: f64, buf: &mut String, indent: &str, depth: usize) -> bool {
    let id = (value.to_bits() & POINTER_MASK) as usize;
    let resolved = TO_JSON_RESOLVED_FOR.with(|c| c.replace(0)) == id;
    let suppressed = SUPPRESS_NEXT_TO_JSON.with(|c| c.replace(false));
    if resolved || suppressed {
        return false;
    }
    let ToJson::Called(result) = super::stringify::call_to_json(value) else {
        return false;
    };
    emit_prepared(result, buf, indent, depth, Replacer::None);
    true
}

/// Dispatch a proxy before the native-handle rejection in the ordinary walks.
/// `prepared` means toJSON and the function replacer have already run; every
/// caller with a replacer has run them.
pub(super) unsafe fn try_stringify(
    value: f64,
    buf: &mut String,
    indent: &str,
    depth: usize,
    replacer: Replacer<'_>,
    prepared: bool,
) -> bool {
    if crate::proxy_hooks::proxy_is_proxy(value) == 0 {
        return !prepared && is_native_id(value) && stringify_native_id(value, buf, indent, depth);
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

/// Serialize an Error, a Map, a Set or a Promise (the caller read its type from
/// its header): an ordinary object to JSON, whose own enumerable properties (an fs error's
/// `errno`/`code`/`syscall`/`path`, user expandos) and inherited `toJSON`
/// are visible only through internal operations.
pub(super) unsafe fn stringify_bagged(
    value: f64,
    buf: &mut String,
    indent: &str,
    depth: usize,
    replacer: Replacer<'_>,
    prepared: bool,
) {
    let addr = (value.to_bits() & POINTER_MASK) as usize;
    let resolved = TO_JSON_RESOLVED_FOR.with(|c| c.replace(0)) == addr;
    let suppressed = SUPPRESS_NEXT_TO_JSON.with(|c| c.replace(false));
    let prepared = prepared || resolved || suppressed || to_json_provably_absent(addr as *const u8);
    // No added property: only a list of keys can still read an inherited one.
    if prepared
        && !matches!(replacer, Replacer::Keys(_))
        && crate::object::cell_expando_get(addr).is_none()
    {
        buf.push_str("{}");
        return;
    }
    stringify_members(value, Members::Bag, buf, indent, depth, replacer, prepared);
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
            _ if members == Members::Bag => {
                // EnumerableOwnProperties: the same enumeration `Object.keys`
                // reads on the value, snapshotted before any value Get.
                // The value's address, read from its root at the call.
                let names = crate::object::exotic_expando::exotic_expando_kind_of_value(
                    receiver.get_nanbox_f64(),
                )
                .map(|(addr, kind)| {
                    crate::object::exotic_expando::exotic_own_keys(kind, addr, true)
                })
                .unwrap_or_default();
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
            Members::Bag | Members::View => crate::proxy::js_reflect_get(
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
            end_to_json_verdict();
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

#[cfg(test)]
#[path = "stringify_bagged_tests.rs"]
mod stringify_bagged_tests;
