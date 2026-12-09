//! Structured-clone hooks for a native host's own serializer (WP9 workers).
//!
//! A native embedder (Blink in perry-chromium) serializes `postMessage`
//! payloads into its own wire format. Plain objects, arrays, strings and
//! binary data are reachable through the generic host ABI; the platform
//! objects with internal slots that HTML's StructuredSerializeInternal clones
//! are not: Date, RegExp, Map, Set, Error and the primitive wrappers. These
//! functions read and rebuild exactly those internal slots, without running
//! author code (no getters, no `valueOf`), and allocate rebuilt values in the
//! current (entered) realm like any other intrinsic birth.

use crate::value::{JSValue, POINTER_MASK, POINTER_TAG, TAG_MASK, TAG_UNDEFINED};

/// `perry_host_structured_kind_v1` results.
pub const STRUCTURED_NONE: u32 = 0;
pub const STRUCTURED_DATE: u32 = 1;
pub const STRUCTURED_REGEXP: u32 = 2;
pub const STRUCTURED_MAP: u32 = 3;
pub const STRUCTURED_SET: u32 = 4;
pub const STRUCTURED_ERROR: u32 = 5;
pub const STRUCTURED_BOOLEAN_OBJECT: u32 = 6;
pub const STRUCTURED_NUMBER_OBJECT: u32 = 7;
pub const STRUCTURED_STRING_OBJECT: u32 = 8;
pub const STRUCTURED_BIGINT_OBJECT: u32 = 9;

const CLASS_ID_BOXED_NUMBER: u32 = 0xFFFF_00D0;
const CLASS_ID_BOXED_STRING: u32 = 0xFFFF_00D1;
const CLASS_ID_BOXED_BOOLEAN: u32 = 0xFFFF_00D2;
const CLASS_ID_BOXED_BIGINT: u32 = 0xFFFF_00D3;

fn pointer_of(bits: u64) -> Option<usize> {
    if bits & TAG_MASK != POINTER_TAG {
        return None;
    }
    let addr = (bits & POINTER_MASK) as usize;
    // Under a native host every managed payload is host-registered; the plain
    // runtime (its own collector) reads the GC header of a plausible address.
    if crate::gc::host_active() {
        return crate::gc::host_owns_payload(addr).then_some(addr);
    }
    crate::value::addr_class::is_plausible_heap_addr(addr).then_some(addr)
}

/// A string value the host can own: an immutable executable-image string has
/// no RuntimeHeap owner, so it is copied into a managed string (identity of a
/// string primitive is unobservable). Every other value is returned as is.
fn host_owned(bits: u64) -> u64 {
    if bits & TAG_MASK != crate::value::STRING_TAG {
        return bits;
    }
    let header = (bits & POINTER_MASK) as *const crate::StringHeader;
    if header.is_null() || crate::gc::host_owns_payload(header as usize) {
        return bits;
    }
    unsafe {
        let len = (*header).byte_len as usize;
        let bytes = std::slice::from_raw_parts(crate::string::string_data(header), len).to_vec();
        JSValue::string_ptr(crate::string::js_string_from_bytes(
            bytes.as_ptr(),
            bytes.len() as u32,
        ))
        .bits()
    }
}

/// The internal-slot family of `bits`, or `STRUCTURED_NONE`.
#[unsafe(no_mangle)]
pub extern "C" fn perry_host_structured_kind_v1(bits: u64) -> u32 {
    let Some(addr) = pointer_of(bits) else {
        return STRUCTURED_NONE;
    };
    unsafe {
        let Some(header) = crate::value::addr_class::try_read_gc_header(addr) else {
            return STRUCTURED_NONE;
        };
        match header.obj_type {
            crate::gc::GC_TYPE_DATE_CELL => return STRUCTURED_DATE,
            crate::gc::GC_TYPE_MAP if crate::map::is_registered_map(addr) => return STRUCTURED_MAP,
            crate::gc::GC_TYPE_SET if crate::set::is_registered_set(addr) => return STRUCTURED_SET,
            crate::gc::GC_TYPE_ERROR => {
                let err = addr as *const crate::error::ErrorHeader;
                // DOMException is a platform object (its host serializes it).
                if crate::event_target_hook_slots::is_dom_exception_error(err) {
                    return STRUCTURED_NONE;
                }
                return STRUCTURED_ERROR;
            }
            crate::gc::GC_TYPE_OBJECT => {}
            _ => return STRUCTURED_NONE,
        }
    }
    if crate::regex::regexp_data_of(f64::from_bits(bits)).is_some() {
        return STRUCTURED_REGEXP;
    }
    match crate::builtins::boxed_primitive_payload(f64::from_bits(bits)) {
        Some((CLASS_ID_BOXED_BOOLEAN, _)) => STRUCTURED_BOOLEAN_OBJECT,
        Some((CLASS_ID_BOXED_NUMBER, _)) => STRUCTURED_NUMBER_OBJECT,
        Some((CLASS_ID_BOXED_STRING, _)) => STRUCTURED_STRING_OBJECT,
        Some((CLASS_ID_BOXED_BIGINT, _)) => STRUCTURED_BIGINT_OBJECT,
        _ => STRUCTURED_NONE,
    }
}

/// A Date's [[DateValue]] (a time value or NaN).
#[unsafe(no_mangle)]
pub extern "C" fn perry_host_structured_date_value_v1(bits: u64) -> f64 {
    assert_eq!(perry_host_structured_kind_v1(bits), STRUCTURED_DATE);
    unsafe { (*((bits & POINTER_MASK) as *const crate::date::DateCell)).ts }
}

/// A new Date with [[DateValue]] `time` (already a time value or NaN).
#[unsafe(no_mangle)]
pub extern "C" fn perry_host_structured_date_new_v1(time: f64) -> u64 {
    crate::date::alloc_date_cell(time).to_bits()
}

/// A RegExp's [[OriginalSource]] and [[OriginalFlags]] strings.
#[unsafe(no_mangle)]
pub extern "C" fn perry_host_structured_regexp_parts_v1(
    bits: u64,
    source: *mut u64,
    flags: *mut u64,
) -> bool {
    if perry_host_structured_kind_v1(bits) != STRUCTURED_REGEXP
        || source.is_null()
        || flags.is_null()
    {
        return false;
    }
    unsafe {
        let (pattern, flag_text) = crate::regex::regexp_source_and_flags(
            (bits & POINTER_MASK) as *const crate::regex::RegExpHeader,
        );
        let empty = || crate::string::js_string_from_bytes(std::ptr::null(), 0) as *const _;
        let source_bits = JSValue::string_ptr(pattern.unwrap_or_else(empty) as *mut _).bits();
        let flags_bits = JSValue::string_ptr(flag_text.unwrap_or_else(empty) as *mut _).bits();
        let scope = crate::gc::RuntimeHandleScope::new();
        let source_root = scope.root_nanbox_u64(host_owned(source_bits));
        *flags = host_owned(flags_bits);
        *source = source_root.get_nanbox_u64();
    }
    true
}

/// `new RegExp(source, flags)` from a clone's original source and flags.
/// Status 1 carries the thrown SyntaxError (an invalid source cannot come from
/// a genuine RegExp, but the host's wire input is validated here too).
#[cfg(feature = "regex-engine")]
#[unsafe(no_mangle)]
pub extern "C" fn perry_host_structured_regexp_new_v1(
    source: u64,
    flags: u64,
) -> super::host_objects::HostObjectResult {
    super::global_this::host_core_intrinsics::completion(
        super::global_this::host_core_intrinsics::protected(|| {
            let re = crate::regex::js_regexp_new(
                (source & POINTER_MASK) as *const _,
                (flags & POINTER_MASK) as *const _,
            );
            f64::from_bits(JSValue::pointer(re as *const u8).bits())
        }),
    )
}

/// A Map's live entries (`[k0, v0, k1, v1, ...]`) or a Set's values, in
/// insertion order, as a new Array. Reads the table; runs no author code.
#[unsafe(no_mangle)]
pub extern "C" fn perry_host_structured_collection_entries_v1(bits: u64) -> u64 {
    let kind = perry_host_structured_kind_v1(bits);
    assert!(kind == STRUCTURED_MAP || kind == STRUCTURED_SET);
    let scope = crate::gc::RuntimeHandleScope::new();
    let source = scope.root_nanbox_u64(bits);
    let array = scope.root_raw_mut_ptr(crate::array::js_array_alloc(0) as *mut u8);
    unsafe {
        if kind == STRUCTURED_MAP {
            let mut i = 0usize;
            loop {
                let map = (source.get_nanbox_u64() & POINTER_MASK) as *const crate::map::MapHeader;
                if i >= (*map).used as usize {
                    break;
                }
                let slots = (*map).entries as *const u64;
                let key = *slots.add(2 * i);
                let value = *slots.add(2 * i + 1);
                i += 1;
                if key == crate::map::MAP_HOLE_KEY_BITS {
                    continue;
                }
                let value = scope.root_nanbox_u64(value);
                let key = host_owned(key);
                let pushed = crate::array::js_array_push_f64(
                    array.get_raw_mut_ptr() as *mut _,
                    f64::from_bits(key),
                );
                array.set_raw_mut_ptr(pushed as *mut u8);
                let value = host_owned(value.get_nanbox_u64());
                let pushed = crate::array::js_array_push_f64(
                    array.get_raw_mut_ptr() as *mut _,
                    f64::from_bits(value),
                );
                array.set_raw_mut_ptr(pushed as *mut u8);
            }
        } else {
            let mut i = 0usize;
            loop {
                let set = (source.get_nanbox_u64() & POINTER_MASK) as *const crate::set::SetHeader;
                if i >= (*set).used as usize {
                    break;
                }
                let value = *((*set).elements as *const u64).add(i);
                i += 1;
                if value == crate::set::SET_HOLE_VALUE_BITS {
                    continue;
                }
                let value = host_owned(value);
                let pushed = crate::array::js_array_push_f64(
                    array.get_raw_mut_ptr() as *mut _,
                    f64::from_bits(value),
                );
                array.set_raw_mut_ptr(pushed as *mut u8);
            }
        }
        JSValue::pointer(array.get_raw_mut_ptr() as *const u8).bits()
    }
}

/// A new empty Map (`kind` 3) or Set (`kind` 4).
#[unsafe(no_mangle)]
pub extern "C" fn perry_host_structured_collection_new_v1(kind: u32) -> u64 {
    match kind {
        STRUCTURED_MAP => JSValue::pointer(crate::map::js_map_alloc(8) as *const u8).bits(),
        STRUCTURED_SET => JSValue::pointer(crate::set::js_set_alloc(8) as *const u8).bits(),
        _ => panic!("perry_host_structured_collection_new_v1: kind {kind}"),
    }
}

/// Map.prototype.set / Set.prototype.add semantics on a collection the host
/// created (no author code). Returns the (possibly relocated) collection.
#[unsafe(no_mangle)]
pub extern "C" fn perry_host_structured_collection_add_v1(
    collection: u64,
    key: u64,
    value: u64,
) -> u64 {
    match perry_host_structured_kind_v1(collection) {
        STRUCTURED_MAP => JSValue::pointer(crate::map::js_map_set(
            (collection & POINTER_MASK) as *mut _,
            f64::from_bits(key),
            f64::from_bits(value),
        ) as *const u8)
        .bits(),
        STRUCTURED_SET => JSValue::pointer(crate::set::js_set_add(
            (collection & POINTER_MASK) as *mut _,
            f64::from_bits(key),
        ) as *const u8)
        .bits(),
        kind => panic!("perry_host_structured_collection_add_v1: kind {kind}"),
    }
}

/// An Error's serializable state: its error kind name (the
/// `[[Prototype]]`-independent name the runtime recorded at birth: Error,
/// EvalError, RangeError, ReferenceError, SyntaxError, TypeError, URIError,
/// AggregateError), its own message if it has one, and its formatted stack.
/// Strings are returned as boxed string bits; absent ones as undefined.
#[unsafe(no_mangle)]
pub extern "C" fn perry_host_structured_error_parts_v1(
    bits: u64,
    name: *mut u64,
    message: *mut u64,
    stack: *mut u64,
) -> bool {
    if perry_host_structured_kind_v1(bits) != STRUCTURED_ERROR
        || name.is_null()
        || message.is_null()
        || stack.is_null()
    {
        return false;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let root = scope.root_nanbox_u64(bits);
    unsafe {
        // The stack text is formatted on first read (allocates).
        let formatted = crate::error::js_error_get_stack(
            (root.get_nanbox_u64() & POINTER_MASK) as *mut crate::error::ErrorHeader,
        );
        let stack_root = scope.root_nanbox_u64(if formatted.is_null() {
            TAG_UNDEFINED
        } else {
            host_owned(JSValue::string_ptr(formatted).bits())
        });
        let err = (root.get_nanbox_u64() & POINTER_MASK) as *const crate::error::ErrorHeader;
        let name_bits = if (*err).name.is_null() {
            let text = b"Error";
            JSValue::string_ptr(crate::string::js_string_from_bytes(
                text.as_ptr(),
                text.len() as u32,
            ))
            .bits()
        } else {
            JSValue::string_ptr((*err).name as *mut _).bits()
        };
        let name_root = scope.root_nanbox_u64(host_owned(name_bits));
        let err = (root.get_nanbox_u64() & POINTER_MASK) as *const crate::error::ErrorHeader;
        *message = if (*err).flags & crate::error::ERROR_FLAG_HAS_MESSAGE != 0
            && !(*err).message.is_null()
        {
            host_owned(JSValue::string_ptr((*err).message as *mut _).bits())
        } else {
            TAG_UNDEFINED
        };
        *name = name_root.get_nanbox_u64();
        *stack = stack_root.get_nanbox_u64();
    }
    true
}

/// A new Error of the kind named by `name` (unknown names make an Error),
/// with `message` (undefined: no own message) and, when a string, `stack`.
#[unsafe(no_mangle)]
pub extern "C" fn perry_host_structured_error_new_v1(name: u64, message: u64, stack: u64) -> u64 {
    // The Error stores its message and stack as StringHeaders. An inline
    // (SSO) string has none: materialize it, and root the copy before the
    // next allocation, rather than read it as "not a string".
    let heap_string = |bits: u64| {
        if JSValue::from_bits(bits).is_short_string() {
            let header = crate::string::js_string_materialize_to_heap(f64::from_bits(bits));
            JSValue::string_ptr(header).bits()
        } else {
            bits
        }
    };
    let scope = crate::gc::RuntimeHandleScope::new();
    let name_root = scope.root_nanbox_u64(name);
    let message_root = scope.root_nanbox_u64(heap_string(message));
    let stack_root = scope.root_nanbox_u64(heap_string(stack));
    unsafe {
        let name_bytes =
            string_bytes(name_root.get_nanbox_u64()).unwrap_or_else(|| b"Error".to_vec());
        let kind = crate::error::error_kind_for_name(&name_bytes);
        let message_ptr = if message_root.get_nanbox_u64() & TAG_MASK == crate::value::STRING_TAG {
            (message_root.get_nanbox_u64() & POINTER_MASK) as *mut crate::string::StringHeader
        } else {
            std::ptr::null_mut()
        };
        let err = crate::error::js_error_new_kind_with_options(
            kind,
            message_ptr,
            f64::from_bits(TAG_UNDEFINED),
        );
        if stack_root.get_nanbox_u64() & TAG_MASK == crate::value::STRING_TAG {
            crate::error::error_set_stack(
                err,
                (stack_root.get_nanbox_u64() & POINTER_MASK) as *mut crate::string::StringHeader,
            );
        }
        JSValue::pointer(err as *const u8).bits()
    }
}

/// An Error's own `cause` (V8 serializes an own data `cause`; the clone gets
/// the cloned value). False when the error has no own cause.
#[unsafe(no_mangle)]
pub extern "C" fn perry_host_structured_error_cause_v1(bits: u64, cause: *mut u64) -> bool {
    if perry_host_structured_kind_v1(bits) != STRUCTURED_ERROR || cause.is_null() {
        return false;
    }
    unsafe {
        let err = (bits & POINTER_MASK) as *const crate::error::ErrorHeader;
        if (*err).flags & crate::error::ERROR_FLAG_HAS_CAUSE == 0 {
            return false;
        }
        *cause = host_owned((*err).cause.to_bits());
    }
    true
}

/// Give a deserialized Error its cloned `cause` (an own data property).
#[unsafe(no_mangle)]
pub extern "C" fn perry_host_structured_error_set_cause_v1(error: u64, cause: u64) {
    assert_eq!(perry_host_structured_kind_v1(error), STRUCTURED_ERROR);
    unsafe {
        crate::error::error_set_cause(
            (error & POINTER_MASK) as *mut crate::error::ErrorHeader,
            f64::from_bits(cause),
        );
    }
}

unsafe fn string_bytes(bits: u64) -> Option<Vec<u8>> {
    if bits & TAG_MASK != crate::value::STRING_TAG {
        return None;
    }
    let ptr = (bits & POINTER_MASK) as *const crate::string::StringHeader;
    let len = (*ptr).byte_len as usize;
    let data = crate::string::string_data(ptr);
    Some(std::slice::from_raw_parts(data, len).to_vec())
}

/// A primitive wrapper's [[BooleanData]]/[[NumberData]]/[[StringData]]/
/// [[BigIntData]] (not `valueOf`).
#[unsafe(no_mangle)]
pub extern "C" fn perry_host_structured_wrapped_primitive_v1(bits: u64) -> u64 {
    match crate::builtins::boxed_primitive_payload(f64::from_bits(bits)) {
        Some((_, payload)) => host_owned(payload.to_bits()),
        None => panic!("perry_host_structured_wrapped_primitive_v1: not a primitive wrapper"),
    }
}

/// ToObject(primitive) for a Boolean, Number, String or BigInt primitive.
#[unsafe(no_mangle)]
pub extern "C" fn perry_host_structured_wrap_primitive_v1(primitive: u64) -> u64 {
    crate::array::native_arraylike_to_object(f64::from_bits(primitive)).to_bits()
}

/// Transfer of an ArrayBuffer by `postMessage` (the host copied its bytes into
/// the message): DetachArrayBuffer(buffer). 1: detached now; 0: not an
/// ArrayBuffer or already detached; 2: it carries a detach key (not
/// transferable, `ArrayBuffer.prototype.transfer` semantics of Wasm memory).
#[unsafe(no_mangle)]
pub extern "C" fn perry_host_structured_detach_array_buffer_v1(bits: u64) -> u32 {
    if bits & TAG_MASK != POINTER_TAG {
        return 0;
    }
    let addr = (bits & POINTER_MASK) as usize;
    if !crate::buffer::is_registered_buffer(addr)
        || !crate::buffer::is_array_buffer(addr)
        || crate::shared_sab::is_shared_sab(addr)
        || crate::buffer::is_detached_buffer(addr)
    {
        return 0;
    }
    if crate::buffer::external::has_detach_key(addr) {
        return 2;
    }
    crate::buffer::detach_array_buffer(addr);
    1
}

/// The description in a DataCloneError ("<description> could not be cloned."),
/// V8's NoSideEffectsToString for the values a structured clone rejects,
/// without running author code: a Symbol's descriptive string, a function's
/// source text (as `Function.prototype.toString` reconstructs it), and
/// `#<Object>` for any other object (a Proxy among them).
#[unsafe(no_mangle)]
pub extern "C" fn perry_host_structured_value_description_v1(bits: u64) -> u64 {
    let text: String = if unsafe { crate::symbol::js_is_symbol(f64::from_bits(bits)) } != 0 {
        let ptr = unsafe { crate::symbol::js_symbol_to_string(f64::from_bits(bits)) };
        return JSValue::string_ptr(ptr as *mut crate::string::StringHeader).bits();
    } else if bits & TAG_MASK == POINTER_TAG
        && crate::closure::is_closure_ptr((bits & POINTER_MASK) as usize)
    {
        crate::node_vm::function_source_for_closure((bits & POINTER_MASK) as usize)
    } else {
        "#<Object>".to_string()
    };
    let ptr = crate::string::js_string_from_bytes(text.as_ptr(), text.len() as u32);
    JSValue::string_ptr(ptr).bits()
}

/// HTML StructuredSerializeInternal's ordinary-object branch for a host-owned
/// object: any regular ordinary-layout object, whatever its class shape.
/// Object-literal shapes (`__AnonShape_*`) and class instances carry a class
/// id, yet the spec serializes them as plain objects of their own enumerable
/// properties (unlike `perry_host_object_is_ordinary_v1`, which is the
/// class-less storage admission). Module namespace objects and declared class
/// prototype objects stay excluded; exotic/special allocation kinds (arrays,
/// binary data, Date/Map/Set/RegExp, closures) are not regular objects.
/// Callers still reject callables and Proxies before asking.
#[unsafe(no_mangle)]
pub extern "C" fn perry_host_object_is_structured_ordinary_v1(receiver: u64) -> bool {
    if receiver >> 48 != 0x7ffd {
        return false;
    }
    let raw = (receiver & 0x0000ffffffffffff) as usize;
    if !crate::gc::host_owns_payload(raw) {
        return false;
    }
    unsafe {
        let header =
            (raw as *const u8).sub(crate::gc::GC_HEADER_SIZE) as *const crate::gc::GcHeader;
        if ((*header).size as usize)
            < crate::gc::GC_HEADER_SIZE + std::mem::size_of::<super::ObjectHeader>()
        {
            return false;
        }
        let object = raw as *const super::ObjectHeader;
        super::object_is_regular(object)
            && !super::shapes::object_shape_descriptor(object).is_some_and(|shape| {
                shape.object_kind == super::shapes::ShapeObjectKind::NativeNamespace
            })
            && super::class_registry::class_id_for_decl_prototype_object(raw).is_none()
    }
}

#[cfg(test)]
#[path = "host_structured_clone_tests.rs"]
mod tests;
