//! Keys shared by HTTP construction and request dispatch. Each accessor
//! returns the realm's symbol itself, so program access and native access
//! meet the same property on a receiver or its prototype.
use super::runtime_layouts as layouts;
use super::slot_value::LayoutKey;
use layouts::HTTP_SERVER as server_layout;

macro_rules! server_symbol {
    ($entry:ident, $atom:ident) => {
        #[unsafe(no_mangle)]
        pub extern "C" fn $entry() -> f64 {
            layouts::runtime_symbol_value(&layouts::$atom)
        }
    };
}

server_symbol!(js_http_server_incoming_key, NP_SYMBOL_HTTP_INCOMING_MESSAGE);
server_symbol!(js_http_server_response_key, NP_SYMBOL_HTTP_SERVER_RESPONSE);
server_symbol!(
    js_http_server_optimize_key,
    NP_SYMBOL_HTTP_OPTIMIZE_EMPTY_REQUESTS
);
server_symbol!(js_http_server_async_id_key, NP_SYMBOL_NET_ASYNC_ID);
server_symbol!(js_http_server_unique_key, NP_SYMBOL_HTTP_UNIQUE_HEADERS);

/// Exact HTTP_SERVER keys are own data unless their slot is still a hole.
/// A deletion, descriptor change or new shape must not hide a live getter.
fn server_field(server: f64, slot: u32) -> Option<crate::value::JSValue> {
    let obj = crate::native_payload::any_object(server)?;
    // SAFETY: the unshadowed layout word proves the live inline bound.
    unsafe {
        if (*obj).parent_class_id != server_layout::WORD {
            return None;
        }
        let value = super::object_field_at_with_live(obj, slot, server_layout::SLOT_COUNT as u32);
        (value.bits() != crate::value::TAG_HOLE).then_some(value)
    }
}

pub(super) fn numeric_request_limit(server: f64) -> Option<f64> {
    let limit = server_field(server, server_layout::HS_ATOM_MAX_REQUESTS_PER_SOCKET::SLOT)?;
    limit.is_number().then(|| limit.as_number())
}

/// Per-request `server[kIncomingMessage]` (or `[kServerResponse]`). An own
/// data property on an object born on a runtime layout is the [[Get]] result
/// read from its slot; any other receiver or property takes `Reflect.get`.
#[unsafe(no_mangle)]
pub extern "C" fn js_http_server_message_class(server: f64, response: bool) -> f64 {
    let (atom, slot) = if response {
        (
            &layouts::NP_SYMBOL_HTTP_SERVER_RESPONSE,
            server_layout::NP_SYMBOL_HTTP_SERVER_RESPONSE::SLOT,
        )
    } else {
        (
            &layouts::NP_SYMBOL_HTTP_INCOMING_MESSAGE,
            server_layout::NP_SYMBOL_HTTP_INCOMING_MESSAGE::SLOT,
        )
    };
    if let Some(value) = server_field(server, slot) {
        return f64::from_bits(value.bits());
    }
    let key = layouts::runtime_symbol_value(atom);
    super::property_ops::reflect::js_reflect_get(server, key, server)
}

/// Whether `class` is the realm's own `http.ServerResponse` (or
/// `http.IncomingMessage`), whose construct is the message's native birth.
#[unsafe(no_mangle)]
pub extern "C" fn js_http_is_default_message_class(class: f64, response: bool) -> bool {
    let (name, key) = if response {
        ("ServerResponse", "http\0ServerResponse")
    } else {
        ("IncomingMessage", "http\0IncomingMessage")
    };
    if super::native_module::minted_native_callable_export(key)
        .is_some_and(|export| export.to_bits() == class.to_bits())
    {
        return true;
    }
    unsafe { super::native_module::bound_native_callable_module_and_method(class) }
        .is_some_and(|(module, method)| module == "http" && method == name)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_http_default_incoming_message() -> f64 {
    super::bound_native_callable_export_value("http", "IncomingMessage")
}

#[unsafe(no_mangle)]
pub extern "C" fn js_http_default_server_response() -> f64 {
    super::bound_native_callable_export_value("http", "ServerResponse")
}

// Each option's Get takes its property name from that layout key's operand.
macro_rules! argument_field {
    ($entry:ident, $key:ident) => {
        #[unsafe(no_mangle)]
        pub extern "C" fn $entry(options: f64) -> f64 {
            use super::slot_value::{ArgumentProperty, SlotValue};
            if options.to_bits() == crate::value::TAG_UNDEFINED {
                return options;
            }
            let scope = crate::gc::RuntimeHandleScope::new();
            ArgumentProperty::<0, layouts::HTTP_SERVER::$key>::read(&scope, options).bits()
        }
    };
}

argument_field!(
    js_http_option_incoming_message,
    NP_SYMBOL_HTTP_INCOMING_MESSAGE
);
argument_field!(
    js_http_option_server_response,
    NP_SYMBOL_HTTP_SERVER_RESPONSE
);
argument_field!(
    js_http_option_should_upgrade,
    HS_ATOM_SHOULD_UPGRADE_CALLBACK
);

/// Allocate the server's declared slots. Constructor writes use ordinary
/// strict Set throughout, including after a getter mutates the prototype.
#[unsafe(no_mangle)]
pub extern "C" fn js_node_http_server_birth() -> f64 {
    let ctor = super::bound_native_callable_export_value("http", "Server");
    let proto = super::js_function_prototype_value_for_read(ctor);
    if let Some(obj) = unsafe {
        super::native_instance_layout::alloc_for_ordinary_set(proto, layouts::HTTP_SERVER::desc())
    } {
        crate::value::js_nanbox_pointer(obj as i64)
    } else if crate::value::JSValue::from_bits(proto.to_bits()).is_reference() {
        super::js_object_create(proto)
    } else {
        crate::value::js_nanbox_pointer(super::js_object_alloc(0, 0) as i64)
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn js_node_http_is_server_instance(receiver: f64) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let receiver = scope.root_nanbox_f64(receiver);
    let ctor = super::bound_native_callable_export_value("http", "Server");
    super::js_instanceof_dynamic(receiver.get_nanbox_f64(), ctor)
}

pub(crate) extern "C" fn should_upgrade(
    _: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let this = scope.root_nanbox_f64(this.as_f64());
    let event = crate::value::nanbox_string_key(crate::string::intern_ascii_literal(b"upgrade"));
    let count = unsafe {
        crate::runtime_state_key::js_runtime_state_key_call(
            this.get_nanbox_f64(),
            b"listenerCount".as_ptr(),
            13,
            &event,
            1,
        )
    };
    crate::builtins::arithmetic::js_rel_gt(count, 0.0)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_http_default_should_upgrade() -> f64 {
    let info = crate::fn_info!(#[realm(realm_decl! {
        "%HttpServerShouldUpgrade%", provider = closure, effects = {
            calls(field(this, listenerCount), this = this, args = [str("upgrade")]);
            coerce(returned(0), ToPrimitive); returns(prim(bool))
        }
    })] export crate::object::node_http_server::should_upgrade, 0);
    crate::value::js_nanbox_pointer(crate::closure::js_closure_alloc(info, 0) as i64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn message_dispatch_follows_live_class_and_request_limit_properties() {
        use crate::object::node_http_prototypes as http;
        extern "C" fn get(
            _: *const crate::closure::ClosureHeader,
            _: crate::closure::JsThis,
        ) -> f64 {
            91.0
        }

        crate::gc::initialize_runtime_fixture();
        let _no_move = crate::gc::GcSuppressScope::new();
        crate::object::native_module_registry::js_nm_install_http();
        let incoming = js_http_default_incoming_message();
        let response = js_http_default_server_response();
        assert!(js_http_is_default_message_class(incoming, false));
        assert!(js_http_is_default_message_class(response, true));
        assert!(!js_http_is_default_message_class(incoming, true));

        let server = js_node_http_server_birth();
        let key = js_http_server_response_key();
        crate::proxy::js_put_value_set(server, key, response, server, 1);
        assert_eq!(
            js_http_server_message_class(server, true).to_bits(),
            response.to_bits()
        );
        let limit = crate::runtime_state_key!(b"maxRequestsPerSocket");
        limit.write_value(server, 37.0);
        let obj = crate::native_payload::any_object(server).unwrap();
        assert_eq!(
            unsafe { (*obj).parent_class_id },
            layouts::HTTP_SERVER::WORD
        );
        let target = crate::value::js_nanbox_pointer(crate::object::js_object_alloc(0, 0) as i64);
        let copied = || {
            unsafe { http::js_node_http_response_copy_request_limit(server, target) };
            crate::runtime_state_key!(b"_maxRequestsPerSocket").read_value(target)
        };
        assert_eq!(copied(), 37.0);
        let undef = f64::from_bits(crate::value::TAG_UNDEFINED);
        assert_eq!(
            crate::object::js_object_delete_dynamic_value(server, key),
            1
        );
        assert_eq!(
            js_http_server_message_class(server, true).to_bits(),
            undef.to_bits()
        );
        let getter = crate::closure::js_closure_alloc(crate::fn_info!(get, 0), 0);
        let getter = crate::value::js_nanbox_pointer(getter as i64);
        crate::object::js_object_define_accessor(server, key, getter, undef);
        let limit_key =
            crate::value::nanbox_string_key(crate::string::intern_ascii_literal(limit.bytes));
        crate::object::js_object_define_accessor(server, limit_key, getter, undef);
        assert_eq!(js_http_server_message_class(server, true), 91.0);
        assert_eq!(copied(), 91.0);
    }

    #[test]
    fn symbol_sets_and_private_children_keep_the_server_on_its_layout() {
        crate::gc::initialize_runtime_fixture();
        let scope = crate::gc::RuntimeHandleScope::new();
        let server = scope.root_nanbox_f64(js_node_http_server_birth());
        for (atom, value) in [
            (&layouts::NP_SYMBOL_HTTP_INCOMING_MESSAGE, 7.0),
            (&layouts::NP_SYMBOL_HTTP_SERVER_RESPONSE, 8.0),
        ] {
            let (this, key) = (server.get_nanbox_f64(), layouts::runtime_symbol_value(atom));
            crate::proxy::js_put_value_set(this, key, value, this, 1);
        }
        unsafe {
            crate::native_payload_abi::js_node_http_server_state_create(server.get_nanbox_f64());
            let obj = crate::native_payload::any_object(server.get_nanbox_f64()).unwrap();
            assert_eq!((*obj).parent_class_id, layouts::HTTP_SERVER::WORD);
        }
        let this = server.get_nanbox_f64();
        assert_eq!(js_http_server_message_class(this, false), 7.0);
        assert_eq!(js_http_server_message_class(this, true), 8.0);
    }
}
