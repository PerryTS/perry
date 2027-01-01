//! CommonJS-to-ESM source-level transformation for `compilePackages`.
//!
//! Closes the React-class blocker for issue #348 (ink-as-compilePackages).
//!
//! React 18 ships as CommonJS — `node_modules/react/index.js` does
//! `module.exports = require('./cjs/react.production.min.js')`, and the
//! actual implementation file uses `exports.useState = function() {...}`
//! patterns. Perry's native pipeline is ESM-only — `module`/`require` lower
//! to bare-identifier-zero, so the entire react module compiles to a no-op
//! and every downstream `import { useState } from "react"` link-fails with
//! `Undefined symbols: _perry_fn_node_modules_react_index_js__useState`.
//!
//! This module detects CJS at module-read time and rewrites the source to
//! ESM-shaped code before SWC parses it. The wrap pattern (modeled after
//! `perry-jsruntime/src/modules.rs:481` which already does this for the V8
//! fallback) is:
//!
//!   1. Hoist every `require('X')` call as `import _req_N from 'X';`.
//!   2. Wrap the CJS body in an IIFE that defines `module = { exports: {} }`,
//!      a synchronous `require(specifier)` that dispatches to the hoisted
//!      `_req_N` bindings, runs the original code, and returns
//!      `module.exports`. The IIFE result is bound to `_cjs`.
//!   3. Emit `export default _cjs;` plus `export const X = _cjs.X;` for each
//!      detected named export. Codegen turns these synthetic property exports
//!      into live getters on `_cjs`, without evaluating a snapshot at init.
//!
//! Two named-export sources are unioned:
//!
//!   - `exports.X = ...` patterns *in this file* (regex; the existing
//!     jsruntime heuristic).
//!   - For "trivial re-export wrappers" (`module.exports = require('./X')`,
//!     optionally inside a `process.env.NODE_ENV` conditional), the
//!     `exports.X = ...` patterns of the recursively-required *target* file.
//!     Without this, react/index.js — whose only meaningful statements are
//!     two conditional `module.exports = require(...)` calls — produces zero
//!     named exports of its own and the link still fails. The recursion
//!     follows up to a small depth (2 levels) to handle one level of env
//!     switching; deeper indirection is rare and gets the no-op fallback.

pub(super) mod capability_values;
mod computed_requires;
mod cycle_warnings;
pub(in crate::commands::compile) mod dead_branches;
mod deferred_requires;
pub(crate) mod detect;
mod end_exports;
mod extract_exports;
mod extract_requires;
pub(super) mod family_syntax;
mod flat;
mod hoist_classes;
mod package_patches;
mod require_edges;
pub(super) mod required_esm;
pub(super) mod run_once_syntax;
mod strictness;
pub(super) mod support;
mod top_level;
mod wrap;

#[cfg(test)]
mod global_export_binding_tests;
#[cfg(test)]
mod issue_10435_tests;
#[cfg(test)]
mod issue_10662_tests;
#[cfg(test)]
mod issue_6585_tests;
#[cfg(test)]
mod literal_const_tests;
#[cfg(test)]
mod module_objects_tests;
#[cfg(test)]
mod package_resolution_tests;
#[cfg(test)]
mod parcel_watcher_tests;
#[cfg(test)]
mod preamble_canary_tests;
#[cfg(test)]
mod static_edge_tests;
#[cfg(test)]
mod wide_text_tests;

pub(super) use wrap::target_node_platform_and_arch;
// Cross-sibling helpers — siblings reach for these via `use super::*;`.
pub(super) use deferred_requires::deferred_require_specs;
use deferred_requires::deferred_require_specs_for_path;
use detect::is_js_reserved_word;
pub(super) use extract_exports::module_exports_is_opaque;
use extract_exports::{
    export_key_is_own_binding, extract_exports_from_source, extract_named_exports_from_require,
    extract_object_literal_exports_from_require, extract_single_module_exports_assignment,
    module_reexport_specs,
};
// #8547: the stdlib-link decision needs the literal `require()` specifiers.
pub(super) use extract_requires::slash_relative_requires;
pub(crate) use extract_requires::{
    extract_builtin_name_literals, extract_loader_call_specifiers, extract_require_specifiers,
};
use extract_requires::{
    extract_export_star_specs, extract_require_aliases_with_ranges, identifier_is_reassigned,
};
use hoist_classes::{
    blanked, extract_top_level_class_decls_with_exports, rewrite_module_exports_class_expression,
};
use top_level::TopLevel;

// Public API consumed by `compile.rs` / `collect_modules.rs`.
pub(super) use detect::{declared_module_format_is_esm, is_commonjs_file, module_syntax_is_esm};
pub(super) use wrap::static_edge_target;
#[cfg(test)]
pub(super) use wrap::wrap_commonjs;
#[cfg(test)]
use wrap::wrap_commonjs_for_target;
pub(super) use wrap::{WrapOptions, wrap_commonjs_with_addon_paths};

/// The name an internal analysis parses a module's source under: `<stem>.cjs`
/// (a CommonJS script), `<stem>.cts` / `<stem>.tsx` when the module is
/// TypeScript, or `<stem>.jsx` beside a `.jsx` module, whose JSX does not
/// parse as `.cjs`; the module's directory keeps the parser's package-scope
/// lookup on the module's own package. Parsed as JavaScript, TypeScript-only syntax that JavaScript
/// recovers from (`x as const`, `x satisfies T`) prints a spurious
/// "Parse warning: ... TS1005".
fn analysis_filename(path: &std::path::Path, stem: &str) -> String {
    let extension = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase);
    match extension.as_deref() {
        Some("ts" | "mts" | "cts") => format!("{stem}.cts"),
        Some("tsx") => format!("{stem}.tsx"),
        Some("jsx") => path
            .with_file_name(format!("{stem}.jsx"))
            .to_string_lossy()
            .into_owned(),
        _ => format!("{stem}.cjs"),
    }
}

#[cfg(test)]
mod tests;
