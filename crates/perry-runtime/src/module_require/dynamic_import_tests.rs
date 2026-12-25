//! #10105: callers can report the native module-loading boundary and recover.
use super::*;
use crate::promise::{js_promise_reason, js_promise_state, Promise};

fn rejection_message(value: f64) -> String {
    assert_ne!(crate::promise::js_value_is_promise(value), 0);
    let promise = crate::value::js_nanbox_get_pointer(value) as *mut Promise;
    assert_eq!(
        js_promise_state(promise),
        2,
        "import must reject asynchronously"
    );
    crate::promise::js_promise_mark_internally_handled(promise);
    let error = crate::value::js_nanbox_get_pointer(js_promise_reason(promise))
        as *mut crate::error::ErrorHeader;
    assert_eq!(
        crate::node_submodules::error_code_for_error(error).as_deref(),
        Some("ERR_MODULE_NOT_FOUND"),
        "keep the code used by optional dependency loaders"
    );
    unsafe {
        assert_eq!(
            crate::exception::string_header_to_string(crate::error::js_error_get_name(error)),
            "Error"
        );
        crate::exception::string_header_to_string(crate::error::js_error_get_message(error))
    }
}

fn assert_native_guidance(message: &str, specifier: &str) {
    for expected in [
        specifier,
        "not available in this native build",
        "plugins",
        "custom tools",
        "providers",
        "Bun/Node distribution",
        "statically resolvable import()",
    ] {
        assert!(
            message.contains(expected),
            "missing {expected:?}: {message}"
        );
    }
}

#[test]
fn unresolved_imports_name_the_module_and_native_build_remedy() {
    for specifier in [
        "some-npm-plugin",
        "file:///config/tools/custom.ts",
        "file:///config/plugins/tui.tsx",
        "@example/custom-provider",
    ] {
        let message = rejection_message(js_module_dynamic_import_fallback(
            string_value(specifier),
            undefined(),
        ));
        assert_native_guidance(&message, specifier);
    }
}

#[test]
fn deferred_import_keeps_the_site_and_adds_the_runtime_specifier() {
    let scope = crate::gc::RuntimeHandleScope::new();
    let specifier = scope.root_nanbox_f64(string_value("some-npm-plugin"));
    let note = string_value(
        "dynamic import() of a runtime-computed path cannot run in an ahead-of-time compiled binary (src/plugin/loader.ts:139)",
    );
    let message = rejection_message(js_module_dynamic_import_deferred(
        specifier.get_nanbox_f64(),
        undefined(),
        note,
    ));
    assert_native_guidance(&message, "some-npm-plugin");
    assert_eq!(message.matches("src/plugin/loader.ts:139").count(), 1);
}

#[test]
fn deferred_builtin_imports_still_resolve() {
    for specifier in ["os", "node:os", "node:fs/promises"] {
        let scope = crate::gc::RuntimeHandleScope::new();
        let specifier = scope.root_nanbox_f64(string_value(specifier));
        let note = string_value("deferred import at src/plugin/loader.ts:139");
        let value =
            js_module_dynamic_import_deferred(specifier.get_nanbox_f64(), undefined(), note);
        assert_ne!(crate::promise::js_value_is_promise(value), 0);
        let promise = crate::value::js_nanbox_get_pointer(value) as *mut Promise;
        assert_eq!(js_promise_state(promise), 1, "builtin import must resolve");
        assert_ne!(
            crate::promise::js_promise_value(promise).to_bits(),
            TAG_UNDEFINED,
            "the resolved namespace must exist"
        );
    }
}

#[test]
fn a_builtin_import_has_a_default_and_one_namespace() {
    let import = || {
        let scope = crate::gc::RuntimeHandleScope::new();
        let specifier = scope.root_nanbox_f64(string_value("node:os"));
        let promise = js_module_dynamic_import_fallback(specifier.get_nanbox_f64(), undefined());
        crate::promise::js_promise_value(
            crate::value::js_nanbox_get_pointer(promise) as *mut Promise
        )
    };
    let scope = crate::gc::RuntimeHandleScope::new();
    let first = scope.root_nanbox_f64(import());
    assert_eq!(import().to_bits(), first.get_nanbox_f64().to_bits());
    let key = js_string_from_bytes(b"default".as_ptr(), 7);
    let namespace = crate::value::js_nanbox_get_pointer(first.get_nanbox_f64());
    let default = crate::object::js_object_get_field_by_name_f64(
        namespace as *const crate::object::ObjectHeader,
        key,
    );
    assert_eq!(default.to_bits(), require_builtin_value("os").to_bits());
}

/// The namespace keeps the export it was born with until
/// `syncBuiltinESMExports()`. It has the names of the builtin, not the marker
/// key of a namespace object without a name table.
#[test]
fn a_builtin_import_follows_the_esm_sync() {
    let scope = crate::gc::RuntimeHandleScope::new();
    let get = |object: f64, name: &str| {
        let key = js_string_from_bytes(name.as_ptr(), name.len() as u32);
        crate::object::js_object_get_field_by_name_f64(
            crate::value::js_nanbox_get_pointer(object) as *const crate::object::ObjectHeader,
            key,
        )
    };
    let namespace = scope.root_nanbox_f64(import_namespace::builtin_import_namespace("url"));
    let format = scope.root_nanbox_f64(get(namespace.get_nanbox_f64(), "format"));
    assert_eq!(
        format.get_nanbox_u64(),
        get(require_builtin_value("url"), "format").to_bits()
    );
    let store = |value: f64| {
        let key = js_string_from_bytes(b"format".as_ptr(), 6);
        js_object_set_field_by_name(object_ptr(require_builtin_value("url")), key, value);
    };
    store(7.0);
    assert_eq!(
        get(namespace.get_nanbox_f64(), "format").to_bits(),
        format.get_nanbox_u64()
    );
    crate::object::js_module_sync_builtin_esm_exports();
    assert_eq!(get(namespace.get_nanbox_f64(), "format"), 7.0);
    store(format.get_nanbox_f64());
    crate::object::js_module_sync_builtin_esm_exports();

    for (module, export) in [
        ("readline", "createInterface"),
        ("string_decoder", "StringDecoder"),
    ] {
        let namespace = import_namespace::builtin_import_namespace(module);
        let keys = crate::object::js_object_keys_value(namespace);
        let names: Vec<String> = (0..crate::array::js_array_length(keys))
            .map(|i| value_to_string(crate::array::js_array_get_f64(keys, i), "name"))
            .collect();
        assert!(
            names.iter().any(|name| name == export),
            "{module}: {names:?}"
        );
        assert!(!names.iter().any(|name| name == "__module__"), "{module}");
    }
}
