use super::*;

pub use types::{
    ComposeHandle, ComposeSpec, ContainerError, ContainerHandle, ContainerInfo, ContainerLogs,
    ContainerSpec, ImageInfo, ListOrDict,
};

pub use backend::{ContainerBackend, detect_backend};
use perry_runtime::{Promise, StringHeader, js_promise_new_cross_thread};
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::OnceLock;

// ============ Container Lifecycle ============

/// Materialise a `ContainerHandle` as the `{ id, name? }` object
/// `types/perry/container/index.d.ts` documents for `run()` / `create()`.
/// Runs on the main thread (the deferred-resolution converter).
///
/// Until #11211 these resolved with a POINTER-tagged id into a registry
/// nothing ever read, so a program could not recover the container id it
/// needs for `start` / `stop` / `remove` / `logs` / `exec`.
fn container_handle_to_js(handle: ContainerHandle) -> u64 {
    let mut obj = serde_json::Map::new();
    obj.insert("id".into(), serde_json::Value::String(handle.id));
    if let Some(name) = handle.name {
        obj.insert("name".into(), serde_json::Value::String(name));
    }
    let json = serde_json::Value::Object(obj).to_string();
    unsafe {
        let scope = perry_runtime::gc::RuntimeHandleScope::new();
        let source = string_to_js(&json);
        let _kept = scope.root_string_ptr(source);
        perry_runtime::json::js_json_parse_or_null(source).bits()
    }
}

/// Run a container from the given spec
/// FFI: js_container_run(spec_json: *const StringHeader) -> *mut Promise
#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_container_run(spec_ptr: *const StringHeader) -> *mut Promise {
    let promise = js_promise_new_cross_thread();

    let mut spec = match types::parse_container_spec(spec_ptr) {
        Ok(s) => s,
        Err(e) => {
            crate::container::executor::spawn_for_promise(promise as *mut u8, async move {
                Err::<u64, String>(e)
            });
            return promise;
        }
    };

    crate::container::executor::spawn_for_promise_deferred(
        promise as *mut u8,
        async move {
            spec.image = verification::checked_image(&spec.image)
                .await
                .map_err(|e| e.to_string())?;
            let backend = get_global_backend()
                .await
                .map(Arc::clone)
                .map_err(|e| e.to_string())?;
            // Route through the security-aware path when the spec carries
            // fields (`seccomp`, `no_new_privileges`) that only exist on
            // the protocol's `security_args`. Pre-fix `run()` always
            // called `backend.run()`, so those knobs were unreachable via
            // the public API — serde dropped them from the JSON and the
            // documented hardening silently never reached the runtime.
            let result = if spec.has_security_opts() {
                let profile = spec.security_profile();
                backend.run_with_security(&spec, &profile).await
            } else {
                backend.run(&spec).await
            };
            result.map_err(|e| e.to_string())
        },
        container_handle_to_js,
    );

    promise
}

/// Create a container from the given spec without starting it
/// FFI: js_container_create(spec_json: *const StringHeader) -> *mut Promise
#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_container_create(spec_ptr: *const StringHeader) -> *mut Promise {
    let promise = js_promise_new_cross_thread();

    let mut spec = match types::parse_container_spec(spec_ptr) {
        Ok(s) => s,
        Err(e) => {
            crate::container::executor::spawn_for_promise(promise as *mut u8, async move {
                Err::<u64, String>(e)
            });
            return promise;
        }
    };

    crate::container::executor::spawn_for_promise_deferred(
        promise as *mut u8,
        async move {
            spec.image = verification::checked_image(&spec.image)
                .await
                .map_err(|e| e.to_string())?;
            let backend = get_global_backend()
                .await
                .map(Arc::clone)
                .map_err(|e| e.to_string())?;
            // Same security routing as `run()` above — `create()` must not
            // silently drop `seccomp` / `no_new_privileges` either.
            let result = if spec.has_security_opts() {
                let profile = spec.security_profile();
                backend.create_with_security(&spec, &profile).await
            } else {
                backend.create(&spec).await
            };
            result.map_err(|e| e.to_string())
        },
        container_handle_to_js,
    );

    promise
}

/// Start a previously created container
/// FFI: js_container_start(id: *const StringHeader) -> *mut Promise
#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_container_start(id_ptr: *const StringHeader) -> *mut Promise {
    let promise = js_promise_new_cross_thread();

    let id = match string_from_header(id_ptr) {
        Some(s) => s,
        None => {
            crate::container::executor::spawn_for_promise(promise as *mut u8, async move {
                Err::<u64, String>("Invalid container ID".to_string())
            });
            return promise;
        }
    };

    crate::container::executor::spawn_for_promise(promise as *mut u8, async move {
        let backend = match get_global_backend().await {
            Ok(b) => Arc::clone(b),
            Err(e) => return Err::<u64, String>(e.to_string()),
        };
        verification::check_container(backend.as_ref(), &id)
            .await
            .map_err(|e| e.to_string())?;
        match backend.start(&id).await {
            Ok(()) => Ok(PROMISE_VOID_BITS),
            Err(e) => Err::<u64, String>(e.to_string()),
        }
    });

    promise
}

/// Stop a running container
/// FFI: js_container_stop(id: *const StringHeader, timeout: i32) -> *mut Promise
#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_container_stop(
    id_ptr: *const StringHeader,
    timeout: i32,
) -> *mut Promise {
    let promise = js_promise_new_cross_thread();

    let id = match string_from_header(id_ptr) {
        Some(s) => s,
        None => {
            crate::container::executor::spawn_for_promise(promise as *mut u8, async move {
                Err::<u64, String>("Invalid container ID".to_string())
            });
            return promise;
        }
    };

    crate::container::executor::spawn_for_promise(promise as *mut u8, async move {
        let timeout_opt = if timeout < 0 {
            None
        } else {
            Some(timeout as u32)
        };
        let backend = match get_global_backend().await {
            Ok(b) => Arc::clone(b),
            Err(e) => return Err::<u64, String>(e.to_string()),
        };
        match backend.stop(&id, timeout_opt).await {
            Ok(()) => Ok(PROMISE_VOID_BITS),
            Err(e) => Err::<u64, String>(e.to_string()),
        }
    });

    promise
}

/// Remove a container
/// FFI: js_container_remove(id: *const StringHeader, force: i32) -> *mut Promise
#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_container_remove(
    id_ptr: *const StringHeader,
    force: i32,
) -> *mut Promise {
    let promise = js_promise_new_cross_thread();

    let id = match string_from_header(id_ptr) {
        Some(s) => s,
        None => {
            crate::container::executor::spawn_for_promise(promise as *mut u8, async move {
                Err::<u64, String>("Invalid container ID".to_string())
            });
            return promise;
        }
    };

    crate::container::executor::spawn_for_promise(promise as *mut u8, async move {
        let backend = match get_global_backend().await {
            Ok(b) => Arc::clone(b),
            Err(e) => return Err::<u64, String>(e.to_string()),
        };
        match backend.remove(&id, force != 0).await {
            Ok(()) => Ok(PROMISE_VOID_BITS),
            Err(e) => Err::<u64, String>(e.to_string()),
        }
    });

    promise
}

// ============ Cleanup helpers (no ComposeHandle required) ============
//
// `down_by_project` / `down_all` / `remove_if_exists` cover the
// "I crashed without calling down()" / "I want to clean up between
// dev iterations" / "I don't have the ComposeHandle anymore" use
// cases. They drive the same `ContainerBackend` trait every other
// FFI uses, scoped by Perry's `perry.compose.project` label so they
// only ever touch resources the user's program created.

/// Tear down every container labelled with `perry.compose.project = <project>`.
/// Resolves with a JSON-encoded `CleanupReport` string:
///
/// ```text
/// {"containers_removed":2,"networks_removed":0,"volumes_removed":0,"errors":[]}
/// ```
///
/// FFI: `js_container_downByProject(project: *const StringHeader, opts_json: *const StringHeader) -> *mut Promise`
#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_container_downByProject(
    project_ptr: *const StringHeader,
    opts_ptr: *const StringHeader,
) -> *mut Promise {
    let promise = js_promise_new_cross_thread();
    let project = match string_from_header(project_ptr) {
        Some(s) if !s.is_empty() => s,
        _ => {
            crate::container::executor::spawn_for_promise(promise as *mut u8, async move {
                Err::<u64, String>("project name required".to_string())
            });
            return promise;
        }
    };
    let opts_json = string_from_header(opts_ptr);

    crate::container::executor::spawn_for_promise_deferred(
        promise as *mut u8,
        async move {
            use perry_container_compose::compose::{CleanupOptions, down_by_project};
            let opts = parse_cleanup_options(&opts_json);
            let backend = get_global_backend().await.map_err(|e| e.to_string())?;
            let report = down_by_project(backend.as_ref(), &project, &opts).await;
            serde_json::to_string(&report).map_err(|e| e.to_string())
        },
        |json| {
            let str_ptr = perry_runtime::js_string_from_bytes(json.as_ptr(), json.len() as u32);
            perry_runtime::JSValue::string_ptr(str_ptr).bits()
        },
    );

    promise
}

/// Tear down every Perry-managed container on this host. Equivalent to
/// `downByProject` for every project at once. Returns the same JSON-
/// encoded `CleanupReport` summary.
///
/// **Use sparingly** — this stops every stack the user has ever brought
/// up via `perry/compose`, regardless of which terminal session it's
/// running in.
///
/// FFI: `js_container_downAll(opts_json: *const StringHeader) -> *mut Promise`
#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_container_downAll(
    opts_ptr: *const StringHeader,
) -> *mut Promise {
    let promise = js_promise_new_cross_thread();
    let opts_json = string_from_header(opts_ptr);

    crate::container::executor::spawn_for_promise_deferred(
        promise as *mut u8,
        async move {
            use perry_container_compose::compose::{CleanupOptions, down_all};
            let opts = parse_cleanup_options(&opts_json);
            let backend = get_global_backend().await.map_err(|e| e.to_string())?;
            let report = down_all(backend.as_ref(), &opts).await;
            serde_json::to_string(&report).map_err(|e| e.to_string())
        },
        |json| {
            let str_ptr = perry_runtime::js_string_from_bytes(json.as_ptr(), json.len() as u32);
            perry_runtime::JSValue::string_ptr(str_ptr).bits()
        },
    );

    promise
}

/// Idempotent container removal: stop + force-remove if the container
/// exists; treat NotFound as success. Resolves with `"true"` if the
/// container was found and removed, `"false"` if it didn't exist.
///
/// FFI: `js_container_removeIfExists(id: *const StringHeader, force: i32) -> *mut Promise`
#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_container_removeIfExists(
    id_ptr: *const StringHeader,
    force: i32,
) -> *mut Promise {
    let promise = js_promise_new_cross_thread();
    let id = match string_from_header(id_ptr) {
        Some(s) if !s.is_empty() => s,
        _ => {
            crate::container::executor::spawn_for_promise(promise as *mut u8, async move {
                Err::<u64, String>("container ID required".to_string())
            });
            return promise;
        }
    };

    crate::container::executor::spawn_for_promise_deferred(
        promise as *mut u8,
        async move {
            use perry_container_compose::compose::remove_if_exists;
            let backend = get_global_backend().await.map_err(|e| e.to_string())?;
            let removed = remove_if_exists(backend.as_ref(), &id, force != 0)
                .await
                .map_err(|e| e.to_string())?;
            Ok(if removed {
                "true".to_string()
            } else {
                "false".to_string()
            })
        },
        |s| {
            let str_ptr = perry_runtime::js_string_from_bytes(s.as_ptr(), s.len() as u32);
            perry_runtime::JSValue::string_ptr(str_ptr).bits()
        },
    );

    promise
}

/// Parse the JSON-encoded `{ volumes?: bool, networks?: bool }`
/// options object into a `CleanupOptions`. Missing/invalid → defaults.
pub(crate) fn parse_cleanup_options(
    json: &Option<String>,
) -> perry_container_compose::compose::CleanupOptions {
    use perry_container_compose::compose::CleanupOptions;
    let s = match json.as_deref() {
        Some(s) if !s.is_empty() && s != "undefined" && s != "null" => s,
        _ => return CleanupOptions::default_for_project(),
    };
    let v: serde_json::Value = match serde_json::from_str(s) {
        Ok(v) => v,
        Err(_) => return CleanupOptions::default_for_project(),
    };
    CleanupOptions {
        volumes: v.get("volumes").and_then(|x| x.as_bool()).unwrap_or(false),
        networks: v.get("networks").and_then(|x| x.as_bool()).unwrap_or(true),
    }
}

/// List containers
/// FFI: `js_container_list(all: i32) -> *mut Promise<JSON string>`
///
/// Resolves with a JSON-encoded `ContainerInfo[]` string. User code does
/// `JSON.parse(await list(true))` to recover the array.
#[unsafe(no_mangle)]
pub extern "C" fn js_container_list(all: i32) -> *mut Promise {
    unsafe {
        let promise = js_promise_new_cross_thread();

        crate::container::executor::spawn_for_promise_deferred(
            promise as *mut u8,
            async move {
                let backend = get_global_backend().await.map_err(|e| e.to_string())?;
                let containers = backend.list(all != 0).await.map_err(|e| e.to_string())?;
                serde_json::to_string(&containers).map_err(|e| e.to_string())
            },
            |json| {
                let str_ptr = perry_runtime::js_string_from_bytes(json.as_ptr(), json.len() as u32);
                perry_runtime::JSValue::string_ptr(str_ptr).bits()
            },
        );

        promise
    }
}

/// Inspect a container
/// FFI: js_container_inspect(id: *const StringHeader) -> *mut Promise
#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_container_inspect(id_ptr: *const StringHeader) -> *mut Promise {
    let promise = js_promise_new_cross_thread();

    let id = match string_from_header(id_ptr) {
        Some(s) => s,
        None => {
            crate::container::executor::spawn_for_promise(promise as *mut u8, async move {
                Err::<u64, String>("Invalid container ID".to_string())
            });
            return promise;
        }
    };

    // Resolves with a JSON-encoded `ContainerInfo` string.
    crate::container::executor::spawn_for_promise_deferred(
        promise as *mut u8,
        async move {
            let backend = get_global_backend().await.map_err(|e| e.to_string())?;
            let info = backend.inspect(&id).await.map_err(|e| e.to_string())?;
            serde_json::to_string(&info).map_err(|e| e.to_string())
        },
        |json| {
            let str_ptr = perry_runtime::js_string_from_bytes(json.as_ptr(), json.len() as u32);
            perry_runtime::JSValue::string_ptr(str_ptr).bits()
        },
    );

    promise
}
