//! The `@tool` dispatch table (`perry/tools`). A module registers its tools
//! while it initializes, right after the class that declares them;
//! `dispatch` (TypeScript) and `perry_intent_dispatch` (C, for App Intents
//! and MCP hosts) call one by id with a JSON object of named arguments.

use std::ffi::{CStr, CString, c_char};
use std::sync::Mutex;

use crate::value::{TAG_TRUE, TAG_UNDEFINED};

struct Tool {
    id: String,
    /// The class value: the receiver of a static tool, else the constructor.
    class: f64,
    method: String,
    params: Vec<String>,
    is_static: bool,
    /// The `tools/list` entry, absent when MCP cannot name the tool.
    #[cfg(unix)]
    mcp: Option<serde_json::Value>,
}

per_test_global! {
    static TOOLS: Mutex<Vec<Tool>> = Mutex::new(Vec::new());
}

fn release_tools_in_freed_ranges(freed: &crate::arena::thread_exit::FreedRanges) {
    TOOLS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .retain(|tool| !freed.holds_value(tool.class));
}

/// The table is a Rust-owned container of class values.
pub fn scan_tool_roots_mut(visitor: &mut crate::gc::RuntimeRootVisitor<'_>) {
    let mut tools = crate::gc::lock_gc_root_registry(&TOOLS);
    for tool in tools.iter_mut() {
        visitor.visit_nanbox_f64_slot(&mut tool.class);
    }
}

fn text(value: f64) -> String {
    crate::object::property_ops::common::value_display_string(value)
}

fn js_string(s: &str) -> f64 {
    crate::value::js_nanbox_string(
        crate::string::js_string_from_bytes(s.as_ptr(), s.len() as u32) as i64,
    )
}

fn error_value(message: &str) -> f64 {
    let message = crate::string::js_string_from_bytes(message.as_ptr(), message.len() as u32);
    crate::value::js_nanbox_pointer(crate::error::js_error_new_with_message(message) as i64)
}

/// Registers tool `id`: `params` names the method's parameters, comma-separated,
/// and `mcp` is its `tools/list` entry as JSON, or empty.
#[unsafe(no_mangle)]
pub extern "C" fn js_perry_tool_register(
    id: f64,
    class: f64,
    method: f64,
    params: f64,
    is_static: f64,
    mcp: f64,
) -> f64 {
    static REGISTER: std::sync::Once = std::sync::Once::new();
    REGISTER.call_once(|| {
        crate::arena::thread_exit::register_thread_exit_range_hook(release_tools_in_freed_ranges);
    });
    #[cfg(not(unix))]
    let _ = mcp;
    let params = text(params);
    let tool = Tool {
        id: text(id),
        class,
        method: text(method),
        params: params
            .split(',')
            .filter(|p| !p.is_empty())
            .map(String::from)
            .collect(),
        is_static: is_static.to_bits() == TAG_TRUE,
        #[cfg(unix)]
        mcp: serde_json::from_str(&text(mcp)).ok(),
    };
    let mut tools = crate::gc::lock_gc_root_registry(&TOOLS);
    tools.retain(|t| t.id != tool.id);
    tools.push(tool);
    f64::from_bits(TAG_UNDEFINED)
}

/// Calls tool `id` with the JSON object `args`. The result is the method's
/// return value (a promise for an async method); `Err` carries the thrown value.
fn call(id: &str, args: &str) -> Result<f64, f64> {
    let found = {
        let tools = crate::gc::lock_gc_root_registry(&TOOLS);
        tools
            .iter()
            .find(|t| t.id == id)
            .map(|t| (t.class, t.method.clone(), t.params.clone(), t.is_static))
    };
    let Some((class, method, params, is_static)) = found else {
        return Err(error_value(&format!("unknown tool `{id}`")));
    };
    if !args.trim_start().starts_with('{') {
        return Err(error_value("tool arguments must be a JSON object"));
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let class = scope.root_nanbox_f64(class);
    let json = crate::string::js_string_from_bytes(args.as_ptr(), args.len() as u32);
    let parsed = crate::exception::js_call_catching(|| {
        f64::from_bits(unsafe { crate::json::js_json_parse(json) }.bits())
    })?;
    let parsed = scope.root_nanbox_f64(parsed);
    let get = |object: f64, key: &str| {
        let key = js_string(key);
        crate::exception::js_call_catching(|| {
            crate::object::property_ops::reflect::js_reflect_get(object, key, object)
        })
    };
    let mut argv = crate::gc::RootedSlice::with_capacity(params.len());
    for param in &params {
        let own =
            crate::object::object_ops::js_object_has_own(parsed.get_nanbox_f64(), js_string(param));
        // Inherited names (`toString`, `__proto__`) are no arguments.
        let value = if own.to_bits() == TAG_TRUE {
            get(parsed.get_nanbox_f64(), param)?
        } else {
            f64::from_bits(TAG_UNDEFINED)
        };
        argv.push(scope.root_nanbox_f64(value));
    }
    let receiver = if is_static {
        class.get_nanbox_f64()
    } else {
        let no_args = crate::object::property_ops::reflect_misc::array_from_args(&[]);
        crate::exception::js_call_catching(|| {
            crate::object::property_ops::reflect_misc::js_reflect_construct(
                class.get_nanbox_f64(),
                no_args,
                f64::from_bits(TAG_UNDEFINED),
            )
        })?
    };
    let receiver = scope.root_nanbox_f64(receiver);
    let function = get(receiver.get_nanbox_f64(), &method)?;
    let function = scope.root_nanbox_f64(function);
    let argv: Vec<f64> = argv.iter().map(|a| a.get_nanbox_f64()).collect();
    let argv = crate::object::property_ops::reflect_misc::array_from_args(&argv);
    crate::exception::js_call_catching(|| {
        crate::object::property_ops::reflect_misc::js_reflect_apply(
            function.get_nanbox_f64(),
            receiver.get_nanbox_f64(),
            argv,
        )
    })
}

/// `dispatch(id, argsJson)` from `perry/tools`: a promise of the tool's result.
#[unsafe(no_mangle)]
pub extern "C" fn js_perry_tool_dispatch(id: f64, args: f64) -> f64 {
    let promise = match call(&text(id), &text(args)) {
        Ok(value) => crate::promise::js_promise_resolved(value),
        Err(thrown) => crate::promise::js_promise_rejected(thrown),
    };
    crate::value::js_nanbox_pointer(promise as i64)
}

unsafe extern "C" {
    fn js_run_stdlib_pump();
}

/// Runs the event loop until `promise` settles, as a top-level `await` does.
fn settle(promise: f64) -> Result<f64, f64> {
    let scope = crate::gc::RuntimeHandleScope::new();
    let promise = scope.root_nanbox_f64(promise);
    let state = || {
        crate::promise::js_promise_state(crate::value::js_nanbox_get_pointer(
            promise.get_nanbox_f64(),
        ) as *mut _)
    };
    while state() == 0 {
        crate::promise::microtasks::js_promise_run_microtasks_await_loop();
        unsafe { js_run_stdlib_pump() };
        crate::timer::js_await_loop_tick_timers();
        if state() != 0 {
            break;
        }
        if crate::event_pump::perry_has_work() == 0 {
            return Err(error_value("the tool's promise can never settle"));
        }
        crate::event_pump::js_wait_for_event();
    }
    let handle = crate::value::js_nanbox_get_pointer(promise.get_nanbox_f64()) as *mut _;
    if state() == 1 {
        Ok(crate::promise::js_promise_value(handle))
    } else {
        Err(crate::promise::js_promise_reason(handle))
    }
}

/// `{"result": <JSON>}` or `{"error": "<String(thrown)>"}` for tool `id`.
fn dispatch_json(id: &str, args: &str) -> String {
    let outcome = call(id, args).and_then(|value| {
        if crate::promise::js_value_is_promise(value) != 0 {
            settle(value)
        } else {
            Ok(value)
        }
    });
    let result = outcome.and_then(|value| {
        crate::exception::js_call_catching(|| {
            let json = unsafe { crate::json::js_json_stringify(value, 0) };
            if json.is_null() {
                f64::from_bits(TAG_UNDEFINED)
            } else {
                crate::value::js_nanbox_string(json as i64)
            }
        })
    });
    match result {
        Ok(json) if json.to_bits() == TAG_UNDEFINED => r#"{"result":null}"#.to_string(),
        Ok(json) => format!(r#"{{"result":{}}}"#, text(json)),
        Err(thrown) => serde_json::json!({ "error": text(thrown) }).to_string(),
    }
}

#[cfg(unix)]
fn mcp_entries() -> Vec<serde_json::Value> {
    let tools = crate::gc::lock_gc_root_registry(&TOOLS);
    tools.iter().filter_map(|t| t.mcp.clone()).collect()
}

#[cfg(unix)]
fn id_for_mcp_name(name: &str) -> Option<String> {
    let tools = crate::gc::lock_gc_root_registry(&TOOLS);
    tools
        .iter()
        .find(|t| t.mcp.as_ref().and_then(|m| m["name"].as_str()) == Some(name))
        .map(|t| t.id.clone())
}

/// C entry point for hosts (App Intents, MCP): calls tool `id` with the JSON
/// object `args` on the thread that runs the program, waits for an async
/// result, and returns `{"result": ...}` or `{"error": "..."}`. Free the
/// returned string with `perry_intent_free`.
///
/// # Safety
/// `id` and `args` must be valid NUL-terminated UTF-8 strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn perry_intent_dispatch(
    id: *const c_char,
    args: *const c_char,
) -> *mut c_char {
    let id = unsafe { CStr::from_ptr(id) }.to_string_lossy();
    let args = unsafe { CStr::from_ptr(args) }.to_string_lossy();
    let json = dispatch_json(&id, &args);
    CString::new(json).map_or(std::ptr::null_mut(), CString::into_raw)
}

/// Frees a string `perry_intent_dispatch` returned.
///
/// # Safety
/// `json` must come from `perry_intent_dispatch` and not be freed already.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn perry_intent_free(json: *mut c_char) {
    if !json.is_null() {
        drop(unsafe { CString::from_raw(json) });
    }
}

#[cfg(unix)]
#[path = "tools_mcp.rs"]
pub mod mcp;

/// The feature install of a program with `@tool` methods: runs at the end of
/// `js_gc_init`, before any module initializes.
#[unsafe(no_mangle)]
pub extern "C" fn js_runtime_install_mcp_server() {
    if !std::env::args_os().skip(1).any(|arg| arg == "--mcp-server") {
        return;
    }
    #[cfg(unix)]
    mcp::install();
    #[cfg(not(unix))]
    {
        eprintln!("--mcp-server is supported only on macOS and Linux");
        std::process::exit(2);
    }
}

#[cfg(test)]
#[path = "tools_tests.rs"]
mod tests;
