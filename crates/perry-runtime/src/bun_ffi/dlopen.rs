//! `dlopen` / symbol call stubs / `ptr` / `CString`.
//!
//! Library handles and prepared symbols live in process-wide registries
//! (`LIBS` / `SYMS`); a symbol's JS call stub is a runtime closure whose
//! single capture is its `SYMS` index, so the shared per-arity thunks
//! (`sym_thunk_0..=16`) stay signature-compatible with the closure call
//! ABI (`extern "C" fn(*const ClosureHeader, f64 × arity) -> f64`,
//! arity-padded by `closure/dispatch` from each thunk's `JsFunctionInfo`).
//!
//! `close()` calls `dlclose` and poisons the library's symbols: later
//! calls throw instead of jumping through a dangling handle. This is
//! deliberately stricter than Bun (which leaves use-after-close as UB).

use super::call::{self, MAX_ARGS};
use super::types::{self, T_BUFFER, T_NAPI_ENV, T_NAPI_VALUE, T_VOID};
use crate::closure::ClosureHeader;
use crate::value::JSValue;
use std::sync::Mutex;

// ── platform dlopen/dlsym/dlclose ───────────────────────────────────────────
// Mirrors `plugin.rs` (which keeps its helpers private). Windows is absent on
// purpose: `call::platform_supported()` gates every entry point, and stage 1
// supports unix x86_64/aarch64 only.

#[cfg(unix)]
unsafe fn open_library(path: Option<&str>) -> Result<usize, String> {
    // #10293 follow-up: an embedded asset library has no filesystem identity.
    // Translate here rather than at the call sites — `dlopen_value` and
    // `node_dlopen_value` both land in this function, and patching only one of
    // them left OpenTUI's loader still failing.
    let materialized = match path {
        Some(p) if crate::embedded::is_virtual_path(p) => Some(materialize_virtual_library(p)?),
        _ => None,
    };
    let path = materialized.as_deref().or(path);
    let c_path = match path.map(std::ffi::CString::new).transpose() {
        Ok(p) => p,
        Err(_) => return Err("path contains a NUL byte".to_string()),
    };
    // Clear any stale error state, then capture dlerror on failure.
    libc::dlerror();
    let raw_path = c_path
        .as_ref()
        .map_or(std::ptr::null(), |path| path.as_ptr());
    let h = libc::dlopen(raw_path, libc::RTLD_NOW | libc::RTLD_LOCAL);
    if h.is_null() {
        let err = libc::dlerror();
        let msg = if err.is_null() {
            "unknown dlopen error".to_string()
        } else {
            std::ffi::CStr::from_ptr(err).to_string_lossy().into_owned()
        };
        Err(msg)
    } else {
        Ok(h as usize)
    }
}

#[cfg(unix)]
unsafe fn find_symbol(handle: usize, name: &str) -> Option<usize> {
    let c_name = std::ffi::CString::new(name).ok()?;
    let sym = libc::dlsym(handle as *mut libc::c_void, c_name.as_ptr());
    if sym.is_null() {
        None
    } else {
        Some(sym as usize)
    }
}

#[cfg(unix)]
unsafe fn close_library(handle: usize) {
    libc::dlclose(handle as *mut libc::c_void);
}

#[cfg(not(unix))]
unsafe fn open_library(_path: Option<&str>) -> Result<usize, String> {
    Err("bun:ffi is not supported on this platform".to_string())
}
#[cfg(not(unix))]
unsafe fn find_symbol(_handle: usize, _name: &str) -> Option<usize> {
    None
}
#[cfg(not(unix))]
unsafe fn close_library(_handle: usize) {}

// ── registries ──────────────────────────────────────────────────────────────

struct LibRecord {
    /// Raw dlopen handle. Only dereferenced by dlsym/dlclose on the JS
    /// thread; stored as usize so the registry is Send.
    handle: usize,
    path: String,
    closed: bool,
}

/// One prepared symbol: everything a call stub needs, `Copy`-cheap.
#[derive(Clone, Copy)]
pub(crate) struct SymRecord {
    fn_ptr: usize,
    /// `None` for `CFunction` / `linkSymbols`, whose pointer is caller-owned.
    lib: Option<usize>,
    ret: u8,
    argc: u8,
    args: [u8; MAX_ARGS],
    /// Leaked once per dlopen'd symbol — used in error messages and as the
    /// stable closure display name.
    name: &'static str,
    /// Node's compatibility API boxes pointer/function returns as BigInt.
    pointer_bigint: bool,
}

static LIBS: Mutex<Vec<LibRecord>> = Mutex::new(Vec::new());
static SYMS: Mutex<Vec<SymRecord>> = Mutex::new(Vec::new());

fn lib_is_closed(lib: usize) -> Option<String> {
    let libs = LIBS.lock().unwrap();
    let rec = libs.get(lib)?;
    if rec.closed {
        Some(rec.path.clone())
    } else {
        None
    }
}

// ── small JS-value helpers ──────────────────────────────────────────────────

unsafe fn value_to_owned_string(v: f64) -> Option<String> {
    let jv = JSValue::from_bits(v.to_bits());
    if !jv.is_any_string() {
        return None;
    }
    let mut sso = [0u8; crate::value::SHORT_STRING_MAX_LEN];
    let bytes = crate::string::js_string_key_bytes(jv, &mut sso)?;
    Some(String::from_utf8_lossy(bytes).into_owned())
}

unsafe fn object_ptr_of(v: f64) -> Option<*mut crate::object::ObjectHeader> {
    let jv = JSValue::from_bits(v.to_bits());
    if !jv.is_pointer() {
        return None;
    }
    let addr = crate::value::js_nanbox_get_pointer(f64::from_bits(jv.bits()));
    if addr == 0 {
        return None;
    }
    Some(addr as usize as *mut crate::object::ObjectHeader)
}

unsafe fn get_field(obj: *mut crate::object::ObjectHeader, name: &str) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let obj = scope.root_raw_mut_ptr(obj);
    let key = scope.root_string_ptr(crate::string::js_string_from_bytes(
        name.as_ptr(),
        name.len() as u32,
    ));
    f64::from_bits(
        obj.with_mut_ptr(|obj| {
            key.with_const_ptr(|key| crate::object::js_object_get_field_by_name(obj, key))
        })
        .bits(),
    )
}

fn set_field(obj: *mut crate::object::ObjectHeader, name: &str, value: f64) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let obj = scope.root_raw_mut_ptr(obj);
    let value = scope.root_nanbox_f64(value);
    let key = scope.root_string_ptr(crate::string::js_string_from_bytes(
        name.as_ptr(),
        name.len() as u32,
    ));
    obj.with_mut_ptr(|obj| {
        key.with_const_ptr(|key| {
            crate::object::js_object_set_field_by_name(obj, key, value.get_nanbox_f64())
        })
    });
}

// ── the per-arity call-stub thunks ──────────────────────────────────────────

/// Shared body: resolve the closure's captured `SYMS` index, marshal, call.
unsafe fn invoke_from_closure(closure: *const ClosureHeader, js_args: &[f64]) -> f64 {
    let sym_index = crate::closure::js_closure_get_capture_bits(closure, 0) as usize;
    // The throw abandons this frame without dropping a guard, so the lock ends
    // before it.
    let sym = SYMS.lock().unwrap().get(sym_index).copied();
    let Some(sym) = sym else {
        crate::fs::validate::throw_error_with_code(
            "bun:ffi: internal error: unknown symbol stub",
            "ERR_INVALID_STATE",
        );
    };
    if let Some(lib) = sym.lib
        && let Some(path) = lib_is_closed(lib)
    {
        crate::fs::validate::throw_error_with_code(
            &format!(
                "bun:ffi: symbol \"{}\" was called after close() on \"{path}\"",
                sym.name
            ),
            "ERR_INVALID_STATE",
        );
    }
    let image = call::marshal_args(&sym.args[..sym.argc as usize], js_args);
    if sym.pointer_bigint {
        call::call_and_convert_node(sym.fn_ptr, sym.ret, &image)
    } else {
        call::call_and_convert(sym.fn_ptr, sym.ret, &image)
    }
}

macro_rules! sym_thunk {
    ($name:ident $(, $a:ident)*) => {
        extern "C" fn $name(
            closure: *const ClosureHeader,
            _this: crate::closure::JsThis
            $(, $a: f64)*
        ) -> f64 {
            let args = [$($a),*];
            unsafe { invoke_from_closure(closure, &args) }
        }
    };
}

sym_thunk!(sym_thunk_0);
sym_thunk!(sym_thunk_1, a0);
sym_thunk!(sym_thunk_2, a0, a1);
sym_thunk!(sym_thunk_3, a0, a1, a2);
sym_thunk!(sym_thunk_4, a0, a1, a2, a3);
sym_thunk!(sym_thunk_5, a0, a1, a2, a3, a4);
sym_thunk!(sym_thunk_6, a0, a1, a2, a3, a4, a5);
sym_thunk!(sym_thunk_7, a0, a1, a2, a3, a4, a5, a6);
sym_thunk!(sym_thunk_8, a0, a1, a2, a3, a4, a5, a6, a7);
sym_thunk!(sym_thunk_9, a0, a1, a2, a3, a4, a5, a6, a7, a8);
sym_thunk!(sym_thunk_10, a0, a1, a2, a3, a4, a5, a6, a7, a8, a9);
sym_thunk!(sym_thunk_11, a0, a1, a2, a3, a4, a5, a6, a7, a8, a9, a10);
sym_thunk!(
    sym_thunk_12,
    a0,
    a1,
    a2,
    a3,
    a4,
    a5,
    a6,
    a7,
    a8,
    a9,
    a10,
    a11
);
sym_thunk!(
    sym_thunk_13,
    a0,
    a1,
    a2,
    a3,
    a4,
    a5,
    a6,
    a7,
    a8,
    a9,
    a10,
    a11,
    a12
);
sym_thunk!(
    sym_thunk_14,
    a0,
    a1,
    a2,
    a3,
    a4,
    a5,
    a6,
    a7,
    a8,
    a9,
    a10,
    a11,
    a12,
    a13
);
sym_thunk!(
    sym_thunk_15,
    a0,
    a1,
    a2,
    a3,
    a4,
    a5,
    a6,
    a7,
    a8,
    a9,
    a10,
    a11,
    a12,
    a13,
    a14
);
sym_thunk!(
    sym_thunk_16,
    a0,
    a1,
    a2,
    a3,
    a4,
    a5,
    a6,
    a7,
    a8,
    a9,
    a10,
    a11,
    a12,
    a13,
    a14,
    a15
);

fn sym_thunk_for(arity: usize) -> *const crate::closure::JsFunctionInfo {
    match arity {
        0 => crate::fn_info!(sym_thunk_0, 0; with_declared(0), with_length(0)),
        1 => crate::fn_info!(sym_thunk_1, 1; with_declared(1), with_length(1)),
        2 => crate::fn_info!(sym_thunk_2, 2; with_declared(2), with_length(2)),
        3 => crate::fn_info!(sym_thunk_3, 3; with_declared(3), with_length(3)),
        4 => crate::fn_info!(sym_thunk_4, 4; with_declared(4), with_length(4)),
        5 => crate::fn_info!(sym_thunk_5, 5; with_declared(5), with_length(5)),
        6 => crate::fn_info!(sym_thunk_6, 6; with_declared(6), with_length(6)),
        7 => crate::fn_info!(sym_thunk_7, 7; with_declared(7), with_length(7)),
        8 => crate::fn_info!(sym_thunk_8, 8; with_declared(8), with_length(8)),
        9 => crate::fn_info!(sym_thunk_9, 9; with_declared(9), with_length(9)),
        10 => crate::fn_info!(sym_thunk_10, 10; with_declared(10), with_length(10)),
        11 => crate::fn_info!(sym_thunk_11, 11; with_declared(11), with_length(11)),
        12 => crate::fn_info!(sym_thunk_12, 12; with_declared(12), with_length(12)),
        13 => crate::fn_info!(sym_thunk_13, 13; with_declared(13), with_length(13)),
        14 => crate::fn_info!(sym_thunk_14, 14; with_declared(14), with_length(14)),
        15 => crate::fn_info!(sym_thunk_15, 15; with_declared(15), with_length(15)),
        _ => crate::fn_info!(sym_thunk_16, 16; with_declared(16), with_length(16)),
    }
}

extern "C" fn close_thunk(closure: *const ClosureHeader, _this: crate::closure::JsThis) -> f64 {
    let lib_index = crate::closure::js_closure_get_capture_bits(closure, 0) as usize;
    close_library_index(lib_index);
    super::undefined()
}

pub(crate) fn close_library_index(lib_index: usize) {
    let mut libs = LIBS.lock().unwrap();
    if let Some(rec) = libs.get_mut(lib_index)
        && !rec.closed
    {
        rec.closed = true;
        let handle = rec.handle;
        drop(libs);
        super::callback::close_callbacks_for_library(lib_index);
        unsafe { close_library(handle) };
    }
}

/// Allocate a call-stub closure whose capture 0 is a plain (non-pointer)
/// u64 index. The capture is written as raw bits — a small integer never
/// classifies as pointer-bearing in the GC layout, so the closure stays
/// pointer-free.
fn index_closure(
    info: *const crate::closure::JsFunctionInfo,
    index: usize,
    arity: u32,
    name: &str,
) -> f64 {
    let closure = crate::closure::js_closure_alloc(info, 1);
    crate::closure::closure_set_capture_word(closure, 0, index as i64);
    crate::object::set_bound_native_closure_name(closure, name);
    crate::object::set_builtin_closure_length(closure as usize, arity);
    crate::value::js_nanbox_pointer(closure as i64)
}

extern "C" fn noop_close_thunk(
    _closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    super::undefined()
}

fn no_capture_closure(info: *const crate::closure::JsFunctionInfo, arity: u32, name: &str) -> f64 {
    let closure = crate::closure::js_closure_alloc(info, 0);
    crate::object::set_bound_native_closure_name(closure, name);
    crate::object::set_builtin_closure_length(closure as usize, arity);
    crate::value::js_nanbox_pointer(closure as i64)
}

// ── dlopen ──────────────────────────────────────────────────────────────────

fn throw_dlopen_failed(name: &str, detail: &str) -> ! {
    crate::fs::validate::throw_error_with_code(
        &format!("Failed to open library \"{name}\": {detail}"),
        "ERR_DLOPEN_FAILED",
    )
}

/// Validate one symbol signature. Returns `Err(message)` (never throws) so
/// `dlopen` can roll back its transaction before throwing at a single site.
fn validate_signature_checked(sym: &str, args: &[u8], ret: u8) -> Result<(), String> {
    let reject = |what: &str| -> String { format!("bun:ffi: symbol \"{sym}\": {what}") };
    for &t in args {
        match t {
            T_NAPI_ENV | T_NAPI_VALUE => return Err(reject("napi types are not supported")),
            T_BUFFER => return Err(reject("FFIType.buffer is not yet supported (use ptr)")),
            T_VOID => return Err(reject("void is not a valid argument type")),
            _ => {}
        }
    }
    match ret {
        T_NAPI_ENV | T_NAPI_VALUE => return Err(reject("napi types are not supported")),
        T_BUFFER => {
            return Err(reject(
                "FFIType.buffer is not yet supported (use ptr / toArrayBuffer)",
            ));
        }
        _ => {}
    }
    if args.len() > MAX_ARGS {
        return Err(reject(&format!(
            "more than {MAX_ARGS} arguments are not supported"
        )));
    }
    Ok(())
}

/// A fully validated + resolved symbol, held locally until the whole table
/// is known good. Only then are `LibRecord`/`SymRecord` committed.
struct PreparedSym {
    name: String,
    fn_ptr: usize,
    ret: u8,
    argc: usize,
    args: [u8; MAX_ARGS],
}

unsafe fn parse_bun_definition(
    name: String,
    entry: *mut crate::object::ObjectHeader,
    handle: Option<(usize, &str)>,
) -> Result<PreparedSym, (String, &'static str)> {
    let type_err = |m: String| (m, "ERR_INVALID_ARG_TYPE");
    let scope = crate::gc::RuntimeHandleScope::new();
    let entry = scope.root_raw_mut_ptr(entry);
    let mut args = [0u8; MAX_ARGS];
    let mut argc = 0usize;
    let args_value = scope.root_nanbox_f64(
        entry.with_mut_ptr(|entry: *mut crate::object::ObjectHeader| get_field(entry, "args")),
    );
    let args_jv = JSValue::from_bits(args_value.get_nanbox_f64().to_bits());
    if !args_jv.is_undefined() && !args_jv.is_null() {
        if !JSValue::from_bits(
            crate::array::js_array_is_array(args_value.get_nanbox_f64()).to_bits(),
        )
        .as_bool()
        {
            return Err(type_err(format!(
                "bun:ffi: symbol \"{name}\": args must be an array"
            )));
        }
        let args_array = || {
            crate::value::js_nanbox_get_pointer(args_value.get_nanbox_f64()) as usize
                as *const crate::array::ArrayHeader
        };
        let len = crate::array::js_array_length(args_array());
        if len as usize > MAX_ARGS {
            return Err(type_err(format!(
                "bun:ffi: symbol \"{name}\": more than {MAX_ARGS} arguments are not supported"
            )));
        }
        for j in 0..len {
            let value = crate::array::js_array_get(args_array(), j);
            args[argc] = types::parse_ffi_type_checked(f64::from_bits(value.bits()))
                .map_err(|m| type_err(format!("bun:ffi: symbol \"{name}\": {m}")))?;
            argc += 1;
        }
    }
    let returns_value =
        entry.with_mut_ptr(|entry: *mut crate::object::ObjectHeader| get_field(entry, "returns"));
    let returns_jv = JSValue::from_bits(returns_value.to_bits());
    let ret = if returns_jv.is_undefined() || returns_jv.is_null() {
        T_VOID
    } else {
        types::parse_ffi_type_checked(returns_value)
            .map_err(|m| type_err(format!("bun:ffi: symbol \"{name}\": {m}")))?
    };
    validate_signature_checked(&name, &args[..argc], ret).map_err(type_err)?;

    let ptr_value =
        entry.with_mut_ptr(|entry: *mut crate::object::ObjectHeader| get_field(entry, "ptr"));
    let ptr_jv = JSValue::from_bits(ptr_value.to_bits());
    let fn_ptr = if !ptr_jv.is_undefined() && !ptr_jv.is_null() {
        call::value_to_pointer_arg(ptr_value)
    } else if let Some((handle, path)) = handle {
        find_symbol(handle, &name)
            .ok_or_else(|| type_err(format!("Symbol \"{name}\" not found in \"{path}\"")))?
    } else {
        return Err(type_err(format!(
            "bun:ffi: symbol \"{name}\": expected a non-zero ptr"
        )));
    };
    if fn_ptr == 0 {
        return Err(type_err(format!(
            "bun:ffi: symbol \"{name}\": ptr cannot be zero"
        )));
    }

    Ok(PreparedSym {
        name,
        fn_ptr,
        ret,
        argc,
        args,
    })
}

/// Walk + validate + resolve every symbol WITHOUT mutating any global
/// registry. Returns `Err((message, code))` on the first problem so the
/// caller can `dlclose` and throw. This makes `dlopen` transactional:
/// repeated malformed calls can't grow `LIBS`/`SYMS`/leaked-name state,
/// because nothing is committed until this returns `Ok`.
unsafe fn prepare_symbols(
    handle: usize,
    path: &str,
    table: *mut crate::object::ObjectHeader,
) -> Result<Vec<PreparedSym>, (String, &'static str)> {
    let type_err = |m: String| (m, "ERR_INVALID_ARG_TYPE");

    let scope = crate::gc::RuntimeHandleScope::new();
    let table = scope.root_raw_mut_ptr(table);
    let keys = scope.root_raw_mut_ptr(table.with_mut_ptr(
        |table: *mut crate::object::ObjectHeader| crate::object::js_object_keys(table),
    ));
    let key_count = keys
        .with_mut_ptr(|keys: *mut crate::array::ArrayHeader| crate::array::js_array_length(keys));
    if key_count == 0 {
        return Err((
            format!("Failed to open library \"{path}\": Expected at least 1 symbol"),
            "ERR_DLOPEN_FAILED",
        ));
    }

    let mut prepared: Vec<PreparedSym> = Vec::with_capacity(key_count as usize);
    for i in 0..key_count {
        let key_value = keys.with_mut_ptr(|keys: *mut crate::array::ArrayHeader| {
            crate::array::js_array_get(keys, i)
        });
        let name = match value_to_owned_string(f64::from_bits(key_value.bits())) {
            Some(n) => n,
            None => continue,
        };
        let field =
            table.with_mut_ptr(|table: *mut crate::object::ObjectHeader| get_field(table, &name));
        let Some(entry) = object_ptr_of(field) else {
            return Err(type_err(format!(
                "bun:ffi: symbol \"{name}\": expected {{ args, returns }}"
            )));
        };

        prepared.push(parse_bun_definition(name, entry, Some((handle, path)))?);
    }
    Ok(prepared)
}

/// `dlopen(path, symbolTable)` → `{ symbols: { <name>: fn }, close(): void }`.
///
/// #10293 follow-up: `dlopen` on an embedded asset path.
///
/// `import lib from "./libfoo.so" with { type: "file" }` lowers to a
/// `$perryfs/<name>` virtual path, and OpenTUI's renderer is loaded exactly
/// that way: the bun-compiled binary embeds `libopentui.so` and hands the path
/// to `dlopen`. The dynamic loader only accepts a real filesystem path, so the
/// virtual one fails with "cannot open shared object file".
///
/// Materialize the embedded bytes into a temp file once per virtual path and
/// open that instead. The map keeps one file per path for the life of the
/// process, so repeated `dlopen` of the same embedded library reuses it rather
/// than writing a new copy each call.
fn materialize_virtual_library(path: &str) -> Result<String, String> {
    use std::io::Write;
    static MATERIALIZED: std::sync::OnceLock<
        std::sync::Mutex<std::collections::HashMap<String, String>>,
    > = std::sync::OnceLock::new();
    let cache = crate::once_init::get_or_init(&MATERIALIZED, || {
        std::sync::Mutex::new(std::collections::HashMap::new())
    });
    // Hold the lock across the whole materialization: two threads that both
    // miss would otherwise both try to create the file, and the second would
    // fail the exclusive create below. Once per library, never hot.
    let mut cache = cache
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some(existing) = cache.get(path) {
        return Ok(existing.clone());
    }
    let Some(bytes) = crate::embedded::lookup(path) else {
        return Err(format!("embedded library {path} is not in this binary"));
    };
    let dir = materialized_library_dir()?;
    // Key the FILE by the full virtual path, not by its basename. Two embedded
    // libraries can share a basename under different `$perryfs/` prefixes
    // (`$perryfs/a/libfoo.so` vs `$perryfs/b/libfoo.so`); naming the file after
    // the stem alone let the second materialization overwrite the first, and a
    // later load would then map the wrong library's bytes.
    let digest = {
        use std::hash::{Hash, Hasher};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        path.hash(&mut hasher);
        hasher.finish()
    };
    let stem: String = path
        .rsplit('/')
        .next()
        .unwrap_or("embedded.so")
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let mut target = dir.to_path_buf();
    target.push(format!("{digest:016x}-{stem}"));
    {
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            // `create_new` is O_CREAT|O_EXCL, so an existing file or symlink at
            // this name is refused rather than followed, and the mode is set at
            // creation so the file is never briefly readable by anyone else.
            // Owner-execute is all the loader needs.
            options.mode(0o700);
        }
        let mut file = options
            .open(&target)
            .map_err(|e| format!("create {}: {e}", target.display()))?;
        file.write_all(bytes)
            .map_err(|e| format!("write {}: {e}", target.display()))?;
        file.flush()
            .map_err(|e| format!("flush {}: {e}", target.display()))?;
    }
    let resolved = target.to_string_lossy().into_owned();
    cache.insert(path.to_string(), resolved.clone());
    Ok(resolved)
}

/// The private, process-owned directory materialized libraries live in.
///
/// Created EXCLUSIVELY (`create_dir`, never `create_dir_all`) under an
/// unpredictable name with mode 0700. A shared `/tmp` plus a guessable
/// `perry-ffi-<pid>` would let a local user pre-create the directory and plant
/// a symlink at the library's name, and the victim would `dlopen` whatever the
/// symlink pointed at (CWE-59). With the directory owned exclusively by this
/// process and every file created `O_CREAT|O_EXCL`, there is no window in
/// which another user can substitute the bytes the loader maps.
fn materialized_library_dir() -> Result<&'static std::path::Path, String> {
    static DIR: std::sync::OnceLock<Result<std::path::PathBuf, String>> =
        std::sync::OnceLock::new();
    crate::once_init::get_or_init(&DIR, || {
        let mut dir = std::env::temp_dir();
        dir.push(format!(
            "perry-ffi-{}-{:016x}",
            std::process::id(),
            unpredictable_suffix()
        ));
        let mut builder = std::fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        builder
            .create(&dir)
            .map_err(|e| format!("create {}: {e}", dir.display()))?;
        Ok(dir)
    })
    .as_ref()
    .map(std::path::PathBuf::as_path)
    .map_err(String::clone)
}

/// 64 bits a local attacker cannot guess ahead of the directory being created.
/// `/dev/urandom` when it is readable; otherwise clock + pid + an
/// ASLR-dependent address, which is weaker but still not a bare pid.
fn unpredictable_suffix() -> u64 {
    #[cfg(unix)]
    {
        use std::io::Read;
        if let Ok(mut source) = std::fs::File::open("/dev/urandom") {
            let mut buf = [0u8; 8];
            if source.read_exact(&mut buf).is_ok() {
                return u64::from_ne_bytes(buf);
            }
        }
    }
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_nanos() as u64)
        .unwrap_or(0);
    let stack = &nanos as *const u64 as u64;
    nanos ^ stack.rotate_left(17) ^ ((std::process::id() as u64) << 32)
}

pub(crate) unsafe fn dlopen_value(path_arg: f64, table_arg: f64) -> f64 {
    if !call::platform_supported() {
        crate::fs::validate::throw_error_with_code(
            "bun:ffi is not supported on this platform yet (stage 1 targets \
             unix x86_64 / aarch64, #6562)",
            "ERR_NOT_IMPLEMENTED",
        );
    }
    let Some(path) = value_to_owned_string(path_arg) else {
        crate::fs::validate::throw_type_error_with_code(
            "dlopen(path, symbols) expects a string path",
            "ERR_INVALID_ARG_TYPE",
        );
    };
    let Some(table) = object_ptr_of(table_arg) else {
        crate::fs::validate::throw_type_error_with_code(
            "dlopen(path, symbols) expects a symbols object",
            "ERR_INVALID_ARG_TYPE",
        );
    };

    crate::process::note_foreign_code();
    let handle = match open_library(Some(&path)) {
        Ok(h) => h,
        Err(msg) => throw_dlopen_failed(&path, &msg),
    };

    // TRANSACTIONAL: validate + resolve the whole table into locals first. On
    // ANY failure, dlclose the freshly-opened handle and throw — nothing was
    // committed to LIBS/SYMS, so a repeatedly-malformed dlopen cannot grow
    // loader mappings or registry/leak state.
    let prepared = match prepare_symbols(handle, &path, table) {
        Ok(p) => p,
        Err((message, code)) => {
            close_library(handle);
            crate::fs::validate::throw_error_with_code(&message, code);
        }
    };

    // Commit: register the library, then the symbols, then build JS.
    let lib_index = {
        let mut libs = LIBS.lock().unwrap();
        libs.push(LibRecord {
            handle,
            path: path.clone(),
            closed: false,
        });
        libs.len() - 1
    };

    struct Committed {
        name: String,
        sym_index: usize,
        argc: u32,
    }
    let mut committed: Vec<Committed> = Vec::with_capacity(prepared.len());
    {
        let mut syms = SYMS.lock().unwrap();
        for p in prepared {
            let leaked_name: &'static str = p.name.clone().leak();
            syms.push(SymRecord {
                fn_ptr: p.fn_ptr,
                lib: Some(lib_index),
                ret: p.ret,
                argc: p.argc as u8,
                args: p.args,
                name: leaked_name,
                pointer_bigint: false,
            });
            committed.push(Committed {
                name: p.name,
                sym_index: syms.len() - 1,
                argc: p.argc as u32,
            });
        }
    }

    // Build `{ symbols, close }` with every intermediate rooted across the
    // remaining allocations.
    let scope = crate::gc::RuntimeHandleScope::new();
    let symbols_obj = crate::object::js_object_alloc(0, committed.len() as u32);
    let symbols_handle = scope.root_raw_mut_ptr(symbols_obj);
    for p in &committed {
        let value = index_closure(sym_thunk_for(p.argc as usize), p.sym_index, p.argc, &p.name);
        let value_handle = scope.root_nanbox_f64(value);
        symbols_handle.with_mut_ptr(|symbols: *mut crate::object::ObjectHeader| {
            set_field(symbols, &p.name, value_handle.get_nanbox_f64())
        });
    }

    let close_value = index_closure(
        crate::fn_info!(close_thunk, 0; with_declared(0), with_length(0)),
        lib_index,
        0,
        "close",
    );
    let close_handle = scope.root_nanbox_f64(close_value);

    let result = crate::object::js_object_alloc(0, 2);
    let result_handle = scope.root_raw_mut_ptr(result);
    let symbols_value = symbols_handle
        .with_mut_ptr(|symbols: *mut u8| f64::from_bits(JSValue::object_ptr(symbols).bits()));
    result_handle.with_mut_ptr(|result: *mut crate::object::ObjectHeader| {
        set_field(result, "symbols", symbols_value)
    });
    result_handle.with_mut_ptr(|result: *mut crate::object::ObjectHeader| {
        set_field(result, "close", close_handle.get_nanbox_f64())
    });
    result_handle.with_mut_ptr(|result: *mut u8| f64::from_bits(JSValue::object_ptr(result).bits()))
}

fn commit_pointer_symbol(prepared: PreparedSym, pointer_bigint: bool) -> f64 {
    let argc = prepared.argc as u32;
    let name = prepared.name;
    let leaked_name: &'static str = name.clone().leak();
    let index = {
        let mut syms = SYMS.lock().unwrap();
        syms.push(SymRecord {
            fn_ptr: prepared.fn_ptr,
            lib: None,
            ret: prepared.ret,
            argc: argc as u8,
            args: prepared.args,
            name: leaked_name,
            pointer_bigint,
        });
        syms.len() - 1
    };
    index_closure(sym_thunk_for(argc as usize), index, argc, &name)
}

/// `CFunction({ ptr, args, returns })` wraps a caller-owned function pointer.
pub(crate) unsafe fn c_function_value(definition: f64) -> f64 {
    if !call::platform_supported() {
        crate::fs::validate::throw_error_with_code(
            "bun:ffi CFunction is supported only on unix x86_64 / aarch64",
            "ERR_NOT_IMPLEMENTED",
        );
    }
    let Some(entry) = object_ptr_of(definition) else {
        crate::fs::validate::throw_type_error_with_code(
            "CFunction expects a { ptr, args, returns } object",
            "ERR_INVALID_ARG_TYPE",
        );
    };
    match parse_bun_definition("CFunction".to_string(), entry, None) {
        Ok(prepared) => commit_pointer_symbol(prepared, false),
        Err((message, code)) => crate::fs::validate::throw_error_with_code(&message, code),
    }
}

/// `linkSymbols({ name: { ptr, args, returns } })` uses the same typed stubs
/// as `dlopen`, but does not own or close the supplied function pointers.
pub(crate) unsafe fn link_symbols_value(table_arg: f64) -> f64 {
    let Some(table) = object_ptr_of(table_arg) else {
        crate::fs::validate::throw_type_error_with_code(
            "linkSymbols expects a symbol definitions object",
            "ERR_INVALID_ARG_TYPE",
        );
    };
    let scope = crate::gc::RuntimeHandleScope::new();
    let table = scope.root_raw_mut_ptr(table);
    let keys = scope.root_raw_mut_ptr(table.with_mut_ptr(
        |table: *mut crate::object::ObjectHeader| crate::object::js_object_keys(table),
    ));
    let count = keys
        .with_mut_ptr(|keys: *mut crate::array::ArrayHeader| crate::array::js_array_length(keys));
    let mut prepared = Vec::with_capacity(count as usize);
    for index in 0..count {
        let key = keys.with_mut_ptr(|keys: *mut crate::array::ArrayHeader| {
            crate::array::js_array_get(keys, index)
        });
        let Some(name) = value_to_owned_string(f64::from_bits(key.bits())) else {
            continue;
        };
        let field =
            table.with_mut_ptr(|table: *mut crate::object::ObjectHeader| get_field(table, &name));
        let Some(entry) = object_ptr_of(field) else {
            crate::fs::validate::throw_type_error_with_code(
                &format!("bun:ffi: symbol \"{name}\": expected {{ ptr, args, returns }}"),
                "ERR_INVALID_ARG_TYPE",
            );
        };
        match parse_bun_definition(name, entry, None) {
            Ok(symbol) => prepared.push(symbol),
            Err((message, code)) => crate::fs::validate::throw_error_with_code(&message, code),
        }
    }

    let symbols = scope.root_raw_mut_ptr(crate::object::js_object_alloc(0, count));
    for symbol in prepared {
        let name = symbol.name.clone();
        let value = scope.root_nanbox_f64(commit_pointer_symbol(symbol, false));
        symbols.with_mut_ptr(|symbols: *mut crate::object::ObjectHeader| {
            set_field(symbols, &name, value.get_nanbox_f64())
        });
    }
    let close = scope.root_nanbox_f64(no_capture_closure(
        crate::fn_info!(noop_close_thunk, 0; with_declared(0), with_length(0)),
        0,
        "close",
    ));
    let result = scope.root_raw_mut_ptr(crate::object::js_object_alloc(0, 2));
    let symbols_value = symbols
        .with_mut_ptr(|symbols: *mut u8| f64::from_bits(JSValue::object_ptr(symbols).bits()));
    result.with_mut_ptr(|result: *mut crate::object::ObjectHeader| {
        set_field(result, "symbols", symbols_value)
    });
    result.with_mut_ptr(|result: *mut crate::object::ObjectHeader| {
        set_field(result, "close", close.get_nanbox_f64())
    });
    result.with_mut_ptr(|result: *mut u8| f64::from_bits(JSValue::object_ptr(result).bits()))
}

/// Return deterministic diagnostics for Bun's development-only `viewSource`
/// helper. Perry uses one shared native assembly thunk rather than generated
/// JavaScript, so the useful source description is the signature inventory.
pub(crate) unsafe fn view_source_value(definitions: f64) -> f64 {
    let Some(table) = object_ptr_of(definitions) else {
        crate::fs::validate::throw_type_error_with_code(
            "viewSource expects a symbol definitions object",
            "ERR_INVALID_ARG_TYPE",
        );
    };
    let scope = crate::gc::RuntimeHandleScope::new();
    let table = scope.root_raw_mut_ptr(table);
    let keys = scope.root_raw_mut_ptr(table.with_mut_ptr(
        |table: *mut crate::object::ObjectHeader| crate::object::js_object_keys(table),
    ));
    let count = keys
        .with_mut_ptr(|keys: *mut crate::array::ArrayHeader| crate::array::js_array_length(keys));
    let mut result = crate::array::js_array_alloc(count);
    let result_handle = scope.root_raw_mut_ptr(result);
    for index in 0..count {
        let key = keys.with_mut_ptr(|keys: *mut crate::array::ArrayHeader| {
            crate::array::js_array_get(keys, index)
        });
        let name = value_to_owned_string(f64::from_bits(key.bits()))
            .unwrap_or_else(|| "<symbol>".to_string());
        let line = super::string_value(&format!("/* Perry C-ABI scalar thunk for {name} */"));
        result = result_handle.with_mut_ptr(|result: *mut crate::array::ArrayHeader| {
            crate::array::js_array_push_f64(result, line)
        });
        result_handle.set_raw_mut_ptr(result);
    }
    result_handle.with_mut_ptr(|result: *mut u8| f64::from_bits(JSValue::object_ptr(result).bits()))
}

// ── node:ffi compatibility ─────────────────────────────────────────────────

pub(crate) unsafe fn parse_node_ffi_type(value: f64, is_return: bool) -> Result<u8, String> {
    let jv = JSValue::from_bits(value.to_bits());
    if !jv.is_any_string() {
        return types::parse_ffi_type_checked(value);
    }
    let name = value_to_owned_string(value).unwrap_or_default();
    let ty = match name.as_str() {
        "void" if is_return => T_VOID,
        "char" | "i8" | "int8" | "int8_t" => types::T_I8,
        "u8" | "uint8" | "uint8_t" => types::T_U8,
        "i16" | "int16" | "int16_t" => types::T_I16,
        "u16" | "uint16" | "uint16_t" => types::T_U16,
        "i32" | "int" | "int32" | "int32_t" => types::T_I32,
        "u32" | "uint" | "uint32" | "uint32_t" => types::T_U32,
        "i64" | "int64" | "int64_t" | "isize" => types::T_I64,
        "u64" | "uint64" | "uint64_t" | "usize" => types::T_U64,
        "f32" | "float" | "float32" => types::T_F32,
        "f64" | "double" | "float64" => types::T_F64,
        "bool" => types::T_U8,
        "pointer" | "ptr" | "void*" | "buffer" | "arraybuffer" => types::T_PTR,
        "function" | "callback" | "fn" => types::T_FUNCTION,
        "string" | "str" | "cstring" => types::T_CSTRING,
        _ => return Err(format!("node:ffi: unsupported FFI type \"{name}\"")),
    };
    if ty == T_VOID && !is_return {
        return Err("node:ffi: void is not a valid argument type".to_string());
    }
    Ok(ty)
}

unsafe fn parse_node_definition(
    name: String,
    entry: *mut crate::object::ObjectHeader,
    handle: usize,
    path: &str,
) -> Result<PreparedSym, String> {
    let scope = crate::gc::RuntimeHandleScope::new();
    let entry = scope.root_raw_mut_ptr(entry);
    let arguments = scope.root_nanbox_f64(
        entry.with_mut_ptr(|entry: *mut crate::object::ObjectHeader| get_field(entry, "arguments")),
    );
    let arguments_jv = JSValue::from_bits(arguments.get_nanbox_f64().to_bits());
    let argc = if arguments_jv.is_undefined() || arguments_jv.is_null() {
        0
    } else if JSValue::from_bits(
        crate::array::js_array_is_array(arguments.get_nanbox_f64()).to_bits(),
    )
    .as_bool()
    {
        let array = crate::value::js_nanbox_get_pointer(arguments.get_nanbox_f64()) as usize
            as *const crate::array::ArrayHeader;
        crate::array::js_array_length(array) as usize
    } else {
        return Err(format!(
            "node:ffi: symbol \"{name}\": arguments must be an array"
        ));
    };
    if argc > MAX_ARGS {
        return Err(format!(
            "node:ffi: symbol \"{name}\": more than {MAX_ARGS} arguments are not supported"
        ));
    }
    let mut args = [T_VOID; MAX_ARGS];
    for (index, slot) in args.iter_mut().take(argc).enumerate() {
        let array = crate::value::js_nanbox_get_pointer(arguments.get_nanbox_f64()) as usize
            as *const crate::array::ArrayHeader;
        let value = crate::array::js_array_get(array, index as u32);
        *slot = parse_node_ffi_type(f64::from_bits(value.bits()), false)?;
    }
    let return_value =
        entry.with_mut_ptr(|entry: *mut crate::object::ObjectHeader| get_field(entry, "return"));
    let return_jv = JSValue::from_bits(return_value.to_bits());
    let ret = if return_jv.is_undefined() || return_jv.is_null() {
        T_VOID
    } else {
        parse_node_ffi_type(return_value, true)?
    };
    validate_signature_checked(&name, &args[..argc], ret)?;
    let fn_ptr = find_symbol(handle, &name)
        .ok_or_else(|| format!("Symbol \"{name}\" not found in \"{path}\""))?;
    Ok(PreparedSym {
        name,
        fn_ptr,
        ret,
        argc,
        args,
    })
}

extern "C" fn node_register_callback_thunk(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    signature: f64,
    callback: f64,
) -> f64 {
    let lib = crate::closure::js_closure_get_capture_bits(closure, 0) as usize;
    unsafe { super::callback::node_register_callback_value(lib, signature, callback) }
}

extern "C" fn node_unregister_callback_thunk(
    _closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    pointer: f64,
) -> f64 {
    unsafe { super::callback::node_unregister_callback_value(pointer) }
}

/// Node 26's `ffi.dlopen(path, definitions)` compatibility shape used by
/// OpenTUI's Node adapter: `{ lib, functions }` with callbacks rooted by lib.
pub(crate) unsafe fn node_dlopen_value(path_arg: f64, definitions_arg: f64) -> f64 {
    if !call::platform_supported() {
        crate::fs::validate::throw_error_with_code(
            "node:ffi is supported only on unix x86_64 / aarch64",
            "ERR_NOT_IMPLEMENTED",
        );
    }
    let path_jv = JSValue::from_bits(path_arg.to_bits());
    let path = if path_jv.is_null() || path_jv.is_undefined() {
        None
    } else {
        Some(value_to_owned_string(path_arg).unwrap_or_else(|| {
            crate::fs::validate::throw_type_error_with_code(
                "ffi.dlopen(path, definitions) expects a string or null path",
                "ERR_INVALID_ARG_TYPE",
            )
        }))
    };
    let label = path.as_deref().unwrap_or("<current process>");
    let Some(table) = object_ptr_of(definitions_arg) else {
        crate::fs::validate::throw_type_error_with_code(
            "ffi.dlopen(path, definitions) expects a definitions object",
            "ERR_INVALID_ARG_TYPE",
        );
    };
    crate::process::note_foreign_code();
    let handle = match open_library(path.as_deref()) {
        Ok(handle) => handle,
        Err(message) => throw_dlopen_failed(label, &message),
    };
    let scope = crate::gc::RuntimeHandleScope::new();
    let table = scope.root_raw_mut_ptr(table);
    let keys = scope.root_raw_mut_ptr(table.with_mut_ptr(
        |table: *mut crate::object::ObjectHeader| crate::object::js_object_keys(table),
    ));
    let count = keys
        .with_mut_ptr(|keys: *mut crate::array::ArrayHeader| crate::array::js_array_length(keys));
    let mut prepared = Vec::with_capacity(count as usize);
    for index in 0..count {
        let key = keys.with_mut_ptr(|keys: *mut crate::array::ArrayHeader| {
            crate::array::js_array_get(keys, index)
        });
        let Some(name) = value_to_owned_string(f64::from_bits(key.bits())) else {
            continue;
        };
        let field =
            table.with_mut_ptr(|table: *mut crate::object::ObjectHeader| get_field(table, &name));
        let Some(entry) = object_ptr_of(field) else {
            close_library(handle);
            crate::fs::validate::throw_type_error_with_code(
                &format!("node:ffi: symbol \"{name}\": expected a signature object"),
                "ERR_INVALID_ARG_TYPE",
            );
        };
        match parse_node_definition(name, entry, handle, label) {
            Ok(symbol) => prepared.push(symbol),
            Err(message) => {
                close_library(handle);
                crate::fs::validate::throw_type_error_with_code(&message, "ERR_INVALID_ARG_TYPE");
            }
        }
    }

    let lib_index = {
        let mut libs = LIBS.lock().unwrap();
        libs.push(LibRecord {
            handle,
            path: label.to_string(),
            closed: false,
        });
        libs.len() - 1
    };
    let functions = scope.root_raw_mut_ptr(crate::object::js_object_alloc(0, count));
    for symbol in prepared {
        let name = symbol.name.clone();
        let argc = symbol.argc as u32;
        let leaked_name: &'static str = name.clone().leak();
        let sym_index = {
            let mut syms = SYMS.lock().unwrap();
            syms.push(SymRecord {
                fn_ptr: symbol.fn_ptr,
                lib: Some(lib_index),
                ret: symbol.ret,
                argc: argc as u8,
                args: symbol.args,
                name: leaked_name,
                pointer_bigint: true,
            });
            syms.len() - 1
        };
        let function = scope.root_nanbox_f64(index_closure(
            sym_thunk_for(argc as usize),
            sym_index,
            argc,
            &name,
        ));
        let pointer = scope.root_nanbox_f64(call::bigint_value_u64(symbol.fn_ptr as u64));
        let function_object = crate::value::js_nanbox_get_pointer(function.get_nanbox_f64())
            as usize as *mut crate::object::ObjectHeader;
        set_field(function_object, "pointer", pointer.get_nanbox_f64());
        functions.with_mut_ptr(|functions: *mut crate::object::ObjectHeader| {
            set_field(functions, &name, function.get_nanbox_f64())
        });
    }

    let lib = scope.root_raw_mut_ptr(crate::object::js_object_alloc(0, 3));
    let close = scope.root_nanbox_f64(index_closure(
        crate::fn_info!(close_thunk, 0; with_declared(0), with_length(0)),
        lib_index,
        0,
        "close",
    ));
    let register = scope.root_nanbox_f64(index_closure(
        crate::fn_info!(node_register_callback_thunk, 2; with_declared(2), with_length(2)),
        lib_index,
        2,
        "registerCallback",
    ));
    let unregister = scope.root_nanbox_f64(index_closure(
        crate::fn_info!(node_unregister_callback_thunk, 1; with_declared(1), with_length(1)),
        lib_index,
        1,
        "unregisterCallback",
    ));
    lib.with_mut_ptr(|lib: *mut crate::object::ObjectHeader| {
        set_field(lib, "close", close.get_nanbox_f64())
    });
    lib.with_mut_ptr(|lib: *mut crate::object::ObjectHeader| {
        set_field(lib, "registerCallback", register.get_nanbox_f64())
    });
    lib.with_mut_ptr(|lib: *mut crate::object::ObjectHeader| {
        set_field(lib, "unregisterCallback", unregister.get_nanbox_f64())
    });
    let result = scope.root_raw_mut_ptr(crate::object::js_object_alloc(0, 2));
    let lib_value =
        lib.with_mut_ptr(|lib: *mut u8| f64::from_bits(JSValue::object_ptr(lib).bits()));
    result.with_mut_ptr(|result: *mut crate::object::ObjectHeader| {
        set_field(result, "lib", lib_value)
    });
    let functions_value = functions
        .with_mut_ptr(|functions: *mut u8| f64::from_bits(JSValue::object_ptr(functions).bits()));
    result.with_mut_ptr(|result: *mut crate::object::ObjectHeader| {
        set_field(result, "functions", functions_value)
    });
    result.with_mut_ptr(|result: *mut u8| f64::from_bits(JSValue::object_ptr(result).bits()))
}

// ── ptr / CString ───────────────────────────────────────────────────────────

/// `ptr(view[, byteOffset])` → number address of the view's bytes.
///
/// Lifetime contract (see the module doc in `mod.rs`): the address is the
/// buffer's non-moving inline storage (resolved through the view registry
/// to the ultimate backing); it stays valid while the JS object is alive
/// and un-detached. `ptr()` does not root the object.
pub(crate) unsafe fn ptr_value(view_arg: f64, offset_arg: f64) -> f64 {
    let Some((data, len)) = call::value_buffer_span(view_arg) else {
        let jv = JSValue::from_bits(view_arg.to_bits());
        if jv.is_any_string() {
            crate::fs::validate::throw_type_error_with_code(
                "To convert a string to a pointer, encode it as a buffer",
                "ERR_INVALID_ARG_TYPE",
            );
        }
        crate::fs::validate::throw_type_error_with_code(
            "ptr(view) expects a TypedArray, Buffer, ArrayBuffer or DataView",
            "ERR_INVALID_ARG_TYPE",
        );
    };
    let offset_jv = JSValue::from_bits(offset_arg.to_bits());
    let offset = if offset_jv.is_number() {
        offset_jv.as_number() as i64
    } else {
        0
    };
    if offset < 0 || offset as usize > len {
        crate::fs::validate::throw_range_error_named(
            &format!("ptr(view, byteOffset): byteOffset {offset} is out of range (0..={len})"),
            "ERR_OUT_OF_RANGE",
        );
    }
    super::number_value(data as usize as f64 + offset as f64)
}

/// `CString(ptr[, byteOffset[, byteLength]])` → JS string.
///
/// Stage-1 divergence from Bun (documented): returns a primitive string
/// rather than a `String` subclass carrying `.ptr` — the decoded text is
/// identical. A falsy pointer returns an empty string; `cstring` function
/// returns still use `null` for a native NULL pointer.
pub(crate) unsafe fn cstring_value(ptr_arg: f64, offset_arg: f64, length_arg: f64) -> f64 {
    let jv = JSValue::from_bits(ptr_arg.to_bits());
    // `managed_end`: exclusive upper bound of the SOURCE's managed storage,
    // when we know it (a Buffer / TypedArray / ArrayBuffer / DataView). For a
    // raw numeric/bigint pointer there is no managed length — like Bun, we
    // then trust the caller. When it IS a managed buffer, every read below is
    // clamped to `[base, managed_end)` so a bogus offset/length can't scan or
    // slice past the buffer's own bytes.
    let (base, managed_end): (usize, Option<usize>) = if jv.is_undefined() || jv.is_null() {
        (0, None)
    } else if jv.is_number() {
        (jv.as_number() as i64 as usize, None)
    } else if jv.is_bigint() {
        let b = crate::value::js_nanbox_get_bigint(ptr_arg);
        let addr = if b == 0 {
            0
        } else {
            (*(b as usize as *const crate::bigint::BigIntHeader)).limbs[0] as usize
        };
        (addr, None)
    } else if let Some((data, len)) = call::value_buffer_span(ptr_arg) {
        (data as usize, Some(data as usize + len))
    } else {
        crate::fs::validate::throw_type_error_with_code(
            "CString(ptr) expects a pointer",
            "ERR_INVALID_ARG_TYPE",
        );
    };
    if base == 0 {
        return super::string_value("");
    }
    let offset_jv = JSValue::from_bits(offset_arg.to_bits());
    let offset = if offset_jv.is_number() {
        offset_jv.as_number() as i64
    } else {
        0
    };
    let start = (base as i64 + offset.max(0)) as usize;
    // Clamp the start into the managed storage (a start past the end yields an
    // empty read rather than an OOB scan).
    if let Some(end) = managed_end
        && start > end
    {
        return super::string_value("");
    }
    let length_jv = JSValue::from_bits(length_arg.to_bits());
    let explicit_len = if length_jv.is_number() {
        Some(length_jv.as_number() as i64)
    } else {
        None
    };
    match explicit_len {
        Some(n) if n >= 0 => {
            let mut len = n as usize;
            if let Some(end) = managed_end {
                len = len.min(end - start); // never slice past the buffer
            }
            let bytes = std::slice::from_raw_parts(start as *const u8, len);
            match std::str::from_utf8(bytes) {
                Ok(s) => super::string_value(s),
                Err(_) => super::string_value(&String::from_utf8_lossy(bytes)),
            }
        }
        // NUL-terminated scan: bounded to the managed storage when known.
        _ => match managed_end {
            Some(end) => {
                let max = end - start;
                let base_ptr = start as *const u8;
                let mut len = 0usize;
                while len < max && *base_ptr.add(len) != 0 {
                    len += 1;
                }
                let bytes = std::slice::from_raw_parts(base_ptr, len);
                match std::str::from_utf8(bytes) {
                    Ok(s) => super::string_value(s),
                    Err(_) => super::string_value(&String::from_utf8_lossy(bytes)),
                }
            }
            None => call::read_cstring_value(start),
        },
    }
}

// ── tests ───────────────────────────────────────────────────────────────────
//
// Cargo-visible on every PR: the dlopen-time signature-validation ERROR
// CONTRACT (the same rejections the e2e drives through a compiled binary,
// but reachable without `cc` + a dylib). `validate_signature_checked` is a
// pure function over the marshalled type bytes, so no runtime init is needed.

#[cfg(test)]
mod tests {
    // T_BUFFER / T_NAPI_* / T_VOID come in via `use super::*`
    // (re-exported from the module-level `use super::types::{...}`); pull the
    // remaining constants the tests need directly.
    use super::super::types::{T_CSTRING, T_F64, T_FUNCTION, T_I32, T_PTR, T_U64};
    use super::*;

    /// A throw does not run the drops of the frame it leaves, so a lock held
    /// at the throw stays locked, and every later call of a symbol waits for it.
    #[test]
    fn the_throw_for_an_unknown_symbol_leaves_the_table_unlocked() {
        crate::gc::gc_init();
        let stub = crate::closure::js_closure_alloc(
            crate::fn_info!(sym_thunk_0, 0; with_declared(0), with_length(0)),
            1,
        );
        crate::closure::js_closure_set_capture_bits(stub, 0, 0xffff_ffff);
        let thrown = crate::exception::catch_thrown(|| unsafe { invoke_from_closure(stub, &[]) });
        assert!(thrown.is_err(), "premise: the call threw");
        // Another test may hold the lock for a moment.
        let free = (0..400).any(|_| {
            std::thread::sleep(std::time::Duration::from_millis(5));
            SYMS.try_lock().is_ok()
        });
        assert!(free, "the table is still locked");
    }

    #[test]
    fn accepts_a_valid_scalar_signature() {
        // bun-pty's spawn: (cstring, cstring, cstring, i32, i32) -> i32.
        let args = [T_CSTRING, T_CSTRING, T_CSTRING, T_I32, T_I32];
        assert!(validate_signature_checked("bun_pty_spawn", &args, T_I32).is_ok());
        // void return is valid.
        assert!(validate_signature_checked("f", &[T_PTR, T_I32], T_VOID).is_ok());
        // zero-arg is valid.
        assert!(validate_signature_checked("f", &[], T_U64).is_ok());
    }

    #[test]
    fn accepts_function_pointer_types() {
        assert!(validate_signature_checked("f", &[T_FUNCTION], T_VOID).is_ok());
        assert!(validate_signature_checked("f", &[T_I32], T_FUNCTION).is_ok());
    }

    #[test]
    fn rejects_napi_buffer_and_void_arg() {
        assert!(validate_signature_checked("f", &[T_NAPI_ENV], T_VOID).is_err());
        assert!(validate_signature_checked("f", &[T_NAPI_VALUE], T_VOID).is_err());
        assert!(validate_signature_checked("f", &[T_BUFFER], T_VOID).is_err());
        // void is a valid RETURN but never a valid ARGUMENT.
        let e = validate_signature_checked("f", &[T_VOID], T_I32).unwrap_err();
        assert!(e.contains("void is not a valid argument"), "{e}");
    }

    #[test]
    fn accepts_stack_arguments_up_to_the_public_limit() {
        // OpenTUI reaches 14 scalar arguments and FFF reaches 13. Both must
        // pass validation; the ABI shim places overflow arguments on stack.
        assert!(validate_signature_checked("opentui", &[T_I32; 14], T_VOID).is_ok());
        assert!(validate_signature_checked("fff", &[T_I32; 13], T_VOID).is_ok());
        assert!(validate_signature_checked("max", &[T_F64; MAX_ARGS], T_VOID).is_ok());
    }

    #[test]
    fn error_messages_name_the_symbol() {
        let e = validate_signature_checked("my_symbol", &[T_VOID], T_VOID).unwrap_err();
        assert!(e.contains("my_symbol"), "{e}");
    }
}
