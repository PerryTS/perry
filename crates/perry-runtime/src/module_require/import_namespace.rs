//! The module namespace of a builtin that only a run-time string names.
//!
//! `default` is what `require` returns. Every export reads a table that is
//! filled once. `syncBuiltinESMExports()` fills all but `default` again, so a
//! store on the builtin does not reach the namespace before that call, as in
//! Node.
use super::*;
use crate::StringHeader;
use crate::closure::JsThis;
use crate::gc::RuntimeHandleScope;
use crate::object::BuiltinImport;

/// The getter of one export: capture 0 is the table, capture 1 the name.
extern "C" fn read_export(closure: *const ClosureHeader, _this: JsThis) -> f64 {
    let exports = js_closure_get_capture_f64(closure, 0);
    let name = js_closure_get_capture_f64(closure, 1);
    crate::object::js_object_get_field_by_name_f64(
        object_ptr(exports),
        crate::value::js_get_string_pointer_unified(name) as *const StringHeader,
    )
}

/// The export names: the own enumerable string keys of `value`, sorted
/// (ECMA-262 10.4.6.11), without `default` and the marker key of a namespace
/// that has no name table.
fn export_names(value: f64) -> Vec<String> {
    let keys = crate::object::js_object_keys_value(value);
    let mut names: Vec<String> = (0..crate::array::js_array_length(keys))
        .map(|i| value_to_string(crate::array::js_array_get_f64(keys, i), "name"))
        .filter(|name| name != "default" && name != "__module__")
        .collect();
    names.sort_unstable();
    names
}

fn string_key(name: &str) -> *mut StringHeader {
    js_string_from_bytes(name.as_ptr(), name.len() as u32)
}

/// Copy the exports `names` of the CommonJS value `from` to the table `table`.
/// `first` keeps a value that a static import took before the program replaced
/// it.
fn fill(module_name: &str, table: f64, from: f64, names: &[String], first: bool) {
    let scope = RuntimeHandleScope::new();
    let table = scope.root_nanbox_f64(table);
    let from = scope.root_nanbox_f64(from);
    for name in names {
        let scope = RuntimeHandleScope::new();
        let imported = first
            .then(|| crate::object::builtin_esm_export(module_name, name))
            .flatten();
        let value = imported.unwrap_or_else(|| {
            let key = string_key(name);
            crate::object::field_get_set::ic_miss::js_object_get_field_by_name_boxed(
                from.get_nanbox_f64(),
                key,
            )
        });
        let value = scope.root_nanbox_f64(value);
        let key = string_key(name);
        js_object_set_field_by_name(
            object_ptr(table.get_nanbox_f64()),
            key,
            value.get_nanbox_f64(),
        );
    }
}

/// The namespace `import()` gives for `module_name`: one object per thread.
pub(super) fn builtin_import_namespace(module_name: &str) -> f64 {
    if let Some(namespace) = crate::object::builtin_import(module_name, BuiltinImport::Namespace) {
        return namespace;
    }
    let scope = RuntimeHandleScope::new();
    let default = scope.root_nanbox_f64(require_builtin_value(module_name));
    let mut names = export_names(default.get_nanbox_f64());
    let table = scope.root_nanbox_f64(object_value(js_object_alloc(0, names.len() as u32)));
    fill(
        module_name,
        table.get_nanbox_f64(),
        default.get_nanbox_f64(),
        &names,
        true,
    );
    // `default` is in the table too: a data property of the namespace would
    // take stores, which a module namespace refuses.
    js_object_set_field_by_name(
        object_ptr(table.get_nanbox_f64()),
        string_key("default"),
        default.get_nanbox_f64(),
    );
    let at = names.partition_point(|name| name.as_str() < "default");
    names.insert(at, "default".to_string());

    let getters: crate::gc::RootedSlice = names
        .iter()
        .map(|name| {
            let key =
                scope.root_nanbox_f64(crate::value::js_nanbox_string(string_key(name) as i64));
            let getter = js_closure_alloc(
                crate::fn_info!(read_export, 0; with_declared(0), with_length(0)),
                2,
            );
            js_closure_set_capture_f64(getter, 0, table.get_nanbox_f64());
            js_closure_set_capture_f64(getter, 1, key.get_nanbox_f64());
            scope.root_nanbox_f64(js_nanbox_pointer(getter as i64))
        })
        .collect();
    let keys: Vec<*const u8> = names.iter().map(|name| name.as_ptr()).collect();
    let lengths: Vec<i32> = names.iter().map(|name| name.len() as i32).collect();
    let values: Vec<f64> = getters
        .iter()
        .map(|getter| getter.get_nanbox_f64())
        .collect();
    let namespace = crate::object::js_create_namespace(
        names.len() as i32,
        keys.as_ptr(),
        lengths.as_ptr(),
        values.as_ptr(),
        vec![1u8; names.len()].as_ptr(),
    );
    crate::object::set_builtin_import(module_name, BuiltinImport::Exports, table.get_nanbox_f64());
    crate::object::set_builtin_import(module_name, BuiltinImport::Namespace, namespace);
    namespace
}

/// `syncBuiltinESMExports()` for the namespaces above. A name the builtin has
/// lost reads `undefined`; one it gained is no export.
pub(crate) fn sync_builtin_import_namespaces() {
    for module_name in crate::object::imported_builtins() {
        let Some(table) = crate::object::builtin_import(&module_name, BuiltinImport::Exports)
        else {
            continue;
        };
        let scope = RuntimeHandleScope::new();
        let table = scope.root_nanbox_f64(table);
        let from = scope.root_nanbox_f64(require_builtin_value(&module_name));
        let names = export_names(table.get_nanbox_f64());
        fill(
            &module_name,
            table.get_nanbox_f64(),
            from.get_nanbox_f64(),
            &names,
            false,
        );
    }
}
