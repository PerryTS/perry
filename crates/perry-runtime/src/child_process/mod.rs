//! Child Process module - provides process spawning capabilities

// #1934: live-streaming `spawn` reactor (non-blocking child, stdout/stderr
// pumped through the event loop, live `stdin.write()` / `kill()`).
pub mod reactor;
// #1933: `fork()` + IPC channel (parent `send`/`'message'`/`disconnect`, child
// `process.send`/`process.on('message')`).
pub mod fork;
#[cfg(windows)]
pub(crate) mod ipc_transport;
#[cfg(windows)]
mod windows_child;

/// Test seam: launch `command` through the Windows child path (host offer,
/// then the OS) with the given stdio kinds.
#[cfg(all(test, windows))]
pub(crate) fn windows_child_spawn_for_test(
    command: &mut std::process::Command,
    stdio: &[CpStdio],
) -> std::io::Result<windows_child::Child> {
    windows_child::spawn(command, stdio, None, false, false)
}
#[cfg(windows)]
pub(crate) mod windows_fork;
// #2130: V8 structured-clone codec for `serialization: 'advanced'` IPC.
pub(crate) mod v8_serde;
// #2555: sync buffered `input`, `timeout`, and `maxBuffer` execution options.
mod sync_run;
// #3079: setup-time command/file/args validation (`ERR_INVALID_ARG_TYPE`).
mod validate;
pub(crate) use validate::cp_validate_command;
pub use validate::{
    js_child_process_validate_args, js_child_process_validate_command,
    js_child_process_validate_fork_module, js_child_process_validate_options,
    js_child_process_validate_spawn_args,
};

// #3137: reuse the codec for the public `node:v8` serialize/deserialize API.
// #3680: class-based `v8.Serializer` / `v8.Deserializer` builders.
pub(crate) use v8_serde::{
    prune_dead_v8_instances, v8_class_deserializer_new, v8_class_deserializer_read_double,
    v8_class_deserializer_read_header, v8_class_deserializer_read_offset,
    v8_class_deserializer_read_raw_bytes, v8_class_deserializer_read_uint32,
    v8_class_deserializer_read_uint64, v8_class_deserializer_read_value,
    v8_class_deserializer_transfer_array_buffer, v8_class_deserializer_wire_format_version,
    v8_class_instance_own, v8_class_serializer_new, v8_class_serializer_release,
    v8_class_serializer_transfer_array_buffer, v8_class_serializer_write_double,
    v8_class_serializer_write_header, v8_class_serializer_write_raw_bytes,
    v8_class_serializer_write_uint32, v8_class_serializer_write_uint64,
    v8_class_serializer_write_value, v8_deserialize, v8_serialize, v8_serialize_or_throw,
};

use std::process::Command;
#[cfg(not(unix))]
use std::process::Stdio;

#[cfg(test)]
use crate::object::js_object_get_field_by_name_f64;

use sync_run::{CpRun, CpRunError, CpRunOptions};

use crate::closure::{
    ClosureHeader, js_closure_alloc, js_closure_get_capture_ptr, js_closure_set_capture_ptr,
};
use crate::object::{ObjectHeader, js_object_set_field_by_name};
use crate::string::{StringHeader, js_string_from_bytes};
use crate::value::JSValue;

// ----------------------------------------------------------------------------
// Topical sub-modules (split out of this file; pure code move).
// ----------------------------------------------------------------------------
mod builder;
pub(crate) mod default_signals;
mod emitter;
mod exec;
mod failed_spawn;
mod options;
mod output;
mod registry;
mod signals;
mod value_util;

// Re-export every moved item that is referenced from outside its sibling
// (the existing `reactor` / `fork` / `sync_run` / `v8_serde` modules reach
// these via `use super::*` or `use super::{...}`, and some are
// `crate::child_process::...` public/crate API). Visibility matches the
// item's own visibility.

// registry.rs — background-process registry + detach FFI.
pub(crate) use registry::make_two_field_object;
pub use registry::{
    js_child_process_get_process_status, js_child_process_kill_process,
    js_child_process_spawn_background, js_child_process_spawn_detached, spawn_detached_command,
};

// value_util.rs — NaN-box value helpers.
pub(crate) use value_util::{
    cp_args_from_value, cp_array_ptr, cp_box_ptr, cp_box_string, cp_box_string_array,
    cp_box_string_bytes, cp_coerce_string, cp_get_field, cp_make_buffer, cp_object_ptr,
    cp_options_from_args, cp_options_value, cp_read_string_header, cp_set_field, cp_this,
    cp_undefined, cp_value_to_bytes, cp_value_to_string,
};

// signals.rs — signal name/number mapping + kill/timeout reads.
pub(crate) use signals::{
    CP_SIGTERM, cp_kill_argument, cp_read_kill_signal, cp_read_timeout, cp_signal_from_value,
    cp_signal_is_valid, cp_signal_name, cp_throw_unknown_signal,
};

// emitter.rs — EventEmitter listener registry, method bodies, IPC send/disconnect.
pub(crate) use emitter::{
    cp_emit, cp_method_child_spawn, cp_method_disconnect, cp_method_dispose, cp_method_emit,
    cp_method_kill, cp_method_on, cp_method_ref, cp_method_remove_all_listeners,
    cp_method_remove_listener, cp_method_send, cp_method_this0, cp_method_unref, cp_register,
    js_fork_child,
};
#[cfg(not(unix))]
pub(crate) use emitter::{
    cp_method_pipe, cp_method_read, cp_method_set_encoding, cp_method_stdin_end,
    cp_method_stdin_write, cp_readable_end, cp_stdin_finish,
};

// builder.rs — heap object construction + shape ids.
pub use builder::set_net_provider_install;
pub(crate) use builder::{
    CP_SHAPE_ID, CpFn, cp_build_object, cp_build_unstarted_child_process, cp_install_dispose,
};
#[cfg(not(unix))]
pub(crate) use builder::{cp_build_readable, cp_build_writable};

// options.rs — command option application (cwd/env/uid/gid/argv0/detached/stdio).
#[cfg(unix)]
pub(crate) use options::cp_resolve_program_path;
#[cfg(not(unix))]
pub(crate) use options::cp_stdio_js_value;
pub(crate) use options::{
    CpStdio, cp_apply_argv0, cp_apply_detached, cp_apply_live_stdio, cp_apply_options,
    cp_build_command, cp_read_abort_signal, cp_read_stdio, cp_spawnargs_argv0, cp_stdio_from_fd,
    cp_stdio_slots, cp_stdio_stream_fd,
};

// output.rs — output encoding, error shape, exit decoding.
pub(crate) use output::{
    CpErrField, CpExit, CpOutput, CpSyncThrow, cp_abort_error, cp_box_output, cp_box_run_output,
    cp_decode_status, cp_errno_number, cp_exec_callback_error, cp_exit_code_number,
    cp_file_cmd_display, cp_io_error_code, cp_make_error, cp_make_launch_error, cp_output_array,
    cp_read_output_mode, cp_sync_error, cp_sync_settle, cp_try_box_output,
};

// exec.rs — exec / execFile / spawnSync / execSync FFI + promisify wrappers.
pub(crate) use exec::make_promisified_child_process;
pub use exec::{
    js_child_process_exec, js_child_process_exec_file, js_child_process_exec_file_sync,
    js_child_process_exec_sync, js_child_process_spawn, js_child_process_spawn_sync,
};

// ============================================================================
// NaN-boxing tag constants (inline to avoid pub(crate) visibility issues)
// ============================================================================
pub(crate) const TAG_NULL_BITS: u64 = 0x7FFC_0000_0000_0002;
pub(crate) const TAG_UNDEFINED_BITS: u64 = 0x7FFC_0000_0000_0001;
pub(crate) const TAG_TRUE_F64: f64 = f64::from_bits(0x7FFC_0000_0000_0004u64);
pub(crate) const TAG_FALSE_F64: f64 = f64::from_bits(0x7FFC_0000_0000_0003u64);
pub(crate) const TAG_NULL_F64: f64 = f64::from_bits(0x7FFC_0000_0000_0002u64);

/// WASI has no host process creation API. Reject before allocating child state
/// or acquiring process registries, so the exception remains safely catchable.
#[inline]
fn cp_require_process_support() {
    #[cfg(target_os = "wasi")]
    crate::fs::validate::throw_error_with_code(
        "child_process is not supported on WASI",
        "ERR_NOT_SUPPORTED",
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_exec_sync_echo() {
        let cmd = "echo hello";
        let cmd_ptr = js_string_from_bytes(cmd.as_ptr(), cmd.len() as u32);
        let result = js_child_process_exec_sync(cmd_ptr, cp_undefined());

        // #1937: execSync returns a Buffer by default; verify it carries the
        // echoed bytes.
        assert!(JSValue::from_bits(result.to_bits()).is_pointer());
        let buf =
            (result.to_bits() & crate::value::POINTER_MASK) as *const crate::buffer::BufferHeader;
        assert!(!buf.is_null());
        unsafe {
            assert!(crate::buffer::store::raw_length(buf as usize) > 0);
        }
    }

    /// Codegen strips every child_process operand through `js_ffi_arg_ptr`, so
    /// an inline command (`execSync("echo")`) arrives as a scratch header that
    /// the next strips on this thread reuse. The entry reads it first.
    #[cfg(not(windows))]
    #[test]
    fn exec_sync_runs_an_inline_command_from_its_scratch_header() {
        let value = JSValue::short_string_unchecked(b"echo");
        let cmd = crate::value::js_ffi_arg_ptr(f64::from_bits(value.bits())) as *const StringHeader;
        let result = js_child_process_exec_sync(cmd, cp_undefined());
        assert!(JSValue::from_bits(result.to_bits()).is_pointer());
        let buf =
            (result.to_bits() & crate::value::POINTER_MASK) as *const crate::buffer::BufferHeader;
        // `echo` with no arguments prints one newline.
        assert_eq!(unsafe { crate::buffer::store::raw_length(buf as usize) }, 1);
    }

    /// `execSync("echo a", "utf8")`: the options operand is an inline string
    /// value. Node spreads it into an object of index keys, which sets no
    /// option, so stdout is a Buffer. The entry reads options only off a heap
    /// object and never boxes the string as one.
    #[cfg(not(windows))]
    #[test]
    fn exec_sync_reads_no_option_off_an_inline_string() {
        let cmd = "echo a";
        let cmd_ptr = js_string_from_bytes(cmd.as_ptr(), cmd.len() as u32);
        let opts = JSValue::short_string_unchecked(b"utf8");
        let result = js_child_process_exec_sync(cmd_ptr, f64::from_bits(opts.bits()));
        assert!(JSValue::from_bits(result.to_bits()).is_pointer());
        let buf =
            (result.to_bits() & crate::value::POINTER_MASK) as *const crate::buffer::BufferHeader;
        assert!(crate::buffer::is_registered_buffer(buf as usize));
        assert_eq!(unsafe { crate::buffer::store::raw_length(buf as usize) }, 2);
    }

    #[test]
    fn test_spawn_sync_result_fields() {
        // The result is a declared runtime layout: register them first.
        crate::gc::initialize_runtime_fixture();
        // #1936: spawnSync result carries pid / output / stdout / stderr /
        // status / signal.
        //
        // `echo` is a real executable on unix but a cmd.exe BUILTIN on
        // Windows — spawnSync (no shell) can never launch it there, in Node
        // too (ENOENT). The subject is the result shape of a SUCCESSFUL
        // spawn, so spawn `cmd /c echo hi` on Windows instead (#7356).
        #[cfg(windows)]
        let (cmd, extra_args): (&str, &[&[u8]]) = ("cmd", &[b"/c", b"echo"]);
        #[cfg(not(windows))]
        let (cmd, extra_args): (&str, &[&[u8]]) = ("echo", &[]);

        let cmd_ptr = js_string_from_bytes(cmd.as_ptr(), cmd.len() as u32);
        let args = crate::array::js_array_alloc((extra_args.len() + 1) as u32);
        for a in extra_args {
            let s = js_string_from_bytes(a.as_ptr(), a.len() as u32);
            crate::array::js_array_push_f64(args, crate::value::js_nanbox_string(s as i64));
        }
        let hi = js_string_from_bytes(b"hi".as_ptr(), 2);
        crate::array::js_array_push_f64(args, crate::value::js_nanbox_string(hi as i64));

        let result =
            js_child_process_spawn_sync(cmd_ptr, cp_box_ptr(args as *const u8), cp_undefined());
        assert!(!result.is_null());
        let get = |name: &[u8]| -> f64 {
            let k = js_string_from_bytes(name.as_ptr(), name.len() as u32);
            js_object_get_field_by_name_f64(result, k)
        };
        // status should be the numeric exit code 0.
        assert_eq!(get(b"status"), 0.0);
        // pid is a positive number.
        assert!(get(b"pid") > 0.0);
        // output / stdout / stderr are present (pointers, not undefined).
        for f in [
            b"output".as_slice(),
            b"stdout".as_slice(),
            b"stderr".as_slice(),
        ] {
            assert!(JSValue::from_bits(get(f).to_bits()).is_pointer());
        }
        // signal is null on a clean exit.
        assert_eq!(get(b"signal").to_bits(), TAG_NULL_BITS);
        // A successful run has no `error` (node omits it): the record's
        // optional slot holds the hole, and the key is absent.
        unsafe {
            assert!(crate::object::key_view::object_may_have_holes(result));
            let keys = crate::object::js_object_keys(result);
            let mut names = Vec::new();
            for i in 0..crate::array::js_array_length(keys) {
                let mut sso = [0u8; crate::value::SHORT_STRING_MAX_LEN];
                let key = crate::array::js_array_get(keys, i);
                names.push(
                    String::from_utf8(
                        crate::string::js_string_key_bytes(key, &mut sso)
                            .unwrap()
                            .to_vec(),
                    )
                    .unwrap(),
                );
            }
            assert_eq!(
                names,
                ["status", "signal", "output", "pid", "stdout", "stderr"]
            );
            assert!(crate::object::key_view::own_key_bytes_is_hole(
                result, b"error"
            ));
        }
        assert_eq!(get(b"error").to_bits(), crate::value::TAG_UNDEFINED);
    }
}
