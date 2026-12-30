//! Web Fetch `Headers`: an ordinary GC object that owns its header list.
//!
//! A `Headers` value is a `GC_TYPE_OBJECT` of class `HEADERS` whose
//! [[Prototype]] is the realm's `Headers.prototype`; its payload slot owns a
//! `HeadersPayload` (`docs/src/internals/native-payload.md`). There is no id and no
//! registry: the object is the only owner of its list, a dead Headers dies in
//! the collection that finds it dead, and the sweep drops the list. The
//! prototype members below are real functions installed on the realm
//! prototype at its birth (`js_register_global_headers_prototype`); the
//! `js_headers_*` FFIs are the typed-codegen entry points of the same
//! operations. Every entry takes its operands boxed, roots the receiver, and
//! converts the strings (which can run user `toString`) before it borrows the
//! payload, so no raw address crosses an allocation or a JS call.

use super::*;
use perry_runtime::closure::{ClosureHeader, JsFunctionInfo, JsThis};
use perry_runtime::native_payload::{self, NativePayloadFamily, PayloadPrototype};

unsafe extern "C" {
    fn js_symbol_well_known_iterator() -> f64;
    fn js_object_get_symbol_property(obj_f64: f64, sym_f64: f64) -> f64;
    fn js_fetch_headers_prototype() -> *mut perry_runtime::ObjectHeader;
    fn js_builtin_define_method(
        target: *mut perry_runtime::ObjectHeader,
        name_ptr: *const u8,
        name_len: usize,
        info: *const JsFunctionInfo,
        arity: u32,
        attr_bits: u8,
    ) -> f64;
    fn js_builtin_define_symbol_method(
        target: *mut perry_runtime::ObjectHeader,
        symbol_ptr: *const u8,
        symbol_len: usize,
        value: f64,
    );
}

fn no_family_members(_: &mut PayloadPrototype) {}

/// The `Headers` family. Its instances are born on the realm prototype
/// (`alloc_with_prototype`), so the family's own prototype slot is unused.
pub(crate) static HEADERS_FAMILY: NativePayloadFamily = NativePayloadFamily {
    class_id: perry_runtime::native_class_ids::HEADERS,
    links_owner: false,
    name: "Headers",
    constructor_export: None,
    constructor_length: 0,
    install_prototype: no_family_members,
};

/// The list a Headers object (or a `class X extends Headers` instance) owns.
///
/// # Safety
/// As `native_payload::payload_mut_attached`: drop the borrow before anything
/// that allocates or calls JS.
#[inline]
pub(crate) unsafe fn headers_payload<'a>(value: f64) -> Option<&'a mut HeadersPayload> {
    native_payload::payload_mut_attached::<HeadersPayload>(value, &HEADERS_FAMILY).ok()
}

/// Is `value` a Headers object?
#[inline]
pub(crate) fn is_headers(value: f64) -> bool {
    unsafe { headers_payload(value).is_some() }
}

/// A copy of a Headers object's list.
pub(super) fn headers_store_of(value: f64) -> Option<HeadersStore> {
    unsafe { headers_payload(value).map(|p| p.store.clone()) }
}

/// A new Headers object owning `store`.
pub(super) fn headers_object(store: HeadersStore, immutable: bool) -> f64 {
    let bytes = store.retained_bytes();
    let proto = unsafe { js_fetch_headers_prototype() };
    native_payload::alloc_with_prototype(
        &HEADERS_FAMILY,
        HeadersPayload { store, immutable },
        bytes,
        &[],
        proto,
    )
}

/// Re-state the list's retained bytes after a mutation (rule 4).
fn restate_bytes(value: f64) {
    if let Some(bytes) = unsafe { headers_payload(value).map(|p| p.store.retained_bytes()) } {
        native_payload::set_external_bytes(value, &HEADERS_FAMILY, bytes);
    }
}

/// new Headers() — a fresh, empty Headers object.
#[unsafe(no_mangle)]
pub extern "C" fn js_headers_new() -> f64 {
    headers_object(HeadersStore::default(), false)
}

/// Normalize a runtime `HeadersInit` value to a Headers object: a Headers
/// object is returned as is (the Request constructor copies its list);
/// records, iterables and Proxies take the full constructor path.
#[unsafe(no_mangle)]
pub extern "C" fn js_headers_from_value(init: f64) -> f64 {
    if perry_runtime::proxy_hooks::proxy_is_proxy(init) == 0 && is_headers(init) {
        return init;
    }
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let init = scope.root_nanbox_f64(init);
    let handle = scope.root_nanbox_f64(js_headers_new());
    unsafe {
        js_headers_init_from_value(handle.get_nanbox_f64(), init.get_nanbox_f64());
    }
    handle.get_nanbox_f64()
}

/// The list a `HeadersInit` value describes, without allocating a Headers
/// object for it (`new Request(input, { headers })`).
pub(super) unsafe fn headers_store_from_init(init: f64) -> HeadersStore {
    if perry_runtime::proxy_hooks::proxy_is_proxy(init) == 0
        && let Some(store) = headers_store_of(init)
    {
        return store;
    }
    let handle = js_headers_from_value(init);
    headers_store_of(handle).unwrap_or_default()
}

/// The list of a ResponseInit's `headers`: any HeadersInit, or absent
/// (`undefined`, or the 0.0 sentinel codegen passes when the init names none).
/// Throws for `null` as node does.
pub(super) unsafe fn headers_store_of_init(init: f64) -> HeadersStore {
    match init.to_bits() {
        0 | TAG_UNDEFINED => HeadersStore::default(),
        _ => headers_store_from_init(init),
    }
}

unsafe fn header_init_string(value: f64) -> String {
    let ptr = perry_runtime::value::js_jsvalue_to_string(value);
    byte_string(string_from_header(ptr as *const StringHeader).unwrap_or_default())
}

/// Web IDL's conversion to a ByteString, of a value that is a string already.
pub(super) fn byte_string(text: String) -> String {
    if !text.is_ascii() {
        let mut units = text.encode_utf16().enumerate();
        if let Some((index, unit)) = units.find(|(_, unit)| *unit > 0xff) {
            let message = format!(
                "Cannot convert argument to a ByteString because the character at index {index} \
                 has a value of {unit} which is greater than 255."
            );
            unsafe { throw_fetch_type_error(&message) };
        }
    }
    text
}

unsafe fn headers_init_type_error(message: &str) -> ! {
    throw_fetch_type_error(message)
}

fn gc_type_for_raw_ptr(raw: i64) -> Option<u8> {
    if raw <= 0 {
        return None;
    }
    let addr = raw as usize;
    if perry_runtime::value::addr_class::is_handle_band(addr) {
        return None;
    }
    unsafe { Some(*(raw as *const u8).sub(perry_runtime::gc::GC_HEADER_SIZE)) }
}

fn has_sync_iterator(value: f64) -> bool {
    let sym = unsafe { js_symbol_well_known_iterator() };
    let iter_fn = unsafe { js_object_get_symbol_property(value, sym) };
    if iter_fn.to_bits() == TAG_UNDEFINED {
        return false;
    }
    let raw = perry_runtime::js_nanbox_get_pointer(iter_fn);
    raw != 0 && perry_runtime::closure::is_closure_ptr(raw as usize)
}

/// A short description of a rejected `Headers` init, so the thrown message
/// names what was passed instead of only saying it is not iterable. Kept cheap:
/// it runs only on the error path.
fn describe_headers_init(value: f64) -> String {
    let jsval = JSValue::from_bits(value.to_bits());
    if jsval.is_any_string() {
        return "string".to_string();
    }
    if perry_runtime::proxy_hooks::proxy_is_proxy(value) != 0 {
        return "Proxy".to_string();
    }
    if perry_runtime::js_array_is_array(value).to_bits() == TAG_TRUE {
        return "array".to_string();
    }
    let raw = perry_runtime::js_nanbox_get_pointer(value);
    if raw == 0 {
        return format!("{:#018x}", value.to_bits());
    }
    let addr = raw as usize;
    if perry_runtime::map::is_registered_map(addr) {
        return "Map".to_string();
    }
    if perry_runtime::set::is_registered_set(addr) {
        return "Set".to_string();
    }
    match gc_type_for_raw_ptr(raw) {
        Some(t) if perry_runtime::gc_type_is_object!(t) => "object".to_string(),
        Some(t) => format!("gc type {t}"),
        None => format!("non-heap {:#018x}", value.to_bits()),
    }
}

fn is_headers_init_iterable(value: f64) -> bool {
    let jsval = JSValue::from_bits(value.to_bits());
    if jsval.is_any_string() {
        return true;
    }
    if perry_runtime::js_array_is_array(value).to_bits() == TAG_TRUE {
        return true;
    }
    let raw = perry_runtime::js_nanbox_get_pointer(value);
    if raw == 0 {
        return false;
    }
    let addr = raw as usize;
    perry_runtime::map::is_registered_map(addr)
        || perry_runtime::set::is_registered_set(addr)
        || has_sync_iterator(value)
}

fn read_headers_record_entries(
    value: f64,
    scope: &perry_runtime::gc::RuntimeHandleScope,
) -> Option<Vec<(String, String)>> {
    if has_sync_iterator(value) {
        return None;
    }
    // A Proxy wrapping a record (`new Headers(new Proxy(headers, {}))`) is a
    // valid record init: the spec reads the init's own keys and values through
    // the object's internal methods, which for a Proxy means its `ownKeys` and
    // `get` traps. The pointer below is a proxy id, not a `GC_TYPE_OBJECT`
    // heap object, so without this branch the record path bailed and the
    // constructor reported "init is not iterable" for an ordinary header
    // object (OpenCode's request path, tracker #10107).
    if perry_runtime::proxy_hooks::proxy_is_proxy(value) != 0 {
        return unsafe { read_proxy_record_entries(value, scope) };
    }
    let raw = perry_runtime::js_nanbox_get_pointer(value);
    if !matches!(
        gc_type_for_raw_ptr(raw),
        Some(perry_runtime::gc_object_type_pat!())
    ) {
        return None;
    }

    unsafe {
        let obj_handle = scope.root_raw_const_ptr(raw as *const perry_runtime::ObjectHeader);
        let keys = perry_runtime::js_object_keys(
            obj_handle.get_raw_const_ptr::<perry_runtime::ObjectHeader>(),
        );
        let keys_handle = scope.root_raw_const_ptr(keys);
        let len = perry_runtime::js_array_length(
            keys_handle.get_raw_const_ptr::<perry_runtime::ArrayHeader>(),
        );
        let mut entries = Vec::with_capacity(len as usize);
        for i in 0..len {
            let keys_now = keys_handle.get_raw_const_ptr::<perry_runtime::ArrayHeader>();
            let key_value = perry_runtime::array::js_array_get_f64(keys_now, i);
            let key_ptr = perry_runtime::builtins::js_string_coerce(key_value);
            if key_ptr.is_null() {
                continue;
            }
            let key = string_from_header(key_ptr as *const StringHeader).unwrap_or_default();
            let key = byte_string(key);
            let val_value = perry_runtime::js_object_get_field_by_name_f64(
                obj_handle.get_raw_const_ptr::<perry_runtime::ObjectHeader>(),
                key_ptr,
            );
            let val = header_init_string(val_value);
            entries.push((key, val));
        }
        Some(entries)
    }
}

/// Web IDL record conversion queries each own descriptor before converting its
/// key and reading its value. Both descriptor and get traps may collect.
unsafe fn read_proxy_record_entries(
    value: f64,
    scope: &perry_runtime::gc::RuntimeHandleScope,
) -> Option<Vec<(String, String)>> {
    let proxy_handle = scope.root_nanbox_f64(value);
    let keys_value = perry_runtime::proxy_hooks::proxy_own_keys(proxy_handle.get_nanbox_f64());
    let keys_handle = scope.root_nanbox_f64(keys_value);
    let keys_raw = perry_runtime::js_nanbox_get_pointer(keys_handle.get_nanbox_f64());
    if keys_raw == 0 {
        return Some(Vec::new());
    }
    let len = perry_runtime::js_array_length(keys_raw as *const perry_runtime::ArrayHeader);
    let enumerable_key = scope.root_nanbox_f64(perry_runtime::value::js_nanbox_string(
        perry_runtime::js_string_from_bytes(b"enumerable".as_ptr(), 10) as i64,
    ));
    let mut entries = Vec::with_capacity(len as usize);
    for i in 0..len {
        let entry_scope = perry_runtime::gc::RuntimeHandleScope::new();
        let keys_now = perry_runtime::js_nanbox_get_pointer(keys_handle.get_nanbox_f64());
        let key = entry_scope.root_nanbox_f64(perry_runtime::array::js_array_get_f64(
            keys_now as *const perry_runtime::ArrayHeader,
            i,
        ));
        let descriptor = perry_runtime::proxy::js_reflect_get_own_property_descriptor(
            proxy_handle.get_nanbox_f64(),
            key.get_nanbox_f64(),
        );
        if descriptor.to_bits() == TAG_UNDEFINED {
            continue;
        }
        let descriptor = entry_scope.root_nanbox_f64(descriptor);
        // Coercing an inline string can allocate. Read the descriptor pointer
        // only after that coercion, and reread the key before the get trap.
        let enumerable_ptr =
            perry_runtime::builtins::js_string_coerce(enumerable_key.get_nanbox_f64());
        let descriptor_ptr = perry_runtime::js_nanbox_get_pointer(descriptor.get_nanbox_f64());
        let enumerable = perry_runtime::js_object_get_field_by_name_f64(
            descriptor_ptr as *const perry_runtime::ObjectHeader,
            enumerable_ptr,
        );
        if perry_runtime::value::js_is_truthy(enumerable) == 0 {
            continue;
        }
        if !JSValue::from_bits(key.get_nanbox_f64().to_bits()).is_any_string() {
            headers_init_type_error(
                "Headers constructor: symbol key cannot be converted to a ByteString",
            );
        }
        let key_ptr = perry_runtime::builtins::js_string_coerce(key.get_nanbox_f64());
        if key_ptr.is_null() {
            continue;
        }
        let name = string_from_header(key_ptr as *const StringHeader).unwrap_or_default();
        let name = byte_string(name);
        let value = perry_runtime::proxy_hooks::proxy_get(
            proxy_handle.get_nanbox_f64(),
            key.get_nanbox_f64(),
        );
        entries.push((name, header_init_string(value)));
    }
    Some(entries)
}

unsafe fn materialize_headers_init_iterable(
    value: &perry_runtime::gc::RuntimeHandle<'_>,
    scope: &perry_runtime::gc::RuntimeHandleScope,
) -> *const perry_runtime::ArrayHeader {
    // Iterator lookup and conversion may invoke user code and move the init.
    // Reuse the caller's root for conversion and the new error diagnostics.
    if !is_headers_init_iterable(value.get_nanbox_f64()) {
        headers_init_type_error(&format!(
            "Headers constructor: init is not iterable (received {})",
            describe_headers_init(value.get_nanbox_f64())
        ));
    }
    let arr_value = perry_runtime::array::js_for_of_to_array(value.get_nanbox_f64());
    let arr_handle = scope.root_nanbox_f64(arr_value);
    let raw = perry_runtime::js_nanbox_get_pointer(arr_handle.get_nanbox_f64());
    if raw == 0 {
        headers_init_type_error(&format!(
            "Headers constructor: init is not iterable (received {})",
            describe_headers_init(value.get_nanbox_f64())
        ));
    }
    raw as *const perry_runtime::ArrayHeader
}

unsafe fn materialize_header_pair(
    pair_value: f64,
    scope: &perry_runtime::gc::RuntimeHandleScope,
) -> *const perry_runtime::ArrayHeader {
    if JSValue::from_bits(pair_value.to_bits()).is_any_string() {
        headers_init_type_error("Headers constructor: expected name/value pair");
    }
    if !is_headers_init_iterable(pair_value) {
        headers_init_type_error("Headers constructor: expected name/value pair");
    }
    // IsArray also accepts proxy ids and object-backed Array subclasses; only
    // a real array header may bypass iterable materialization (#10270).
    let raw = perry_runtime::js_nanbox_get_pointer(pair_value);
    let pair_array_value = if matches!(
        gc_type_for_raw_ptr(raw),
        Some(perry_runtime::gc_array_type_pat!() | perry_runtime::gc::GC_TYPE_LAZY_ARRAY)
    ) {
        pair_value
    } else {
        perry_runtime::array::js_for_of_to_array(pair_value)
    };
    let pair_handle = scope.root_nanbox_f64(pair_array_value);
    let raw = perry_runtime::js_nanbox_get_pointer(pair_handle.get_nanbox_f64());
    if raw == 0 {
        headers_init_type_error("Headers constructor: expected name/value pair");
    }
    raw as *const perry_runtime::ArrayHeader
}

unsafe fn read_headers_iterable_entries(
    arr: *const perry_runtime::ArrayHeader,
    scope: &perry_runtime::gc::RuntimeHandleScope,
) -> Vec<(String, String)> {
    if arr.is_null() {
        return Vec::new();
    }
    let arr_handle = scope.root_raw_const_ptr(arr);
    let len = perry_runtime::js_array_length(
        arr_handle.get_raw_const_ptr::<perry_runtime::ArrayHeader>(),
    );
    let mut entries = Vec::with_capacity(len as usize);
    for i in 0..len {
        let arr_now = arr_handle.get_raw_const_ptr::<perry_runtime::ArrayHeader>();
        let pair_value = perry_runtime::array::js_array_get_f64(arr_now, i);
        let pair = materialize_header_pair(pair_value, scope);
        let pair_handle = scope.root_raw_const_ptr(pair);
        let pair_now = pair_handle.get_raw_const_ptr::<perry_runtime::ArrayHeader>();
        if perry_runtime::js_array_length(pair_now) != 2 {
            headers_init_type_error("Headers constructor: expected name/value pair to be length 2");
        }
        let key_value = perry_runtime::array::js_array_get_f64(pair_now, 0);
        let val_value = perry_runtime::array::js_array_get_f64(pair_now, 1);
        entries.push((header_init_string(key_value), header_init_string(val_value)));
    }
    entries
}

/// A header name is a token (RFC 9110 §5.6.2).
fn is_valid_header_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b))
}

/// A header value with leading/trailing HTTP whitespace removed, or `None`
/// when it holds NUL, CR or LF (Fetch "normalize" + "is a header value").
fn normalized_header_value(value: &str) -> Option<&str> {
    let v = value.trim_matches(|c| matches!(c, '\t' | '\n' | '\r' | ' '));
    (!v.bytes().any(|b| matches!(b, 0 | b'\r' | b'\n'))).then_some(v)
}

unsafe fn checked_name(op: &str, name: String) -> String {
    if !is_valid_header_name(&name) {
        throw_fetch_type_error(&format!(
            "Headers.{op}: \"{name}\" is an invalid header name."
        ));
    }
    name
}

unsafe fn checked_pair(op: &str, name: String, value: String) -> (String, String) {
    let name = checked_name(op, name);
    let Some(v) = normalized_header_value(&value) else {
        throw_fetch_type_error(&format!(
            "Headers.{op}: \"{value}\" is an invalid header value."
        ));
    };
    (name, v.to_string())
}

/// Append validated `entries` to the Headers object `target`.
unsafe fn append_header_entries(target: f64, entries: Vec<(String, String)>) {
    let entries: Vec<_> = entries
        .into_iter()
        .map(|(k, v)| checked_pair("append", k, v))
        .collect();
    if let Some(p) = headers_payload(target) {
        for (key, value) in entries {
            p.store.append(&key, &value);
        }
    }
    restate_bytes(target);
}

/// Fill the Headers object `handle` from `init` (`new Headers(init)`).
///
/// `handle` may also be an ordinary object without a list: the receiver of
/// `class X extends Headers`'s `super(init)`, which this attaches the list to,
/// so the subclass instance is itself the Headers object.
#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_headers_init_from_value(handle: f64, init: f64) -> f64 {
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let target = scope.root_nanbox_f64(handle);
    let init_handle = scope.root_nanbox_f64(init);
    if !is_headers(handle)
        && !native_payload::attach_to_object(
            handle,
            &HEADERS_FAMILY,
            HeadersPayload {
                store: HeadersStore::default(),
                immutable: false,
            },
            0,
        )
    {
        return f64::from_bits(TAG_UNDEFINED);
    }
    let init_value = JSValue::from_bits(init.to_bits());
    if init_value.is_undefined() {
        return f64::from_bits(TAG_UNDEFINED);
    }
    if init_value.is_null() {
        headers_init_type_error("Headers constructor: init must not be null");
    }
    // A Proxy is never a Headers object: route it to the record path below.
    let source = (perry_runtime::proxy_hooks::proxy_is_proxy(init) == 0)
        .then(|| headers_store_of(init))
        .flatten();
    if let Some(store) = source {
        append_header_entries(target.get_nanbox_f64(), store.spelled_entries());
        return f64::from_bits(TAG_UNDEFINED);
    }
    if let Some(entries) = read_headers_record_entries(init_handle.get_nanbox_f64(), &scope) {
        append_header_entries(target.get_nanbox_f64(), entries);
        return f64::from_bits(TAG_UNDEFINED);
    }
    let arr = materialize_headers_init_iterable(&init_handle, &scope);
    let entries = read_headers_iterable_entries(arr, &scope);
    append_header_entries(target.get_nanbox_f64(), entries);
    f64::from_bits(TAG_UNDEFINED)
}

/// Mutate the list of the Headers object `this` (rooted by the caller).
unsafe fn mutate(this: f64, f: impl FnOnce(&mut HeadersStore)) -> f64 {
    if let Some(p) = headers_payload(this) {
        if p.immutable {
            throw_fetch_type_error("immutable");
        }
        f(&mut p.store);
        restate_bytes(this);
    }
    f64::from_bits(TAG_UNDEFINED)
}

/// `headers.set(name, value)`.
#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_headers_set(handle: f64, key: f64, value: f64) -> f64 {
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let this = scope.root_nanbox_f64(handle);
    let value = scope.root_nanbox_f64(value);
    let key = header_init_string(key);
    let value = header_init_string(value.get_nanbox_f64());
    let (key, value) = checked_pair("set", key, value);
    mutate(this.get_nanbox_f64(), |store| store.set(&key, &value))
}

/// `headers.append(name, value)` — combines with `", "` when the name
/// already exists (Set-Cookie stays separate). (#1649)
#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_headers_append(handle: f64, key: f64, value: f64) -> f64 {
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let this = scope.root_nanbox_f64(handle);
    let value = scope.root_nanbox_f64(value);
    let key = header_init_string(key);
    let value = header_init_string(value.get_nanbox_f64());
    let (key, value) = checked_pair("append", key, value);
    mutate(this.get_nanbox_f64(), |store| store.append(&key, &value))
}

/// `headers.get(name)` — the value, or `null` when absent.
#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_headers_get(handle: f64, key: f64) -> f64 {
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let this = scope.root_nanbox_f64(handle);
    let key = checked_name("get", header_init_string(key));
    let value = headers_payload(this.get_nanbox_f64()).and_then(|p| p.store.get(&key));
    match value {
        Some(v) => f64::from_bits(
            JSValue::string_ptr(js_string_from_bytes(v.as_ptr(), v.len() as u32)).bits(),
        ),
        None => f64::from_bits(TAG_NULL),
    }
}

/// `headers.has(name)`.
#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_headers_has(handle: f64, key: f64) -> f64 {
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let this = scope.root_nanbox_f64(handle);
    let key = checked_name("has", header_init_string(key));
    tagged_bool(headers_payload(this.get_nanbox_f64()).is_some_and(|p| p.store.has(&key)))
}

/// `headers.delete(name)`.
#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_headers_delete(handle: f64, key: f64) -> f64 {
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let this = scope.root_nanbox_f64(handle);
    let key = checked_name("delete", header_init_string(key));
    mutate(this.get_nanbox_f64(), |store| store.delete(&key))
}

/// A boxed array of fresh strings, rooted across its own allocations (#8163).
fn string_array(values: Vec<String>) -> f64 {
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let arr_handle = scope.root_raw_mut_ptr(perry_runtime::js_array_alloc(values.len() as u32));
    for v in values {
        let v_ptr = js_string_from_bytes(v.as_ptr(), v.len() as u32);
        let arr = perry_runtime::js_array_push_f64(
            arr_handle.get_raw_mut_ptr::<perry_runtime::ArrayHeader>(),
            f64::from_bits(JSValue::string_ptr(v_ptr).bits()),
        );
        arr_handle.set_raw_mut_ptr(arr);
    }
    nanbox_array_pointer(arr_handle.get_raw_mut_ptr())
}

/// `headers.getSetCookie()` — every preserved Set-Cookie value.
#[unsafe(no_mangle)]
pub extern "C" fn js_headers_get_set_cookie(handle: f64) -> f64 {
    let values = unsafe { headers_payload(handle).map(|p| p.store.set_cookie_values()) };
    string_array(values.unwrap_or_default())
}

/// #4965: the `[name, value]` entries JSON `res.setHeaders(Headers)` applies,
/// sorted by name, Set-Cookie collapsed into one `["set-cookie", [..]]`
/// entry. Null when `handle` is not a Headers object (the caller raises
/// `ERR_INVALID_ARG_TYPE`).
#[unsafe(no_mangle)]
pub extern "C" fn js_headers_setheaders_entries_json(handle: f64) -> *mut StringHeader {
    let Some(store) = headers_store_of(handle) else {
        return std::ptr::null_mut();
    };
    let mut names: Vec<String> = store.entries.iter().map(|(k, _)| k.clone()).collect();
    names.sort();
    names.dedup();
    let mut out: Vec<serde_json::Value> = Vec::with_capacity(names.len());
    for name in names {
        if name == "set-cookie" {
            let cookies: Vec<serde_json::Value> = store
                .set_cookie_values()
                .into_iter()
                .map(serde_json::Value::String)
                .collect();
            out.push(serde_json::Value::Array(vec![
                serde_json::Value::String(name),
                serde_json::Value::Array(cookies),
            ]));
        } else if let Some(v) = store.get(&name) {
            out.push(serde_json::Value::Array(vec![
                serde_json::Value::String(name),
                serde_json::Value::String(v),
            ]));
        }
    }
    let s = serde_json::to_string(&out).unwrap_or_else(|_| "[]".to_string());
    js_string_from_bytes(s.as_ptr(), s.len() as u32)
}

/// The list sorted by name (WHATWG: iteration is sorted, Set-Cookie values
/// in insertion order). Shared by `forEach`, `keys`, `values`, `entries`
/// and `[Symbol.iterator]` so all five agree (refs #576).
fn snapshot_sorted(handle: f64) -> Vec<(String, String)> {
    let mut entries = headers_store_of(handle)
        .map(|s| s.entries)
        .unwrap_or_default();
    entries.sort_by(|a, b| a.0.cmp(&b.0));
    entries
}

/// `headers.forEach(callback, thisArg)`: `callback.call(thisArg, value, name,
/// headers)` per sorted entry.
unsafe fn headers_for_each_with(handle: f64, callback: f64, this_arg: f64) -> f64 {
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let this = scope.root_nanbox_f64(handle);
    let cb_handle = scope.root_nanbox_f64(callback);
    let this_arg = scope.root_nanbox_f64(this_arg);
    if !perry_runtime::closure::is_closure_bits(callback.to_bits()) {
        throw_fetch_type_error("Headers.forEach: Expected callback to be a function.");
    }
    let entries = snapshot_sorted(this.get_nanbox_f64());
    for (k, v) in entries {
        let inner = perry_runtime::gc::RuntimeHandleScope::new();
        let v_ptr = js_string_from_bytes(v.as_ptr(), v.len() as u32);
        let v_handle = inner.root_nanbox_u64(JSValue::string_ptr(v_ptr).bits());
        let k_ptr = js_string_from_bytes(k.as_ptr(), k.len() as u32);
        let k_handle = inner.root_nanbox_u64(JSValue::string_ptr(k_ptr).bits());
        let receiver = if this_arg.get_nanbox_u64() == TAG_UNDEFINED {
            perry_runtime::closure::plain_call_receiver()
        } else {
            JsThis::from_f64(this_arg.get_nanbox_f64())
        };
        let closure = perry_runtime::js_nanbox_get_pointer(cb_handle.get_nanbox_f64())
            as *const perry_runtime::ClosureHeader;
        perry_runtime::js_closure_call3(
            closure,
            receiver,
            v_handle.get_nanbox_f64(),
            k_handle.get_nanbox_f64(),
            this.get_nanbox_f64(),
        );
    }
    f64::from_bits(TAG_UNDEFINED)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_headers_for_each(handle: f64, callback: f64, this_arg: f64) -> f64 {
    unsafe { headers_for_each_with(handle, callback, this_arg) }
}

const POINTER_TAG: u64 = 0x7FFD_0000_0000_0000;

#[inline]
fn nanbox_array_pointer(arr: *mut perry_runtime::ArrayHeader) -> f64 {
    let bits = POINTER_TAG | ((arr as u64) & 0x0000_FFFF_FFFF_FFFF);
    f64::from_bits(bits)
}

/// `headers.keys()`: an iterator over the sorted names.
#[unsafe(no_mangle)]
pub extern "C" fn js_headers_keys(handle: f64) -> f64 {
    perry_runtime::array::array_values_iter(string_array(
        snapshot_sorted(handle)
            .into_iter()
            .map(|(k, _)| k)
            .collect(),
    ))
}

/// `headers.values()`: an iterator over the values in name order.
#[unsafe(no_mangle)]
pub extern "C" fn js_headers_values(handle: f64) -> f64 {
    perry_runtime::array::array_values_iter(string_array(
        snapshot_sorted(handle)
            .into_iter()
            .map(|(_, v)| v)
            .collect(),
    ))
}

/// `headers.entries()`: an iterator over the sorted `[name, value]` pairs.
#[unsafe(no_mangle)]
pub extern "C" fn js_headers_entries(handle: f64) -> f64 {
    let entries = snapshot_sorted(handle);
    // #8163: `arr`, the strings and `pair` are raw heap addresses held across
    // later allocations in this same loop. See `headers_for_each_with`.
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let arr_handle = scope.root_raw_mut_ptr(perry_runtime::js_array_alloc(entries.len() as u32));
    for (k, v) in entries {
        let inner = perry_runtime::gc::RuntimeHandleScope::new();
        let k_ptr = js_string_from_bytes(k.as_ptr(), k.len() as u32);
        let k_handle = inner.root_nanbox_u64(JSValue::string_ptr(k_ptr).bits());
        let v_ptr = js_string_from_bytes(v.as_ptr(), v.len() as u32);
        let v_handle = inner.root_nanbox_u64(JSValue::string_ptr(v_ptr).bits());
        let pair_handle = inner.root_raw_mut_ptr(perry_runtime::js_array_alloc(2));
        let pair = perry_runtime::js_array_push_f64(
            pair_handle.get_raw_mut_ptr::<perry_runtime::ArrayHeader>(),
            k_handle.get_nanbox_f64(),
        );
        pair_handle.set_raw_mut_ptr(pair);
        let pair = perry_runtime::js_array_push_f64(
            pair_handle.get_raw_mut_ptr::<perry_runtime::ArrayHeader>(),
            v_handle.get_nanbox_f64(),
        );
        pair_handle.set_raw_mut_ptr(pair);
        let arr = perry_runtime::js_array_push_f64(
            arr_handle.get_raw_mut_ptr::<perry_runtime::ArrayHeader>(),
            nanbox_array_pointer(pair_handle.get_raw_mut_ptr()),
        );
        arr_handle.set_raw_mut_ptr(arr);
    }
    perry_runtime::array::array_values_iter(nanbox_array_pointer(arr_handle.get_raw_mut_ptr()))
}

// ----------------- Headers.prototype members -----------------

/// `this` when it is a Headers object, else WebIDL's "Illegal invocation".
unsafe fn receiver(this: JsThis) -> f64 {
    let this = this.as_f64();
    if !is_headers(this) {
        throw_fetch_type_error("Illegal invocation");
    }
    this
}

extern "C" fn proto_append(_: *const ClosureHeader, this: JsThis, name: f64, value: f64) -> f64 {
    unsafe { js_headers_append(receiver(this), name, value) }
}
extern "C" fn proto_delete(_: *const ClosureHeader, this: JsThis, name: f64) -> f64 {
    unsafe { js_headers_delete(receiver(this), name) }
}
extern "C" fn proto_get(_: *const ClosureHeader, this: JsThis, name: f64) -> f64 {
    unsafe { js_headers_get(receiver(this), name) }
}
extern "C" fn proto_get_set_cookie(_: *const ClosureHeader, this: JsThis) -> f64 {
    unsafe { js_headers_get_set_cookie(receiver(this)) }
}
extern "C" fn proto_has(_: *const ClosureHeader, this: JsThis, name: f64) -> f64 {
    unsafe { js_headers_has(receiver(this), name) }
}
extern "C" fn proto_set(_: *const ClosureHeader, this: JsThis, name: f64, value: f64) -> f64 {
    unsafe { js_headers_set(receiver(this), name, value) }
}
extern "C" fn proto_keys(_: *const ClosureHeader, this: JsThis) -> f64 {
    unsafe { js_headers_keys(receiver(this)) }
}
extern "C" fn proto_values(_: *const ClosureHeader, this: JsThis) -> f64 {
    unsafe { js_headers_values(receiver(this)) }
}
extern "C" fn proto_entries(_: *const ClosureHeader, this: JsThis) -> f64 {
    unsafe { js_headers_entries(receiver(this)) }
}
extern "C" fn proto_for_each(
    _: *const ClosureHeader,
    this: JsThis,
    callback: f64,
    this_arg: f64,
) -> f64 {
    unsafe { headers_for_each_with(receiver(this), callback, this_arg) }
}

/// WebIDL operations: `{ writable, enumerable, configurable }`.
const OPERATION: u8 = 0x07;

pub(super) fn define(
    proto: *mut perry_runtime::ObjectHeader,
    name: &str,
    info: *const JsFunctionInfo,
    arity: u32,
) -> f64 {
    unsafe { js_builtin_define_method(proto, name.as_ptr(), name.len(), info, arity, OPERATION) }
}

/// `[Symbol.iterator]` of `proto` is the function `value`.
pub(super) fn define_iterator(proto: *mut perry_runtime::ObjectHeader, value: f64) {
    let symbol = "iterator";
    unsafe { js_builtin_define_symbol_method(proto, symbol.as_ptr(), symbol.len(), value) };
}

/// The members of `Headers.prototype` (node v26's own-key order), installed
/// by the runtime when the realm's lazy Headers family is born.
pub(crate) extern "C" fn install_headers_prototype(proto: *mut perry_runtime::ObjectHeader) {
    define(proto, "append", perry_runtime::fn_info!(#[realm(Headers.prototype.append, effects = { coerce(arg(0), ToPrimitive); coerce(arg(1), ToPrimitive); stores(fresh); returns(prim(undefined)) })] export crate::fetch::headers::proto_append, 2; with_declared(2)), 2);
    define(proto, "delete", perry_runtime::fn_info!(#[realm(Headers.prototype.delete, effects = { coerce(arg(0), ToPrimitive); stores(fresh); returns(prim(undefined)) })] export crate::fetch::headers::proto_delete, 1; with_declared(1)), 1);
    define(proto, "get", perry_runtime::fn_info!(#[realm(Headers.prototype.get, effects = { coerce(arg(0), ToPrimitive); stores(fresh); returns(prim(str) | prim(null)) })] export crate::fetch::headers::proto_get, 1; with_declared(1)), 1);
    define(proto, "has", perry_runtime::fn_info!(#[realm(Headers.prototype.has, effects = { coerce(arg(0), ToPrimitive); stores(fresh); returns(prim(bool)) })] export crate::fetch::headers::proto_has, 1; with_declared(1)), 1);
    define(proto, "set", perry_runtime::fn_info!(#[realm(Headers.prototype.set, effects = { coerce(arg(0), ToPrimitive); coerce(arg(1), ToPrimitive); stores(fresh); returns(prim(undefined)) })] export crate::fetch::headers::proto_set, 2; with_declared(2)), 2);
    define(proto, "getSetCookie", perry_runtime::fn_info!(#[realm(Headers.prototype.getSetCookie, effects = { stores(fresh); returns(fresh(Array.prototype, elems = [prim(str)])) })] export crate::fetch::headers::proto_get_set_cookie, 0; with_declared(0)), 0);
    define(proto, "keys", perry_runtime::fn_info!(#[realm(Headers.prototype.keys, effects = { stores(fresh); returns(fresh("%ArrayIteratorPrototype%", elems = [prim(str)])) })] export crate::fetch::headers::proto_keys, 0; with_declared(0)), 0);
    define(proto, "values", perry_runtime::fn_info!(#[realm(Headers.prototype.values, effects = { stores(fresh); returns(fresh("%ArrayIteratorPrototype%", elems = [prim(str)])) })] export crate::fetch::headers::proto_values, 0; with_declared(0)), 0);
    // WHATWG aliases `[Symbol.iterator]` to the very same function as
    // `entries`; axios requires that own prototype member.
    let entries = define(proto, "entries", perry_runtime::fn_info!(#[realm(Headers.prototype.entries, effects = { stores(fresh); returns(fresh("%ArrayIteratorPrototype%", elems = [array(prim(str), prim(str))])) })] export crate::fetch::headers::proto_entries, 0; with_declared(0)), 0);
    define(proto, "forEach", perry_runtime::fn_info!(#[realm(Headers.prototype.forEach, effects = { calls(arg(0), this = arg(1), args = [prim(str), prim(str), this]); stores(fresh); returns(prim(undefined)) })] export crate::fetch::headers::proto_for_each, 2; with_declared(1)), 1);
    define_iterator(proto, entries);
}
