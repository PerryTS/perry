//! `child_process.fork(modulePath[, args][, options])` + IPC channel — #1933.
//!
//! `fork` is `spawn` plus a duplex IPC channel. Perry compiles ahead-of-time and
//! has no embedded interpreter to "fork into", so — like Node, whose `fork`
//! launches `process.execPath` (the `node` binary) on the module — we launch a
//! configurable interpreter (`options.execPath`, else `$PERRY_FORK_EXECPATH`,
//! else `node`) on `modulePath`. The IPC channel is a Unix `socketpair(2)` or
//! Windows named pipe: the parent keeps one end; the child inherits the other
//! as fd 3 with `NODE_CHANNEL_FD=3` (Node's convention), so a Node child's
//! `process.send` / `process.on('message')` interoperate out of the box.
//!
//! The returned ChildProcess reuses the #1934 reactor for its lifecycle
//! (`spawn`/`data`/`end`/`exit`/`close`, live `kill`) and adds
//! `send` / `disconnect` / `connected` / `channel` plus `'message'` delivery.
//! Messages are newline-delimited JSON (Node's default `'json'` IPC
//! serialization). Windows additionally wraps payloads in libuv's IPC pipe
//! frame so Node and compiled Perry children share the same byte stream.

use super::*;
use std::process::Command;
use std::time::Duration;

/// `child_process.fork(modulePath[, args][, options])`. `module_ptr` is a raw
/// string pointer (the codegen boundary string-coerces a URL module path);
/// `args` and `options` are the operands' JS values (`undefined` when absent).
#[unsafe(no_mangle)]
pub extern "C" fn js_child_process_fork(module_ptr: i64, args: f64, options: f64) -> f64 {
    cp_require_process_support();
    let module_raw = unsafe { cp_read_string_header(module_ptr) };
    // Every argument and option read is a Get that can run a getter and
    // collect, and every object built below allocates: the operands, the
    // option bag, the signal and the ChildProcess are rooted here and read
    // back from their roots at each use, as `spawn_sync` does.
    let scope = crate::gc::RuntimeHandleScope::new();
    let args = scope.root_nanbox_f64(args);
    let options = scope.root_nanbox_f64(options);
    if module_raw.contains('\0') {
        crate::fs::validate::throw_type_error_with_code(
            "The argument must not contain null bytes",
            "ERR_INVALID_ARG_VALUE",
        );
    }
    let module = if module_raw.starts_with("file:") {
        crate::module_require::file_url_text::module_base_to_path(cp_box_string(&module_raw))
            .unwrap_or(module_raw)
    } else {
        module_raw
    };
    let arg_strs = cp_args_from_value(args.get_nanbox_f64());
    let opts = scope.root_nanbox_f64(cp_options_from_args(
        args.get_nanbox_f64(),
        options.get_nanbox_f64(),
    ));
    let abort_signal =
        cp_read_abort_signal(opts.get_nanbox_f64()).map(|signal| scope.root_nanbox_f64(signal));

    // Launch interpreter: options.execPath → $PERRY_FORK_EXECPATH → the
    // current AOT executable when it forks its own source entry → "node".
    // Running the current executable is both cheaper and semantically
    // important: a compiled parent and its self-forked child must share Perry's
    // handle/liveness behavior instead of silently switching runtimes.
    let entry_path = current_entry_path();
    let exec_path = cp_value_to_string(cp_get_field(opts.get_nanbox_f64(), b"execPath"))
        .filter(|s| !s.is_empty())
        .or_else(|| {
            std::env::var("PERRY_FORK_EXECPATH")
                .ok()
                .filter(|s| !s.is_empty())
        })
        .or_else(|| {
            (entry_path.as_deref() == Some(module.as_str()))
                .then(crate::process::process_exec_path_string)
        })
        .unwrap_or_else(|| "node".to_string());

    // serialization: 'advanced' switches the IPC channel from newline JSON to
    // V8 structured-clone framing (#2130). Node reads NODE_CHANNEL_FD and
    // NODE_CHANNEL_SERIALIZATION_MODE during bootstrap (then deletes them from
    // process.env), so a node child honors the env var below.
    let advanced = cp_value_to_string(cp_get_field(opts.get_nanbox_f64(), b"serialization"))
        .map(|s| s == "advanced")
        .unwrap_or(false);

    // execArgv (defaults to `--experimental-strip-types` for a `.ts` module
    // under node, so TS workers run without extra config).
    let mut exec_argv = cp_args_from_value(cp_get_field(opts.get_nanbox_f64(), b"execArgv"));
    if exec_argv.is_empty() && module.ends_with(".ts") && exec_path.contains("node") {
        exec_argv.push("--experimental-strip-types".to_string());
    }

    // ChildProcess object: EventEmitter + stdio sub-objects + send/disconnect
    // (unix: pipe sockets, built once the spawn succeeded).
    #[cfg(not(unix))]
    let stdout_obj = scope.root_nanbox_f64(cp_build_readable());
    #[cfg(not(unix))]
    let stderr_obj = scope.root_nanbox_f64(cp_build_readable());
    #[cfg(not(unix))]
    let stdin_obj = scope.root_nanbox_f64(cp_build_writable());
    // An element read can run a getter and the string read can allocate: the
    // list is rooted and looked up again for every element.
    let stdio_field = scope.root_nanbox_f64(cp_get_field(opts.get_nanbox_f64(), b"stdio"));
    let mut ipc_fd = 3;
    let mut fd = 0;
    while let Some(stdio) = cp_array_ptr(stdio_field.get_nanbox_f64()) {
        if fd >= crate::array::js_array_length(stdio) {
            break;
        }
        let item = crate::array::js_array_get_f64(stdio, fd);
        if cp_value_to_string(item).as_deref() == Some("ipc") {
            ipc_fd = fd;
            break;
        }
        fd += 1;
    }
    let ipc_fd = ipc_fd as usize;
    let stdio_count = cp_array_ptr(stdio_field.get_nanbox_f64())
        .map(|stdio| crate::array::js_array_length(stdio) as usize)
        .unwrap_or(4)
        .max(4);
    let mut stdio_kinds = cp_read_stdio(opts.get_nanbox_f64(), stdio_count);
    // The IPC socket is installed by fork_launch after live stdio setup.
    stdio_kinds[ipc_fd] = CpStdio::Ignore;
    // Node fork semantics: `silent: false` (cluster.fork's default) inherits
    // stdin/stdout/stderr from the parent; `silent: true` pipes them. Only an
    // explicit `silent: false` overrides — an absent `silent` keeps Perry's
    // historical pipe default, and an explicit `stdio` option wins (#4914).
    if crate::value::JSValue::from_bits(stdio_field.get_nanbox_u64()).is_undefined()
        && cp_get_field(opts.get_nanbox_f64(), b"silent").to_bits() == crate::value::TAG_FALSE
    {
        stdio_kinds.fill(CpStdio::Inherit);
    }
    let timeout = cp_read_timeout(opts.get_nanbox_f64());
    let kill_signal = cp_read_kill_signal(opts.get_nanbox_f64());

    // spawnargs = [argv0 ?? execPath, ...execArgv, module, ...args] (matches Node).
    let argv0 = cp_spawnargs_argv0(&exec_path, opts.get_nanbox_f64());
    let spawnargs = {
        let items: Vec<&str> = std::iter::once(argv0.as_str())
            .chain(exec_argv.iter().map(String::as_str))
            .chain(std::iter::once(module.as_str()))
            .chain(arg_strs.iter().map(String::as_str))
            .collect();
        scope.root_nanbox_f64(cp_box_string_array(&items))
    };

    let cp_methods: [(&str, CpFn); 13] = [
        ("on", crate::fn_info!(cp_method_on, 2; with_declared(2))),
        ("once", crate::fn_info!(cp_method_on, 2; with_declared(2))),
        (
            "addListener",
            crate::fn_info!(cp_method_on, 2; with_declared(2)),
        ),
        (
            "prependListener",
            crate::fn_info!(cp_method_on, 2; with_declared(2)),
        ),
        (
            "removeListener",
            crate::fn_info!(cp_method_remove_listener, 2; with_declared(2)),
        ),
        (
            "off",
            crate::fn_info!(cp_method_remove_listener, 2; with_declared(2)),
        ),
        (
            "removeAllListeners",
            crate::fn_info!(cp_method_remove_all_listeners, 1; with_declared(1)),
        ),
        ("emit", crate::fn_info!(cp_method_emit, 2; with_declared(2))),
        ("kill", crate::fn_info!(cp_method_kill, 1; with_declared(1))),
        ("ref", crate::fn_info!(cp_method_ref, 0; with_declared(0))),
        (
            "unref",
            crate::fn_info!(cp_method_unref, 0; with_declared(0)),
        ),
        (
            "send",
            crate::fn_info!(cp_method_send, 4; with_declared(4), with_length(4)),
        ),
        (
            "disconnect",
            crate::fn_info!(cp_method_disconnect, 0; with_declared(0)),
        ),
    ];
    // Distinct shape band from spawn's ChildProcess (which carries no send/disconnect).
    let cp_obj = cp_build_object(&cp_methods, CP_SHAPE_ID + 0x20 + cp_methods.len() as u32);
    let cp = scope.root_nanbox_f64(cp_box_ptr(cp_obj as *const u8));
    cp_install_dispose(cp.get_nanbox_f64());

    #[cfg(not(unix))]
    let extra_streams = {
        for (key, kind, object) in [
            (&b"stdout"[..], stdio_kinds[1], &stdout_obj),
            (b"stderr", stdio_kinds[2], &stderr_obj),
            (b"stdin", stdio_kinds[0], &stdin_obj),
        ] {
            let value = cp_stdio_js_value(kind, object.get_nanbox_f64());
            cp_set_field(cp.get_nanbox_f64(), key, value);
        }
        let mut stdio = crate::array::js_array_alloc(stdio_count as u32);
        stdio = crate::array::js_array_push_f64(
            stdio,
            cp_stdio_js_value(stdio_kinds[0], stdin_obj.get_nanbox_f64()),
        );
        stdio = crate::array::js_array_push_f64(
            stdio,
            cp_stdio_js_value(stdio_kinds[1], stdout_obj.get_nanbox_f64()),
        );
        stdio = crate::array::js_array_push_f64(
            stdio,
            cp_stdio_js_value(stdio_kinds[2], stderr_obj.get_nanbox_f64()),
        );
        let mut extra_streams = Vec::new();
        for (fd, kind) in stdio_kinds.iter().copied().enumerate().skip(3) {
            let stream = if fd != ipc_fd && kind == CpStdio::Pipe {
                cp_build_readable()
            } else {
                TAG_NULL_F64
            };
            if fd != ipc_fd && kind == CpStdio::Pipe {
                extra_streams.push((fd, stream));
            }
            stdio = crate::array::js_array_push_f64(
                stdio,
                if fd == ipc_fd {
                    TAG_NULL_F64
                } else {
                    cp_stdio_js_value(kind, stream)
                },
            );
        }
        cp_set_field(
            cp.get_nanbox_f64(),
            b"stdio",
            cp_box_ptr(stdio as *const u8),
        );
        extra_streams
    };
    cp_set_field(cp.get_nanbox_f64(), b"exitCode", TAG_NULL_F64);
    cp_set_field(cp.get_nanbox_f64(), b"signalCode", TAG_NULL_F64);
    cp_set_field(cp.get_nanbox_f64(), b"killed", TAG_FALSE_F64);
    cp_set_field(cp.get_nanbox_f64(), b"connected", TAG_FALSE_F64);
    cp_set_field(cp.get_nanbox_f64(), b"channel", TAG_NULL_F64);
    cp_set_field(
        cp.get_nanbox_f64(),
        b"spawnargs",
        spawnargs.get_nanbox_f64(),
    );
    let spawnfile = cp_box_string(&exec_path);
    cp_set_field(cp.get_nanbox_f64(), b"spawnfile", spawnfile);

    // Build the command: <execPath> [execArgv] <module> [args].
    let native_self = crate::process::process_exec_path_string() == exec_path
        && (module == exec_path || entry_path.as_deref() == Some(module.as_str()));
    let mut command = Command::new(&exec_path);
    crate::agent_state::apply_command_defaults(&mut command);
    let native_exec_argv = if native_self {
        command.args(&arg_strs);
        Some(serde_json::to_string(&exec_argv).unwrap_or_else(|_| "[]".to_string()))
    } else {
        command.args(&exec_argv);
        command.arg(&module);
        command.args(&arg_strs);
        None
    };
    cp_apply_argv0(&mut command, opts.get_nanbox_f64());
    cp_apply_fork_environment(
        &mut command,
        opts.get_nanbox_f64(),
        ipc_fd,
        advanced,
        native_exec_argv.as_deref(),
    );
    cp_apply_detached(&mut command, opts.get_nanbox_f64());
    let launch = match cp_apply_live_stdio(&mut command, &stdio_kinds) {
        #[cfg(unix)]
        Ok(parents) => fork_launch(
            cp.get_nanbox_f64(),
            parents,
            command,
            ForkOptions {
                advanced,
                timeout,
                kill_signal,
                abort_signal: abort_signal.as_ref().map(|signal| signal.get_nanbox_f64()),
                opts_val: opts.get_nanbox_f64(),
            },
            ipc_fd,
            &stdio_kinds,
        ),
        #[cfg(not(unix))]
        Ok(extra_readers) => fork_launch(
            cp.get_nanbox_f64(),
            ForkStdio {
                stdout_obj: stdout_obj.get_nanbox_f64(),
                stderr_obj: stderr_obj.get_nanbox_f64(),
                stdin_obj: stdin_obj.get_nanbox_f64(),
                extra_pipes: extra_readers
                    .into_iter()
                    .filter_map(|(fd, pipe)| {
                        extra_streams
                            .iter()
                            .find(|(stream_fd, _)| *stream_fd == fd)
                            .map(|(_, stream)| (fd, *stream, pipe))
                    })
                    .collect(),
            },
            command,
            ForkOptions {
                advanced,
                timeout,
                kill_signal,
                abort_signal: abort_signal.as_ref().map(|signal| signal.get_nanbox_f64()),
                opts_val: opts.get_nanbox_f64(),
            },
            ipc_fd,
            &stdio_kinds,
        ),
        Err(error) => Err((error, Default::default())),
    };
    if let Err((error, pipes)) = launch {
        // Spawn failure: emit a deferred `error`, leave `connected` false.
        let code = cp_io_error_code(&error);
        let syscall = format!("spawn {exec_path}");
        let err = cp_make_launch_error(
            &format!("{syscall} {code}"),
            code,
            &syscall,
            &exec_path,
            None,
        );
        cp_set_field(cp.get_nanbox_f64(), b"__cpError", err);
        // Node's `onexit` for a failed fork: the stdio sockets, the error,
        // and `'close'` once the exit, the readable sockets and the IPC
        // channel have closed.
        #[cfg(unix)]
        let emit_closure = {
            cp_set_field(cp.get_nanbox_f64(), b"exitCode", cp_errno_number(code));
            reactor::cp_attach_failed_pipe_sockets(cp.get_nanbox_f64(), &stdio_kinds, pipes, true);
            crate::closure::js_closure_alloc(
                crate::fn_info!(super::failed_spawn::emit_error_then_close, 0; with_declared(0)),
                1,
            )
        };
        #[cfg(not(unix))]
        let emit_closure = {
            let () = pipes;
            crate::closure::js_closure_alloc(
                crate::fn_info!(reactor::cp_emit_spawn_error, 0; with_declared(0)),
                1,
            )
        };
        crate::closure::js_closure_set_capture_ptr(emit_closure, 0, cp.get_nanbox_u64() as i64);
        crate::builtins::js_queue_next_tick(emit_closure as i64);
    }
    cp.get_nanbox_f64()
}

/// Select the child's base before overlaying transport/bootstrap fields.
pub(super) fn cp_apply_fork_environment(
    command: &mut Command,
    opts_val: f64,
    ipc_fd: usize,
    advanced: bool,
    native_exec_argv: Option<&str>,
) {
    cp_apply_options(command, opts_val);
    command.env("NODE_CHANNEL_FD", ipc_fd.to_string());
    command.env(
        "NODE_CHANNEL_SERIALIZATION_MODE",
        if advanced { "advanced" } else { "json" },
    );
    if let Some(exec_argv) = native_exec_argv {
        command.env("PERRY_PROCESS_EXEC_ARGV", exec_argv);
    }
}

/// Compiler-seeded source entry exposed as `process.argv[1]`.
fn current_entry_path() -> Option<String> {
    let argv = crate::os::js_process_argv();
    if argv.is_null() || crate::array::js_array_length(argv) < 2 {
        return None;
    }
    cp_value_to_string(crate::array::js_array_get_f64(argv, 1)).filter(|path| !path.is_empty())
}

/// The stdio a fork's launch hands the reactor, built before the spawn:
/// readable/writable stream objects and the extra pipe readers (unix builds
/// pipe sockets after the spawn from the parent ends instead).
#[cfg(not(unix))]
struct ForkStdio {
    stdout_obj: f64,
    stderr_obj: f64,
    stdin_obj: f64,
    extra_pipes: Vec<(usize, f64, std::fs::File)>,
}

/// A failed launch's error, with the pipe parent ends it made (unix: Node
/// wraps them in sockets anyway).
#[cfg(unix)]
type ForkFailure = (std::io::Error, Vec<(usize, std::os::fd::OwnedFd)>);
#[cfg(not(unix))]
type ForkFailure = (std::io::Error, ());

/// The options of the fork.
struct ForkOptions {
    advanced: bool,
    timeout: Option<Duration>,
    kill_signal: i32,
    abort_signal: Option<f64>,
    opts_val: f64,
}

/// Wire up the platform IPC transport, launch the child, and register it with
/// the reactor.
#[cfg(unix)]
fn fork_launch(
    cp: f64,
    parents: Vec<(usize, std::os::fd::OwnedFd)>,
    mut command: Command,
    ForkOptions {
        advanced,
        timeout,
        kill_signal,
        abort_signal,
        opts_val,
    }: ForkOptions,
    ipc_fd: usize,
    stdio_kinds: &[CpStdio],
) -> Result<(), ForkFailure> {
    use std::os::unix::io::AsRawFd;
    use std::os::unix::net::UnixStream;
    use std::os::unix::process::CommandExt;

    let (parent_sock, child_sock) = match UnixStream::pair() {
        Ok(p) => p,
        Err(error) => return Err((error, parents)),
    };

    // The child inherits `child_sock` across fork; dup it onto the IPC fd (which
    // `dup2` leaves without CLOEXEC, so it survives exec) and advertise it via
    // NODE_CHANNEL_FD — the convention a Node child reads to enable
    // `process.send` / `process.on('message')`.
    let child_fd = child_sock.as_raw_fd();
    unsafe {
        command.pre_exec(move || {
            if libc::dup2(child_fd, ipc_fd as i32) < 0 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }

    match super::default_signals::spawn(&mut command) {
        Ok(child) => {
            // The child now holds fd 3; the parent keeps `parent_sock`.
            drop(child_sock);
            // The channel, the sockets and the registration allocate (an
            // async-hooks `init` is user code): the ChildProcess, the signal and
            // the options are rooted across them and read back at each use.
            let scope = crate::gc::RuntimeHandleScope::new();
            let cp = scope.root_nanbox_f64(cp);
            let abort_signal = abort_signal.map(|signal| scope.root_nanbox_f64(signal));
            let opts = scope.root_nanbox_f64(opts_val);
            cp_set_field(cp.get_nanbox_f64(), b"connected", TAG_TRUE_F64);
            let channel = cp_build_object(
                &[
                    ("ref", crate::fn_info!(cp_method_this0, 0; with_declared(0))),
                    (
                        "unref",
                        crate::fn_info!(cp_method_this0, 0; with_declared(0)),
                    ),
                ],
                CP_SHAPE_ID + 0x40,
            );
            cp_set_field(
                cp.get_nanbox_f64(),
                b"channel",
                cp_box_ptr(channel as *const u8),
            );
            let sockets =
                reactor::cp_attach_pipe_sockets(&scope, cp.get_nanbox_f64(), stdio_kinds, parents);
            let handle = reactor::cp_register_live_child(
                reactor::ChildObjects {
                    cp: cp.get_nanbox_f64(),
                    stdout_obj: sockets.slot(1),
                    stderr_obj: sockets.slot(2),
                    stdin_obj: sockets.slot(0),
                },
                sockets.readable.len() as u32,
                child,
                Some(parent_sock),
                advanced,
                reactor::KillAfter {
                    timeout,
                    kill_signal,
                },
            );
            reactor::cp_watch_pipe_closes(handle, &sockets);
            reactor::cp_install_abort_signal(
                handle,
                abort_signal.as_ref().map(|signal| signal.get_nanbox_f64()),
                opts.get_nanbox_f64(),
            );
            Ok(())
        }
        Err(error) => Err((error, parents)),
    }
}

#[cfg(windows)]
fn fork_launch(
    cp: f64,
    stdio: ForkStdio,
    command: Command,
    ForkOptions {
        advanced,
        timeout,
        kill_signal,
        abort_signal,
        opts_val,
    }: ForkOptions,
    ipc_fd: usize,
    stdio_kinds: &[CpStdio],
) -> Result<(), ForkFailure> {
    let ForkStdio {
        stdout_obj,
        stderr_obj,
        stdin_obj,
        extra_pipes,
    } = stdio;
    let clear_environment = cp_object_ptr(cp_get_field(opts_val, b"env")).is_some()
        || crate::process::private_environment_snapshot().is_some();
    let detached = cp_get_field(opts_val, b"detached").to_bits() == TAG_TRUE_F64.to_bits();
    match super::windows_fork::spawn(
        &command,
        stdio_kinds,
        Some(ipc_fd),
        super::options::cp_read_argv0(opts_val).as_deref(),
        clear_environment,
        detached,
    ) {
        Ok((child, parent_pipe)) => {
            cp_set_field(cp, b"connected", TAG_TRUE_F64);
            let channel = cp_build_object(
                &[
                    ("ref", crate::fn_info!(cp_method_this0, 0; with_declared(0))),
                    (
                        "unref",
                        crate::fn_info!(cp_method_this0, 0; with_declared(0)),
                    ),
                ],
                CP_SHAPE_ID + 0x40,
            );
            cp_set_field(cp, b"channel", cp_box_ptr(channel as *const u8));
            let handle = reactor::cp_register_windows_live_child(
                reactor::ChildObjects {
                    cp,
                    stdout_obj,
                    stderr_obj,
                    stdin_obj,
                },
                extra_pipes,
                child,
                parent_pipe.expect("fork requested an IPC pipe"),
                advanced,
                reactor::KillAfter {
                    timeout,
                    kill_signal,
                },
            );
            reactor::cp_install_abort_signal(handle, abort_signal, opts_val);
            Ok(())
        }
        Err(error) => Err((error, ())),
    }
}

#[cfg(not(any(unix, windows)))]
fn fork_launch(
    cp: f64,
    stdio: ForkStdio,
    mut command: Command,
    ForkOptions {
        advanced: _advanced,
        timeout,
        kill_signal,
        abort_signal,
        opts_val,
    }: ForkOptions,
    _ipc_fd: usize,
    _stdio_kinds: &[CpStdio],
) -> Result<(), ForkFailure> {
    let ForkStdio {
        stdout_obj,
        stderr_obj,
        stdin_obj,
        extra_pipes,
    } = stdio;
    match command.spawn() {
        Ok(child) => {
            let handle = reactor::cp_register_live_child(
                reactor::ChildObjects {
                    cp,
                    stdout_obj,
                    stderr_obj,
                    stdin_obj,
                },
                extra_pipes,
                0,
                child,
                None,
                false,
                reactor::KillAfter {
                    timeout,
                    kill_signal,
                },
            );
            reactor::cp_install_abort_signal(handle, abort_signal, opts_val);
            Ok(())
        }
        Err(error) => Err((error, ())),
    }
}
