use super::*;

// CTEVAL: pushing onto the receiver array is a value of its operands.
crate::cteval!(pure: Array.prototype.push);

/// The prototype's Fetch getter delegates to the native storage of its
/// receiver, including a source-compiled subclass's stashed native handle.
/// A real accessor lane must carry this body rather than a no-op placeholder.
fn fetch_prototype_getter(this: crate::closure::JsThis, name: &'static str) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let receiver = scope.root_nanbox_f64(this.as_f64());
    let value = crate::JSValue::from_bits(receiver.get_nanbox_f64().to_bits());
    let handle = if value.is_handle() {
        let addr = value.as_handle();
        crate::value::addr_class::is_fetch_handle_band(addr).then_some(addr as i64)
    } else if value.is_pointer() {
        let addr = value.as_pointer::<ObjectHeader>() as usize;
        unsafe { crate::object::field_get_set::fetch_subclass_handle_id(addr) }
    } else {
        None
    };
    let Some(handle) = handle else {
        crate::object::object_ops::throw_object_type_error(b"Illegal invocation");
    };
    // The native property dispatcher accepts bytes. The property name is a
    // fact of the builtin body, so neither a captured JS string nor another
    // generic prototype read is needed to reach its native storage.
    match crate::object::handle_property_dispatch() {
        Some(dispatch) => unsafe { dispatch(handle, name.as_ptr(), name.len()) },
        None => f64::from_bits(crate::value::TAG_UNDEFINED),
    }
}
macro_rules! fetch_getter_bodies {
    ($($body:ident => $name:literal, $info:expr_2021),+ $(,)?) => {
        $(extern "C" fn $body(
            _closure: *const crate::closure::ClosureHeader,
            this: crate::closure::JsThis,
        ) -> f64 {
            fetch_prototype_getter(this, $name)
        })+

        fn fetch_getter_info(name: &str) -> *const crate::closure::JsFunctionInfo {
            match name {
                $($name => $info,)+
                _ => unreachable!("unregistered Fetch prototype getter"),
            }
        }
    };
}

// A separate body also gives each getter its own reflective function name.
// These zero-capture closures retain the original bootstrap allocation shape.
fetch_getter_bodies! {
    fetch_body => "body", crate::fn_info!(#[realm(realm_decl! { "Request.prototype.body.<get>", provider = intrinsic_closure, effects = { returns(fresh(ReadableStream.prototype) | prim(null)) }; "Response.prototype.body.<get>", provider = intrinsic_closure, effects = { returns(fresh(ReadableStream.prototype) | prim(null)) }; })] export crate::object::global_this::proto_methods::fetch_body, 0; with_name("get body"), with_declared(0), with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR)),
    fetch_body_used => "bodyUsed", crate::fn_info!(#[realm(realm_decl! { "Request.prototype.bodyUsed.<get>", provider = intrinsic_closure, effects = { returns(prim(bool)) }; "Response.prototype.bodyUsed.<get>", provider = intrinsic_closure, effects = { returns(prim(bool)) }; })] export crate::object::global_this::proto_methods::fetch_body_used, 0; with_name("get bodyUsed"), with_declared(0), with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR)),
    fetch_headers => "headers", crate::fn_info!(#[realm(realm_decl! { "Request.prototype.headers.<get>", provider = intrinsic_closure, effects = { returns(fresh(Headers.prototype)) }; "Response.prototype.headers.<get>", provider = intrinsic_closure, effects = { returns(fresh(Headers.prototype)) }; })] export crate::object::global_this::proto_methods::fetch_headers, 0; with_name("get headers"), with_declared(0), with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR)),
    fetch_ok => "ok", crate::fn_info!(#[realm("Response.prototype.ok.<get>", provider = intrinsic_closure, effects = { returns(prim(bool)) })] export crate::object::global_this::proto_methods::fetch_ok, 0; with_name("get ok"), with_declared(0), with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR)),
    fetch_redirected => "redirected", crate::fn_info!(#[realm("Response.prototype.redirected.<get>", provider = intrinsic_closure, effects = { returns(prim(bool)) })] export crate::object::global_this::proto_methods::fetch_redirected, 0; with_name("get redirected"), with_declared(0), with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR)),
    fetch_status => "status", crate::fn_info!(#[realm("Response.prototype.status.<get>", provider = intrinsic_closure, effects = { returns(prim(num)) })] export crate::object::global_this::proto_methods::fetch_status, 0; with_name("get status"), with_declared(0), with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR)),
    fetch_status_text => "statusText", crate::fn_info!(#[realm("Response.prototype.statusText.<get>", provider = intrinsic_closure, effects = { returns(prim(str)) })] export crate::object::global_this::proto_methods::fetch_status_text, 0; with_name("get statusText"), with_declared(0), with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR)),
    fetch_type => "type", crate::fn_info!(#[realm(realm_decl! { "Response.prototype.type.<get>", provider = intrinsic_closure, effects = { returns(prim(str)) }; "Blob.prototype.type.<get>", provider = intrinsic_closure, effects = { returns(prim(str)) }; })] export crate::object::global_this::proto_methods::fetch_type, 0; with_name("get type"), with_declared(0), with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR)),
    fetch_url => "url", crate::fn_info!(#[realm(realm_decl! { "Request.prototype.url.<get>", provider = intrinsic_closure, effects = { returns(prim(str)) }; "Response.prototype.url.<get>", provider = intrinsic_closure, effects = { returns(prim(str)) }; })] export crate::object::global_this::proto_methods::fetch_url, 0; with_name("get url"), with_declared(0), with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR)),
    fetch_cache => "cache", crate::fn_info!(#[realm("Request.prototype.cache.<get>", provider = intrinsic_closure, effects = { returns(prim(str)) })] export crate::object::global_this::proto_methods::fetch_cache, 0; with_name("get cache"), with_declared(0), with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR)),
    fetch_credentials => "credentials", crate::fn_info!(#[realm("Request.prototype.credentials.<get>", provider = intrinsic_closure, effects = { returns(prim(str)) })] export crate::object::global_this::proto_methods::fetch_credentials, 0; with_name("get credentials"), with_declared(0), with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR)),
    fetch_destination => "destination", crate::fn_info!(#[realm("Request.prototype.destination.<get>", provider = intrinsic_closure, effects = { returns(prim(str)) })] export crate::object::global_this::proto_methods::fetch_destination, 0; with_name("get destination"), with_declared(0), with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR)),
    fetch_duplex => "duplex", crate::fn_info!(#[realm("Request.prototype.duplex.<get>", provider = intrinsic_closure, effects = { returns(prim(str)) })] export crate::object::global_this::proto_methods::fetch_duplex, 0; with_name("get duplex"), with_declared(0), with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR)),
    fetch_integrity => "integrity", crate::fn_info!(#[realm("Request.prototype.integrity.<get>", provider = intrinsic_closure, effects = { returns(prim(str)) })] export crate::object::global_this::proto_methods::fetch_integrity, 0; with_name("get integrity"), with_declared(0), with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR)),
    fetch_keepalive => "keepalive", crate::fn_info!(#[realm("Request.prototype.keepalive.<get>", provider = intrinsic_closure, effects = { returns(prim(bool)) })] export crate::object::global_this::proto_methods::fetch_keepalive, 0; with_name("get keepalive"), with_declared(0), with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR)),
    fetch_method => "method", crate::fn_info!(#[realm("Request.prototype.method.<get>", provider = intrinsic_closure, effects = { returns(prim(str)) })] export crate::object::global_this::proto_methods::fetch_method, 0; with_name("get method"), with_declared(0), with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR)),
    fetch_mode => "mode", crate::fn_info!(#[realm("Request.prototype.mode.<get>", provider = intrinsic_closure, effects = { returns(prim(str)) })] export crate::object::global_this::proto_methods::fetch_mode, 0; with_name("get mode"), with_declared(0), with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR)),
    fetch_redirect => "redirect", crate::fn_info!(#[realm("Request.prototype.redirect.<get>", provider = intrinsic_closure, effects = { returns(prim(str)) })] export crate::object::global_this::proto_methods::fetch_redirect, 0; with_name("get redirect"), with_declared(0), with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR)),
    fetch_referrer => "referrer", crate::fn_info!(#[realm("Request.prototype.referrer.<get>", provider = intrinsic_closure, effects = { returns(prim(str)) })] export crate::object::global_this::proto_methods::fetch_referrer, 0; with_name("get referrer"), with_declared(0), with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR)),
    fetch_referrer_policy => "referrerPolicy", crate::fn_info!(#[realm("Request.prototype.referrerPolicy.<get>", provider = intrinsic_closure, effects = { returns(prim(str)) })] export crate::object::global_this::proto_methods::fetch_referrer_policy, 0; with_name("get referrerPolicy"), with_declared(0), with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR)),
    fetch_signal => "signal", crate::fn_info!(#[realm("Request.prototype.signal.<get>", provider = intrinsic_closure, effects = { returns(islot(this, signal)) })] export crate::object::global_this::proto_methods::fetch_signal, 0; with_name("get signal"), with_declared(0), with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR)),
    fetch_size => "size", crate::fn_info!(#[realm("Blob.prototype.size.<get>", provider = intrinsic_closure, effects = { returns(prim(num)) })] export crate::object::global_this::proto_methods::fetch_size, 0; with_name("get size"), with_declared(0), with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR)),
    fetch_name => "name", crate::fn_info!(#[realm("File.prototype.name.<get>", provider = intrinsic_closure, effects = { returns(prim(str)) })] export crate::object::global_this::proto_methods::fetch_name, 0; with_name("get name"), with_declared(0), with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR)),
    fetch_last_modified => "lastModified", crate::fn_info!(#[realm("File.prototype.lastModified.<get>", provider = intrinsic_closure, effects = { returns(prim(num)) })] export crate::object::global_this::proto_methods::fetch_last_modified, 0; with_name("get lastModified"), with_declared(0), with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR)),
}
unsafe fn install_fetch_prototype_getter(proto: *mut ObjectHeader, name: &str) {
    // Realm installation runs no user code. Keep the receiver and the new
    // key/getter stable until the accessor pair roots them in the prototype.
    let _no_move = crate::gc::GcSuppressScope::new();
    let getter = crate::closure::js_closure_alloc(fetch_getter_info(name), 0);
    if !getter.is_null() {
        install_builtin_getter(
            proto,
            name,
            crate::value::js_nanbox_pointer(getter as i64).to_bits(),
        );
    }
}

fn web_method_receiver(this: crate::closure::JsThis, name: &str) -> *mut ObjectHeader {
    let receiver = this.as_f64();
    if crate::object::web_builtin_to_string_tag(receiver) == Some(name) {
        return crate::value::js_nanbox_get_pointer(receiver) as *mut ObjectHeader;
    }
    let message = format!("Value of this must be of type {name}");
    let text = crate::string::js_string_from_bytes(message.as_ptr(), message.len() as u32);
    crate::exception::throw_core(crate::error::CoreError::type_error(text))
}

extern "C" fn url_prototype_href_thunk(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
) -> f64 {
    crate::url_hooks::url_get_href(web_method_receiver(this, "URL"))
}

fn web_method_enumerable(proto_obj: *mut ObjectHeader, name: &str) {
    super::super::set_builtin_property_attrs(
        proto_obj as usize,
        name.to_string(),
        super::super::PropertyAttrs::new(true, true, true),
    );
}

/// Install a FIXED-string `Symbol.toStringTag` data property (`{ value: tag,
/// writable: false, enumerable: false, configurable: true }`, ES2019
/// WebIDL/`get %TypedArray%.prototype [ @@toStringTag ]` sibling shape but a
/// plain data property rather than a getter -- these Web API interfaces
/// each own a single fixed tag, unlike the shared TypedArray prototype) on
/// `proto_obj`. #10555: `Object.prototype.toString.call(x)` and
/// `x[Symbol.toStringTag]` for these types are ALSO answered directly by
/// `crate::object::web_builtin_to_string_tag` (`object/to_string_tag.rs`)
/// for every instance shape that reaches it -- most of these types' own
/// instances never link `[[Prototype]]` back to this very `proto_obj` (see
/// that function's doc comment), so that synthesized answer is load-bearing
/// for `x[Symbol.toStringTag]`/`toString.call(x)` on an INSTANCE. This
/// installs the matching descriptor on the constructor's `.prototype`
/// object itself so `Object.getOwnPropertyDescriptor(Ctor.prototype,
/// Symbol.toStringTag)` also reflects a real, correctly-shaped descriptor
/// (test262-style reflection, and libraries that copy descriptors off the
/// prototype rather than reading the instance).
unsafe fn install_web_builtin_to_string_tag(proto_obj: *mut ObjectHeader, tag: &str) {
    if proto_obj.is_null() {
        return;
    }
    // R-DECL-FILL: a declared layout already holds the tag key and its
    // read-only entry; the tag fills its slot.
    if let Some(pos) = crate::object::runtime_layouts::decl_fill_tag_position(proto_obj) {
        if let Some(f) = crate::object::runtime_layouts::decl_fill_of(proto_obj) {
            crate::object::decl_fill_members::string(f, pos, tag);
        }
        return;
    }
    let symbol = crate::symbol::well_known_symbol("toStringTag");
    if symbol.is_null() {
        return;
    }
    let key = crate::string::js_string_from_bytes(tag.as_ptr(), tag.len() as u32);
    let value = f64::from_bits(crate::value::js_nanbox_string(key as i64).to_bits());
    crate::symbol::js_object_set_symbol_property(
        crate::value::js_nanbox_pointer(proto_obj as i64),
        crate::value::js_nanbox_pointer(symbol as i64),
        value,
    );
    crate::symbol::set_symbol_property_attrs(
        proto_obj as usize,
        symbol as usize,
        crate::object::PropertyAttrs::new(false, false, true),
    );
}

/// The Annex B §B.2.2 legacy accessor helpers, own methods of
/// `%Object.prototype%` only (ECMA-262 B.2.2). Every other builtin prototype
/// inherits every `Object.prototype` member through its [[Prototype]] chain,
/// as node does: a copy would be an own key node does not have and would
/// hide `Object.prototype`'s method from the chain.
const ANNEX_B_OBJECT_PROTO_METHODS: &[(&str, u32)] = &[
    ("__defineGetter__", 2),
    ("__defineSetter__", 2),
    ("__lookupGetter__", 1),
    ("__lookupSetter__", 1),
];

/// An accessor on a buffer kind's prototype (`ArrayBuffer.prototype.byteLength`
/// and friends): a getter closure, no setter.
fn install_buffer_proto_getter(
    proto_obj: *mut ObjectHeader,
    name: &str,
    thunk: *const crate::closure::JsFunctionInfo,
) {
    unsafe {
        let getter = crate::closure::js_closure_alloc(thunk, 0);
        if !getter.is_null() {
            let getter_bits = crate::value::js_nanbox_pointer(getter as i64).to_bits();
            install_builtin_getter(proto_obj, name, getter_bits);
        }
    }
}

/// Populate well-known method properties on a built-in constructor's
/// prototype object. Each registered method is a closure carrying a
/// proper `name` property so feature-detection idioms like
/// `typeof Array.prototype.map === "function"` and `.name === "map"`
/// agree with Node when the value is read through indirection.
///
/// These methods retain dedicated thunks for spec-accurate call behavior —
/// `Array.prototype.slice` (ramda's curry/variadic helpers
/// reach through `Array.prototype.slice.call(args, …)` and depend on it
/// returning a real sliced array, even via indirection),
/// `Array.prototype.toString` (generic `join` dispatch), and
/// `Object.prototype.toString` (ramda's `_isArguments.js` IIFE calls
/// `Object.prototype.toString.call(arguments)` at module-init time).
/// All other methods are noop-backed: typeof + `.name` introspection
/// works, but a stored-and-called-indirect reference returns undefined.
/// The common forms — `arr.map(fn)` (codegen's NativeMethodCall) and
/// `Array.prototype.map.call(arr, fn)` (HIR rewrite, see
/// `try_builtin_prototype_method_apply_call`) — are unaffected.
/// #7760: install `value` as `proto_obj`'s OWN `[Symbol.iterator]`, with the
/// spec descriptor. Mirrors `collection_proto_thunks::install_collection_iterator_symbol`;
/// kept here because `Array.prototype` is populated in this module.
fn install_builtin_iterator_symbol(proto_obj: *mut ObjectHeader, value: f64) {
    install_builtin_well_known_symbol_method(proto_obj, "iterator", value);
}

/// `proto[Symbol.<symbol_name>] = value` as a method alias (`{ writable,
/// configurable }`): the same function object as the named member.
pub(crate) fn install_builtin_well_known_symbol_method(
    proto_obj: *mut ObjectHeader,
    symbol_name: &str,
    value: f64,
) {
    let attrs = crate::object::PropertyAttrs::new(true, false, true);
    install_builtin_well_known_symbol_value(proto_obj, symbol_name, value, attrs);
}

/// `proto[Symbol.<symbol_name>] = value` with the descriptor bits `attrs`.
pub(crate) fn install_builtin_well_known_symbol_value(
    proto_obj: *mut ObjectHeader,
    symbol_name: &str,
    value: f64,
    attrs: crate::object::PropertyAttrs,
) {
    if proto_obj.is_null() || value.to_bits() == crate::value::TAG_UNDEFINED {
        return;
    }
    let iter = crate::symbol::well_known_symbol(symbol_name);
    if iter.is_null() {
        return;
    }
    unsafe {
        crate::symbol::js_object_set_symbol_property(
            crate::value::js_nanbox_pointer(proto_obj as i64),
            f64::from_bits(crate::value::JSValue::pointer(iter as *const u8).bits()),
            value,
        );
    }
    crate::symbol::set_symbol_property_attrs(proto_obj as usize, iter as usize, attrs);
}

/// #10482: install `Object.prototype.__proto__` as a REAL accessor
/// descriptor — `{ get, set, enumerable: false, configurable: true }`, per
/// ECMA-262 Annex B §B.3.1, not special-casing of `__proto__` as a magic key name.
/// `hasOwnProperty`/`Object.hasOwn`/`getOwnPropertyNames`/
/// `getOwnPropertyDescriptor`/`"__proto__" in {}`/`Reflect.ownKeys` all read
/// `ACCESSOR_DESCRIPTORS`/`PROPERTY_DESCRIPTORS` unconditionally, so a real
/// entry here is what makes them agree with Node.
///
/// The holder shape records the accessor and its ordinary slot owns the pair.
/// Every read and reflection query observes those same shape facts.
///
/// The getter delegates to `js_object_get_prototype_of`, which already
/// implements the getter's exact spec shape (ToObject-style wrapper
/// resolution for primitives, Proxy/Temporal/handle receivers, and a throw
/// on `null`/`undefined`). The setter delegates to
/// `proxy::legacy_dunder_proto_set`, the Annex-B logic shared with `proxy.rs`'s
/// `ordinary_set_with_receiver` (#6828), so both call sites cannot drift apart. Once this
/// descriptor exists, `own_set_descriptor` finds it and dispatches through
/// the ordinary accessor-setter path before that inlined special case is
/// ever reached (see the comment there).
fn install_object_prototype_dunder_proto(proto_obj: *mut ObjectHeader) {
    if proto_obj.is_null() {
        return;
    }
    let getter = crate::closure::js_closure_alloc(
        crate::fn_info!(#[realm("Object.prototype.__proto__.<get>", effects = { returns(proto(this)) })] export crate::object::global_this::proto_methods::object_prototype_dunder_proto_getter_thunk, 0; with_name("get __proto__"), with_declared(0)),
        0,
    );
    let setter = crate::closure::js_closure_alloc(
        crate::fn_info!(#[realm("Object.prototype.__proto__.<set>")] export crate::object::global_this::proto_methods::object_prototype_dunder_proto_setter_thunk, 1; with_name("set __proto__"), with_declared(1)),
        0,
    );
    if getter.is_null() || setter.is_null() {
        return;
    }

    super::super::native_module::set_bound_native_closure_name(getter, "get __proto__");
    super::super::native_module::set_bound_native_closure_name(setter, "set __proto__");
    super::super::native_module::set_builtin_closure_length(getter as usize, 0);
    super::super::native_module::set_builtin_closure_length(setter as usize, 1);
    super::super::native_module::set_builtin_closure_non_constructable(getter as usize);
    super::super::native_module::set_builtin_closure_non_constructable(setter as usize);
    let get_bits = crate::value::js_nanbox_pointer(getter as i64).to_bits();
    let set_bits = crate::value::js_nanbox_pointer(setter as i64).to_bits();
    // The runtime's own %Object.prototype% is born with the static layout
    // (`runtime_layouts::OBJECT_PROTOTYPE`), which lists `__proto__` as an
    // accessor: its slot takes the pair. A host realm's %Object.prototype%
    // (`perry_host_core_constructor_new_v1`) is an ordinary object the host
    // allocated without that key: the key arrives through the accessor funnel,
    // `{ get, set, enumerable: false, configurable: true }` (ECMA-262 B.2.2.1),
    // never as a default data key whose value is the pair.
    // SAFETY: the fresh intrinsic, under the bootstrap's no-move scope.
    if !unsafe { crate::object::key_attrs::object_key_is_accessor(proto_obj, b"__proto__") } {
        unsafe {
            crate::object::install_builtin_accessor(proto_obj, "__proto__", get_bits, set_bits)
        };
        return;
    }
    unsafe {
        crate::object::accessor_pair::store_own_accessor_bytes(
            proto_obj as usize,
            b"__proto__",
            Some(crate::object::accessor_pair::Accessor {
                get: get_bits,
                set: set_bits,
                ..Default::default()
            }),
        );
    }
}

/// `Function.prototype.caller` and `.arguments` (ECMA-262 §10.2.4
/// AddRestrictedFunctionProperties), in the slots the static layout lists.
/// Each half is its own function (`get caller`, `set caller`, ...) as in V8,
/// none of them `%ThrowTypeError%`; every one throws the restricted TypeError.
fn install_function_restricted_accessors(proto_obj: *mut ObjectHeader) {
    if proto_obj.is_null() {
        return;
    }
    let pairs = [
        (
            &b"arguments"[..],
            crate::fn_info!(#[realm("Function.prototype.arguments.<get>", effects = { returns(never) })] export crate::object::global_this::proto_methods::function_restricted_getter_thunk, 0; with_name("get arguments"), with_declared(0), with_flags(crate::closure::FN_NON_CONSTRUCTOR)),
            crate::fn_info!(#[realm("Function.prototype.arguments.<set>", effects = { returns(never) })] export crate::object::global_this::proto_methods::function_restricted_setter_thunk, 1; with_name("set arguments"), with_declared(1), with_flags(crate::closure::FN_NON_CONSTRUCTOR)),
        ),
        (
            &b"caller"[..],
            crate::fn_info!(#[realm("Function.prototype.caller.<get>", effects = { returns(never) })] export crate::object::global_this::proto_methods::function_restricted_getter_thunk, 0; with_name("get caller"), with_declared(0), with_flags(crate::closure::FN_NON_CONSTRUCTOR)),
            crate::fn_info!(#[realm("Function.prototype.caller.<set>", effects = { returns(never) })] export crate::object::global_this::proto_methods::function_restricted_setter_thunk, 1; with_name("set caller"), with_declared(1), with_flags(crate::closure::FN_NON_CONSTRUCTOR)),
        ),
    ];
    let half = |info, label: &str, length: u32| {
        let closure = crate::closure::js_closure_alloc(info, 0);
        if closure.is_null() {
            return None;
        }
        super::super::native_module::set_bound_native_closure_name(closure, label);
        super::super::native_module::set_builtin_closure_length(closure as usize, length);
        super::super::native_module::set_builtin_closure_non_constructable(closure as usize);
        Some(crate::value::js_nanbox_pointer(closure as i64).to_bits())
    };
    // Every half is born before any slot is written: a failed allocation
    // leaves both slots as the static layout made them, never one pair.
    let mut accessors = Vec::with_capacity(pairs.len());
    for (key, get_info, set_info) in pairs {
        let name = std::str::from_utf8(key).unwrap_or_default();
        let (Some(get), Some(set)) = (
            half(get_info, &format!("get {name}"), 0),
            half(set_info, &format!("set {name}"), 1),
        ) else {
            return;
        };
        accessors.push((key, get, set));
    }
    for (key, get, set) in accessors {
        // SAFETY: the fresh intrinsic, under the bootstrap's no-move scope.
        unsafe {
            crate::object::accessor_pair::store_own_accessor_bytes(
                proto_obj as usize,
                key,
                Some(crate::object::accessor_pair::Accessor {
                    get,
                    set,
                    ..Default::default()
                }),
            );
        }
    }
}

pub(crate) const RESTRICTED_ACCESS: &[u8] = b"'caller', 'callee', and 'arguments' properties may not be accessed on strict mode functions or the arguments objects for calls to them";

extern "C" fn function_restricted_getter_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    crate::object::throw_object_type_error(RESTRICTED_ACCESS);
}

extern "C" fn function_restricted_setter_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    _value: f64,
) -> f64 {
    crate::object::throw_object_type_error(RESTRICTED_ACCESS);
}

extern "C" fn object_prototype_dunder_proto_getter_thunk(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
) -> f64 {
    // Spec (Annex B §B.3.1 `get __proto__`): `ToObject(this).[[GetPrototypeOf]]()`.
    // `js_object_get_prototype_of` already implements exactly this shape —
    // wrapper-prototype resolution for primitives, Proxy/Temporal/handle
    // receivers, and a throw on `null`/`undefined` (the `ToObject` failure
    // case) — so the getter is a direct delegation, not a reimplementation.
    let receiver = this.as_f64();
    crate::object::js_object_get_prototype_of(receiver)
}

extern "C" fn object_prototype_dunder_proto_setter_thunk(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    value: f64,
) -> f64 {
    let receiver = this.as_f64();
    crate::proxy::legacy_dunder_proto_set(receiver, value);
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

/// Install a native accessor (getter only) on a builtin prototype. The getter
/// is an ordinary `ClosureHeader` that takes its receiver as `this`
/// and brand-checks it, so `Object.getOwnPropertyDescriptor(P, k).get.call({})`
/// throws like node's.
///
/// The key belongs to the prototype shape, so reflection and enumeration
/// observe the same accessor facts as ordinary reads. Native builtins use
/// non-enumerable attributes by default
/// (`ArrayBuffer.prototype.byteLength`), so the WebIDL flags are restated on
/// the same entry afterwards: interface members are
/// `{ enumerable: true, configurable: true }`, and node prints
/// `for-in d: decode,encoding,fatal,ignoreBOM`.
fn install_web_getter_accessor(
    proto_obj: *mut ObjectHeader,
    name: &str,
    getter: *const crate::closure::JsFunctionInfo,
) {
    unsafe {
        let closure = crate::closure::js_closure_alloc(getter, 0);
        if closure.is_null() {
            return;
        }
        let get_bits = crate::value::js_nanbox_pointer(closure as i64).to_bits();
        // Spec: an accessor getter's own `.name` is `"get " + key` and its
        // `.length` is 0, and it is not constructable.
        super::super::native_module::set_bound_native_closure_name(closure, &format!("get {name}"));
        super::super::native_module::set_builtin_closure_length(closure as usize, 0);
        super::super::native_module::set_builtin_closure_non_constructable(closure as usize);
        install_builtin_getter(proto_obj, name, get_bits);
        super::super::set_builtin_accessor_descriptor(
            proto_obj as usize,
            name.to_string(),
            super::super::AccessorDescriptor {
                get: get_bits,
                set: 0,
            },
            super::super::PropertyAttrs::new(true, true, true),
        );
    }
}

/// Mark an already-installed prototype method enumerable. WebIDL interface
/// members are enumerable; `install_proto_method` records the ECMA-262 builtin
/// shape (`enumerable: false`), which is right for its other callers, so the
/// text family restates its own entries here instead.
fn make_proto_member_enumerable(proto_obj: *mut ObjectHeader, name: &str) {
    super::super::set_builtin_property_attrs(
        proto_obj as usize,
        name.to_string(),
        super::super::PropertyAttrs::new(true, true, true),
    );
}

pub(crate) fn populate_builtin_prototype_methods(builtin_name: &str, proto_obj: *mut ObjectHeader) {
    populate_prototype_methods(builtin_name, proto_obj, false)
}

/// The Array.prototype methods a native host realm shares with this runtime.
/// The realm's own algorithms (`host_array_intrinsics`) replace the rest.
#[cfg(feature = "native-host-objects")]
pub(crate) fn populate_native_array_methods(holder: *mut ObjectHeader) {
    populate_prototype_methods("Array", holder, true)
}

// Size optimization stops at installation; prototype method bodies stay hot.
#[optimize(size)]
#[rustfmt::skip] fn populate_prototype_methods(builtin_name: &str, proto_obj: *mut ObjectHeader, native: bool) {
    if proto_obj.is_null() {
        return;
    }
    // #3662: Map/Set/WeakMap/WeakSet prototypes get brand-checking thunks
    // (own module, to keep this file under the 2000-line gate).
    if collection_proto_thunks::install_collection_proto_methods(builtin_name, proto_obj) {
        // Map/Set fill their tag into its declared slot (R-DECL-FILL).
        if !unsafe { crate::object::runtime_layouts::on_declared_prototype_layout(proto_obj) } {
            set_intrinsic_to_string_tag(proto_obj, builtin_name);
        }
        return;
    }
    // #7947: WeakRef / FinalizationRegistry prototypes get brand-checking
    // thunks, so `WeakRef.prototype.deref.call(wr)`, `wr.deref.bind(wr)` and
    // `typeof wr.deref` resolve instead of answering `undefined`.
    if super::super::weakref_proto_thunks::install_weakref_proto_methods(builtin_name, proto_obj) {
        return;
    }
    // #4795: TC39 explicit-resource-management stacks.
    if super::super::disposable_proto_thunks::install_disposable_proto_methods(
        builtin_name,
        proto_obj,
    ) {
        return;
    }
    // #4100: primitive wrapper prototypes need real thunks for their own
    // methods so reflective calls brand-check `this` instead of hitting the
    // generic Object no-op/valueOf fallbacks.
    if primitive_proto_thunks::install_primitive_proto_methods(builtin_name, proto_obj) {
        // #11915: every `Object.prototype` member the wrapper prototype does
        // not own in node (`toLocaleString` on Boolean/String/Symbol,
        // `hasOwnProperty`, ...) is inherited from `%Object.prototype%`, never
        // copied.
        return;
    }
    match builtin_name {
        "Array" => {
            // Install the iteration member before the wide named-method layout:
            // its body then lives in the shape's existing ConstFn lanes.
            let scope = crate::gc::RuntimeHandleScope::new();
            let values = crate::closure::js_closure_alloc(
                crate::fn_info!(#[realm(Array.prototype.values)] export crate::object::global_this::array_error::array_prototype_values_thunk, 1; with_declared(0), with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR | crate::codegen_abi::FN_PERMANENT_IMAGE)),
                0,
            );
            super::super::native_module::set_bound_native_closure_name(values, "values");
            let values = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(values as i64));
            crate::array::note_realm_array_values(
                crate::value::js_nanbox_get_pointer(values.get_nanbox_f64()) as usize,
            );
            install_builtin_iterator_symbol(proto_obj, values.get_nanbox_f64());
            install_proto_method(
                proto_obj,
                "slice",
                crate::fn_info!(#[realm(Array.prototype.slice)] export crate::object::global_this::array_error::array_prototype_slice_thunk, 2; with_name("slice"), with_declared(2), with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR)),
                2,
            );
            install_proto_method_alias(proto_obj, "toString", realm_array_to_string());
            if !native {
            install_noop_proto_methods(proto_obj, &[("toLocaleString", realm_noop_tolocalestring_0_metadata!(length))]);
            // A real thunk: the no-op one re-dispatched `toSpliced` by name on
            // `this` and answered `{}` for every receiver that is no plain
            // Array (an Array-subclass instance, an array-like, a Proxy).
            install_proto_method(
                proto_obj,
                "toSpliced",
                crate::fn_info!(#[realm(Array.prototype.toSpliced)] export native_args crate::object::global_this::array_error::array_prototype_to_spliced_thunk, 1; with_name("toSpliced"), with_length(2), with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR)),
                2,
            );
            install_proto_method(
                proto_obj,
                "entries",
                crate::fn_info!(#[realm(Array.prototype.entries)] export crate::object::global_this::array_error::array_prototype_entries_thunk, 1; with_name("entries"), with_declared(0), with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR)),
                0,
            );
            install_proto_method(
                proto_obj,
                "keys",
                crate::fn_info!(#[realm(Array.prototype.keys)] export crate::object::global_this::array_error::array_prototype_keys_thunk, 1; with_name("keys"), with_declared(0), with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR)),
                0,
            );
            install_proto_method(
                proto_obj,
                "toReversed",
                crate::fn_info!(#[realm(Array.prototype.toReversed)] export crate::object::global_this::array_error::array_prototype_to_reversed_thunk, 1; with_name("toReversed"), with_declared(0), with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR)),
                0,
            );
            install_proto_method(
                proto_obj,
                "toSorted",
                crate::fn_info!(#[realm(Array.prototype.toSorted)] export crate::object::global_this::array_error::array_prototype_to_sorted_thunk, 1; with_name("toSorted"), with_declared(1), with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR)),
                1,
            );
            install_proto_method(
                proto_obj,
                "with",
                crate::fn_info!(#[realm(Array.prototype.with)] export crate::object::global_this::array_error::array_prototype_with_thunk, 2; with_name("with"), with_declared(2), with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR)),
                2,
            );
            }
            install_proto_method(
                proto_obj,
                "flat",
                crate::fn_info!(#[realm(Array.prototype.flat)] export crate::object::global_this::array_error::array_prototype_flat_thunk, 1; with_name("flat"), with_declared(0), with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR)),
                0,
            );
            // Generic mutators get REAL thunks (vs the noop above) so a borrowed
            // reference works: `obj.pop = Array.prototype.pop; obj.pop()` and
            // `Array.prototype.splice.call(obj, …)`. Each reads its `this` and
            // runs the array algorithm on a real array or array-like object.
            // #7760: `values` was a NOOP in the list above, and
            // `Array.prototype[Symbol.iterator]` was not an own property at all
            // — the symbol getter synthesized a receiver-bound method on every
            // read. Install one real function and make it the own `@@iterator`,
            // matching Map/Set/String/%TypedArray%, which already do this
            // (`install_collection_iterator_symbol`). Attributes are the spec's
            // `{ writable: true, enumerable: false, configurable: true }`.
            let key = crate::string::intern_ascii_literal(b"values");
            super::super::js_object_set_field_by_name(proto_obj, key, values.get_nanbox_f64());
            super::super::set_builtin_property_attrs(
                proto_obj as usize,
                "values".into(),
                super::super::PropertyAttrs::new(true, false, true),
            );
            install_proto_method(
                proto_obj,
                "pop",
                crate::fn_info!(#[realm(Array.prototype.pop)] export crate::object::global_this::array_error::array_prototype_pop_thunk, 1; with_name("pop"), with_declared(0), with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR | perry_abi::FN_RESOLVES_ARRAY_THIS)),
                0,
            );
            install_proto_method(
                proto_obj,
                "shift",
                crate::fn_info!(#[realm(Array.prototype.shift)] export crate::object::global_this::array_error::array_prototype_shift_thunk, 1; with_name("shift"), with_declared(0), with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR)),
                0,
            );
            install_proto_method(
                proto_obj,
                "reverse",
                crate::fn_info!(#[realm(Array.prototype.reverse, effects = { reads(this); stores(elems(this) -> elems(this)); returns(this) })] export crate::object::global_this::array_error::array_prototype_reverse_thunk, 1; with_name("reverse"), with_declared(0), with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR)),
                0,
            );
            install_proto_method_rest_with_length(
                proto_obj,
                "push",
                crate::fn_info!(#[realm(Array.prototype.push, effects = { reads(this); stores(rest(0) -> elems(this)); returns(prim(num)) })] export native_args crate::object::global_this::array_error::array_prototype_push_thunk, 1; with_name("push"), with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR | perry_abi::FN_RESOLVES_ARRAY_THIS)),
                1,
            );
            install_proto_method_rest_with_length(
                proto_obj,
                "unshift",
                crate::fn_info!(#[realm(Array.prototype.unshift)] export native_args crate::object::global_this::array_error::array_prototype_unshift_thunk, 1; with_name("unshift"), with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR)),
                1,
            );
            install_proto_method_rest_with_length(
                proto_obj,
                "splice",
                crate::fn_info!(#[realm(Array.prototype.splice)] export native_args crate::object::global_this::array_error::array_prototype_splice_thunk, 1; with_name("splice"), with_length(2), with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR)),
                2,
            );
            // #6908: `fill` / `copyWithin` get real thunks too — a Proxy
            // receiver resolves them through `Get(proxy, name)` to the
            // prototype thunk, so the previous noop backing silently returned
            // undefined without firing a trap.
            install_proto_method_rest_with_length(
                proto_obj,
                "fill",
                crate::fn_info!(#[realm(Array.prototype.fill, effects = { reads(this); coerce(arg(1), ToPrimitive); coerce(arg(2), ToPrimitive); stores(arg(0) -> elems(this)); returns(this) })] export native_args crate::object::global_this::array_error::array_prototype_fill_thunk, 1; with_name("fill"), with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR)),
                1,
            );
            install_proto_method_rest_with_length(
                proto_obj,
                "copyWithin",
                crate::fn_info!(#[realm(Array.prototype.copyWithin)] export native_args crate::object::global_this::array_error::array_prototype_copy_within_thunk, 1; with_name("copyWithin"), with_length(2), with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR)),
                2,
            );
            // `sort` / `concat` get real thunks too: a borrowed
            // `obj.sort = Array.prototype.sort; obj.sort()` must run the
            // generic engine on the receiver (test262 sort/S15.4.4.11_A3_T1,
            // A4_T3, concat/S15.4.4.4_A2_T1) — the previous noop thunk
            // silently returned undefined.
            install_proto_method(
                proto_obj,
                "sort",
                crate::fn_info!(#[realm(Array.prototype.sort, effects = { reads(this); coerce(elems(this), ToPrimitive); calls(arg(0), this = prim(undefined), args = [elems(this), elems(this)]); coerce(returned(0), ToPrimitive); stores(elems(this) -> elems(this)); returns(this) })] export crate::object::global_this::array_error::array_prototype_sort_thunk, 1; with_name("sort"), with_declared(1), with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR)),
                1,
            );
            // Iteration / search methods: real generic-engine thunks (rest
            // shape — spec `.length` recorded separately below).
            let arraylike_thunks: [(&str, *const crate::closure::JsFunctionInfo, u32); 15] = [
                (
                    "forEach",
                    crate::fn_info!(#[realm(Array.prototype.forEach, effects = { reads(this); calls(arg(0), this = arg(1), args = [elems(this), prim(num) | elems(this), this]); stores(fresh); returns(prim(undefined)) })] export native_args crate::object::global_this::array_error::array_proto_forEach_thunk, 1; with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR)),
                    1,
                ),
                (
                    "map",
                    crate::fn_info!(#[realm(Array.prototype.map, effects = { reads(this); calls(arg(0), this = arg(1), args = [elems(this), prim(num), this]); returns(species(this, indices, args = [prim(num)], elems = [returned(0)])) })] export native_args crate::object::global_this::array_error::array_proto_map_thunk, 1; with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR)),
                    1,
                ),
                (
                    "filter",
                    crate::fn_info!(#[realm(Array.prototype.filter, effects = { reads(this); calls(arg(0), this = arg(1), args = [elems(this), prim(num), this]); returns(species(this, args = [prim(num)], elems = [elems(this)])) })] export native_args crate::object::global_this::array_error::array_proto_filter_thunk, 1; with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR)),
                    1,
                ),
                (
                    "flatMap",
                    crate::fn_info!(#[realm(Array.prototype.flatMap)] export native_args crate::object::global_this::array_error::array_proto_flatMap_thunk, 1; with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR)),
                    1,
                ),
                (
                    "some",
                    crate::fn_info!(#[realm(Array.prototype.some, effects = { reads(this); calls(arg(0), this = arg(1), args = [elems(this), prim(num), this]); stores(fresh); returns(prim(bool)) })] export native_args crate::object::global_this::array_error::array_proto_some_thunk, 1; with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR)),
                    1,
                ),
                (
                    "every",
                    crate::fn_info!(#[realm(Array.prototype.every, effects = { reads(this); calls(arg(0), this = arg(1), args = [elems(this), prim(num), this]); stores(fresh); returns(prim(bool)) })] export native_args crate::object::global_this::array_error::array_proto_every_thunk, 1; with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR)),
                    1,
                ),
                (
                    "find",
                    crate::fn_info!(#[realm(Array.prototype.find, effects = { reads(this); calls(arg(0), this = arg(1), args = [elems(this), prim(num), this]); stores(fresh); returns(elems(this)); returns(prim(undefined)) })] export native_args crate::object::global_this::array_error::array_proto_find_thunk, 1; with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR)),
                    1,
                ),
                (
                    "findIndex",
                    crate::fn_info!(#[realm(Array.prototype.findIndex)] export native_args crate::object::global_this::array_error::array_proto_findIndex_thunk, 1; with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR)),
                    1,
                ),
                (
                    "findLast",
                    crate::fn_info!(#[realm(Array.prototype.findLast)] export native_args crate::object::global_this::array_error::array_proto_findLast_thunk, 1; with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR)),
                    1,
                ),
                (
                    "findLastIndex",
                    crate::fn_info!(#[realm(Array.prototype.findLastIndex)] export native_args crate::object::global_this::array_error::array_proto_findLastIndex_thunk, 1; with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR)),
                    1,
                ),
                (
                    "reduce",
                    crate::fn_info!(#[realm(Array.prototype.reduce)] export native_args crate::object::global_this::array_error::array_proto_reduce_thunk, 1; with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR)),
                    1,
                ),
                (
                    "reduceRight",
                    crate::fn_info!(#[realm(Array.prototype.reduceRight)] export native_args crate::object::global_this::array_error::array_proto_reduceRight_thunk, 1; with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR)),
                    1,
                ),
                (
                    "indexOf",
                    crate::fn_info!(#[realm(Array.prototype.indexOf, effects = { reads(this); coerce(arg(1), ToPrimitive); identity(arg(0)); identity(elems(this)); stores(fresh); returns(prim(num)) })] export native_args crate::object::global_this::array_error::array_proto_indexOf_thunk, 1; with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR)),
                    1,
                ),
                (
                    "lastIndexOf",
                    crate::fn_info!(#[realm(Array.prototype.lastIndexOf)] export native_args crate::object::global_this::array_error::array_proto_lastIndexOf_thunk, 1; with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR)),
                    1,
                ),
                (
                    "includes",
                    crate::fn_info!(#[realm(Array.prototype.includes, effects = { reads(this); coerce(arg(1), ToPrimitive); identity(arg(0)); identity(elems(this)); stores(fresh); returns(prim(bool)) })] export native_args crate::object::global_this::array_error::array_proto_includes_thunk, 1; with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR)),
                    1,
                ),
            ];
            for (name, thunk, len) in arraylike_thunks {
                install_proto_method_rest_with_length(proto_obj, name, thunk, len);
            }
            install_proto_method(
                proto_obj,
                "at",
                crate::fn_info!(#[realm(Array.prototype.at)] export crate::object::global_this::array_error::array_proto_at_thunk, 1; with_name("at"), with_declared(1), with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR)),
                1,
            );
            install_proto_method(
                proto_obj,
                "join",
                crate::fn_info!(#[realm(Array.prototype.join, effects = { reads(this); coerce(elems(this), ToPrimitive); coerce(arg(0), ToPrimitive); stores(fresh); returns(prim(str)) })] export crate::object::global_this::array_error::array_proto_join_thunk, 1; with_name("join"), with_declared(1), with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR)),
                1,
            );
            install_proto_method_rest_with_length(
                proto_obj,
                "concat",
                crate::fn_info!(#[realm(Array.prototype.concat)] export native_args crate::object::global_this::array_error::array_prototype_concat_thunk, 1; with_name("concat"), with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR)),
                1,
            );
        }
        "ArrayBuffer" => {
            // node's own-key order: constructor byteLength slice maxByteLength
            // resizable resize transfer transferToFixedLength detached
            // @@toStringTag. `valueOf` / `toLocaleString` are Object.prototype's
            // (the chain), not own copies.
            install_buffer_proto_getter(proto_obj, "byteLength", crate::fn_info!(#[realm("ArrayBuffer.prototype.byteLength.<get>", provider = intrinsic_closure, effects = { returns(prim(num)) })] export crate::object::global_this::typed_array::array_buffer_byte_length_getter_thunk, 0; with_name("get byteLength"), with_declared(0), with_flags(crate::closure::FN_NON_CONSTRUCTOR)));
            install_proto_method(
                proto_obj,
                "slice",
                crate::fn_info!(#[realm(ArrayBuffer.prototype.slice)] export crate::object::global_this::typed_array::array_buffer_slice_thunk, 2; with_name("slice"), with_declared(2), with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR)),
                2,
            );
            install_buffer_proto_getter(proto_obj, "maxByteLength", crate::fn_info!(#[realm("ArrayBuffer.prototype.maxByteLength.<get>", provider = intrinsic_closure, effects = { returns(prim(num)) })] export crate::object::global_this::typed_array::array_buffer_max_byte_length_getter_thunk, 0; with_name("get maxByteLength"), with_declared(0), with_flags(crate::closure::FN_NON_CONSTRUCTOR)));
            install_buffer_proto_getter(proto_obj, "resizable", crate::fn_info!(#[realm("ArrayBuffer.prototype.resizable.<get>", provider = intrinsic_closure, effects = { returns(prim(bool)) })] export crate::object::global_this::typed_array::array_buffer_resizable_getter_thunk, 0; with_name("get resizable"), with_declared(0), with_flags(crate::closure::FN_NON_CONSTRUCTOR)));
            // ES2024 (#10873): `resize`, `transfer`, `transferToFixedLength`.
            install_proto_method(
                proto_obj,
                "resize",
                crate::fn_info!(#[realm(ArrayBuffer.prototype.resize)] export crate::object::global_this::typed_array::array_buffer_resize_thunk, 1; with_name("resize"), with_declared(1), with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR)),
                1,
            );
            // The transfer thunks take the optional `newLength` (call arity 1);
            // the spec `.length` of both is 0.
            let transfers: [(&str, *const crate::closure::JsFunctionInfo); 2] = [
                (
                    "transfer",
                    crate::fn_info!(#[realm(ArrayBuffer.prototype.transfer, spec = {length = 0}, emit = metadata(realm_arraybuffer_transfer_public))] export crate::object::global_this::typed_array::array_buffer_transfer_thunk, 1; with_declared(1), with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR)),
                ),
                (
                    "transferToFixedLength",
                    crate::fn_info!(#[realm(ArrayBuffer.prototype.transferToFixedLength, spec = {length = 0}, emit = metadata(realm_arraybuffer_transfer_public))] export crate::object::global_this::typed_array::array_buffer_transfer_to_fixed_length_thunk, 1; with_declared(1), with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR)),
                ),
            ];
            for (name, thunk) in transfers {
                let installed = install_proto_method(proto_obj, name, thunk, 1);
                let closure = crate::value::js_nanbox_get_pointer(installed) as usize;
                if closure != 0 {
                    super::super::native_module::set_builtin_closure_length(closure, realm_arraybuffer_transfer_public!(length));
                }
            }
            install_buffer_proto_getter(proto_obj, "detached", crate::fn_info!(#[realm("ArrayBuffer.prototype.detached.<get>", provider = intrinsic_closure, effects = { returns(prim(bool)) })] export crate::object::global_this::typed_array::array_buffer_detached_getter_thunk, 0; with_name("get detached"), with_declared(0), with_flags(crate::closure::FN_NON_CONSTRUCTOR)));
            set_intrinsic_to_string_tag(proto_obj, "ArrayBuffer");
        }
        "SharedArrayBuffer" => {
            // node's own-key order: constructor byteLength slice maxByteLength
            // growable grow @@toStringTag. The brand-checking `slice` / `grow`
            // and getters serve `.call(notSab)`; instances dispatch through
            // buffer_dispatch.
            install_buffer_proto_getter(proto_obj, "byteLength", crate::fn_info!(#[realm("SharedArrayBuffer.prototype.byteLength.<get>", provider = intrinsic_closure, effects = { returns(prim(num)) })] export crate::object::global_this::typed_array::shared_array_buffer_byte_length_getter_thunk, 0; with_name("get byteLength"), with_declared(0), with_flags(crate::closure::FN_NON_CONSTRUCTOR)));
            install_proto_method(
                proto_obj,
                "slice",
                crate::fn_info!(#[realm(SharedArrayBuffer.prototype.slice)] export crate::object::global_this::typed_array::shared_array_buffer_slice_thunk, 2; with_name("slice"), with_declared(2), with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR)),
                2,
            );
            install_buffer_proto_getter(proto_obj, "maxByteLength", crate::fn_info!(#[realm("SharedArrayBuffer.prototype.maxByteLength.<get>", provider = intrinsic_closure, effects = { returns(prim(num)) })] export crate::object::global_this::typed_array::shared_array_buffer_max_byte_length_getter_thunk, 0; with_name("get maxByteLength"), with_declared(0), with_flags(crate::closure::FN_NON_CONSTRUCTOR)));
            install_buffer_proto_getter(proto_obj, "growable", crate::fn_info!(#[realm("SharedArrayBuffer.prototype.growable.<get>", provider = intrinsic_closure, effects = { returns(prim(bool)) })] export crate::object::global_this::typed_array::shared_array_buffer_growable_getter_thunk, 0; with_name("get growable"), with_declared(0), with_flags(crate::closure::FN_NON_CONSTRUCTOR)));
            install_proto_method(
                proto_obj,
                "grow",
                crate::fn_info!(#[realm(SharedArrayBuffer.prototype.grow)] export crate::object::global_this::typed_array::shared_array_buffer_grow_thunk, 1; with_name("grow"), with_declared(1), with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR)),
                1,
            );
            set_intrinsic_to_string_tag(proto_obj, "SharedArrayBuffer");
        }
        "DataView" => {
            // Install the reflectable `byteLength`/`byteOffset`/`buffer`
            // accessors and the `get*`/`set*` numeric methods on
            // `DataView.prototype` (own module). Instances already work via
            // codegen / `buffer_dispatch`; these only close the reflection +
            // `DataView.prototype.getInt32.call(dv, …)` cascade.
            super::super::dataview_proto_thunks::install_dataview_proto_methods(proto_obj);
            set_intrinsic_to_string_tag(proto_obj, "DataView");
        }
        "Object" => {
            install_proto_method(
                proto_obj,
                "toString",
                crate::fn_info!(#[realm(Object.prototype.toString)] export crate::object::global_this::array_error::object_prototype_to_string_thunk, 0; with_name("toString"), with_declared(0), with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR)),
                0,
            );
            install_proto_method(
                proto_obj,
                "isPrototypeOf",
                crate::fn_info!(#[realm(Object.prototype.isPrototypeOf)] export crate::object::global_this::array_error::object_prototype_is_prototype_of_thunk, 1; with_name("isPrototypeOf"), with_declared(1), with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR)),
                1,
            );
            install_proto_method(
                proto_obj,
                "hasOwnProperty",
                crate::fn_info!(#[realm(Object.prototype.hasOwnProperty, effects = { coerce(arg(0), ToPrimitive); returns(prim(bool)) })] export crate::object::global_this::array_error::object_prototype_has_own_property_thunk, 1; with_name("hasOwnProperty"), with_declared(1), with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR)),
                1,
            );
            install_proto_method(
                proto_obj,
                "propertyIsEnumerable",
                crate::fn_info!(#[realm(Object.prototype.propertyIsEnumerable)] export crate::object::global_this::array_error::object_prototype_property_is_enumerable_thunk, 1; with_name("propertyIsEnumerable"), with_declared(1), with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR)),
                1,
            );
            install_proto_method(
                proto_obj,
                "toLocaleString",
                crate::fn_info!(#[realm(Object.prototype.toLocaleString)] export crate::object::global_this::array_error::object_prototype_to_locale_string_thunk, 0; with_name("toLocaleString"), with_declared(0), with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR)),
                0,
            );
            install_proto_method(
                proto_obj,
                "valueOf",
                crate::fn_info!(#[realm(Object.prototype.valueOf, effects = { returns(this) })] export crate::object::global_this::array_error::object_prototype_value_of_thunk, 0; with_name("valueOf"), with_declared(0), with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR)),
                0,
            );
            // Annex B §B.2.2: own methods of `%Object.prototype%`, as its
            // static layout lists them.
            install_noop_proto_methods(proto_obj, ANNEX_B_OBJECT_PROTO_METHODS);
            install_object_prototype_dunder_proto(proto_obj);
        }
        "Function" => {
            // `Function.prototype` has own `length` (0) and `name` ("") data
            // properties, each `{ writable: false, enumerable: false,
            // configurable: true }` (ECMA-262 20.2.3). Install them first so
            // `length` precedes `name` in `getOwnPropertyNames` order, matching
            // the built-in-function property order Test262 checks.
            {
                let len_key = crate::string::js_string_from_bytes(b"length".as_ptr(), 6);
                super::super::define_builtin_data_property(
                    proto_obj,
                    len_key,
                    f64::from_bits(JSValue::number(0.0).bits()),
                    "length".to_string(),
                    super::super::PropertyAttrs::new(false, false, true),
                );
                let empty = crate::string::js_string_from_bytes(b"".as_ptr(), 0);
                let name_key = crate::string::js_string_from_bytes(b"name".as_ptr(), 4);
                super::super::define_builtin_data_property(
                    proto_obj,
                    name_key,
                    f64::from_bits(JSValue::string_ptr(empty).bits()),
                    "name".to_string(),
                    super::super::PropertyAttrs::new(false, false, true),
                );
            }
            install_proto_method(
                proto_obj,
                "apply",
                crate::fn_info!(#[realm(Function.prototype.apply)] export crate::object::global_this::array_error::function_prototype_apply_thunk, 2; with_name("apply"), with_declared(2), with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR)),
                2,
            );
            install_proto_method_rest(
                proto_obj,
                "bind",
                crate::fn_info!(#[realm(Function.prototype.bind, effects = { reads(field(this, length), field(this, name)); stores(fresh); returns(bound) })] export native_args crate::object::global_this::array_error::function_prototype_bind_thunk, 1; with_name("bind"), with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR)),
                1,
            );
            // #4101: dedicated toString thunk (source reconstruction + brand
            // check) instead of the shared no-op.
            install_proto_method(
                proto_obj,
                "toString",
                crate::fn_info!(#[realm(Function.prototype.toString)] export crate::object::global_this::array_error::function_prototype_to_string_thunk, 0; with_name("toString"), with_declared(0), with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR)),
                0,
            );
            install_proto_method_rest(
                proto_obj,
                "call",
                crate::fn_info!(#[realm(Function.prototype.call)] export native_args crate::object::global_this::array_error::js_function_prototype_call_body, 1; with_name("call"), with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR)),
                1,
            );
            // `valueOf` and `toLocaleString` are inherited from
            // `%Object.prototype%` (ECMA-262 §20.2.3 lists neither).
            install_function_restricted_accessors(proto_obj);
            install_function_has_instance_symbol(proto_obj);
        }
        "String" => {
            // #4713: generic-`this` char-access methods + `Symbol.iterator`, and
            // every other coercing method (slice/indexOf/split/replace/…) get real
            // reflective thunks (RequireObjectCoercible + ToString) so
            // `String.prototype.slice.call(receiver, …)` works on a boxed/object
            // receiver.
            string_proto_thunks::install_string_proto_methods("String", proto_obj);
            // `toString` and `valueOf` are brand-checking thunks — they
            // must throw TypeError for non-String receivers (ECMA-262 §22.1.3.28
            // `thisStringValue`), unlike the generic coercing methods above.
            install_proto_method(
                proto_obj,
                "toString",
                crate::fn_info!(#[realm(String.prototype.toString, effects = { returns(prim(str)) })] export crate::object::primitive_proto_thunks::string_proto_to_string_thunk, 0; with_name("toString"), with_declared(0), with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR)),
                0,
            );
            install_proto_method(
                proto_obj,
                "valueOf",
                crate::fn_info!(#[realm(String.prototype.valueOf, effects = { returns(prim(str)) })] export crate::object::primitive_proto_thunks::string_proto_value_of_thunk, 0; with_name("valueOf"), with_declared(0), with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR)),
                0,
            );
        }
        "Number" => {
            install_noop_proto_methods(
                proto_obj,
                &[
                    ("toExponential", 1),
                    ("toFixed", 1),
                    ("toPrecision", 1),
                    ("toString", 1),
                ],
            );
            // #4100: `valueOf`/`toLocaleString` brand-check `this` and throw a
            // `TypeError` on an incompatible reflective receiver instead of
            // falling back to `Object.prototype` (`"[object Object]"`).
            install_proto_method(
                proto_obj,
                "valueOf",
                crate::fn_info!(primitive_proto_thunks::number_proto_value_of_thunk, 0; with_name("valueOf"), with_declared(0), with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR)),
                0,
            );
            install_proto_method(
                proto_obj,
                "toLocaleString",
                crate::fn_info!(primitive_proto_thunks::number_proto_to_locale_string_thunk, 1; with_name("toLocaleString"), with_declared(0), with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR)),
                0,
            );
        }
        "Boolean" => {
            // #4100: brand-checking `toString`/`valueOf` (mirror `Number`).
            install_proto_method(
                proto_obj,
                "toString",
                crate::fn_info!(primitive_proto_thunks::boolean_proto_to_string_thunk, 0; with_name("toString"), with_declared(0), with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR)),
                0,
            );
            install_proto_method(
                proto_obj,
                "valueOf",
                crate::fn_info!(primitive_proto_thunks::boolean_proto_value_of_thunk, 0; with_name("valueOf"), with_declared(0), with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR)),
                0,
            );
        }
        "Symbol" => {
            // #4100: reflective `Symbol.prototype.toString.call(sym)` must not resolve to
            // `Object.prototype.toString`, and an incompatible receiver must throw. Install
            // brand-checking thunks that re-dispatch to the canonical symbol logic (`"Symbol(x)"`).
            install_proto_method(
                proto_obj,
                "toString",
                crate::fn_info!(primitive_proto_thunks::symbol_proto_to_string_thunk, 0; with_name("toString"), with_declared(0), with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR)),
                0,
            );
            install_proto_method(
                proto_obj,
                "valueOf",
                crate::fn_info!(primitive_proto_thunks::symbol_proto_value_of_thunk, 0; with_name("valueOf"), with_declared(0), with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR)),
                0,
            );
        }
        "BigInt" => {
            // #4100: mirror `Symbol` — brand-checking `toString`(radix)/`valueOf`
            // re-dispatched to the canonical BigInt logic (`(5n).toString(2)`
            // → `"101"`).
            let to_string = install_proto_method(
                proto_obj,
                "toString",
                crate::fn_info!(primitive_proto_thunks::bigint_proto_to_string_thunk, 1; with_name("toString"), with_declared(1), with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR)),
                1,
            );
            super::super::native_module::set_builtin_closure_length(
                crate::value::js_nanbox_get_pointer(to_string) as usize,
                0,
            );
            install_proto_method(
                proto_obj,
                "valueOf",
                crate::fn_info!(primitive_proto_thunks::bigint_proto_value_of_thunk, 0; with_name("valueOf"), with_declared(0), with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR)),
                0,
            );
        }
        "Date" => {
            install_noop_proto_methods(
                proto_obj,
                &[
                    ("getDate", 0),
                    ("getDay", 0),
                    ("getFullYear", 0),
                    ("getHours", 0),
                    ("getMilliseconds", 0),
                    ("getMinutes", 0),
                    ("getMonth", 0),
                    ("getSeconds", 0),
                    ("getTime", 0),
                    ("getTimezoneOffset", 0),
                    ("getUTCDate", 0),
                    ("getUTCDay", 0),
                    ("getUTCFullYear", 0),
                    ("getUTCHours", 0),
                    ("getUTCMilliseconds", 0),
                    ("getUTCMinutes", 0),
                    ("getUTCMonth", 0),
                    ("getUTCSeconds", 0),
                    ("getYear", 0),
                    ("setDate", 1),
                    ("setFullYear", 3),
                    ("setHours", 4),
                    ("setMilliseconds", 1),
                    ("setMinutes", 3),
                    ("setMonth", 2),
                    ("setSeconds", 2),
                    ("setTime", 1),
                    ("setUTCDate", 1),
                    ("setUTCFullYear", 3),
                    ("setUTCHours", 4),
                    ("setUTCMilliseconds", 1),
                    ("setUTCMinutes", 3),
                    ("setUTCMonth", 2),
                    ("setUTCSeconds", 2),
                    ("setYear", 1),
                    ("toDateString", realm_noop_todatestring_0_metadata!(length)),
                    ("toISOString", 0),
                    ("toJSON", 1),
                    ("toLocaleDateString", 0),
                    ("toLocaleString", realm_noop_tolocalestring_0_metadata!(length)),
                    ("toLocaleTimeString", 0),
                    ("toTimeString", realm_noop_totimestring_0_metadata!(length)),
                    ("toUTCString", 0),
                    ("valueOf", 0),
                ],
            );
            // Overwrite the no-op getter entries with brand-checking thunks so
            // `Date.prototype.getX.call(this)` performs `thisTimeValue(this)`
            // (TypeError on a non-Date receiver) and dispatches correctly.
            // MUST run after the no-op list above, which installs a generic
            // `valueOf` placeholder.
            date_proto_thunks::install_date_proto_getters(proto_obj);
            // Same treatment for the mutating setters: `Date.prototype.setX`
            // brand-checks `this`, reads `[[DateValue]]` before coercing args,
            // then mutates the cell. Also after the no-op list above.
            date_proto_thunks::install_date_proto_setters(proto_obj);
            // Overwrite the no-op toLocaleString with a real Intl-aware thunk
            // that forwards locale/options to temporal_locale_string.
            date_proto_thunks::install_date_proto_to_locale_string(proto_obj);
            install_proto_method(
                proto_obj,
                "toString",
                crate::fn_info!(#[realm(Date.prototype.toString)] export crate::object::global_this::array_error::date_prototype_to_string_thunk, 0; with_name("toString"), with_declared(0), with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR)),
                0,
            );
            // `Date.prototype[Symbol.toPrimitive]` — a generic `OrdinaryToPrimitive`
            // dispatcher (non-enumerable own method, `.name` "[Symbol.toPrimitive]",
            // `.length` 1). test262 `built-ins/Date/prototype/Symbol.toPrimitive/*`.
            date_proto_thunks::install_date_proto_to_primitive(proto_obj);
        }
        "RegExp" => {
            // The regex installer owns the accessors and real methods,
            // including the symbol methods; this always-live builder must
            // not retain their function tables without that install.
            crate::regex::hooked::install_proto(proto_obj);
            // `compile` is installed as a real brand-checking thunk by
            // `install_regex_proto_methods` when `regex-engine` is on; without an
            // engine it falls back to the Annex-B no-op here.
            #[cfg(not(feature = "regex-engine"))]
            install_noop_proto_methods(proto_obj, &[("compile", 2)]);
        }
        "URLPattern" | "URLSearchParams" => {
            super::web_hooks::proto_methods(
                super::web_hooks::WebGroup::Url,
                builtin_name,
                proto_obj,
            );
        }
        // #10759/#12697: `%URLSearchParams.prototype%` holds the real method
        // surface and the `size` accessor (WebIDL; arities as node v26).
        // Every native params object is born on
        // `runtime_layouts::URL_SEARCH_PARAMS`, whose prototype family names
        // this prototype (sealed below by its declaration's serial), so a
        // read of `p.size` or `p.append` is an ordinary inherited read, and a
        // method read as a value (`URLSearchParams.prototype.has.call(t, k)`,
        // node-fetch's `Headers extends URLSearchParams` Proxy) is a real
        // function. Each member dispatches on its `this`, the native shape or
        // a subclass instance's backing, and throws on any other receiver.
        // `install_web_builtin_to_string_tag` keeps
        // `Object.getOwnPropertyDescriptor(URLSearchParams.prototype,
        // Symbol.toStringTag)` reflecting a real descriptor.
        "Promise" => {
            install_proto_method(
                proto_obj,
                "catch",
                crate::fn_info!(#[realm(Promise.prototype.catch)] export crate::promise::then::promise_prototype_catch_thunk, 1; with_name("catch"), with_declared(1), with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR)),
                1,
            );
            install_proto_method(
                proto_obj,
                "finally",
                crate::fn_info!(#[realm(Promise.prototype.finally)] export crate::promise::then::promise_prototype_finally_thunk, 1; with_name("finally"), with_declared(1), with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR)),
                1,
            );
            install_proto_method(
                proto_obj,
                "then",
                crate::fn_info!(#[realm(Promise.prototype.then)] export crate::promise::then::promise_prototype_then_thunk, 2; with_name("then"), with_declared(2), with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR)),
                2,
            );
            set_intrinsic_to_string_tag(proto_obj, "Promise");
        }
        // #340/#341: these carried `install_noop_proto_methods` placeholders —
        // the prototype looked right to reflection while the real work went
        // through the handle-dispatch table. Instances are ordinary objects
        // now, so the prototype carries the real implementations and an
        // ordinary property lookup finds them.
        "TextEncoder" => {
            super::web_hooks::proto_methods(
                super::web_hooks::WebGroup::Text,
                builtin_name,
                proto_obj,
            );
        }
        "TextDecoder" => {
            super::web_hooks::proto_methods(
                super::web_hooks::WebGroup::Text,
                builtin_name,
                proto_obj,
            );
        }
        "Headers" => {
            super::web_hooks::proto_methods(
                super::web_hooks::WebGroup::Webfetch,
                builtin_name,
                proto_obj,
            );
        }
        "Request" | "Response" => {
            super::web_hooks::proto_methods(
                super::web_hooks::WebGroup::Webfetch,
                builtin_name,
                proto_obj,
            );
        }
        "Blob" | "File" => {
            super::web_hooks::proto_methods(
                super::web_hooks::WebGroup::Webfetch,
                builtin_name,
                proto_obj,
            );
        }
        "FormData" => {
            super::web_hooks::proto_methods(
                super::web_hooks::WebGroup::Webfetch,
                builtin_name,
                proto_obj,
            );
        }
        "WebSocket" => {
            super::web_hooks::proto_methods(
                super::web_hooks::WebGroup::Websocket,
                builtin_name,
                proto_obj,
            );
        }
        "Crypto" => {
            super::web_hooks::proto_methods(
                super::web_hooks::WebGroup::Webcrypto,
                builtin_name,
                proto_obj,
            );
        }
        "CryptoKey" => {
            super::web_hooks::proto_methods(
                super::web_hooks::WebGroup::Webcrypto,
                builtin_name,
                proto_obj,
            );
        }
        "SubtleCrypto" => {
            super::web_hooks::proto_methods(
                super::web_hooks::WebGroup::Webcrypto,
                builtin_name,
                proto_obj,
            );
        }
        "Error" | "TypeError" | "RangeError" | "SyntaxError" | "ReferenceError"
        | "AggregateError" | "EvalError" | "URIError" => {
            // ECMA-262 20.5.3: `toString` is an own member of `Error.prototype`
            // only; the NativeError prototypes inherit it (and every
            // `Object.prototype` member) through their [[Prototype]] chain.
            if builtin_name == "Error" {
                let to_string = crate::fn_info!(#[realm(Error.prototype.toString, effects = { reads(field(this, name), field(this, message)); coerce(field(this, name), ToPrimitive); coerce(field(this, message), ToPrimitive); returns(prim(str)) })] export crate::object::global_this::array_error::error_prototype_to_string_thunk, 0; with_declared(0), with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR));
                // R-DECL-FILL: on its declared layout `name` and `message`
                // fill here too, before its chain node is established.
                // SAFETY: a live prototype.
                if let Some(f) = unsafe { crate::object::runtime_layouts::decl_fill_of(proto_obj) } {
                    use crate::object::runtime_layouts::error_proto_pos as xp;
                    crate::object::decl_fill_members::method(f, xp::TO_STRING, "toString", to_string, 0);
                    crate::object::decl_fill_members::string(f, xp::NAME, "Error");
                    crate::object::decl_fill_members::string(f, xp::MESSAGE, "");
                } else {
                    install_proto_method(proto_obj, "toString", to_string, 0);
                }
            }
        }
        // Typed-array constructors: keep the reified per-kind prototype
        // method set (#2142) on each per-kind `.prototype` so direct
        // reads like `Int8Array.prototype.at` continue to return a
        // function. The accessor descriptors
        // (`length`/`byteLength`/`byteOffset`/`buffer`) are installed
        // *only* on the shared `%TypedArray%.prototype` (#2145, in
        // `ensure_typed_array_intrinsic`) — reached via
        // `Object.getPrototypeOf(Int8Array.prototype) ===
        // %TypedArray%.prototype`, so they belong on the parent (matches Node's
        // `getOwnPropertyDescriptor(Int8Array.prototype, "length")` =
        // `undefined`).
        "Int8Array" | "Uint8Array" | "Uint8ClampedArray" | "Int16Array" | "Uint16Array"
        | "Int32Array" | "Uint32Array" | "Float16Array" | "Float32Array" | "Float64Array"
        | "BigInt64Array" | "BigUint64Array" => {
            // Per spec the per-kind prototype is nearly empty: every method,
            // accessor, `Symbol.iterator`, `Symbol.toStringTag`, `toString`,
            // and `toLocaleString` lives on the shared `%TypedArray%.prototype`
            // (this proto's `[[Prototype]]`) and is *inherited*, not own — so
            // `Int8Array.prototype.hasOwnProperty("map") === false` and
            // `Int8Array.prototype.map === %TypedArray%.prototype.map`
            // (test262 `prototype/*/inherited.js`). The only own properties are
            // `constructor` (set in the constructor-setup path) and
            // `BYTES_PER_ELEMENT`. The static-prototype link to the intrinsic
            // is wired alongside the `OBJ_FLAG_TYPED_ARRAY_PROTO` flag so the
            // generic property-get chain walk resolves the inherited methods.
        }
        // #10555 + #10808: these Web API types need BOTH kinds of own
        // prototype property, and the two installs are complementary, not
        // alternatives. WebIDL reifies an interface's *attributes* as
        // accessor properties and its *operations* as data properties whose
        // value is a function, and Node carries both on the same prototype
        // object at once (`Object.keys(URL.prototype)` interleaves
        // `toString`, the twelve component accessors, and `toJSON`). The
        // `Symbol.toStringTag` data property from #10555 is a third,
        // independent own property -- see
        // `install_web_builtin_to_string_tag`'s doc comment.
        //
        // The operations have to be REAL values, not type-directed static
        // dispatch: static dispatch only ever covers `url.toString()` in call
        // position, while `Object.keys(URL.prototype)`, `'toString' in url`,
        // `const { abort } = controller`, `URL.prototype.toString.call(x)` and
        // `for...in` all read the property. That is the #10310 defect class,
        // and #10759 already had to convert `URLSearchParams` for it.
        //
        // Every call below allocates (a closure, its name string, the key
        // string), so `proto_obj` can move underneath us: re-read the
        // prototype from the rooted handle before each one rather than
        // reusing the incoming raw pointer.
        "URL" => {
            let scope = crate::gc::RuntimeHandleScope::new();
            let proto_h = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(proto_obj as i64));
            let proto = || {
                crate::value::js_nanbox_get_pointer(proto_h.get_nanbox_f64()) as *mut ObjectHeader
            };
            unsafe { install_web_builtin_to_string_tag(proto(), "URL") };
            // Record %URL.prototype% for the native constructor (#11585): it
            // must not re-read `globalThis.URL`, which user code can replace.
            crate::object::URL_INTRINSIC_PROTO_PTR
                .store(proto() as i64, std::sync::atomic::Ordering::Release);
            // Install order is Node's own key order: `toString`, then the
            // WebIDL component accessors, then `toJSON`.
            install_proto_method(
                proto(),
                "toString",
                crate::fn_info!(#[realm(realm_decl! { URL.prototype.toJSON; URL.prototype.toString; })] export crate::object::global_this::proto_methods::url_prototype_href_thunk, 0; with_name("toString"), with_declared(0), with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR)),
                0,
            );
            web_method_enumerable(proto(), "toString");
            // Installed with the other `global-url` member tables: the compiler
            // enables them for any program that names `URL`, so a program that
            // cannot reach this prototype links none of the accessors.
            super::web_hooks::url_prototype_accessors(proto());
            install_proto_method(
                proto(),
                "toJSON",
                crate::fn_info!(url_prototype_href_thunk, 0; with_name("toJSON"), with_declared(0), with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR)),
                0,
            );
            web_method_enumerable(proto(), "toJSON");
        }
        // Node's getters, installed only for a program that reaches navigator.
        "Navigator" => crate::navigator::populate_prototype(proto_obj),
        // External families (members from their provider), then the fixed tag.
        "ReadableStream"
        | "ReadableStreamDefaultController"
        | "ReadableStreamDefaultReader"
        | "ReadableByteStreamController"
        | "ReadableStreamBYOBReader"
        | "ReadableStreamBYOBRequest"
        | "WritableStream"
        | "WritableStreamDefaultController"
        | "WritableStreamDefaultWriter"
        | "TransformStream"
        | "TransformStreamDefaultController" => {
            unsafe { install_web_builtin_to_string_tag(proto_obj, builtin_name) };
        }
        "AbortController" | "AbortSignal" | "EventTarget" | "Event" | "CustomEvent"
        | "DOMException" | "MessageEvent" | "CloseEvent" | "ErrorEvent" => {
            let _gc = crate::gc::GcSuppressScope::new();
            crate::event_target_hook_slots::install_web_event_proto_methods(
                builtin_name,
                proto_obj,
            );
            unsafe {
                install_web_builtin_to_string_tag(proto_obj, builtin_name);
            }
        }
        _ => {}
    }
}

pub(crate) fn install_error_prototype_data_properties(
    builtin_name: &str,
    proto_obj: *mut ObjectHeader,
) {
    let name = match builtin_name {
        "Error" | "TypeError" | "RangeError" | "SyntaxError" | "ReferenceError"
        | "AggregateError" | "EvalError" | "URIError" | "SuppressedError" => builtin_name,
        _ => return,
    };
    // A declared layout (Error's) filled `name` and `message` at population.
    if proto_obj.is_null()
        || unsafe { crate::object::runtime_layouts::on_declared_prototype_layout(proto_obj) }
    {
        return;
    }

    let name_key = crate::string::js_string_from_bytes(b"name".as_ptr(), 4);
    let name_value =
        crate::string::js_string_from_bytes(name.as_bytes().as_ptr(), name.len() as u32);
    super::super::define_builtin_data_property(
        proto_obj,
        name_key,
        crate::value::js_nanbox_string(name_value as i64),
        "name".to_string(),
        super::super::PropertyAttrs::new(true, false, true),
    );

    let message_key = crate::string::js_string_from_bytes(b"message".as_ptr(), 7);
    let message_value = crate::string::js_string_from_bytes(b"".as_ptr(), 0);
    super::super::define_builtin_data_property(
        proto_obj,
        message_key,
        crate::value::js_nanbox_string(message_value as i64),
        "message".to_string(),
        super::super::PropertyAttrs::new(true, false, true),
    );
}

fn install_webcrypto_proto_method(
    proto_obj: *mut ObjectHeader,
    method_name: &str,
    info: *const crate::closure::JsFunctionInfo,
    arity: u32,
) {
    install_proto_method(proto_obj, method_name, info, arity);
    super::super::set_builtin_property_attrs(
        proto_obj as usize,
        method_name.to_string(),
        super::super::PropertyAttrs::new(true, true, true),
    );
}

fn install_webcrypto_proto_method_rest_with_length(
    proto_obj: *mut ObjectHeader,
    method_name: &str,
    info: *const crate::closure::JsFunctionInfo,
    length: u32,
) {
    install_proto_method_rest_with_length(proto_obj, method_name, info, length);
    super::super::set_builtin_property_attrs(
        proto_obj as usize,
        method_name.to_string(),
        super::super::PropertyAttrs::new(true, true, true),
    );
}

fn install_webcrypto_proto_getter(
    proto_obj: *mut ObjectHeader,
    name: &str,
    info: *const crate::closure::JsFunctionInfo,
) {
    if proto_obj.is_null() {
        return;
    }
    let closure = crate::closure::js_closure_alloc(info, 0);
    let value = if closure.is_null() {
        f64::from_bits(crate::value::TAG_UNDEFINED)
    } else {
        super::super::native_module::set_bound_native_closure_name(closure, &format!("get {name}"));
        crate::value::js_nanbox_pointer(closure as i64)
    };
    let key = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
    js_object_set_field_by_name(proto_obj, key, f64::from_bits(crate::value::TAG_UNDEFINED));
    super::super::set_builtin_accessor_descriptor(
        proto_obj as usize,
        name.to_string(),
        super::super::AccessorDescriptor {
            get: value.to_bits(),
            set: 0,
        },
        super::super::PropertyAttrs::new(true, true, true),
    );
}

/// `proto[Symbol.for(registry_key)]` as a builtin method named
/// `[registry_key]`, with a method's descriptor (`{ writable, configurable }`).
fn install_registered_symbol_method(
    proto_obj: *mut ObjectHeader,
    registry_key: &str,
    info: *const crate::closure::JsFunctionInfo,
    arity: u32,
) {
    if proto_obj.is_null() {
        return;
    }
    let key = crate::string::js_string_from_bytes(registry_key.as_ptr(), registry_key.len() as u32);
    let symbol =
        unsafe { crate::symbol::js_symbol_for(crate::value::js_nanbox_string(key as i64)) };
    let name = format!("[{registry_key}]");
    let closure = super::install_static::create_builtin_method(&name, info, arity);
    if closure.is_null() {
        return;
    }
    unsafe {
        crate::symbol::js_object_set_symbol_property(
            crate::value::js_nanbox_pointer(proto_obj as i64),
            symbol,
            crate::value::js_nanbox_pointer(closure as i64),
        );
    }
    crate::symbol::set_symbol_property_attrs(
        proto_obj as usize,
        (symbol.to_bits() & crate::value::POINTER_MASK) as usize,
        crate::object::PropertyAttrs::new(true, false, true),
    );
}

/// The `global-url` prototype member tables, installed by `web_hooks`.
pub(super) fn web_url_proto_methods(builtin_name: &str, proto_obj: *mut ObjectHeader) {
    match builtin_name {
        "URLSearchParams" => {
            use crate::closure::{FN_BUILTIN, FN_NON_CONSTRUCTOR};

            // Node's own-key order and descriptors: `size`, then the WebIDL
            // operations in interface order, all enumerable; then the
            // symbols, `util.inspect.custom`, `Symbol.toStringTag`,
            // `Symbol.iterator`.
            install_web_getter_accessor(
                proto_obj,
                "size",
                crate::fn_info!(#[realm("URLSearchParams.prototype.size.<get>", effects = { returns(prim(num)) })] export crate::url::search_params::usp_proto_size_getter, 0; with_name("get size"), with_declared(0)),
            );
            let mut entries = f64::from_bits(crate::value::TAG_UNDEFINED);
            for (name, info, arity) in [
                (
                    "append",
                    crate::fn_info!(#[realm(URLSearchParams.prototype.append)] export crate::url::search_params::usp_proto_append, 2; with_declared(2), with_flags(FN_BUILTIN | FN_NON_CONSTRUCTOR)),
                    2,
                ),
                (
                    "delete",
                    crate::fn_info!(#[realm(URLSearchParams.prototype.delete, spec = {length = 1}, emit = metadata(realm_urlsearchparams_prototype_delete_metadata))] export crate::url::search_params::usp_proto_delete, 2; with_declared(2), with_flags(FN_BUILTIN | FN_NON_CONSTRUCTOR)),
                    realm_urlsearchparams_prototype_delete_metadata!(length),
                ),
                (
                    "get",
                    crate::fn_info!(#[realm(URLSearchParams.prototype.get)] export crate::url::search_params::usp_proto_get, 1; with_declared(1), with_flags(FN_BUILTIN | FN_NON_CONSTRUCTOR)),
                    1,
                ),
                (
                    "getAll",
                    crate::fn_info!(#[realm(URLSearchParams.prototype.getAll)] export crate::url::search_params::usp_proto_get_all, 1; with_declared(1), with_flags(FN_BUILTIN | FN_NON_CONSTRUCTOR)),
                    1,
                ),
                (
                    "has",
                    crate::fn_info!(#[realm(URLSearchParams.prototype.has, spec = {length = 1}, emit = metadata(realm_urlsearchparams_prototype_has_metadata))] export crate::url::search_params::usp_proto_has, 2; with_declared(2), with_flags(FN_BUILTIN | FN_NON_CONSTRUCTOR)),
                    realm_urlsearchparams_prototype_has_metadata!(length),
                ),
                (
                    "set",
                    crate::fn_info!(#[realm(URLSearchParams.prototype.set)] export crate::url::search_params::usp_proto_set, 2; with_declared(2), with_flags(FN_BUILTIN | FN_NON_CONSTRUCTOR)),
                    2,
                ),
                (
                    "sort",
                    crate::fn_info!(#[realm(URLSearchParams.prototype.sort)] export crate::url::search_params::usp_proto_sort, 0; with_declared(0), with_flags(FN_BUILTIN | FN_NON_CONSTRUCTOR)),
                    0,
                ),
                (
                    "entries",
                    crate::fn_info!(#[realm(URLSearchParams.prototype.entries)] export crate::url::search_params::usp_proto_entries, 0; with_declared(0), with_flags(FN_BUILTIN | FN_NON_CONSTRUCTOR)),
                    0,
                ),
                (
                    "forEach",
                    crate::fn_info!(#[realm(URLSearchParams.prototype.forEach, spec = {length = 1}, emit = metadata(realm_urlsearchparams_prototype_foreach_metadata))] export crate::url::search_params::usp_proto_for_each, 2; with_declared(2), with_flags(FN_BUILTIN | FN_NON_CONSTRUCTOR)),
                    realm_urlsearchparams_prototype_foreach_metadata!(length),
                ),
                (
                    "keys",
                    crate::fn_info!(#[realm(URLSearchParams.prototype.keys)] export crate::url::search_params::usp_proto_keys, 0; with_declared(0), with_flags(FN_BUILTIN | FN_NON_CONSTRUCTOR)),
                    0,
                ),
                (
                    "values",
                    crate::fn_info!(#[realm(URLSearchParams.prototype.values)] export crate::url::search_params::usp_proto_values, 0; with_declared(0), with_flags(FN_BUILTIN | FN_NON_CONSTRUCTOR)),
                    0,
                ),
                (
                    "toString",
                    crate::fn_info!(#[realm(URLSearchParams.prototype.toString)] export crate::url::search_params::usp_proto_to_string, 0; with_declared(0), with_flags(FN_BUILTIN | FN_NON_CONSTRUCTOR)),
                    0,
                ),
            ] {
                let value = install_proto_method(proto_obj, name, info, arity);
                make_proto_member_enumerable(proto_obj, name);
                if name == "entries" {
                    entries = value;
                }
            }
            install_registered_symbol_method(
                proto_obj,
                "nodejs.util.inspect.custom",
                crate::fn_info!(#[realm("URLSearchParams.prototype[\"@runtime:nodejs.util.inspect.custom\"]")] export crate::url::search_params::usp_proto_inspect_custom, 2; with_name("[nodejs.util.inspect.custom]"), with_declared(2), with_flags(FN_BUILTIN | FN_NON_CONSTRUCTOR)),
                2,
            );
            unsafe { install_web_builtin_to_string_tag(proto_obj, "URLSearchParams") };
            // WHATWG: `@@iterator` is the same function as `entries`.
            install_builtin_iterator_symbol(proto_obj, entries);
        }
        "URLPattern" => {
            install_proto_method_rest(
                proto_obj,
                "exec",
                crate::fn_info!(#[realm(URLPattern.prototype.exec)] export crate::object::global_this::install_static::url_pattern_exec_thunk, 2; with_name("exec"), with_rest(1), with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR)),
                1,
            );
            install_proto_method_rest(
                proto_obj,
                "test",
                crate::fn_info!(#[realm(URLPattern.prototype.test)] export crate::object::global_this::install_static::url_pattern_test_thunk, 2; with_name("test"), with_rest(1), with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR)),
                1,
            );
            for name in [
                "hasRegExpGroups",
                "hash",
                "hostname",
                "password",
                "pathname",
                "port",
                "protocol",
                "search",
                "username",
            ] {
                let key = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
                super::super::define_builtin_data_property(
                    proto_obj,
                    key,
                    f64::from_bits(crate::value::TAG_UNDEFINED),
                    name.to_string(),
                    super::super::PropertyAttrs::new(false, false, true),
                );
            }
            unsafe { install_web_builtin_to_string_tag(proto_obj, "URLPattern") };
        }
        _ => {}
    }
}

/// The `global-text` prototype member tables, installed by `web_hooks`.
pub(super) fn web_text_proto_methods(builtin_name: &str, proto_obj: *mut ObjectHeader) {
    match builtin_name {
        "TextEncoder" => {
            install_proto_method(
                proto_obj,
                "encode",
                crate::fn_info!(#[realm(TextEncoder.prototype.encode)] export crate::text::text_encoder_encode_thunk, 1; with_name("encode"), with_declared(1), with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR)),
                1,
            );
            install_proto_method(
                proto_obj,
                "encodeInto",
                crate::fn_info!(#[realm(TextEncoder.prototype.encodeInto)] export crate::text::text_encoder_encode_into_thunk, 2; with_name("encodeInto"), with_declared(2), with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR)),
                2,
            );
            install_web_getter_accessor(
                proto_obj,
                "encoding",
                crate::fn_info!(#[realm("TextEncoder.prototype.encoding.<get>", effects = { returns(prim(str)) })] export crate::text::text_encoder_encoding_getter, 0; with_name("get encoding"), with_declared(0)),
            );
            for name in ["encode", "encodeInto"] {
                make_proto_member_enumerable(proto_obj, name);
            }
            unsafe { install_web_builtin_to_string_tag(proto_obj, "TextEncoder") };
        }
        "TextDecoder" => {
            use crate::object::runtime_layouts::text_decoder_proto_pos as tp;
            // R-DECL-FILL: on its declared layout the prototype is filled, not
            // defined. SAFETY: a live prototype.
            let fill = unsafe { crate::object::runtime_layouts::decl_fill_of(proto_obj) };
            let getter =
                |pos: u32, name: &str, info: *const crate::closure::JsFunctionInfo| match fill {
                    Some(f) => crate::object::decl_fill_members::getter(
                        f,
                        pos,
                        name,
                        info,
                        crate::object::decl_fill_members::Getter::Web,
                    ),
                    None => install_web_getter_accessor(proto_obj, name, info),
                };
            let decode = crate::fn_info!(#[realm(TextDecoder.prototype.decode)] export crate::text::text_decoder_decode_thunk, 2; with_name("decode"), with_declared(1), with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR));
            match fill {
                Some(f) => {
                    crate::object::decl_fill_members::method(f, tp::DECODE, "decode", decode, 1);
                }
                None => {
                    install_proto_method(proto_obj, "decode", decode, 1);
                    make_proto_member_enumerable(proto_obj, "decode");
                }
            }
            getter(tp::ENCODING, "encoding", crate::fn_info!(#[realm("TextDecoder.prototype.encoding.<get>", effects = { returns(prim(str)) })] export crate::text::text_decoder_encoding_getter, 0; with_name("get encoding"), with_declared(0)));
            getter(tp::FATAL, "fatal", crate::fn_info!(#[realm("TextDecoder.prototype.fatal.<get>", effects = { returns(prim(bool)) })] export crate::text::text_decoder_fatal_getter, 0; with_name("get fatal"), with_declared(0)));
            getter(tp::IGNORE_BOM, "ignoreBOM", crate::fn_info!(#[realm("TextDecoder.prototype.ignoreBOM.<get>", effects = { returns(prim(bool)) })] export crate::text::text_decoder_ignore_bom_getter, 0; with_name("get ignoreBOM"), with_declared(0)));
            unsafe { install_web_builtin_to_string_tag(proto_obj, "TextDecoder") };
        }
        _ => {}
    }
}

/// The `global-webfetch` prototype member tables, installed by `web_hooks`.
pub(super) fn web_webfetch_proto_methods(builtin_name: &str, proto_obj: *mut ObjectHeader) {
    match builtin_name {
        "Headers" => {
            // The members are perry-stdlib's (`fetch/headers.rs`): real
            // functions over the Headers object's own list.
            crate::object::global_fetch::install_headers_prototype_members(proto_obj);
            unsafe { install_web_builtin_to_string_tag(proto_obj, "Headers") };
        }
        "Request" | "Response" => {
            // Web Fetch accessors must be visible as accessor descriptors on
            // the intrinsic prototype, not just as compiler-known handle
            // fields. Libraries such as srvx copy `Response.prototype`
            // descriptors onto lightweight response wrappers and provide their
            // own getter body. If these names are absent from reflection, the
            // wrapper's inherited `.body`/`.headers` reads become undefined and
            // streamed SSR responses are dropped before the underlying stream
            // is ever pulled.
            let accessors: &[&str] = if builtin_name == "Response" {
                &[
                    "type",
                    "url",
                    "redirected",
                    "status",
                    "ok",
                    "statusText",
                    "headers",
                    "body",
                    "bodyUsed",
                ]
            } else {
                &[
                    "body",
                    "bodyUsed",
                    "cache",
                    "credentials",
                    "destination",
                    "duplex",
                    "headers",
                    "integrity",
                    "keepalive",
                    "method",
                    "mode",
                    "redirect",
                    "referrer",
                    "referrerPolicy",
                    "signal",
                    "url",
                ]
            };
            unsafe {
                for name in accessors {
                    install_fetch_prototype_getter(proto_obj, name);
                }
            }
            install_noop_proto_methods(
                proto_obj,
                &[
                    ("clone", realm_noop_clone_0_metadata!(length)),
                    ("blob", realm_noop_blob_0_metadata!(length)),
                    ("arrayBuffer", realm_noop_arraybuffer_0_metadata!(length)),
                    ("text", realm_noop_text_0_metadata!(length)),
                    ("json", realm_noop_json_0_metadata!(length)),
                    ("formData", realm_noop_formdata_0_metadata!(length)),
                    ("bytes", realm_noop_bytes_0_metadata!(length)),
                ],
            );
            if builtin_name == "Response" {
                install_noop_proto_methods(
                    proto_obj,
                    &[("textStream", realm_noop_textstream_0_metadata!(length))],
                );
            }
            unsafe { install_web_builtin_to_string_tag(proto_obj, builtin_name) };
        }
        "Blob" | "File" => {
            install_noop_proto_methods(
                proto_obj,
                &[
                    ("arrayBuffer", realm_noop_arraybuffer_0_metadata!(length)),
                    ("bytes", realm_noop_bytes_0_metadata!(length)),
                    ("slice", realm_noop_slice_0_metadata!(length)),
                    ("stream", realm_noop_stream_0_metadata!(length)),
                    ("text", realm_noop_text_0_metadata!(length)),
                ],
            );
            // A File inherits `size`/`type` from Blob.prototype. These getters
            // are how an instance whose native handle sits in its backing
            // (a subclass, or a custom new.target) reaches that state.
            let accessors: &[&str] = if builtin_name == "Blob" {
                &["type", "size"]
            } else {
                &["name", "lastModified"]
            };
            unsafe {
                for name in accessors {
                    install_fetch_prototype_getter(proto_obj, name);
                }
            }
            unsafe { install_web_builtin_to_string_tag(proto_obj, builtin_name) };
        }
        "FormData" => {
            install_noop_proto_methods(
                proto_obj,
                &[
                    ("append", realm_noop_append_2_metadata!(length)),
                    ("delete", 1),
                    ("entries", realm_noop_entries_0_metadata!(length)),
                    ("forEach", 1),
                    ("get", 1),
                    ("getAll", 1),
                    ("has", 1),
                    ("keys", realm_noop_keys_0_metadata!(length)),
                    ("set", realm_noop_set_2_metadata!(length)),
                    ("values", realm_noop_values_0_metadata!(length)),
                ],
            );
            if let Some(entries) = unsafe {
                crate::object::own_property_get_by_bytes(
                    proto_obj,
                    b"entries",
                    crate::value::js_nanbox_pointer(proto_obj as i64),
                )
            } {
                install_builtin_iterator_symbol(proto_obj, f64::from_bits(entries.bits()));
            }
            unsafe { install_web_builtin_to_string_tag(proto_obj, "FormData") };
        }
        _ => {}
    }
}

/// The `global-websocket` prototype member tables, installed by `web_hooks`.
pub(super) fn web_websocket_proto_methods(builtin_name: &str, proto_obj: *mut ObjectHeader) {
    match builtin_name {
        "WebSocket" => {
            websocket_global::install_proto_methods(proto_obj);
        }
        _ => {}
    }
}

/// The `global-webcrypto` prototype member tables, installed by `web_hooks`.
pub(super) fn web_webcrypto_proto_methods(builtin_name: &str, proto_obj: *mut ObjectHeader) {
    match builtin_name {
        "Crypto" => {
            install_webcrypto_proto_getter(
                proto_obj,
                "subtle",
                crate::fn_info!(#[realm("Crypto.prototype.subtle.<get>", effects = { returns(namespace("node:crypto.subtle")) })] export crate::object::global_this::ctor_thunks::webcrypto_subtle_getter_thunk, 0; with_name("get subtle"), with_declared(0), with_flags(crate::closure::FN_NON_CONSTRUCTOR)),
            );
            install_webcrypto_proto_method(
                proto_obj,
                "getRandomValues",
                crate::fn_info!(#[realm(Crypto.prototype.getRandomValues)] export crate::object::global_this::ctor_thunks::webcrypto_get_random_values_thunk, 1; with_declared(1), with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR)),
                1,
            );
            install_webcrypto_proto_method(
                proto_obj,
                "randomUUID",
                crate::fn_info!(#[realm(Crypto.prototype.randomUUID)] export crate::object::global_this::ctor_thunks::webcrypto_random_uuid_thunk, 0; with_declared(0), with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR)),
                0,
            );
        }
        "CryptoKey" => {
            for (name, func_ptr) in [
                (
                    "algorithm",
                    crate::fn_info!(#[realm("CryptoKey.prototype.algorithm.<get>", effects = { returns(fresh(Object.prototype, fields = {name: prim(str), hash: fresh(Object.prototype, fields = {name: prim(str)}) | prim(undefined), length: prim(num) | prim(undefined), namedCurve: prim(str) | prim(undefined)})) })] export crate::object::global_this::ctor_thunks::cryptokey_algorithm_getter_thunk, 0; with_name("get algorithm"), with_declared(0), with_flags(crate::closure::FN_NON_CONSTRUCTOR)),
                ),
                (
                    "extractable",
                    crate::fn_info!(#[realm("CryptoKey.prototype.extractable.<get>", effects = { returns(prim(bool)) })] export crate::object::global_this::ctor_thunks::cryptokey_extractable_getter_thunk, 0; with_name("get extractable"), with_declared(0), with_flags(crate::closure::FN_NON_CONSTRUCTOR)),
                ),
                (
                    "type",
                    crate::fn_info!(#[realm("CryptoKey.prototype.type.<get>", effects = { returns(prim(str)) })] export crate::object::global_this::ctor_thunks::cryptokey_type_getter_thunk, 0; with_name("get type"), with_declared(0), with_flags(crate::closure::FN_NON_CONSTRUCTOR)),
                ),
                (
                    "usages",
                    crate::fn_info!(#[realm("CryptoKey.prototype.usages.<get>", effects = { returns(fresh(Array.prototype, elems = [prim(str)])) })] export crate::object::global_this::ctor_thunks::cryptokey_usages_getter_thunk, 0; with_name("get usages"), with_declared(0), with_flags(crate::closure::FN_NON_CONSTRUCTOR)),
                ),
            ] {
                install_webcrypto_proto_getter(proto_obj, name, func_ptr);
            }
        }
        "SubtleCrypto" => {
            for (name, func_ptr, length) in [
                (
                    "encrypt",
                    crate::fn_info!(#[realm(SubtleCrypto.prototype.encrypt, spec = {length = 3}, emit = metadata(realm_subtlecrypto_prototype_encrypt_metadata))] export crate::object::global_this::install_static::subtle_crypto_encrypt_thunk, 1; with_rest(0), with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR)),
                    realm_subtlecrypto_prototype_encrypt_metadata!(length),
                ),
                (
                    "decrypt",
                    crate::fn_info!(#[realm(SubtleCrypto.prototype.decrypt, spec = {length = 3}, emit = metadata(realm_subtlecrypto_prototype_decrypt_metadata))] export crate::object::global_this::install_static::subtle_crypto_decrypt_thunk, 1; with_rest(0), with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR)),
                    realm_subtlecrypto_prototype_decrypt_metadata!(length),
                ),
                (
                    "sign",
                    crate::fn_info!(#[realm(SubtleCrypto.prototype.sign, spec = {length = 3}, emit = metadata(realm_subtlecrypto_prototype_sign_metadata))] export crate::object::global_this::install_static::subtle_crypto_sign_thunk, 1; with_rest(0), with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR)),
                    realm_subtlecrypto_prototype_sign_metadata!(length),
                ),
                (
                    "verify",
                    crate::fn_info!(#[realm(SubtleCrypto.prototype.verify, spec = {length = 4}, emit = metadata(realm_subtlecrypto_prototype_verify_metadata))] export crate::object::global_this::install_static::subtle_crypto_verify_thunk, 1; with_rest(0), with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR)),
                    realm_subtlecrypto_prototype_verify_metadata!(length),
                ),
                (
                    "digest",
                    crate::fn_info!(#[realm(SubtleCrypto.prototype.digest, spec = {length = 2}, emit = metadata(realm_subtlecrypto_prototype_digest_metadata))] export crate::object::global_this::install_static::subtle_crypto_digest_thunk, 1; with_rest(0), with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR)),
                    realm_subtlecrypto_prototype_digest_metadata!(length),
                ),
                (
                    "generateKey",
                    crate::fn_info!(#[realm(SubtleCrypto.prototype.generateKey, spec = {length = 3}, emit = metadata(realm_subtlecrypto_prototype_generatekey_metadata))] export crate::object::global_this::install_static::subtle_crypto_generate_key_thunk, 1; with_rest(0), with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR)),
                    realm_subtlecrypto_prototype_generatekey_metadata!(length),
                ),
                (
                    "deriveKey",
                    crate::fn_info!(#[realm(SubtleCrypto.prototype.deriveKey, spec = {length = 5}, emit = metadata(realm_subtlecrypto_prototype_derivekey_metadata))] export crate::object::global_this::install_static::subtle_crypto_derive_key_thunk, 1; with_rest(0), with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR)),
                    realm_subtlecrypto_prototype_derivekey_metadata!(length),
                ),
                (
                    "deriveBits",
                    crate::fn_info!(#[realm(SubtleCrypto.prototype.deriveBits, spec = {length = 2}, emit = metadata(realm_subtlecrypto_prototype_derivebits_metadata))] export crate::object::global_this::install_static::subtle_crypto_derive_bits_thunk, 1; with_rest(0), with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR)),
                    realm_subtlecrypto_prototype_derivebits_metadata!(length),
                ),
                (
                    "importKey",
                    crate::fn_info!(#[realm(SubtleCrypto.prototype.importKey, spec = {length = 5}, emit = metadata(realm_subtlecrypto_prototype_importkey_metadata))] export crate::object::global_this::install_static::subtle_crypto_import_key_thunk, 1; with_rest(0), with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR)),
                    realm_subtlecrypto_prototype_importkey_metadata!(length),
                ),
                (
                    "exportKey",
                    crate::fn_info!(#[realm(SubtleCrypto.prototype.exportKey, spec = {length = 2}, emit = metadata(realm_subtlecrypto_prototype_exportkey_metadata))] export crate::object::global_this::install_static::subtle_crypto_export_key_thunk, 1; with_rest(0), with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR)),
                    realm_subtlecrypto_prototype_exportkey_metadata!(length),
                ),
                (
                    "wrapKey",
                    crate::fn_info!(#[realm(SubtleCrypto.prototype.wrapKey, spec = {length = 4}, emit = metadata(realm_subtlecrypto_prototype_wrapkey_metadata))] export crate::object::global_this::install_static::subtle_crypto_wrap_key_thunk, 1; with_rest(0), with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR)),
                    realm_subtlecrypto_prototype_wrapkey_metadata!(length),
                ),
                (
                    "unwrapKey",
                    crate::fn_info!(#[realm(SubtleCrypto.prototype.unwrapKey, spec = {length = 7}, emit = metadata(realm_subtlecrypto_prototype_unwrapkey_metadata))] export crate::object::global_this::install_static::subtle_crypto_unwrap_key_thunk, 1; with_rest(0), with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR)),
                    realm_subtlecrypto_prototype_unwrapkey_metadata!(length),
                ),
                (
                    "getPublicKey",
                    crate::fn_info!(#[realm(SubtleCrypto.prototype.getPublicKey, spec = {length = 2}, emit = metadata(realm_subtlecrypto_prototype_getpublickey_metadata))] export crate::object::global_this::install_static::subtle_crypto_get_public_key_thunk, 1; with_rest(0), with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR)),
                    realm_subtlecrypto_prototype_getpublickey_metadata!(length),
                ),
                (
                    "encapsulateBits",
                    crate::fn_info!(#[realm(SubtleCrypto.prototype.encapsulateBits, spec = {length = 2}, emit = metadata(realm_subtlecrypto_prototype_encapsulatebits_metadata))] export crate::object::global_this::install_static::subtle_crypto_encapsulate_bits_thunk, 1; with_rest(0), with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR)),
                    realm_subtlecrypto_prototype_encapsulatebits_metadata!(length),
                ),
                (
                    "encapsulateKey",
                    crate::fn_info!(#[realm(SubtleCrypto.prototype.encapsulateKey, spec = {length = 5}, emit = metadata(realm_subtlecrypto_prototype_encapsulatekey_metadata))] export crate::object::global_this::install_static::subtle_crypto_encapsulate_key_thunk, 1; with_rest(0), with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR)),
                    realm_subtlecrypto_prototype_encapsulatekey_metadata!(length),
                ),
                (
                    "decapsulateBits",
                    crate::fn_info!(#[realm(SubtleCrypto.prototype.decapsulateBits, spec = {length = 3}, emit = metadata(realm_subtlecrypto_prototype_decapsulatebits_metadata))] export crate::object::global_this::install_static::subtle_crypto_decapsulate_bits_thunk, 1; with_rest(0), with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR)),
                    realm_subtlecrypto_prototype_decapsulatebits_metadata!(length),
                ),
                (
                    "decapsulateKey",
                    crate::fn_info!(#[realm(SubtleCrypto.prototype.decapsulateKey, spec = {length = 6}, emit = metadata(realm_subtlecrypto_prototype_decapsulatekey_metadata))] export crate::object::global_this::install_static::subtle_crypto_decapsulate_key_thunk, 1; with_rest(0), with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR)),
                    realm_subtlecrypto_prototype_decapsulatekey_metadata!(length),
                ),
            ] {
                install_webcrypto_proto_method_rest_with_length(proto_obj, name, func_ptr, length);
            }
        }
        _ => {}
    }
}

/// Body pointers of the Object.prototype and Array.prototype methods that a
/// native host realm installs from this runtime.
#[cfg(feature = "native-host-objects")]
#[allow(non_snake_case)]
pub(crate) fn is_native_core_method_code(code: *const u8) -> bool {
    [
        super::array_error::array_proto_at_thunk as *const u8,
        super::array_error::array_proto_every_thunk as *const u8,
        super::array_error::array_proto_filter_thunk as *const u8,
        super::array_error::array_proto_findIndex_thunk as *const u8,
        super::array_error::array_proto_findLastIndex_thunk as *const u8,
        super::array_error::array_proto_findLast_thunk as *const u8,
        super::array_error::array_proto_find_thunk as *const u8,
        super::array_error::array_proto_forEach_thunk as *const u8,
        super::array_error::array_proto_includes_thunk as *const u8,
        super::array_error::array_proto_indexOf_thunk as *const u8,
        super::array_error::array_proto_join_thunk as *const u8,
        super::array_error::array_proto_lastIndexOf_thunk as *const u8,
        super::array_error::array_proto_map_thunk as *const u8,
        super::array_error::array_proto_reduceRight_thunk as *const u8,
        super::array_error::array_proto_reduce_thunk as *const u8,
        super::array_error::array_proto_some_thunk as *const u8,
        super::array_error::array_prototype_concat_thunk as *const u8,
        super::array_error::array_prototype_copy_within_thunk as *const u8,
        super::array_error::array_prototype_fill_thunk as *const u8,
        super::array_error::array_prototype_flat_thunk as *const u8,
        super::array_error::array_prototype_pop_thunk as *const u8,
        super::array_error::array_prototype_push_thunk as *const u8,
        super::array_error::array_prototype_reverse_thunk as *const u8,
        super::array_error::array_prototype_shift_thunk as *const u8,
        super::array_error::array_prototype_slice_thunk as *const u8,
        super::array_error::array_prototype_sort_thunk as *const u8,
        super::array_error::array_prototype_splice_thunk as *const u8,
        super::array_error::array_prototype_to_string_thunk as *const u8,
        super::array_error::array_prototype_unshift_thunk as *const u8,
        super::array_error::array_prototype_values_thunk as *const u8,
        super::array_error::object_prototype_define_getter_thunk as *const u8,
        super::array_error::object_prototype_define_setter_thunk as *const u8,
        super::array_error::object_prototype_has_own_property_thunk as *const u8,
        super::array_error::object_prototype_is_prototype_of_thunk as *const u8,
        super::array_error::object_prototype_lookup_getter_thunk as *const u8,
        super::array_error::object_prototype_lookup_setter_thunk as *const u8,
        super::array_error::object_prototype_property_is_enumerable_thunk as *const u8,
        super::array_error::object_prototype_to_locale_string_thunk as *const u8,
        super::array_error::object_prototype_to_string_thunk as *const u8,
        super::array_error::object_prototype_value_of_thunk as *const u8,
        object_prototype_dunder_proto_getter_thunk as *const u8,
        object_prototype_dunder_proto_setter_thunk as *const u8,
    ]
    .contains(&code)
}

/// This thread realm's `Array.prototype.toString`, made on first ask: Array's
/// birth installs it, and so does `%TypedArray%.prototype`'s build when it
/// precedes Array's birth (they are one function object).
pub(crate) fn realm_array_to_string() -> f64 {
    let addr = crate::array::realm_array_to_string_addr();
    if addr != 0 {
        return crate::value::js_nanbox_pointer(addr as i64);
    }
    let closure = super::install_static::create_builtin_method(
        "toString",
        crate::fn_info!(#[realm(Array.prototype.toString)] export crate::object::global_this::array_error::array_prototype_to_string_thunk, 0; with_name("toString"), with_declared(0), with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR)),
        0,
    );
    crate::array::note_realm_array_to_string(closure as usize);
    crate::value::js_nanbox_pointer(closure as i64)
}
