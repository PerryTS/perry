//! Built-in functions and objects.
//!
//! Provides runtime implementations of JavaScript built-ins like console.log,
//! `util.format`, `parseInt`, `Number(...)` coercion, etc., split into topical submodules.
//!
//! Re-exports below preserve the historical `crate::builtins::js_*` import
//! paths used by sibling runtime modules (`gc`, `object`, `promise`,
//! `proxy`, `value`, …) and by the rest of the crate's externally-visible
//! `#[unsafe(no_mangle)] pub extern "C"` FFI surface consumed by perry-emitted LLVM.

// On harmonyos, the .so is loaded by ArkTS and stdout/stderr have no
// terminal — every `println!("foo")` from inside Perry's runtime
// disappears into the void. Override `println!` to route through hilog
// (libhilog_ndk.z.so::OH_LOG_Print) instead, so `console.log("hi")`
// surfaces in DevEco/hdc the same way ArkTS's console.log does. The
// shadowing is module-scoped (only this builtins tree) so other runtime
// modules keep their normal stdout-bound println! semantics — only the
// user-facing console.* family routes to hilog.
#[cfg(feature = "ohos-napi")]
macro_rules! println {
    () => {
        $crate::arkts_callbacks::ohos_stdout_println("")
    };
    ($($arg:tt)*) => {
        $crate::arkts_callbacks::ohos_stdout_println(&format!($($arg)*))
    };
}

// #9402: with SIGPIPE ignored, a truncated consumer no longer KILLS the
// writer — the failing `write(2)` returns `EPIPE` instead. `std`'s `println!`
// turns that error into a panic ("failed printing to stdout"), and Perry
// builds with `panic = "abort"`, so `prog | head -2` would have traded exit
// 141 for exit 134. Node's console is specified never to throw: it writes
// through a stream whose errors it ignores, and `node -e 'for(;;)
// console.log(1)' | head -2` exits 0. Shadow the print macros for the
// user-facing `console.*` family with writers that drop the error, which is
// exactly that contract. Diagnostics elsewhere in the runtime keep `std`'s
// macros.
#[cfg(not(feature = "ohos-napi"))]
pub(crate) fn console_write_line(args: std::fmt::Arguments<'_>) {
    use std::io::Write;
    if crate::os::write_through_stream_override(1, || format!("{args}\n")) {
        return;
    }
    let stdout = crate::agent_state::stdio::stdout();
    let mut handle = stdout.lock();
    let _ = handle.write_fmt(args);
    let _ = handle.write_all(b"\n");
}

#[cfg(not(feature = "ohos-napi"))]
pub(crate) fn console_write_fragment(args: std::fmt::Arguments<'_>) {
    use std::io::Write;
    if crate::os::write_through_stream_override(1, || std::fmt::format(args)) {
        return;
    }
    let stdout = crate::agent_state::stdio::stdout();
    let mut handle = stdout.lock();
    let _ = handle.write_fmt(args);
}

#[cfg(not(feature = "ohos-napi"))]
pub(crate) fn console_write_err_line(args: std::fmt::Arguments<'_>) {
    use std::io::Write;
    if crate::os::write_through_stream_override(2, || format!("{args}\n")) {
        return;
    }
    let stderr = crate::agent_state::stdio::stderr();
    let mut handle = stderr.lock();
    let _ = handle.write_fmt(args);
    let _ = handle.write_all(b"\n");
}

#[cfg(not(feature = "ohos-napi"))]
macro_rules! println {
    () => {
        $crate::builtins::console_write_line(format_args!(""))
    };
    ($($arg:tt)*) => {
        $crate::builtins::console_write_line(format_args!($($arg)*))
    };
}

#[cfg(not(feature = "ohos-napi"))]
macro_rules! print {
    ($($arg:tt)*) => {
        $crate::builtins::console_write_fragment(format_args!($($arg)*))
    };
}

#[cfg(not(feature = "ohos-napi"))]
macro_rules! eprintln {
    () => {
        $crate::builtins::console_write_err_line(format_args!(""))
    };
    ($($arg:tt)*) => {
        $crate::builtins::console_write_err_line(format_args!($($arg)*))
    };
}

// `macro_rules!` textual scope already reaches the topical submodules declared
// below, so every `console.*` printer in this tree picks up the shadows above.
// The harmonyos build additionally re-exports `println` because its submodules
// name it explicitly (`use super::println;`).
#[cfg(feature = "ohos-napi")]
pub(crate) use println;

pub(crate) use crate::JSValue;
pub(crate) use crate::string::{StringHeader, js_string_from_bytes, js_string_from_wtf8_bytes};

// `pub(crate)` so `gc::mod` can register `scan_typeof_string_roots_mut`
// (#7211): the interned `typeof` strings are GC roots and the scanner has to
// be nameable from the registration list.
pub(crate) mod arithmetic;
pub(crate) mod console;
// #9188: the function-name / function-source sidecar registries, split out
// of `formatting` when the copying and borrowing entry points were separated.
mod fn_metadata;
pub(crate) mod fn_metadata_owner;
mod retained_source;
pub(crate) use fn_metadata_owner::function_registries_census;
mod deep_equal;
pub use deep_equal::js_util_is_deep_strict_equal;
pub(crate) use deep_equal::{Mode as DeepEqualMode, deep_equal};
mod formatting;
mod function_definition;
pub(crate) use formatting::custom_inspect_params;
#[cfg(target_family = "wasm")]
pub(crate) use formatting::{begin_default_lengths, stylize_text};
pub(crate) use formatting::{
    format_primitive_json, inspect_table_cell, install_json_format, retire_inspect_runs,
    retire_inspect_settings, rooted_array, scan_inspect_runs_mut,
};
pub use function_definition::{PerryFunctionDefinitionV1, perry_function_definition_copy_v2};
mod globals;
pub(crate) mod numbers;
mod table;

// Explicit named re-exports (NOT globs — globs don't propagate transitively
// through `pub use` chains, and external callers reach in via the historical
// `crate::builtins::js_*` path).

pub use arithmetic::{
    js_add, js_div, js_eq, js_ge, js_gt, js_le, js_loose_eq, js_lt, js_mod, js_rel_ge, js_rel_gt,
    js_rel_le, js_rel_lt, js_value_typeof,
};

pub use console::{
    js_console_assert, js_console_assert_spread, js_console_clear, js_console_context,
    js_console_count, js_console_count_reset, js_console_count_reset_value, js_console_count_value,
    js_console_create_task, js_console_debug_spread, js_console_dir_with_options,
    js_console_dirxml_spread, js_console_error_dynamic, js_console_error_i32,
    js_console_error_number, js_console_error_spread, js_console_group, js_console_group_begin,
    js_console_group_end, js_console_info_spread, js_console_log, js_console_log_as_closure,
    js_console_log_dynamic, js_console_log_i32, js_console_log_i64, js_console_log_number,
    js_console_log_spread, js_console_method_by_value, js_console_new, js_console_new2,
    js_console_noop, js_console_time, js_console_time_end, js_console_time_end_value,
    js_console_time_log, js_console_time_log_spread, js_console_time_log_value,
    js_console_time_value, js_console_trace, js_console_trace_spread, js_console_warn_dynamic,
    js_console_warn_i32, js_console_warn_number, js_console_warn_spread, perry_debug_trace_init,
    perry_debug_trace_init_done, scan_console_log_singleton_roots,
    scan_console_log_singleton_roots_mut,
};

#[cfg(test)]
pub(crate) use console::test_seed_console_instance;
pub(crate) use console::{
    CONSOLE_INSTANCE_CLASS_ID, is_console_instance_method_name, is_console_instance_value,
    try_console_instance_method_dispatch,
};

pub(crate) use fn_metadata::{
    function_has_registered_name, function_name_for_closure, function_name_image,
    function_name_is_empty, function_name_matches_closure, function_source_for_closure_info,
    registered_name_for_closure,
};
#[cfg(any(
    target_vendor = "apple",
    all(target_os = "linux", target_arch = "aarch64")
))]
pub(crate) use fn_metadata_owner::NamedCode;
pub(crate) use fn_metadata_owner::{BundleFunctionNames, with_bundle_function_names};

pub(crate) use fn_metadata::{
    function_is_non_strict_ordinary_for_info, register_function_name,
    register_function_name_if_absent,
};
pub use fn_metadata::{function_source_for_func_ptr, function_source_for_info_or_native};
pub use fn_metadata_owner::js_register_function_metadata;

pub use formatting::{
    INSPECT_FETCH_OBJECT, INSPECT_WEB_STREAM, NativeInspect, NativeInspectFields,
    install_key_printer, js_array_print, js_boxed_bigint_new, js_boxed_boolean_new,
    js_boxed_number_new, js_boxed_string_new, js_boxed_symbol_new, js_util_format,
    js_util_format_with_options, js_util_inspect, js_util_strip_vt_control_characters,
};

#[cfg(test)]
pub(crate) use formatting::test_boxed_primitive_allocation_count;
pub(crate) use formatting::{
    Getters, INT_EXACT_FASTPATH_LIMIT, InspectSettings, InspectSettingsGuard, Sorted,
    boxed_primitive_json_value, boxed_primitive_payload, boxed_primitive_to_string_tag,
    boxed_string_wrapper_utf16_len, format_finite_number_js, format_jsvalue, format_view,
    is_array_hole, is_json_boxed_primitive, is_key, is_negative_zero, jsvalue_string_content,
    key_as_text,
};
#[cfg(feature = "native-host-objects")]
pub(crate) use formatting::{native_boolean_object, native_number_object, native_string_object};

pub use globals::{
    js_decode_uri, js_decode_uri_component, js_drain_queued_microtasks, js_encode_uri,
    js_encode_uri_component, js_escape, js_queue_microtask, js_queue_next_tick,
    js_queue_next_tick_args, js_structured_clone, js_text_decoder_decode, js_text_encoder_encode,
    js_unescape, restore_queued_microtask_contexts, scan_queued_microtask_roots,
    scan_queued_microtask_roots_mut,
};

#[cfg(perry_gc_instruments)]
#[cfg(all(
    perry_gc_instruments,
    any(test, all(target_os = "linux", target_arch = "x86_64"))
))]
pub(crate) use globals::snap_pending_ticks;
#[cfg(all(test, perry_gc_instruments))]
pub(crate) use globals::test_push_tick;
pub(crate) use globals::{
    discard_cancelled_microtasks, drain_queued_microtasks_count, queue_host_job_tick,
    queued_microtasks_pending,
};

/// #6943: inertness predicate for the `js_string_coerce`-as-property-key
/// rooting family. Crate-internal — callers use it to skip a
/// `RuntimeHandleScope` when the coercion provably cannot GC.
pub(crate) use numbers::string_coerce_is_inert;

pub use numbers::{
    js_is_finite, js_is_nan, js_number_coerce, js_number_from_value, js_number_is_finite,
    js_number_is_integer, js_number_is_nan, js_number_is_safe_integer, js_parse_float,
    js_parse_int, js_parse_int_value, js_string_coerce, js_string_coerce_box,
    js_template_string_coerce, js_template_string_coerce_box, js_to_integer_or_infinity,
    reject_symbol_to_string,
};

pub use table::{js_console_table, js_console_table_with_properties};

#[cfg(test)]
pub(crate) use console::{test_console_log_singleton, test_set_console_log_singleton};

#[cfg(test)]
pub(crate) use globals::{
    test_clear_queued_jobs, test_seed_queued_job_owner, test_seed_queued_microtask,
    test_seed_queued_microtask_previous_context,
};

pub(crate) use globals::{clone_with_transfers, js_structured_clone_with_options};

mod number_locale;
pub use number_locale::js_number_to_locale_string;

#[cfg(test)]
pub(crate) use fn_metadata_owner::{test_bundle_names, test_publish_bundle_name};

pub(crate) use fn_metadata::function_name_image_bytes;
#[cfg(test)]
pub(crate) use fn_metadata::registered_name_string as test_registered_name;
