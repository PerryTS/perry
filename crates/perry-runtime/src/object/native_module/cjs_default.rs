//! CJS default-export resolution for native modules, split out of
//! `native_module.rs` for the 2000-line cap. Bodies are verbatim; the one
//! `super::` path (which meant `object::`) is spelled `crate::object::` here.

use super::*;

/// `"<mod>.default"` → `mod`. #9500: a thin view over the ONE shared table
/// (`perry_dispatch::CJS_DEFAULT_NAMESPACE_MODULES`); a hand-maintained copy would
/// drift from the method-call router (#9485).
pub(crate) fn cjs_default_base_module(module_name: &str) -> Option<&'static str> {
    perry_dispatch::cjs_default_base_module(module_name)
}

/// `mod` → `"<mod>.default"`, from the same shared table (#9500).
fn cjs_default_namespace_name(module_name: &str) -> Option<&'static str> {
    perry_dispatch::cjs_default_namespace_name(module_name)
}

fn create_cjs_default_namespace(module_name: &str) -> Option<f64> {
    let name = cjs_default_namespace_name(module_name)?;
    Some(js_create_native_module_namespace(name.as_ptr(), name.len()))
}

pub(crate) fn cjs_default_export_value(module_name: &str) -> Option<f64> {
    match module_name {
        "assert" | "assert/strict" => Some(callable_exports::assert_cjs_export_value(module_name)),
        "events" => Some(bound_native_callable_export_value("events", "EventEmitter")),
        // #10431: `stream`'s `module.exports` IS the legacy `Stream` constructor
        // (exports hang off it: `attach_stream_legacy_prototype`).
        "stream" => Some(bound_native_callable_export_value("stream", "Stream")),
        // #3687: `node:cluster` default import is a distinct EventEmitter-shaped
        // `cluster.default` namespace (its `on`/`emit`/… reads diverge from the
        // bare `import * as` namespace).
        "cluster" => Some(crate::cluster::cluster_default_value_installed()),
        "module" => Some(bound_native_callable_export_value("module", "Module")),
        "process" => Some(js_create_native_module_namespace(
            b"process".as_ptr(),
            "process".len(),
        )),
        // An alias, not a row of the table: its exports object is `util`'s.
        "sys" => {
            crate::node_submodules::emit_sys_deprecation_warning_once();
            create_cjs_default_namespace("util")
        }
        "wasi" => Some(js_create_native_module_namespace(
            b"wasi.default".as_ptr(),
            "wasi.default".len(),
        )),
        // #9500: every remaining row of the shared CJS-default table gets its
        // `<mod>.default` namespace — the arms above are the modules whose
        // default export is NOT that namespace (a callable, or the plain
        // namespace itself) and must keep winning.
        other if perry_dispatch::has_cjs_default_namespace(other) => {
            create_cjs_default_namespace(other)
        }
        _ => None,
    }
}

/// The default import of `base` (`import os from "node:os"`), whose object is
/// the namespace `base.default`: the object itself once it exists.
///
/// # Safety
/// `name_ptr` holds the `name_len` UTF-8 bytes of a
/// `perry_dispatch::CJS_DEFAULT_NAMESPACE_MODULES` namespace name.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_native_module_default_namespace(
    name_ptr: *const u8,
    name_len: usize,
) -> f64 {
    let name = std::str::from_utf8_unchecked(std::slice::from_raw_parts(name_ptr, name_len));
    if let Some(bits) = NATIVE_MODULE_NAMESPACES.with(|v| v.borrow().get(name).copied()) {
        return f64::from_bits(bits);
    }
    let base = cjs_default_base_module(name).unwrap_or(name);
    export_value_of(normalize_native_module_alias(base), "default", true)
}

/// The [[Get]] of `object.property` for a call `object.property(..)`, where
/// `object` was read from a binding of `module`'s namespace or default object
/// and `export` is the member's own getter.
///
/// An unwritten member of that object is the value of the module's export
/// cell, which `export` fills on its first read. A member the program stored,
/// deleted or defined, and a receiver that is another object (the program
/// replaced `globalThis.console`), take the ordinary read, which can run a
/// getter and continues at the prototype.
///
/// # Safety
/// The two names are UTF-8 bytes that live as long as the program.
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_native_namespace_member(
    object: f64,
    module_ptr: *const u8,
    module_len: usize,
    property_ptr: *const u8,
    property_len: usize,
    export: extern "C" fn(i32) -> f64,
) -> f64 {
    let text = |ptr, len| std::str::from_utf8_unchecked(std::slice::from_raw_parts(ptr, len));
    let (module, property) = (
        text(module_ptr, module_len),
        text(property_ptr, property_len),
    );
    if namespace_holds_export(object, module, property) {
        return match native_esm_export_cell(module, property) {
            Some(value) => value,
            None => export(0),
        };
    }
    crate::object::method_call::spec_get_value(object, property.as_bytes())
}

/// Is `object` the namespace or the default object of `module`, with its
/// member `property` as the module made it?
#[inline]
unsafe fn namespace_holds_export(object: f64, module: &str, property: &str) -> bool {
    let bits = object.to_bits();
    let Some(header) = crate::value::addr_class::pointer_value_header(bits) else {
        return false;
    };
    let obj = (bits & crate::value::POINTER_MASK) as *const ObjectHeader;
    if !crate::gc_type_is_object!(header.obj_type) || (*obj).class_id != NATIVE_MODULE_CLASS_ID {
        return false;
    }
    let mut sso = [0u8; crate::value::SHORT_STRING_MAX_LEN];
    // Its first field holds the UTF-8 name it was created under. Nothing
    // below collects, so the borrow of a heap string stays valid.
    let field = crate::object::js_object_get_field(obj, 0);
    let Some(name) = crate::string::js_string_key_bytes(field, &mut sso) else {
        return false;
    };
    matches!(
        name.strip_prefix(module.as_bytes()),
        Some(b"" | b".default")
    ) && !native_namespace_member_written(std::str::from_utf8_unchecked(name), Some(bits), property)
}

pub(crate) fn native_module_get_builtin_module_value(module_name: &str) -> f64 {
    // Devirt: this is the runtime-dynamic builtin resolver (`require(spec)`,
    // `process.getBuiltinModule(spec)`) — `module_name` is only known at runtime,
    // so codegen could not emit the per-module dispatch install. Run the
    // install-all hook so a dynamically-resolved namespace can dispatch methods.
    // The hook is an INDIRECT pointer (null unless codegen emitted
    // `js_nm_enable_install_all()` because the program actually uses dynamic
    // require/getBuiltinModule) — so this resolver, which is linked into every
    // program via the always-present `process.getBuiltinModule` method table,
    // does NOT statically reference `js_nm_install_all` and therefore does not
    // pin every bucket. Static imports keep their precise per-module installs.
    crate::object::native_module_registry::nm_run_install_all_hook();
    cjs_default_export_value(module_name).unwrap_or_else(|| {
        js_create_native_module_namespace(module_name.as_ptr(), module_name.len())
    })
}
