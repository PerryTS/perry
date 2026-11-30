//! WebIDL URL accessors. The URL's numbered fields are private storage (its
//! href and component boundaries, `super::href`); property lookup and
//! reflection use these descriptors on URL.prototype.

// Only reached through the `global-url` member-table install (see
// `global_this::web_hooks`); a program that never installs it links none of it.

use super::url_class::*;
use super::*;

fn require_url_receiver(name: &str, this: crate::closure::JsThis) -> *mut ObjectHeader {
    let this = this.as_f64();
    if let Some(obj) = object_from_f64(this) {
        if is_url_object_shape(obj) {
            return obj;
        }
    }
    let message = format!("Value of URL.prototype.{name} called on an incompatible receiver");
    let msg = js_string_from_bytes(message.as_ptr(), message.len() as u32);
    crate::exception::throw_core(crate::error::CoreError::type_error(msg));
}

macro_rules! url_getter {
    ($fn_name:ident, $name:literal, $read:expr_2021) => {
        extern "C" fn $fn_name(
            _closure: *const crate::closure::ClosureHeader,
            this: crate::closure::JsThis,
        ) -> f64 {
            let obj = require_url_receiver($name, this);
            $read(obj)
        }
    };
}

use super::href::Component;

fn component(c: Component) -> impl Fn(*mut ObjectHeader) -> f64 {
    move |obj| super::href::component_value(obj, c)
}

// A setter (WHATWG URL 6.1: href, protocol, username, password, host,
// hostname, port, pathname, search, hash) converts its argument to a
// USVString (WebIDL 3.2.10: ToString, which runs the program's
// toString/valueOf on an object) and writes only the URL's own record and
// its URLSearchParams list, both strings: it keeps nothing of the argument
// and calls no other program code. That is its realm declaration,
// `coerce(arg(0), ToPrimitive); returns(prim(undefined))`. href's TypeError
// on a parse failure is a realm error.
macro_rules! url_setter {
    ($fn_name:ident, $name:literal, $setter:path) => {
        extern "C" fn $fn_name(
            _closure: *const crate::closure::ClosureHeader,
            this: crate::closure::JsThis,
            value: f64,
        ) -> f64 {
            let obj = require_url_receiver($name, this);
            $setter(obj, value);
            f64::from_bits(crate::value::TAG_UNDEFINED)
        }
    };
}

url_getter!(get_href, "href", component(Component::Href));
url_getter!(get_protocol, "protocol", component(Component::Protocol));
url_getter!(get_host, "host", component(Component::Host));
url_getter!(get_hostname, "hostname", component(Component::Hostname));
url_getter!(get_port, "port", component(Component::Port));
url_getter!(get_pathname, "pathname", component(Component::Pathname));
url_getter!(get_search, "search", component(Component::Search));
url_getter!(get_hash, "hash", component(Component::Hash));
url_getter!(get_origin, "origin", super::href::origin_value);
url_getter!(
    get_search_params,
    "searchParams",
    super::search_params::url_search_params
);
url_getter!(get_username, "username", component(Component::Username));
url_getter!(get_password, "password", component(Component::Password));
url_setter!(set_href, "href", js_url_set_href);
url_setter!(set_protocol, "protocol", js_url_set_protocol);
url_setter!(set_host, "host", js_url_set_host);
url_setter!(set_hostname, "hostname", js_url_set_hostname);
url_setter!(set_port, "port", js_url_set_port);
url_setter!(set_pathname, "pathname", js_url_set_pathname);
url_setter!(set_search, "search", js_url_set_search);
url_setter!(set_hash, "hash", js_url_set_hash);
url_setter!(set_username, "username", js_url_set_username);
url_setter!(set_password, "password", js_url_set_password);

pub(crate) fn install_url_prototype_accessors(proto: *mut ObjectHeader) {
    type Info = *const crate::closure::JsFunctionInfo;
    let entries: &[(&str, Info, Option<Info>)] = &[
        (
            "href",
            crate::fn_info!(#[realm("URL.prototype.href.<get>", effects = { returns(prim(str)) })] export crate::url::prototype::get_href, 0; with_name("get href"), with_declared(0)),
            Some(crate::fn_info!(#[realm("URL.prototype.href.<set>", effects = { coerce(arg(0), ToPrimitive); returns(prim(undefined)) })] export crate::url::prototype::set_href, 1; with_name("set href"), with_declared(1))),
        ),
        (
            "origin",
            crate::fn_info!(#[realm("URL.prototype.origin.<get>", effects = { returns(prim(str)) })] export crate::url::prototype::get_origin, 0; with_name("get origin"), with_declared(0)),
            None,
        ),
        (
            "protocol",
            crate::fn_info!(#[realm("URL.prototype.protocol.<get>", effects = { returns(prim(str)) })] export crate::url::prototype::get_protocol, 0; with_name("get protocol"), with_declared(0)),
            Some(crate::fn_info!(#[realm("URL.prototype.protocol.<set>", effects = { coerce(arg(0), ToPrimitive); returns(prim(undefined)) })] export crate::url::prototype::set_protocol, 1; with_name("set protocol"), with_declared(1))),
        ),
        (
            "username",
            crate::fn_info!(#[realm("URL.prototype.username.<get>", effects = { returns(prim(str)) })] export crate::url::prototype::get_username, 0; with_name("get username"), with_declared(0)),
            Some(crate::fn_info!(#[realm("URL.prototype.username.<set>", effects = { coerce(arg(0), ToPrimitive); returns(prim(undefined)) })] export crate::url::prototype::set_username, 1; with_name("set username"), with_declared(1))),
        ),
        (
            "password",
            crate::fn_info!(#[realm("URL.prototype.password.<get>", effects = { returns(prim(str)) })] export crate::url::prototype::get_password, 0; with_name("get password"), with_declared(0)),
            Some(crate::fn_info!(#[realm("URL.prototype.password.<set>", effects = { coerce(arg(0), ToPrimitive); returns(prim(undefined)) })] export crate::url::prototype::set_password, 1; with_name("set password"), with_declared(1))),
        ),
        (
            "host",
            crate::fn_info!(#[realm("URL.prototype.host.<get>", effects = { returns(prim(str)) })] export crate::url::prototype::get_host, 0; with_name("get host"), with_declared(0)),
            Some(crate::fn_info!(#[realm("URL.prototype.host.<set>", effects = { coerce(arg(0), ToPrimitive); returns(prim(undefined)) })] export crate::url::prototype::set_host, 1; with_name("set host"), with_declared(1))),
        ),
        (
            "hostname",
            crate::fn_info!(#[realm("URL.prototype.hostname.<get>", effects = { returns(prim(str)) })] export crate::url::prototype::get_hostname, 0; with_name("get hostname"), with_declared(0)),
            Some(crate::fn_info!(#[realm("URL.prototype.hostname.<set>", effects = { coerce(arg(0), ToPrimitive); returns(prim(undefined)) })] export crate::url::prototype::set_hostname, 1; with_name("set hostname"), with_declared(1))),
        ),
        (
            "port",
            crate::fn_info!(#[realm("URL.prototype.port.<get>", effects = { returns(prim(str)) })] export crate::url::prototype::get_port, 0; with_name("get port"), with_declared(0)),
            Some(crate::fn_info!(#[realm("URL.prototype.port.<set>", effects = { coerce(arg(0), ToPrimitive); returns(prim(undefined)) })] export crate::url::prototype::set_port, 1; with_name("set port"), with_declared(1))),
        ),
        (
            "pathname",
            crate::fn_info!(#[realm("URL.prototype.pathname.<get>", effects = { returns(prim(str)) })] export crate::url::prototype::get_pathname, 0; with_name("get pathname"), with_declared(0)),
            Some(crate::fn_info!(#[realm("URL.prototype.pathname.<set>", effects = { coerce(arg(0), ToPrimitive); returns(prim(undefined)) })] export crate::url::prototype::set_pathname, 1; with_name("set pathname"), with_declared(1))),
        ),
        (
            "search",
            crate::fn_info!(#[realm("URL.prototype.search.<get>", effects = { returns(prim(str)) })] export crate::url::prototype::get_search, 0; with_name("get search"), with_declared(0)),
            Some(crate::fn_info!(#[realm("URL.prototype.search.<set>", effects = { coerce(arg(0), ToPrimitive); returns(prim(undefined)) })] export crate::url::prototype::set_search, 1; with_name("set search"), with_declared(1))),
        ),
        (
            "searchParams",
            crate::fn_info!(#[realm("URL.prototype.searchParams.<get>", effects = { returns(fresh(URLSearchParams.prototype)) })] export crate::url::prototype::get_search_params, 0; with_name("get searchParams"), with_declared(0)),
            None,
        ),
        (
            "hash",
            crate::fn_info!(#[realm("URL.prototype.hash.<get>", effects = { returns(prim(str)) })] export crate::url::prototype::get_hash, 0; with_name("get hash"), with_declared(0)),
            Some(crate::fn_info!(#[realm("URL.prototype.hash.<set>", effects = { coerce(arg(0), ToPrimitive); returns(prim(undefined)) })] export crate::url::prototype::set_hash, 1; with_name("set hash"), with_declared(1))),
        ),
    ];
    let scope = crate::gc::RuntimeHandleScope::new();
    let proto_h = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(proto as i64));
    for &(name, getter, setter) in entries {
        unsafe {
            let get = crate::closure::js_closure_alloc(getter, 0);
            let get_h = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(get as i64));
            crate::object::native_module::set_bound_native_closure_name(
                get,
                &format!("get {name}"),
            );
            let get = crate::value::js_nanbox_get_pointer(get_h.get_nanbox_f64()) as usize;
            crate::object::native_module::set_builtin_closure_length(get, 0);
            crate::object::native_module::set_builtin_closure_non_constructable(get);
            let set_h = setter.map(|func| {
                let set = crate::closure::js_closure_alloc(func, 0);
                let handle = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(set as i64));
                crate::object::native_module::set_bound_native_closure_name(
                    set,
                    &format!("set {name}"),
                );
                let set = crate::value::js_nanbox_get_pointer(handle.get_nanbox_f64()) as usize;
                crate::object::native_module::set_builtin_closure_length(set, 1);
                crate::object::native_module::set_builtin_closure_non_constructable(set);
                handle
            });
            let proto =
                crate::value::js_nanbox_get_pointer(proto_h.get_nanbox_f64()) as *mut ObjectHeader;
            let get_bits = get_h.get_nanbox_f64().to_bits();
            crate::object::install_builtin_getter(proto, name, get_bits);
            let proto =
                crate::value::js_nanbox_get_pointer(proto_h.get_nanbox_f64()) as *mut ObjectHeader;
            crate::object::set_builtin_accessor_descriptor(
                proto as usize,
                name.to_string(),
                crate::object::AccessorDescriptor {
                    get: get_h.get_nanbox_f64().to_bits(),
                    set: set_h.as_ref().map_or(0, |h| h.get_nanbox_f64().to_bits()),
                },
                crate::object::PropertyAttrs::new(true, true, true),
            );
        }
    }
}
