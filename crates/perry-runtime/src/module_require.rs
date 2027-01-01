//! Minimal `node:module.createRequire` / CommonJS `require` bridge.
//!
//! This intentionally covers Perry's deterministic native-builtin path and the
//! public function shape. Full CommonJS file/package resolution remains in the
//! compiler-side CJS wrapper and future `Module._*` work.

mod data_import;
mod file_address;

use crate::closure::{
    ClosureHeader, js_closure_alloc, js_closure_get_capture_f64, js_closure_get_capture_ptr,
    js_closure_set_capture_f64, js_closure_set_capture_ptr,
};
use crate::object::{js_object_alloc, js_object_get_field_by_name, js_object_set_field_by_name};
use crate::string::js_string_from_bytes;
use crate::value::{JSValue, TAG_FALSE, TAG_NULL, TAG_TRUE, TAG_UNDEFINED, js_nanbox_pointer};

mod import_meta_resolve;
mod import_namespace;
use import_namespace::builtin_import_namespace;
pub(crate) use import_namespace::sync_builtin_import_namespaces;

#[cfg(test)]
mod dynamic_import_tests;
#[cfg(test)]
mod resolve_path_tests;

fn undefined() -> f64 {
    f64::from_bits(TAG_UNDEFINED)
}

crate::perry_thread_local! {
    /// The process ENTRY module's own CJS `module` record — Node's
    /// `require.main` / `process.mainModule`. Set exactly once, by the entry
    /// module's own preamble (see `cjs_wrap::wrap_commonjs_with_body_offset`
    /// in the compiler), before that module's body runs any `require()` of
    /// its own — so every dependency it (transitively) requires observes
    /// this already published. Every OTHER CJS-wrapped module reads it back
    /// via [`js_get_cjs_main_module`] instead of assigning its own local
    /// `module`, which is the #10735 bug this replaces (`require.main ===
    /// module` was trivially true in every compiled CommonJS module, not
    /// just the real entry point).
    ///
    /// Stays `None` (JS `undefined`) for the lifetime of the heap when the
    /// process entry is ESM — matching Node, where a CJS module reached only
    /// via `import` from an ESM entry has `require.main === undefined`
    /// (there is no CommonJS "main" in that process).
    static CJS_MAIN_MODULE: std::cell::RefCell<Option<u64>> = const { std::cell::RefCell::new(None) };
}

/// Codegen FFI: publish the process entry module's own CJS `module` record as
/// the shared "main module". Emitted ONCE, in the entry module's preamble,
/// before its body runs any `require()` of a dependency — so every later read
/// on this heap sees it already set. First call wins (idempotent): there
/// should never be a second, but a re-entrant load must not let a later
/// module overwrite the true entry.
#[unsafe(no_mangle)]
pub extern "C" fn js_set_cjs_main_module(module_value: f64) {
    CJS_MAIN_MODULE.with(|slot| {
        let mut slot = slot.borrow_mut();
        if slot.is_none() {
            *slot = Some(module_value.to_bits());
        }
    });
}

/// Codegen FFI: `require.main` for a NON-entry CJS module — the value
/// [`js_set_cjs_main_module`] published, or JS `undefined` if this heap's
/// process entry never called it (an ESM entry, or a heap whose entry point
/// was never CommonJS-wrapped).
#[unsafe(no_mangle)]
pub extern "C" fn js_get_cjs_main_module() -> f64 {
    CJS_MAIN_MODULE.with(|slot| slot.borrow().map(f64::from_bits).unwrap_or_else(undefined))
}

/// Codegen FFI: the CommonJS support module's one handoff, run before any
/// CommonJS module body (every wrapped module imports the support module
/// first). `cache` is the program's `require.cache` (a compiler-owned object
/// whose keys are the graph's module paths); `main` is the entry's record, or
/// `undefined` when the entry is not CommonJS (an ESM entry: `require.main`
/// stays `undefined`, as in Node). From here on `Module._cache`,
/// `createRequire().cache` and `process.mainModule` are these objects.
/// Returns `require.extensions`.
#[unsafe(no_mangle)]
pub extern "C" fn js_cjs_install(cache: f64, main: f64) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let main = scope.root_nanbox_f64(main);
    crate::object::install_module_cjs_cache_value(cache);
    if !JSValue::from_bits(main.get_nanbox_f64().to_bits()).is_undefined() {
        js_set_cjs_main_module(main.get_nanbox_f64());
    }
    crate::object::module_cjs_extensions_value()
}

/// GC root scanner for [`CJS_MAIN_MODULE`]: a raw heap pointer cached outside
/// any shadow frame, so a collection must mark it like any other mutable
/// root. Registered in `gc::gc_init` beside
/// `scan_module_path_roots_mut`.
pub fn scan_cjs_main_module_root_mut(visitor: &mut crate::gc::RuntimeRootVisitor<'_>) {
    CJS_MAIN_MODULE.with(|slot| {
        if let Some(bits) = slot.borrow_mut().as_mut() {
            visitor.visit_nanbox_u64_slot(bits);
        }
    });
}

#[cfg(test)]
mod cjs_main_module_tests {
    use super::*;

    // Each `#[test]` fn runs on its own harness-spawned thread, so
    // `CJS_MAIN_MODULE` (thread-local) starts fresh here regardless of test
    // execution order — no explicit reset needed.

    #[test]
    fn defaults_to_undefined_when_no_entry_has_published() {
        assert_eq!(js_get_cjs_main_module().to_bits(), TAG_UNDEFINED);
    }

    #[test]
    fn published_value_reads_back_identically() {
        let entry_module = string_value("entry-module-marker");
        js_set_cjs_main_module(entry_module);
        assert_eq!(js_get_cjs_main_module().to_bits(), entry_module.to_bits());
    }

    #[test]
    fn first_publication_wins_a_later_call_cannot_overwrite_it() {
        let first = string_value("first-entry");
        let second = string_value("second-entry-should-be-ignored");
        js_set_cjs_main_module(first);
        js_set_cjs_main_module(second);
        assert_eq!(js_get_cjs_main_module().to_bits(), first.to_bits());
    }
}

/// Test-only accessors used from `gc::tests::cjs_main_module` (a sibling
/// module tree that cannot see `cjs_main_module_tests`'s items, and needs
/// its own file to reach `CopyingNurseryTestGuard` -- see that file for why).
#[cfg(test)]
pub(crate) fn test_cjs_main_module_bits() -> Option<u64> {
    CJS_MAIN_MODULE.with(|s| *s.borrow())
}

fn null() -> f64 {
    f64::from_bits(TAG_NULL)
}

fn string_value(value: &str) -> f64 {
    let ptr = js_string_from_bytes(value.as_ptr(), value.len() as u32);
    f64::from_bits(JSValue::string_ptr(ptr).bits())
}

fn object_value(obj: *mut crate::object::ObjectHeader) -> f64 {
    f64::from_bits(JSValue::object_ptr(obj as *mut u8).bits())
}

fn set_field(obj: *mut crate::object::ObjectHeader, name: &str, value: f64) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let obj_handle = scope.root_raw_mut_ptr(obj);
    let value_handle = scope.root_nanbox_f64(value);
    let key = js_string_from_bytes(name.as_ptr(), name.len() as u32);
    obj_handle.with_mut_ptr(|obj: *mut crate::object::ObjectHeader| {
        js_object_set_field_by_name(obj, key, value_handle.get_nanbox_f64());
    });
}

/// `set_field` for an object still named only by its handle. The raw address
/// never gets bound at the call site, so the rooting ratchet has nothing to
/// count and no copy can outlive a collection; `set_field` re-roots the
/// pointer it is handed before allocating the key.
fn set_field_rooted(handle: &crate::gc::RuntimeHandle<'_>, name: &str, value: f64) {
    handle.with_mut_ptr(|obj: *mut crate::object::ObjectHeader| set_field(obj, name, value));
}

fn set_closure_prop(closure: *mut ClosureHeader, name: &str, value: f64) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let closure_handle = scope.root_raw_mut_ptr(closure);
    let value_handle = scope.root_nanbox_f64(value);
    closure_handle.with_mut_ptr(|closure: *mut ClosureHeader| {
        crate::closure::closure_set_dynamic_prop(
            closure as usize,
            name,
            value_handle.get_nanbox_f64(),
        );
    });
}

/// `info` records the body's declared arity and `.length` (`length`).
fn named_closure(
    info: *const crate::closure::JsFunctionInfo,
    length: u32,
    name: &str,
) -> (*mut ClosureHeader, f64) {
    let closure = js_closure_alloc(info, 1);
    let scope = crate::gc::RuntimeHandleScope::new();
    let closure_handle = scope.root_raw_mut_ptr(closure);
    closure_handle.with_mut_ptr(|closure: *mut ClosureHeader| {
        crate::object::set_bound_native_closure_name(closure, name);
        crate::object::set_builtin_closure_length(closure as usize, length);
    });
    closure_handle
        .with_mut_ptr(|closure: *mut ClosureHeader| (closure, js_nanbox_pointer(closure as i64)))
}

fn value_to_string(value: f64, arg_name: &str) -> String {
    let jv = JSValue::from_bits(value.to_bits());
    let mut sso = [0u8; crate::value::SHORT_STRING_MAX_LEN];
    let Some(bytes) = (unsafe { crate::string::js_string_key_bytes(jv, &mut sso) }) else {
        let message = format!(
            "The \"{}\" argument must be of type string. Received {}",
            arg_name,
            crate::fs::validate::describe_received(value)
        );
        crate::fs::validate::throw_type_error_with_code(&message, "ERR_INVALID_ARG_TYPE");
    };
    String::from_utf8_lossy(bytes).into_owned()
}

fn throw_invalid_value(arg_name: &str, value: f64) -> ! {
    let message = format!(
        "The argument '{}' is invalid. Received {}",
        arg_name,
        crate::fs::validate::describe_received(value)
    );
    crate::fs::validate::throw_type_error_with_code(&message, "ERR_INVALID_ARG_VALUE")
}

fn validate_create_require_base(filename_or_url: f64) {
    let jv = JSValue::from_bits(filename_or_url.to_bits());
    if jv.is_any_string() {
        let mut sso = [0u8; crate::value::SHORT_STRING_MAX_LEN];
        let Some(bytes) = (unsafe { crate::string::js_string_key_bytes(jv, &mut sso) }) else {
            throw_invalid_value("filename", filename_or_url);
        };
        let s = String::from_utf8_lossy(bytes);
        // As `path.isAbsolute`: on Windows a path without a drive counts too.
        if s.starts_with("file:") || std::path::Path::new(s.as_ref()).has_root() {
            return;
        }
        throw_invalid_value("filename", filename_or_url);
    }
    if crate::module_require::file_url_text::module_base_to_path(filename_or_url).is_some() {
        return;
    }
    throw_invalid_value("filename", filename_or_url);
}

/// #6651: both resolvers share the Node inventory plus Perry's explicit builtin
/// extensions, including the `node:` normalization and the scheme-only / `_`-internal
/// carve-outs, so a builtin that is statically importable is never rejected here as
/// "package/file".
fn supported_require_builtin(specifier: &str) -> Option<&str> {
    crate::process::supported_builtin_module_name(specifier)
}

fn resolve_builtin(specifier: &str) -> Option<&str> {
    supported_require_builtin(specifier).map(|_| specifier)
}

fn require_builtin_value(module_name: &str) -> f64 {
    // #6651: shared routing with `process.getBuiltinModule` — submodule-spec
    // modules (diagnostics_channel, timers/promises, fs/promises, …) resolve
    // through the node_submodules registry, the rest through the native-module
    // namespace.
    crate::process::builtin_module_value(module_name)
}

fn throw_module_not_found(specifier: &str) -> ! {
    let message = format!("Cannot find module '{}'", specifier);
    crate::fs::validate::throw_error_with_code(&message, "MODULE_NOT_FOUND")
}

fn throw_require_module_not_found(specifier: &str, base: &std::path::Path) -> ! {
    let message = format!("Cannot find module '{specifier}'");
    let msg = js_string_from_bytes(message.as_ptr(), message.len() as u32);
    crate::node_submodules::register_error_code_pub(msg, "MODULE_NOT_FOUND");
    let base = base.to_string_lossy();
    let error = crate::error::CoreError::error(msg).with_own_string_array("requireStack", &[&base]);
    crate::exception::throw_core(error)
}

fn throw_package_path_not_exported(specifier: &str) -> ! {
    let message = format!("Package subpath '{specifier}' is not defined by \"exports\"");
    crate::fs::validate::throw_error_with_code(&message, "ERR_PACKAGE_PATH_NOT_EXPORTED")
}

#[derive(Clone, Copy)]
enum ResolveError {
    NotFound,
    NotExported,
}

fn require_base_dir(closure: *const ClosureHeader) -> std::path::PathBuf {
    let path = std::path::PathBuf::from(require_base_filename(closure));
    path.parent()
        .unwrap_or_else(|| std::path::Path::new("."))
        .to_path_buf()
}

fn require_base_filename(closure: *const ClosureHeader) -> String {
    if closure.is_null() {
        return crate::agent_state::cwd()
            .unwrap_or_else(|_| std::path::PathBuf::from("."))
            .join("__perry_ambient.cjs")
            .to_string_lossy()
            .into_owned();
    }
    value_to_string(js_closure_get_capture_f64(closure, 0), "filename")
}

// Compiled modules remain resolvable after their build tree is removed. Keep
// host realpath/symlink behavior when a file exists, and normalize only absent
// absolute candidates before consulting the registry (#11448).
fn resolve_file_candidate(path: &std::path::Path) -> Option<std::path::PathBuf> {
    if path.extension().and_then(|ext| ext.to_str()) == Some("node")
        && let Some(payload) =
            crate::node_api_host::hooks::resolve_addon_request(&path.to_string_lossy())
    {
        return Some(payload);
    }
    if path.is_file() {
        return Some(crate::fs::real_path(path).unwrap_or_else(|_| path.to_path_buf()));
    }
    if !path.has_root() {
        return None;
    }
    let mut normalized = std::path::PathBuf::new();
    for component in path.components() {
        match component {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                normalized.pop();
            }
            component => normalized.push(component.as_os_str()),
        }
    }
    if cfg!(windows) && !path.is_absolute() {
        // A root without a drive is the one of `--source-root`, baked with `/`.
        normalized = normalized.to_string_lossy().replace('\\', "/").into();
    }
    MODULE_PATH_REGISTRY
        .with(|registry| registry.contains_registered(&normalized.to_string_lossy()))
        .then_some(normalized)
}

fn resolve_file(path: &std::path::Path) -> Option<std::path::PathBuf> {
    if crate::embedded::is_virtual_path(&path.to_string_lossy()) {
        // Virtual files do not exist on disk. Normalize lexical components
        // without canonicalize/stat, and never fall through to the host FS.
        let mut normalized = std::path::PathBuf::new();
        for component in path.components() {
            match component {
                std::path::Component::CurDir => {}
                std::path::Component::ParentDir => {
                    normalized.pop();
                }
                component => normalized.push(component.as_os_str()),
            }
        }
        // A virtual path has `/` on every system.
        let key = normalized.to_string_lossy().replace('\\', "/");
        return (crate::embedded::is_virtual_path(&key)
            && crate::embedded::lookup_text_module(&key).is_some())
        .then(|| std::path::PathBuf::from(key));
    }
    if let Some(found) = resolve_file_candidate(path) {
        return Some(found);
    }
    for ext in ["js", "json", "node"] {
        let mut candidate = path.as_os_str().to_os_string();
        candidate.push(".");
        candidate.push(ext);
        let candidate = std::path::PathBuf::from(candidate);
        if let Some(found) = resolve_file_candidate(&candidate) {
            return Some(found);
        }
    }
    if path.is_dir()
        && let Ok(text) = std::fs::read_to_string(path.join("package.json"))
        && let Ok(manifest) = serde_json::from_str::<serde_json::Value>(&text)
        && let Some(main) = manifest.get("main").and_then(|v| v.as_str())
        && let Some(found) = resolve_file(&path.join(main))
    {
        return Some(found);
    }
    // A compiled directory index has no host directory after relocation.
    for ext in ["js", "json", "node", "cjs"] {
        if let Some(found) = resolve_file_candidate(&path.join(format!("index.{ext}"))) {
            return Some(found);
        }
    }
    None
}

fn package_parts(specifier: &str) -> (&str, Option<&str>) {
    if specifier.starts_with('@') {
        let mut parts = specifier.splitn(3, '/');
        let scope = parts.next().unwrap_or(specifier);
        let name = parts.next().unwrap_or("");
        let package_len = scope.len() + 1 + name.len();
        (&specifier[..package_len.min(specifier.len())], parts.next())
    } else {
        specifier
            .split_once('/')
            .map_or((specifier, None), |(p, s)| (p, Some(s)))
    }
}

/// A request naming a file from the directory of the module that asks. On
/// Windows Node also takes a backslash after the dots.
fn is_relative_request(specifier: &str) -> bool {
    let rest = specifier.strip_prefix("..").or(specifier.strip_prefix('.'));
    rest.is_some_and(|rest| rest.starts_with('/') || (cfg!(windows) && rest.starts_with('\\')))
}

/// A request naming a file by absolute path (`/x`, or `C:\x` on Windows).
fn is_absolute_request(specifier: &str) -> bool {
    specifier.starts_with('/') || std::path::Path::new(specifier).is_absolute()
}

crate::perry_thread_local! {
    /// The file each request resolved to, by the directory of the module that
    /// asked. Node keeps the same answers (lib/internal/modules/cjs/loader.js,
    /// `Module._pathCache`): only a request that found a file, for the life of
    /// the thread, whatever happens to the file or to `require.cache`.
    static RESOLVED_REQUESTS: std::cell::RefCell<ResolvedRequests> =
        std::cell::RefCell::new(ResolvedRequests::new());
}
type ResolvedRequests = std::collections::HashMap<
    std::path::PathBuf,
    std::collections::HashMap<String, std::path::PathBuf>,
>;

/// The file `specifier` names for a module in `base`. It is looked up on disk
/// at the first request only.
fn resolve_request(
    base: &std::path::Path,
    specifier: &str,
) -> Result<std::path::PathBuf, ResolveError> {
    // An absolute path names the same file for every module.
    let dir = if is_absolute_request(specifier) {
        std::path::Path::new("")
    } else {
        base
    };
    let known = RESOLVED_REQUESTS.with(|known| {
        known
            .borrow()
            .get(dir)
            .and_then(|by| by.get(specifier).cloned())
    });
    if let Some(path) = known {
        return Ok(path);
    }
    let path = find_request(base, specifier)?;
    RESOLVED_REQUESTS.with(|known| {
        known
            .borrow_mut()
            .entry(dir.to_path_buf())
            .or_default()
            .insert(specifier.to_owned(), path.clone());
    });
    Ok(path)
}

fn find_request(
    base: &std::path::Path,
    specifier: &str,
) -> Result<std::path::PathBuf, ResolveError> {
    if crate::embedded::is_virtual_path(specifier) {
        return resolve_file(std::path::Path::new(specifier)).ok_or(ResolveError::NotFound);
    }
    if is_absolute_request(specifier) {
        return resolve_file(std::path::Path::new(specifier)).ok_or(ResolveError::NotFound);
    }
    if is_relative_request(specifier) {
        return resolve_file(&base.join(specifier)).ok_or(ResolveError::NotFound);
    }
    if let Some(payload) = crate::node_api_host::hooks::resolve_addon_request(specifier) {
        return Ok(payload);
    }
    let (package, subpath) = package_parts(specifier);
    for ancestor in base.ancestors() {
        let package_dir = ancestor.join("node_modules").join(package);
        if !package_dir.is_dir() {
            continue;
        }
        if let Ok(text) = std::fs::read_to_string(package_dir.join("package.json"))
            && let Ok(manifest) = serde_json::from_str::<serde_json::Value>(&text)
        {
            if let Some(exports) = package_exports::manifest_exports(&text) {
                let key = subpath
                    .map(|s| format!("./{s}"))
                    .unwrap_or_else(|| ".".into());
                let target = package_exports::resolve_require(&exports, &key)
                    .ok_or(ResolveError::NotExported)?;
                return resolve_file(&package_dir.join(target)).ok_or(ResolveError::NotFound);
            }
            if let Some(subpath) = subpath {
                return resolve_file(&package_dir.join(subpath)).ok_or(ResolveError::NotFound);
            }
            if let Some(main) = manifest.get("main").and_then(|v| v.as_str())
                && let Some(found) = resolve_file(&package_dir.join(main))
            {
                return Ok(found);
            }
        }
        return resolve_file(&package_dir).ok_or(ResolveError::NotFound);
    }
    addon_package_module(base, specifier).ok_or(ResolveError::NotFound)
}

/// The module of an addon package whose directory is not on this machine. The
/// nearest copy wins, as on disk; an isolated store (pnpm) keeps the package
/// outside every directory above `base`, and there the only copy is the one.
fn addon_package_module(base: &std::path::Path, specifier: &str) -> Option<std::path::PathBuf> {
    let module = crate::node_api_host::hooks::module_of_request(specifier)?;
    let tail = std::path::Path::new("node_modules").join(module);
    base.ancestors()
        .find_map(|ancestor| resolve_file_candidate(&ancestor.join(&tail)))
        .or_else(|| MODULE_PATH_REGISTRY.with(|registry| registry.only_path_ending(&tail)))
}

fn object_ptr(value: f64) -> *mut crate::object::ObjectHeader {
    crate::value::js_nanbox_get_pointer(value) as *mut crate::object::ObjectHeader
}

fn cached_record(cache: f64, filename: &str) -> Option<(f64, f64)> {
    let scope = crate::gc::RuntimeHandleScope::new();
    let cache_handle = scope.root_nanbox_f64(cache);
    let key = js_string_from_bytes(filename.as_ptr(), filename.len() as u32);
    let record = js_object_get_field_by_name(object_ptr(cache_handle.get_nanbox_f64()), key);
    if record.is_undefined() {
        return None;
    }
    let record_handle = scope.root_nanbox_f64(f64::from_bits(record.bits()));
    let exports_key = js_string_from_bytes(b"exports".as_ptr(), 7);
    let exports = f64::from_bits(
        js_object_get_field_by_name(object_ptr(record_handle.get_nanbox_f64()), exports_key).bits(),
    );
    Some((record_handle.get_nanbox_f64(), exports))
}

fn cache_exports(cache: f64, filename: &str, exports: f64) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let cache_handle = scope.root_nanbox_f64(cache);
    let exports_handle = scope.root_nanbox_f64(exports);
    let record = js_object_alloc(0, 5);
    let record_handle = scope.root_raw_mut_ptr(record);
    let id = string_value(filename);
    set_field_rooted(&record_handle, "id", id);
    let filename_value = string_value(filename);
    set_field_rooted(&record_handle, "filename", filename_value);
    set_field_rooted(&record_handle, "exports", exports_handle.get_nanbox_f64());
    set_field_rooted(
        &record_handle,
        "loaded",
        f64::from_bits(crate::value::TAG_TRUE),
    );
    let children = crate::array::js_array_alloc_with_length(0);
    let children_handle = scope.root_raw_mut_ptr(children);
    let children_value =
        children_handle.with_mut_ptr(|children: *mut crate::array::ArrayHeader| {
            f64::from_bits(JSValue::array_ptr(children).bits())
        });
    set_field_rooted(&record_handle, "children", children_value);
    let key = js_string_from_bytes(filename.as_ptr(), filename.len() as u32);
    let record_value =
        record_handle.with_mut_ptr(|record: *mut crate::object::ObjectHeader| object_value(record));
    js_object_set_field_by_name(object_ptr(cache_handle.get_nanbox_f64()), key, record_value);
    record_value
}

fn cjs_record_exports(value: f64) -> Option<f64> {
    let jv = JSValue::from_bits(value.to_bits());
    if !jv.is_pointer() {
        return None;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let record_handle = scope.root_nanbox_f64(value);
    let marker_key = js_string_from_bytes(b"__perry_cjs_record".as_ptr(), 18);
    let record = object_ptr(record_handle.get_nanbox_f64());
    let marker = js_object_get_field_by_name(record, marker_key);
    if !marker.is_bool() || !marker.as_bool() {
        return None;
    }
    let exports_key = js_string_from_bytes(b"exports".as_ptr(), 7);
    let exports = f64::from_bits(
        js_object_get_field_by_name(object_ptr(record_handle.get_nanbox_f64()), exports_key).bits(),
    );
    Some(exports)
}

fn cjs_record_field(value: f64, name: &str) -> Option<f64> {
    cjs_record_exports(value)?;
    let scope = crate::gc::RuntimeHandleScope::new();
    let record_handle = scope.root_nanbox_f64(value);
    let key = js_string_from_bytes(name.as_ptr(), name.len() as u32);
    Some(f64::from_bits(
        js_object_get_field_by_name(object_ptr(record_handle.get_nanbox_f64()), key).bits(),
    ))
}

fn is_closure_value(value: f64) -> bool {
    JSValue::from_bits(value.to_bits()).is_pointer()
        && crate::closure::is_closure_ptr(crate::value::js_nanbox_get_pointer(value) as usize)
}

/// The factory a CommonJS wrapper handed over with its partial publication
/// (the path entry keeps it, never a property): a reload after
/// `delete require.cache[path]` runs it again.
fn path_module_factory(path: &str) -> Option<f64> {
    let key = module_lookup_key(path);
    MODULE_PATH_REGISTRY
        .with(|registry| registry.factory(&key))
        .map(f64::from_bits)
        .filter(|factory| is_closure_value(*factory))
}

/// The value a completed path module published, WITHOUT triggering a deferred
/// initializer. `js_require_path_module` is the initializing read; this is the
/// "did it already run?" read that `require()` needs before it decides to run
/// one.
fn registered_path_module_value(path: &str) -> Option<f64> {
    let key = module_lookup_key(path);
    MODULE_PATH_REGISTRY
        .with(|registry| registry.published_exports(&key))
        .map(f64::from_bits)
}

/// Generated wrappers publish the module RECORD at both the partial and final
/// boundaries. Read its current exports so replacements made before a cycle
/// re-entry are visible. Bare values remain supported for other publishers.
fn path_module_exports(bits: u64) -> f64 {
    let value = f64::from_bits(bits);
    cjs_record_exports(value).unwrap_or(value)
}

fn link_parent(cache: f64, record: f64, parent_filename: &str) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let cache_handle = scope.root_nanbox_f64(cache);
    let record_handle = scope.root_nanbox_f64(record);
    let parent_key = js_string_from_bytes(b"parent".as_ptr(), 6);
    let existing =
        js_object_get_field_by_name(object_ptr(record_handle.get_nanbox_f64()), parent_key);
    if !existing.is_undefined() {
        return;
    }
    let cache_key = js_string_from_bytes(parent_filename.as_ptr(), parent_filename.len() as u32);
    let cached_parent =
        js_object_get_field_by_name(object_ptr(cache_handle.get_nanbox_f64()), cache_key);
    let parent = scope.root_nanbox_f64(if cached_parent.is_undefined() {
        let parent = js_object_alloc(0, 2);
        let parent_handle = scope.root_raw_mut_ptr(parent);
        let id = string_value(parent_filename);
        set_field_rooted(&parent_handle, "id", id);
        let children = scope.root_nanbox_f64(f64::from_bits(
            JSValue::array_ptr(crate::array::js_array_alloc_with_length(0)).bits(),
        ));
        set_field_rooted(&parent_handle, "children", children.get_nanbox_f64());
        parent_handle.with_mut_ptr(|parent: *mut crate::object::ObjectHeader| object_value(parent))
    } else {
        f64::from_bits(cached_parent.bits())
    });
    set_field(
        object_ptr(record_handle.get_nanbox_f64()),
        "parent",
        parent.get_nanbox_f64(),
    );
    let children_key = js_string_from_bytes(b"children".as_ptr(), 8);
    let children = js_object_get_field_by_name(object_ptr(parent.get_nanbox_f64()), children_key);
    let mut children_ptr = if children.is_pointer() {
        let ptr = children.as_pointer::<u8>();
        if unsafe { crate::value::addr_class::try_read_gc_header(ptr as usize) }
            .is_some_and(|header| crate::gc_type_is_array!(header.obj_type))
        {
            ptr as *mut crate::array::ArrayHeader
        } else {
            std::ptr::null_mut()
        }
    } else {
        std::ptr::null_mut()
    };
    if children_ptr.is_null() {
        let children = scope.root_nanbox_f64(f64::from_bits(
            JSValue::array_ptr(crate::array::js_array_alloc_with_length(0)).bits(),
        ));
        js_object_set_field_by_name(
            object_ptr(parent.get_nanbox_f64()),
            children_key,
            children.get_nanbox_f64(),
        );
        children_ptr = crate::value::js_nanbox_get_pointer(children.get_nanbox_f64())
            as *mut crate::array::ArrayHeader;
    }
    if crate::array::js_array_includes_f64(children_ptr, record_handle.get_nanbox_f64()) == 0 {
        let children_ptr =
            crate::array::js_array_push_f64(children_ptr, record_handle.get_nanbox_f64());
        js_object_set_field_by_name(
            object_ptr(parent.get_nanbox_f64()),
            children_key,
            f64::from_bits(JSValue::array_ptr(children_ptr).bits()),
        );
    }
}

struct PendingRequireParentGuard;

impl Drop for PendingRequireParentGuard {
    fn drop(&mut self) {
        PENDING_REQUIRE_PARENT.with(|pending| {
            pending.borrow_mut().take();
        });
    }
}

fn require_path(path: &std::path::Path, parent_filename: &str) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    // `Module._cache`: the program's `require.cache` from program start (the
    // CommonJS support module initializes first, `init_order`), the object
    // the module stores its record in during the load below.
    let cache_handle = scope.root_nanbox_f64(crate::object::module_cjs_cache_value());
    let filename = path.to_string_lossy();
    if let Some((record, exports)) = cached_record(cache_handle.get_nanbox_f64(), &filename) {
        let exports_handle = scope.root_nanbox_f64(exports);
        link_parent(cache_handle.get_nanbox_f64(), record, parent_filename);
        return exports_handle.get_nanbox_f64();
    }
    if let Some(exports) = (path.extension().and_then(|ext| ext.to_str()) == Some("node"))
        .then(|| crate::node_api_host::hooks::load_addon(&filename))
        .flatten()
    {
        let exports = scope.root_nanbox_f64(exports);
        let record = cache_exports(
            cache_handle.get_nanbox_f64(),
            &filename,
            exports.get_nanbox_f64(),
        );
        link_parent(cache_handle.get_nanbox_f64(), record, parent_filename);
        return exports.get_nanbox_f64();
    }
    let mut ran = false;
    let mut registered = registered_path_module_value(&filename).unwrap_or_else(|| {
        ran = true;
        PENDING_REQUIRE_PARENT.with(|pending| {
            *pending.borrow_mut() = Some(parent_filename.to_string());
        });
        let _pending_parent_guard = PendingRequireParentGuard;
        let result = js_require_path_module(string_value(&filename));
        registered_path_module_value(&filename).unwrap_or(result)
    });
    if let Some((record, exports)) = cached_record(cache_handle.get_nanbox_f64(), &filename) {
        link_parent(cache_handle.get_nanbox_f64(), record, parent_filename);
        run_custom_extension(path, record, &filename);
        return exports;
    }
    // Not when this call ran the body: that run removed its own entry.
    let loaded = cjs_record_field(registered, "loaded").is_some_and(|loaded| {
        JSValue::from_bits(loaded.to_bits()).is_bool()
            && JSValue::from_bits(loaded.to_bits()).as_bool()
    });
    if loaded && !ran {
        if let Some(factory) = path_module_factory(&filename) {
            if let Err(error) = failed_evaluation::rerun(&module_lookup_key(&filename), factory) {
                crate::exception::rethrow_caught(error)
            }
            if let Some((record, cached)) = cached_record(cache_handle.get_nanbox_f64(), &filename)
            {
                link_parent(cache_handle.get_nanbox_f64(), record, parent_filename);
                run_custom_extension(path, record, &filename);
                return cached;
            }
            // A CommonJS module that removed its own entry while it ran, or
            // a JSON module (it stores none). Every factory publishes the
            // record it makes, so the registry answers the new one: never a
            // record of the runtime's making under the name of a compiled
            // module (wpfacts rule CJS-FRESH-KEY).
        }
        registered = registered_path_module_value(&filename).unwrap_or(registered);
    }
    let registered_handle = scope.root_nanbox_f64(registered);
    let exports = if let Some(exports) = cjs_record_exports(registered_handle.get_nanbox_f64()) {
        exports
    } else if !JSValue::from_bits(registered_handle.get_nanbox_f64().to_bits()).is_undefined() {
        registered_handle.get_nanbox_f64()
    } else if let Some(bytes) = crate::embedded::lookup_text_module(&filename) {
        let text = js_string_from_bytes(bytes.as_ptr(), bytes.len() as u32);
        f64::from_bits(JSValue::string_ptr(text).bits())
    } else if path.extension().and_then(|e| e.to_str()) == Some("json") {
        js_require_json_disk(string_value(&filename))
    } else {
        if JSValue::from_bits(registered_handle.get_nanbox_f64().to_bits()).is_undefined() {
            throw_module_not_found(&filename);
        }
        registered_handle.get_nanbox_f64()
    };
    let exports_handle = scope.root_nanbox_f64(exports);
    let record = if cjs_record_exports(registered_handle.get_nanbox_f64()).is_some() {
        let key = js_string_from_bytes(filename.as_ptr(), filename.len() as u32);
        js_object_set_field_by_name(
            object_ptr(cache_handle.get_nanbox_f64()),
            key,
            registered_handle.get_nanbox_f64(),
        );
        registered_handle.get_nanbox_f64()
    } else {
        cache_exports(
            cache_handle.get_nanbox_f64(),
            &filename,
            exports_handle.get_nanbox_f64(),
        )
    };
    let record_handle = scope.root_nanbox_f64(record);
    if cjs_record_exports(record_handle.get_nanbox_f64()).is_some() {
        set_field(
            object_ptr(record_handle.get_nanbox_f64()),
            "loaded",
            f64::from_bits(crate::value::TAG_TRUE),
        );
    }
    link_parent(
        cache_handle.get_nanbox_f64(),
        record_handle.get_nanbox_f64(),
        parent_filename,
    );
    run_custom_extension(path, record_handle.get_nanbox_f64(), &filename);
    exports_handle.get_nanbox_f64()
}

fn run_custom_extension(path: &std::path::Path, record: f64, filename: &str) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let record_handle = scope.root_nanbox_f64(record);
    if let Some(extension) = path.extension().and_then(|e| e.to_str()) {
        let extension = format!(".{extension}");
        if !matches!(extension.as_str(), ".js" | ".json" | ".node" | ".cjs") {
            let extensions_handle =
                scope.root_nanbox_f64(crate::object::module_cjs_extensions_value());
            let key = js_string_from_bytes(extension.as_ptr(), extension.len() as u32);
            let handler =
                js_object_get_field_by_name(object_ptr(extensions_handle.get_nanbox_f64()), key);
            if !handler.is_undefined() && !handler.is_null() {
                let handler_handle = scope.root_nanbox_f64(f64::from_bits(handler.bits()));
                let handler_ptr =
                    crate::value::js_nanbox_get_pointer(handler_handle.get_nanbox_f64()) as usize;
                if !handler.is_pointer() || !crate::closure::is_closure_ptr(handler_ptr) {
                    crate::process::module_throw_plain_type_error(
                        "Module._extensions[extension] is not a function",
                    );
                }
                let filename_value = string_value(filename);
                crate::closure::js_closure_call2(
                    handler_ptr as *mut ClosureHeader,
                    crate::closure::plain_call_receiver(),
                    record_handle.get_nanbox_f64(),
                    filename_value,
                );
            }
        }
    }
}

extern "C" fn require_thunk(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    id: f64,
) -> f64 {
    let specifier = value_to_string(id, "id");
    if specifier.is_empty() {
        let message = "The argument 'id' must be a non-empty string";
        crate::fs::validate::throw_type_error_with_code(message, "ERR_INVALID_ARG_VALUE");
    }
    if let Some(module_name) = supported_require_builtin(&specifier) {
        return require_builtin_value(module_name);
    }
    let base = require_base_dir(closure);
    let parent_filename = require_base_filename(closure);
    match resolve_request(&base, &specifier) {
        Ok(path) => require_path(&path, &parent_filename),
        Err(ResolveError::NotExported) => throw_package_path_not_exported(&specifier),
        Err(ResolveError::NotFound) => throw_require_module_not_found(&specifier, &base),
    }
}

// `require.resolve(request, options)` and `require.resolve.paths(request)`
// (the closures `make_require` installs) declare what their bodies do
// (`%RequireResolve%`, `%RequireResolve%.paths`): a string check on the
// request (`value_to_string`: a non-string throws, no program code runs),
// then a string, or `null` / a fresh array of strings; a request that
// does not resolve throws the runtime Error. Neither reads `this`.
pub(crate) extern "C" fn resolve_thunk(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    request: f64,
    _options: f64,
) -> f64 {
    let specifier = value_to_string(request, "request");
    if let Some(resolved) = resolve_builtin(&specifier) {
        return string_value(resolved);
    }
    let base = require_base_dir(closure);
    match resolve_request(&base, &specifier) {
        Ok(path) => string_value(&path.to_string_lossy()),
        Err(ResolveError::NotExported) => throw_package_path_not_exported(&specifier),
        Err(ResolveError::NotFound) => throw_require_module_not_found(&specifier, &base),
    }
}

pub(crate) extern "C" fn resolve_paths_thunk(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    request: f64,
) -> f64 {
    let specifier = value_to_string(request, "request");
    if supported_require_builtin(&specifier).is_some() {
        return null();
    }
    let base = require_base_dir(closure);
    let paths: Vec<_> = if is_relative_request(&specifier) {
        vec![base.to_string_lossy().into_owned()]
    } else {
        base.ancestors()
            .map(|dir| dir.join("node_modules").to_string_lossy().into_owned())
            .collect()
    };
    let scope = crate::gc::RuntimeHandleScope::new();
    let arr = crate::array::js_array_alloc_with_length(paths.len() as u32);
    let arr_handle = scope.root_raw_mut_ptr(arr);
    for (index, path) in paths.iter().enumerate() {
        let path_value = string_value(path);
        arr_handle.with_mut_ptr(|arr: *mut crate::array::ArrayHeader| {
            crate::array::js_array_set_f64(arr, index as u32, path_value);
        });
    }
    arr_handle.with_mut_ptr(|arr: *mut crate::array::ArrayHeader| {
        f64::from_bits(JSValue::array_ptr(arr).bits())
    })
}

fn make_require(base: f64, main_value: f64) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let base_handle = scope.root_nanbox_f64(base);
    let main_handle = scope.root_nanbox_f64(main_value);
    let (_, paths_value) = named_closure(
        crate::fn_info!(#[realm(realm_decl! { "%RequireResolve%.paths", provider = closure, effects = { stores(fresh); returns(prim(null) | fresh(Array.prototype, elems = [prim(str)])) } })] export crate::module_require::resolve_paths_thunk, 1; with_declared(1), with_length(1)),
        1,
        "paths",
    );
    let paths_handle = scope.root_nanbox_f64(paths_value);
    js_closure_set_capture_f64(
        object_ptr(paths_handle.get_nanbox_f64()) as *mut ClosureHeader,
        0,
        base_handle.get_nanbox_f64(),
    );
    let (_, resolve_value) = named_closure(
        crate::fn_info!(#[realm(realm_decl! { "%RequireResolve%", provider = closure, members = { paths, attrs = writable | enumerable | configurable; }, effects = { stores(fresh); returns(prim(str)) } })] export crate::module_require::resolve_thunk, 2; with_declared(2), with_length(2)),
        2,
        "resolve",
    );
    let resolve_handle = scope.root_nanbox_f64(resolve_value);
    js_closure_set_capture_f64(
        object_ptr(resolve_handle.get_nanbox_f64()) as *mut ClosureHeader,
        0,
        base_handle.get_nanbox_f64(),
    );
    set_closure_prop(
        object_ptr(resolve_handle.get_nanbox_f64()) as *mut ClosureHeader,
        "paths",
        paths_handle.get_nanbox_f64(),
    );
    let resolve_prototype = scope.root_nanbox_f64(object_value(js_object_alloc(0, 0)));
    set_closure_prop(
        object_ptr(resolve_handle.get_nanbox_f64()) as *mut ClosureHeader,
        "prototype",
        resolve_prototype.get_nanbox_f64(),
    );

    let cache_handle = scope.root_nanbox_f64(crate::object::module_cjs_cache_value());
    let extensions_handle = scope.root_nanbox_f64(crate::object::module_cjs_extensions_value());

    let (_, require_value) = named_closure(
        crate::fn_info!(require_thunk, 1; with_declared(1), with_length(1)),
        1,
        "require",
    );
    let require_handle = scope.root_nanbox_f64(require_value);
    js_closure_set_capture_f64(
        object_ptr(require_handle.get_nanbox_f64()) as *mut ClosureHeader,
        0,
        base_handle.get_nanbox_f64(),
    );
    let require_ptr = || object_ptr(require_handle.get_nanbox_f64()) as *mut ClosureHeader;
    set_closure_prop(require_ptr(), "resolve", resolve_handle.get_nanbox_f64());
    set_closure_prop(require_ptr(), "cache", cache_handle.get_nanbox_f64());
    set_closure_prop(
        require_ptr(),
        "extensions",
        extensions_handle.get_nanbox_f64(),
    );
    set_closure_prop(require_ptr(), "main", main_handle.get_nanbox_f64());
    let require_prototype = scope.root_nanbox_f64(object_value(js_object_alloc(0, 0)));
    set_closure_prop(
        require_ptr(),
        "prototype",
        require_prototype.get_nanbox_f64(),
    );
    require_handle.get_nanbox_f64()
}

#[unsafe(no_mangle)]
pub extern "C" fn js_module_create_require(filename_or_url: f64) -> f64 {
    validate_create_require_base(filename_or_url);
    let base = crate::module_require::file_url_text::module_base_to_path(filename_or_url)
        .unwrap_or_else(|| value_to_string(filename_or_url, "filename"));
    make_require(string_value(&directory_base_as_file(base)), undefined())
}

/// Node resolves a `createRequire` base that ends in a separator
/// (`createRequire(new URL(".", import.meta.url))`) as a directory: the
/// require is the one of a file named `noop.js` inside it, so its base
/// directory is that directory, not its parent.
fn directory_base_as_file(base: String) -> String {
    if base.ends_with(std::path::is_separator) {
        format!("{base}noop.js")
    } else {
        base
    }
}

#[cfg(test)]
mod directory_base_tests {
    use super::directory_base_as_file;

    #[test]
    fn a_trailing_separator_names_a_directory() {
        assert_eq!(
            directory_base_as_file("/app/src/".into()),
            "/app/src/noop.js"
        );
        assert_eq!(
            directory_base_as_file("/app/src/main.js".into()),
            "/app/src/main.js"
        );
        assert_eq!(directory_base_as_file("/app/src".into()), "/app/src");
    }
}

/// Devirt codegen entry for `module.createRequire(...)` (#6644). The require
/// closure it returns resolves builtins from a RUNTIME string, so — exactly like
/// `js_process_get_builtin_module_devirt` — codegen could not emit the precise
/// per-module dispatch installs. Arm both install-all hooks so a dynamically
/// required module's methods (`require('node:diagnostics_channel').channel(...)`,
/// `require('tls').connect(...)`) can dispatch. Codegen targets THIS symbol, so
/// the all-buckets `js_nm_install_all` / `js_node_submod_install_all` are
/// referenced only by programs whose source actually calls `createRequire`; the
/// plain `js_module_create_require` (reachable from the always-pinned ambient
/// require keepalives via the module dispatch bucket) stays free of that
/// reference, preserving per-module stripping.
#[unsafe(no_mangle)]
pub extern "C" fn js_module_create_require_devirt(filename_or_url: f64) -> f64 {
    crate::object::js_nm_enable_install_all();
    crate::node_submodules::js_node_submod_enable_install_all();
    js_module_create_require(filename_or_url)
}

mod package_exports;
mod path_registry;
pub(crate) use path_registry::path_registry_census;
pub use path_registry::{
    PathInitImage, PathModuleRow, adopt_path_init_image, current_path_init_image,
};

use path_registry::{MODULE_PATH_REGISTRY, ModuleRef, PathModuleRequireError};

crate::perry_thread_local! {
    static PENDING_REQUIRE_PARENT: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}

/// The canonical spelling of a module path that was computed at RUN time
/// (`require(path.join(__dirname, x))`, a resolved filename, a turbopack chunk
/// path). Registered keys never come through here: the compiler emits each
/// module's key as `std::fs::canonicalize` of its source path, which is what
/// this function returns for that path on the build host.
///
/// #10851: `canonicalize` resolves Windows 8.3 short names, casing and
/// symlinks in one step, so two spellings of one module meet at one key.
/// Rebuilding a path from its literal component names (the old per-directory
/// join) kept a short name alive and gave one module two keys.
///
/// A path that does not exist on this machine (a binary built elsewhere runs
/// with the build host's paths) canonicalizes its deepest existing ancestor and
/// keeps the rest literally; a path with `.`/`..` that does not resolve stays
/// as written. Both are what callers treat an unresolvable path as.
fn canonicalize_module_path(path: &str) -> String {
    let candidate = std::path::Path::new(path);
    // Only an absolute, already-normalized path may keep a literal suffix:
    // `..` and `.` change what a prefix means.
    let normal = candidate.is_absolute()
        && !candidate.components().any(|c| {
            matches!(
                c,
                std::path::Component::ParentDir | std::path::Component::CurDir
            )
        });
    let resolved = if normal {
        canonical_or_literal_suffix(candidate)
    } else {
        crate::fs::real_path(candidate).unwrap_or_else(|_| candidate.to_path_buf())
    };
    resolved.to_string_lossy().into_owned()
}

fn canonical_or_literal_suffix(path: &std::path::Path) -> std::path::PathBuf {
    crate::fs::real_path(path).unwrap_or_else(|_| match (path.parent(), path.file_name()) {
        (Some(parent), Some(name)) if parent != path => {
            canonical_or_literal_suffix(parent).join(name)
        }
        _ => path.to_path_buf(),
    })
}

/// The registry key that a run-time module path names. Registered keys are
/// canonical by construction (see [`js_register_path_module_table`]), so a spelling
/// that IS a key names that module, on the build host and on any other
/// machine, without touching the filesystem. Any other spelling is
/// canonicalized first, so it still meets the module's one key.
fn module_lookup_key(path: &str) -> String {
    if MODULE_PATH_REGISTRY.with(|registry| registry.contains_registered(path)) {
        return path.to_string();
    }
    canonicalize_module_path(path)
}

/// Codegen FFI: make the program's module table this heap's (rule
/// R-MODULE-INDEX). Each row names a module a runtime `require(absolutePath)`
/// can load (a Deferred `.next/server/**` module, a `perry.compilePackages`
/// module, an on-demand CommonJS module) by its baked path and its
/// `<prefix>__init`. Emitted once at the top of the executable or app-dylib
/// entry point; no init runs and no record is made here, so startup costs one
/// call whatever the module count. A row's record is made when the module is
/// first required or publishes its exports.
///
/// The path is the module's KEY, baked verbatim. The compiler canonicalized it
/// when it collected the module (`ctx.native_modules` is keyed by
/// the canonical form of each source path), and the CommonJS wrapper's
/// partial/final publications and `__filename` carry the same string, so every
/// compiler-emitted spelling of a module is its one key. The table therefore
/// never touches the filesystem: canonicalizing 6,877 OpenCode paths again at
/// startup cost 19.7k `readlink` calls and ~50 ms, and on any machine other
/// than the build host those paths do not exist, so it answered nothing.
/// Run-time spellings go through [`module_lookup_key`].
///
/// # Safety
/// `rows` points at `count` rows of a constant table of this program image,
/// sorted by path bytes, one row per path; each path is valid UTF-8 and each
/// `init` the address of an `extern "C" fn()` module initializer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_register_path_module_table(rows: *const PathModuleRow, count: i64) {
    if rows.is_null() || count <= 0 {
        return;
    }
    let rows = std::slice::from_raw_parts(rows, count as usize);
    MODULE_PATH_REGISTRY.with(|registry| registry.register_table(rows));
}

/// Run-time registration of one path -> initializer mapping for a path no
/// program table holds. A second, different initializer for a path is
/// rejected (an alias can never create a second module initialization).
#[cfg(all(test, unix))]
pub(crate) fn register_path_init_for_test(key: &str, init_addr: usize) -> bool {
    MODULE_PATH_REGISTRY.with(|registry| registry.register_init(key.to_owned(), init_addr))
}

/// Codegen FFI: publish a CommonJS module's record before
/// executing its body. This is visible only to recursive loads by the owning
/// thread; concurrent callers wait for [`js_register_path_module`] and the
/// generated initializer to complete.
#[unsafe(no_mangle)]
pub extern "C" fn js_register_path_module_partial(path_value: f64, exports: f64, factory: f64) {
    let key = value_to_string(path_value, "path");
    let factory = is_closure_value(factory).then(|| factory.to_bits());
    if !MODULE_PATH_REGISTRY.with(|r| r.register_partial(key, exports.to_bits(), factory)) {
        crate::fs::validate::throw_error_with_code(
            "Perry rejected path-module partial exports from a non-owner initializer",
            "ERR_PERRY_PATH_MODULE_OWNER",
        );
    }
}

/// Codegen FFI: link `module.parent` / `parent.children` for a CommonJS
/// wrapper that a runtime `require()` triggered. Emitted in the PREAMBLE,
/// before the body, because Node has `module.parent` populated while the body
/// evaluates (`exports.parentId = module.parent && module.parent.id` is the
/// shape the node-suite pins).
///
/// `link_parent` resolves the parent through the shared `require.cache`, so
/// `child.parent === require.cache[parentPath]` holds by IDENTITY; minting a
/// fresh `{ id }` object here would satisfy `.id` and fail `===`. This does
/// NOT touch the path-module registry — publication stays with the
/// partial/final pair so the cycle state machine is untouched.
#[unsafe(no_mangle)]
pub extern "C" fn js_link_path_module_parent(record: f64) {
    let Some(parent_filename) = PENDING_REQUIRE_PARENT.with(|pending| pending.borrow_mut().take())
    else {
        return;
    };
    let scope = crate::gc::RuntimeHandleScope::new();
    let record = scope.root_nanbox_f64(record);
    if cjs_record_exports(record.get_nanbox_f64()).is_none() {
        return;
    }
    link_parent(
        crate::object::module_cjs_cache_value(),
        record.get_nanbox_f64(),
        &parent_filename,
    );
}

/// Codegen FFI: register an AOT-compiled module's exports under its absolute
/// source path (emitted at the tail of each CJS wrapper). See
/// [`MODULE_PATH_REGISTRY`].
#[unsafe(no_mangle)]
pub extern "C" fn js_register_path_module(path_value: f64, exports: f64) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let exports = scope.root_nanbox_f64(exports);
    let key = value_to_string(path_value, "path");
    if !MODULE_PATH_REGISTRY
        .with(|r| r.register_final_exports(key, exports.get_nanbox_f64().to_bits()))
    {
        crate::fs::validate::throw_error_with_code(
            "Perry rejected path-module final exports from a non-owner initializer",
            "ERR_PERRY_PATH_MODULE_OWNER",
        );
    }
}

/// Execute a generated module-init body behind a native exception boundary.
/// If a CommonJS wrapper published partial exports and then threw, cache the
/// exact value and wake waiters before propagating it. The boundary lives here
/// rather than in generated JavaScript so top-level lexical declarations keep
/// their original module/function scope.
///
/// # Safety
/// `init_addr` is codegen's `ptrtoint` of an `extern "C" fn()` module body.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_run_module_init_catching(init_addr: i64) {
    crate::snap_census::init_part();
    if crate::snap_census::skip_body() {
        return;
    }
    #[cfg(feature = "pheap-audit")]
    crate::pheap::audit::held::entering();
    let init_fn: extern "C" fn() = std::mem::transmute::<usize, _>(init_addr as usize);
    let boundary = MODULE_PATH_REGISTRY.with(|r| r.begin_module_boundary());
    let outcome = crate::exception::catch_thrown(|| {
        init_fn();
        undefined()
    });
    match outcome {
        Ok(_) => {
            MODULE_PATH_REGISTRY.with(|r| r.finish_module_boundary(boundary, None));
        }
        Err(error) => {
            crate::exception::rethrow_caught(failed_evaluation::abandon_body(boundary, error))
        }
    }
}

/// Record numbers of module evaluations, process-wide so a guard that exists
/// once per thread (a worker program) still names a distinct record.
static MODULE_INIT_SEQUENCE: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

crate::perry_thread_local! {
    /// How many modules this thread has started. The sequence above also counts
    /// those of other threads.
    static MODULES_STARTED: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// The evaluation record number kept beside a module's guard byte, assigned on
/// the guard's first evaluation. It follows the program's evaluation order; the
/// guard's address follows the link. The number indexes the heap's guarded
/// records directly: no key text is built, hashed or compared.
///
/// # Safety
/// `guard_addr` names an emitted eight-byte guard global (`module_init.rs`):
/// the guard is its first byte, bytes 4..8 are this number.
unsafe fn module_init_record_number(guard_addr: i64) -> u32 {
    use std::sync::atomic::Ordering::Relaxed;
    let slot = std::sync::atomic::AtomicU32::from_ptr((guard_addr as *mut u8).add(4).cast::<u32>());
    let number = slot.load(Relaxed);
    if number != 0 {
        return number;
    }
    let number = MODULE_INIT_SEQUENCE.fetch_add(1, Relaxed) + 1;
    MODULES_STARTED.with(|started| started.set(started.get() + 1));
    slot.store(number, Relaxed);
    number
}

/// Execute one compiled module evaluation using the existing module registry.
/// Its per-module guard identifies the evaluation record independently
/// of a possibly folded initializer body or CommonJS partial-export publication.
/// An ESM or parse-error stub may throw before publishing anything. Successful reentries retain the emitted
/// one-byte guard; a failure clears that guard and remains in the registry.
///
/// # Safety
/// `init_addr` names an `extern "C" fn()` evaluation body; `guard_addr` names
/// its stable generated eight-byte global (guard byte, then the record number),
/// thread-local for worker programs.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_run_module_init_guarded(init_addr: i64, guard_addr: i64) {
    let module = ModuleRef::Guarded {
        number: module_init_record_number(guard_addr),
        init_addr: init_addr as usize,
        guard: guard_addr as usize,
    };
    let outcome =
        MODULE_PATH_REGISTRY.with(|registry| registry.require_with(module, &run_path_initializer));
    #[cfg(perry_gc_instruments)]
    crate::snap_census::init_guard(init_addr as usize, guard_addr as usize);
    match outcome {
        Ok(_) => {}
        Err(error) => {
            // A failed evaluation is never "done". The next wrapper entry
            // reaches the same record and rethrows its rooted failure.
            *(guard_addr as *mut u8) = 0;
            match error {
                PathModuleRequireError::Initializer(error)
                | PathModuleRequireError::FailedBefore(error) => {
                    crate::exception::rethrow_caught(error);
                }
                PathModuleRequireError::OwnershipConflict => {
                    crate::fs::validate::throw_error_with_code(
                        "Perry rejected module evaluation from a non-owner initializer",
                        "ERR_PERRY_PATH_MODULE_OWNER",
                    );
                }
            }
        }
    }
}

/// A worker's `reload()`: the next call of its entry module's initializer
/// evaluates that module again. A worker thread evaluates its entry first, so
/// the entry is the first record; the modules it imports stay evaluated. (A
/// program with a top-level await has no guards: `js_async_module_entry`.)
///
/// # Safety
/// Only on the thread of the worker, whose guards are thread-local, with no
/// module body of it running.
pub unsafe fn forget_worker_entry_evaluation() {
    if let Some(guard) =
        MODULE_PATH_REGISTRY.with(path_registry::PathModuleRegistry::forget_first_guarded_init)
    {
        *(guard as *mut u8) = 0;
    }
}

/// Embedder FFI: forget this heap's guarded module-init records whose guard
/// global lies in `[begin, end)` (see `PathModuleRegistry::forget_guarded_inits_in`).
/// The module-global root registrations of slots in the range go with them:
/// the restored slots are registered again by the next init, so each slot
/// stays registered once.
/// Call only after restoring those guards' image state, with no module of
/// that image running. Returns the number of records forgotten.
#[unsafe(no_mangle)]
pub extern "C" fn perry_module_registry_forget_guarded_inits_v1(begin: usize, end: usize) -> usize {
    crate::gc::forget_global_roots_in(begin, end);
    MODULE_PATH_REGISTRY.with(|registry| registry.forget_guarded_inits_in(begin, end))
}

fn directory_module_candidates(key: &str) -> Vec<String> {
    let dir = std::path::Path::new(&key);
    if !dir.is_dir() {
        return Vec::new();
    }
    let mut candidates = Vec::new();
    if let Ok(manifest) = std::fs::read_to_string(dir.join("package.json"))
        && let Ok(parsed) = serde_json::from_str::<serde_json::Value>(&manifest)
        && let Some(main) = parsed.get("main").and_then(|m| m.as_str())
    {
        let main_path = dir.join(main);
        candidates.push(main_path.to_string_lossy().into_owned());
        if main_path.extension().is_none() {
            candidates.push(format!("{}.js", main_path.to_string_lossy()));
        }
    }
    candidates.push(dir.join("index.js").to_string_lossy().into_owned());
    candidates
}

fn run_path_initializer(addr: usize) -> Result<(), crate::exception::Caught> {
    // SAFETY: `addr` came from codegen's `ptrtoint` of an `extern "C" fn()`
    // module initializer and was accepted once for this canonical path.
    #[cfg(feature = "pheap-audit")]
    crate::pheap::audit::held::entering();
    let init_fn: extern "C" fn() = unsafe { std::mem::transmute::<usize, _>(addr) };
    crate::snap_census::init_enter(addr);
    let outcome = crate::exception::catch_thrown(|| {
        init_fn();
        undefined()
    })
    .map(|_| ());
    crate::snap_census::init_exit(outcome.is_err());
    outcome
}

fn require_path_key(key: &str) -> Result<Option<u64>, PathModuleRequireError> {
    match MODULE_PATH_REGISTRY.with(|r| r.require_with(key, &run_path_initializer)) {
        Err(PathModuleRequireError::FailedBefore(error)) => failed_evaluation::retry(key, error),
        outcome => outcome,
    }
}

/// Codegen FFI: resolve a runtime `require(absolutePath.js)` to an AOT module.
/// Initialization is once-only and waitable; recursive CommonJS loads receive
/// partial exports, while unrelated waiters receive only the final namespace.
#[unsafe(no_mangle)]
pub extern "C" fn js_require_path_module(path_value: f64) -> f64 {
    let _require = crate::snap_census::require_scope();
    let path = value_to_string(path_value, "id");
    let key = module_lookup_key(&path);
    match require_path_key(&key) {
        Ok(Some(bits)) => return path_module_exports(bits),
        Err(
            PathModuleRequireError::Initializer(error)
            | PathModuleRequireError::FailedBefore(error),
        ) => crate::exception::rethrow_caught(error),
        Err(PathModuleRequireError::OwnershipConflict) => {
            crate::fs::validate::throw_error_with_code(
                "Perry rejected a cross-owner path-module initialization cycle",
                "ERR_PERRY_PATH_MODULE_OWNER",
            )
        }
        Ok(None) => {}
    }
    for candidate in directory_module_candidates(&key) {
        let candidate = module_lookup_key(&candidate);
        match require_path_key(&candidate) {
            Ok(Some(bits)) => return path_module_exports(bits),
            Err(
                PathModuleRequireError::Initializer(error)
                | PathModuleRequireError::FailedBefore(error),
            ) => crate::exception::rethrow_caught(error),
            Err(PathModuleRequireError::OwnershipConflict) => {
                crate::fs::validate::throw_error_with_code(
                    "Perry rejected a cross-owner path-module initialization cycle",
                    "ERR_PERRY_PATH_MODULE_OWNER",
                )
            }
            Ok(None) => {}
        }
    }
    undefined()
}

/// Presence bit paired with [`js_require_path_module`]. A real module may
/// export JavaScript `undefined`, so the CJS wrapper calls this only when the
/// returned value is undefined to distinguish that value from a registry miss.
#[unsafe(no_mangle)]
pub extern "C" fn js_has_path_module(path_value: f64) -> f64 {
    let path = value_to_string(path_value, "id");
    let key = module_lookup_key(&path);
    let found = MODULE_PATH_REGISTRY.with(|registry| {
        registry.has_exports(&key)
            || directory_module_candidates(&key)
                .into_iter()
                .map(|candidate| module_lookup_key(&candidate))
                .any(|candidate| registry.has_exports(&candidate))
    });
    f64::from_bits(if found { TAG_TRUE } else { TAG_FALSE })
}

/// Keep path-registry exports and cached exception values alive and rewrite
/// them when a copying collection moves their referents.
pub fn scan_module_path_roots_mut(visitor: &mut crate::gc::RuntimeRootVisitor<'_>) {
    // No owner gate: the table is per-heap, so the collector running this
    // scanner is by construction the one that owns every pointer in it. A
    // gate here would leave every heap but the first one unscanned.
    //
    // `try_with`, not `with`: a Coop app thread tears down its heap when the
    // deployment stops, and a scanner that ran during that teardown would
    // panic on the destroyed thread-local. A destroyed table holds no live
    // pointer worth rewriting, so reporting is the whole handling.
    let _ = MODULE_PATH_REGISTRY.try_with(|registry| registry.scan_roots(visitor));
}

#[cfg(test)]
pub(crate) fn test_store_path_module_root(key: &str, value_bits: u64) {
    assert!(MODULE_PATH_REGISTRY.with(|r| r.register_final_exports(key.to_string(), value_bits)));
}

#[cfg(test)]
pub(crate) fn test_remove_path_module_root(key: &str) {
    MODULE_PATH_REGISTRY.with(|r| r.remove_for_test(key));
}

/// Node-style `require.resolve` fallback for relative files and package subpaths that
/// were never statically required (e.g. Next's require-hook probing
/// `resolve('styled-jsx/package.json')`, unguarded before Next 16.2). Walks
/// `node_modules` directories upward from `from_dir`, trying the exact file,
/// then `.js`, `.json`, and `/index.js` — returning the absolute path string
/// or `undefined` for the caller's MODULE_NOT_FOUND path.
#[unsafe(no_mangle)]
pub extern "C" fn js_require_resolve_node_modules(from_dir: f64, specifier: f64) -> f64 {
    let from = value_to_string(from_dir, "from");
    let spec = value_to_string(specifier, "specifier");
    if crate::node_api_host::hooks::installed() {
        let request = if is_relative_request(&spec) {
            std::path::Path::new(&from)
                .join(&spec)
                .to_string_lossy()
                .into_owned()
        } else {
            spec.clone()
        };
        if let Some(payload) = crate::node_api_host::hooks::resolve_addon_request(&request) {
            return string_value(&payload.to_string_lossy());
        }
    }
    if spec == "." || spec == ".." || is_relative_request(&spec) {
        // Resolve from this CJS module, not the process cwd or the shared
        // createRequire instance. Reuse extension/directory lookup and realpath
        // handling so a resolve-only request has the same file identity.
        return resolve_file(&std::path::Path::new(&from).join(&spec))
            .map(|path| string_value(&path.to_string_lossy()))
            .unwrap_or_else(undefined);
    }
    if spec.is_empty() || spec.starts_with('.') {
        return f64::from_bits(TAG_UNDEFINED);
    }
    // Absolute specifier: `require.resolve('<abs>')` returns the resolved FILE
    // (a directory resolves through package.json `main`, then `index.js`) —
    // Next's require-hook re-resolves its alias map values, which are package
    // DIRECTORIES by construction.
    if spec.starts_with('/') {
        let base = std::path::PathBuf::from(&spec);
        let mut candidates: Vec<std::path::PathBuf> = Vec::new();
        if base.is_file() {
            candidates.push(base.clone());
        } else if base.is_dir() {
            if let Ok(manifest) = std::fs::read_to_string(base.join("package.json"))
                && let Ok(parsed) = serde_json::from_str::<serde_json::Value>(&manifest)
                && let Some(main) = parsed.get("main").and_then(|m| m.as_str())
            {
                let main_path = base.join(main);
                candidates.push(main_path.clone());
                if main_path.extension().is_none() {
                    candidates.push(std::path::PathBuf::from(format!(
                        "{}.js",
                        main_path.to_string_lossy()
                    )));
                }
            }
            candidates.push(base.join("index.js"));
        } else {
            candidates.push(std::path::PathBuf::from(format!("{spec}.js")));
            candidates.push(std::path::PathBuf::from(format!("{spec}.json")));
        }
        for cand in candidates {
            if cand.is_file() {
                let text = cand.to_string_lossy();
                let ptr = js_string_from_bytes(text.as_ptr(), text.len() as u32);
                return crate::value::js_nanbox_string(ptr as i64);
            }
        }
        return f64::from_bits(TAG_UNDEFINED);
    }
    let mut dir = std::path::Path::new(&from);
    loop {
        let base = dir.join("node_modules").join(&spec);
        for cand in [
            base.clone(),
            base.with_extension("js"),
            base.with_extension("json"),
            base.join("index.js"),
        ] {
            if cand.is_file() {
                let text = cand.to_string_lossy();
                let ptr = js_string_from_bytes(text.as_ptr(), text.len() as u32);
                return crate::value::js_nanbox_string(ptr as i64);
            }
        }
        match dir.parent() {
            Some(parent) => dir = parent,
            None => {
                return addon_package_module(std::path::Path::new(&from), &spec)
                    .map(|path| string_value(&path.to_string_lossy()))
                    .unwrap_or_else(undefined);
            }
        }
    }
}

/// Next.js wall 53: runtime `require(absolutePath)` of a `.json` file.
///
/// Emitted only by the CJS wrapper's `require` fallback (cjs_wrap/wrap.rs) for a
/// specifier computed at runtime (e.g. Next.js `require(this.middlewareManifestPath)`)
/// — the statically-resolved relative cases can't cover it. Node's `require`
/// reads + `JSON.parse`s `.json` files; `.json` is pure data so this needs no
/// code evaluation. Reads the file from disk and parses it, throwing
/// `MODULE_NOT_FOUND` (matching Node's require) when the path doesn't exist.
#[unsafe(no_mangle)]
pub extern "C" fn js_require_json_disk(specifier: f64) -> f64 {
    let path = value_to_string(specifier, "id");
    let content = match std::fs::read_to_string(&path) {
        Ok(c) => c,
        Err(_) => throw_module_not_found(&path),
    };
    let text_ptr = js_string_from_bytes(content.as_ptr(), content.len() as u32);
    let parsed = unsafe { crate::json::js_json_parse(text_ptr) };
    f64::from_bits(parsed.bits())
}

/// Synchronous ambient `require(spec)` resolution for the #5389 Tier 2 codegen
/// fallthrough. When a computed `require(expr)` in a compiled external module did
/// not const-fold to a compiled-module target, the dynamic-require dispatch calls
/// this with the runtime specifier value: it resolves exactly like a
/// createRequire-backed `require(spec)` — builtins (`node:os`, …) by string,
/// unknown package/file specifiers throw Node-compatible `MODULE_NOT_FOUND`.
/// Returns the required value directly (no Promise).
#[unsafe(no_mangle)]
pub extern "C" fn js_module_ambient_require_apply(spec: f64) -> f64 {
    require_thunk(
        std::ptr::null(),
        crate::closure::plain_call_receiver(),
        spec,
    )
}

/// Keepalive anchor for the auto-optimize whole-program build (generated-code-only
/// callee; see project_auto_optimize_keepalive_3320).
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_MODULE_AMBIENT_REQUIRE_APPLY: extern "C" fn(f64) -> f64 =
    js_module_ambient_require_apply;

/// #6660 (pi wall #8): shared runtime fallback for a dynamic `import(spec)`
/// whose specifier did not match a compiled-module target at the dispatch
/// site. The `import()` analog of `js_module_ambient_require_apply` (#5389
/// Tier 2): builtins (`node:fs/promises`, `os`, …) resolve by string to a
/// module namespace whose `default` is the value `require(spec)` gives,
/// wrapped in a resolved promise; anything else becomes a promise rejected
/// with a descriptive `Error` (`code: 'ERR_MODULE_NOT_FOUND'`, Node's dynamic
/// import failure family) — never a rejection with literal `undefined`, which
/// is what the old codegen fallthrough arms produced and what surfaced as the
/// reasonless `Uncaught (in promise) undefined` one-shot wall.
///
/// `deferred_note` carries the compile-time deferral message for #5230 sites
/// (runtime-computed specifier, non-strict policy) so a genuinely unknown
/// module still reports the site's `file:line`.
fn dynamic_import_fallback_promise(spec: f64, options: f64, deferred_note: Option<String>) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let options = scope.root_nanbox_f64(options);
    // Arm the install-all hooks the way `getBuiltinModule`'s devirt entry does
    // (#6644): the namespace handed back below must dispatch methods even when
    // no static import of the module exists anywhere in the program. Codegen
    // references this symbol only from dynamic-import fallback sites, so
    // programs without them keep per-module stripping.
    crate::object::js_nm_enable_install_all();
    crate::node_submodules::js_node_submod_enable_install_all();
    let spec_str = dynamic_import_specifier_string(spec);
    let attributes = match data_import::check_options(options.get_nanbox_f64()) {
        Ok(attributes) => attributes,
        Err(reason) => {
            let reason = scope.root_nanbox_f64(reason);
            return js_nanbox_pointer(
                crate::promise::js_promise_rejected(reason.get_nanbox_f64()) as i64
            );
        }
    };
    match data_import::load(&spec_str, &attributes) {
        Ok(Some(namespace)) => {
            let namespace = scope.root_nanbox_f64(namespace);
            return js_nanbox_pointer(
                crate::promise::js_promise_resolved(namespace.get_nanbox_f64()) as i64,
            );
        }
        Err(error) => {
            let error = scope.root_nanbox_f64(error);
            return js_nanbox_pointer(
                crate::promise::js_promise_rejected(error.get_nanbox_f64()) as i64
            );
        }
        Ok(None) => {}
    }
    if let Some(module_name) = supported_require_builtin(&spec_str) {
        let scope = crate::gc::RuntimeHandleScope::new();
        let ns_handle = scope.root_nanbox_f64(builtin_import_namespace(module_name));
        let promise = crate::promise::js_promise_resolved(ns_handle.get_nanbox_f64());
        return js_nanbox_pointer(promise as i64);
    }
    if let Some(namespace) = crate::dyn_eval_hooks::dynamic_import_data_url(&spec_str) {
        let promise = crate::promise::js_promise_resolved(namespace);
        return js_nanbox_pointer(promise as i64);
    }
    dynamic_import_not_found_promise(&spec_str, deferred_note)
}

/// `import()` performs ToString on the specifier: a string resolves
/// directly, any other value participates via its string form.
fn dynamic_import_specifier_string(spec: f64) -> String {
    let jv = JSValue::from_bits(spec.to_bits());
    let mut sso = [0u8; crate::value::SHORT_STRING_MAX_LEN];
    match unsafe { crate::string::js_string_key_bytes(jv, &mut sso) } {
        Some(bytes) => String::from_utf8_lossy(bytes).into_owned(),
        None => unsafe {
            crate::exception::string_header_to_string(crate::value::js_jsvalue_to_string(spec))
        },
    }
}

/// The promise of an `import()` that names no module this native build can
/// load: rejected with `ERR_MODULE_NOT_FOUND`. Loads nothing and arms no
/// builtin install, so a caller that cannot name a builtin links none.
fn dynamic_import_not_found_promise(spec_str: &str, deferred_note: Option<String>) -> f64 {
    // #10105: this is an AOT boundary, even when the package exists on disk.
    // Keep the conventional error code for optional-dependency handlers, but
    // give callers that surface error.message an actionable explanation. Do
    // not also log here: plugin loaders own reporting and startup recovery.
    let mut message = format!(
        "Cannot find module '{spec_str}': loading JavaScript modules at runtime is \
         not available in this native build (including runtime plugins, custom \
         tools, and non-bundled providers). Use the application's Bun/Node \
         distribution, or compile the module into the binary through a \
         statically resolvable import()."
    );
    // #10100: a TSX/JSX specifier additionally fails for a more specific
    // reason — the native build ships no runtime transform and Bun.plugin
    // loader hooks are inert — so name that on top of the AOT explanation
    // rather than instead of it.
    let path = spec_str.split(['?', '#']).next().unwrap_or(spec_str);
    if path.ends_with(".tsx") || path.ends_with(".jsx") {
        message.push_str(&format!(
            "; '{spec_str}' needs a runtime transform for this file type that the native build does not include (Bun.plugin loader hooks are inert)"
        ));
    }
    if let Some(note) = deferred_note {
        message.push(' ');
        message.push_str(&note);
    }
    let msg_ptr = js_string_from_bytes(message.as_ptr(), message.len() as u32);
    crate::node_submodules::register_error_code_pub(msg_ptr, "ERR_MODULE_NOT_FOUND");
    let err = crate::error::js_error_new_with_message(msg_ptr);
    let scope = crate::gc::RuntimeHandleScope::new();
    let err_handle = scope.root_nanbox_f64(js_nanbox_pointer(err as i64));
    let promise = crate::promise::js_promise_rejected(err_handle.get_nanbox_f64());
    js_nanbox_pointer(promise as i64)
}

#[cfg(feature = "dyn-eval")]
pub(crate) fn dynamic_import_javascript_data_url(specifier: &str) -> Option<f64> {
    let encoded = specifier.strip_prefix("data:text/javascript,")?;
    let mut decoded = Vec::with_capacity(encoded.len());
    let bytes = encoded.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' && index + 2 < bytes.len() {
            let hi = (bytes[index + 1] as char).to_digit(16)?;
            let lo = (bytes[index + 2] as char).to_digit(16)?;
            decoded.push(((hi << 4) | lo) as u8);
            index += 3;
        } else {
            decoded.push(bytes[index]);
            index += 1;
        }
    }
    let source = std::str::from_utf8(&decoded).ok()?.trim();
    let declaration = source.strip_prefix("export const ")?;
    let (name, expression) = declaration.split_once('=')?;
    let name = name.trim();
    if name.is_empty()
        || !name.chars().enumerate().all(|(index, ch)| {
            ch == '_'
                || ch == '$'
                || (index == 0 && ch.is_ascii_alphabetic())
                || (index > 0 && ch.is_ascii_alphanumeric())
        })
    {
        return None;
    }
    let expression = expression
        .trim()
        .strip_suffix(';')
        .unwrap_or(expression.trim());
    let scope = crate::gc::RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(crate::node_vm::eval_dynamic_module_expression(expression));
    let namespace = scope.root_raw_mut_ptr(crate::object::js_object_alloc_null_proto(0, 1));
    let key = scope.root_string_ptr(js_string_from_bytes(name.as_ptr(), name.len() as u32));
    let namespace_value = namespace.with_mut_ptr::<crate::object::ObjectHeader, _>(|object| {
        key.with_mut_ptr::<crate::StringHeader, _>(|key| {
            crate::object::js_object_set_field_by_name(object, key, value.get_nanbox_f64());
        });
        js_nanbox_pointer(object as i64)
    });
    Some(namespace_value)
}

/// Codegen entry for the unresolved / no-match dynamic-`import()` fallthrough
/// arms (#6660). Returns a NaN-boxed promise; never throws synchronously
/// (`import()` always rejects, per spec).
#[unsafe(no_mangle)]
pub extern "C" fn js_module_dynamic_import_fallback(spec: f64, options: f64) -> f64 {
    dynamic_import_fallback_promise(spec, options, None)
}

/// Keepalive anchor (same pattern as the ambient-require anchors above).
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_MODULE_DYNAMIC_IMPORT_FALLBACK: extern "C" fn(f64, f64) -> f64 =
    js_module_dynamic_import_fallback;

/// Codegen entry for the no-match arm of an `import()` whose specifier is a
/// string literal that resolved to a compiled module, in a program that
/// registers no loader hooks (R3). Without a hook the arm is reached only if
/// the literal does not name its compiled target, so it can name no builtin:
/// the promise rejects with `ERR_MODULE_NOT_FOUND`, and no builtin module is
/// installed or linked through this site.
#[unsafe(no_mangle)]
pub extern "C" fn js_module_dynamic_import_not_found(spec: f64) -> f64 {
    dynamic_import_not_found_promise(&dynamic_import_specifier_string(spec), None)
}

/// Keepalive anchor (same pattern as the ambient-require anchors above).
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_MODULE_DYNAMIC_IMPORT_NOT_FOUND: extern "C" fn(f64) -> f64 =
    js_module_dynamic_import_not_found;

/// Codegen entry for the match arm of an `import()` of a compiled module in a
/// program without top-level await. The evaluation is a promise job, as in
/// `async_module::js_async_module_import`: the code after the call runs first,
/// and a module that imports itself is done before its importer hears of it.
#[unsafe(no_mangle)]
pub extern "C" fn js_module_dynamic_import_evaluate(init: i64, namespace: i64) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let result = scope.root_nanbox_f64(js_nanbox_pointer(crate::promise::js_promise_new() as i64));
    let job = js_closure_alloc(&IMPORT_JOB, 3);
    js_closure_set_capture_ptr(job, 0, init);
    js_closure_set_capture_ptr(job, 1, namespace);
    js_closure_set_capture_f64(job, 2, result.get_nanbox_f64());
    crate::async_module::queue_import_evaluation(job);
    result.get_nanbox_f64()
}

static IMPORT_JOB: crate::closure::JsFunctionInfo = crate::closure::JsFunctionInfo::of(
    dynamic_import_job as crate::codegen_abi::JsBody1<ClosureHeader>,
)
.with_declared(1)
.with_flags(crate::closure::FN_NON_CONSTRUCTOR);

/// Runs the target's `__init` and settles the promise with its namespace, or
/// rejects it with the evaluation error (the init guard caches that error, so a
/// later import rejects with the same value).
extern "C" fn dynamic_import_job(
    job: *const ClosureHeader,
    _this: crate::closure::JsThis,
    _value: f64,
) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let result = scope.root_nanbox_f64(js_closure_get_capture_f64(job, 2));
    let namespace = js_closure_get_capture_ptr(job, 1) as *const f64;
    // NOT-A-JS-BODY: the compiler's own `void ()` module initializer, which
    // takes no callee and no receiver.
    #[cfg(feature = "pheap-audit")]
    crate::pheap::audit::held::entering();
    let target = js_closure_get_capture_ptr(job, 0);
    let init: extern "C" fn() = unsafe { std::mem::transmute(target as usize) };
    let started = || MODULES_STARTED.with(std::cell::Cell::get);
    let before = started();
    let outcome = crate::exception::catch_thrown(init)
        .map(|()| unsafe { *namespace })
        .map_err(|caught| caught.value());
    let jobs = crate::async_module::import_settle_jobs(target, started() != before);
    crate::async_module::settle_import_after(jobs, target, result.get_nanbox_f64(), outcome);
    undefined()
}

/// Keepalive anchor (same pattern as the ambient-require anchors above).
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_MODULE_DYNAMIC_IMPORT_EVALUATE: extern "C" fn(i64, i64) -> f64 =
    js_module_dynamic_import_evaluate;

/// Codegen entry for #5230 *deferred* dynamic-import sites (runtime-computed
/// specifier under the default non-strict policy). Same builtin-or-reject
/// fallback, adding the compile-time deferral message (which names the site's
/// `file:line`) to the requested module and native-build guidance. `msg` is the
/// NaN-boxed deferral string.
#[unsafe(no_mangle)]
pub extern "C" fn js_module_dynamic_import_deferred(spec: f64, options: f64, msg: f64) -> f64 {
    let note = {
        let jv = JSValue::from_bits(msg.to_bits());
        let mut sso = [0u8; crate::value::SHORT_STRING_MAX_LEN];
        unsafe { crate::string::js_string_key_bytes(jv, &mut sso) }
            .map(|bytes| String::from_utf8_lossy(bytes).into_owned())
    };
    dynamic_import_fallback_promise(spec, options, note)
}

/// Keepalive anchor (same pattern as the ambient-require anchors above).
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_MODULE_DYNAMIC_IMPORT_DEFERRED: extern "C" fn(f64, f64, f64) -> f64 =
    js_module_dynamic_import_deferred;

/// #6651 family regression guard: createRequire's resolver must never drift
/// from `process.getBuiltinModule`'s again. Today they are the same function;
/// this pins the contract so a future re-split of the implementations still
/// has to keep the module sets identical across both spellings.
#[cfg(test)]
mod builtin_allowlist_parity_tests {
    use super::*;

    #[test]
    fn createrequire_allowlist_matches_get_builtin_module() {
        for &entry in crate::process::MODULE_BUILTIN_MODULES {
            let bare = entry.strip_prefix("node:").unwrap_or(entry);
            let prefixed = format!("node:{bare}");
            for specifier in [bare, prefixed.as_str()] {
                assert_eq!(
                    supported_require_builtin(specifier),
                    crate::process::supported_builtin_module_name(specifier),
                    "{specifier}"
                );
            }
        }
    }
}

#[cfg(test)]
#[path = "module_require/init_guard_tests.rs"]
mod init_guard_tests;

mod failed_evaluation;
pub(crate) mod file_url_text;

/// The SNAP census check run: evaluate the module whose initializer is
/// `addr` (an imaged init the census entered inside a skipped body of D),
/// once, through its emitted guard, or for a path-wrapper frame through the
/// registry, as a `require` of it would.
#[cfg(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64"))]
pub(crate) fn snap_evaluate_init(addr: usize, guard: usize) {
    if guard != 0 {
        // Static dependencies enter the evaluation directly: their path entry
        // names the outer wrapper, so an address lookup cannot replay them.
        unsafe {
            let done = guard as *mut u8;
            if *done != 0 {
                return;
            }
            *done = 1;
            js_run_module_init_guarded(addr as i64, guard as i64);
        }
        return;
    }
    let Some(key) = path_registry::key_of_init_addr(addr) else {
        return;
    };
    let _require = crate::snap_census::require_scope();
    let _ = require_path_key(&key);
}

/// This heap's path-module registry entries, for the image run.
#[cfg(all(target_os = "linux", target_arch = "x86_64", target_env = "gnu"))]
pub(crate) fn snap_image_registry() -> Vec<(String, Option<usize>, u8, Option<u64>, Option<u64>)> {
    MODULE_PATH_REGISTRY.with(|r| r.snap_image_entries())
}
