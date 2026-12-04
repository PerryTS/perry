use super::*;

use std::collections::HashMap;
use std::fs::File;
use std::process::{Command, Stdio};
use std::sync::{
    atomic::{AtomicU64, Ordering},
    Mutex,
};

use crate::object::ObjectHeader;
use crate::string::js_string_from_bytes;

// ============================================================================
// Background Process Registry
// ============================================================================

static NEXT_HANDLE_ID: AtomicU64 = AtomicU64::new(1);

static PROCESS_REGISTRY: std::sync::LazyLock<Mutex<HashMap<u64, std::process::Child>>> =
    std::sync::LazyLock::new(|| Mutex::new(HashMap::new()));

/// Helper: extract a Rust string from a NaN-boxed f64 string value — a heap
/// `STRING_TAG` string or an inline SSO one (#11519; masking an SSO value's
/// bits used to dereference its inline characters as an address).
pub(crate) unsafe fn extract_string_from_nanboxed(val: f64) -> Option<String> {
    crate::string::with_string_value_bytes(val, |bytes| {
        std::str::from_utf8(bytes).ok().map(|s| s.to_string())
    })
    .flatten()
}

/// Build an object with two f64 fields and named keys.
pub(crate) unsafe fn make_two_field_object(
    first_key: &str,
    first_val: f64,
    second_key: &str,
    second_val: f64,
) -> *mut ObjectHeader {
    use crate::array::{js_array_alloc, js_array_push_f64};
    use crate::value::js_nanbox_string;

    let obj = crate::object::js_object_alloc(0, 2);
    crate::object::js_object_set_field_f64(obj, 0, first_val);
    crate::object::js_object_set_field_f64(obj, 1, second_val);

    // Build keys array so named property access works
    let keys = js_array_alloc(2);
    let k1 = js_string_from_bytes(first_key.as_ptr(), first_key.len() as u32);
    let k2 = js_string_from_bytes(second_key.as_ptr(), second_key.len() as u32);
    let k1_boxed = js_nanbox_string(k1 as i64);
    let k2_boxed = js_nanbox_string(k2 as i64);
    js_array_push_f64(keys, k1_boxed);
    js_array_push_f64(keys, k2_boxed);
    crate::object::js_object_set_keys(obj, keys);

    obj
}

/// Spawn a process in the background (non-blocking).
/// cmd_val: NaN-boxed string (command path)
/// args_ptr: raw pointer to ArrayHeader of string args (0 = none)
/// log_file_val: NaN-boxed string (path to redirect stdout+stderr)
/// env_json_val: NaN-boxed string (JSON {"KEY":"VAL"}) or null/undefined
/// Returns: object {pid: number, handleId: number} or null on error
#[unsafe(no_mangle)]
pub extern "C" fn js_child_process_spawn_background(
    cmd_val: f64,
    args_ptr: i64,
    log_file_val: f64,
    env_json_val: f64,
) -> *mut ObjectHeader {
    cp_require_process_support();
    unsafe {
        let cmd_str = match extract_string_from_nanboxed(cmd_val) {
            Some(s) => s,
            None => return std::ptr::null_mut(),
        };
        let log_file_str = match extract_string_from_nanboxed(log_file_val) {
            Some(s) => s,
            None => return std::ptr::null_mut(),
        };

        // Parse the env JSON up front so we can read its `PATH` for command
        // resolution below (an env override with a `PATH` key is what pushes
        // std onto the `fork`+`exec` fallback for a bare command name).
        let env_map = {
            let env_bits = env_json_val.to_bits();
            if env_bits != TAG_NULL_BITS && env_bits != TAG_UNDEFINED_BITS {
                extract_string_from_nanboxed(env_json_val).and_then(|env_json| {
                    serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(&env_json)
                        .ok()
                })
            } else {
                None
            }
        };

        // Resolve a bare command name to an absolute path so std uses
        // `posix_spawn` instead of the `fork`+`exec` fallback that an env
        // override triggers — the macOS fork/dyld deadlock fix (see
        // `options::cp_command_for_program`). `arg0` preserves argv[0].
        let mut command = {
            #[cfg(unix)]
            {
                let resolved = if cmd_str.contains('/') {
                    None
                } else {
                    let path = env_map
                        .as_ref()
                        .and_then(|m| m.get("PATH"))
                        .and_then(|v| v.as_str())
                        .map(str::to_string)
                        .or_else(|| crate::agent_state::env::std_var("PATH").ok())
                        .unwrap_or_default();
                    super::cp_resolve_program_path(&cmd_str, &path)
                };
                match resolved {
                    Some(abs) => {
                        use std::os::unix::process::CommandExt;
                        let mut c = Command::new(abs);
                        c.arg0(&cmd_str);
                        c
                    }
                    None => Command::new(&cmd_str),
                }
            }
            #[cfg(not(unix))]
            {
                Command::new(&cmd_str)
            }
        };

        // Add arguments if provided
        if args_ptr != 0 {
            // The args list may have grown after it was handed over, leaving
            // this pointer on a forwarding stub; resolve it first.
            let arr_ptr = crate::array::clean_arr_ptr(args_ptr as *const crate::array::ArrayHeader);
            let args_len = if arr_ptr.is_null() {
                0
            } else {
                (*arr_ptr).length as usize
            };
            for i in 0..args_len {
                let arg_val = crate::array::js_array_get_f64(arr_ptr, i as u32);
                if let Some(arg_str) = extract_string_from_nanboxed(arg_val) {
                    command.arg(arg_str);
                }
            }
        }

        // Apply the parsed env (string values only), matching prior behavior.
        if let Some(map) = env_map {
            for (k, v) in map {
                if let Some(val_str) = v.as_str() {
                    command.env(k, val_str);
                }
            }
        }

        // Redirect stdout+stderr to log file (try_clone for stderr)
        match File::create(&log_file_str) {
            Ok(stdout_file) => match stdout_file.try_clone() {
                Ok(stderr_file) => {
                    command.stdout(Stdio::from(stdout_file));
                    command.stderr(Stdio::from(stderr_file));
                }
                Err(_) => {
                    command.stdout(Stdio::from(stdout_file));
                    command.stderr(Stdio::null());
                }
            },
            Err(_) => {
                command.stdout(Stdio::null());
                command.stderr(Stdio::null());
            }
        }

        match command.spawn() {
            Ok(child) => {
                let pid = child.id() as f64;
                let handle_id = NEXT_HANDLE_ID.fetch_add(1, Ordering::SeqCst);
                if let Ok(mut registry) = PROCESS_REGISTRY.lock() {
                    registry.insert(handle_id, child);
                }
                make_two_field_object("pid", pid, "handleId", handle_id as f64)
            }
            Err(_) => std::ptr::null_mut(),
        }
    }
}

/// Spawn `cmd` fully detached from the parent process (orphaned — survives
/// parent exit). Stdin/stdout/stderr go to the OS's null device.
///
/// This is the shared detach implementation used by both `js_child_process_spawn_detached`
/// (the user-facing FFI) and `perry-updater`'s relaunch path. Keep the
/// per-OS detachment logic (Unix `setsid`, Windows `DETACHED_PROCESS |
/// CREATE_NEW_PROCESS_GROUP`) in this one place — it's subtle and easy to
/// get wrong if duplicated.
///
/// Returns the spawned child's PID on success, or `None` on failure (caller
/// chooses how to surface that — `-1.0`/`-1` etc.).
pub fn spawn_detached_command(cmd: &str, args: &[&str], cwd: Option<&str>) -> Option<u32> {
    cp_require_process_support();
    let mut command = Command::new(cmd);
    for a in args {
        command.arg(a);
    }
    if let Some(d) = cwd {
        command.current_dir(d);
    }

    // Detach stdio so the child doesn't inherit the parent's terminal.
    command.stdin(Stdio::null());
    command.stdout(Stdio::null());
    command.stderr(Stdio::null());

    // Detach from process group so parent exit doesn't take the child with it.
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        unsafe {
            command.pre_exec(|| {
                // setsid creates a new session + new process group and detaches
                // from the controlling terminal.
                if libc::setsid() < 0 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // DETACHED_PROCESS = 0x00000008, CREATE_NEW_PROCESS_GROUP = 0x00000200
        command.creation_flags(0x00000008 | 0x00000200);
    }

    match command.spawn() {
        Ok(child) => {
            let pid = child.id();
            // Drop the Child handle without wait() — the OS reaps it.
            std::mem::drop(child);
            Some(pid)
        }
        Err(_) => None,
    }
}

/// Spawn a process fully detached from the parent (orphaned, survives parent exit).
/// Used by the auto-updater to relaunch the new binary before this process exits.
/// cmd_val: NaN-boxed string (command path)
/// args_ptr: raw pointer to ArrayHeader of string args (0 = none)
/// cwd_val: NaN-boxed string (working directory) or null/undefined for cwd inheritance
/// Returns: pid as f64 on success, -1.0 on error
#[unsafe(no_mangle)]
pub extern "C" fn js_child_process_spawn_detached(
    cmd_val: f64,
    args_ptr: i64,
    cwd_val: f64,
) -> f64 {
    unsafe {
        let cmd_str = match extract_string_from_nanboxed(cmd_val) {
            Some(s) => s,
            None => return -1.0,
        };

        let mut owned_args: Vec<String> = Vec::new();
        if args_ptr != 0 {
            // The args list may have grown after it was handed over, leaving
            // this pointer on a forwarding stub; resolve it first.
            let arr_ptr = crate::array::clean_arr_ptr(args_ptr as *const crate::array::ArrayHeader);
            let args_len = if arr_ptr.is_null() {
                0
            } else {
                (*arr_ptr).length as usize
            };
            for i in 0..args_len {
                let arg_val = crate::array::js_array_get_f64(arr_ptr, i as u32);
                if let Some(arg_str) = extract_string_from_nanboxed(arg_val) {
                    owned_args.push(arg_str);
                }
            }
        }
        let args_refs: Vec<&str> = owned_args.iter().map(String::as_str).collect();

        let cwd_bits = cwd_val.to_bits();
        let cwd_owned = if cwd_bits != TAG_NULL_BITS && cwd_bits != TAG_UNDEFINED_BITS {
            extract_string_from_nanboxed(cwd_val)
        } else {
            None
        };
        let cwd_ref: Option<&str> = cwd_owned.as_deref();

        match spawn_detached_command(&cmd_str, &args_refs, cwd_ref) {
            Some(pid) => pid as f64,
            None => -1.0,
        }
    }
}

/// Get the status of a background process (non-blocking).
/// Returns: object {alive: boolean, exitCode: number | null}
#[unsafe(no_mangle)]
pub extern "C" fn js_child_process_get_process_status(handle_id_val: f64) -> *mut ObjectHeader {
    let handle_id = handle_id_val as u64;

    unsafe {
        if let Ok(mut registry) = PROCESS_REGISTRY.lock() {
            if let Some(child) = registry.get_mut(&handle_id) {
                match child.try_wait() {
                    Ok(None) => {
                        // Still running
                        make_two_field_object("alive", TAG_TRUE_F64, "exitCode", TAG_NULL_F64)
                    }
                    Ok(Some(status)) => {
                        let exit_code = status.code().unwrap_or(-1) as f64;
                        registry.remove(&handle_id);
                        make_two_field_object("alive", TAG_FALSE_F64, "exitCode", exit_code)
                    }
                    Err(_) => make_two_field_object("alive", TAG_FALSE_F64, "exitCode", -1.0f64),
                }
            } else {
                // Handle not found — process already exited/cleaned up
                make_two_field_object("alive", TAG_FALSE_F64, "exitCode", TAG_NULL_F64)
            }
        } else {
            std::ptr::null_mut()
        }
    }
}

/// Kill a background process and remove from registry.
/// Returns: 1 on success, 0 on failure
#[unsafe(no_mangle)]
pub extern "C" fn js_child_process_kill_process(handle_id_val: f64) -> i32 {
    let handle_id = handle_id_val as u64;
    if let Ok(mut registry) = PROCESS_REGISTRY.lock() {
        if let Some(mut child) = registry.remove(&handle_id) {
            let _ = child.kill();
            return 1;
        }
    }
    0
}
