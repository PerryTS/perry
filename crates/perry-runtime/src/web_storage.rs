//! Minimal Web Storage globals (`Storage`, `localStorage`, `sessionStorage`).
//!
//! Node 22 exposes these behind `--experimental-webstorage`; newer Node
//! exposes them by default. Perry's runtime has no process flag layer here, so
//! both storage areas are process-local in-memory stores.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::sync::atomic::Ordering;

use crate::closure::ClosureHeader;
use crate::object::{ObjectHeader, PropertyAttrs};

const TAG_UNDEFINED: u64 = crate::value::TAG_UNDEFINED;
const TAG_NULL: u64 = crate::value::TAG_NULL;
const STORAGE_QUOTA_BYTES: usize = 10 * 1024 * 1024;

#[derive(Clone, Copy, PartialEq, Eq)]
enum StorageKind {
    Local,
    Session,
}

thread_local! {
    static LOCAL_STORE: RefCell<BTreeMap<String, String>> = const { RefCell::new(BTreeMap::new()) };
    static SESSION_STORE: RefCell<BTreeMap<String, String>> = const { RefCell::new(BTreeMap::new()) };
}

crate::perry_thread_local! {
    /// Set while this module writes its own mirror of a stored key onto the
    /// storage object (`sync_named_property`): that write is the ordinary
    /// one, not the program's named-property [[Set]].
    static MIRROR_WRITE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// A program [[Set]] of String key `key` on a storage object: WebIDL
/// 3.9.2 legacy platform object [[Set]]: Storage has a named property
/// setter, so the write is `setItem(key, value)` (ToString of the value, a
/// quota error, the stored String mirrored as a named property); the object
/// itself never holds the program's value. `false`: not a storage object, or
/// this module's own mirror write.
pub(crate) fn storage_set_field(
    obj: *mut ObjectHeader,
    key: *const crate::StringHeader,
    value: f64,
) -> bool {
    let Some(kind) = storage_kind_from_value(crate::value::js_nanbox_pointer(obj as i64)) else {
        return false;
    };
    if key.is_null() || MIRROR_WRITE.with(|m| m.get()) {
        return false;
    }
    storage_set_item_impl(kind, crate::value::js_nanbox_string(key as i64), value);
    true
}

/// Does a store on `addr` belong to [`storage_set_field`]? `false` for this
/// module's own mirror writes.
pub(crate) fn storage_takes_store(addr: usize) -> bool {
    storage_kind_from_value(crate::value::js_nanbox_pointer(addr as i64)).is_some()
        && !MIRROR_WRITE.with(|m| m.get())
}

/// A program [[Delete]] of String key `key` on a storage object: WebIDL
/// 3.9.4 legacy platform object [[Delete]]: a key the area holds (a visible
/// named property: not one of the prototype's member names) is
/// `removeItem(key)`; any other key is the ordinary delete.
pub(crate) fn storage_delete_field(
    obj: *mut ObjectHeader,
    key: *const crate::StringHeader,
) -> Option<i32> {
    let kind = storage_kind_from_value(crate::value::js_nanbox_pointer(obj as i64))?;
    if key.is_null() || MIRROR_WRITE.with(|m| m.get()) {
        return None;
    }
    let name = js_string(crate::value::js_nanbox_string(key as i64));
    if reserved_storage_name(&name) || !with_store(kind, |s| s.contains_key(&name)) {
        return None;
    }
    storage_remove_item_impl(kind, crate::value::js_nanbox_string(key as i64));
    Some(1)
}

pub extern "C" fn storage_constructor_illegal(
    _closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    throw_error("Illegal constructor")
}

extern "C" fn storage_global_setter(
    _closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    _value: f64,
) -> f64 {
    f64::from_bits(TAG_UNDEFINED)
}

extern "C" fn storage_local_global_getter(
    _closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    storage_global_value(StorageKind::Local)
}

extern "C" fn storage_session_global_getter(
    _closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    storage_global_value(StorageKind::Session)
}

extern "C" fn storage_length_getter(
    _closure: *const ClosureHeader,
    this: crate::closure::JsThis,
) -> f64 {
    let Some(kind) = receiver_kind(this) else {
        return throw_type_error("Illegal invocation");
    };
    with_store(kind, |store| store.len() as f64)
}

extern "C" fn storage_get_item(
    _closure: *const ClosureHeader,
    this: crate::closure::JsThis,
    key: f64,
) -> f64 {
    let Some(kind) = receiver_kind(this) else {
        return throw_type_error("Illegal invocation");
    };
    storage_get_item_impl(kind, key)
}

extern "C" fn storage_set_item(
    _closure: *const ClosureHeader,
    this: crate::closure::JsThis,
    key: f64,
    value: f64,
) -> f64 {
    let Some(kind) = receiver_kind(this) else {
        return throw_type_error("Illegal invocation");
    };
    storage_set_item_impl(kind, key, value)
}

extern "C" fn storage_remove_item(
    _closure: *const ClosureHeader,
    this: crate::closure::JsThis,
    key: f64,
) -> f64 {
    let Some(kind) = receiver_kind(this) else {
        return throw_type_error("Illegal invocation");
    };
    storage_remove_item_impl(kind, key)
}

extern "C" fn storage_key(
    _closure: *const ClosureHeader,
    this: crate::closure::JsThis,
    index: f64,
) -> f64 {
    let Some(kind) = receiver_kind(this) else {
        return throw_type_error("Illegal invocation");
    };
    storage_key_impl(kind, index)
}

extern "C" fn storage_clear(_closure: *const ClosureHeader, this: crate::closure::JsThis) -> f64 {
    let Some(kind) = receiver_kind(this) else {
        return throw_type_error("Illegal invocation");
    };
    storage_clear_impl(kind)
}

pub(crate) fn is_storage_value(value: f64) -> bool {
    storage_kind_from_value(value).is_some()
}

pub(crate) fn dispatch_storage_method(object: f64, method_name: &str, args: &[f64]) -> Option<f64> {
    let kind = storage_kind_from_value(object)?;
    let undefined = f64::from_bits(TAG_UNDEFINED);
    let result = match method_name {
        "clear" => storage_clear_impl(kind),
        "getItem" => storage_get_item_impl(kind, args.first().copied().unwrap_or(undefined)),
        "key" => storage_key_impl(kind, args.first().copied().unwrap_or(undefined)),
        "removeItem" => storage_remove_item_impl(kind, args.first().copied().unwrap_or(undefined)),
        "setItem" => storage_set_item_impl(
            kind,
            args.first().copied().unwrap_or(undefined),
            args.get(1).copied().unwrap_or(undefined),
        ),
        _ => return None,
    };
    Some(result)
}

fn storage_get_item_impl(kind: StorageKind, key: f64) -> f64 {
    let key = js_string(key);
    with_store(kind, |store| match store.get(&key) {
        Some(value) => boxed_str(value),
        None => f64::from_bits(TAG_NULL),
    })
}

fn storage_set_item_impl(kind: StorageKind, key: f64, value: f64) -> f64 {
    let key = js_string(key);
    let value = js_string(value);
    if !store_item(kind, &key, &value) {
        return throw_quota_exceeded();
    }
    f64::from_bits(TAG_UNDEFINED)
}

/// `false`: over quota, nothing stored. A throw runs no Rust drop and would
/// leave the store borrowed, so the caller throws and the mirror is written
/// (which can throw) after the borrow.
fn store_item(kind: StorageKind, key: &str, value: &str) -> bool {
    let len = with_store_mut(kind, |store| {
        let old_value_len = store.get(key).map(|v| v.len()).unwrap_or(0);
        let current_size = storage_size(store);
        let new_size = current_size
            .saturating_sub(if old_value_len == 0 && !store.contains_key(key) {
                0
            } else {
                key.len() + old_value_len
            })
            .saturating_add(key.len())
            .saturating_add(value.len());
        if new_size > STORAGE_QUOTA_BYTES {
            return None;
        }
        store.insert(key.to_owned(), value.to_owned());
        #[cfg(target_os = "wasi")]
        if kind == StorageKind::Local {
            write_page_storage(crate::web_host::STORAGE_SET, &[key, value]);
        }
        Some(store.len())
    });
    let Some(len) = len else {
        return false;
    };
    sync_named_property(kind, key, Some(value));
    update_length(kind, len);
    true
}

fn storage_remove_item_impl(kind: StorageKind, key: f64) -> f64 {
    let key = js_string(key);
    let len = with_store_mut(kind, |store| {
        store.remove(&key)?;
        #[cfg(target_os = "wasi")]
        if kind == StorageKind::Local {
            write_page_storage(crate::web_host::STORAGE_REMOVE, &[&key]);
        }
        Some(store.len())
    });
    if let Some(len) = len {
        sync_named_property(kind, &key, None);
        update_length(kind, len);
    }
    f64::from_bits(TAG_UNDEFINED)
}

fn storage_key_impl(kind: StorageKind, index: f64) -> f64 {
    let number = crate::JSValue::from_bits(index.to_bits()).to_number();
    let idx = if number.is_nan() { 0.0 } else { number.trunc() };
    if idx < 0.0 {
        return f64::from_bits(TAG_NULL);
    }
    let idx = idx as usize;
    with_store(kind, |store| match store.keys().nth(idx) {
        Some(key) => boxed_str(key),
        None => f64::from_bits(TAG_NULL),
    })
}

/// The `localStorage` / `sessionStorage` getter: Node builds the area on the
/// first read. The instance is born here (its prototype is the family's, born
/// by the same ask), not at realm setup, so a program that never reads either
/// global never births `Storage`.
/// `get localStorage`'s answer (the thread's storage object), for a read of
/// the global key before the realm global exists (`js_global_accessor_get`).
pub(crate) fn local_storage_global_value() -> f64 {
    storage_global_value(StorageKind::Local)
}

/// `get sessionStorage`'s answer, as [`local_storage_global_value`].
pub(crate) fn session_storage_global_value() -> f64 {
    storage_global_value(StorageKind::Session)
}

fn storage_global_value(kind: StorageKind) -> f64 {
    let mut obj = storage_object(kind);
    if obj.is_null() {
        let proto = crate::object::builtin_prototype_value("Storage");
        let proto = crate::value::js_nanbox_get_pointer(proto) as *mut ObjectHeader;
        if proto.is_null() {
            return f64::from_bits(TAG_UNDEFINED);
        }
        obj = storage_object(kind);
        if obj.is_null() {
            obj = make_storage_object(kind, proto);
            let slot_ptr = match kind {
                StorageKind::Local => crate::object::LOCAL_STORAGE_PTR.erase(),
                StorageKind::Session => crate::object::SESSION_STORAGE_PTR.erase(),
            };
            slot_ptr.with_slot(|slot| {
                crate::gc::runtime_store_root_atomic_raw_i64(slot, obj as i64, Ordering::Release);
            });
            #[cfg(target_os = "wasi")]
            if kind == StorageKind::Local {
                load_page_storage();
                obj = storage_object(kind);
            }
        }
    }
    crate::value::js_nanbox_pointer(obj as i64)
}

/// `localStorage` for runtime callers. Reading the global first loads the page's entries.
#[cfg(target_os = "wasi")]
pub(crate) fn local_get(key: &str) -> Option<String> {
    local_storage_global_value();
    with_store(StorageKind::Local, |store| store.get(key).cloned())
}

/// `localStorage.setItem(key, value)`; `value` must survive a collection.
#[cfg(target_os = "wasi")]
pub(crate) fn local_set(key: &str, value: f64) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(value);
    local_storage_global_value();
    let key = scope.root_nanbox_f64(boxed_str(key));
    storage_set_item_impl(
        StorageKind::Local,
        key.get_nanbox_f64(),
        value.get_nanbox_f64(),
    );
}

/// [`local_set`] for a caller that drops a refused write instead of throwing.
#[cfg(target_os = "wasi")]
pub(crate) fn local_try_set(key: &str, value: &str) {
    local_storage_global_value();
    store_item(StorageKind::Local, key, value);
}

#[cfg(target_os = "wasi")]
pub(crate) fn local_remove(key: &str) {
    local_storage_global_value();
    storage_remove_item_impl(StorageKind::Local, boxed_str(key));
}

#[cfg(test)]
pub(crate) fn test_read_storage_globals() {
    storage_global_value(StorageKind::Local);
    storage_global_value(StorageKind::Session);
}

/// The area's own record of `key`, not the mirror.
#[cfg(test)]
pub(crate) fn test_local_item(key: &str) -> Option<String> {
    with_store(StorageKind::Local, |store| store.get(key).cloned())
}

fn storage_clear_impl(kind: StorageKind) -> f64 {
    let keys = with_store_mut(kind, |store| {
        let keys: Vec<String> = store.keys().cloned().collect();
        store.clear();
        #[cfg(target_os = "wasi")]
        if kind == StorageKind::Local {
            write_page_storage(crate::web_host::STORAGE_CLEAR, &[]);
        }
        keys
    });
    for key in keys {
        sync_named_property(kind, &key, None);
    }
    update_length(kind, 0);
    f64::from_bits(TAG_UNDEFINED)
}

/// `Storage.prototype`'s members, part of the family's birth.
pub(crate) fn install_storage_prototype(storage_proto: *mut ObjectHeader, ctor_value: f64) {
    if storage_proto.is_null() {
        return;
    }
    install_method(
        storage_proto,
        "clear",
        crate::fn_info!(#[realm(Storage.prototype.clear, constructible = true, effects = { returns(prim(undefined)) })] export crate::web_storage::storage_clear, 0; with_declared(0)),
    );
    install_method(
        storage_proto,
        "getItem",
        crate::fn_info!(#[realm(Storage.prototype.getItem, constructible = true, spec = {length = 0}, effects = { coerce(arg(0), ToPrimitive); returns(prim(str | null)) }, emit = metadata(realm_storage_method))] export crate::web_storage::storage_get_item, 1; with_declared(1)),
    );
    install_method(
        storage_proto,
        "key",
        crate::fn_info!(#[realm(Storage.prototype.key, constructible = true, spec = {length = 0}, effects = { coerce(arg(0), ToPrimitive); returns(prim(str | null)) }, emit = metadata(realm_storage_method))] export crate::web_storage::storage_key, 1; with_declared(1)),
    );
    install_method(
        storage_proto,
        "removeItem",
        crate::fn_info!(#[realm(Storage.prototype.removeItem, constructible = true, spec = {length = 0}, effects = { coerce(arg(0), ToPrimitive); returns(prim(undefined)) }, emit = metadata(realm_storage_method))] export crate::web_storage::storage_remove_item, 1; with_declared(1)),
    );
    install_method(
        storage_proto,
        "setItem",
        crate::fn_info!(#[realm(Storage.prototype.setItem, constructible = true, spec = {length = 0}, effects = { coerce(arg(0), ToPrimitive); coerce(arg(1), ToPrimitive); stores(arg(1) -> strkey(this)); returns(prim(undefined)) }, emit = metadata(realm_storage_method))] export crate::web_storage::storage_set_item, 2; with_declared(2)),
    );
    install_storage_length_accessor(storage_proto);

    let constructor_key = string("constructor");
    crate::object::define_builtin_data_property(
        storage_proto,
        constructor_key,
        ctor_value,
        "constructor".to_string(),
        PropertyAttrs::new(true, false, true),
    );
}

/// `globalThis.localStorage` / `globalThis.sessionStorage` (Node: accessors,
/// `sessionStorage` enumerable). Bound at realm setup, at the `Storage`
/// binding's position; the getters make the area on first read.
pub(crate) fn install_global_accessors(global: *mut ObjectHeader) {
    set_global_storage_property(global, realm_localStorage!(name), std::ptr::null_mut());
    set_global_storage_property(global, realm_sessionStorage!(name), std::ptr::null_mut());
}

/// `info` records the method's declared arity.
fn install_method(
    proto: *mut ObjectHeader,
    name: &str,
    info: *const crate::closure::JsFunctionInfo,
) {
    let closure = crate::closure::js_closure_alloc(info, 0);
    if closure.is_null() {
        return;
    }
    crate::object::set_bound_native_closure_name(closure, name);
    crate::object::set_builtin_closure_length(closure as usize, realm_storage_method!(length));
    crate::object::define_builtin_data_property(
        proto,
        string(name),
        crate::value::js_nanbox_pointer(closure as i64),
        name.to_string(),
        PropertyAttrs::new(true, true, true),
    );
    crate::object::set_builtin_property_attrs(
        closure as usize,
        "name".to_string(),
        PropertyAttrs::new(false, false, true),
    );
    crate::object::set_builtin_property_attrs(
        closure as usize,
        "length".to_string(),
        PropertyAttrs::new(false, false, true),
    );
}

fn install_storage_length_accessor(proto: *mut ObjectHeader) {
    let getter = crate::closure::js_closure_alloc(
        crate::fn_info!(#[realm("Storage.prototype.length.<get>", effects = { returns(prim(num)) })] export crate::web_storage::storage_length_getter, 0; with_name("get length"), with_declared(0), with_flags(crate::closure::FN_NON_CONSTRUCTOR)),
        0,
    );
    if getter.is_null() {
        return;
    }

    crate::object::set_bound_native_closure_name(getter, "get length");
    crate::object::js_object_set_field_by_name(
        proto,
        string("length"),
        f64::from_bits(TAG_UNDEFINED),
    );
    crate::object::set_builtin_accessor_descriptor(
        proto as usize,
        "length".to_string(),
        crate::object::AccessorDescriptor {
            get: crate::value::js_nanbox_pointer(getter as i64).to_bits(),
            set: 0,
        },
        PropertyAttrs::new(false, true, false),
    );
}

#[rustfmt::skip] fn make_storage_object(kind: StorageKind, proto: *mut ObjectHeader) -> *mut ObjectHeader {
    let obj = crate::object::js_object_alloc(0, 8);
    if obj.is_null() {
        return obj;
    }
    let proto_bits = crate::value::js_nanbox_pointer(proto as i64).to_bits();
    crate::object::prototype_chain::object_set_static_prototype(obj as usize, proto_bits);
    update_length_on_obj(obj, 0);
    // Its members live on `Storage.prototype` (node); its own properties are
    // `length` and the stored keys' mirrors. A program [[Set]] / [[Delete]]
    // on it is the named setter / deleter (`storage_set_field`), which a
    // shape-keyed store cache must not answer.
    unsafe { crate::object::proto_validity::mark_exotic_read_receiver(obj as usize) };
    match kind {
        StorageKind::Local => LOCAL_STORE.with(|s| s.borrow_mut().clear()),
        StorageKind::Session => SESSION_STORE.with(|s| s.borrow_mut().clear()),
    }
    obj
}

/// The global's `localStorage` / `sessionStorage` accessor (the global
/// object's static layout declares both as accessors; the getter reads the
/// rooted store object, so `_value` is not a property value).
fn set_global_storage_property(global: *mut ObjectHeader, name: &str, _value: *mut ObjectHeader) {
    let getter_fn = match name {
        "localStorage" => crate::fn_info!(#[realm("localStorage.<get>", spec = {name = property_key}, effects = { returns(fresh(Storage.prototype)) }, emit = metadata(realm_localStorage))] export crate::web_storage::storage_local_global_getter, 0; with_declared(0), with_flags(crate::closure::FN_NON_CONSTRUCTOR)),
        _ => crate::fn_info!(#[realm("sessionStorage.<get>", spec = {name = property_key}, effects = { returns(fresh(Storage.prototype)) }, emit = metadata(realm_sessionStorage))] export crate::web_storage::storage_session_global_getter, 0; with_declared(0), with_flags(crate::closure::FN_NON_CONSTRUCTOR)),
    };
    let getter = crate::closure::js_closure_alloc(getter_fn, 0);
    let setter = crate::closure::js_closure_alloc(
        crate::fn_info!(#[realm(realm_decl! { "localStorage.<set>", provider = closure_alloc; "sessionStorage.<set>", provider = closure_alloc; })] export crate::web_storage::storage_global_setter, 1; with_declared(1), with_flags(crate::closure::FN_NON_CONSTRUCTOR)),
        0,
    );
    if !getter.is_null() && !setter.is_null() {
        crate::object::set_bound_native_closure_name(getter, name);
        crate::object::set_builtin_accessor_descriptor(
            global as usize,
            name.to_string(),
            crate::object::AccessorDescriptor {
                get: crate::value::js_nanbox_pointer(getter as i64).to_bits(),
                set: crate::value::js_nanbox_pointer(setter as i64).to_bits(),
            },
            // node: `localStorage` is not enumerable, `sessionStorage` is.
            PropertyAttrs::new(false, name != "localStorage", true),
        );
    }
}

fn receiver_kind(this: crate::closure::JsThis) -> Option<StorageKind> {
    let this = this.as_f64();
    storage_kind_from_value(this)
}

fn storage_kind_from_value(value: f64) -> Option<StorageKind> {
    let this = value;
    let ptr = crate::value::js_nanbox_get_pointer(this);
    if ptr == 0 {
        return None;
    }
    if ptr == crate::object::LOCAL_STORAGE_PTR.load(Ordering::Acquire) {
        Some(StorageKind::Local)
    } else if ptr == crate::object::SESSION_STORAGE_PTR.load(Ordering::Acquire) {
        Some(StorageKind::Session)
    } else {
        None
    }
}

fn storage_object(kind: StorageKind) -> *mut ObjectHeader {
    let ptr = match kind {
        StorageKind::Local => crate::object::LOCAL_STORAGE_PTR.load(Ordering::Acquire),
        StorageKind::Session => crate::object::SESSION_STORAGE_PTR.load(Ordering::Acquire),
    };
    ptr as *mut ObjectHeader
}

fn with_store<R>(kind: StorageKind, f: impl FnOnce(&BTreeMap<String, String>) -> R) -> R {
    match kind {
        StorageKind::Local => LOCAL_STORE.with(|s| f(&s.borrow())),
        StorageKind::Session => SESSION_STORE.with(|s| f(&s.borrow())),
    }
}

fn with_store_mut<R>(kind: StorageKind, f: impl FnOnce(&mut BTreeMap<String, String>) -> R) -> R {
    match kind {
        StorageKind::Local => LOCAL_STORE.with(|s| f(&mut s.borrow_mut())),
        StorageKind::Session => SESSION_STORE.with(|s| f(&mut s.borrow_mut())),
    }
}

/// Mirror a `localStorage` change into the page, which keeps it across loads.
#[cfg(target_os = "wasi")]
fn write_page_storage(op: u8, strings: &[&str]) {
    let mut request = Vec::new();
    for value in strings {
        crate::web_host::put(&mut request, value.as_bytes());
    }
    crate::web_host::call(op, &request);
}

#[cfg(target_os = "wasi")]
fn load_page_storage() {
    use crate::web_host::{STORAGE_LOAD, call, take_string};
    let Some(reply) = call(STORAGE_LOAD, &[]) else {
        return;
    };
    let mut input = reply.as_slice();
    while let (Some(key), Some(value)) = (take_string(&mut input), take_string(&mut input)) {
        let len = with_store_mut(StorageKind::Local, |store| {
            store.insert(key.clone(), value.clone());
            store.len()
        });
        sync_named_property(StorageKind::Local, &key, Some(&value));
        update_length(StorageKind::Local, len);
    }
}

fn storage_size(store: &BTreeMap<String, String>) -> usize {
    store.iter().map(|(k, v)| k.len() + v.len()).sum()
}

/// Write the mirror of `key`: a definition of its own property, so that no
/// inherited setter runs (as in node, where a store on an area runs none).
fn sync_named_property(kind: StorageKind, key: &str, value: Option<&str>) {
    if reserved_storage_name(key) || storage_object(kind).is_null() {
        return;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let value = value.map(|value| scope.root_nanbox_f64(boxed_str(value)));
    let key = scope.root_string_ptr(string(key));
    MIRROR_WRITE.with(|writing| {
        crate::exception::with_flag_set(writing, || {
            key.with_const_ptr::<crate::StringHeader, _>(|key| match &value {
                Some(value) => unsafe {
                    crate::object::object_ops::define_property_force_store_value(
                        storage_object(kind),
                        key,
                        value.get_nanbox_f64(),
                    );
                },
                None => {
                    crate::object::js_object_delete_field(storage_object(kind), key);
                }
            })
        })
    });
}

fn update_length(kind: StorageKind, len: usize) {
    let obj = storage_object(kind);
    if !obj.is_null() {
        update_length_on_obj(obj, len);
    }
}

fn update_length_on_obj(obj: *mut ObjectHeader, len: usize) {
    crate::object::clear_property_attrs(obj as usize, "length");
    crate::object::define_builtin_data_property(
        obj,
        string("length"),
        len as f64,
        "length".to_string(),
        PropertyAttrs::new(false, false, true),
    );
}

fn reserved_storage_name(key: &str) -> bool {
    matches!(
        key,
        "length" | "clear" | "getItem" | "key" | "removeItem" | "setItem" | "constructor"
    )
}

pub(crate) fn js_string(value: f64) -> String {
    let hdr = crate::builtins::js_string_coerce(value);
    if hdr.is_null() {
        return String::new();
    }
    unsafe {
        let data = (hdr as *const u8).add(std::mem::size_of::<crate::StringHeader>());
        let len = (*hdr).byte_len as usize;
        String::from_utf8_lossy(std::slice::from_raw_parts(data, len)).into_owned()
    }
}

fn string(value: &str) -> *mut crate::StringHeader {
    crate::string::js_string_from_bytes(value.as_ptr(), value.len() as u32)
}

fn boxed_str(value: &str) -> f64 {
    crate::value::js_nanbox_string(string(value) as i64)
}

fn throw_error(message: &str) -> f64 {
    let msg = string(message);
    crate::exception::throw_core(crate::error::CoreError::error(msg))
}

fn throw_type_error(message: &str) -> f64 {
    let msg = string(message);
    crate::exception::throw_core(crate::error::CoreError::type_error(msg))
}

fn throw_quota_exceeded() -> f64 {
    let msg = string("The quota has been exceeded.");
    crate::exception::throw_core(crate::error::CoreError::named(b"QuotaExceededError", msg))
}
