//! `URLSearchParams` class — query-string entries collection + FFI surface.

use super::*;

// ============================================================================
// URLSearchParams implementation
// ============================================================================

/// Field indices for URLSearchParams object
pub(crate) const URL_SEARCH_PARAMS_ENTRIES: u32 = 0; // Array of [key, value] pairs
/// When set to a NaN-boxed URL pointer, mutations on this params object
/// propagate back to the URL's `search` field and re-derive `href`. Empty
/// (TAG_UNDEFINED) for free-standing URLSearchParams created via
/// `new URLSearchParams(...)`.
pub(crate) const URL_SEARCH_PARAMS_OWNER: u32 = 1;

/// The spelling of the entries slot's key on `runtime_layouts::URL_SEARCH_PARAMS`.
/// Both slots are private entries (like URL's components), so no own-key
/// reader lists them and no script can name them.
const URL_SEARCH_PARAMS_ENTRIES_KEY: &str = "#<perry:url-search-params-entries>";

/// The entries array, or one of its `[name, value]` pairs, as the value its
/// slot holds: a `POINTER_TAG` array pointer. The slots are JS value slots (a
/// field of the params object, an element of the entries array), so the edge
/// carries its tag like every other value. One body for all the writers.
#[inline(never)]
fn entries_value(array: *mut ArrayHeader) -> f64 {
    crate::value::js_nanbox_pointer(array as i64)
}

/// The array an entries slot holds; null for a slot that holds no pointer.
#[inline(never)]
fn entries_array_of(slot_value: f64) -> *mut ArrayHeader {
    crate::value::js_nanbox_get_pointer(slot_value) as *mut ArrayHeader
}

/// True when a keys array leads with the native params' private entries
/// slot. Only the layout carries that key as a private entry, so an ordinary
/// object whose first key has the same spelling never passes.
///
/// # Safety
/// `keys` is a live eager keys array with at least one key.
unsafe fn keys_lead_with_entries_slot(keys: *const ArrayHeader) -> bool {
    crate::object::key_attrs::keys_entry(keys, 0) & crate::object::key_attrs::ENTRY_PRIVATE != 0
        && crate::string::with_string_value_bytes(crate::array::js_array_get_f64(keys, 0), |b| {
            b == URL_SEARCH_PARAMS_ENTRIES_KEY.as_bytes()
        }) == Some(true)
}

/// Hidden field installed on a `class X extends URLSearchParams` instance by
/// `js_url_search_params_subclass_init`, holding the native backing params
/// object that the inherited method surface actually operates on.
pub(crate) const URL_SEARCH_PARAMS_BACKING_KEY: &[u8] = b"__perry_usp_backing__";

/// Idle until an instance of a `class X extends URLSearchParams` exists: no
/// object has a backing before (#18821).
static ANY_BACKING: crate::registry_latch::RegistryLatch =
    crate::registry_latch::RegistryLatch::new();

/// Resolve a URLSearchParams method receiver to the native params object it
/// operates on.
///
/// `new URLSearchParams(...)` returns a native object (entries at slot 0)
/// directly. A `class X extends URLSearchParams` instance is a plain object
/// that carries the native params under [`URL_SEARCH_PARAMS_BACKING_KEY`]; every
/// read/write funnels through here so the inherited surface behaves correctly on
/// the subclass (Next's `ReadonlyURLSearchParams` — a `class extends
/// URLSearchParams` — is on the logout path). A native params object is its
/// own list holder and is returned unchanged; any other receiver yields the
/// backing it carries as an OWN data property (the only place
/// `js_url_search_params_subclass_init` stores it), read by its static bytes:
/// no key string, no prototype-chain [[Get]]. Null when it carries none: the
/// slots of an object that is no params object are its own.
pub(crate) fn resolve_search_params_receiver(params: *mut ObjectHeader) -> *mut ObjectHeader {
    if params.is_null() || shape_is_url_search_params(params) {
        return params;
    }
    url_search_params_backing_of(crate::value::js_nanbox_pointer(params as i64))
        .unwrap_or(std::ptr::null_mut())
}

/// The native backing params for a `class X extends URLSearchParams` instance,
/// or `None` for a native URLSearchParams / any other object. Lets the runtime
/// method dispatcher (`native_call_method`) recognize a subclass instance whose
/// `r.get()`/`r.has()`/… lowered generically (the HIR method-lowering only fires
/// for a statically `URLSearchParams`-typed receiver, not a subclass type).
pub(crate) fn url_search_params_backing_of(object: f64) -> Option<*mut ObjectHeader> {
    if ANY_BACKING.is_idle() {
        return None;
    }
    let jv = crate::value::JSValue::from_bits(object.to_bits());
    if !jv.is_pointer() {
        return None;
    }
    let obj = crate::value::js_nanbox_get_pointer(object) as *mut ObjectHeader;
    if obj.is_null() {
        return None;
    }
    // Only an ORDINARY object can carry the named backing field, so every
    // other pointer receiver is decided here — before the handle scope and
    // the key-string allocation below.
    //
    // This probe sits on two type-erased hot paths: `js_get_iterator` (every
    // `for…of` over a pointer value reaches it before the collection arms)
    // and the generic `js_native_call_method` dispatch. Both hand it Maps,
    // Sets, arrays, closures and Date cells, none of which have named fields
    // at all — and each such call was allocating a heap string for the key,
    // rooting the receiver across it, and running a full by-name lookup only
    // to return `None`. On a 4k-entity ECS archetype-migration frame that was
    // ~14% of GetIterator and ~16% of native method dispatch.
    //
    // The gate is the same one `shape_is_url_search_params` already applies a
    // few lines below, for the same reason (#5964: a Date cell read at
    // `ObjectHeader` offsets faults). A `class X extends URLSearchParams`
    // instance — the #6710 case this function exists for — IS an ordinary
    // object, so it still reaches the lookup.
    // SAFETY: `try_read_gc_header` classifies the address before reading, and
    // rejects handles, slab buffers and anything without a plausible header.
    match unsafe { crate::value::addr_class::try_read_gc_header(obj as usize) } {
        Some(header) if crate::gc_type_is_object!(header.obj_type) => {}
        _ => return None,
    }
    // `js_url_search_params_subclass_init` stores the backing as an OWN data
    // property of the instance, so read only the receiver's own keys by their
    // static bytes: no key string, no handle scope, no prototype-chain [[Get]].
    // (The by-name chain walk cost every GetIterator over an ordinary iterable
    // a key allocation plus a full inherited lookup that found nothing.)
    let backing = crate::object::js_object_get_own_field_or_undef(
        object,
        URL_SEARCH_PARAMS_BACKING_KEY.as_ptr(),
        URL_SEARCH_PARAMS_BACKING_KEY.len(),
    );
    let backing = crate::value::JSValue::from_bits(backing.to_bits());
    if backing.is_pointer() {
        let ptr = backing.as_pointer::<ObjectHeader>() as *mut ObjectHeader;
        if shape_is_url_search_params(ptr) {
            return Some(ptr);
        }
    }
    None
}

/// `super(init)` for `class X extends URLSearchParams`. Builds a native
/// URLSearchParams from `init` and stashes it on `this` under
/// [`URL_SEARCH_PARAMS_BACKING_KEY`]; the inherited method surface resolves it
/// via [`resolve_search_params_receiver`]. Returns undefined (super's value).
#[unsafe(no_mangle)]
pub extern "C" fn js_url_search_params_subclass_init(this: f64, init: f64) -> f64 {
    let undef = f64::from_bits(crate::value::TAG_UNDEFINED);
    let this_jv = crate::value::JSValue::from_bits(this.to_bits());
    if !this_jv.is_pointer() {
        return undef;
    }
    let this_obj = crate::value::js_nanbox_get_pointer(this) as *mut ObjectHeader;
    if this_obj.is_null() {
        return undef;
    }
    // Every allocation below can move `this`, `init` and the backing.
    let scope = crate::gc::RuntimeHandleScope::new();
    let this_handle = scope.root_raw_mut_ptr(this_obj);
    let init = scope.root_nanbox_f64(init);
    // The backing is there, empty, before `init` is read: reading it runs user
    // code, which can use `this`.
    let backing = scope.root_raw_mut_ptr(js_url_search_params_new_empty());
    let key = js_string_from_bytes(
        URL_SEARCH_PARAMS_BACKING_KEY.as_ptr(),
        URL_SEARCH_PARAMS_BACKING_KEY.len() as u32,
    );
    let value = backing
        .with_mut_ptr::<ObjectHeader, _>(|backing| crate::value::js_nanbox_pointer(backing as i64));
    ANY_BACKING.arm();
    this_handle.with_mut_ptr::<ObjectHeader, _>(|this| {
        crate::object::js_object_set_field_by_name(this, key, value);
    });
    let this = this_handle
        .with_mut_ptr::<ObjectHeader, _>(|this| crate::value::js_nanbox_pointer(this as i64));
    fill_params(&backing, init.get_nanbox_f64(), this);
    undef
}

/// Reached only from codegen-emitted IR (the `Expr::SuperCall` URLSearchParams
/// arm); pin it so the auto-optimize bitcode rebuild's dead-strip can't drop it.
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_URL_SEARCH_PARAMS_SUBCLASS_INIT: extern "C" fn(f64, f64) -> f64 =
    js_url_search_params_subclass_init;

fn throw_invalid_query_pair_tuple() -> ! {
    let msg = b"Each query pair must be an iterable [name, value] tuple";
    let s = js_string_from_bytes(msg.as_ptr(), msg.len() as u32);
    crate::node_submodules::register_error_code_pub(s, "ERR_INVALID_TUPLE");
    crate::exception::throw_core(crate::error::CoreError::type_error(s))
}

fn throw_query_pairs_not_iterable() -> ! {
    let msg = b"Query pairs must be iterable";
    let s = js_string_from_bytes(msg.as_ptr(), msg.len() as u32);
    crate::node_submodules::register_error_code_pub(s, "ERR_ARG_NOT_ITERABLE");
    crate::exception::throw_core(crate::error::CoreError::type_error(s))
}

fn throw_missing_args(name_and_value: bool) -> ! {
    let message: &[u8] = if name_and_value {
        b"The \"name\" and \"value\" arguments must be specified"
    } else {
        b"The \"name\" argument must be specified"
    };
    let msg = js_string_from_bytes(message.as_ptr(), message.len() as u32);
    crate::node_submodules::register_error_code_pub(msg, "ERR_MISSING_ARGS");
    crate::exception::throw_core(crate::error::CoreError::type_error(msg))
}

#[unsafe(no_mangle)]
pub extern "C" fn js_url_search_params_throw_missing_args(kind: i32) -> f64 {
    throw_missing_args(kind == 2)
}

/// The URLSearchParams update steps: serialize the list of `params` and make
/// it the owning URL's query (an empty list clears the query). No-op when the
/// params object has no owner URL.
pub(crate) unsafe fn maybe_sync_params_to_owner(params: *mut ObjectHeader) {
    let params = resolve_search_params_receiver(params);
    if params.is_null() {
        return;
    }
    let owner_f = crate::object::js_object_get_field_f64(params, URL_SEARCH_PARAMS_OWNER);
    let Some(owner) = object_from_f64(owner_f) else {
        return;
    };
    let serialized = serialize_entries(params);
    let query = (!serialized.is_empty()).then_some(serialized.as_str());
    let _ = super::href::set(owner, super::href::Setter::Query(query));
}

/// `application/x-www-form-urlencoded` serialization of the list of `params`.
fn serialize_entries(params: *mut ObjectHeader) -> String {
    let list = entries_value(entries_array(params));
    let mut out = String::new();
    for i in 0..list_length(list) {
        let pair = element(list, i);
        if i > 0 {
            out.push('&');
        }
        push_encoded(&mut out, element(pair, 0));
        out.push('=');
        push_encoded(&mut out, element(pair, 1));
    }
    out
}

fn push_encoded(out: &mut String, text: f64) {
    let ascii = crate::string::with_string_value_bytes(text, |bytes| {
        // An ASCII payload is the text; any other is read as UTF-8 first.
        let ascii = std::str::from_utf8(bytes)
            .ok()
            .filter(|text| text.is_ascii());
        ascii.map(|text| push_url_encoded(out, text)).is_some()
    });
    if ascii != Some(true) {
        push_url_encoded(out, &get_string_content(text));
    }
}

/// `url.searchParams`: the URL's URLSearchParams object, made from its query
/// on the first read and kept in its slot (node's `#searchParams`), so every
/// read returns the same object.
pub(crate) fn url_search_params(url: *mut ObjectHeader) -> f64 {
    let held = super::href::url_slot(url, super::parse::URL_SEARCH_PARAMS);
    if object_from_f64(held).is_some() {
        return held;
    }
    let entries = super::href::query_string(url)
        .map(|q| parse_query_string(&q))
        .unwrap_or_default();
    let scope = crate::gc::RuntimeHandleScope::new();
    let url_h = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(url as i64));
    let params = create_url_search_params_object(entries);
    let params_v = crate::value::js_nanbox_pointer(params as i64);
    let url = crate::value::js_nanbox_get_pointer(url_h.get_nanbox_f64()) as *mut ObjectHeader;
    js_object_set_field_f64(params, URL_SEARCH_PARAMS_OWNER, url_h.get_nanbox_f64());
    js_object_set_field_f64(url, super::parse::URL_SEARCH_PARAMS, params_v);
    params_v
}

/// After `url.search = ...` / `url.href = ...`: the URL's searchParams object,
/// when it has one, takes the list of the new query (same object).
pub(crate) fn reset_url_search_params(url: *mut ObjectHeader) {
    let held = super::href::url_slot(url, super::parse::URL_SEARCH_PARAMS);
    let Some(params) = object_from_f64(held) else {
        return;
    };
    let entries = super::href::query_string(url)
        .map(|q| parse_query_string(&q))
        .unwrap_or_default();
    store_entries(params, entries);
}

/// Replace the list of `params` with `entries` (no owner sync).
fn store_entries(params: *mut ObjectHeader, entries: Vec<(String, String)>) {
    let params = resolve_search_params_receiver(params);
    if params.is_null() {
        return;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let params_h = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(params as i64));
    let array = entries_array_from(entries);
    let params =
        crate::value::js_nanbox_get_pointer(params_h.get_nanbox_f64()) as *mut ObjectHeader;
    js_object_set_field_f64(params, URL_SEARCH_PARAMS_ENTRIES, entries_value(array));
}

/// Replace the list of `params` with `entries` and run the update steps.
fn update_entries(params: *mut ObjectHeader, entries: Vec<(String, String)>) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let params_h = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(params as i64));
    store_entries(params, entries);
    let params =
        crate::value::js_nanbox_get_pointer(params_h.get_nanbox_f64()) as *mut ObjectHeader;
    unsafe { maybe_sync_params_to_owner(params) };
}

/// A new entries array of `[name, value]` pairs.
fn entries_array_from(entries: Vec<(String, String)>) -> *mut ArrayHeader {
    let scope = crate::gc::RuntimeHandleScope::new();
    let list = scope.root_nanbox_f64(entries_value(js_array_alloc(entries.len() as u32)));
    for (key, value) in entries {
        let key = scope.root_nanbox_f64(create_string_f64(&key));
        let value = create_string_f64(&value);
        push_entry(&list, key.get_nanbox_f64(), value);
    }
    entries_array_of(list.get_nanbox_f64())
}

/// A new entries array of the list `query` spells.
fn entries_array_of_query(query: &str) -> *mut ArrayHeader {
    let scope = crate::gc::RuntimeHandleScope::new();
    let list = scope.root_nanbox_f64(entries_value(js_array_alloc(
        query_pairs(query).count() as u32
    )));
    let key = scope.root_nanbox_f64(f64::from_bits(crate::value::TAG_UNDEFINED));
    for (name, value) in query_pairs(query) {
        key.set_nanbox_f64(decoded_string(name));
        let value = decoded_string(value);
        push_entry(&list, key.get_nanbox_f64(), value);
    }
    entries_array_of(list.get_nanbox_f64())
}

fn decoded_string(text: &str) -> f64 {
    if text.bytes().any(|b| matches!(b, b'%' | b'+')) {
        create_string_f64(&url_decode(text))
    } else {
        create_string_f64(text)
    }
}

/// Append `[name, value]` to the entries array rooted in `list`.
fn push_entry(list: &crate::gc::RuntimeHandle<'_>, name: f64, value: f64) {
    let pair = fresh_pair(name, value);
    let array = js_array_push_f64(entries_array_of(list.get_nanbox_f64()), pair);
    list.set_nanbox_f64(entries_value(array));
}

/// The names and values of a query string, such as "?foo=bar&baz=qux" or
/// "foo=bar&baz=qux", as they are written.
fn query_pairs(query: &str) -> impl Iterator<Item = (&str, &str)> {
    let query = query.strip_prefix('?').unwrap_or(query);
    let pairs = query.split('&').filter(|pair| !pair.is_empty());
    pairs.map(|pair| pair.split_once('=').unwrap_or((pair, "")))
}

/// Parse a query string into key-value pairs
pub(crate) fn parse_query_string(query: &str) -> Vec<(String, String)> {
    query_pairs(query)
        .map(|(name, value)| (url_decode(name), url_decode(value)))
        .collect()
}

fn coerce_search_param_arg(value: f64) -> String {
    string_from_header(usv_string(value))
}

/// WebIDL conversion of a method's arguments, in order. A `toString` is user
/// code: it can collect, so the params are read back from a root, and it can
/// throw, which skips Rust drops, so no `String` exists before the last one ran.
fn coerce_method_args<const N: usize>(
    params: *mut ObjectHeader,
    args: [f64; N],
) -> (*mut ObjectHeader, [String; N]) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let (params, args) = root_method_args(&scope, params, args);
    let texts = args.map(|arg| get_string_content(arg.get_nanbox_f64()));
    (params.with_mut_ptr(|params| params), texts)
}

/// [`coerce_method_args`] as the strings an entry stores, each in its root.
fn root_method_args<'s, const N: usize>(
    scope: &'s crate::gc::RuntimeHandleScope,
    params: *mut ObjectHeader,
    args: [f64; N],
) -> (
    crate::gc::RuntimeHandle<'s>,
    [crate::gc::RuntimeHandle<'s>; N],
) {
    let params = scope.root_raw_mut_ptr(params);
    let args = args.map(|arg| scope.root_nanbox_f64(arg));
    for arg in &args {
        let text = usv_string_value(arg.get_nanbox_f64());
        // An entry can share it with a variable that `+=` would extend in place.
        crate::string::addref_heap_string_bits(text.to_bits());
        arg.set_nanbox_f64(text);
    }
    (params, args)
}

/// WebIDL USVString: `String(value)` with a lone surrogate read as one U+FFFD,
/// not one per byte.
fn usv_string(value: f64) -> *mut crate::StringHeader {
    let text = js_url_coerce_string(value);
    if !text.is_null()
        && unsafe { (*text).flags } & crate::string::STRING_FLAG_HAS_LONE_SURROGATES != 0
    {
        return crate::string::js_string_to_well_formed(text);
    }
    text
}

/// [`usv_string`] as the value an entry slot stores.
fn usv_string_value(value: f64) -> f64 {
    crate::value::js_nanbox_string(usv_string(value) as i64)
}

/// Create a URLSearchParams object from entries
pub(crate) fn create_url_search_params_object(entries: Vec<(String, String)>) -> *mut ObjectHeader {
    params_over_entries(entries_value(entries_array_from(entries)))
}

/// A URLSearchParams object that owns the entries array `entries`.
fn params_over_entries(entries: f64) -> *mut ObjectHeader {
    let scope = crate::gc::RuntimeHandleScope::new();
    let entries = scope.root_nanbox_f64(entries);
    // The layout's prototype family names `%URLSearchParams.prototype%`, which
    // the family's birth builds (a lazy family): birth it before the first
    // instance (#12697), or the instance's [[Prototype]] word would be empty.
    if crate::object::shapes::identity_prototype_word(
        crate::closure::shape::INTRINSIC_SERIAL_URL_SEARCH_PARAMS,
    ) == 0
    {
        crate::array::intrinsic_prototype_addr(
            crate::object::BuiltinConstructorIdentity::URLSearchParams,
        );
    }
    let obj = unsafe {
        crate::object::layout_desc::perry_alloc_layout(
            crate::object::runtime_layouts::URL_SEARCH_PARAMS::desc(),
        )
    };
    // Owner starts as undefined; a URL's `searchParams` getter sets it when it
    // makes this object as the URL's own.
    js_object_set_field_f64(
        obj,
        URL_SEARCH_PARAMS_OWNER,
        f64::from_bits(crate::value::TAG_UNDEFINED),
    );

    js_object_set_field_f64(obj, URL_SEARCH_PARAMS_ENTRIES, entries.get_nanbox_f64());
    obj
}

/// Get entries from a URLSearchParams object
pub(crate) fn get_url_search_params_entries(params: *mut ObjectHeader) -> Vec<(String, String)> {
    // Subclass instances carry the native params under a hidden backing field.
    let params = resolve_search_params_receiver(params);
    if params.is_null() {
        return Vec::new();
    }

    let entries_f64 = crate::object::js_object_get_field_f64(params, URL_SEARCH_PARAMS_ENTRIES);
    let entries_ptr = entries_array_of(entries_f64);

    if entries_ptr.is_null() {
        return Vec::new();
    }

    let mut result = Vec::new();
    let len = unsafe { (*entries_ptr).length } as usize;

    for i in 0..len {
        let pair_f64 = crate::array::js_array_get_f64(entries_ptr, i as u32);
        let pair_ptr = entries_array_of(pair_f64);

        if !pair_ptr.is_null() {
            let key_f64 = crate::array::js_array_get_f64(pair_ptr, 0);
            let value_f64 = crate::array::js_array_get_f64(pair_ptr, 1);

            let key = get_string_content(key_f64);
            let value = get_string_content(value_f64);
            result.push((key, value));
        }
    }

    result
}

/// The entries array of `params` (a subclass instance reads its backing).
fn entries_array(params: *mut ObjectHeader) -> *mut ArrayHeader {
    let params = resolve_search_params_receiver(params);
    if params.is_null() {
        return std::ptr::null_mut();
    }
    entries_array_of(crate::object::js_object_get_field_f64(
        params,
        URL_SEARCH_PARAMS_ENTRIES,
    ))
}

/// The stored `[name, value]` string values of `params`, in list order.
fn stored_pairs(params: *mut ObjectHeader) -> Vec<(f64, f64)> {
    let entries = entries_array(params);
    if entries.is_null() {
        return Vec::new();
    }
    let len = unsafe { (*entries).length };
    let mut out = Vec::with_capacity(len as usize);
    for i in 0..len {
        let pair = entries_array_of(crate::array::js_array_get_f64(entries, i));
        if !pair.is_null() {
            out.push((
                crate::array::js_array_get_f64(pair, 0),
                crate::array::js_array_get_f64(pair, 1),
            ));
        }
    }
    out
}

/// The value of the first pair of `params` with the name `name`, a method's
/// argument, and nothing is copied to find it.
fn first_value(params: *mut ObjectHeader, name: f64) -> Option<f64> {
    // An ASCII string is its own USVString.
    let direct = crate::string::with_string_value_bytes(name, |name| {
        name.is_ascii().then(|| find_value(params, name))
    });
    direct.flatten().unwrap_or_else(|| {
        let (params, [name]) = coerce_method_args(params, [name]);
        find_value(params, name.as_bytes())
    })
}

/// [`first_value`] of the text `name`. A leaf: nothing is allocated.
fn find_value(params: *mut ObjectHeader, name: &[u8]) -> Option<f64> {
    if params.is_null() {
        return None;
    }
    let params = resolve_search_params_receiver(params);
    let entries = crate::object::js_object_get_field_f64(params, URL_SEARCH_PARAMS_ENTRIES);
    let list = entries_array_of(entries);
    if list.is_null() {
        return None;
    }
    (0..unsafe { (*list).length }).find_map(|i| {
        let pair = element(entries, i);
        let key = element(pair, 0);
        let same = crate::string::with_string_value_bytes(key, |key| key == name) == Some(true);
        same.then(|| element(pair, 1))
    })
}

/// Element `index` of `array`, a value as its slot holds it: the read of a
/// tagged array is the short one.
fn element(array: f64, index: u32) -> f64 {
    crate::array::js_array_get_f64(array.to_bits() as *const ArrayHeader, index)
}

/// The length of the entries array `list`; 0 for a value that is none.
fn list_length(list: f64) -> u32 {
    let list = entries_array_of(list);
    if list.is_null() {
        return 0;
    }
    unsafe { (*list).length }
}

/// The stored `[name, value]` strings at `index` of the list of the native
/// params `params` as it is now, or `None` past its end.
pub(crate) fn stored_pair_at(params: *mut ObjectHeader, index: u32) -> Option<(f64, f64)> {
    let entries = entries_array_of(crate::object::js_object_get_field_f64(
        params,
        URL_SEARCH_PARAMS_ENTRIES,
    ));
    if entries.is_null() || index >= unsafe { (*entries).length } {
        return None;
    }
    let pair = entries_array_of(crate::array::js_array_get_f64(entries, index));
    if pair.is_null() {
        return None;
    }
    Some((
        crate::array::js_array_get_f64(pair, 0),
        crate::array::js_array_get_f64(pair, 1),
    ))
}

/// A fresh `[name, value]` array over two stored strings.
pub(crate) fn fresh_pair(name: f64, value: f64) -> f64 {
    entries_value(crate::array::js_array_from_f64([name, value].as_ptr(), 2))
}

/// True when the stored string `value` spells `text`.
fn stored_eq(value: f64, text: &str) -> bool {
    crate::string::with_string_value_bytes(value, |bytes| bytes == text.as_bytes())
        .unwrap_or_else(|| get_string_content(value) == text)
}

/// An array of fresh `[name, value]` pairs over the stored strings.
fn pairs_array(params: *mut ObjectHeader) -> f64 {
    let pairs = stored_pairs(params);
    let scope = crate::gc::RuntimeHandleScope::new();
    let mut handles_keep = crate::gc::RootedSlice::new();
    let handles: Vec<_> = pairs
        .iter()
        .map(|&(k, v)| {
            (
                scope.root_nanbox_f64(k).held(&mut handles_keep),
                scope.root_nanbox_f64(v).held(&mut handles_keep),
            )
        })
        .collect();
    let arr_h = scope.root_nanbox_f64(entries_value(js_array_alloc(pairs.len() as u32)));
    for (k, v) in &handles {
        let mut pair = js_array_alloc(2);
        pair = js_array_push_f64(pair, k.get_nanbox_f64());
        pair = js_array_push_f64(pair, v.get_nanbox_f64());
        let arr = js_array_push_f64(
            entries_array_of(arr_h.get_nanbox_f64()),
            entries_value(pair),
        );
        arr_h.set_nanbox_f64(entries_value(arr));
    }
    arr_h.get_nanbox_f64()
}

/// An array of the stored names (`first`) or values.
fn column_array(params: *mut ObjectHeader, first: bool) -> f64 {
    let column: crate::gc::HeldValues = stored_pairs(params)
        .into_iter()
        .map(|(k, v)| if first { k } else { v })
        .collect();
    let mut arr = js_array_alloc(column.len() as u32);
    for &value in &column {
        arr = js_array_push_f64(arr, value);
    }
    entries_value(arr)
}

/// Create a new URLSearchParams from a string
/// js_url_search_params_new(init: *mut StringHeader) -> *mut ObjectHeader
#[unsafe(no_mangle)]
pub extern "C" fn js_url_search_params_new(
    init_str: *mut crate::StringHeader,
) -> *mut ObjectHeader {
    let init_string = if init_str.is_null() {
        String::new()
    } else {
        unsafe {
            let len = (*init_str).byte_len as usize;
            let data_ptr = (init_str as *const u8).add(std::mem::size_of::<crate::StringHeader>());
            let slice = std::slice::from_raw_parts(data_ptr, len);
            crate::string::to_owned_utf8(slice)
        }
    };

    params_over_entries(entries_value(entries_array_of_query(&init_string)))
}

/// Create an empty URLSearchParams
/// js_url_search_params_new_empty() -> *mut ObjectHeader
#[unsafe(no_mangle)]
pub extern "C" fn js_url_search_params_new_empty() -> *mut ObjectHeader {
    create_url_search_params_object(Vec::new())
}

/// Create a URLSearchParams from any NaN-boxed init value.
///
/// Spec init shapes (`new URLSearchParams(init)`):
/// - `undefined`                 → empty
/// - `string` (with or without `?`)→ parse as query string
/// - another `URLSearchParams`   → copy its list
/// - an iterable of pairs        → each pair an iterable of two items
/// - any other object            → its own enumerable properties
#[unsafe(no_mangle)]
pub extern "C" fn js_url_search_params_new_any(init: f64) -> *mut ObjectHeader {
    url_search_params_new_for(init, f64::from_bits(crate::value::TAG_UNDEFINED))
}

/// The same for an instance of `prototype`; `undefined` is the intrinsic one.
pub(crate) extern "C" fn url_search_params_new_for(init: f64, prototype: f64) -> *mut ObjectHeader {
    if !is_object_init(init) {
        return params_over_entries(text_init_entries(init));
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let init = scope.root_nanbox_f64(init);
    let prototype = scope.root_nanbox_f64(prototype);
    let params = scope.root_raw_mut_ptr(js_url_search_params_new_empty());
    if prototype.get_nanbox_u64() != crate::value::TAG_UNDEFINED {
        params.with_mut_ptr::<ObjectHeader, _>(|params| {
            crate::object::prototype_chain::object_set_static_prototype(
                params as usize,
                prototype.get_nanbox_u64(),
            )
        });
    }
    let this = params
        .with_mut_ptr::<ObjectHeader, _>(|params| crate::value::js_nanbox_pointer(params as i64));
    fill_params(&params, init.get_nanbox_f64(), this);
    params.with_mut_ptr(|params| params)
}

/// Give the empty `params` of the instance `this` the list `init` describes.
fn fill_params(params: &crate::gc::RuntimeHandle<'_>, init: f64, this: f64) {
    if is_object_init(init) {
        append_object_init(params, init, this);
    } else {
        set_list(params, text_init_entries(init));
    }
}

fn set_list(params: &crate::gc::RuntimeHandle<'_>, entries: f64) {
    params.with_mut_ptr::<ObjectHeader, _>(|params| {
        js_object_set_field_f64(params, URL_SEARCH_PARAMS_ENTRIES, entries)
    });
}

/// Make `params` root the object that holds the list; false when it has none.
fn keep_native_params(params: &crate::gc::RuntimeHandle<'_>) -> bool {
    let native = params.with_mut_ptr(resolve_search_params_receiver);
    params.set_raw_mut_ptr(native);
    !native.is_null()
}

/// Append `[name, value]` to the list `params` has now: user code that ran
/// since the last pair can have changed it.
fn append_pair(params: &crate::gc::RuntimeHandle<'_>, name: f64, value: f64) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let list = scope.root_nanbox_f64(
        params.with_mut_ptr::<ObjectHeader, _>(|params| entries_value(entries_array(params))),
    );
    let before = list.get_nanbox_u64();
    push_entry(&list, name, value);
    if list.get_nanbox_u64() != before {
        set_list(params, list.get_nanbox_f64());
    }
}

/// The entries array an `init` that is no object describes.
fn text_init_entries(init: f64) -> f64 {
    entries_value(if init.to_bits() == crate::value::TAG_UNDEFINED {
        js_array_alloc(0)
    } else {
        entries_array_of_query(&coerce_search_param_arg(init))
    })
}

/// Whether `value` is an Object: a Symbol is a pointer but no object, and a
/// class is one without being a pointer.
fn is_object_init(value: f64) -> bool {
    if crate::value::JSValue::from_bits(value.to_bits()).is_pointer() {
        return unsafe { crate::symbol::js_is_symbol(value) } == 0;
    }
    crate::object::class_ref_id(value).is_some()
}

/// `GetMethod(value, @@iterator)`; nullish for a value without one.
fn iterator_method_of(value: f64) -> f64 {
    let symbol = crate::symbol::well_known_symbol("iterator");
    let symbol = crate::value::js_nanbox_pointer(symbol as i64);
    unsafe { crate::symbol::js_object_get_symbol_property(value, symbol) }
}

/// A `for…of` over one init object: an index walk while the array iterator is
/// the intrinsic one, the iterator protocol otherwise.
struct InitIteration<'s> {
    /// The array, or the iterator of the record.
    source: crate::gc::RuntimeHandle<'s>,
    /// The iterator record's `next`; `None` for the index walk.
    next: Option<crate::gc::RuntimeHandle<'s>>,
    index: u32,
}

impl<'s> InitIteration<'s> {
    /// Opens `value`, whose `@@iterator` is `method`; `None` when it has no such
    /// method. `not_callable` throws for a method that is no function.
    fn open(
        scope: &'s crate::gc::RuntimeHandleScope,
        value: f64,
        method: f64,
        not_callable: fn() -> !,
    ) -> Option<Self> {
        let source = scope.root_nanbox_f64(value);
        let method = scope.root_nanbox_f64(method);
        // The array proof can materialize an intrinsic, which allocates.
        if unsafe { crate::array::array_record_needs_iterator(value) } == 0 {
            return Some(Self {
                source,
                next: None,
                index: 0,
            });
        }
        if crate::collection_iter::is_null_or_undefined(method.get_nanbox_f64()) {
            return None;
        }
        if !crate::proxy::is_callable_function(method.get_nanbox_f64()) {
            not_callable();
        }
        let iterator =
            crate::symbol::iterator_from_method(source.get_nanbox_f64(), method.get_nanbox_f64())?;
        source.set_nanbox_f64(iterator);
        let next = crate::collection_iter::iterator_next_method(iterator);
        Some(Self {
            source,
            next: Some(scope.root_nanbox_f64(next)),
            index: 0,
        })
    }

    fn step(&mut self) -> Option<f64> {
        if let Some(next) = &self.next {
            return crate::collection_iter::iterator_next_value(
                self.source.get_nanbox_f64(),
                next.get_nanbox_f64(),
            );
        }
        let item = crate::collection_iter::array_step_value(&self.source, self.index);
        self.index += 1;
        item
    }

    /// Runs the loop body for one item: a throw closes the iterator, then
    /// continues.
    fn body(&self, run: impl FnOnce()) {
        if self.next.is_none() {
            return run();
        }
        let done = crate::collection_iter::call_capturing_throw(|| {
            run();
            0.0
        });
        if let Err(thrown) = done {
            crate::collection_iter::iterator_close_and_rethrow(
                self.source.get_nanbox_f64(),
                thrown,
            );
        }
    }
}

/// Fill `params` with what an object `init` describes, as node's constructor
/// reads it: the list of another URLSearchParams, the pairs of an iterable, or
/// the own enumerable properties of a record. Each pair is appended as it is
/// read. Getters, traps, iterators and `toString` are user code. They can use
/// `this`, so its list is the one that grows; they can collect, so every value
/// is read back from its root; they can throw, which skips Rust drops, so no
/// `String` or `Vec` is alive across them.
fn append_object_init(params: &crate::gc::RuntimeHandle<'_>, init: f64, this: f64) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let init = scope.root_nanbox_f64(init);
    let this = scope.root_nanbox_f64(this);
    let method = scope.root_nanbox_f64(iterator_method_of(init.get_nanbox_f64()));

    // Node compares with the method `this` has now, not with the intrinsic, and
    // reads it whatever `init` is: a replaced one still copies the list and is
    // never called.
    let own = crate::value::js_nanbox_get_pointer(this.get_nanbox_f64()) as *mut ObjectHeader;
    let same_method = if iterates_by_default(own) {
        is_builtin_iterator(method.get_nanbox_f64())
    } else {
        iterator_method_of(this.get_nanbox_f64()).to_bits() == method.get_nanbox_u64()
    };
    let source = crate::value::js_nanbox_get_pointer(init.get_nanbox_f64()) as *mut ObjectHeader;
    if same_method
        && (shape_is_url_search_params(source)
            || url_search_params_backing_of(init.get_nanbox_f64()).is_some())
    {
        return set_list(params, pairs_array(source));
    }

    match InitIteration::open(
        &scope,
        init.get_nanbox_f64(),
        method.get_nanbox_f64(),
        throw_query_pairs_not_iterable,
    ) {
        Some(mut pairs) => {
            while let Some(pair) = pairs.step() {
                pairs.body(|| push_pair_item(params, pair));
            }
        }
        None => push_record_entries(params, init.get_nanbox_f64()),
    }
}

/// Append the pair one item of an iterable init describes. An array is read by
/// index, whatever its `@@iterator`; any other object is iterated to its end
/// and must have yielded two items, or node throws `ERR_INVALID_TUPLE`.
fn push_pair_item(params: &crate::gc::RuntimeHandle<'_>, pair: f64) {
    if !is_object_init(pair) {
        throw_invalid_query_pair_tuple();
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let pair = scope.root_nanbox_f64(pair);
    let undefined = f64::from_bits(crate::value::TAG_UNDEFINED);
    let texts = [
        scope.root_nanbox_f64(undefined),
        scope.root_nanbox_f64(undefined),
    ];
    if crate::array::js_array_is_array(pair.get_nanbox_f64()).to_bits() == crate::value::TAG_TRUE {
        if crate::array::js_array_length(entries_array_of(pair.get_nanbox_f64())) != 2 {
            throw_invalid_query_pair_tuple();
        }
        for (index, text) in texts.iter().enumerate() {
            let item = crate::object::js_object_get_index_polymorphic(
                pair.get_nanbox_u64() as i64,
                index as f64,
            );
            text.set_nanbox_f64(usv_string_value(item));
        }
    } else {
        let method = iterator_method_of(pair.get_nanbox_f64());
        let Some(mut items) = InitIteration::open(
            &scope,
            pair.get_nanbox_f64(),
            method,
            throw_invalid_query_pair_tuple,
        ) else {
            throw_invalid_query_pair_tuple();
        };
        let mut count = 0;
        while let Some(item) = items.step() {
            items.body(|| {
                let text = usv_string_value(item);
                if let Some(slot) = texts.get(count) {
                    slot.set_nanbox_f64(text);
                }
            });
            count += 1;
        }
        if count != 2 {
            throw_invalid_query_pair_tuple();
        }
    }
    append_pair(params, texts[0].get_nanbox_f64(), texts[1].get_nanbox_f64());
}

/// Walk an object as if it were a URLSearchParams, returning `Some(entries)`
/// only if the shape matches: a single field whose value is a top-level array
/// of 2-element [string, string] pair arrays. Returns None for any other shape
/// (the caller falls back to record enumeration).
pub(crate) fn try_read_as_search_params(
    params: *mut ObjectHeader,
) -> Option<Vec<(String, String)>> {
    if params.is_null() {
        return None;
    }
    unsafe {
        // arm64_32 watchOS hardening: validate `params` is a real heap
        // `GC_TYPE_OBJECT` *before* dereferencing `class_id` / `keys_array`
        // below. Callers guard only with the magnitude check
        // `!is_handle_band(ptr)`, which on 32-bit pointers cannot distinguish a
        // low heap address from a misclassified non-pointer (e.g. a closure
        // whose `CLOSURE_MAGIC` probe missed — see `CLOSURE_TYPE_TAG_OFFSET`).
        // Without this, the raw field reads below dereference garbage → SIGSEGV
        // (the documented watchOS startup crash, stage 2). `try_read_gc_header`
        // rejects the handle band and implausible addresses without touching
        // memory; a genuine URLSearchParams is an ordinary `GC_TYPE_OBJECT`
        // allocation, so this is a no-op for every value that legitimately
        // reaches here (mirrors the guard `is_url_object_shape` already applies
        // to the sibling `js_url_href_if_url` probe).
        match crate::value::addr_class::try_read_gc_header(params as usize) {
            Some(h) if crate::gc_type_is_object!(h.obj_type) => {}
            _ => return None,
        }
        // A genuine URLSearchParams is always allocated with `class_id == 0`
        // (an ordinary object, see `create_url_search_params`). Other native
        // classes — notably `util.MIMEParams` — ALSO store their data in a
        // leading entries slot but carry a distinct registered class id and
        // a different field layout (no owner slot). Without this guard such
        // an object is mis-detected below, then read with the URLSearchParams
        // layout (an out-of-bounds owner field read) → segfault when e.g.
        // `String(mimeParams)` / `mimeParams.toString()` routes through
        // `js_jsvalue_to_string`. Bail for any non-zero class id.
        if (*params).class_id != 0 {
            return None;
        }
        // URLSearchParams stores entries in field index 0 (URL_SEARCH_PARAMS_ENTRIES).
        // If this isn't a URLSearchParams, that slot likely holds a string or
        // is missing — we detect by checking the keys array shape.
        let keys_arr_view = crate::object::object_keys(params);
        let keys_arr = keys_arr_view.arr();
        if keys_arr.is_null() {
            return None;
        }
        let keys_len = keys_arr_view.count();
        // URLSearchParams objects lead with the private entries slot; any
        // expando after the layout's keys is fine.
        if keys_len == 0 || !keys_lead_with_entries_slot(keys_arr) {
            return None;
        }
    }
    Some(get_url_search_params_entries(params))
}

/// Append `record`'s own enumerable properties as `(name, String(value))`, in
/// [[OwnPropertyKeys]] order. An enumerable symbol key throws, as in node.
fn push_record_entries(params: &crate::gc::RuntimeHandle<'_>, record: f64) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let record = scope.root_nanbox_f64(record);
    let keys = scope.root_nanbox_f64(crate::proxy::js_reflect_own_keys(record.get_nanbox_f64()));
    // Own keys are distinct, so two names are equal only once a lone surrogate
    // became U+FFFD in one of them.
    let mut names_can_collide = false;
    let len = crate::array::js_array_length(entries_array_of(keys.get_nanbox_f64()));
    for i in 0..len {
        let scope = crate::gc::RuntimeHandleScope::new();
        let key = scope.root_nanbox_f64(crate::array::js_array_get_f64(
            entries_array_of(keys.get_nanbox_f64()),
            i,
        ));
        let enumerable = unsafe {
            crate::object::own_property_is_enumerable(record.get_nanbox_f64(), key.get_nanbox_f64())
        };
        if !enumerable {
            continue;
        }
        let name = scope.root_nanbox_f64(usv_string_value(key.get_nanbox_f64()));
        names_can_collide = names_can_collide
            || crate::value::js_jsvalue_equals(name.get_nanbox_f64(), key.get_nanbox_f64()) == 0;
        let value = usv_string_value(crate::proxy::js_reflect_get(
            record.get_nanbox_f64(),
            key.get_nanbox_f64(),
            record.get_nanbox_f64(),
        ));
        if names_can_collide && replace_entry_value(params, name.get_nanbox_f64(), value).is_some()
        {
            continue;
        }
        append_pair(params, name.get_nanbox_f64(), value);
    }
}

/// Give the first entry named `name` the value `value`: its index, or `None`
/// when there is none.
fn replace_entry_value(
    params: &crate::gc::RuntimeHandle<'_>,
    name: f64,
    value: f64,
) -> Option<u32> {
    let list = entries_value(params.with_mut_ptr::<ObjectHeader, _>(entries_array));
    let index = (0..list_length(list)).find(|&i| names(element(list, i), name))?;
    crate::array::js_array_set_f64(entries_array_of(element(list, index)), 1, value);
    Some(index)
}

/// Whether the stored `pair` has the name `name`.
fn names(pair: f64, name: f64) -> bool {
    crate::value::js_jsvalue_equals(element(pair, 0), name) != 0
}

/// Take the entries from `from` on that are `gone` out of the list, in place.
/// Nothing is allocated, and `gone` runs no user code.
fn remove_entries(params: *mut ObjectHeader, from: u32, gone: impl Fn(f64) -> bool) {
    let list = entries_value(entries_array(params));
    let length = list_length(list);
    let mut kept = from;
    for i in from..length {
        let pair = element(list, i);
        if gone(pair) {
            continue;
        }
        if kept != i {
            crate::array::js_array_set_f64(entries_array_of(list), kept, pair);
        }
        kept += 1;
    }
    if kept < length {
        crate::array::js_array_set_length(entries_array_of(list), kept as f64);
    }
}

/// Get a value by name
/// js_url_search_params_get(params, name) -> *mut StringHeader (string or null)
#[unsafe(no_mangle)]
pub extern "C" fn js_url_search_params_get(
    params: *mut ObjectHeader,
    name_value: f64,
) -> *mut crate::StringHeader {
    first_value(params, name_value).map_or(std::ptr::null_mut(), |value| {
        crate::value::js_get_string_pointer_unified(value) as *mut crate::StringHeader
    })
}

/// Check if a name exists
/// js_url_search_params_has(params, name) -> f64 (boolean)
#[unsafe(no_mangle)]
pub extern "C" fn js_url_search_params_has(params: *mut ObjectHeader, name_value: f64) -> f64 {
    if first_value(params, name_value).is_some() {
        1.0
    } else {
        0.0
    }
}

/// Set a value (replaces existing or adds new)
/// js_url_search_params_set(params, name, value) -> void
#[unsafe(no_mangle)]
pub extern "C" fn js_url_search_params_set(
    params: *mut ObjectHeader,
    name_value: f64,
    value_value: f64,
) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let (params, [name, value]) = root_method_args(&scope, params, [name_value, value_value]);
    if !keep_native_params(&params) {
        return;
    }
    // Node replaces the first existing entry in place and removes the
    // remaining duplicates; if absent, it appends at the end.
    let (name, value) = (name.get_nanbox_f64(), value.get_nanbox_f64());
    match replace_entry_value(&params, name, value) {
        Some(first) => params
            .with_mut_ptr(|params| remove_entries(params, first + 1, |pair| names(pair, name))),
        None => append_pair(&params, name, value),
    }
    unsafe { params.with_mut_ptr(|params| maybe_sync_params_to_owner(params)) };
}

/// Append a value (adds even if name already exists)
/// js_url_search_params_append(params, name, value) -> void
#[unsafe(no_mangle)]
pub extern "C" fn js_url_search_params_append(
    params: *mut ObjectHeader,
    name_value: f64,
    value_value: f64,
) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let (params, [name, value]) = root_method_args(&scope, params, [name_value, value_value]);
    if !keep_native_params(&params) {
        return;
    }
    append_pair(&params, name.get_nanbox_f64(), value.get_nanbox_f64());
    unsafe { params.with_mut_ptr(|params| maybe_sync_params_to_owner(params)) };
}

/// Delete all entries with a name
/// js_url_search_params_delete(params, name) -> void
#[unsafe(no_mangle)]
pub extern "C" fn js_url_search_params_delete(params: *mut ObjectHeader, name_value: f64) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let (params, [name]) = root_method_args(&scope, params, [name_value]);
    let name = name.get_nanbox_f64();
    params.with_mut_ptr(|params| {
        remove_entries(params, 0, |pair| names(pair, name));
        unsafe { maybe_sync_params_to_owner(params) };
    });
}

/// Node 19+: `URLSearchParams.has(name, value)` returns true only when both
/// the name and value match (exact string equality). The lowering only calls
/// this helper when the second argument was actually present.
#[unsafe(no_mangle)]
pub extern "C" fn js_url_search_params_has2(
    params: *mut ObjectHeader,
    name_value: f64,
    value_value: f64,
) -> f64 {
    let (params, [name, value]) = coerce_method_args(params, [name_value, value_value]);
    let found = stored_pairs(params)
        .into_iter()
        .any(|(k, v)| stored_eq(k, &name) && stored_eq(v, &value));
    if found { 1.0 } else { 0.0 }
}

/// Node 19+: `URLSearchParams.delete(name, value)` — drops only entries
/// matching BOTH the name and value (exact string equality). The lowering only
/// calls this helper when the second argument was actually present.
#[unsafe(no_mangle)]
pub extern "C" fn js_url_search_params_delete2(
    params: *mut ObjectHeader,
    name_value: f64,
    value_value: f64,
) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let (params, [name, value]) = root_method_args(&scope, params, [name_value, value_value]);
    let (name, value) = (name.get_nanbox_f64(), value.get_nanbox_f64());
    params.with_mut_ptr(|params| {
        remove_entries(params, 0, |pair| {
            names(pair, name) && crate::value::js_jsvalue_equals(element(pair, 1), value) != 0
        });
        unsafe { maybe_sync_params_to_owner(params) };
    });
}

/// Issue #650: `URLSearchParams.size` getter — returns the number of
/// entries (key/value pairs) currently stored. Reads the length of the
/// entries ArrayHeader directly; null receiver / missing array
/// returns 0.
#[unsafe(no_mangle)]
pub extern "C" fn js_url_search_params_size(params: *mut ObjectHeader) -> i32 {
    let params = resolve_search_params_receiver(params);
    if params.is_null() {
        return 0;
    }
    let entries_f64 = crate::object::js_object_get_field_f64(params, URL_SEARCH_PARAMS_ENTRIES);
    let entries_ptr = entries_array_of(entries_f64);
    if entries_ptr.is_null() {
        return 0;
    }
    unsafe { (*entries_ptr).length as i32 }
}

/// Convert to query string
/// js_url_search_params_to_string(params: *mut ObjectHeader) -> *mut StringHeader (raw string pointer)
#[unsafe(no_mangle)]
pub extern "C" fn js_url_search_params_to_string(
    params: *mut ObjectHeader,
) -> *mut crate::StringHeader {
    let text = serialize_entries(params);
    js_string_from_bytes(text.as_ptr(), text.len() as u32)
}

/// `params.entries()` — returns an array of `[key, value]` pair arrays. Used
/// to lower direct iteration `for (const [k, v] of params)` (refs #575). The
/// pair arrays expose strings, so the destructure `[k, v]` reads them with
/// the standard array-element path.
#[unsafe(no_mangle)]
pub extern "C" fn js_url_search_params_entries_arr(params: *mut ObjectHeader) -> f64 {
    pairs_array(params)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_url_search_params_keys_arr(params: *mut ObjectHeader) -> f64 {
    column_array(params, true)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_url_search_params_values_arr(params: *mut ObjectHeader) -> f64 {
    column_array(params, false)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_url_search_params_sort(params: *mut ObjectHeader) {
    let mut entries = get_url_search_params_entries(params);
    // Stable, by the names' UTF-16 code units.
    crate::cold_sort::sort_by(&mut entries, |a, b| {
        a.0.encode_utf16().cmp(b.0.encode_utf16())
    });
    update_entries(params, entries);
}

#[unsafe(no_mangle)]
pub extern "C" fn js_url_search_params_for_each(
    params: *mut ObjectHeader,
    callback: f64,
    this_arg: f64,
) {
    // #3058: Node validates the callback before iterating — a missing or
    // non-function argument throws `TypeError [ERR_INVALID_ARG_TYPE]`.
    crate::fs::validate::validate_function("callback", callback);
    let entries = get_url_search_params_entries(params);
    let scope = crate::gc::RuntimeHandleScope::new();
    // A callback can collect, and so can the birth of each string: every value
    // is rooted once here and read again for each call.
    let callback = scope.root_nanbox_f64(callback);
    let this_arg = scope.root_nanbox_f64(this_arg);
    let params = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(params as i64));
    let value_root = scope.root_nanbox_u64(crate::value::TAG_UNDEFINED);
    for (key, value) in entries {
        value_root.set_nanbox_f64(create_string_f64(&value));
        let key = create_string_f64(&key);
        let args = [value_root.get_nanbox_f64(), key, params.get_nanbox_f64()];
        unsafe {
            let _ = crate::closure::native_call_value_this(
                callback.get_nanbox_f64(),
                crate::closure::JsThis::from_f64(this_arg.get_nanbox_f64()),
                args.as_ptr(),
                args.len(),
            );
        }
    }
}

/// Get all values for a name
/// js_url_search_params_get_all(params, name) -> f64 (array)
#[unsafe(no_mangle)]
pub extern "C" fn js_url_search_params_get_all(params: *mut ObjectHeader, name_value: f64) -> f64 {
    let (params, [name]) = coerce_method_args(params, [name_value]);

    let entries = get_url_search_params_entries(params);
    let values: Vec<String> = entries
        .iter()
        .filter(|(key, _)| key == &name)
        .map(|(_, value)| value.clone())
        .collect();

    let mut result = js_array_alloc(values.len() as u32);
    for value in values {
        result = js_array_push_f64(result, create_string_f64(&value));
    }
    f64::from_bits(i64::cast_unsigned(result as i64))
}

/// Is `value` a native params object, of a subclass or not, whose
/// `[Symbol.iterator]` is the builtin one? A `false` proves nothing: the caller
/// asks the method. Reads the own members of `value` and of its prototypes;
/// runs no code and allocates nothing.
pub(crate) fn iterates_by_default(value: *const ObjectHeader) -> bool {
    if !shape_is_url_search_params(value) {
        return false;
    }
    let symbol = crate::symbol::well_known_symbol("iterator") as usize;
    let mut holder = value;
    // SAFETY: `value` is a live ordinary object and so is each prototype the
    // loop goes on to; nothing here can move them.
    unsafe {
        // The layout word of its birth says that `value` has no own member.
        let mut own =
            (*value).parent_class_id != crate::object::runtime_layouts::URL_SEARCH_PARAMS::WORD;
        loop {
            if own && let Some(method) = crate::object::shaped_symbols::own_private(holder, symbol)
            {
                return is_builtin_iterator(f64::from_bits(method));
            }
            own = true;
            let prototype = crate::object::shapes::object_prototype_word(holder);
            if !crate::value::JSValue::from_bits(prototype).is_pointer() {
                return false;
            }
            holder = crate::value::js_nanbox_get_pointer(f64::from_bits(prototype)) as *const _;
            if !crate::value::addr_class::try_read_gc_header(holder as usize)
                .is_some_and(|header| crate::gc_type_is_object!(header.obj_type))
            {
                return false;
            }
        }
    }
}

/// Is `method` the builtin `URLSearchParams.prototype[Symbol.iterator]`?
fn is_builtin_iterator(method: f64) -> bool {
    let method = crate::value::js_nanbox_get_pointer(method) as *const _;
    crate::closure::get_valid_func_ptr(method) == usp_proto_entries as *const u8
}

// ---- #5961: the method surface for type-erased receivers ----
//
// The native URLSearchParams is an ordinary object born on
// `runtime_layouts::URL_SEARCH_PARAMS`, whose prototype family names
// `%URLSearchParams.prototype%`: a read of `size` or a method finds the
// prototype's accessor or method like any inherited property, and each of
// them runs the dynamic dispatch below on its `this`.

/// True when `obj` has the native URLSearchParams shape: an ordinary object
/// (class_id == 0) whose leading key is the private entries slot. Mirrors the guard in
/// [`try_read_as_search_params`] without materializing the entries.
pub(crate) fn shape_is_url_search_params(obj: *const ObjectHeader) -> bool {
    if obj.is_null() {
        return false;
    }
    unsafe {
        // The receiver may be *any* pointer-tagged value -- a Date/Temporal
        // cell, buffer, closure, small handle, etc. -- because callers reach
        // this probe on a type-erased receiver before validating the object
        // kind (#5964's dynamic-toString arm in js_native_call_method faults on
        // a Date cell otherwise: date.toString() twice segfaulted while reading
        // a Date cell's bytes at ObjectHeader offsets). Only ordinary objects
        // carry the ObjectHeader layout, so classify the address and gate on the
        // GC header type first -- a Date cell is GC_TYPE_DATE_CELL, an array
        // GC_TYPE_ARRAY, and so on. `try_read_gc_header` also rejects small
        // handles / slab buffers that would otherwise deref a fake header.
        match crate::value::addr_class::try_read_gc_header(obj as usize) {
            Some(h) if crate::gc_type_is_object!(h.obj_type) => {}
            _ => return false,
        }
        if (*obj).class_id != 0 {
            return false;
        }
        // A pristine instance names its private list directly. Derived shapes
        // still prove the brand through the leading private key below.
        if (*obj).parent_class_id == crate::object::runtime_layouts::URL_SEARCH_PARAMS::WORD {
            return true;
        }
        let keys_arr_view = crate::object::object_keys(obj);
        let keys_arr = keys_arr_view.arr();
        if keys_arr.is_null() {
            return false;
        }
        // #5989: `keys_array` itself must be validated before deref — a
        // GC_TYPE_OBJECT receiver reached mid-transition (or with a typed
        // layout) can carry a non-heap word here; reading `keys_arr_view.count()`
        // on it SIGSEGV'd during Next.js request handling (config.js method
        // dispatch probing an arbitrary receiver through this shape check).
        // Same try_read_gc_header gate as the receiver above. Require the
        // EAGER `GC_TYPE_ARRAY` layout specifically: an object's own key list
        // is always eager, and `keys_arr_view.count()` / `js_array_get_f64` below
        // read the eager `ArrayHeader` fields — a `GC_TYPE_LAZY_ARRAY` doesn't
        // share that layout, so reject it (a real URLSearchParams shape never
        // has a lazy keys_array; returning false is correct).
        match crate::value::addr_class::try_read_gc_header(keys_arr as usize) {
            Some(h) if crate::gc_type_is_array!(h.obj_type) => {}
            _ => return false,
        }
        if keys_arr_view.count() == 0 {
            return false;
        }
        keys_lead_with_entries_slot(keys_arr)
    }
}

/// The native params a URLSearchParams receiver carries: the object itself
/// when it has the native shape, or the hidden backing of a
/// `class X extends URLSearchParams` instance (#6710). Only a pointer-shaped
/// receiver (NaN-boxed pointer above the handle band) is shape-probed; a plain
/// double, such as a Web Streams handle id, carries none.
fn search_params_of(object: f64) -> Option<*mut ObjectHeader> {
    let payload = crate::value::addr_class::object_ref_addr(object);
    if !crate::value::addr_class::is_above_handle_band(payload) {
        return None;
    }
    let recv_ptr = payload as *mut ObjectHeader;
    if shape_is_url_search_params(recv_ptr) {
        return Some(recv_ptr);
    }
    url_search_params_backing_of(object)
}

/// WebIDL's brand check failure for a `URLSearchParams.prototype` member
/// (node: `ERR_INVALID_THIS`).
fn throw_invalid_search_params_this() -> ! {
    crate::fs::validate::throw_type_error_with_code(
        "Value of \"this\" must be of type URLSearchParams",
        "ERR_INVALID_THIS",
    )
}

fn search_params_proto_call(method: Method, this: crate::closure::JsThis, args: &[f64]) -> f64 {
    let Some(params) = search_params_of(this.as_f64()) else {
        throw_invalid_search_params_this();
    };
    call_method(params, method, args.as_ptr(), args.len())
}

macro_rules! search_params_proto_method {
    ($($fn_name:ident = $method:ident ($($arg:ident),*);)*) => {$(
        pub(crate) extern "C" fn $fn_name(
            _closure: *const crate::closure::ClosureHeader,
            this: crate::closure::JsThis,
            $($arg: f64,)*
        ) -> f64 {
            search_params_proto_call(Method::$method, this, &[$($arg),*])
        }
    )*};
}

search_params_proto_method! {
    usp_proto_append = Append(name, value);
    usp_proto_delete = Delete(name, value);
    usp_proto_entries = Entries();
    usp_proto_for_each = ForEach(callback, this_arg);
    usp_proto_get = Get(name);
    usp_proto_get_all = GetAll(name);
    usp_proto_has = Has(name, value);
    usp_proto_keys = Keys();
    usp_proto_set = Set(name, value);
    usp_proto_sort = Sort();
    usp_proto_to_string = ToString();
    usp_proto_values = Values();
}

/// `get URLSearchParams.prototype.size`.
pub(crate) extern "C" fn usp_proto_size_getter(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
) -> f64 {
    let Some(params) = search_params_of(this.as_f64()) else {
        throw_invalid_search_params_this();
    };
    f64::from(js_url_search_params_size(params))
}

/// `URLSearchParams.prototype[util.inspect.custom](recurseTimes, ctx)`, node's
/// body in `lib/internal/url.js`. `util.inspect` renders params without it
/// (`builtins::formatting::url_search_params`); this answers a program that
/// calls the method itself.
pub(crate) extern "C" fn usp_proto_inspect_custom(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    recurse_times: f64,
    ctx: f64,
) -> f64 {
    let Some(params) = search_params_of(this.as_f64()) else {
        throw_invalid_search_params_this();
    };
    let scope = crate::gc::RuntimeHandleScope::new();
    let this = scope.root_nanbox_f64(this.as_f64());
    let params = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(params as i64));
    let ctx = scope.root_nanbox_f64(ctx);
    let get = |object: f64, key: &str| unsafe {
        crate::value::js_get_property(object, key.as_ptr() as i64, key.len() as i64)
    };
    let string = |text: &str| {
        crate::value::js_nanbox_string(js_string_from_bytes(text.as_ptr(), text.len() as u32) as i64)
    };
    let jsvalue = |value: f64| crate::value::JSValue::from_bits(value.to_bits());
    let too_deep = jsvalue(recurse_times).is_number() && recurse_times < 0.0;
    let context = jsvalue(ctx.get_nanbox_f64());
    if context.is_undefined() || context.is_null() {
        let read = if too_deep { "stylize" } else { "breakLength" };
        crate::error::js_throw_type_error_property_access(
            context.is_null() as u32,
            read.as_ptr(),
            read.len(),
        );
    }
    let stylize = scope.root_nanbox_f64(get(ctx.get_nanbox_f64(), "stylize"));
    let call_stylize = |text: &str, style: &str| {
        let scope = crate::gc::RuntimeHandleScope::new();
        let text = scope.root_nanbox_f64(string(text));
        let style = string(style);
        let args = [text.get_nanbox_f64(), style];
        unsafe {
            crate::closure::js_native_call_value(
                stylize.get_nanbox_f64(),
                crate::closure::JsThis::from_f64(ctx.get_nanbox_f64()),
                args.as_ptr(),
                args.len(),
            )
        }
    };
    let text_of = |value: f64| {
        let text = crate::value::js_jsvalue_to_string(value);
        crate::builtins::jsvalue_string_content(crate::value::js_nanbox_string(text as i64))
            .unwrap_or_default()
    };
    let has_stylize = !jsvalue(stylize.get_nanbox_f64()).is_undefined();
    if too_deep {
        if !has_stylize {
            crate::closure::throw_not_callable_named(c"ctx.stylize".as_ptr());
        }
        return call_stylize("[Object]", "special");
    }
    let colors = crate::value::js_is_truthy(get(ctx.get_nanbox_f64(), "colors")) != 0;
    let render = |quoted: String| {
        // `inspect` replaces a caller's `stylize` when `colors` is on.
        if colors {
            format!("\x1b[32m{quoted}\x1b[39m")
        } else if has_stylize {
            text_of(call_stylize(&quoted, "string"))
        } else {
            quoted
        }
    };
    let break_length = crate::builtins::js_number_coerce(get(ctx.get_nanbox_f64(), "breakLength"));
    // The option getters above can edit the list.
    let params = crate::value::js_nanbox_get_pointer(params.get_nanbox_f64()) as *mut ObjectHeader;
    let pairs = crate::url_hooks::try_read_as_search_params(params).unwrap_or_default();
    let name = || text_of(get(get(this.get_nanbox_f64(), "constructor"), "name"));
    let text = crate::builtins::custom_inspect_params(name, &pairs, break_length, render);
    string(&text)
}

/// Fused dynamic method call (`sp.append(...)` through `js_native_call_method`
/// on a type-erased receiver): dispatch the covered URLSearchParams surface to
/// the natives. Returns `None` for uncovered names so the generic dispatch
/// keeps its existing behavior.
/// #5961/#6710: dispatch the covered URLSearchParams method surface for a
/// type-erased (fused dynamic) receiver — both a native-shape URLSearchParams
/// and a `class X extends URLSearchParams` subclass instance (Next's
/// `ReadonlyURLSearchParams`), whose entries live on a hidden native backing.
/// The statically-typed form lowers to the native call; this handles the fused
/// dynamic form before the generic field-scan misses and throws
/// "is not a function" (or the generic `toString` → "[object Object]" default).
/// `object` is the NaN-boxed receiver. Returns `Some(result)` when handled,
/// `None` to fall through to generic dispatch. The receiver's pointer payload
/// is only handed to a shape probe after `pointer_shaped` rejects plain doubles
/// and low handle-band ids (a Web Streams handle id extracts to an unmapped
/// address past the macOS 2 TB heap floor).
pub(crate) fn try_url_search_params_dynamic_dispatch(
    object: f64,
    method_name: &str,
    args_ptr: *const f64,
    args_len: usize,
) -> Option<f64> {
    let method = Method::of(method_name)?;
    let params = search_params_of(object)?;
    Some(call_method(params, method, args_ptr, args_len))
}

/// The URLSearchParams.prototype methods.
#[derive(Clone, Copy)]
pub(crate) enum Method {
    Append,
    Set,
    Get,
    Has,
    Delete,
    ToString,
    Entries,
    Keys,
    Values,
    GetAll,
    Sort,
    ForEach,
}

impl Method {
    fn of(name: &str) -> Option<Self> {
        Some(match name {
            "append" => Self::Append,
            "set" => Self::Set,
            "get" => Self::Get,
            "has" => Self::Has,
            "delete" => Self::Delete,
            "toString" => Self::ToString,
            "entries" => Self::Entries,
            "keys" => Self::Keys,
            "values" => Self::Values,
            "getAll" => Self::GetAll,
            "sort" => Self::Sort,
            "forEach" => Self::ForEach,
            _ => return None,
        })
    }
}

fn call_method(
    params: *mut ObjectHeader,
    method: Method,
    args_ptr: *const f64,
    args_len: usize,
) -> f64 {
    let undefined = f64::from_bits(crate::value::TAG_UNDEFINED);
    let arg = |i: usize| -> f64 {
        if !args_ptr.is_null() && i < args_len {
            unsafe { *args_ptr.add(i) }
        } else {
            undefined
        }
    };
    match method {
        Method::Append => {
            js_url_search_params_append(params, arg(0), arg(1));
            undefined
        }
        Method::Set => {
            js_url_search_params_set(params, arg(0), arg(1));
            undefined
        }
        Method::Get => {
            let found = js_url_search_params_get(params, arg(0));
            if found.is_null() {
                f64::from_bits(crate::value::TAG_NULL)
            } else {
                crate::value::js_nanbox_string(found as i64)
            }
        }
        Method::Has => {
            // Node 19+: `has(name, value)` matches on BOTH when a second
            // argument is present.
            let hit = if args_len >= 2 && arg(1).to_bits() != crate::value::TAG_UNDEFINED {
                js_url_search_params_has2(params, arg(0), arg(1)) != 0.0
            } else {
                js_url_search_params_has(params, arg(0)) != 0.0
            };
            if hit {
                f64::from_bits(crate::value::TAG_TRUE)
            } else {
                f64::from_bits(crate::value::TAG_FALSE)
            }
        }
        Method::Delete => {
            if args_len >= 2 && arg(1).to_bits() != crate::value::TAG_UNDEFINED {
                js_url_search_params_delete2(params, arg(0), arg(1));
            } else {
                js_url_search_params_delete(params, arg(0));
            }
            undefined
        }
        Method::ToString => create_string_f64(&serialize_entries(params)),
        // WHATWG: entries/keys/values (and [Symbol.iterator], the same
        // function as entries) return a URLSearchParams Iterator over the
        // live list.
        Method::Entries => super::search_params_iter::url_search_params_iterator(
            params,
            super::search_params_iter::KIND_ENTRIES,
        ),
        Method::Keys => super::search_params_iter::url_search_params_iterator(
            params,
            super::search_params_iter::KIND_KEYS,
        ),
        Method::Values => super::search_params_iter::url_search_params_iterator(
            params,
            super::search_params_iter::KIND_VALUES,
        ),
        Method::GetAll => {
            // The FFI helper returns RAW pointer bits (the static lowering
            // boxes them); re-box for the dynamic call path.
            let raw = js_url_search_params_get_all(params, arg(0));
            crate::value::js_nanbox_pointer(f64::to_bits(raw).cast_signed())
        }
        Method::Sort => {
            js_url_search_params_sort(params);
            undefined
        }
        Method::ForEach => {
            js_url_search_params_for_each(params, arg(0), arg(1));
            undefined
        }
    }
}

#[cfg(test)]
mod constructor_list_tests {
    use super::*;

    /// The constructor appends to the list `this` has: a pair user code put
    /// there while `init` was read stays, before the pairs read after it.
    #[test]
    fn an_object_init_is_appended_to_the_list_the_instance_has() {
        let _live = crate::gc::GcSuppressScope::new();
        let scope = crate::gc::RuntimeHandleScope::new();
        let text = |text: &str| create_string_f64(text);
        let params = scope.root_raw_mut_ptr(js_url_search_params_new_empty());
        params.with_mut_ptr(|params| js_url_search_params_append(params, text("mid"), text("1")));
        let record = crate::object::js_object_alloc(0, 1);
        let key = js_string_from_bytes("b".as_ptr(), 1);
        crate::object::js_object_set_field_by_name(record, key, text("2"));
        let this =
            params.with_mut_ptr::<ObjectHeader, _>(|p| crate::value::js_nanbox_pointer(p as i64));
        fill_params(
            &params,
            crate::value::js_nanbox_pointer(record as i64),
            this,
        );
        let list = params.with_mut_ptr(get_url_search_params_entries);
        let pair = |name: &str, value: &str| (name.to_string(), value.to_string());
        assert_eq!(list, [pair("mid", "1"), pair("b", "2")]);
    }
}

#[cfg(test)]
mod edit_tests {
    use super::*;

    /// `set` and `delete` keep the array and the pairs of the list.
    #[test]
    fn an_edit_keeps_the_list_and_its_pairs() {
        let _live = crate::gc::GcSuppressScope::new();
        let text = |text: &str| create_string_f64(text);
        let params = params_over_entries(entries_value(entries_array_of_query("a=1&b=2&a=3&c=4")));
        let list = entries_array(params);
        let first = element(entries_value(list), 0);
        js_url_search_params_set(params, text("a"), text("new value"));
        js_url_search_params_delete2(params, text("b"), text("other"));
        assert_eq!(serialize_entries(params), "a=new+value&b=2&c=4");
        js_url_search_params_delete(params, text("b"));
        assert_eq!(serialize_entries(params), "a=new+value&c=4");
        assert_eq!(entries_array(params), list);
        assert_eq!(
            element(entries_value(list), 0).to_bits(),
            first.to_bits(),
            "the replaced entry keeps its pair"
        );
    }
}

#[cfg(test)]
mod default_iteration_tests {
    use super::*;

    #[test]
    fn an_own_iterator_ends_the_direct_walk() {
        let _live = crate::gc::GcSuppressScope::new();
        let params = js_url_search_params_new_empty();
        assert!(iterates_by_default(params));
        let value = crate::value::js_nanbox_pointer(params as i64);
        let symbol = crate::symbol::well_known_symbol("iterator");
        let symbol = crate::value::js_nanbox_pointer(symbol as i64);
        let method = f64::from_bits(crate::value::TAG_UNDEFINED);
        unsafe { crate::symbol::js_object_set_symbol_property(value, symbol, method) };
        assert!(!iterates_by_default(params));
        assert!(!iterates_by_default(crate::object::js_object_alloc(0, 0)));
    }
}

#[cfg(test)]
mod backing_probe_gate_tests {
    use super::*;

    /// The backing probe must decide non-object receivers from the GC header
    /// alone. It sits on `js_get_iterator` and the generic method-dispatch
    /// path, where the receiver is type-erased and is usually a collection;
    /// without the gate each of those calls allocated a key string and ran a
    /// by-name lookup only to return `None`.
    ///
    /// Asserted through the public entry points rather than by counting
    /// allocations: a Map and a Set are exactly the receivers the hot paths
    /// hand it, and both must answer `None` while a genuine backing-carrying
    /// object still answers `Some`.
    #[test]
    fn backing_probe_declines_non_object_receivers() {
        let map = crate::map::js_map_alloc(4);
        let map_value = crate::value::js_nanbox_pointer(map as i64);
        assert!(
            url_search_params_backing_of(map_value).is_none(),
            "a Map cannot carry a named backing field"
        );

        let set = crate::set::js_set_alloc(4);
        let set_value = crate::value::js_nanbox_pointer(set as i64);
        assert!(
            url_search_params_backing_of(set_value).is_none(),
            "a Set cannot carry a named backing field"
        );

        // A plain object without the field is still decided correctly (it
        // passes the header gate and fails the field lookup).
        let plain = crate::object::js_object_alloc(0, 0);
        let plain_value = crate::value::js_nanbox_pointer(plain as i64);
        assert!(
            url_search_params_backing_of(plain_value).is_none(),
            "an ordinary object without the backing field answers None"
        );

        // Non-pointer receivers stay rejected by the tag test above the gate.
        assert!(url_search_params_backing_of(1.0).is_none());
    }
}

pub(crate) use crate::string::form_codec::{push_url_encoded, url_decode};
