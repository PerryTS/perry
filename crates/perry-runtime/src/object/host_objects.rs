//! Managed native exotic receivers. No handle registry or additional GC roots.
//!
//! Only actual externally owned Object payloads with the NativeHost shape kind
//! dispatch here. The embedder attaches its traced native peer before exposing
//! the object. Callbacks must return exact language results and may not unwind
//! through Rust; language throws are raised only after native scopes return.
use super::ObjectHeader;
use crate::gc::RuntimeHandleScope;
use crate::value::JSValue;

#[repr(C)]
pub struct HostObjectResult {
    pub status: u32, // 0 returned, 1 threw; there is no ordinary-object fallback.
    pub reserved: u32,
    pub bits: u64,
}

/// Presence is independent of attribute truth: absent fields are never defaulted.
#[repr(C)]
pub struct HostPropertyDescriptor {
    pub present: u32, // value=1, writable=2, enumerable=4, configurable=8, get=16, set=32
    pub attributes: u32, // writable=1, enumerable=2, configurable=4
    pub value: u64,
    pub get: u64,
    pub set: u64,
}
type Define = extern "C" fn(u64, u64, *const HostPropertyDescriptor) -> HostObjectResult;

type Get = extern "C" fn(u64, u64, u64) -> HostObjectResult;
type GetOwnDescriptor = extern "C" fn(u64, u64) -> HostObjectResult;
type OwnKeys = extern "C" fn(u64) -> HostObjectResult;
type DefineData = extern "C" fn(u64, u64, u64, u32) -> HostObjectResult;
thread_local! {
    // A process-lifetime code pointer, never a managed value or retaining edge.
    static DEFINE: std::cell::Cell<Option<Define>> = const { std::cell::Cell::new(None) };
    static GET: std::cell::Cell<Option<Get>> = const { std::cell::Cell::new(None) };
    static GET_OWN_DESCRIPTOR: std::cell::Cell<Option<GetOwnDescriptor>> = const { std::cell::Cell::new(None) };
    static OWN_KEYS: std::cell::Cell<Option<OwnKeys>> = const { std::cell::Cell::new(None) };
    static DEFINE_DATA: std::cell::Cell<Option<DefineData>> = const { std::cell::Cell::new(None) };
}

/// Install once on the owning renderer thread, before creating native objects.
#[unsafe(no_mangle)]
pub extern "C" fn perry_host_object_install_get_v2(callback: Option<Get>) -> bool {
    let Some(callback) = callback else {
        return false;
    };
    GET.with(|slot| {
        if let Some(installed) = slot.get() {
            return installed as usize == callback as usize;
        }
        slot.set(Some(callback));
        true
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_host_object_install_get_own_descriptor_v1(
    callback: Option<GetOwnDescriptor>,
) -> bool {
    let Some(callback) = callback else {
        return false;
    };
    GET_OWN_DESCRIPTOR.with(|slot| {
        if let Some(installed) = slot.get() {
            return installed as usize == callback as usize;
        }
        slot.set(Some(callback));
        true
    })
}

// Both Object and Reflect descriptor entry points reach this path. The native
// receiver is already an object; perform ToPropertyKey once here for Object,
// retaining Symbol identity and UTF-16 strings. Reflect has already converted
// its key; converting a primitive PropertyKey again executes no author code.
pub(crate) fn get_own_descriptor(receiver: f64, key: f64) -> Option<f64> {
    if !perry_host_object_is_v1(receiver.to_bits()) {
        return None;
    }
    let callback = GET_OWN_DESCRIPTOR
        .with(|slot| slot.get())
        .expect("native own descriptor operation not installed");
    let scope = RuntimeHandleScope::new();
    let receiver = scope.root_nanbox_f64(receiver);
    let input_key = scope.root_nanbox_f64(key);
    let key = unsafe {
        root_native_property_key(
            &scope,
            super::js_to_property_key(input_key.get_nanbox_f64()),
        )
    };
    let result = callback(receiver.get_nanbox_u64(), key.get_nanbox_u64());
    assert_eq!(result.reserved, 0);
    assert!(result.status <= 1);
    let value = scope.root_nanbox_u64(result.bits);
    if result.status == 0 {
        assert!(
            result.bits == crate::value::TAG_UNDEFINED
                || unsafe { super::value_is_object_like(value.get_nanbox_f64()) },
            "native own descriptor must return an object or undefined"
        );
    }
    let value = value.get_nanbox_f64();
    drop(scope);
    if result.status == 1 {
        crate::exception::throw_open(value);
    }
    Some(value)
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_host_object_install_own_keys_v1(callback: Option<OwnKeys>) -> bool {
    let Some(callback) = callback else {
        return false;
    };
    OWN_KEYS.with(|slot| {
        if let Some(installed) = slot.get() {
            return installed as usize == callback as usize;
        }
        slot.set(Some(callback));
        true
    })
}

pub(crate) fn boxed_native_object(receiver: *const ObjectHeader) -> Option<f64> {
    let raw = native_object(receiver)? as u64;
    Some(f64::from_bits(crate::value::POINTER_TAG | raw))
}

fn push(root: &crate::gc::RuntimeHandle<'_>, value: f64) {
    let array = (root.get_nanbox_u64() & crate::value::POINTER_MASK) as *mut crate::ArrayHeader;
    let grown = crate::array::js_array_push_f64(array, value);
    root.set_nanbox_u64(crate::value::POINTER_TAG | grown as u64);
}

/// Native peers can retain a boxed JS string only when `RuntimeHeap::Find`
/// owns its allocation. Codegen property atoms may instead live in Perry's
/// static atom image, so copy those strings into the managed heap before they
/// cross the C++ binding boundary. Copy the bytes before allocating because a
/// dynamic atom may itself move during the allocation.
pub(crate) unsafe fn root_native_property_key<'scope>(
    scope: &'scope RuntimeHandleScope,
    key: f64,
) -> crate::gc::RuntimeHandle<'scope> {
    let key = scope.root_nanbox_f64(key);
    let bits = key.get_nanbox_u64();
    if bits & crate::value::TAG_MASK == crate::value::STRING_TAG {
        let header = (bits & crate::value::POINTER_MASK) as *const crate::StringHeader;
        if !header.is_null() && crate::string::is_property_atom(header) {
            let len = (*header).byte_len as usize;
            let bytes =
                std::slice::from_raw_parts(crate::string::string_data(header), len).to_vec();
            let owned = crate::string::js_string_from_bytes(bytes.as_ptr(), bytes.len() as u32);
            return scope.root_nanbox_f64(crate::value::js_nanbox_string(owned as i64));
        }
    }
    key
}

/// Root a value crossing into a Blink native callback. Managed strings keep
/// their existing identity and are rooted in place; immutable executable
/// image strings have no RuntimeHeap owner, so copy them before C++ attempts
/// to retain a cppgc edge. String identity is unobservable for JS primitives.
pub unsafe fn root_native_callback_value<'scope>(
    scope: &'scope RuntimeHandleScope,
    value: f64,
) -> crate::gc::RuntimeHandle<'scope> {
    let value = scope.root_nanbox_f64(value);
    let bits = value.get_nanbox_u64();
    if bits & crate::value::TAG_MASK != crate::value::STRING_TAG {
        return value;
    }
    let header = (bits & crate::value::POINTER_MASK) as *const crate::StringHeader;
    if header.is_null() || crate::gc::host_owns_payload(header as usize) {
        return value;
    }
    let len = (*header).byte_len as usize;
    let bytes = std::slice::from_raw_parts(crate::string::string_data(header), len).to_vec();
    let owned = crate::string::js_string_from_bytes(bytes.as_ptr(), bytes.len() as u32);
    let owned = scope.root_nanbox_f64(crate::value::js_nanbox_string(owned as i64));
    if std::env::var_os("PERRY_DISPATCH_DIAG").is_some() {
        eprintln!(
            "[native callback string] copied image string in=0x{bits:016x} out=0x{:016x}",
            owned.get_nanbox_u64()
        );
    }
    owned
}

// One native [[OwnPropertyKeys]] call, copied into a rooted snapshot before
// returning or invoking any per-key descriptor operation. The caller cannot
// mutate the peer's internal list through Reflect's returned array. Strings
// preserve UTF-16 contents; Symbols preserve identity. No ordinary key sorting.
// Modes: 0 all, 1 strings, 2 symbols. The peer supplies unique PropertyKeys.
pub(crate) fn own_keys(receiver: f64, mode: u32) -> Option<f64> {
    if !perry_host_object_is_v1(receiver.to_bits()) {
        return None;
    }
    Some(own_keys_native(receiver, mode))
}

/// [`own_keys`] for a receiver already proved native. A peer with no
/// [[OwnPropertyKeys]], or whose answer is not a list of unique String and
/// Symbol keys, is a TypeError (as a Proxy `ownKeys` trap's would be); a
/// throwing peer throws its own reason. Never a panic.
pub(crate) fn own_keys_native(receiver: f64, mode: u32) -> f64 {
    assert!(mode <= 2);
    let Some(callback) = OWN_KEYS.with(|slot| slot.get()) else {
        super::throw_object_type_error(b"Native object has no [[OwnPropertyKeys]]");
    };
    let scope = RuntimeHandleScope::new();
    let receiver = scope.root_nanbox_f64(receiver);
    let result = callback(receiver.get_nanbox_u64());
    assert_eq!(result.reserved, 0);
    assert!(result.status <= 1);
    let source = scope.root_nanbox_u64(result.bits);
    if result.status == 1 {
        let reason = source.get_nanbox_f64();
        drop(scope);
        crate::exception::throw_open(reason);
    }
    let output = scope.root_nanbox_u64(crate::value::TAG_UNDEFINED);
    let failure: Option<&'static [u8]> = 'keys: {
        if crate::array::js_array_is_array(source.get_nanbox_f64()).to_bits()
            != crate::value::TAG_TRUE
        {
            break 'keys Some(b"Native [[OwnPropertyKeys]] did not return a list");
        }
        let count = crate::array::js_array_length(
            (source.get_nanbox_u64() & crate::value::POINTER_MASK) as *const crate::ArrayHeader,
        );
        output
            .set_nanbox_u64(crate::value::POINTER_TAG | crate::array::js_array_alloc(count) as u64);
        let key = scope.root_nanbox_u64(crate::value::TAG_UNDEFINED);
        let mut strings = std::collections::HashSet::new();
        let mut symbols = std::collections::HashSet::new();
        for index in 0..count {
            key.set_nanbox_u64(
                crate::array::js_array_get(
                    (source.get_nanbox_u64() & crate::value::POINTER_MASK)
                        as *const crate::ArrayHeader,
                    index,
                )
                .bits(),
            );
            let symbol = unsafe { crate::symbol::js_is_symbol(key.get_nanbox_f64()) != 0 };
            if symbol {
                if !symbols.insert(key.get_nanbox_u64()) {
                    break 'keys Some(b"Native [[OwnPropertyKeys]] returned a duplicate key");
                }
            } else {
                if !JSValue::from_bits(key.get_nanbox_u64()).is_any_string() {
                    break 'keys Some(b"Native [[OwnPropertyKeys]] returned a non-PropertyKey");
                }
                key.set_nanbox_f64(unsafe { super::js_to_property_key(key.get_nanbox_f64()) });
                let string = crate::value::js_get_string_pointer_unified(key.get_nanbox_f64())
                    as *const crate::StringHeader;
                let string_root = scope.root_raw_const_ptr(string);
                let (length, units) =
                    string_root.with_const_ptr::<crate::StringHeader, _>(|string| {
                        let length = crate::string::js_string_length(string);
                        assert!(length <= i32::MAX as u32);
                        let units: Vec<u16> = (0..length)
                            .map(|i| crate::string::js_string_char_code_at(string, i as i32) as u16)
                            .collect();
                        (length, units)
                    });
                if !strings.insert(units) {
                    break 'keys Some(b"Native [[OwnPropertyKeys]] returned a duplicate key");
                }
            }
            if mode == 0 || (mode == 1 && !symbol) || (mode == 2 && symbol) {
                push(&output, key.get_nanbox_f64());
            }
        }
        None
    };
    let output = output.get_nanbox_f64();
    if let Some(message) = failure {
        drop(scope);
        super::throw_object_type_error(message);
    }
    output
}

// EnumerableOwnProperties. Check each current descriptor immediately before
// its Get; do not pre-filter the entire list before running value getters.
// Modes: 0 keys, 1 values, 2 entries. Snapshot the key list exactly once.
pub(crate) fn enumerable(receiver: f64, mode: u32) -> Option<f64> {
    if !perry_host_object_is_v1(receiver.to_bits()) {
        return None;
    }
    Some(enumerable_native(receiver, mode))
}

/// [`enumerable`] for a receiver already proved native (`boxed_native_object`):
/// its key list's errors are [`own_keys_native`]'s TypeErrors.
pub(crate) fn enumerable_native(receiver: f64, mode: u32) -> f64 {
    assert!(mode <= 2);
    let scope = RuntimeHandleScope::new();
    let receiver = scope.root_nanbox_f64(receiver);
    let keys = scope.root_nanbox_f64(own_keys_native(receiver.get_nanbox_f64(), 0));
    let output =
        scope.root_nanbox_u64(crate::value::POINTER_TAG | crate::array::js_array_alloc(0) as u64);
    let key = scope.root_nanbox_u64(crate::value::TAG_UNDEFINED);
    let desc = scope.root_nanbox_u64(crate::value::TAG_UNDEFINED);
    let value = scope.root_nanbox_u64(crate::value::TAG_UNDEFINED);
    let count = crate::array::js_array_length(
        (keys.get_nanbox_u64() & crate::value::POINTER_MASK) as *const crate::ArrayHeader,
    );
    let name = crate::string::js_string_from_bytes(b"enumerable".as_ptr(), 10);
    let name = scope.root_nanbox_u64(crate::value::STRING_TAG | name as u64);
    for index in 0..count {
        key.set_nanbox_u64(
            crate::array::js_array_get(
                (keys.get_nanbox_u64() & crate::value::POINTER_MASK) as *const crate::ArrayHeader,
                index,
            )
            .bits(),
        );
        if !JSValue::from_bits(key.get_nanbox_u64()).is_any_string() {
            continue;
        }
        desc.set_nanbox_f64(super::js_object_get_own_property_descriptor(
            receiver.get_nanbox_f64(),
            key.get_nanbox_f64(),
        ));
        if desc.get_nanbox_u64() == crate::value::TAG_UNDEFINED {
            continue;
        }
        let enumerable = crate::proxy::js_reflect_get(
            desc.get_nanbox_f64(),
            name.get_nanbox_f64(),
            desc.get_nanbox_f64(),
        );
        if crate::value::js_is_truthy(enumerable) == 0 {
            continue;
        }
        if mode == 0 {
            push(&output, key.get_nanbox_f64());
            continue;
        }
        value.set_nanbox_f64(crate::proxy::js_reflect_get(
            receiver.get_nanbox_f64(),
            key.get_nanbox_f64(),
            receiver.get_nanbox_f64(),
        ));
        if mode == 1 {
            push(&output, value.get_nanbox_f64());
            continue;
        }
        let pair = scope
            .root_nanbox_u64(crate::value::POINTER_TAG | crate::array::js_array_alloc(2) as u64);
        push(&pair, key.get_nanbox_f64());
        push(&pair, value.get_nanbox_f64());
        push(&output, pair.get_nanbox_f64());
    }
    output.get_nanbox_f64()
}

/// Install the native complete-data-descriptor operation on this owning thread.
#[unsafe(no_mangle)]
pub extern "C" fn perry_host_object_install_define_data_v1(callback: Option<DefineData>) -> bool {
    let Some(callback) = callback else {
        return false;
    };
    DEFINE_DATA.with(|slot| {
        if let Some(installed) = slot.get() {
            return installed as usize == callback as usize;
        }
        slot.set(Some(callback));
        true
    })
}

/// The caller has branded and rooted the native receiver. The callback owns
/// Window policy and inner forwarding; no ordinary descriptor fallback occurs.
/// Return exact throws to the caller, which raises only after native scopes exit.
#[unsafe(no_mangle)]
pub extern "C" fn perry_host_object_define_data_v1(
    receiver: u64,
    key: u64,
    value: u64,
    attributes: u32,
) -> HostObjectResult {
    assert!(
        perry_host_object_is_v1(receiver),
        "incompatible native definition receiver"
    );
    assert_eq!(
        key >> 48,
        0x7fff,
        "native property key must be a managed string"
    );
    assert_eq!(attributes & !7, 0);
    let callback = DEFINE_DATA
        .with(|slot| slot.get())
        .expect("native definition not installed");
    let scope = RuntimeHandleScope::new();
    let receiver = scope.root_nanbox_u64(receiver);
    let key = unsafe { root_native_property_key(&scope, f64::from_bits(key)) };
    let value = scope.root_nanbox_u64(value);
    let result = callback(
        receiver.get_nanbox_f64().to_bits(),
        key.get_nanbox_f64().to_bits(),
        value.get_nanbox_f64().to_bits(),
        attributes,
    );
    assert_eq!(result.reserved, 0);
    assert!(result.status <= 1);
    if result.status == 0 {
        assert!(
            matches!(result.bits, 0x7ffc000000000003 | 0x7ffc000000000004),
            "native definition must return a boolean"
        );
    }
    let result_root = scope.root_nanbox_u64(result.bits);
    let bits = result_root.get_nanbox_f64().to_bits();
    drop(scope);
    HostObjectResult {
        status: result.status,
        reserved: 0,
        bits,
    }
}

/// Install full descriptors before exposing native receivers to frontend code.
#[unsafe(no_mangle)]
pub extern "C" fn perry_host_object_install_define_v1(callback: Option<Define>) -> bool {
    let Some(callback) = callback else {
        return false;
    };
    DEFINE.with(|slot| {
        if let Some(installed) = slot.get() {
            return installed as usize == callback as usize;
        }
        slot.set(Some(callback));
        true
    })
}

/// The main descriptor decoder has already performed author-visible reads once.
pub(crate) fn define_decoded(
    receiver: f64,
    key: f64,
    descriptor: &super::DescView<'_>,
) -> Option<bool> {
    if !perry_host_object_is_v1(receiver.to_bits()) {
        return None;
    }
    let scope = RuntimeHandleScope::new();
    let receiver = scope.root_nanbox_f64(receiver);
    let key = unsafe { root_native_property_key(&scope, key) };
    let mut present = 0;
    let mut attributes = 0;
    for (field, mask, attribute) in [
        (super::DESC_VALUE, 1, 0),
        (super::DESC_WRITABLE, 2, 1),
        (super::DESC_ENUMERABLE, 4, 2),
        (super::DESC_CONFIGURABLE, 8, 4),
        (super::DESC_GET, 16, 0),
        (super::DESC_SET, 32, 0),
    ] {
        if descriptor.has(field) {
            present |= mask;
            if attribute != 0 && descriptor.read(field).bits() == crate::value::TAG_TRUE {
                attributes |= attribute;
            }
        }
    }
    let fields = HostPropertyDescriptor {
        present,
        attributes,
        value: descriptor.read(super::DESC_VALUE).bits(),
        get: descriptor.read(super::DESC_GET).bits(),
        set: descriptor.read(super::DESC_SET).bits(),
    };
    let callback = DEFINE
        .with(|slot| slot.get())
        .expect("native descriptor operation not installed");
    let result = callback(receiver.get_nanbox_u64(), key.get_nanbox_u64(), &fields);
    assert_eq!(result.reserved, 0);
    assert!(result.status <= 1);
    let value = scope.root_nanbox_u64(result.bits);
    if result.status == 0 {
        assert!(matches!(
            result.bits,
            crate::value::TAG_FALSE | crate::value::TAG_TRUE
        ));
    }
    let bits = value.get_nanbox_u64();
    drop(scope);
    if result.status == 1 {
        crate::exception::throw_open(f64::from_bits(bits));
    }
    Some(bits == crate::value::TAG_TRUE)
}

/// Allocate real Object storage, then publish a distinct immutable exotic shape.
/// Caller roots the returned value before any subsequent allocating operation.
#[unsafe(no_mangle)]
pub extern "C" fn perry_host_object_new_v1() -> u64 {
    assert!(
        crate::gc::host_active(),
        "native receiver requires the shared heap"
    );
    assert!(
        GET.with(|slot| slot.get().is_some()),
        "native getter not installed"
    );
    let object = super::js_object_alloc(0, 0);
    let scope = RuntimeHandleScope::new();
    let root = scope.root_nanbox_u64(0x7ffd000000000000 | object as u64);
    // Shape metadata is weakly indexed by its keys allocation. A null keys
    // edge can be retired at collection and then rebuilt as Ordinary. Give
    // this empty exotic a real empty keys array, traced by the existing Object
    // scanner, so its semantic kind has precisely the receiver's lifetime.
    let keys = crate::array::js_array_alloc(0);
    let keys_root = scope.root_nanbox_u64(0x7ffd000000000000 | keys as u64);
    unsafe {
        let object = (root.get_nanbox_f64().to_bits() & 0x0000ffffffffffff) as *mut ObjectHeader;
        let keys =
            (keys_root.get_nanbox_f64().to_bits() & 0x0000ffffffffffff) as *mut crate::ArrayHeader;
        super::set_object_keys_with_live(object, super::ObjectKeys::owned(keys), 0);
        assert_ne!(
            super::shapes_native_host::transition_object_shape_to_native_host(object).0,
            0
        );
    }
    root.get_nanbox_f64().to_bits()
}

fn native_object(receiver: *const ObjectHeader) -> Option<*const ObjectHeader> {
    let bits = receiver as u64;
    let raw = match bits >> 48 {
        0 => bits as usize,
        0x7ffd => (bits & 0x0000ffffffffffff) as usize,
        _ => return None,
    };
    // Validate exact live ownership before reading even the header prefix.
    if !crate::gc::host_owns_payload(raw) {
        return None;
    }
    let object = raw as *const ObjectHeader;
    unsafe {
        let header =
            (raw as *const u8).sub(crate::gc::GC_HEADER_SIZE) as *const crate::gc::GcHeader;
        if (*header).obj_type != crate::gc::GC_TYPE_OBJECT
            || ((*header).size as usize)
                < crate::gc::GC_HEADER_SIZE + std::mem::size_of::<ObjectHeader>()
        {
            return None;
        }
        if !super::shapes::object_shape_descriptor(object)
            .is_some_and(|shape| shape.object_kind == super::shapes::ShapeObjectKind::NativeHost)
        {
            return None;
        }
    }
    Some(object)
}

/// Inner-storage operations must never dispatch against an exotic outer,
/// a registry handle, a class prototype or another allocation kind.
#[unsafe(no_mangle)]
pub extern "C" fn perry_host_object_is_ordinary_v1(receiver: u64) -> bool {
    host_owned_regular_object(receiver).is_some_and(|object| unsafe { (*object).class_id == 0 })
}

/// A host-owned pointer whose allocation holds a whole regular object and is
/// not a declared class prototype. The header is read only after the host
/// confirms it owns that exact payload.
pub(crate) fn host_owned_regular_object(receiver: u64) -> Option<*const ObjectHeader> {
    if receiver >> 48 != 0x7ffd {
        return None;
    }
    let raw = (receiver & 0x0000ffffffffffff) as usize;
    if !crate::gc::host_owns_payload(raw) {
        return None;
    }
    unsafe {
        let header =
            (raw as *const u8).sub(crate::gc::GC_HEADER_SIZE) as *const crate::gc::GcHeader;
        if ((*header).size as usize)
            < crate::gc::GC_HEADER_SIZE + std::mem::size_of::<ObjectHeader>()
        {
            return None;
        }
        let object = raw as *const ObjectHeader;
        (super::object_is_regular(object)
            && super::class_registry::class_id_for_decl_prototype_object(raw).is_none())
        .then_some(object)
    }
}

/// Preserve creation-time Proxy callability, including revoked callable Proxies.
#[unsafe(no_mangle)]
pub extern "C" fn perry_host_value_is_callable_v1(value: f64) -> bool {
    super::value_is_callable(value)
}

/// Strict boxed-value brand check for native Window identity adoption.
#[unsafe(no_mangle)]
pub extern "C" fn perry_host_object_is_v1(receiver: u64) -> bool {
    if receiver >> 48 != 0x7ffd {
        return false;
    }
    native_object(receiver as *const ObjectHeader).is_some()
}

// The target, normalized PropertyKey and exact Receiver have independent roots.
// Reflect's explicitly supplied undefined Receiver must not become the target.
pub(crate) fn get_key(target: f64, key: f64, receiver: f64) -> Option<f64> {
    if !perry_host_object_is_v1(target.to_bits()) {
        return None;
    }
    let callback = GET
        .with(|slot| slot.get())
        .expect("native getter not installed");
    let scope = RuntimeHandleScope::new();
    let target = scope.root_nanbox_f64(target);
    let receiver = scope.root_nanbox_f64(receiver);
    let key = scope.root_nanbox_f64(key);
    let key = unsafe {
        root_native_property_key(&scope, super::js_to_property_key(key.get_nanbox_f64()))
    };
    let result = callback(
        target.get_nanbox_u64(),
        key.get_nanbox_u64(),
        receiver.get_nanbox_u64(),
    );
    assert_eq!(result.reserved, 0);
    assert!(result.status <= 1, "invalid native property result");
    let result_root = scope.root_nanbox_u64(result.bits);
    let value = result_root.get_nanbox_f64();
    drop(scope);
    if result.status == 1 {
        crate::exception::throw_open(value);
    }
    Some(value)
}

pub(crate) fn get(
    receiver: *const ObjectHeader,
    key: *const crate::StringHeader,
) -> Option<JSValue> {
    if key.is_null() {
        return None;
    }
    let target = boxed_native_object(receiver)?;
    get_key(
        target,
        f64::from_bits(crate::value::STRING_TAG | key as u64),
        target,
    )
    .map(|value| JSValue::from_bits(value.to_bits()))
}

/// Publish existing built-in function metadata for a real host-owned closure.
/// This uses the runtime's normal owned property storage and its existing tracing;
/// it adds no retaining registry or collector/scanner behavior.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn perry_host_function_metadata_v1(
    value: u64,
    length: u32,
    name: *const u8,
    name_length: u32,
) -> bool {
    unsafe { native_function_metadata(value, length, name, name_length, false) }
}

/// Constructor metadata shares the ordinary closure lifetime/retirement. Only
/// the separate native [[Construct]] transport uses this entry point.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn perry_host_constructor_metadata_v1(
    value: u64,
    length: u32,
    name: *const u8,
    name_length: u32,
) -> bool {
    unsafe { native_function_metadata(value, length, name, name_length, true) }
}

unsafe fn native_function_metadata(
    value: u64,
    length: u32,
    name: *const u8,
    name_length: u32,
    constructable: bool,
) -> bool {
    if value >> 48 != 0x7ffd || (name_length != 0 && name.is_null()) {
        return false;
    }
    let raw = (value & 0x0000ffffffffffff) as usize;
    if !crate::gc::host_owns_payload(raw) {
        return false;
    }
    unsafe {
        let header =
            (raw as *const u8).sub(crate::gc::GC_HEADER_SIZE) as *const crate::gc::GcHeader;
        if (*header).obj_type != crate::gc::GC_TYPE_CLOSURE
            || ((*header).size as usize)
                < crate::gc::GC_HEADER_SIZE + std::mem::size_of::<crate::closure::ClosureHeader>()
        {
            return false;
        }
    }
    if !crate::closure::is_closure_ptr(raw) {
        return false;
    }
    let bytes = if name_length == 0 {
        &[]
    } else {
        unsafe { std::slice::from_raw_parts(name, name_length as usize) }
    };
    let Ok(name) = std::str::from_utf8(bytes) else {
        return false;
    };
    let scope = RuntimeHandleScope::new();
    let root = scope.root_nanbox_u64(value);
    let closure = (root.get_nanbox_f64().to_bits() & 0x0000ffffffffffff)
        as *mut crate::closure::ClosureHeader;
    unsafe { super::host_global::initialize_native_binding(closure, name, length) };
    if !constructable {
        super::native_module::set_builtin_closure_non_constructable(
            (root.get_nanbox_u64() & crate::value::POINTER_MASK) as usize,
        );
    }
    true
}

/// Commit a complete, already-compatible Symbol descriptor into ordinary storage.
/// Callers must root the borrowed fields and validate descriptor compatibility.
#[unsafe(no_mangle)]
pub extern "C" fn perry_host_object_store_symbol_descriptor_v1(
    receiver: u64,
    key: u64,
    accessor: bool,
    attributes: u32,
    value: u64,
    get: u64,
    set: u64,
) {
    assert!(perry_host_object_is_ordinary_v1(receiver));
    assert_ne!(
        unsafe { crate::symbol::js_is_symbol(f64::from_bits(key)) },
        0
    );
    assert_eq!(attributes & !7, 0);
    let scope = RuntimeHandleScope::new();
    let receiver = scope.root_nanbox_u64(receiver);
    let key = scope.root_nanbox_u64(key);
    let value = scope.root_nanbox_u64(if accessor {
        crate::value::TAG_UNDEFINED
    } else {
        value
    });
    let get = scope.root_nanbox_u64(if accessor && get != crate::value::TAG_UNDEFINED {
        get
    } else {
        0
    });
    let set = scope.root_nanbox_u64(if accessor && set != crate::value::TAG_UNDEFINED {
        set
    } else {
        0
    });
    unsafe {
        if accessor {
            crate::symbol::set_symbol_accessor_property(
                receiver.get_nanbox_f64(),
                key.get_nanbox_f64(),
                get.get_nanbox_u64(),
                set.get_nanbox_u64(),
            );
        } else {
            crate::symbol::define_symbol_data_property(
                receiver.get_nanbox_f64(),
                key.get_nanbox_f64(),
                value.get_nanbox_f64(),
            );
        }
    }
    crate::symbol::set_symbol_property_attrs(
        (receiver.get_nanbox_u64() & crate::value::POINTER_MASK) as usize,
        (key.get_nanbox_u64() & crate::value::POINTER_MASK) as usize,
        super::PropertyAttrs {
            bits: attributes as u8,
        },
    );
}

pub(crate) fn property_is_enumerable(receiver: f64, key: f64) -> Option<f64> {
    if !perry_host_object_is_v1(receiver.to_bits()) {
        return None;
    }
    let scope = RuntimeHandleScope::new();
    let descriptor = scope.root_nanbox_f64(get_own_descriptor(receiver, key).unwrap());
    if descriptor.get_nanbox_u64() == crate::value::TAG_UNDEFINED {
        return Some(f64::from_bits(crate::value::TAG_FALSE));
    }
    let key = crate::string::js_string_from_bytes(b"enumerable".as_ptr(), 10);
    Some(crate::proxy::js_reflect_get(
        descriptor.get_nanbox_f64(),
        crate::value::js_nanbox_string(key as i64),
        descriptor.get_nanbox_f64(),
    ))
}

#[cfg(test)]
#[path = "host_object_paths_tests.rs"]
mod paths_tests;
