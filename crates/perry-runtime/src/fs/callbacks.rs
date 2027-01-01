//! Callback-style fs APIs — pre-flight probe + (err, value) dispatch.

use crate::closure::ClosureHeader;

use super::*;

// The callback forms declare what their bodies do (realm_decl): the argument
// checks (a type error formats the received value: ShallowInspect), the
// option reads, and the callback at every position the body takes it from
// (`extract_closure_ptr` picks it; one declaration covers every dispatch arm
// of the name). The callback runs from a later event-loop task
// (`defer_fs_callback`, FSREQCALLBACK: `this` undefined, but `readFile`'s is
// node's `ReadFileContext`, an object declared `unknown`; a throw is the
// host's) with `(err)` / `(err, undefined)` or `(null[, value])`; `err` is
// the runtime-made fs Error (`runtime_error`: errno, code, syscall, path,
// dest are own primitives).

crate::realm_decl! { "node:fs.readFile", effects = { path(arg(0)); coerce(arg(1), ShallowInspect); reads(field(arg(1), encoding)); reads(field(arg(1), flag)); reads(field(arg(1), flags)); coerce(arg(2), ShallowInspect); calls(arg(1), this = unknown, args = [prim(null), prim(str) | fresh(Buffer.prototype)], throws = host); calls(arg(2), this = unknown, args = [prim(null), prim(str) | fresh(Buffer.prototype)], throws = host); calls(arg(1), this = unknown, args = [runtime_error], throws = host); calls(arg(2), this = unknown, args = [runtime_error], throws = host); stores(fresh); returns(prim(undefined)) } }
#[unsafe(no_mangle)]
pub extern "C" fn js_fs_read_file_callback(path_value: f64, encoding: f64, callback: f64) -> f64 {
    const TAG_UNDEFINED: u64 = 0x7FFC_0000_0000_0001;
    const TAG_NULL: u64 = 0x7FFC_0000_0000_0002;

    let cb_ptr = callback_from_options_arg(encoding, callback);
    let encoding_is_callback = !extract_closure_ptr(encoding).is_null();
    let encoding = if encoding_is_callback {
        f64::from_bits(TAG_UNDEFINED)
    } else {
        crate::fs::validate::validate_string_or_object_options("options", encoding)
    };
    let [path_value, _, encoding, cb_value] = with_checked_flag([
        path_value,
        f64::from_bits(TAG_UNDEFINED),
        encoding,
        crate::value::js_nanbox_pointer(cb_ptr as i64),
    ]);
    let cb_ptr = extract_closure_ptr(cb_value);
    let text_encoding = read_file_encoding(encoding);
    // One read decides both arms. The old pre-flight `stat` probe only saw a
    // missing path, so a directory reached the reader, whose failure became
    // `(null, undefined)` for a Buffer and a synchronous throw for a string
    // (#10452); Node reports `EISDIR ... read` through the callback.
    // A failed read calls back with the error alone, as node does.
    let ok;
    let err;
    let args: &[f64] =
        match unsafe { read_file_value_result(path_value, encoding, text_encoding.as_deref()) } {
            Ok(data_val) => {
                ok = [f64::from_bits(TAG_NULL), data_val];
                &ok
            }
            Err(err_val) => {
                err = [err_val.value()];
                &err
            }
        };
    if !cb_ptr.is_null() {
        // Node reaches the callback of a descriptor read from JS.
        let on_request = crate::fs::numeric_fd_value(path_value).is_none();
        defer_fs_callback_chain(cb_ptr, args, 4, on_request);
    }
    f64::from_bits(TAG_UNDEFINED)
}

fn required_callback(value: f64) -> *const ClosureHeader {
    crate::fs::validate::validate_required_callback("cb", value)
}

fn required_callback_named(arg_name: &str, value: f64) -> *const ClosureHeader {
    crate::fs::validate::validate_required_callback(arg_name, value)
}

fn is_undefined_value(value: f64) -> bool {
    crate::value::JSValue::from_bits(value.to_bits()).is_undefined()
}

fn callback_or_arg2(arg1: f64, arg2: f64) -> *const ClosureHeader {
    let first = extract_closure_ptr(arg1);
    if !first.is_null() {
        first
    } else {
        required_callback(arg2)
    }
}

fn callback_or_arg2_named(arg_name: &str, arg1: f64, arg2: f64) -> *const ClosureHeader {
    let first = extract_closure_ptr(arg1);
    if !first.is_null() {
        first
    } else {
        required_callback_named(arg_name, arg2)
    }
}

fn callback_or_arg3(arg2: f64, arg3: f64) -> *const ClosureHeader {
    let second = extract_closure_ptr(arg2);
    if !second.is_null() {
        second
    } else {
        required_callback(arg3)
    }
}

fn callback_or_symlink_type_arg(arg2: f64, arg3: f64) -> *const ClosureHeader {
    let fourth = extract_closure_ptr(arg3);
    if !fourth.is_null() {
        return fourth;
    }
    if !is_undefined_value(arg3) {
        return required_callback(arg3);
    }

    let third = extract_closure_ptr(arg2);
    if !third.is_null() {
        third
    } else {
        required_callback(arg2)
    }
}

fn callback_from_options_arg(options: f64, callback: f64) -> *const ClosureHeader {
    let cb = extract_closure_ptr(callback);
    if !cb.is_null() {
        cb
    } else if crate::value::js_is_truthy(callback) != 0 {
        required_callback(callback)
    } else {
        let options_cb = extract_closure_ptr(options);
        if !options_cb.is_null() {
            options_cb
        } else {
            required_callback(options)
        }
    }
}

fn catch_callback_throw(call: impl FnOnce() -> f64) -> Result<f64, f64> {
    crate::exception::catch_js_throw(call)
}

/// Deliver an fs completion on a later event-loop turn under a real
/// `FSREQCALLBACK` async resource. The timer queue roots both the callback and
/// values and brackets invocation with init/before/after/destroy, so every
/// callback-style fs API gets Node-compatible timing, hook ancestry, resource
/// identity, and AsyncLocalStorage propagation through one path.
pub(super) fn defer_fs_callback(callback: *const ClosureHeader, args: &[f64]) {
    if callback.is_null() {
        return;
    }
    crate::timer::schedule_native_callback(callback as i64, args, "FSREQCALLBACK");
}

fn defer_fs_callback_chain(
    callback: *const ClosureHeader,
    args: &[f64],
    count: usize,
    on_request: bool,
) {
    crate::timer::schedule_native_callback_chain(
        callback as i64,
        args,
        "FSREQCALLBACK",
        count,
        on_request,
    );
}

/// A callback node calls on its request object (`WriteFileJob`,
/// `FSReqCallback`): `this` is an object.
pub(crate) fn call_request_cb(callback: *const ClosureHeader, result: f64) {
    crate::timer::schedule_native_job_callback(callback as i64, &[result], "FSREQCALLBACK");
}

pub(crate) fn call_cb0(callback: *const ClosureHeader) {
    defer_fs_callback(callback, &[f64::from_bits(0x7FFC_0000_0000_0002)]);
}

/// Invoke a value op's callback with its error alone, as node does (an
/// fs request that fails calls back `(err)`, never `(err, undefined)`).
/// Used by read-style ops when the pre-flight probe detected an io::Error.
pub(crate) unsafe fn call_cb_err2(callback: *const ClosureHeader, err_val: f64) {
    if !callback.is_null() {
        defer_fs_callback(callback, &[err_val]);
    }
}

/// Invoke a 1-arg callback with (err). Used by void ops (mkdir/unlink/rm/…)
/// when the pre-flight probe detected an io::Error.
pub(crate) unsafe fn call_cb_err1(callback: *const ClosureHeader, err_val: f64) {
    defer_fs_callback(callback, &[err_val]);
}

/// Node opens a path, and so refuses an unknown flag, before `readFile`,
/// `writeFile` and `appendFile` return. `args` are the path, the data, the options and the
/// callback; the answer is them at their addresses after the options were read.
pub(crate) fn with_checked_flag(args: [f64; 4]) -> [f64; 4] {
    if crate::fs::numeric_fd_value(args[0]).is_some() {
        return args;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let args = args.map(|arg| scope.root_nanbox_f64(arg));
    if let Some(flag) = crate::fs::given_flag(args[2].get_nanbox_f64()) {
        crate::fs::require_open_flag(flag);
    }
    args.map(|arg| arg.get_nanbox_f64())
}

/// `fs.writeFile(path, data, callback)` — the write is parked on a later
/// event-loop turn (#9442), then the callback is delivered.
#[unsafe(no_mangle)]
pub extern "C" fn js_fs_write_file_callback(
    path_value: f64,
    content_value: f64,
    arg2: f64,
    arg3: f64,
) -> f64 {
    const TAG_UNDEFINED: u64 = 0x7FFC_0000_0000_0001;
    let options = if extract_closure_ptr(arg2).is_null() {
        arg2
    } else {
        f64::from_bits(TAG_UNDEFINED)
    };
    let cb_value = crate::value::js_nanbox_pointer(callback_from_options_arg(arg2, arg3) as i64);
    validate_write_file_source(content_value);
    let [path_value, content_value, options, cb_value] =
        with_checked_flag([path_value, content_value, options, cb_value]);
    let cb = extract_closure_ptr(cb_value);
    if let Some(err_val) = unsafe { fs_callback_write_parent_error(path_value, "open") } {
        call_request_cb(cb, err_val);
        return f64::from_bits(TAG_UNDEFINED);
    }
    // #9442: park the write instead of performing it here. Node hands
    // `writeFile` to the thread pool and returns; a `process.exit()` in the
    // same tick abandons it, and perry must abandon it too.
    defer_write_file_callback(path_value, content_value, options, cb);
    f64::from_bits(TAG_UNDEFINED)
}

/// `fs.appendFile(path, data, callback)` — the append is parked on a later
/// event-loop turn (#9442), then the callback is delivered.
#[unsafe(no_mangle)]
pub extern "C" fn js_fs_append_file_callback(
    path_value: f64,
    content_value: f64,
    arg2: f64,
    arg3: f64,
) -> f64 {
    const TAG_UNDEFINED: u64 = 0x7FFC_0000_0000_0001;
    let options = if extract_closure_ptr(arg2).is_null() {
        arg2
    } else {
        f64::from_bits(TAG_UNDEFINED)
    };
    let cb_value = crate::value::js_nanbox_pointer(callback_from_options_arg(arg2, arg3) as i64);
    validate_direct_write_data(content_value);
    let [path_value, content_value, options, cb_value] =
        with_checked_flag([path_value, content_value, options, cb_value]);
    let cb = extract_closure_ptr(cb_value);
    if let Some(err_val) = unsafe { fs_callback_write_parent_error(path_value, "open") } {
        call_request_cb(cb, err_val);
        return f64::from_bits(TAG_UNDEFINED);
    }
    // #9442: park the write instead of performing it here. Node hands
    // `appendFile` to the thread pool and returns; a `process.exit()` in the
    // same tick abandons it, and perry must abandon it too.
    defer_append_file_callback(path_value, content_value, options, cb);
    f64::from_bits(TAG_UNDEFINED)
}

// `fs.mkdir(path[, options], callback)` — sync mkdir + immediate callback.
crate::realm_decl! { "node:fs.mkdir", effects = { path(arg(0)); reads(field(arg(1), recursive)); reads(field(arg(1), mode)); coerce(field(arg(1), recursive), ShallowInspect); coerce(arg(2), ShallowInspect); calls(arg(1), this = prim(undefined), args = [runtime_error | prim(null)], throws = host); calls(arg(1), this = prim(undefined), args = [prim(null), prim(str)], throws = host); calls(arg(2), this = prim(undefined), args = [runtime_error | prim(null)], throws = host); calls(arg(2), this = prim(undefined), args = [prim(null), prim(str)], throws = host); stores(fresh); returns(prim(undefined)) } }
#[unsafe(no_mangle)]
pub extern "C" fn js_fs_mkdir_callback(path_value: f64, arg1: f64, arg2: f64) -> f64 {
    const TAG_UNDEFINED: u64 = 0x7FFC_0000_0000_0001;
    let options = if extract_closure_ptr(arg1).is_null() {
        arg1
    } else {
        f64::from_bits(TAG_UNDEFINED)
    };
    let cb = callback_or_arg2(arg1, arg2);
    unsafe {
        match js_fs_mkdir_result(path_value, options, "options.mode") {
            Ok(None) => call_cb0(cb),
            Ok(first) => defer_fs_callback(
                cb,
                &[
                    f64::from_bits(0x7FFC_0000_0000_0002),
                    super::mkdir_result_value(first),
                ],
            ),
            Err(err_val) => {
                call_cb_err1(cb, err_val.value());
                return f64::from_bits(TAG_UNDEFINED);
            }
        }
    }
    f64::from_bits(TAG_UNDEFINED)
}

// `fs.unlink(path, callback)` — normally sync unlink + immediate callback.
// If a write to the same path is parked, the unlink joins its timer queue so
// it cannot overtake that write (#9574).
crate::realm_decl! { "node:fs.unlink", effects = { path(arg(0)); coerce(arg(1), ShallowInspect); calls(arg(1), this = prim(undefined), args = [runtime_error | prim(null)], throws = host); stores(fresh); returns(prim(undefined)) } }
#[unsafe(no_mangle)]
pub extern "C" fn js_fs_unlink_callback(path_value: f64, callback: f64) -> f64 {
    const TAG_UNDEFINED: u64 = 0x7FFC_0000_0000_0001;
    let cb = required_callback(callback);
    if has_pending_path_write(path_value) {
        defer_unlink_callback(path_value, cb);
        return f64::from_bits(TAG_UNDEFINED);
    }
    unsafe {
        match js_fs_unlink_result(path_value) {
            Ok(()) => call_cb0(cb),
            Err(err_val) => {
                call_cb_err1(cb, err_val.value());
                return f64::from_bits(TAG_UNDEFINED);
            }
        }
    }
    f64::from_bits(TAG_UNDEFINED)
}

// `fs.rm(path[, options], callback)` — recursive sync removal + immediate callback.
crate::realm_decl! { "node:fs.rm", effects = { path(arg(0)); coerce(arg(1), ShallowInspect); reads(field(arg(1), force)); reads(field(arg(1), recursive)); coerce(arg(2), ShallowInspect); calls(arg(1), this = prim(undefined), args = [runtime_error | prim(null)], throws = host); calls(arg(2), this = prim(undefined), args = [runtime_error | prim(null)], throws = host); stores(fresh); returns(prim(undefined)) } }
#[unsafe(no_mangle)]
pub extern "C" fn js_fs_rm_callback(path_value: f64, arg1: f64, arg2: f64) -> f64 {
    const TAG_UNDEFINED: u64 = 0x7FFC_0000_0000_0001;
    let options = if extract_closure_ptr(arg1).is_null() {
        arg1
    } else {
        f64::from_bits(TAG_UNDEFINED)
    };
    let cb = callback_or_arg2(arg1, arg2);
    unsafe {
        match crate::fs::js_fs_rm_result(path_value, options) {
            Ok(()) => call_cb0(cb),
            Err(err_val) => call_cb_err1(cb, err_val.value()),
        }
    }
    f64::from_bits(TAG_UNDEFINED)
}

// `fs.access(path[, mode], callback)` — sync access + immediate callback.
crate::realm_decl! { "node:fs.access", effects = { path(arg(0)); coerce(arg(1), ShallowInspect); coerce(arg(2), ShallowInspect); calls(arg(1), this = prim(undefined), args = [runtime_error | prim(null)], throws = host); calls(arg(2), this = prim(undefined), args = [runtime_error | prim(null)], throws = host); stores(fresh); returns(prim(undefined)) } }
#[unsafe(no_mangle)]
pub extern "C" fn js_fs_access_callback(path_value: f64, arg1: f64, arg2: f64) -> f64 {
    const TAG_UNDEFINED: u64 = 0x7FFC_0000_0000_0001;
    crate::fs::validate::validate_path("path", path_value);
    let mode = if extract_closure_ptr(arg1).is_null() {
        arg1
    } else {
        f64::from_bits(TAG_UNDEFINED)
    };
    let cb = callback_or_arg2(arg1, arg2);
    crate::fs::validate::validate_fs_mode(mode);
    unsafe {
        match crate::fs::js_fs_access_result(path_value, mode) {
            Ok(()) => call_cb0(cb),
            Err(err_val) => call_cb_err1(cb, err_val.value()),
        }
    }
    f64::from_bits(TAG_UNDEFINED)
}

// `fs.exists(path, callback)` — deprecated Node callback shape:
// invokes the callback with a single boolean, not `(err, value)`.
crate::realm_decl! { "node:fs.exists", effects = { path(arg(0)); coerce(arg(1), ShallowInspect); calls(arg(1), this = prim(undefined), args = [prim(bool)], throws = host); stores(fresh); returns(prim(undefined)) } }
#[unsafe(no_mangle)]
pub extern "C" fn js_fs_exists_callback(path_value: f64, callback: f64) -> f64 {
    const TAG_UNDEFINED: u64 = 0x7FFC_0000_0000_0001;
    const TAG_TRUE: u64 = 0x7FFC_0000_0000_0004;
    const TAG_FALSE: u64 = 0x7FFC_0000_0000_0003;
    // Node throws `ERR_INVALID_ARG_TYPE` if the callback isn't a function
    // (this is the *only* arg `fs.exists` validates — a bad path just
    // makes the callback fire with `false`, see test-fs-exists.js).
    crate::fs::validate::validate_function("cb", callback);
    let exists = js_fs_exists_sync(path_value) == 1;
    let cb = required_callback(callback);
    if !cb.is_null() {
        let arg = if exists { TAG_TRUE } else { TAG_FALSE };
        defer_fs_callback(cb, &[f64::from_bits(arg)]);
    }
    f64::from_bits(TAG_UNDEFINED)
}

/// `fs.exists[util.promisify.custom]`: the answer is the callback's only
/// argument, which the general promisify wrapper would take for an error.
pub(crate) fn exists_promise_form() -> f64 {
    let closure = crate::closure::js_closure_alloc(
        crate::fn_info!(#[realm("node:fs.exists.<promise form>")] export crate::fs::callbacks::fs_exists_promise, 1; with_name("exists"), with_declared(1)),
        0,
    );
    crate::value::js_nanbox_pointer(closure as i64)
}

extern "C" fn fs_exists_promise(
    _closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    path_value: f64,
) -> f64 {
    let exists = js_fs_exists_sync(path_value) == 1;
    let scope = crate::gc::RuntimeHandleScope::new();
    let promise = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(
        crate::promise::js_promise_new() as i64,
    ));
    let settle =
        crate::closure::js_closure_alloc(crate::fn_info!(fs_exists_settle, 1; with_declared(1)), 1);
    crate::closure::js_closure_set_capture_f64(settle, 0, promise.get_nanbox_f64());
    let answer = crate::value::JSValue::bool(exists).bits();
    defer_fs_callback(settle, &[f64::from_bits(answer)]);
    promise.get_nanbox_f64()
}

extern "C" fn fs_exists_settle(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    exists: f64,
) -> f64 {
    let promise = crate::closure::js_closure_get_capture_f64(closure, 0);
    crate::promise::js_promise_resolve(
        crate::value::js_nanbox_get_pointer(promise) as *mut crate::promise::Promise,
        exists,
    );
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

/// `fs.readdir(path[, options], callback)` — sync readdir + immediate callback.
#[unsafe(no_mangle)]
pub extern "C" fn js_fs_readdir_callback(path_value: f64, arg1: f64, arg2: f64) -> f64 {
    const TAG_UNDEFINED: u64 = 0x7FFC_0000_0000_0001;
    const TAG_NULL: u64 = 0x7FFC_0000_0000_0002;
    // `fs.readdir(path, callback)` puts the callback in `arg1`; only
    // `fs.readdir(path, options, callback)` carries real options there. Passing
    // the callback closure to `js_fs_readdir_sync` as `options` (the old bug)
    // made it read garbage out of the closure object and halt the program
    // before the callback ever fired. Disambiguate the same way the stat/lstat
    // callbacks do: a closure in `arg1` means there are no options.
    let options = if extract_closure_ptr(arg1).is_null() {
        arg1
    } else {
        f64::from_bits(TAG_UNDEFINED)
    };
    let cb = callback_or_arg2(arg1, arg2);
    unsafe {
        if let Some(err_val) = fs_callback_read_error(path_value, "scandir") {
            call_cb_err2(cb, err_val);
            return f64::from_bits(TAG_UNDEFINED);
        }
    }
    // Argument errors throw synchronously, as in Node; a directory that
    // cannot be read (ENOTDIR, EACCES, ...) goes to the callback.
    crate::fs::validate::validate_path("path", path_value);
    let options = crate::fs::validate::validate_string_or_object_options("options", options);
    let entries = match crate::exception::catch_js_throw(|| js_fs_readdir_sync(path_value, options))
    {
        Ok(entries) => entries,
        Err(err_val) => {
            unsafe { call_cb_err2(cb, err_val) };
            return f64::from_bits(TAG_UNDEFINED);
        }
    };
    let entries =
        f64::from_bits(crate::value::JSValue::pointer(entries.to_bits() as *const u8).bits());
    if !cb.is_null() {
        defer_fs_callback(cb, &[f64::from_bits(TAG_NULL), entries]);
    }
    f64::from_bits(TAG_UNDEFINED)
}

// `fs.stat(path[, options], callback)` — sync stat + immediate callback.
crate::realm_decl! { "node:fs.stat", effects = { path(arg(0)); reads(field(arg(1), bigint)); reads(field(arg(1), throwIfNoEntry)); coerce(arg(2), ShallowInspect); calls(arg(1), this = prim(undefined), args = [prim(null), prim(undefined) | fresh(Object.prototype, fields = {isFile: native("%FsStatsPredicate%"), isDirectory: native("%FsStatsPredicate%"), isSymbolicLink: native("%FsStatsPredicate%"), isBlockDevice: native("%FsStatsPredicate%"), isCharacterDevice: native("%FsStatsPredicate%"), isFIFO: native("%FsStatsPredicate%"), isSocket: native("%FsStatsPredicate%"), size: prim(num | bigint), atimeMs: prim(num | bigint), mtimeMs: prim(num | bigint), ctimeMs: prim(num | bigint), birthtimeMs: prim(num | bigint), mode: prim(num | bigint), uid: prim(num | bigint), gid: prim(num | bigint), nlink: prim(num | bigint), dev: prim(num | bigint), rdev: prim(num | bigint), blksize: prim(num | bigint), ino: prim(num | bigint), blocks: prim(num | bigint), atimeNs: prim(bigint | undefined), mtimeNs: prim(bigint | undefined), ctimeNs: prim(bigint | undefined), birthtimeNs: prim(bigint | undefined), atime: fresh(Date.prototype), mtime: fresh(Date.prototype), ctime: fresh(Date.prototype), birthtime: fresh(Date.prototype)})], throws = host); calls(arg(2), this = prim(undefined), args = [prim(null), prim(undefined) | fresh(Object.prototype, fields = {isFile: native("%FsStatsPredicate%"), isDirectory: native("%FsStatsPredicate%"), isSymbolicLink: native("%FsStatsPredicate%"), isBlockDevice: native("%FsStatsPredicate%"), isCharacterDevice: native("%FsStatsPredicate%"), isFIFO: native("%FsStatsPredicate%"), isSocket: native("%FsStatsPredicate%"), size: prim(num | bigint), atimeMs: prim(num | bigint), mtimeMs: prim(num | bigint), ctimeMs: prim(num | bigint), birthtimeMs: prim(num | bigint), mode: prim(num | bigint), uid: prim(num | bigint), gid: prim(num | bigint), nlink: prim(num | bigint), dev: prim(num | bigint), rdev: prim(num | bigint), blksize: prim(num | bigint), ino: prim(num | bigint), blocks: prim(num | bigint), atimeNs: prim(bigint | undefined), mtimeNs: prim(bigint | undefined), ctimeNs: prim(bigint | undefined), birthtimeNs: prim(bigint | undefined), atime: fresh(Date.prototype), mtime: fresh(Date.prototype), ctime: fresh(Date.prototype), birthtime: fresh(Date.prototype)})], throws = host); calls(arg(1), this = prim(undefined), args = [runtime_error], throws = host); calls(arg(2), this = prim(undefined), args = [runtime_error], throws = host); stores(fresh); returns(prim(undefined)) } }
#[unsafe(no_mangle)]
pub extern "C" fn js_fs_stat_callback(path_value: f64, arg1: f64, arg2: f64) -> f64 {
    const TAG_UNDEFINED: u64 = 0x7FFC_0000_0000_0001;
    const TAG_NULL: u64 = 0x7FFC_0000_0000_0002;
    let options = if extract_closure_ptr(arg1).is_null() {
        arg1
    } else {
        f64::from_bits(TAG_UNDEFINED)
    };
    let cb = callback_or_arg2(arg1, arg2);
    unsafe {
        if let Some(err_val) = fs_callback_read_error(path_value, "stat") {
            call_cb_err2(cb, err_val);
            return f64::from_bits(TAG_UNDEFINED);
        }
    }
    let stats = js_fs_stat_sync_options(path_value, options);
    if !cb.is_null() {
        defer_fs_callback(cb, &[f64::from_bits(TAG_NULL), stats]);
    }
    f64::from_bits(TAG_UNDEFINED)
}

// `fs.lstat(path[, options], callback)` — sync lstat + immediate callback.
crate::realm_decl! { "node:fs.lstat", effects = { path(arg(0)); reads(field(arg(1), bigint)); reads(field(arg(1), throwIfNoEntry)); coerce(arg(2), ShallowInspect); calls(arg(1), this = prim(undefined), args = [prim(null), prim(undefined) | fresh(Object.prototype, fields = {isFile: native("%FsStatsPredicate%"), isDirectory: native("%FsStatsPredicate%"), isSymbolicLink: native("%FsStatsPredicate%"), isBlockDevice: native("%FsStatsPredicate%"), isCharacterDevice: native("%FsStatsPredicate%"), isFIFO: native("%FsStatsPredicate%"), isSocket: native("%FsStatsPredicate%"), size: prim(num | bigint), atimeMs: prim(num | bigint), mtimeMs: prim(num | bigint), ctimeMs: prim(num | bigint), birthtimeMs: prim(num | bigint), mode: prim(num | bigint), uid: prim(num | bigint), gid: prim(num | bigint), nlink: prim(num | bigint), dev: prim(num | bigint), rdev: prim(num | bigint), blksize: prim(num | bigint), ino: prim(num | bigint), blocks: prim(num | bigint), atimeNs: prim(bigint | undefined), mtimeNs: prim(bigint | undefined), ctimeNs: prim(bigint | undefined), birthtimeNs: prim(bigint | undefined), atime: fresh(Date.prototype), mtime: fresh(Date.prototype), ctime: fresh(Date.prototype), birthtime: fresh(Date.prototype)})], throws = host); calls(arg(2), this = prim(undefined), args = [prim(null), prim(undefined) | fresh(Object.prototype, fields = {isFile: native("%FsStatsPredicate%"), isDirectory: native("%FsStatsPredicate%"), isSymbolicLink: native("%FsStatsPredicate%"), isBlockDevice: native("%FsStatsPredicate%"), isCharacterDevice: native("%FsStatsPredicate%"), isFIFO: native("%FsStatsPredicate%"), isSocket: native("%FsStatsPredicate%"), size: prim(num | bigint), atimeMs: prim(num | bigint), mtimeMs: prim(num | bigint), ctimeMs: prim(num | bigint), birthtimeMs: prim(num | bigint), mode: prim(num | bigint), uid: prim(num | bigint), gid: prim(num | bigint), nlink: prim(num | bigint), dev: prim(num | bigint), rdev: prim(num | bigint), blksize: prim(num | bigint), ino: prim(num | bigint), blocks: prim(num | bigint), atimeNs: prim(bigint | undefined), mtimeNs: prim(bigint | undefined), ctimeNs: prim(bigint | undefined), birthtimeNs: prim(bigint | undefined), atime: fresh(Date.prototype), mtime: fresh(Date.prototype), ctime: fresh(Date.prototype), birthtime: fresh(Date.prototype)})], throws = host); calls(arg(1), this = prim(undefined), args = [runtime_error], throws = host); calls(arg(2), this = prim(undefined), args = [runtime_error], throws = host); stores(fresh); returns(prim(undefined)) } }
#[unsafe(no_mangle)]
pub extern "C" fn js_fs_lstat_callback(path_value: f64, arg1: f64, arg2: f64) -> f64 {
    const TAG_UNDEFINED: u64 = 0x7FFC_0000_0000_0001;
    const TAG_NULL: u64 = 0x7FFC_0000_0000_0002;
    let options = if extract_closure_ptr(arg1).is_null() {
        arg1
    } else {
        f64::from_bits(TAG_UNDEFINED)
    };
    let cb = callback_or_arg2(arg1, arg2);
    unsafe {
        if let Some(err_val) = fs_callback_lstat_error(path_value, "lstat") {
            call_cb_err2(cb, err_val);
            return f64::from_bits(TAG_UNDEFINED);
        }
    }
    let stats = js_fs_lstat_sync_options(path_value, options);
    if !cb.is_null() {
        defer_fs_callback(cb, &[f64::from_bits(TAG_NULL), stats]);
    }
    f64::from_bits(TAG_UNDEFINED)
}

// `fs.statfs(path[, options], callback)` — sync statfs + immediate callback.
crate::realm_decl! { "node:fs.statfs", effects = { path(arg(0)); reads(field(arg(1), bigint)); coerce(arg(2), ShallowInspect); calls(arg(1), this = prim(undefined), args = [prim(null), fresh(Object.prototype, fields = {type: prim(num | bigint), bsize: prim(num | bigint), frsize: prim(num | bigint), blocks: prim(num | bigint), bfree: prim(num | bigint), bavail: prim(num | bigint), files: prim(num | bigint), ffree: prim(num | bigint)})], throws = host); calls(arg(2), this = prim(undefined), args = [prim(null), fresh(Object.prototype, fields = {type: prim(num | bigint), bsize: prim(num | bigint), frsize: prim(num | bigint), blocks: prim(num | bigint), bfree: prim(num | bigint), bavail: prim(num | bigint), files: prim(num | bigint), ffree: prim(num | bigint)})], throws = host); calls(arg(1), this = prim(undefined), args = [runtime_error], throws = host); calls(arg(2), this = prim(undefined), args = [runtime_error], throws = host); stores(fresh); returns(prim(undefined)) } }
#[unsafe(no_mangle)]
pub extern "C" fn js_fs_statfs_callback(path_value: f64, arg1: f64, arg2: f64) -> f64 {
    const TAG_UNDEFINED: u64 = 0x7FFC_0000_0000_0001;
    const TAG_NULL: u64 = 0x7FFC_0000_0000_0002;
    let options = if extract_closure_ptr(arg1).is_null() {
        arg1
    } else {
        f64::from_bits(TAG_UNDEFINED)
    };
    let cb = callback_or_arg2(arg1, arg2);
    unsafe {
        if let Some(err_val) = fs_callback_read_error(path_value, "statfs") {
            call_cb_err2(cb, err_val);
            return f64::from_bits(TAG_UNDEFINED);
        }
    }
    // Argument errors throw synchronously, as in Node. The probe above can pass
    // where the volume cannot be asked: on Windows `metadata` falls back to the
    // directory entry of a path that does not open.
    crate::fs::validate::validate_path("path", path_value);
    let bigint = unsafe { options_bool_field(options, b"bigint") };
    let stats =
        match crate::exception::catch_js_throw(|| super::fd_ops::statfs_record(path_value, bigint))
        {
            Ok(stats) => stats,
            Err(err_val) => {
                unsafe { call_cb_err2(cb, err_val) };
                return f64::from_bits(TAG_UNDEFINED);
            }
        };
    if !cb.is_null() {
        defer_fs_callback(cb, &[f64::from_bits(TAG_NULL), stats]);
    }
    f64::from_bits(TAG_UNDEFINED)
}

/// `fs.opendir(path[, options], callback)` — sync open + immediate callback.
#[unsafe(no_mangle)]
pub extern "C" fn js_fs_opendir_callback(path_value: f64, arg1: f64, arg2: f64) -> f64 {
    const TAG_UNDEFINED: u64 = 0x7FFC_0000_0000_0001;
    const TAG_NULL: u64 = 0x7FFC_0000_0000_0002;
    let options = if extract_closure_ptr(arg1).is_null() {
        arg1
    } else {
        f64::from_bits(TAG_UNDEFINED)
    };
    let cb = callback_or_arg2_named("callback", arg1, arg2);
    let dir = match js_fs_opendir_value_with_path(path_value, options) {
        Ok(dir) => dir,
        Err(err) => {
            unsafe { call_cb_err1(cb, err.value()) };
            return f64::from_bits(TAG_UNDEFINED);
        }
    };
    if !cb.is_null() {
        defer_fs_callback(cb, &[f64::from_bits(TAG_NULL), dir]);
    }
    f64::from_bits(TAG_UNDEFINED)
}

/// `fs.glob(pattern[, options], callback)`.
#[unsafe(no_mangle)]
pub extern "C" fn js_fs_glob_callback(pattern_value: f64, arg1: f64, arg2: f64) -> f64 {
    const TAG_UNDEFINED: u64 = 0x7FFC_0000_0000_0001;
    const TAG_NULL: u64 = 0x7FFC_0000_0000_0002;
    let options = if extract_closure_ptr(arg1).is_null() {
        arg1
    } else {
        f64::from_bits(TAG_UNDEFINED)
    };
    let cb = callback_or_arg2(arg1, arg2);
    match catch_callback_throw(|| {
        let raw = js_fs_glob_sync_options(pattern_value, options);
        f64::from_bits(crate::value::JSValue::pointer(raw.to_bits() as *const u8).bits())
    }) {
        Ok(entries) => {
            if !cb.is_null() {
                defer_fs_callback(cb, &[f64::from_bits(TAG_NULL), entries]);
            }
        }
        Err(err) => unsafe { call_cb_err2(cb, err) },
    }
    f64::from_bits(TAG_UNDEFINED)
}

// `fs.fstat(fd, callback)` — sync fstat + immediate callback.
crate::realm_decl! { "node:fs.fstat", effects = { coerce(arg(0), ShallowInspect); reads(field(arg(1), bigint)); coerce(arg(2), ShallowInspect); calls(arg(1), this = prim(undefined), args = [prim(null), fresh(Object.prototype, fields = {isFile: native("%FsStatsPredicate%"), isDirectory: native("%FsStatsPredicate%"), isSymbolicLink: native("%FsStatsPredicate%"), isBlockDevice: native("%FsStatsPredicate%"), isCharacterDevice: native("%FsStatsPredicate%"), isFIFO: native("%FsStatsPredicate%"), isSocket: native("%FsStatsPredicate%"), size: prim(num | bigint), atimeMs: prim(num | bigint), mtimeMs: prim(num | bigint), ctimeMs: prim(num | bigint), birthtimeMs: prim(num | bigint), mode: prim(num | bigint), uid: prim(num | bigint), gid: prim(num | bigint), nlink: prim(num | bigint), dev: prim(num | bigint), rdev: prim(num | bigint), blksize: prim(num | bigint), ino: prim(num | bigint), blocks: prim(num | bigint), atimeNs: prim(bigint | undefined), mtimeNs: prim(bigint | undefined), ctimeNs: prim(bigint | undefined), birthtimeNs: prim(bigint | undefined), atime: fresh(Date.prototype), mtime: fresh(Date.prototype), ctime: fresh(Date.prototype), birthtime: fresh(Date.prototype)})], throws = host); calls(arg(2), this = prim(undefined), args = [prim(null), fresh(Object.prototype, fields = {isFile: native("%FsStatsPredicate%"), isDirectory: native("%FsStatsPredicate%"), isSymbolicLink: native("%FsStatsPredicate%"), isBlockDevice: native("%FsStatsPredicate%"), isCharacterDevice: native("%FsStatsPredicate%"), isFIFO: native("%FsStatsPredicate%"), isSocket: native("%FsStatsPredicate%"), size: prim(num | bigint), atimeMs: prim(num | bigint), mtimeMs: prim(num | bigint), ctimeMs: prim(num | bigint), birthtimeMs: prim(num | bigint), mode: prim(num | bigint), uid: prim(num | bigint), gid: prim(num | bigint), nlink: prim(num | bigint), dev: prim(num | bigint), rdev: prim(num | bigint), blksize: prim(num | bigint), ino: prim(num | bigint), blocks: prim(num | bigint), atimeNs: prim(bigint | undefined), mtimeNs: prim(bigint | undefined), ctimeNs: prim(bigint | undefined), birthtimeNs: prim(bigint | undefined), atime: fresh(Date.prototype), mtime: fresh(Date.prototype), ctime: fresh(Date.prototype), birthtime: fresh(Date.prototype)})], throws = host); calls(arg(1), this = prim(undefined), args = [runtime_error], throws = host); calls(arg(2), this = prim(undefined), args = [runtime_error], throws = host); stores(fresh); returns(prim(undefined)) } }
#[unsafe(no_mangle)]
pub extern "C" fn js_fs_fstat_callback(fd_value: f64, arg1: f64, arg2: f64) -> f64 {
    const TAG_UNDEFINED: u64 = 0x7FFC_0000_0000_0001;
    const TAG_NULL: u64 = 0x7FFC_0000_0000_0002;
    crate::fs::validate::validate_fd(fd_value);
    let options = if extract_closure_ptr(arg1).is_null() {
        arg1
    } else {
        f64::from_bits(TAG_UNDEFINED)
    };
    let bigint = unsafe { options_bool_field(options, b"bigint") };
    crate::fs::validate::validate_fd(fd_value);
    let cb = callback_or_arg2(arg1, arg2);
    let result = fstat_stats_value(fd_value as i32, bigint);
    if !cb.is_null() {
        match result {
            Ok(stats) => {
                defer_fs_callback(cb, &[f64::from_bits(TAG_NULL), stats]);
            }
            Err(err) => unsafe { call_cb_err2(cb, err.value()) },
        }
    }
    f64::from_bits(TAG_UNDEFINED)
}

// `fs.chmod(path, mode, callback)`.
crate::realm_decl! { "node:fs.chmod", effects = { path(arg(0)); coerce(arg(1), ShallowInspect); coerce(arg(2), ShallowInspect); calls(arg(2), this = prim(undefined), args = [runtime_error | prim(null)], throws = host); stores(fresh); returns(prim(undefined)) } }
#[unsafe(no_mangle)]
pub extern "C" fn js_fs_chmod_callback(path_value: f64, mode_value: f64, callback: f64) -> f64 {
    const TAG_UNDEFINED: u64 = 0x7FFC_0000_0000_0001;
    let cb = required_callback(callback);
    unsafe {
        match crate::fs::js_fs_chmod_result(path_value, mode_value) {
            Ok(()) => call_cb0(cb),
            Err(err_val) => call_cb_err1(cb, err_val.value()),
        }
    }
    f64::from_bits(TAG_UNDEFINED)
}

// `fs.chown(path, uid, gid, callback)`.
crate::realm_decl! { "node:fs.chown", effects = { path(arg(0)); coerce(arg(1), ShallowInspect); coerce(arg(2), ShallowInspect); coerce(arg(3), ShallowInspect); calls(arg(3), this = prim(undefined), args = [runtime_error | prim(null)], throws = host); stores(fresh); returns(prim(undefined)) } }
#[unsafe(no_mangle)]
pub extern "C" fn js_fs_chown_callback(
    path_value: f64,
    uid_value: f64,
    gid_value: f64,
    callback: f64,
) -> f64 {
    const TAG_UNDEFINED: u64 = 0x7FFC_0000_0000_0001;
    let cb = required_callback(callback);
    unsafe {
        match crate::fs::js_fs_chown_result(path_value, uid_value, gid_value, true) {
            Ok(()) => call_cb0(cb),
            Err(err_val) => call_cb_err1(cb, err_val.value()),
        }
    }
    f64::from_bits(TAG_UNDEFINED)
}

// `fs.lchown(path, uid, gid, callback)`.
crate::realm_decl! { "node:fs.lchown", effects = { path(arg(0)); coerce(arg(1), ShallowInspect); coerce(arg(2), ShallowInspect); coerce(arg(3), ShallowInspect); calls(arg(3), this = prim(undefined), args = [runtime_error | prim(null)], throws = host); stores(fresh); returns(prim(undefined)) } }
#[unsafe(no_mangle)]
pub extern "C" fn js_fs_lchown_callback(
    path_value: f64,
    uid_value: f64,
    gid_value: f64,
    callback: f64,
) -> f64 {
    const TAG_UNDEFINED: u64 = 0x7FFC_0000_0000_0001;
    crate::fs::validate::validate_path("path", path_value);
    crate::fs::validate::validate_int32(uid_value, "uid", -1, u32::MAX as i64);
    crate::fs::validate::validate_int32(gid_value, "gid", -1, u32::MAX as i64);
    let cb = required_callback(callback);
    unsafe {
        match crate::fs::js_fs_chown_result(path_value, uid_value, gid_value, false) {
            Ok(()) => call_cb0(cb),
            Err(err_val) => call_cb_err1(cb, err_val.value()),
        }
    }
    f64::from_bits(TAG_UNDEFINED)
}

/// `fs.lchmod(path, mode, callback)`. macOS/BSD-only; on Linux Node exposes
/// the property with value `undefined`, so any attempted call throws a plain
/// TypeError before argument validation.
#[unsafe(no_mangle)]
pub extern "C" fn js_fs_lchmod_callback(path_value: f64, mode_value: f64, callback: f64) -> f64 {
    const TAG_UNDEFINED: u64 = 0x7FFC_0000_0000_0001;
    if !crate::fs::lchmod_is_callable_on_this_platform() {
        let _ = (path_value, mode_value, callback);
        let message = "fs.lchmod is not a function";
        let msg = crate::string::js_string_from_bytes(message.as_ptr(), message.len() as u32);
        crate::exception::throw_core(crate::error::CoreError::type_error(msg));
    }
    crate::fs::validate::validate_path("path", path_value);
    let cb = required_callback(callback);
    unsafe {
        match crate::fs::js_fs_lchmod_result(path_value, mode_value) {
            Ok(()) => call_cb0(cb),
            Err(err_val) => call_cb_err1(cb, err_val.value()),
        }
    }
    f64::from_bits(TAG_UNDEFINED)
}

// `fs.truncate(path, len, callback)`.
crate::realm_decl! { "node:fs.truncate", effects = { path(arg(0)); coerce(arg(1), ShallowInspect); coerce(arg(2), ShallowInspect); calls(arg(1), this = prim(undefined), args = [runtime_error | prim(null)], throws = host); calls(arg(2), this = prim(undefined), args = [runtime_error | prim(null)], throws = host); stores(fresh); returns(prim(undefined)) } }
#[unsafe(no_mangle)]
pub extern "C" fn js_fs_truncate_callback(path_value: f64, len_value: f64, callback: f64) -> f64 {
    const TAG_UNDEFINED: u64 = 0x7FFC_0000_0000_0001;
    let len = if extract_closure_ptr(len_value).is_null() {
        len_value
    } else {
        0.0
    };
    let cb = if !extract_closure_ptr(len_value).is_null() {
        extract_closure_ptr(len_value)
    } else {
        required_callback(callback)
    };
    unsafe {
        match crate::fs::js_fs_truncate_result(path_value, len) {
            Ok(()) => call_cb0(cb),
            Err(err_val) => call_cb_err1(cb, err_val.value()),
        }
    }
    f64::from_bits(TAG_UNDEFINED)
}

// `fs.link(existingPath, newPath, callback)` — sync hard link + immediate callback.
crate::realm_decl! { "node:fs.link", effects = { path(arg(0)); path(arg(1)); coerce(arg(2), ShallowInspect); calls(arg(2), this = prim(undefined), args = [runtime_error | prim(null)], throws = host); stores(fresh); returns(prim(undefined)) } }
#[unsafe(no_mangle)]
pub extern "C" fn js_fs_link_callback(from_value: f64, to_value: f64, callback: f64) -> f64 {
    const TAG_UNDEFINED: u64 = 0x7FFC_0000_0000_0001;
    let cb = required_callback(callback);
    unsafe {
        match crate::fs::js_fs_link_result(from_value, to_value) {
            Ok(()) => call_cb0(cb),
            Err(err_val) => call_cb_err1(cb, err_val.value()),
        }
    }
    f64::from_bits(TAG_UNDEFINED)
}

// `fs.symlink(target, path[, type], callback)` — sync symlink + immediate callback.
// Node calls the callback on its request object when `type` precedes it.
crate::realm_decl! { "node:fs.symlink", effects = { path(arg(0)); path(arg(1)); coerce(arg(2), ShallowInspect); coerce(arg(3), ShallowInspect); calls(arg(2), this = prim(undefined), args = [runtime_error | prim(null)], throws = host); calls(arg(3), this = unknown, args = [runtime_error | prim(null)], throws = host); stores(fresh); returns(prim(undefined)) } }
#[unsafe(no_mangle)]
pub extern "C" fn js_fs_symlink_callback(
    from_value: f64,
    to_value: f64,
    arg2: f64,
    arg3: f64,
) -> f64 {
    const TAG_UNDEFINED: u64 = 0x7FFC_0000_0000_0001;
    let cb = callback_or_symlink_type_arg(arg2, arg3);
    let result = match unsafe { crate::fs::js_fs_symlink_result(from_value, to_value) } {
        Ok(()) => f64::from_bits(crate::value::TAG_NULL),
        Err(error) => error.value(),
    };
    if extract_closure_ptr(arg3).is_null() {
        defer_fs_callback(cb, &[result]);
    } else {
        call_request_cb(cb, result);
    }
    f64::from_bits(TAG_UNDEFINED)
}

// `fs.readlink(path[, options], callback)`.
crate::realm_decl! { "node:fs.readlink", effects = { path(arg(0)); coerce(arg(1), ShallowInspect); reads(field(arg(1), encoding)); coerce(arg(2), ShallowInspect); calls(arg(1), this = prim(undefined), args = [prim(null), prim(str) | fresh(Buffer.prototype)], throws = host); calls(arg(2), this = prim(undefined), args = [prim(null), prim(str) | fresh(Buffer.prototype)], throws = host); calls(arg(1), this = prim(undefined), args = [runtime_error], throws = host); calls(arg(2), this = prim(undefined), args = [runtime_error], throws = host); stores(fresh); returns(prim(undefined)) } }
#[unsafe(no_mangle)]
pub extern "C" fn js_fs_readlink_callback(path_value: f64, arg1: f64, arg2: f64) -> f64 {
    const TAG_UNDEFINED: u64 = 0x7FFC_0000_0000_0001;
    const TAG_NULL: u64 = 0x7FFC_0000_0000_0002;
    let options = if extract_closure_ptr(arg1).is_null() {
        arg1
    } else {
        f64::from_bits(TAG_UNDEFINED)
    };
    let cb = callback_or_arg2(arg1, arg2);
    let value = match crate::fs::js_fs_readlink_value_result(path_value, options) {
        Ok(v) => v,
        Err(err_val) => {
            unsafe { call_cb_err2(cb, err_val.value()) };
            return f64::from_bits(TAG_UNDEFINED);
        }
    };
    if !cb.is_null() {
        defer_fs_callback(cb, &[f64::from_bits(TAG_NULL), value]);
    }
    f64::from_bits(TAG_UNDEFINED)
}

// `fs.realpath(path[, options], callback)`.
crate::realm_decl! { "node:fs.realpath", effects = { path(arg(0)); coerce(arg(1), ShallowInspect); reads(field(arg(1), encoding)); coerce(arg(2), ShallowInspect); calls(arg(1), this = prim(undefined), args = [prim(null), prim(str) | fresh(Buffer.prototype)], throws = host); calls(arg(2), this = prim(undefined), args = [prim(null), prim(str) | fresh(Buffer.prototype)], throws = host); calls(arg(1), this = prim(undefined), args = [runtime_error], throws = host); calls(arg(2), this = prim(undefined), args = [runtime_error], throws = host); stores(fresh); returns(prim(undefined)) } }
#[unsafe(no_mangle)]
pub extern "C" fn js_fs_realpath_callback(path_value: f64, arg1: f64, arg2: f64) -> f64 {
    realpath_callback(path_value, arg1, arg2, "lstat")
}

/// The function that `fs.realpath` carries as `native`. The record sits here
/// because the realm manifest finds it by the path of its body's own module.
pub(crate) fn realpath_native_info() -> *const crate::closure::JsFunctionInfo {
    crate::fn_info!(#[realm("node:fs.realpath.native")] export crate::fs::callbacks::fs_realpath_native, 3; with_declared(3))
}

/// The function that `fs.realpathSync` carries as `native`.
pub(crate) fn realpath_sync_native_info() -> *const crate::closure::JsFunctionInfo {
    crate::fn_info!(#[realm("node:fs.realpathSync.native")] export crate::fs::callbacks::fs_realpath_sync_native, 2; with_declared(2))
}

/// `fs.realpath.native(path[, options], callback)`: `realpath` of the system.
extern "C" fn fs_realpath_native(
    _closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    path_value: f64,
    arg1: f64,
    arg2: f64,
) -> f64 {
    realpath_callback(path_value, arg1, arg2, "realpath")
}

/// `fs.realpathSync.native(path[, options])`.
extern "C" fn fs_realpath_sync_native(
    _closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    path_value: f64,
    options: f64,
) -> f64 {
    crate::fs::js_fs_realpath_promises_dispatch(path_value, options)
}

fn realpath_callback(path_value: f64, arg1: f64, arg2: f64, syscall: &'static str) -> f64 {
    const TAG_UNDEFINED: u64 = 0x7FFC_0000_0000_0001;
    const TAG_NULL: u64 = 0x7FFC_0000_0000_0002;
    let options = if extract_closure_ptr(arg1).is_null() {
        arg1
    } else {
        f64::from_bits(TAG_UNDEFINED)
    };
    let cb = callback_or_arg2(arg1, arg2);
    let value = match crate::fs::js_fs_realpath_value_result(path_value, options, syscall) {
        Ok(value) => value,
        Err(err_val) => {
            unsafe { call_cb_err2(cb, err_val.value()) };
            return f64::from_bits(TAG_UNDEFINED);
        }
    };
    if !cb.is_null() {
        defer_fs_callback(cb, &[f64::from_bits(TAG_NULL), value]);
    }
    f64::from_bits(TAG_UNDEFINED)
}

// `fs.mkdtemp(prefix[, options], callback)`.
crate::realm_decl! { "node:fs.mkdtemp", effects = { path(arg(0)); coerce(arg(1), ShallowInspect); reads(field(arg(1), encoding)); coerce(arg(2), ShallowInspect); calls(arg(1), this = prim(undefined), args = [runtime_error], throws = host); calls(arg(1), this = prim(undefined), args = [prim(null), prim(str) | fresh(Buffer.prototype)], throws = host); calls(arg(2), this = prim(undefined), args = [runtime_error], throws = host); calls(arg(2), this = prim(undefined), args = [prim(null), prim(str) | fresh(Buffer.prototype)], throws = host); stores(fresh); returns(prim(undefined)) } }
#[unsafe(no_mangle)]
pub extern "C" fn js_fs_mkdtemp_callback(prefix_value: f64, arg1: f64, arg2: f64) -> f64 {
    const TAG_UNDEFINED: u64 = 0x7FFC_0000_0000_0001;
    const TAG_NULL: u64 = 0x7FFC_0000_0000_0002;
    let options = if extract_closure_ptr(arg1).is_null() {
        arg1
    } else {
        f64::from_bits(TAG_UNDEFINED)
    };
    let cb = callback_or_arg2(arg1, arg2);
    validate::validate_path("prefix", prefix_value);
    let options = validate::validate_string_or_object_options("options", options);
    let value = match super::mkdtemp_bytes_result(prefix_value) {
        Ok(bytes) => {
            if fs_encoding_option(options).as_deref() == Some("buffer") {
                buffer_value_from_bytes(&bytes)
            } else {
                let enc = fs_encoding_option(options).unwrap_or_else(|| "utf8".to_string());
                let s = encoded_string_ptr(&bytes, &enc);
                f64::from_bits(crate::value::JSValue::string_ptr(s).bits())
            }
        }
        Err(err_val) => unsafe {
            call_cb_err1(cb, err_val.value());
            return f64::from_bits(TAG_UNDEFINED);
        },
    };
    if !cb.is_null() {
        defer_fs_callback(cb, &[f64::from_bits(TAG_NULL), value]);
    }
    f64::from_bits(TAG_UNDEFINED)
}

// `fs.open(path, flags, callback)`.
crate::realm_decl! { "node:fs.open", effects = { path(arg(0)); coerce(arg(1), ShallowInspect); coerce(arg(2), ShallowInspect); coerce(arg(3), ShallowInspect); calls(arg(1), this = prim(undefined), args = [prim(null), prim(num)], throws = host); calls(arg(2), this = prim(undefined), args = [prim(null), prim(num)], throws = host); calls(arg(3), this = prim(undefined), args = [prim(null), prim(num)], throws = host); calls(arg(1), this = prim(undefined), args = [runtime_error], throws = host); calls(arg(2), this = prim(undefined), args = [runtime_error], throws = host); calls(arg(3), this = prim(undefined), args = [runtime_error], throws = host); stores(fresh); returns(prim(undefined)) } }
#[unsafe(no_mangle)]
pub extern "C" fn js_fs_open_callback(path_value: f64, arg1: f64, arg2: f64, arg3: f64) -> f64 {
    const TAG_UNDEFINED: u64 = 0x7FFC_0000_0000_0001;
    const TAG_NULL: u64 = 0x7FFC_0000_0000_0002;
    let cb = if !extract_closure_ptr(arg3).is_null() {
        extract_closure_ptr(arg3)
    } else if !extract_closure_ptr(arg2).is_null() {
        extract_closure_ptr(arg2)
    } else if !is_undefined_value(arg2) {
        required_callback(arg3)
    } else {
        required_callback(arg1)
    };
    let flags = if !extract_closure_ptr(arg1).is_null() {
        f64::from_bits(TAG_UNDEFINED)
    } else {
        arg1
    };
    // `open(path, flags, mode, callback)`: the mode precedes a callback in
    // the fourth slot.
    let mode = if extract_closure_ptr(arg3).is_null() {
        f64::from_bits(TAG_UNDEFINED)
    } else {
        arg2
    };
    let fd = match unsafe { fs_open_sync_mode_result(path_value, flags, mode) } {
        Ok(fd) => fd as f64,
        Err((err, path)) => unsafe {
            call_cb_err2(cb, build_fs_error_value(&err, "open", &path));
            return f64::from_bits(TAG_UNDEFINED);
        },
    };
    if !cb.is_null() {
        defer_fs_callback(cb, &[f64::from_bits(TAG_NULL), fd]);
    }
    f64::from_bits(TAG_UNDEFINED)
}

pub(crate) unsafe fn decode_flags_string(value: f64) -> Option<String> {
    let jsval = crate::value::JSValue::from_bits(value.to_bits());
    // #1781: fs flag strings ("r", "r+", "w", "a", "wx", …) are ALL
    // <= 5 bytes, so they are inline SSO values and `is_string()`
    // (STRING_TAG-only) rejects every one of them. Decode the inline
    // bytes directly before falling through to the heap-string path.
    if jsval.is_short_string() {
        let mut buf = [0u8; crate::value::SHORT_STRING_MAX_LEN];
        let n = jsval.short_string_to_buf(&mut buf);
        return std::str::from_utf8(&buf[..n]).ok().map(|s| s.to_string());
    }
    if !jsval.is_string() {
        return None;
    }
    let ptr = jsval.as_string_ptr();
    if ptr.is_null() {
        return None;
    }
    let len = (*ptr).byte_len as usize;
    let data = (ptr as *const u8).add(std::mem::size_of::<StringHeader>());
    std::str::from_utf8(std::slice::from_raw_parts(data, len))
        .ok()
        .map(|s| s.to_string())
}

// `fs.close(fd, callback)`.
crate::realm_decl! { "node:fs.close", effects = { coerce(arg(0), ShallowInspect); coerce(arg(1), ShallowInspect); calls(arg(1), this = prim(undefined), args = [runtime_error | prim(null)], throws = host); stores(fresh); returns(prim(undefined)) } }
#[unsafe(no_mangle)]
pub extern "C" fn js_fs_close_callback(fd_value: f64, callback: f64) -> f64 {
    const TAG_UNDEFINED: u64 = 0x7FFC_0000_0000_0001;
    crate::fs::validate::validate_fd(fd_value);
    let cb = required_callback(callback);
    // #3332: deliver EBADF to the callback for a bad descriptor rather than
    // throwing it; the close only runs when the fd is open.
    if let Some(err_val) = crate::fs::validate::fd_open_callback_error(fd_value, "close") {
        unsafe { call_cb_err1(cb, err_val) };
        return f64::from_bits(TAG_UNDEFINED);
    }
    let _ = js_fs_close_sync(fd_value);
    call_cb0(cb);
    f64::from_bits(TAG_UNDEFINED)
}

/// `fs.cp(src, dest, options, callback)`.
#[unsafe(no_mangle)]
pub extern "C" fn js_fs_cp_callback(from_value: f64, to_value: f64, arg2: f64, arg3: f64) -> f64 {
    const TAG_UNDEFINED: u64 = 0x7FFC_0000_0000_0001;
    let options = if extract_closure_ptr(arg2).is_null() {
        arg2
    } else {
        f64::from_bits(TAG_UNDEFINED)
    };
    let cb = callback_or_arg3(arg2, arg3);
    match js_fs_cp_async_result(from_value, to_value, options) {
        Ok(()) => call_cb0(cb),
        Err(err_val) => unsafe {
            call_cb_err1(cb, err_val);
            return f64::from_bits(TAG_UNDEFINED);
        },
    }
    f64::from_bits(TAG_UNDEFINED)
}

// `fs.rmdir(path[, options], callback)`.
crate::realm_decl! { "node:fs.rmdir", effects = { path(arg(0)); coerce(arg(1), ShallowInspect); reads(field(arg(1), recursive)); coerce(field(arg(1), recursive), ToPrimitive); coerce(arg(2), ShallowInspect); calls(arg(1), this = prim(undefined), args = [runtime_error | prim(null)], throws = host); calls(arg(2), this = prim(undefined), args = [runtime_error | prim(null)], throws = host); stores(fresh); returns(prim(undefined)) } }
#[unsafe(no_mangle)]
pub extern "C" fn js_fs_rmdir_callback(path_value: f64, arg1: f64, arg2: f64) -> f64 {
    const TAG_UNDEFINED: u64 = 0x7FFC_0000_0000_0001;
    let options = if extract_closure_ptr(arg1).is_null() {
        arg1
    } else {
        f64::from_bits(TAG_UNDEFINED)
    };
    let cb = callback_or_arg2(arg1, arg2);
    unsafe {
        if let Err(err_val) = crate::fs::validate_rmdir_options(options) {
            crate::exception::throw_core(err_val);
        }
        match crate::fs::js_fs_rmdir_result(path_value, options) {
            Ok(()) => call_cb0(cb),
            Err(err_val) => call_cb_err1(cb, err_val.value()),
        }
    }
    f64::from_bits(TAG_UNDEFINED)
}

// `fs.ftruncate(fd, len, callback)` — sync ftruncate + immediate callback.
crate::realm_decl! { "node:fs.ftruncate", effects = { coerce(arg(0), ShallowInspect); coerce(arg(1), ShallowInspect); coerce(arg(2), ShallowInspect); calls(arg(2), this = prim(undefined), args = [runtime_error | prim(null)], throws = host); stores(fresh); returns(prim(undefined)) } }
#[unsafe(no_mangle)]
pub extern "C" fn js_fs_ftruncate_callback(fd_value: f64, len_value: f64, callback: f64) -> f64 {
    const TAG_UNDEFINED: u64 = 0x7FFC_0000_0000_0001;
    // Node's `validateInt32(fd)` throws synchronously on a non-numeric fd; the
    // "valid type but bad/closed descriptor" and syscall failures are delivered
    // to the callback as the first arg (#2749).
    crate::fs::validate::validate_fd(fd_value);
    let cb = required_callback(callback);
    unsafe {
        match crate::fs::js_fs_ftruncate_result(fd_value, len_value) {
            Ok(()) => call_cb0(cb),
            Err(err_val) => call_cb_err1(cb, err_val.value()),
        }
    }
    f64::from_bits(TAG_UNDEFINED)
}

/// The callback gets `null`, or the error, once the disk has answered.
fn sync_then_call(fd: i32, data_only: bool, callback: *const ClosureHeader) {
    let callback = crate::value::js_nanbox_pointer(callback as i64);
    request_sync(fd, data_only, callback, |callback, error| {
        let callback = extract_closure_ptr(callback);
        match error {
            None => call_cb0(callback),
            Some(error) => unsafe { call_cb_err1(callback, error) },
        }
    });
}

// `fs.fsync(fd, callback)` — on the blocking pool, see `sync_request`.
crate::realm_decl! { "node:fs.fsync", effects = { coerce(arg(0), ShallowInspect); coerce(arg(1), ShallowInspect); calls(arg(1), this = prim(undefined), args = [runtime_error | prim(null)], throws = host); stores(fresh); returns(prim(undefined)) } }
#[unsafe(no_mangle)]
pub extern "C" fn js_fs_fsync_callback(fd_value: f64, callback: f64) -> f64 {
    const TAG_UNDEFINED: u64 = 0x7FFC_0000_0000_0001;
    crate::fs::validate::validate_fd(fd_value);
    let cb = required_callback(callback);
    if let Some(err_val) = crate::fs::validate::fd_open_callback_error(fd_value, "fsync") {
        unsafe { call_cb_err1(cb, err_val) };
        return f64::from_bits(TAG_UNDEFINED);
    }
    sync_then_call(fd_value as i32, false, cb);
    f64::from_bits(TAG_UNDEFINED)
}

// `fs.fdatasync(fd, callback)` — the same.
crate::realm_decl! { "node:fs.fdatasync", effects = { coerce(arg(0), ShallowInspect); coerce(arg(1), ShallowInspect); calls(arg(1), this = prim(undefined), args = [runtime_error | prim(null)], throws = host); stores(fresh); returns(prim(undefined)) } }
#[unsafe(no_mangle)]
pub extern "C" fn js_fs_fdatasync_callback(fd_value: f64, callback: f64) -> f64 {
    const TAG_UNDEFINED: u64 = 0x7FFC_0000_0000_0001;
    crate::fs::validate::validate_fd(fd_value);
    let cb = required_callback(callback);
    if let Some(err_val) = crate::fs::validate::fd_open_callback_error(fd_value, "fdatasync") {
        unsafe { call_cb_err1(cb, err_val) };
        return f64::from_bits(TAG_UNDEFINED);
    }
    sync_then_call(fd_value as i32, true, cb);
    f64::from_bits(TAG_UNDEFINED)
}

// `fs.fchmod(fd, mode, callback)`.
crate::realm_decl! { "node:fs.fchmod", effects = { coerce(arg(0), ShallowInspect); coerce(arg(1), ShallowInspect); coerce(arg(2), ShallowInspect); calls(arg(2), this = prim(undefined), args = [runtime_error | prim(null)], throws = host); stores(fresh); returns(prim(undefined)) } }
#[unsafe(no_mangle)]
pub extern "C" fn js_fs_fchmod_callback(fd_value: f64, mode_value: f64, callback: f64) -> f64 {
    const TAG_UNDEFINED: u64 = 0x7FFC_0000_0000_0001;
    crate::fs::validate::validate_fd(fd_value);
    let cb = required_callback(callback);
    if let Some(err_val) = crate::fs::validate::fd_open_callback_error(fd_value, "fchmod") {
        unsafe { call_cb_err1(cb, err_val) };
        return f64::from_bits(TAG_UNDEFINED);
    }
    let _ = js_fs_fchmod_sync(fd_value, mode_value);
    call_cb0(cb);
    f64::from_bits(TAG_UNDEFINED)
}

// `fs.fchown(fd, uid, gid, callback)`.
crate::realm_decl! { "node:fs.fchown", effects = { coerce(arg(0), ShallowInspect); coerce(arg(1), ShallowInspect); coerce(arg(2), ShallowInspect); coerce(arg(3), ShallowInspect); calls(arg(3), this = prim(undefined), args = [runtime_error | prim(null)], throws = host); stores(fresh); returns(prim(undefined)) } }
#[unsafe(no_mangle)]
pub extern "C" fn js_fs_fchown_callback(
    fd_value: f64,
    uid_value: f64,
    gid_value: f64,
    callback: f64,
) -> f64 {
    const TAG_UNDEFINED: u64 = 0x7FFC_0000_0000_0001;
    // Node validates fd/uid/gid types synchronously (throwing on bad types),
    // then delivers EBADF (closed fd) and syscall failures (e.g. EPERM) to the
    // callback as the first argument (#2749).
    crate::fs::validate::validate_fd(fd_value);
    crate::fs::validate::validate_int32(uid_value, "uid", -1, u32::MAX as i64);
    crate::fs::validate::validate_int32(gid_value, "gid", -1, u32::MAX as i64);
    let cb = required_callback(callback);
    unsafe {
        match crate::fs::js_fs_fchown_result(fd_value, uid_value, gid_value) {
            Ok(()) => call_cb0(cb),
            Err(err_val) => call_cb_err1(cb, err_val.value()),
        }
    }
    f64::from_bits(TAG_UNDEFINED)
}

// `fs.utimes(path, atime, mtime, callback)`.
crate::realm_decl! { "node:fs.utimes", effects = { path(arg(0)); coerce(arg(3), ShallowInspect); calls(arg(3), this = prim(undefined), args = [runtime_error | prim(null)], throws = host); stores(fresh); returns(prim(undefined)) } }
#[unsafe(no_mangle)]
pub extern "C" fn js_fs_utimes_callback(
    path_value: f64,
    atime_value: f64,
    mtime_value: f64,
    callback: f64,
) -> f64 {
    const TAG_UNDEFINED: u64 = 0x7FFC_0000_0000_0001;
    let cb = required_callback(callback);
    unsafe {
        match crate::fs::js_fs_utimes_result(path_value, atime_value, mtime_value, false) {
            Ok(()) => call_cb0(cb),
            Err(err) => call_cb_err1(cb, err.value()),
        }
    }
    f64::from_bits(TAG_UNDEFINED)
}

// `fs.lutimes(path, atime, mtime, callback)`.
crate::realm_decl! { "node:fs.lutimes", effects = { path(arg(0)); coerce(arg(3), ShallowInspect); calls(arg(3), this = prim(undefined), args = [runtime_error | prim(null)], throws = host); stores(fresh); returns(prim(undefined)) } }
#[unsafe(no_mangle)]
pub extern "C" fn js_fs_lutimes_callback(
    path_value: f64,
    atime_value: f64,
    mtime_value: f64,
    callback: f64,
) -> f64 {
    const TAG_UNDEFINED: u64 = 0x7FFC_0000_0000_0001;
    let cb = required_callback(callback);
    unsafe {
        match crate::fs::js_fs_utimes_result(path_value, atime_value, mtime_value, true) {
            Ok(()) => call_cb0(cb),
            Err(err) => call_cb_err1(cb, err.value()),
        }
    }
    f64::from_bits(TAG_UNDEFINED)
}

// `fs.futimes(fd, atime, mtime, callback)`.
crate::realm_decl! { "node:fs.futimes", effects = { coerce(arg(0), ShallowInspect); coerce(arg(3), ShallowInspect); calls(arg(3), this = prim(undefined), args = [runtime_error | prim(null)], throws = host); stores(fresh); returns(prim(undefined)) } }
#[unsafe(no_mangle)]
pub extern "C" fn js_fs_futimes_callback(
    fd_value: f64,
    atime_value: f64,
    mtime_value: f64,
    callback: f64,
) -> f64 {
    const TAG_UNDEFINED: u64 = 0x7FFC_0000_0000_0001;
    // Node's `validateInt32(fd)` throws synchronously on a non-numeric fd; the
    // bad/closed descriptor and syscall failures are delivered to the callback
    // as the first argument (#2749).
    crate::fs::validate::validate_fd(fd_value);
    let cb = required_callback(callback);
    unsafe {
        match crate::fs::js_fs_futimes_result(fd_value, atime_value, mtime_value) {
            Ok(()) => call_cb0(cb),
            Err(err) => call_cb_err1(cb, err.value()),
        }
    }
    f64::from_bits(TAG_UNDEFINED)
}

// `fs.read`: the forms of node's `read(fd, buffer, offsetOrOptions, length,
// position, callback)`, told apart by the number of arguments.
crate::realm_decl! { "node:fs.read", effects = { coerce(arg(0), ShallowInspect); reads(field(arg(1), buffer)); reads(field(arg(1), offset)); reads(field(arg(1), length)); reads(field(arg(1), position)); reads(field(arg(2), offset)); reads(field(arg(2), length)); reads(field(arg(2), position)); stores_bytes(arg(1)); stores_bytes(field(arg(1), buffer)); coerce(arg(1), ShallowInspect); coerce(arg(2), ShallowInspect); coerce(arg(3), ShallowInspect); coerce(arg(5), ShallowInspect); coerce(arg(3), ToPrimitive); coerce(field(arg(1), offset), ToPrimitive); coerce(field(arg(1), length), ToPrimitive); coerce(field(arg(2), offset), ToPrimitive); coerce(field(arg(2), length), ToPrimitive); calls(arg(1), this = prim(undefined), args = [runtime_error | prim(null), prim(num), arg(1) | field(arg(1), buffer) | fresh(Buffer.prototype)], throws = host); calls(arg(2), this = prim(undefined), args = [runtime_error | prim(null), prim(num), arg(1) | field(arg(1), buffer) | fresh(Buffer.prototype)], throws = host); calls(arg(3), this = prim(undefined), args = [runtime_error | prim(null), prim(num), arg(1) | field(arg(1), buffer) | fresh(Buffer.prototype)], throws = host); calls(arg(5), this = prim(undefined), args = [runtime_error | prim(null), prim(num), arg(1) | field(arg(1), buffer) | fresh(Buffer.prototype)], throws = host); stores(fresh); returns(prim(undefined)) } }
pub(crate) fn fs_read(args: [f64; 6], count: usize) -> f64 {
    use crate::fs::io_args::{ABSENT, IoArgs, option_field, validate_nullable_options};
    crate::fs::validate::validate_fd(args[0]);
    let scope = crate::gc::RuntimeHandleScope::new();
    let args = args.map(|value| scope.root_nanbox_f64(value));
    let arg = |index: usize| args[index].get_nanbox_f64();
    // Where the options are; five arguments or more have none.
    let options = match count {
        4 => {
            validate_nullable_options(arg(2));
            Some(2)
        }
        3 if !crate::fs::is_view(arg(1)) => Some(1),
        _ => None,
    };
    let data = if count >= 4 || count == 3 && options.is_none() {
        arg(1)
    } else {
        let given = options.and_then(|index| option_field(&args[index], b"buffer"));
        given.unwrap_or_else(|| {
            let fresh = crate::buffer::js_buffer_alloc(16384, 0);
            f64::from_bits(crate::value::JSValue::pointer(fresh as *const u8).bits())
        })
    };
    let data = scope.root_nanbox_f64(data);
    let io = if count > 4 {
        IoArgs::given(&scope, [arg(2), arg(3), arg(4)])
    } else {
        let options = options.map_or(ABSENT, arg);
        if !is_undefined_value(options) {
            validate_nullable_options(options);
        }
        IoArgs::from_options(&scope, &data, options)
    };
    crate::fs::validate_read_buffer(data.get_nanbox_f64());
    let callback = match count {
        0..=2 => 1,
        3 => 2,
        4 => 3,
        _ => 5,
    };
    required_callback(arg(callback));
    let range = io.read_range(&data);
    let result = range.map_or(Ok(0.0), |range| {
        fd_request(arg(0), "read", |fd| {
            crate::fs::read_sync_result(fd, data.get_nanbox_f64(), &range)
        })
    });
    answer(&args[callback], result, &data);
    ABSENT
}

/// One request on an open fd: the count, or the error for its callback.
fn fd_request(
    fd: f64,
    syscall: &'static str,
    request: impl FnOnce(i32) -> std::io::Result<f64>,
) -> Result<f64, f64> {
    match crate::fs::validate::fd_open_callback_error(fd, syscall) {
        Some(error) => Err(error),
        None => {
            request(fd as i32).map_err(|err| unsafe { build_fs_error_value_no_path(&err, syscall) })
        }
    }
}

/// `callback(err, count, data)`.
fn answer(
    callback: &crate::gc::RuntimeHandle<'_>,
    result: Result<f64, f64>,
    data: &crate::gc::RuntimeHandle<'_>,
) {
    let null = f64::from_bits(crate::value::TAG_NULL);
    let (error, count) = match result {
        Ok(count) => (null, count),
        Err(error) => (error, 0.0),
    };
    let callback = extract_closure_ptr(callback.get_nanbox_f64());
    defer_fs_callback(callback, &[error, count, data.get_nanbox_f64()]);
}

// `fs.write`: node's `write(fd, buffer, offsetOrOptions, length, position,
// callback)` and `write(fd, string, position, encoding, callback)`.
crate::realm_decl! { "node:fs.write", effects = { coerce(arg(0), ShallowInspect); reads(field(arg(2), offset)); reads(field(arg(2), length)); reads(field(arg(2), position)); coerce(field(arg(2), offset), ToPrimitive); coerce(arg(2), ShallowInspect); coerce(arg(3), ShallowInspect); coerce(arg(4), ShallowInspect); coerce(arg(5), ShallowInspect); calls(arg(2), this = prim(undefined), args = [runtime_error | prim(null), prim(num), arg(1)], throws = host); calls(arg(3), this = prim(undefined), args = [runtime_error | prim(null), prim(num), arg(1)], throws = host); calls(arg(4), this = prim(undefined), args = [runtime_error | prim(null), prim(num), arg(1)], throws = host); calls(arg(5), this = prim(undefined), args = [runtime_error | prim(null), prim(num), arg(1)], throws = host); stores(fresh); returns(prim(undefined)) } }
pub(crate) fn fs_write(args: [f64; 6]) -> f64 {
    use crate::fs::io_args::ABSENT;
    crate::fs::validate::validate_fd(args[0]);
    let scope = crate::gc::RuntimeHandleScope::new();
    let args = args.map(|value| scope.root_nanbox_f64(value));
    let arg = |index: usize| args[index].get_nanbox_f64();
    let data = &args[1];
    if !crate::fs::is_view(arg(1)) {
        crate::fs::validate_write_data(arg(1));
        let is_function = |index| crate::object::value_is_callable(arg(index));
        let (position, encoding, callback) = match () {
            () if is_function(4) => (arg(2), arg(3), 4),
            () if is_function(2) => (ABSENT, ABSENT, 2),
            () => (arg(2), ABSENT, 3),
        };
        crate::fs::validate_hex_length(arg(1), encoding);
        required_callback(arg(callback));
        let result = fd_request(arg(0), "write", |fd| {
            crate::fs::write_string_sync_result(fd, arg(1), position, encoding)
        });
        answer(&args[callback], result, data);
        return ABSENT;
    }
    // `callback ||= position || length || offset`
    let callback = [5, 4, 3]
        .into_iter()
        .find(|index| crate::value::js_is_truthy(arg(*index)) != 0)
        .unwrap_or(2);
    required_callback(arg(callback));
    let io = crate::fs::view_write_args(&scope, data, [arg(2), arg(3), arg(4)]);
    io.drop_callable_offset();
    let range = io.write_range(data);
    let result = fd_request(arg(0), "write", |fd| {
        crate::fs::write_buffer_sync_result(fd, arg(1), &range)
    });
    answer(&args[callback], result, data);
    ABSENT
}

// `fs.readv(fd, buffers[, position], callback)`.
crate::realm_decl! { "node:fs.readv", effects = { coerce(arg(0), ShallowInspect); coerce(arg(2), ShallowInspect); coerce(arg(3), ShallowInspect); stores_bytes(elems(arg(1))); calls(arg(2), this = prim(undefined), args = [runtime_error | prim(null), prim(num), arg(1)], throws = host); calls(arg(3), this = prim(undefined), args = [runtime_error | prim(null), prim(num), arg(1)], throws = host); stores(fresh); returns(prim(undefined)) } }
pub(crate) fn fs_readv(args: [f64; 4]) -> f64 {
    vector_request(args, "read", crate::fs::readv_result)
}

// `fs.writev(fd, buffers[, position], callback)`.
crate::realm_decl! { "node:fs.writev", effects = { coerce(arg(0), ShallowInspect); coerce(arg(2), ShallowInspect); coerce(arg(3), ShallowInspect); reads(elems(arg(1))); calls(arg(2), this = prim(undefined), args = [runtime_error | prim(null), prim(num), arg(1)], throws = host); calls(arg(3), this = prim(undefined), args = [runtime_error | prim(null), prim(num), arg(1)], throws = host); stores(fresh); returns(prim(undefined)) } }
pub(crate) fn fs_writev(args: [f64; 4]) -> f64 {
    vector_request(args, "write", crate::fs::writev_result)
}

fn vector_request(
    args: [f64; 4],
    syscall: &'static str,
    request: fn(i32, f64, f64) -> std::io::Result<f64>,
) -> f64 {
    crate::fs::validate::validate_fd(args[0]);
    let scope = crate::gc::RuntimeHandleScope::new();
    let args = args.map(|value| scope.root_nanbox_f64(value));
    let arg = |index: usize| args[index].get_nanbox_f64();
    crate::fs::validate_buffer_array(arg(1));
    // `callback ||= position`
    let callback = if crate::value::js_is_truthy(arg(3)) != 0 {
        3
    } else {
        2
    };
    required_callback(arg(callback));
    let nothing = syscall == "write" && crate::fs::is_empty_vector(arg(1));
    let result = if nothing {
        Ok(0.0)
    } else {
        fd_request(arg(0), syscall, |fd| request(fd, arg(1), arg(2)))
    };
    answer(&args[callback], result, &args[1]);
    crate::fs::io_args::ABSENT
}

// `fs.rename(oldPath, newPath, callback)` — sync rename + immediate callback.
crate::realm_decl! { "node:fs.rename", effects = { path(arg(0)); path(arg(1)); coerce(arg(2), ShallowInspect); calls(arg(2), this = prim(undefined), args = [runtime_error | prim(null)], throws = host); stores(fresh); returns(prim(undefined)) } }
#[unsafe(no_mangle)]
pub extern "C" fn js_fs_rename_callback(from_value: f64, to_value: f64, callback: f64) -> f64 {
    const TAG_UNDEFINED: u64 = 0x7FFC_0000_0000_0001;
    let cb = required_callback(callback);
    unsafe {
        match crate::fs::js_fs_rename_result(from_value, to_value) {
            Ok(()) => call_cb0(cb),
            Err(err_val) => call_cb_err1(cb, err_val.value()),
        }
    }
    f64::from_bits(TAG_UNDEFINED)
}

// `fs.copyFile(src, dest, callback)` — sync copy + immediate callback.
crate::realm_decl! { "node:fs.copyFile", effects = { path(arg(0)); path(arg(1)); coerce(arg(2), ShallowInspect); coerce(arg(3), ShallowInspect); calls(arg(2), this = prim(undefined), args = [runtime_error | prim(null)], throws = host); calls(arg(3), this = prim(undefined), args = [runtime_error | prim(null)], throws = host); stores(fresh); returns(prim(undefined)) } }
#[unsafe(no_mangle)]
pub extern "C" fn js_fs_copy_file_callback(
    from_value: f64,
    to_value: f64,
    arg2: f64,
    arg3: f64,
) -> f64 {
    const TAG_UNDEFINED: u64 = 0x7FFC_0000_0000_0001;
    let flags = if extract_closure_ptr(arg2).is_null() {
        arg2
    } else {
        f64::from_bits(TAG_UNDEFINED)
    };
    crate::fs::validate::validate_path("src", from_value);
    crate::fs::validate::validate_path("dest", to_value);
    let cb = callback_or_arg3(arg2, arg3);
    crate::fs::validate::validate_fs_mode(flags);
    unsafe {
        match crate::fs::js_fs_copy_file_result(from_value, to_value, flags) {
            Ok(()) => call_cb0(cb),
            Err(err_val) => call_cb_err1(cb, err_val.value()),
        }
    }
    f64::from_bits(TAG_UNDEFINED)
}

#[cfg(test)]
mod sso_tests_1781 {
    use super::*;

    /// #1781: fs flag strings ("r", "r+", "w", "a", "wx", …) are all <= 5
    /// bytes, so they are inline SSO values (tag 0x7FF9). `is_string()` is
    /// STRING_TAG-only and rejected every one — `decode_flags_string`
    /// returned None for all flags, breaking string flag parsing.
    #[test]
    fn decode_flags_string_handles_sso_flags() {
        for flag in ["r", "r+", "w", "w+", "a", "a+", "wx", "ax", "as"] {
            let v = crate::value::JSValue::try_short_string(flag.as_bytes())
                .expect("flag <= 5 bytes encodes as inline SSO");
            assert!(
                v.is_short_string(),
                "{flag:?} should be an inline SSO value"
            );
            let got = unsafe { decode_flags_string(f64::from_bits(v.bits())) };
            assert_eq!(got.as_deref(), Some(flag), "decode mismatch for {flag:?}");
        }
    }
}
