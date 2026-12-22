//! Shared dispatch tables for Perry's three codegen backends.
//!
//! The (TS-name → runtime-symbol) mapping lives here, so the JS and WASM
//! backends look up the table the LLVM backend uses for any method they do not
//! hand-code. A test checks that both emitters call that lookup; it does not
//! compare their hand-coded arms with the table.
//!
//! ## Tables exported
//!
//! - `PERRY_UI_TABLE` — receiver-less perry/ui calls (constructors +
//!   setters: `Text`, `Button`, `widgetSetBackgroundColor`, …).
//! - `PERRY_UI_INSTANCE_TABLE` — receiver-based perry/ui method calls
//!   (`window.show()`, `state.value()`, `canvas.fillRect(...)`).
//! - `PERRY_SYSTEM_TABLE` — perry/system calls (`isDarkMode`,
//!   `keychainSave`, `notificationSend`, …).
//! - `PERRY_I18N_TABLE` — perry/i18n format wrappers (`Currency`,
//!   `Percent`, `ShortDate`, …).
//!
//! All four tables share `MethodRow`. The args / return kinds matter
//! only to the LLVM backend (it needs them for ABI-correct call
//! emission); JS and WASM consume the (method → runtime) mapping via
//! [`ui_method_to_runtime`].
//!
//! ## Adding a new method
//!
//! Add one row to the appropriate table here. The LLVM backend picks it
//! up automatically; JS and WASM emit fall through to a
//! `ui_method_to_runtime` lookup before hitting their per-backend
//! extras, so a new row resolves on every target with no further edits.
//!
//! `NATIVE_MODULE_TABLE` (a different shape — has `module`,
//! `has_receiver`, `class_filter`) lives in `perry-codegen`.

#![forbid(unsafe_code)]

/// How a perry/ui FFI function expects each argument to be passed.
/// Used by the LLVM backend for ABI-correct call emission. The JS and
/// WASM backends ignore this — they pass arguments through their own
/// conversion conventions.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum ArgKind {
    /// Widget handle: lower the JSValue, unbox the POINTER bits as i64.
    Widget,
    /// String pointer: lower the JSValue, then call
    /// `js_get_string_pointer_unified` to extract the underlying
    /// StringHeader pointer as i64. Handles SSO + heap strings.
    Str,
    /// Raw f64 number. Already NaN-boxed for numbers; pass through.
    F64,
    /// Closure handle: lower the JSValue (a `js_closure_alloc` pointer
    /// NaN-boxed as POINTER) and pass it as a raw f64. Runtime extracts
    /// the closure pointer via the same NaN-boxing convention. The
    /// [`Callback`] says what the runtime does with it: the values it calls
    /// it with and what it does with the result.
    Callback(Callback),
    /// Raw i64 (rare; some setters take an enum tag as i64).
    I64Raw,
    /// A read-only byte span: an `ArrayBuffer`, any typed array (`Float32Array`, …), a
    /// `DataView` or a `Buffer`. The runtime gets two arguments, `(data: *const u8, byte_len:
    /// usize)`, the view's own bytes (no copy). It reads them during the call, copies what it
    /// keeps, never writes them and never keeps the pointer. Anything else throws a `TypeError`
    /// at the call; a detached view is the empty span. The same meaning as the native-library
    /// manifest's `bytes` kind.
    Bytes,
    /// A program value the runtime keeps as it is (lowered as `F64`) and
    /// hands back to callbacks ([`CbArg::Held`]), e.g. a State value.
    Held,
    /// A value the runtime converts with ToString (`js_jsvalue_to_string`)
    /// during the call (lowered as `F64`).
    Text,
    /// An array whose items the runtime converts with ToString during the
    /// call (lowered as `F64`).
    TextItems,
    /// An object literal codegen destructures by key at compile time (the
    /// object never exists at run time): each listed key's value is passed
    /// as its kind; an unlisted key's value is evaluated and dropped.
    Config(&'static [(&'static str, ArgKind)]),
    /// The children of a stack (codegen's VStack / HStack arm): an array
    /// literal's elements are each lowered as a `Widget` handle (the array
    /// never exists at run time); any other value is walked as an array by
    /// the runtime (`js_array_get_length`, then `js_array_get_element` per
    /// index, an element [[Get]] that runs an index accessor) and each
    /// element is read as a handle. In a row whose kinds start `F64,
    /// Widgets`, an array literal or spread in first place is the children
    /// (the spacing is the default), so the row is read from `Widgets` on.
    Widgets,
    /// An inline style literal codegen reads key by key at compile time
    /// (`apply_inline_style`; any other value is not lowered).
    Style,
}

impl ArgKind {
    /// The kind codegen lowers the argument as: `Held` and `Text` are
    /// NaN-boxed values like `F64`.
    pub const fn lowering(self) -> ArgKind {
        match self {
            ArgKind::Held | ArgKind::Text | ArgKind::TextItems => ArgKind::F64,
            k => k,
        }
    }
}

/// What the runtime does with a callback a row hands it.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct Callback {
    /// The values of each call, in order, with `this` undefined. A
    /// callback may be called any number of times, during the call that
    /// hands it or after it returns.
    pub params: &'static [CbArg],
    /// What the runtime does with what the callback returns.
    pub result: CbResult,
    /// The runtime traps a throw and reports it as uncaught
    /// (`with_uncaught_trap`). Otherwise a throw unwinds into the code that
    /// runs the callback: the call that hands it, a run loop (App's, a modal
    /// one) or the top of the event loop.
    pub reported: bool,
}

/// One argument the runtime passes a callback.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum CbArg {
    Num,
    Str,
    Bool,
    Undef,
    /// One of these.
    Either(&'static [CbArg]),
    /// A fresh plain object (`%Object.prototype%`) whose own data keys are
    /// these, each holding its kind (`js_pointer_event_new`, `js::object`).
    Record(&'static [(&'static str, CbArg)]),
    /// A value native code made whose layout the program is not told (an
    /// array the runtime fills, a parsed JSON value, a buffer address).
    Native,
    /// A value the program handed the module as a [`ArgKind::Held`]
    /// argument.
    Held,
}

/// What the runtime does with a callback's result.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum CbResult {
    /// Dropped.
    Ignored,
    /// Read as its bits (truthiness, a number, a widget handle): no program
    /// code runs on it.
    Bits,
    /// Converted with ToString (`js_jsvalue_to_string`).
    Text,
    /// Kept as it is and handed back to the program, as a `Held` argument.
    Held,
    /// Tested for a promise (`js_value_is_promise`) and, if one, chained
    /// with `then`.
    Promise,
}

impl Callback {
    /// A callback called with `params`, its result dropped, a throw not
    /// trapped.
    pub const fn with(params: &'static [CbArg]) -> ArgKind {
        ArgKind::Callback(Callback {
            params,
            result: CbResult::Ignored,
            reported: false,
        })
    }

    /// As [`Callback::with`], with `result`.
    pub const fn returning(params: &'static [CbArg], result: CbResult) -> ArgKind {
        ArgKind::Callback(Callback {
            params,
            result,
            reported: false,
        })
    }
}

/// What the perry/ui FFI function returns and how to box it.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum ReturnKind {
    /// Widget/object handle: NaN-box the i64 result with POINTER_TAG.
    Widget,
    /// Promise handle: NaN-box the i64 result with POINTER_TAG.
    Promise,
    /// Raw f64: pass through unchanged.
    F64,
    /// Void return: emit `call void` and return the `0.0` sentinel.
    Void,
    /// `*mut StringHeader` (i64 ptr) → NaN-box with `STRING_TAG`.
    Str,
    /// i64 result converted to plain JS number via `sitofp`.
    I64AsF64,
    /// Native i64 zero/nonzero flag converted to a NaN-boxed JS boolean.
    I64AsBool,
}

/// A single dispatch row: TS method name → runtime symbol + ABI shape.
#[derive(Copy, Clone, Debug)]
pub struct MethodRow {
    /// TypeScript method name as it appears in the import (e.g.
    /// `"Text"`, `"textSetFontSize"`, `"isDarkMode"`).
    pub method: &'static str,
    /// Runtime function symbol the call lowers to (`perry_ui_*`,
    /// `perry_system_*`, `perry_i18n_*`).
    pub runtime: &'static str,
    /// Per-argument coercion (LLVM-only).
    pub args: &'static [ArgKind],
    /// Return-value boxing (LLVM-only).
    pub ret: ReturnKind,
}

// Topical sub-modules — each owns one dispatch table. Public items are
// re-exported below so consumers keep using `perry_dispatch::PERRY_*`.
mod audio_table;
mod background_table;
mod cjs_default_modules;
mod i18n_table;
mod ios_table;
mod media_table;
mod system_table;
mod ui_call;
mod ui_hand_table;
mod ui_instance_table;
mod ui_table;
mod updater_table;

pub use audio_table::PERRY_AUDIO_TABLE;
pub use background_table::PERRY_BACKGROUND_TABLE;
pub use cjs_default_modules::{
    cjs_default_base_module, cjs_default_namespace_name, has_cjs_default_namespace,
    CJS_DEFAULT_NAMESPACE_MODULES,
};
pub use i18n_table::PERRY_I18N_TABLE;
pub use ios_table::PERRY_IOS_TABLE;
pub use media_table::PERRY_MEDIA_TABLE;
pub use system_table::PERRY_SYSTEM_TABLE;
pub use ui_call::{ui_call_shape, UiCall, UiSlot};
pub use ui_hand_table::PERRY_UI_HAND_TABLE;
pub use ui_instance_table::PERRY_UI_INSTANCE_TABLE;
pub use ui_table::PERRY_UI_TABLE;
pub use updater_table::PERRY_UPDATER_TABLE;

// ─── Lookup helpers ──────────────────────────────────────────────────

/// Look up a TS method name in the receiver-less perry/ui table.
pub fn perry_ui_lookup(method: &str) -> Option<&'static MethodRow> {
    PERRY_UI_TABLE.iter().find(|s| s.method == method)
}

/// Look up a TS method name among the perry/ui calls codegen lowers by hand
/// (`PERRY_UI_HAND_TABLE`). Consulted before `perry_ui_lookup`, as codegen's
/// hand-written arms run before its table lookup.
pub fn perry_ui_hand_lookup(method: &str) -> Option<&'static MethodRow> {
    PERRY_UI_HAND_TABLE.iter().find(|s| s.method == method)
}

/// Look up a TS method name in the receiver-based perry/ui instance table.
pub fn perry_ui_instance_lookup(method: &str) -> Option<&'static MethodRow> {
    PERRY_UI_INSTANCE_TABLE.iter().find(|s| s.method == method)
}

/// Look up a TS method name in the perry/system table.
pub fn perry_system_lookup(method: &str) -> Option<&'static MethodRow> {
    PERRY_SYSTEM_TABLE.iter().find(|s| s.method == method)
}

/// Look up a TS method name in the perry/i18n table.
pub fn perry_i18n_lookup(method: &str) -> Option<&'static MethodRow> {
    PERRY_I18N_TABLE.iter().find(|s| s.method == method)
}

/// Look up a TS method name in the iOS-only platform table.
pub fn perry_ios_lookup(method: &str) -> Option<&'static MethodRow> {
    PERRY_IOS_TABLE.iter().find(|s| s.method == method)
}

/// Look up a TS method name in the perry/updater table.
pub fn perry_updater_lookup(method: &str) -> Option<&'static MethodRow> {
    PERRY_UPDATER_TABLE.iter().find(|s| s.method == method)
}

/// Look up a TS method name in the perry/media table.
pub fn perry_media_lookup(method: &str) -> Option<&'static MethodRow> {
    PERRY_MEDIA_TABLE.iter().find(|s| s.method == method)
}

/// Look up a TS method name in the perry/background table (issue #538).
pub fn perry_background_lookup(method: &str) -> Option<&'static MethodRow> {
    PERRY_BACKGROUND_TABLE.iter().find(|s| s.method == method)
}

/// Look up a TS method name in the perry/audio table (issue #1867).
pub fn perry_audio_lookup(method: &str) -> Option<&'static MethodRow> {
    PERRY_AUDIO_TABLE.iter().find(|s| s.method == method)
}

/// Resolve a TS method name to its runtime symbol across the perry/ui +
/// perry/ui-instance + perry/system tables (the surfaces JS and WASM
/// currently dispatch on). Returns the **first** matching runtime
/// symbol — table search order is UI → UI_INSTANCE → SYSTEM, mirroring
/// how the LLVM backend tries each table in turn.
///
/// JS / WASM emit code calls this before falling through to its
/// per-backend extras. New methods added to any table here resolve on
/// every target with no further edits.
pub fn ui_method_to_runtime(method: &str) -> Option<&'static str> {
    if let Some(row) = perry_ui_lookup(method) {
        return Some(row.runtime);
    }
    if let Some(row) = perry_ui_instance_lookup(method) {
        return Some(row.runtime);
    }
    if let Some(row) = perry_system_lookup(method) {
        return Some(row.runtime);
    }
    if let Some(row) = perry_media_lookup(method) {
        return Some(row.runtime);
    }
    None
}

pub mod native_callable_exports;

pub mod native_module_bucket;

// The export inventory lives with the runtime that declares each body (the realm
// manifest scans its sources); codegen shares the same file for the names.
#[path = "../../perry-runtime/src/node_submodules/native_submodule_exports.rs"]
pub mod native_submodule_exports;
