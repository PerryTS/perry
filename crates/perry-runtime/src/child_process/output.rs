use super::*;

use sync_run::{CpRun, CpRunError, CpRunOptions};

use crate::buffer::StringTooLong;
use crate::object::js_object_set_field_by_name;
use crate::string::{js_string_from_bytes, StringHeader};
use crate::value::JSValue;

pub(crate) const CP_ABORT_ERROR_CLASS_ID: u32 = 0x7FFF_FDC0;

// ============================================================================
// Output encoding + error shape — #1935 / #1936 / #1937 / #1938
// ============================================================================
//
// These helpers are shared by exec / execFile and the synchronous forms.
// `exec`/`execFile` default to `"utf8"` (callback stdout/stderr are strings);
// `execSync`/`execFileSync`/`spawnSync` default to `"buffer"`. `encoding:
// "buffer"` or `null` always yields Buffers; any other named encoding decodes
// the bytes with it. On a non-zero exit Node attaches diagnostic properties to
// the error (`code`/`signal`/`killed`/`cmd` for the callback form;
// `status`/`signal`/`pid`/`output`/`stdout`/`stderr`/`cmd` for the sync throw).

/// Resolved form for captured stdout/stderr bytes.
pub(crate) enum CpOutput {
    Buffer,
    Text(String),
}

/// Read the `encoding` option off a NaN-boxed options value. `default_text`
/// picks the default when `encoding` is absent (exec/execFile → utf8 text;
/// the sync forms → Buffer). `null` / `"buffer"` always mean Buffer.
pub(crate) fn cp_read_output_mode(opts_val: f64, default_text: bool) -> CpOutput {
    let enc = cp_get_field(opts_val, b"encoding");
    let bits = enc.to_bits();
    if JSValue::from_bits(bits).is_undefined() {
        return if default_text {
            CpOutput::Text("utf8".to_string())
        } else {
            CpOutput::Buffer
        };
    }
    if bits == TAG_NULL_BITS {
        return CpOutput::Buffer;
    }
    match cp_value_to_string(enc) {
        Some(s) if s.eq_ignore_ascii_case("buffer") => CpOutput::Buffer,
        Some(s) => CpOutput::Text(s),
        // Non-string, non-null, non-undefined encoding — fall back to Buffer.
        None => CpOutput::Buffer,
    }
}

/// Decode raw bytes to a `StringHeader` using a Node encoding name, as
/// `Buffer#toString` does; `Err` when the text would be longer than the
/// maximum string length (nothing is thrown, so the caller can release its
/// captured output first).
fn cp_encode_text(bytes: &[u8], enc: &str) -> Result<*mut StringHeader, StringTooLong> {
    let encoding = match enc.to_ascii_lowercase().as_str() {
        "hex" => 1,
        "base64" => 2,
        "base64url" => 3,
        // latin1: each byte maps to a code point in U+0000..U+00FF.
        "latin1" | "binary" => 4,
        // utf8 / utf-8 / ascii / unknown — UTF-8 (lossy for invalid).
        _ => 0,
    };
    crate::buffer::decode_bytes_to_string(bytes, encoding)
}

/// Box captured bytes per the resolved output mode (Buffer or decoded string).
pub(crate) fn cp_try_box_output(bytes: &[u8], mode: &CpOutput) -> Result<f64, StringTooLong> {
    Ok(match mode {
        CpOutput::Buffer => cp_make_buffer(bytes),
        CpOutput::Text(enc) => crate::value::js_nanbox_string(cp_encode_text(bytes, enc)? as i64),
    })
}

/// [`cp_try_box_output`] for bytes the caller does not own (an empty output,
/// one stream chunk): an over-long text throws `ERR_STRING_TOO_LONG` here.
pub(crate) fn cp_box_output(bytes: &[u8], mode: &CpOutput) -> f64 {
    cp_try_box_output(bytes, mode)
        .unwrap_or_else(|StringTooLong| crate::string::throw_string_too_long())
}

pub(crate) fn cp_box_run_output(
    bytes: &[u8],
    piped: bool,
    mode: &CpOutput,
) -> Result<f64, StringTooLong> {
    if piped {
        cp_try_box_output(bytes, mode)
    } else {
        Ok(TAG_NULL_F64)
    }
}

/// What a synchronous child_process call throws. The body returns it instead
/// of throwing, so its captured output and other Rust-owned buffers are
/// dropped before [`cp_sync_settle`] throws (a JS throw skips Rust drops).
pub(crate) enum CpSyncThrow {
    /// Output text longer than the maximum string length: node's
    /// `Buffer#toString` error, `ERR_STRING_TOO_LONG`.
    TooLong,
    /// The error value a failed execSync/execFileSync throws.
    Error(f64),
}

impl From<StringTooLong> for CpSyncThrow {
    fn from(_: StringTooLong) -> Self {
        CpSyncThrow::TooLong
    }
}

/// Return the result of a synchronous call's body, or throw what it reported.
pub(crate) fn cp_sync_settle<T>(result: Result<T, CpSyncThrow>) -> T {
    match result {
        Ok(value) => value,
        Err(CpSyncThrow::TooLong) => crate::string::throw_string_too_long(),
        Err(CpSyncThrow::Error(err)) => crate::exception::throw_open(err),
    }
}

/// Decoded exit disposition of a finished child.
pub(crate) struct CpExit {
    /// Exit code when the child exited normally; `None` when killed by signal.
    pub(crate) code: Option<i32>,
    /// Signal number when the child was killed by a signal (Unix only).
    pub(crate) signal: Option<i32>,
}

pub(crate) fn cp_decode_status(status: &std::process::ExitStatus) -> CpExit {
    #[cfg(unix)]
    let signal = {
        use std::os::unix::process::ExitStatusExt;
        status.signal()
    };
    #[cfg(not(unix))]
    let signal: Option<i32> = None;
    CpExit {
        code: status.code(),
        signal,
    }
}

/// Map a spawn-failure `io::Error` to the Node errno-style `code` string: libuv's
/// name for the OS errno.
pub(crate) fn cp_io_error_code(e: &std::io::Error) -> &'static str {
    // An embedded agent's host declined a spawn of its own executable.
    if e.kind() == std::io::ErrorKind::Unsupported {
        return "ENOTSUP";
    }
    crate::io_error::io_error_code(e)
}

/// Node's `errno` for a failure `code`: the number libuv gives that code
/// (negative), from the same table that names the code.
pub(crate) fn cp_errno_number(_code: &str) -> f64 {
    #[cfg(unix)]
    return crate::util_syserr::system_error_code_for_name(_code).map_or(0.0, |n| n as f64);
    #[cfg(not(unix))]
    return 0.0;
}

/// One extra field of a child_process error, in the order Node attaches it: a
/// value the caller already holds (rooted by the builder from its entry on),
/// or a string the builder makes right before it stores it, with the error
/// rooted, so no made string waits across another allocation.
#[derive(Clone, Copy)]
pub(crate) enum CpErrField<'a> {
    Value(f64),
    Str(&'a str),
}

/// Build an error-like heap object. `ErrorHeader` rejects dynamic-property
/// writes, so for the rich shape Node attaches we use a regular object whose
/// class extends `Error` (so `instanceof Error` / `typeof` still report
/// error-ish) and set the props by name. Returns a NaN-boxed pointer.
fn cp_make_error_with_class(
    class_id: u32,
    name: &str,
    message: &str,
    extra: &[(&str, CpErrField)],
) -> f64 {
    // Every key and string value allocates and may collect: the values the
    // caller made, the error object and each value are rooted, the object is
    // read back for every store, and each `Str` extra is made right before
    // its store.
    let scope = crate::gc::RuntimeHandleScope::new();
    let extra_values: Vec<_> = extra
        .iter()
        .map(|(_, field)| match field {
            CpErrField::Value(value) => Some(scope.root_nanbox_f64(*value)),
            CpErrField::Str(_) => None,
        })
        .collect();
    crate::object::js_register_class_extends_error(class_id);
    let obj = scope.root_raw_mut_ptr(crate::object::js_object_alloc(
        class_id,
        (extra.len() + 2) as u32,
    ));
    let set = |key: &str, value: f64| {
        let value = scope.root_nanbox_f64(value);
        let kp = js_string_from_bytes(key.as_ptr(), key.len() as u32);
        js_object_set_field_by_name(obj.get_raw_mut_ptr(), kp, value.get_nanbox_f64());
    };
    set("name", cp_box_string(name));
    set("message", cp_box_string(message));
    // The realm's original constructor, whatever the global binding holds.
    let constructor = crate::object::builtin_constructor_value(name);
    set("constructor", constructor);
    // `name`/`message` are non-enumerable on a Node Error (only the diagnostic
    // props are enumerable), so keep them out of `Object.keys(err)`.
    let attrs = crate::object::PropertyAttrs::new(true, false, true);
    for key in ["name", "message", "constructor"] {
        let addr = obj.get_raw_mut_ptr::<u8>() as usize;
        crate::object::set_property_attrs(addr, key.to_string(), attrs);
    }
    for ((k, field), value) in extra.iter().zip(&extra_values) {
        let value = match (field, value) {
            (CpErrField::Str(text), _) => cp_box_string(text),
            (CpErrField::Value(_), Some(value)) => value.get_nanbox_f64(),
            (CpErrField::Value(_), None) => unreachable!("every value extra is rooted"),
        };
        set(k, value);
    }
    cp_box_ptr(obj.get_raw_mut_ptr::<u8>())
}

pub(crate) fn cp_make_error(message: &str, extra: &[(&str, CpErrField)]) -> f64 {
    cp_make_error_with_class(crate::error::CLASS_ID_ERROR, "Error", message, extra)
}

/// A launch failure's error, `{errno, code, syscall, path[, spawnargs]}` in
/// Node's key order. Each value is made right before it is stored, with the
/// error rooted (`CpErrField::Str`), so no made value waits across another
/// allocation.
pub(crate) fn cp_make_launch_error(
    message: &str,
    code: &str,
    syscall: &str,
    path: &str,
    spawnargs: Option<&[String]>,
) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let err = scope.root_nanbox_f64(cp_make_error(
        message,
        &[
            ("errno", CpErrField::Value(cp_errno_number(code))),
            ("code", CpErrField::Str(code)),
            ("syscall", CpErrField::Str(syscall)),
            ("path", CpErrField::Str(path)),
        ],
    ));
    if let Some(args) = spawnargs {
        let items: Vec<&str> = args.iter().map(String::as_str).collect();
        let value = cp_box_string_array(&items);
        cp_set_field(err.get_nanbox_f64(), b"spawnargs", value);
    }
    err.get_nanbox_f64()
}

fn cp_make_range_error(message: &str, extra: &[(&str, CpErrField)]) -> f64 {
    cp_make_error_with_class(
        crate::error::CLASS_ID_RANGE_ERROR,
        "RangeError",
        message,
        extra,
    )
}

pub(crate) fn cp_abort_error(cmd: Option<&str>) -> f64 {
    // Each key and value string allocates: the error object and each value
    // are rooted across them (see `cp_make_error_with_class`).
    let scope = crate::gc::RuntimeHandleScope::new();
    crate::object::js_register_class_extends_error(CP_ABORT_ERROR_CLASS_ID);
    let obj = scope.root_raw_mut_ptr(crate::object::js_object_alloc(CP_ABORT_ERROR_CLASS_ID, 4));
    let set = |key: &str, value: f64| {
        let value = scope.root_nanbox_f64(value);
        let kp = js_string_from_bytes(key.as_ptr(), key.len() as u32);
        js_object_set_field_by_name(obj.get_raw_mut_ptr(), kp, value.get_nanbox_f64());
    };
    set("code", cp_box_string("ABORT_ERR"));
    set("name", cp_box_string("AbortError"));
    set("message", cp_box_string("The operation was aborted"));
    if let Some(cmd) = cmd {
        set("cmd", cp_box_string(cmd));
    }
    let hidden = crate::object::PropertyAttrs::new(true, false, true);
    let addr = obj.get_raw_mut_ptr::<u8>() as usize;
    crate::object::set_property_attrs(addr, "message".to_string(), hidden);
    cp_box_ptr(obj.get_raw_mut_ptr::<u8>())
}

/// `[null, stdout, stderr]` — the Node `output` array shared by spawnSync and
/// the execSync throw error.
pub(crate) fn cp_output_array(stdout: f64, stderr: f64) -> f64 {
    // The array allocates and may collect: both outputs are rooted across it
    // and pushed from the roots (three slots fit, so the pushes do not grow).
    let scope = crate::gc::RuntimeHandleScope::new();
    let stdout = scope.root_nanbox_f64(stdout);
    let stderr = scope.root_nanbox_f64(stderr);
    let mut arr = crate::array::js_array_alloc(3);
    arr = crate::array::js_array_push_f64(arr, TAG_NULL_F64);
    arr = crate::array::js_array_push_f64(arr, stdout.get_nanbox_f64());
    arr = crate::array::js_array_push_f64(arr, stderr.get_nanbox_f64());
    cp_box_ptr(arr as *const u8)
}

/// The `(code, signal, killed)` callback-error fields, matching Node: `code` is
/// the numeric exit code, or the signal name when the child was killed by a
/// signal (and on spawn failure, the errno string); `signal` is the signal name
/// or `null`; `killed` is `true` only when terminated by a signal. Strings are
/// made by the error builder, at their store.
fn cp_error_code_signal(run: &CpRun) -> (CpErrField<'static>, CpErrField<'static>, f64) {
    use CpErrField::{Str, Value};
    if let Some((errno_code, _)) = run.spawn_error {
        return (Str(errno_code), Value(TAG_NULL_F64), TAG_FALSE_F64);
    }
    match (run.code, run.signal) {
        (_, Some(sig)) => {
            let name = cp_signal_name(sig);
            (Str(name), Str(name), TAG_TRUE_F64)
        }
        (Some(c), None) => (Value(c as f64), Value(TAG_NULL_F64), TAG_FALSE_F64),
        (None, None) => (Value(TAG_NULL_F64), Value(TAG_NULL_F64), TAG_FALSE_F64),
    }
}

/// Build the `(err, stdout, stderr)` callback error for a failed exec/execFile
/// run — Node attaches `code`/`signal`/`killed`/`cmd` (plus `errno`/`syscall`/
/// `path` on spawn failure). `cmd` is the human-readable command string;
/// `file` is the program actually launched (Node's spawn-failure `syscall`/
/// `path`/message use the file alone, while `.cmd` keeps the display string —
/// `execFile("x", ["a"])` ENOENT reads `syscall: "spawn x"`, `cmd: "x a"`). #1935.
fn cp_exec_callback_error(run: &CpRun, options: &CpRunOptions, cmd: &str, file: &str) -> f64 {
    use CpErrField::{Str, Value};
    if let Some((errno_code, _)) = run.spawn_error {
        let syscall = format!("spawn {file}");
        let message = format!("{syscall} {errno_code}");
        return cp_make_error(
            &message,
            &[
                ("code", Str(errno_code)),
                ("errno", Value(cp_errno_number(errno_code))),
                ("syscall", Str(&syscall)),
                ("path", Str(file)),
                ("cmd", Str(cmd)),
                ("killed", Value(TAG_FALSE_F64)),
                ("signal", Value(TAG_NULL_F64)),
            ],
        );
    }
    if let Some(run_error) = run.run_error {
        match run_error {
            CpRunError::MaxBuffer => {
                let stream = if run.stdout.len() > options.max_buffer {
                    "stdout"
                } else {
                    "stderr"
                };
                let message = format!("{stream} maxBuffer length exceeded");
                return cp_make_range_error(
                    &message,
                    &[
                        ("code", Str("ERR_CHILD_PROCESS_STDIO_MAXBUFFER")),
                        ("cmd", Str(cmd)),
                    ],
                );
            }
            CpRunError::Timeout => {
                let signal = run.signal.map(cp_signal_name).unwrap_or("SIGTERM");
                let message = format!(
                    "Command failed: {cmd}\n{}",
                    String::from_utf8_lossy(&run.stderr)
                );
                return cp_make_error(
                    &message,
                    &[
                        ("code", Value(TAG_NULL_F64)),
                        ("killed", Value(TAG_TRUE_F64)),
                        ("signal", Str(signal)),
                        ("cmd", Str(cmd)),
                    ],
                );
            }
        }
    }
    let (code, signal, killed) = cp_error_code_signal(run);
    // Node's message is `Command failed: <cmd>\n<stderr>`.
    let message = format!(
        "Command failed: {cmd}\n{}",
        String::from_utf8_lossy(&run.stderr)
    );
    cp_make_error(
        &message,
        &[
            ("code", code),
            ("killed", Value(killed)),
            ("signal", signal),
            ("cmd", Str(cmd)),
        ],
    )
}

pub(crate) fn cp_exec_callback_output_bytes<'a>(
    run: &'a CpRun,
    options: &CpRunOptions,
) -> (&'a [u8], &'a [u8]) {
    if run.run_error != Some(CpRunError::MaxBuffer) {
        return (&run.stdout, &run.stderr);
    }
    if run.stdout.len() > options.max_buffer {
        let limit = options.max_buffer.min(run.stdout.len());
        return (&run.stdout[..limit], &run.stderr);
    }
    if run.stderr.len() > options.max_buffer {
        let limit = options.max_buffer.min(run.stderr.len());
        return (&run.stdout, &run.stderr[..limit]);
    }
    (&run.stdout, &run.stderr)
}

/// Build the `(err, stdout, stderr)` triple an exec/execFile callback receives
/// from a finished (or failed) run, boxed per `mode`. Shared by the synchronous
/// no-op-callback fast paths and the async reactor (#4912), so a deferred
/// callback is byte-identical to the former immediate one.
pub(crate) fn cp_exec_callback_args(
    run: &CpRun,
    options: &CpRunOptions,
    cmd: &str,
    file: &str,
    mode: &CpOutput,
) -> Result<(f64, f64, f64), StringTooLong> {
    // Each output and the error allocate and may collect: the outputs are
    // rooted as they are made and read back after the error is built.
    let scope = crate::gc::RuntimeHandleScope::new();
    let (stdout_bytes, stderr_bytes) = cp_exec_callback_output_bytes(run, options);
    let stdout_box = scope.root_nanbox_f64(cp_try_box_output(stdout_bytes, mode)?);
    let stderr_box = scope.root_nanbox_f64(cp_try_box_output(stderr_bytes, mode)?);
    let err_val = if run.success() {
        TAG_NULL_F64
    } else {
        cp_exec_callback_error(run, options, cmd, file)
    };
    Ok((
        err_val,
        stdout_box.get_nanbox_f64(),
        stderr_box.get_nanbox_f64(),
    ))
}

/// The error Node throws from a failed execSync/execFileSync — carries
/// `status`/`signal`/`pid`/`output`/`stdout`/`stderr`/`cmd`. #1938.
pub(crate) fn cp_sync_error(run: &CpRun, cmd: &str, stdout: f64, stderr: f64) -> f64 {
    use CpErrField::{Str, Value};
    // The output array and the error allocate and may collect: both outputs
    // are rooted from entry and the array as it is made; the signal and code
    // strings are made by the error builder at their stores.
    let scope = crate::gc::RuntimeHandleScope::new();
    let stdout = scope.root_nanbox_f64(stdout);
    let stderr = scope.root_nanbox_f64(stderr);
    let status = match run.code {
        Some(c) => c as f64,
        None => TAG_NULL_F64,
    };
    let signal = match run.signal {
        Some(s) => Str(cp_signal_name(s)),
        None => Value(TAG_NULL_F64),
    };
    let pid = match run.pid {
        Some(p) => p as f64,
        None => TAG_NULL_F64,
    };
    let output = scope.root_nanbox_f64(cp_output_array(
        stdout.get_nanbox_f64(),
        stderr.get_nanbox_f64(),
    ));
    if let Some(run_error) = run.run_error {
        let code = run_error.code();
        let syscall = format!("spawnSync {cmd}");
        let message = format!("{syscall} {code}");
        let err = cp_make_error(
            &message,
            &[
                ("code", Str(code)),
                ("errno", Value(cp_errno_number(code))),
                ("syscall", Str(&syscall)),
                ("status", Value(status)),
                ("signal", signal),
                ("output", Value(output.get_nanbox_f64())),
                ("pid", Value(pid)),
                ("stdout", Value(stdout.get_nanbox_f64())),
                ("stderr", Value(stderr.get_nanbox_f64())),
            ],
        );
        return err;
    }
    // Node's execSync/execFileSync error enumerates exactly
    // status/signal/output/pid/stdout/stderr (no `cmd` own prop — that is on the
    // async exec callback error). The command is still surfaced in `message`.
    let message = match &run.spawn_error {
        Some((code, _)) => format!("Command failed: {cmd} {code}"),
        None => format!("Command failed: {cmd}"),
    };
    // Field order matches Node's insertion order (status, signal, output, pid,
    // stdout, stderr) so `Object.keys(err)` is byte-identical.
    let mut fields = vec![
        ("status", Value(status)),
        ("signal", signal),
        ("output", Value(output.get_nanbox_f64())),
        ("pid", Value(pid)),
        ("stdout", Value(stdout.get_nanbox_f64())),
        ("stderr", Value(stderr.get_nanbox_f64())),
    ];
    if let Some((code, _)) = &run.spawn_error {
        fields.push(("code", Str(code)));
    }
    cp_make_error(&message, &fields)
}

/// `file arg1 arg2…` — the human-readable command string Node uses for the
/// execFile error `.cmd`.
pub(crate) fn cp_file_cmd_display(file: &str, args: &[String]) -> String {
    if args.is_empty() {
        file.to_string()
    } else {
        format!("{} {}", file, args.join(" "))
    }
}

#[cfg(all(test, unix))]
mod errno_code_tests {
    use super::{cp_errno_number, cp_io_error_code};

    #[test]
    fn spawn_errors_are_named_and_numbered_by_the_libuv_errno_table() {
        for (errno, name) in [
            (libc::ENOENT, "ENOENT"),
            (libc::ENXIO, "ENXIO"),
            (libc::E2BIG, "E2BIG"),
            (libc::ENOEXEC, "ENOEXEC"),
            (libc::EMFILE, "EMFILE"),
            (libc::ENOMEM, "ENOMEM"),
        ] {
            let err = std::io::Error::from_raw_os_error(errno);
            let code = cp_io_error_code(&err);
            assert_eq!(code, name);
            assert_eq!(cp_errno_number(code), -(errno as f64));
        }
    }
}
