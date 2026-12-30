//! Top-level CJS-to-ESM wrap orchestration: hoist requires/classes and
//! assemble the IIFE-shaped module.

use super::*;
use perry_parser::reads::{self, AskPath};
#[path = "wrap_platform.rs"]
mod platform;
use platform::{fold_parcel_watcher_template_require, is_watcher_facade, target_node_platform};
use std::borrow::Cow;
use std::collections::HashSet;
use std::fmt::Write as _;
use std::path::{Component, Path, PathBuf};

use super::super::package_wildcard::RequirePackages;
use super::dead_branches::{BranchDefines, BranchEnv};
use super::package_patches::{
    is_depd_index_path, is_function_bind_implementation_path, is_safe_buffer_path,
    is_safer_buffer_path, rewrite_depd_dynamic_wrapper, rewrite_function_bind_dynamic_wrapper,
    rewrite_safe_buffer_slow_buffer_fallback, rewrite_safer_buffer_private_binding,
};

pub(super) fn relative_import_specifier(from: &Path, to: &Path) -> Option<String> {
    let from: Vec<Component<'_>> = from.components().collect();
    let to: Vec<Component<'_>> = to.components().collect();
    if from.first() != to.first() {
        return None;
    }
    let common = from
        .iter()
        .zip(&to)
        .take_while(|(left, right)| left == right)
        .count();
    let mut relative = PathBuf::new();
    for _ in common..from.len() {
        relative.push("..");
    }
    for component in &to[common..] {
        relative.push(component.as_os_str());
    }
    let relative = relative.to_string_lossy().replace('\\', "/");
    if relative.starts_with('.') {
        Some(relative)
    } else {
        Some(format!("./{relative}"))
    }
}

fn resolved_native_addon(
    source_path: &Path,
    specifier: &str,
    native_addon_paths: Option<&std::collections::BTreeMap<PathBuf, String>>,
) -> Option<(std::path::PathBuf, String)> {
    let target = super::super::resolve::resolve_relative_require_path(specifier, source_path)
        .or_else(|| required_package_addon(specifier, source_path))?;
    if target.extension().and_then(|extension| extension.to_str()) != Some("node") {
        return None;
    }
    // Use the collector's authorized project-relative path, even without a
    // package name or when the addon has a nearer, nested package.json.
    if let Some(project_path) = native_addon_paths.and_then(|paths| paths.get(&target)) {
        return Some((target, format!("$project/{project_path}")));
    }
    let package_root = target
        .ancestors()
        .find(|directory| directory.join("package.json").ask_is_file())?;
    let manifest = reads::read_to_string(package_root.join("package.json")).ok()?;
    let manifest: serde_json::Value = serde_json::from_str(&manifest).ok()?;
    let package = manifest.get("name")?.as_str()?;
    let relative = target.strip_prefix(package_root).ok()?;
    let relative = relative
        .components()
        .filter_map(|component| match component {
            std::path::Component::Normal(part) => Some(part.to_string_lossy()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("/");
    Some((target, format!("{package}/{relative}")))
}

/// The `.node` file a `require` of a package loads, when the package's entry
/// is the addon itself. The import of the package stays in the wrapper: it is
/// what makes the collector check the approval and ship the file.
fn required_package_addon(specifier: &str, source_path: &Path) -> Option<PathBuf> {
    // `None` also when the original is approved: the entry of `@parcel/watcher`
    // is JavaScript, never the addon itself.
    if is_watcher_facade(specifier, None)
        || perry_hir::is_node_builtin_module(specifier.strip_prefix("node:").unwrap_or(specifier))
        || perry_hir::is_bare_prefix_only_builtin(specifier)
        || super::super::resolve::is_relative_specifier(specifier)
        || Path::new(specifier).is_absolute()
    {
        return None;
    }
    published_package_file(specifier, source_path)?
        .ask_canonicalize()
        .ok()
        .filter(|target| {
            target
                .extension()
                .is_some_and(|extension| extension == "node")
        })
}

/// Resolve a literal CommonJS require to the target that its shim should use
/// for cache and deferred-module bookkeeping. Bare packages are eligible only
/// when the caller opted them into `compilePackages`; builtins, native
/// facades, and addons stay on their dedicated runtime paths.
fn resolve_compiled_require_target(
    specifier: &str,
    source_path: &Path,
    compile_packages: Option<RequirePackages<'_>>,
) -> Option<PathBuf> {
    if let Some(target) =
        super::super::resolve::resolve_relative_require_path(specifier, source_path)
    {
        return Some(target);
    }
    if is_watcher_facade(specifier, compile_packages)
        || perry_hir::is_node_builtin_module(specifier.strip_prefix("node:").unwrap_or(specifier))
        || perry_hir::is_bare_prefix_only_builtin(specifier)
    {
        return None;
    }
    let packages = compile_packages?;
    let (package, _) = super::super::resolve::parse_package_specifier(specifier);
    if !packages.takes(&package, source_path) {
        return None;
    }
    let target = required_package_file(specifier, source_path)?;
    (target.extension().and_then(|extension| extension.to_str()) != Some("node")).then_some(target)
}

/// The file a `require` of a package is compiled from. The wrapper imports it
/// by path, and the resolver takes a TypeScript source beside a JavaScript
/// file: whether the target is CommonJS is a question about that source.
fn required_package_file(specifier: &str, source_path: &Path) -> Option<PathBuf> {
    let published = published_package_file(specifier, source_path)?;
    super::super::resolve::resolve_with_extensions(&published)?
        .ask_canonicalize()
        .ok()
}

/// The file Node loads for a `require` of a package.
fn published_package_file(specifier: &str, source_path: &Path) -> Option<PathBuf> {
    super::super::collect_modules::static_require_transform::resolve_static_require(
        source_path.parent()?,
        specifier,
        None,
    )
}

/// The compiled CommonJS module a literal `require(specifier)` names, when
/// the call is a static edge (design CJS_LINK §2.2): the collector resolved
/// it to a file it compiles and wraps as CommonJS (the same `is_commonjs_file`
/// test the walk applies). Builtins, addons, ES modules, JSON and missing
/// files keep their `require` function arms.
pub(crate) fn static_edge_target(
    specifier: &str,
    source_path: &Path,
    compile_packages: Option<RequirePackages<'_>>,
    native_addon_paths: Option<&std::collections::BTreeMap<PathBuf, String>>,
) -> Option<PathBuf> {
    let normalized = specifier.strip_prefix("node:").unwrap_or(specifier);
    if perry_hir::is_node_builtin_module(normalized)
        || perry_hir::is_bare_prefix_only_builtin(specifier)
        || resolved_native_addon(source_path, specifier, native_addon_paths).is_some()
    {
        return None;
    }
    let target = resolve_compiled_require_target(specifier, source_path, compile_packages)?;
    if !is_script_file(&target) {
        return None;
    }
    if is_es_module_target(&target) || target.as_path() == source_path {
        return None;
    }
    let source = reads::read_to_string(&target).ok()?;
    super::detect::is_commonjs_file(&source, &target).then_some(target)
}

/// Can `target` be CommonJS code, by its extension?
fn is_script_file(target: &Path) -> bool {
    matches!(
        target.extension().and_then(|extension| extension.to_str()),
        Some("js" | "cjs" | "jsx" | "ts" | "cts" | "tsx")
    )
}

/// Is `target` an ES module rather than CommonJS? `.mjs`/`.mts` always are,
/// `.cjs`/`.cts` never; other files must show a top-level `import`/`export`
/// (a script with no module syntax stays on the default-import path).
fn is_es_module_target(target: &Path) -> bool {
    match target.extension().and_then(|extension| extension.to_str()) {
        Some("mjs" | "mts") => true,
        Some("cjs" | "cts") => false,
        Some("js" | "jsx" | "ts" | "tsx") => reads::read_to_string(target).is_ok_and(|source| {
            super::detect::has_top_level_esm(&super::detect::strip_comments_and_strings(&source))
        }),
        _ => false,
    }
}

/// The file of a relative `require` whose specifier names another file, or
/// none, as an import: the import the wrapper writes for it needs the path.
fn required_file_an_import_misses(specifier: &str, source_path: &Path) -> Option<PathBuf> {
    let target = super::super::resolve::resolve_relative_require_path(specifier, source_path)?;
    (super::super::resolve::resolve_relative_import_path(specifier, source_path).as_ref()
        != Some(&target))
    .then_some(target)
}

/// The ES module file a relative or absolute `require(specifier)` names.
fn required_es_module_file(specifier: &str, source_path: &Path) -> Option<PathBuf> {
    let absolute = Path::new(specifier);
    let target = if absolute.is_absolute() {
        absolute.to_path_buf()
    } else {
        super::super::resolve::resolve_relative_require_path(specifier, source_path)?
    };
    // A missing file is no ES module: its `require()` throws at run time.
    (target.ask_is_file() && is_es_module_target(&target)).then_some(target)
}

/// Is `name` declared at the module body's top level (brace depth 0) as a
/// `function`, `class`, `var`, `let` or `const` binding? Comments and strings
/// are masked first; nested declarations (inside any function, block or
/// object literal) do not count.
fn identifier_declared_at_top_level(source: &str, name: &str) -> bool {
    let masked = super::detect::strip_comments_and_strings(source);
    let bytes = masked.as_bytes();
    let is_ident = |b: u8| b.is_ascii_alphanumeric() || b == b'_' || b == b'$';
    let mut depth: i64 = 0;
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'{' => depth += 1,
            b'}' => depth -= 1,
            _ if depth == 0
                && masked.is_char_boundary(i)
                && (i == 0 || !is_ident(bytes[i - 1])) =>
            {
                for keyword in ["function", "class", "var", "let", "const"] {
                    let rest = &masked[i..];
                    let Some(after) = rest.strip_prefix(keyword) else {
                        continue;
                    };
                    let after = after.trim_start_matches(|c: char| c.is_whitespace() || c == '*');
                    if let Some(tail) = after.strip_prefix(name)
                        && !tail.bytes().next().is_some_and(is_ident)
                    {
                        return true;
                    }
                }
            }
            _ => {}
        }
        i += 1;
    }
    false
}

/// Is `name` a global binding the runtime defines (`globalThis.<name>`:
/// `Error`, `Buffer`, `Response`, `fetch`, `undefined`, ...)? The answer comes
/// from the runtime's own realm declarations (`perry_codegen::realm_manifest`),
/// generated from its source, so every global is covered with no hand-kept list.
/// A CJS named export of such a name must never become a module-scope
/// `export const <name>`: it would shadow the global for every free reference
/// in the IIFE body, which all run before the IIFE returns (zod's
/// `exports.undefined`, rolldown factories' `exports.Buffer`, undici's
/// `exports.Response`).
pub(super) fn is_runtime_global_name(name: &str) -> bool {
    static GLOBALS: std::sync::OnceLock<HashSet<&'static str>> = std::sync::OnceLock::new();
    GLOBALS
        .get_or_init(|| {
            perry_codegen::realm_manifest::REALM
                .iter()
                .map(|entry| entry.name)
                .filter(|name| is_global_binding_name(name))
                .chain(["globalThis", "undefined", "NaN", "Infinity"])
                .collect()
        })
        .contains(name)
}

/// A realm entry naming a global binding (`Response`), not a member
/// (`Response.prototype.json`), an intrinsic (`%IteratorPrototype%`) or a module
/// export (`node:fs.readFile`).
pub(super) fn is_global_binding_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'$')
        && !name.as_bytes()[0].is_ascii_digit()
}

/// Wrap CJS source as ESM. `source_path` is the absolute path of the file
/// being wrapped — used to resolve `require('./relative')` targets when
/// peeking at re-export wrappers' transitive named exports.
#[cfg(test)]
pub(in crate::commands::compile) fn wrap_commonjs(source: &str, source_path: &Path) -> String {
    // Not the process entry: every call site that does not know (or care)
    // whether `source_path` is the compile-time entry module goes through
    // here, which is correct for the overwhelming majority of CJS-wrapped
    // files (dependencies). The real per-module entry status is threaded
    // explicitly from `collect_modules.rs`, the only place that knows it.
    wrap_commonjs_for_target(source, source_path, None, false, None)
}

#[cfg(test)]
pub(in crate::commands::compile) fn wrap_commonjs_for_target(
    source: &str,
    source_path: &Path,
    target: Option<&str>,
    is_entry_module: bool,
    compile_packages: Option<&HashSet<String>>,
) -> String {
    wrap_commonjs_with_body_offset(
        source,
        source_path,
        target,
        is_entry_module,
        compile_packages,
    )
    .0
}

/// Like [`wrap_commonjs_for_target`], but also returns the byte offset within
/// the returned wrapped source at which the ORIGINAL module body begins (i.e.
/// the length of the injected wrapper prefix: imports + aliases + hoisted
/// classes + the IIFE/preamble scaffolding). `--debug-symbols` uses this to map
/// a wrapped-coordinate `byte_offset` back to original-source coordinates.
/// `None` when the body could not be located in the wrapped output (a
/// special-case early rewrite changed it); callers then skip the mapping.
#[cfg(test)]
pub(in crate::commands::compile) fn wrap_commonjs_with_body_offset(
    source: &str,
    source_path: &Path,
    target: Option<&str>,
    is_entry_module: bool,
    compile_packages: Option<&HashSet<String>>,
) -> (String, Option<usize>) {
    wrap_commonjs_with_addon_paths(
        source,
        source_path,
        WrapOptions {
            target,
            is_entry_module,
            compile_packages: compile_packages.map(RequirePackages::from),
            ..Default::default()
        },
        &mut Vec::new(),
        None,
    )
}

/// Wrap CommonJS using the project's canonical addon-path authorization map.
/// The graph collector and generated loader calls must use the same logical id.
/// `closed_program`: the program is CommonJS-closed (R-CJS-FLAT, `flat`):
/// the module is emitted flat when it is eligible, else as a factory.
pub(in crate::commands::compile) fn wrap_commonjs_with_addon_paths(
    source: &str,
    source_path: &Path,
    options: WrapOptions<'_>,
    messages: &mut Vec<String>,
    mut computed_require_warnings: Option<&mut Vec<String>>,
) -> (String, Option<usize>) {
    let WrapOptions { closed_program, .. } = options;
    let wrap = |closed_program, messages: &mut Vec<String>, warnings: Option<&mut Vec<String>>| {
        wrap_form(
            source,
            source_path,
            WrapOptions {
                closed_program,
                ..options
            },
            messages,
            warnings,
        )
    };
    if closed_program {
        // A module whose body would collide with the flat form's module
        // scope (E3) is wrapped again as a factory; the first attempt's
        // diagnostics are dropped so each prints once.
        let (seen, warned) = (
            messages.len(),
            computed_require_warnings.as_ref().map_or(0, |w| w.len()),
        );
        if let Some(wrapped) = wrap(true, messages, computed_require_warnings.as_deref_mut()) {
            return wrapped;
        }
        messages.truncate(seen);
        if let Some(w) = computed_require_warnings.as_deref_mut() {
            w.truncate(warned);
        }
    }
    wrap(false, messages, computed_require_warnings)
        .expect("the factory form has no module-scope collision")
}

/// The named exports of the targets that trivial re-export wrappers
/// (`module.exports = require('./X')`) hand on. Without them,
/// react/index.js — which has zero `exports.X =` patterns of its own —
/// produces zero named exports and downstream `import { useState } from
/// "react"` link-fails.
///
/// CRUCIAL: only specs THIS module actually re-exports
/// (`module.exports = require('SPEC')`) qualify. A module that merely
/// `require()`s a sibling for its own internal use — e.g. semver's
/// `classes/comparator.js` doing `const { safeRe: re, t } =
/// require('../internal/re')` and then defining a class that reads
/// `re[t.COMPARATOR]` — is NOT a re-export wrapper of `../internal/re`.
/// Forwarding the target's names there emits spurious module-scope
/// `export const t = _cjs.t;` declarations that shadow the module's own
/// same-named bindings and resolve to `undefined`.
fn reexported_names(
    source: &str,
    source_path: &Path,
    require_specs: &[String],
    export_star_specs: &[String],
) -> Vec<String> {
    let mut names = Vec::new();
    let reexport_specs = module_reexport_specs(source);
    for spec in require_specs {
        if !spec.starts_with("./") && !spec.starts_with("../") {
            continue;
        }
        // Only forward exports of specs this module genuinely re-exports.
        if !reexport_specs.iter().any(|s| s == spec) {
            continue;
        }
        // #4872: specs re-exported via `__exportStar` surface through the
        // static `export * from` emitted below — resolving to the ORIGIN
        // module's symbols. Pulling the target's textual exports here would
        // emit explicit `export const X = _cjs.X;` bindings that shadow the
        // star re-export (ESM precedence) and degrade those names back to
        // runtime property reads.
        if export_star_specs.contains(spec) {
            continue;
        }
        let Some(target) = super::super::resolve::resolve_relative_require_path(spec, source_path)
        else {
            continue;
        };
        if let Ok(target_source) = reads::read_to_string(&target) {
            for name in extract_exports_from_source(&target_source) {
                if !names.contains(&name) {
                    names.push(name);
                }
            }
        }
    }
    names
}

/// The first number N such that neither `source` nor `names`, its names written
/// with an escape and the exports it does not write, holds `_req_M` or
/// `_lazyreq_M` for one of the `count` numbers M from N on: no name of the
/// source hides such an import, and no such import takes the name of an export.
fn first_free_import_number(source: &str, names: &[String], count: usize) -> usize {
    let taken: HashSet<&str> = std::iter::once(source)
        .chain(names.iter().map(String::as_str))
        .flat_map(|text| ["_req_", "_lazyreq_"].map(|prefix| text.split(prefix).skip(1)))
        .flatten()
        .map(|rest| {
            let end = rest.find(|c: char| !c.is_ascii_digit());
            &rest[..end.unwrap_or(rest.len())]
        })
        .collect();
    let mut first = 0;
    while let Some(n) = (first..first + count).rfind(|n| taken.contains(n.to_string().as_str())) {
        first = n + 1;
    }
    first
}

/// How a CommonJS module is wrapped. The default is a library module of an open
/// program.
#[derive(Clone, Copy, Default)]
pub(in crate::commands::compile) struct WrapOptions<'a> {
    pub(in crate::commands::compile) target: Option<&'a str>,
    pub(in crate::commands::compile) is_entry_module: bool,
    pub(in crate::commands::compile) compile_packages: Option<RequirePackages<'a>>,
    pub(in crate::commands::compile) native_addon_paths:
        Option<&'a std::collections::BTreeMap<PathBuf, String>>,
    pub(in crate::commands::compile) demanded_exports:
        Option<&'a std::collections::BTreeSet<String>>,
    pub(in crate::commands::compile) closed_program: bool,
    pub(in crate::commands::compile) defines: BranchDefines<'a>,
}

/// [`wrap_commonjs_with_addon_paths`] in one form: flat when
/// `closed_program` and the module is eligible (E1, E2), else the factory.
/// `None`: the flat form's body collides with its module scope (E3).
fn wrap_form(
    source: &str,
    source_path: &Path,
    options: WrapOptions<'_>,
    messages: &mut Vec<String>,
    computed_require_warnings: Option<&mut Vec<String>>,
) -> Option<(String, Option<usize>)> {
    let WrapOptions {
        target,
        is_entry_module,
        compile_packages,
        native_addon_paths,
        demanded_exports,
        closed_program,
        defines,
    } = options;
    // Equal-length compiler-owned aliases preserve source offsets and class
    // identities while carrying the original strictness through both wraps.
    let create_require = if super::strictness::has_strict_directive(source, source_path) {
        "__perry_cjs_strict_require"
    } else {
        "__perry_cjs_create_require"
    };
    let mut source_cow = Cow::Borrowed(source);

    // Issue #5498: a genuine CommonJS file may carry a leading shebang
    // (`#!/usr/bin/env node`) — common for CLI entry points. The wrap splices
    // the source into the MIDDLE of the wrapper template, so a `#!` left intact
    // is no longer at byte 0 and SWC rejects it (a shebang is only a valid
    // token as the file's first bytes). Neutralize it into a line comment in
    // place: `#!` and `//` are both two bytes, so every downstream byte offset
    // — including the #5247 body-offset mapping — is preserved exactly.
    if source_cow.starts_with("#!") {
        let mut owned = source_cow.into_owned();
        owned.replace_range(0..2, "//");
        source_cow = Cow::Owned(owned);
    }

    if is_depd_index_path(source_path)
        && let Some(rewritten) = rewrite_depd_dynamic_wrapper(source_cow.as_ref())
    {
        source_cow = Cow::Owned(rewritten);
    }
    if is_function_bind_implementation_path(source_path)
        && let Some(rewritten) = rewrite_function_bind_dynamic_wrapper(source_cow.as_ref())
    {
        source_cow = Cow::Owned(rewritten);
    }
    if is_safer_buffer_path(source_path)
        && let Some(rewritten) = rewrite_safer_buffer_private_binding(source_cow.as_ref())
    {
        source_cow = Cow::Owned(rewritten);
    }
    if is_safe_buffer_path(source_path)
        && let Some(rewritten) = rewrite_safe_buffer_slow_buffer_fallback(source_cow.as_ref())
    {
        source_cow = Cow::Owned(rewritten);
    }
    if let Some(rewritten) = fold_parcel_watcher_template_require(source_cow.as_ref(), target) {
        source_cow = Cow::Owned(rewritten);
    }

    // Issue #665 (fifth pass): rewrite `module.exports = class X { ... };`
    // expressions into declaration form + bare-identifier assignment so the
    // existing hoist + direct-default-export machinery surfaces the class.
    // Without this, the leaf `module.exports = class Abstract { ... };` shape
    // (rate-limiter-flexible/lib/RateLimiterAbstract.js) leaves `_cjs` as the
    // module's default — opaque to compile.rs's class-identity tracking, so
    // a downstream `class Memory extends RateLimiterAbstract { constructor(o){
    // super(o); ... } }` silently no-ops the parent constructor. The fix
    // mirrors the declaration-form path that v0.5.839 already wired up.
    let mut top_level = TopLevel::of(source_cow.as_ref(), source_path).unwrap_or_default();
    if let Some(rewritten) =
        rewrite_module_exports_class_expression(source_cow.as_ref(), &top_level)
    {
        top_level = TopLevel::of(&rewritten, source_path).unwrap_or_default();
        source_cow = Cow::Owned(rewritten);
    }
    let source: &str = source_cow.as_ref();
    let redeclares_paths = super::flat::redeclares_path_binding(source, source_path);
    // Either one keeps the body in a function of its own.
    let body_function = redeclares_paths || super::flat::has_top_level_return(source, source_path);

    // Each of these scans reads the whole module and several steps below
    // need its result: scan once and share it.
    let all_require_specs = extract_require_specifiers(source);
    let plain_exports = extract_exports_from_source(source);
    let named_requires = extract_named_exports_from_require(source);
    let object_literal_requires = extract_object_literal_exports_from_require(source);

    // A specifier only a dead branch requires is no edge: it stays out of the
    // graph, and its call becomes one that throws MODULE_NOT_FOUND.
    let branches = BranchEnv {
        defines,
        platform: target_node_platform(target),
    };
    let require_sites = deferred_require_specs_for_path(
        source,
        source_path,
        Some(&branches),
        messages,
        computed_require_warnings,
    );
    let mut require_specs = all_require_specs.clone();
    let dead_specs = require_sites.dead;
    require_specs.retain(|spec| !dead_specs.contains(spec));
    // Literal builtins use ordinary hoisted ESM default bindings. The
    // synthetic require returns that binding; only computed specifiers need
    // the support module's runtime builtin resolver.
    let builtin_requires: Vec<String> = require_specs
        .iter()
        .filter(|spec| {
            // Match the complete normalized specifier (`fs/promises`,
            // `path/win32`, …) against the shared built-in table instead of
            // the truncated base name, so unsupported subpaths such as
            // `fs/unknown` fall through to compiled-module resolution rather
            // than being routed to `createRequire`. Every valid built-in
            // subpath is already an entry in `NODE_BUILTIN_MODULES`.
            let normalized = spec.strip_prefix("node:").unwrap_or(spec);
            !perry_hir::is_bare_prefix_only_builtin(spec)
                && perry_hir::is_node_builtin_module(normalized)
        })
        .cloned()
        .collect();
    // Specifiers whose every `require('S')` call site is conditional or inside
    // a function body. Computed up front because it also suppresses alias
    // ADOPTION below — a function-local `const dep = require('S')` is a
    // function-scoped const, not a module binding, and adopting it would hoist
    // `import dep from 'S'` to module scope (eager). We instead keep the
    // synthetic binding and rename it `_lazyreq_N` so the target stays
    // `Deferred`, and the shim initializes it through the path registry at the
    // moment control flow reaches the call.
    //
    // #10754: the registry, not the binding, is what makes this work for EVERY
    // target. Reading `_lazyreq_N` fires `<S>__init()` only when codegen knows
    // the binding as an imported function (`import_function_prefixes`), which a
    // target with no default export never is — so a side-effect-only dependency
    // was deferred and then never evaluated at all.
    let mut lazy_specs = require_sites.deferred;
    // A requiring module's `children` gains records through its own static
    // edges (one flag per target) and, only if it can require by a computed
    // path or hand its `require` out, through the runtime loader's own link.
    // Only then must an edge's first link of a cached record scan `children`
    // (Node's updateChildren), as the loader may have linked it already.
    let scan_links = require_sites.capability_uses > 0;
    let cyclic_specs = cyclic_require_specs(&all_require_specs, source_path);
    let parent_sensitive_specs = parent_sensitive_require_specs(&all_require_specs, source_path);
    lazy_specs.extend(cyclic_specs.iter().cloned());
    lazy_specs.extend(parent_sensitive_specs.iter().cloned());
    // `require()` of an ES module evaluates it at the call (#15749). A hoisted
    // import of it would make it Eager, evaluated before this module's body.
    lazy_specs.extend(
        require_specs
            .iter()
            .filter(|spec| required_es_module_file(spec, source_path).is_some())
            .cloned(),
    );

    // A literal require of a compiled CommonJS module is a static edge, one
    // per specifier (index into `require_specs`): the target evaluates when
    // the edge first runs, as in Node, and the edge reads its record binding.
    let edge_targets: Vec<Option<PathBuf>> = require_specs
        .iter()
        .map(|spec| static_edge_target(spec, source_path, compile_packages, native_addon_paths))
        .collect();
    // A file with no CommonJS marker (a polyfill that only sets globals) is not
    // wrapped, so it is no edge. It too runs at the call, not as an import.
    lazy_specs.extend(
        require_specs
            .iter()
            .zip(&edge_targets)
            .filter(|(spec, edge)| {
                edge.is_none()
                    && resolve_compiled_require_target(spec, source_path, compile_packages)
                        .is_some_and(|target| is_script_file(&target))
            })
            .map(|(spec, _)| spec.clone()),
    );
    // Issue #652: hoist top-level `class X { ... }` declarations OUT of the
    // IIFE so the consumer's `import { X } from "pkg"` resolves to the real
    // class instead of a runtime property access on `_cjs.X`.
    //
    // Pre-fix the cjs_wrap left every class inside the IIFE body. Perry's
    // HIR then sees `MiniPool` as `exported: false` (it's nested in a
    // closure body), and the consumer-side resolver couldn't find the
    // class. Calling `new MiniPool(...)` produced an empty instance with
    // no fields and no methods — typeof p.query was undefined, p.url was
    // undefined.
    //
    // The hoisted classes still get `exports.X = X` set inside the IIFE
    // body, so the default-export `_cjs` shape (`_cjs.X`) keeps working.
    // We replace the hoisted-class names in `named_exports` with direct
    // re-exports `export { X }` instead of `export const X = _cjs.X`,
    // so the import resolves to the class declaration directly.
    //
    // R-LITCONST: the hoisted block also declares module-scope copies of the
    // factory's literal consts its classes and helpers read
    // (`hoisted_const_names`). The flat emission (#4933 below) runs the body
    // itself at module scope, where a copy would redeclare the original, so a
    // module that takes that path is hoisted without the copies; the copies
    // only ever hoist more, so its default class stays unhoisted either way.
    let flat_candidate = extract_single_module_exports_assignment(source)
        .filter(|name| top_level.declares_class(name) && !body_function);
    // R-CJS-FLAT (`flat`): in a CommonJS-closed program an eligible module
    // (E1, E2 here; E3 once its module scope is known) is emitted flat. Its
    // import surface is the factory form's: a class the factory form would
    // hoist is exported directly (`export_class_names`) from its module-scope
    // declaration, hoisted or not.
    let closed_flat = closed_program
        && !body_function
        && !super::flat::reads_top_level_receiver(source, source_path);
    // An alias the body declares again stays in the body (#17758), and so does
    // a class that reads it.
    let (kept_aliases, raw_aliases): (Vec<_>, Vec<_>) = extract_require_aliases_with_ranges(source)
        .into_iter()
        .partition(|(alias, _, _)| require_sites.redeclared.contains(alias));
    // So does a class that mentions `this` when a class here has a key or
    // parent that reads the module's own.
    let kept_aliases: Vec<String> = kept_aliases
        .into_iter()
        .map(|(alias, _, _)| alias)
        .chain(
            require_sites
                .top_level_this
                .in_class
                .then(|| "this".to_string()),
        )
        .collect();
    // Issue #665 (third pass): for each spec that has a unique CJS-side alias
    // `var/const/let X = require('Y')`, use X as the import local name instead
    // of `_req_N`. This lets compile.rs propagate class identity for X — the
    // default-import handler registers `imported_class_ctors[X]`, and the
    // codegen super-call dispatch at expr.rs:5094 then resolves a child
    // class's `extends X` to the source module's standalone constructor.
    //
    // Without this, the wrap surfaced the alias only as a module-scope
    // `const X = _req_N;`, which HIR sees as a plain Let aliasing an import
    // — class identity for X is lost, so `class Child extends X { ctor(){
    // super(o) } }` silently no-ops the parent constructor (the
    // rate-limiter-flexible RateLimiterMemory ← RateLimiterAbstract shape).
    //
    // We only swap the import local name when the alias is "safe": a valid
    // identifier that won't collide with the wrap's own bindings (`_cjs`,
    // `module`, `exports`, `require`, `_req_*`) or with a hoisted class
    // name. The first alias for each spec wins; subsequent aliases of the
    // same spec keep their `const X = <chosen>;` form (handled below).

    // Names this module will declare at MODULE scope as `export const X =
    // _cjs.X;` (the `named_export_decls` set computed below). Adopting an
    // alias whose name matches one of these is a self-collision: the wrap
    // would emit BOTH `import X from '<spec>';` (the adopted alias import) and
    // `export const X = _cjs.X;` — two module-scope bindings named `X`. HIR's
    // resolver then binds the IIFE-body reference `X` (e.g. `const { ... } =
    // X`) to the `export const`, whose value `_cjs.X` is `undefined` until the
    // IIFE returns. This is the pino `const symbols = require('./lib/symbols')`
    // + `module.exports.symbols = symbols` shape: the top-level
    // `const { ...30 syms... } = symbols` destructure read `undefined` and
    // threw `Cannot convert undefined or null to object` (pino.js:23).
    //
    // Refusing adoption keeps the spec on `_req_N`, so the original body line
    // `const X = require('<spec>')` is NOT blanked, runs inside the IIFE, and
    // binds an IIFE-LOCAL `X = _req_N` — distinct from the module-scope
    // `export const X`. The body's `X` references resolve to the local; the
    // export still surfaces the value. This mirrors how a destructured
    // `const { ... } = require('<spec>')` spec (levels/constants/tools) already
    // keeps `_req_N` and works. The collision set deliberately excludes
    // re-export-via-require names (those become `export { _req_N as X };`, no
    // module-scope `const X`) and hoisted-class names (already blocked below),
    // so class-identity adoption (#665) is unaffected.
    let export_const_collision_names: std::collections::HashSet<String> = {
        let mut reexport_names: std::collections::HashSet<String> =
            named_requires.iter().map(|(n, _)| n.clone()).collect();
        for (name, _) in &object_literal_requires {
            reexport_names.insert(name.clone());
        }
        plain_exports
            .iter()
            .filter(|&n| !reexport_names.contains(n))
            .cloned()
            .collect()
    };

    let alias_is_safe = |alias: &str| -> bool {
        if alias.starts_with("_req_") || alias.starts_with("_lazyreq_") {
            return false;
        }
        if matches!(alias, "_cjs" | "module" | "exports" | "require") {
            return false;
        }
        if top_level.declares_class(alias) {
            return false;
        }
        // Self-collision with a module-scope `export const <alias> = _cjs.<alias>;`
        // (see `export_const_collision_names` above) — keep the spec on `_req_N`.
        if export_const_collision_names.contains(alias) {
            return false;
        }
        // #5006: a reassigned alias (`s = s.filter(...)`) must stay a real
        // mutable local — adopting it into an immutable `import s from '...'`
        // and blanking the declaration makes the reassignment unresolvable
        // (`ReferenceError: s is not defined`, the signal-exit → ink wall).
        if identifier_is_reassigned(source, alias) {
            return false;
        }
        true
    };
    // Two specifiers naming one target (`./x` and `./x.js`) are one edge:
    // Node links a module into its requirer's `children` once per module,
    // so the flag and the edge function belong to the first specifier.
    let edge_fn: Vec<Option<usize>> = edge_targets
        .iter()
        .map(|target| {
            target
                .as_ref()
                .and_then(|t| edge_targets.iter().position(|u| u.as_ref() == Some(t)))
        })
        .collect();
    let edge_index = |spec: &str| {
        require_specs
            .iter()
            .position(|s| s == spec)
            .and_then(|i| edge_fn[i])
    };

    let mut names = require_sites.escaped_names.clone();
    names.extend(demanded_exports.into_iter().flatten().cloned());
    // Issue #4872: `__exportStar(require('X'), exports)` is tsc's CJS
    // lowering of `export * from 'X'` — emit exactly that as a real ESM
    // re-export at module scope. The static `export *` lets compile.rs's
    // transitive re-export propagation resolve names through multi-level
    // barrels to their defining module (nestjs's `@nestjs/common/index.js`
    // → `decorators/index.js` → `core/index.js` → `controller.decorator.js`),
    // so a consumer's `import { Controller } from '@nestjs/common'` binds
    // the origin's symbol instead of link-failing on
    // `perry_fn_<common_index_js>__Controller`. The runtime copy inside the
    // IIFE still runs, so `_cjs.X` property reads keep working too.
    let export_star_specs = extract_export_star_specs(source);
    let reexported = reexported_names(source, source_path, &require_specs, &export_star_specs);
    names.extend(reexported.iter().cloned());
    let first_req = first_free_import_number(source, &names, require_specs.len());
    let mut import_local_names: Vec<String> = (first_req..)
        .take(require_specs.len())
        .map(|n| format!("_req_{n}"))
        .collect();
    let mut chosen_alias_per_spec: std::collections::HashSet<String> =
        std::collections::HashSet::new();
    for (alias, spec, _) in &raw_aliases {
        if resolved_native_addon(source_path, spec, native_addon_paths).is_some() {
            continue;
        }
        if !alias_is_safe(alias) {
            continue;
        }
        if lazy_specs.contains(spec) {
            // Don't adopt a function-local alias — keep it lazy (see above).
            continue;
        }
        if require_target_missing(spec, source_path) {
            // An adopted alias blanks the `require` call, so a missing module
            // would never throw. Keep the call: the shim throws at it.
            continue;
        }
        if import_local_names.iter().any(|n| n == alias) {
            continue;
        }
        let Some(idx) = require_specs.iter().position(|s| s == spec) else {
            continue;
        };
        if chosen_alias_per_spec.contains(spec) {
            continue;
        }
        import_local_names[idx] = alias.clone();
        chosen_alias_per_spec.insert(spec.clone());
    }

    // Rename the surviving synthetic bindings for function-local specs so
    // `collect_modules` can tag the import `is_deferred_require` by name and
    // codegen can fire `<S>__init()` at the shim read site.
    if !lazy_specs.is_empty() {
        for (i, spec) in require_specs.iter().enumerate() {
            let n = first_req + i;
            if import_local_names[i] == format!("_req_{n}")
                && lazy_specs.contains(spec)
                && edge_targets[i].is_none()
            {
                import_local_names[i] = format!("_lazyreq_{n}");
            }
        }
    }

    // The aliases that are module-scope bindings when a class hoists (see
    // `import_aliases` below), so a hoisted class reads them too.
    // The target of a static edge evaluates when the body's edge runs, so only
    // the import's own binding, which is live, shows its value: a further
    // alias of such a spec stays in the body.
    let is_surfaced = |alias: &str, spec: &String| {
        require_specs
            .iter()
            .position(|s| s == spec)
            .is_some_and(|i| {
                import_local_names[i] == alias
                    || (edge_targets[i].is_none()
                        && !lazy_specs.contains(spec)
                        && !identifier_is_reassigned(source, alias))
            })
    };
    let surfaced_aliases: Vec<(&str, std::ops::Range<usize>)> = raw_aliases
        .iter()
        .filter(|(alias, spec, _)| is_surfaced(alias, spec) && !plain_exports.contains(alias))
        .map(|(alias, _, (start, end))| (alias.as_str(), *start..*end))
        .collect();
    let (
        hoisted_class_block,
        hoisted_class_names,
        source_without_hoists,
        hoisted_const_names,
        export_class_names,
    ) = {
        let hoisted = extract_top_level_class_decls_with_exports(
            source,
            &top_level,
            &plain_exports,
            &kept_aliases,
            &surfaced_aliases,
            true,
        );
        let flat_hoist =
            closed_flat || matches!(&flat_candidate, Some(name) if !hoisted.1.contains(name));
        if flat_hoist {
            let (block, names, without, consts) = extract_top_level_class_decls_with_exports(
                source,
                &top_level,
                &plain_exports,
                &kept_aliases,
                &surfaced_aliases,
                false,
            );
            let export_names = if closed_flat {
                hoisted.1
            } else {
                names.clone()
            };
            (block, names, without, consts, export_names)
        } else {
            let (block, names, without, consts) = hoisted;
            (block, names.clone(), without, consts, names)
        }
    };

    // A literal builtin `require` in the body reads its hoisted native
    // binding (#13296): the `require` function's arm returned that binding
    // as a value, which linked the builtin's whole surface into every
    // program (1.06 MB for `fs`). The arm stays live for a call the rewrite
    // leaves (the local is bound again where the call is) and, where
    // `require` is a value, in a program that is not closed.
    let mut builtin_rewrites: Vec<(usize, usize, String)> = Vec::new();
    let mut builtin_arms_live: HashSet<String> = HashSet::new();
    for (start, end, spec) in &require_sites.calls {
        if !builtin_requires.contains(spec) {
            continue;
        }
        let Some(idx) = require_specs.iter().position(|s| s == spec) else {
            continue;
        };
        let local = &import_local_names[idx];
        let bound_here = require_sites
            .function_bindings
            .iter()
            .any(|((lo, hi), name)| name == local && lo <= start && end <= hi);
        let destructured = require_sites.destructured_calls.contains(&(*start, *end));
        if bound_here || destructured {
            builtin_arms_live.insert(spec.clone());
        } else {
            builtin_rewrites.push((*start, *end, local.clone()));
        }
    }

    // #1721: ranges of `const <alias> = require(<spec>)` lines whose alias we
    // ADOPTED as the import local name above (`import_local_names[idx] == alias`).
    // The synthetic `require` returns that name, and the hoisted `import <alias>`
    // already binds it at module scope — so the original body line would
    // *redeclare* `<alias>` inside the IIFE and shadow the import. Under
    // function scope the IIFE's `require` then returns the inner, not-yet-
    // initialized binding → the consumer's `const x = require('./m')` lands
    // `undefined`. We blank these body lines (below) so both the require-case
    // return and the body references resolve to the module-scope import via
    // closure.
    let adopted_alias_strip_ranges: Vec<(usize, usize)> = raw_aliases
        .iter()
        .filter(|(alias, spec, _)| {
            require_specs
                .iter()
                .position(|s| s == spec)
                .is_some_and(|idx| import_local_names[idx] == *alias)
        })
        .map(|(_, _, range)| *range)
        .collect();

    // The deferred specifiers whose `require` returns the target's default.
    // Reading the binding of a constant (`const x = {}; export default x`) does
    // not initialize the target; taking its namespace as a value does.
    let mut deferred_defaults: HashSet<&str> = HashSet::new();
    let imports = require_specs
        .iter()
        .zip(import_local_names.iter())
        .zip(edge_targets.iter().enumerate())
        .map(|((spec, local), (i, edge))| (spec, local, edge.as_ref().map(|_| i)))
        .filter(|(spec, _, _)| {
            required_package_addon(spec, source_path).is_some()
                || resolved_native_addon(source_path, spec, native_addon_paths).is_none()
        })
        .map(|(spec, local, edge)| {
            // #4904: Node's underscore-prefixed internal http modules are
            // require-only re-exports of the public `http` surface
            // (`require('_http_agent').Agent` etc.). Bind the hoisted import
            // to the public module; the require shim still matches on the
            // original specifier string.
            let import_spec = match spec.as_str() {
                "_http_agent" | "_http_client" | "_http_incoming" | "_http_outgoing"
                | "_http_server" => "http",
                other => other,
            };
            // #11047: this import represents a CommonJS `require`, so bare
            // package specifiers must use the package's `require` export
            // condition. Leaving the original specifier here sends it through
            // the ordinary ESM resolver after wrapping, which prefers
            // `exports.import`. For `ws`, that selected `wrapper.mjs` instead
            // of `index.js`; the ESM default is WebSocket but intentionally
            // lacks the CommonJS-only `.Server` attachment.
            //
            // Resolve the require entry while the original call-site context
            // is still known. Keep relative imports spelled as written so
            // their existing cycle/deferred-module handling remains intact.
            // These registered facade entry points stay native even under an
            // explicit compilePackages opt-in. Resolving them to watcher.node
            // creates a compiled-module import whose body is intentionally absent.
            let watcher_facade = is_watcher_facade(spec, compile_packages);
            let resolved_require_path = if !watcher_facade
                && import_spec == spec
                && !spec.starts_with("./")
                && !spec.starts_with("../")
                && !std::path::Path::new(spec).is_absolute()
                && compile_packages.is_none_or(|packages| {
                    let (package_name, _) = super::super::resolve::parse_package_specifier(spec);
                    packages.takes(&package_name, source_path)
                }) {
                required_package_file(spec, source_path)
            } else {
                required_file_an_import_misses(spec, source_path)
            };
            // `require()` of an ES module yields its namespace object (Node
            // 22's require(esm)). A default import would instead yield the
            // `export default` value: `@platformatic/globals` exports named
            // functions plus `export default getGlobal`, so a CommonJS
            // consumer's `require(..).getGlobal` read a property off the
            // function. A deferred spec too: the path registry runs an ES
            // module but holds no exports for it, so the shim returns this
            // binding (`__perry_cjs_require_deferred`'s `fallback`).
            let es_module = if edge.is_some() {
                None
            } else {
                resolved_require_path
                    .clone()
                    .filter(|target| is_es_module_target(target))
                    .or_else(|| required_es_module_file(spec, source_path))
            };
            // Keep the resolved target relative to the importing module.
            // Absolute node_modules imports are classified as ordinary
            // runtime JS by the general resolver because the original package
            // name (and therefore compilePackages opt-in) is no longer
            // visible there.
            let resolved_require_spec = resolved_require_path.as_deref().and_then(|path| {
                source_path
                    .parent()
                    .and_then(|module_dir| relative_import_specifier(module_dir, path))
            });
            let source_literal = if let Some(resolved) = resolved_require_spec {
                serde_json::to_string(&resolved).expect("CJS import specifier is JSON encodable")
            } else {
                format!("'{import_spec}'")
            };
            if let Some(target) = es_module {
                if resolved_require_path.is_some()
                    && published_package_file(spec, source_path).is_some_and(|published| {
                        super::required_esm::stands_for_module_exports(&target, &published)
                    })
                {
                    if !lazy_specs.contains(spec)
                        || resolve_compiled_require_target(spec, source_path, compile_packages)
                            .is_none()
                    {
                        return format!("import {local} from {source_literal};");
                    }
                    deferred_defaults.insert(spec.as_str());
                }
                return super::required_esm::import_statement(&target, local, &source_literal);
            }
            // A static edge reads the target's record binding; the default
            // binding stays for class identity and named re-exports.
            match edge {
                Some(i) => format!(
                    "import {local} from {source_literal};\nimport {{ {record} as __perry_cjs_rec_{i} }} from {source_literal};",
                    record = perry_hir::CJS_RECORD_EXPORT,
                ),
                None => format!("import {local} from {source_literal};"),
            }
        })
        .collect::<Vec<_>>()
        .join("\n");
    let imports = format!(
        "{support}\nimport {{ createRequire as {create_require} }} from 'node:module';\n{imports}",
        support = super::support::SUPPORT_IMPORT
    );

    let uses_deferred_helper = std::cell::Cell::new(false);
    // An UNRESOLVABLE specifier (`require('@opentelemetry/api')` with only
    // Next's vendored copy on disk) leaves its hoisted import binding as the
    // boolean TRUE sentinel at runtime. Node throws MODULE_NOT_FOUND at the
    // `require` call wherever it is: inside a `try` the catch loads a
    // fallback, outside one the error ends the program. Returning the
    // sentinel handed `true` to the program, which then failed far from the
    // cause. Guard such an entry with a throw, in and out of a `try` alike.
    // (A real module default-exporting a boolean would mis-trip the guard;
    // no such package shape has been observed.)
    let require_cases = require_specs
        .iter()
        .zip(import_local_names.iter())
        .enumerate()
        .map(|(i, (spec, local))| {
            if let Some(edge) = edge_fn[i] {
                let specifier =
                    serde_json::to_string(spec).expect("require specifier is JSON encodable");
                return format!(
                    "        case {specifier}: return __perry_require_static_{edge}();"
                );
            }
            if let Some((_target, logical_id)) = resolved_native_addon(source_path, spec, native_addon_paths) {
                let specifier =
                    serde_json::to_string(spec).expect("native addon specifier is JSON encodable");
                let logical_id = serde_json::to_string(&logical_id)
                    .expect("native addon logical id is JSON encodable");
                return format!(
                    "        case {specifier}: {{ const nativeModule = {{ exports: {{}} }}; process.dlopen(nativeModule, {logical_id}); return nativeModule.exports; }}"
                );
            }
            // Missing prefix-only packages must not read the unresolved import
            // placeholder: its canonical native name can still yield a namespace.
            if perry_hir::is_bare_prefix_only_builtin(spec)
                && source_path.parent().and_then(|dir| {
                    super::super::collect_modules::static_require_transform::resolve_static_require(
                        dir, spec, None,
                    )
                }).is_none()
            {
                return format!(
                    "        case '{spec}': throw __perry_cjs_require_error('error', 'MODULE_NOT_FOUND', \"Cannot find module '{spec}'\");"
                );
            }
            let resolved_target =
                resolve_compiled_require_target(spec, source_path, compile_packages);
            let link_child = resolved_target
                .as_ref()
                .map(|target| {
                    format!(
                        "__perry_cjs_link(module, __perry_cjs_c[{path:?}]); ",
                        path = perry_hir::source_remap::baked_path_of(target),
                    )
                })
                .unwrap_or_default();
            // Deferred targets must initialize even when they have no default
            // export getter (for example, a side-effect-only module). The path
            // registry owns initialization and cached exports independently of
            // the target's export shape, and preserves thrown exceptions here.
            let needs_runtime_record = lazy_specs.contains(spec);
            let runtime_require = if needs_runtime_record {
                resolved_target
                    .as_ref()
                    .map(|target| {
                        // A cyclic target reports the properties the cycle can
                        // read before they exist (#10178), in the shared helper.
                        let missing = if cyclic_specs.contains(spec) {
                            let names =
                                cyclic_missing_property_names(source, source_path, spec, target);
                            if names.is_empty() {
                                String::new()
                            } else {
                                format!(
                                    ", {}",
                                    serde_json::to_string(&names)
                                        .expect("property names are JSON encodable")
                                )
                            }
                        } else {
                            String::new()
                        };
                        let of_default = match deferred_defaults.contains(spec.as_str()) {
                            true if missing.is_empty() => ", undefined, true",
                            true => ", true",
                            false => "",
                        };
                        // #10754: the registry initializes the target whatever
                        // its export shape, but it only holds EXPORTS for a
                        // target that publishes them — which is every
                        // CJS-wrapped module and no other. A target with no
                        // CommonJS marker at all (`console.log('x')` and
                        // nothing else, the commonest polyfill/registration
                        // shape) is not CJS-wrapped, so it registers an
                        // initializer and never any exports: the registry runs
                        // its body and hands back `undefined` where Node hands
                        // back `{}`. `__perry_has_path_module` is the
                        // miss-vs-`undefined`-export discriminator (a real
                        // module may export `undefined`), and on a genuine miss
                        // the import binding is the value this arm returned
                        // before the target was deferred at all. The binding is
                        // read through a thunk because reading it can itself
                        // initialize the target.
                        //
                        // The registry call, its `try`/`finally`, the cycle
                        // warning and the child link live in one helper per
                        // module instead of being repeated in every case.
                        // `require` holds one case per specifier, and each
                        // inlined copy carried a returns-twice frame on wasm32:
                        // the sjlj lowering threads every value of every case
                        // through one dispatch loop, so the function grew with
                        // the square of the specifier count (17 MB for a 3 KB
                        // barrel module) and passed the 7.6 MB function size
                        // limit of wasmtime and wasm-tools.
                        uses_deferred_helper.set(true);
                        format!(
                            "const required = __perry_cjs_require_deferred({path:?}, () => {local}{missing}{of_default}); const __perry_rec = __perry_cjs_c[{path:?}]; if (__perry_rec !== undefined && __perry_rec.loaded === true) {local}__rec = __perry_rec; return required;",
                            path = perry_hir::source_remap::baked_path_of(target),
                            local = local,
                        )
                    })
            } else {
                None
            };
            let required_value = if builtin_requires.contains(spec) {
                format!("{link_child}return {local};")
            } else if needs_runtime_record {
                runtime_require.clone().unwrap_or_else(|| format!("return {local};"))
            } else if let Some(target) = resolved_target.as_ref() {
                // #11249: an eager import binding outlives require.cache
                // deletion and replacement. Read the live record, and use
                // the same cold re-evaluation path as a deferred require.
                // A closed program deletes no entry and has no loader; a JSON
                // file has no entry there, and its binding is the value.
                format!(
                    "const __perry_cached = __perry_cjs_c[{path:?}]; if (__perry_cached !== undefined) {{ __perry_cjs_link(module, __perry_cached); return __perry_cached.exports; }} if (__perry_cjs_open()) {{ if (__perry_has_path_module({path:?})) return __perry_cjs_reloader()({path:?}); }} return {local};",
                    path = perry_hir::source_remap::baked_path_of(target),
                )
            } else {
                format!("{link_child}return {local};")
            };
            if builtin_requires.contains(spec) {
                // A builtin binding is never the pruned-build TRUE sentinel.
                // The arm hands the namespace out as a value, which links its
                // whole surface: the body reads the binding instead
                // (`builtin_rewrites`), so only a call the rewrite left, or
                // `require` as a value (not closed), reaches the arm.
                if builtin_arms_live.contains(spec) {
                    format!("        case '{spec}': {{ {required_value} }}")
                } else {
                    format!(
                        "        case '{spec}': if (__perry_cjs_open()) {{ {required_value} }} throw __perry_cjs_require_error('error', 'MODULE_NOT_FOUND', \"Cannot find module '{spec}'\");"
                    )
                }
            } else if (require_site_in_try(source, spec)
                || require_target_missing(spec, source_path))
                && runtime_require.is_none()
            {
                format!(
                    "        case '{spec}': {{ if (typeof {local} === 'boolean') \
                     throw __perry_cjs_require_error('error', 'MODULE_NOT_FOUND', \
                     \"Cannot find module '{spec}'\"); {required_value} }}"
                )
            } else {
                if needs_runtime_record && runtime_require.is_some() {
                    // A repeat require must not re-enter the path registry.
                    // The registry call exists so a DEFERRED target initializes
                    // even with no default-export getter, but it is only needed
                    // until the target is loaded; after that it was costing a
                    // registry lookup, a `globalThis` write pair and a
                    // try/finally on EVERY call — 3.4x on a hot require.
                    //
                    // The RECORD is cached rather than the exports, and only
                    // once `loaded === true`, so a module that replaces
                    // `module.exports` after evaluation still reads through
                    // (matching Node), and a cyclic target mid-initialisation
                    // keeps going through the registry until it completes.
                    // Validate identity against the public cache on every hit:
                    // deletion and replacement revoke this saved record.
                    format!(
                        "        case '{spec}': {{ if ({local}__rec !== undefined && __perry_cjs_c[{path:?}] === {local}__rec) return {local}__rec.exports; {required_value} }}",
                        path = perry_hir::source_remap::baked_path_of(resolved_target.as_ref().unwrap()),
                    )
                } else if link_child.is_empty() {
                    format!("        case '{spec}': return {local};")
                } else {
                    format!(
                        "        case '{spec}': {{ {required_value} }}"
                    )
                }
            }
        })
        .collect::<Vec<_>>()
        .join("\n");
    // One memo slot per deferred specifier, declared in the factory so each
    // module INSTANCE gets its own (they are per-module state, not global).
    // Keep the loaded-record memo local; its hot path validates the record
    // against require.cache instead of re-entering the path registry.
    let lazy_cache_decls = require_specs
        .iter()
        .zip(import_local_names.iter())
        .zip(edge_targets.iter())
        .filter(|(_, edge)| edge.is_none())
        .map(|(pair, _)| pair)
        .filter(|(spec, _)| {
            // Only the specs that get the runtime-record arm ever assign a
            // slot; an unresolvable target keeps the plain binding return and
            // would otherwise carry a check nothing can ever satisfy.
            lazy_specs.contains(*spec)
                && resolve_compiled_require_target(spec, source_path, compile_packages).is_some()
        })
        .map(|(_, local)| format!("    var {local}__rec;"))
        .collect::<Vec<_>>()
        .join("\n");
    // The first, registry-backed require of a deferred target (see the case
    // above). `fallback` is a thunk: reading the import binding can initialize
    // the target, so it is read only when the registry has no such module. A JSON
    // file has no cache entry in a closed program: the registry's value stands.
    let deferred_helper = if uses_deferred_helper.get() {
        r#"    function __perry_cjs_require_deferred(path, fallback, missing, ofDefault) {
        const childBefore = __perry_cjs_c[path];
        __perry_cjs_set_pending(module);
        let required;
        try {
            required = __perry_require_path_module(path);
            const live = __perry_cjs_c[path];
            if (live !== undefined) required = live.exports;
            else if (__perry_has_path_module(path)) {
                if (__perry_cjs_open()) required = __perry_cjs_reloader()(path);
            }
        } finally {
            __perry_cjs_set_pending(undefined);
        }
        if (required === undefined && !__perry_has_path_module(path)) {
            required = fallback();
            if (ofDefault) required = required.default;
        }
        if (missing !== undefined && childBefore && childBefore.loaded === false && required != null && (typeof required === 'object' || typeof required === 'function')) {
            // #10178: this scan only nominates possible misses. __export helpers
            // and class statics can already be present on a replacement
            // module.exports. Check the returned value without invoking the
            // exported getter.
            for (let i = 0; i < missing.length; i++) {
                const property = missing[i];
                if (!(property in required)) globalThis.process?.emitWarning?.("Accessing non-existent property '" + property + "' of module exports inside circular dependency");
            }
        }
        __perry_cjs_link(module, __perry_cjs_c[path]);
        return required;
    }
"#
    } else {
        ""
    };
    // Heuristic: is any `require('<spec>')` call site lexically inside a
    // `try { … }` block? Reverse brace-depth scan from the call offset to
    // the nearest unmatched `{`, checking whether `try` precedes it.
    // String/comment contexts are not stripped — a false positive only
    // turns the silent sentinel into a (more Node-faithful) throw.
    /// Does a `require(spec)` from `source_path` name a module that is not on
    /// disk? Builtins and Perry's native modules are never missing. A false
    /// "missing" only keeps the call and its sentinel check; the resolver
    /// (`collect_modules`) still decides what the import binds.
    fn require_target_missing(spec: &str, source_path: &Path) -> bool {
        if perry_hir::is_native_module(spec)
            || perry_hir::is_node_builtin_module(spec.strip_prefix("node:").unwrap_or(spec))
        {
            return false;
        }
        source_path
            .parent()
            .and_then(|dir| {
                super::super::collect_modules::static_require_transform::resolve_static_require(
                    dir, spec, None,
                )
            })
            .is_none()
    }

    fn require_site_in_try(source: &str, spec: &str) -> bool {
        let needle_sq = format!("require('{}')", spec);
        let needle_dq = format!("require(\"{}\")", spec);
        let bytes = source.as_bytes();
        let mut search = 0usize;
        loop {
            let hit = source[search..]
                .find(&needle_sq)
                .or_else(|| source[search..].find(&needle_dq));
            let Some(rel) = hit else { return false };
            let at = search + rel;
            // Walk backwards to the nearest unmatched `{`, repeatedly: each
            // enclosing block is checked for a preceding `try`.
            let mut depth = 0i32;
            let mut i = at;
            while i > 0 {
                i -= 1;
                match bytes[i] {
                    b'}' => depth += 1,
                    b'{' => {
                        if depth > 0 {
                            depth -= 1;
                        } else {
                            // Enclosing block opener — does `try` precede it?
                            let mut j = i;
                            while j > 0
                                && (bytes[j - 1] == b' '
                                    || bytes[j - 1] == b'\t'
                                    || bytes[j - 1] == b'\r'
                                    || bytes[j - 1] == b'\n')
                            {
                                j -= 1;
                            }
                            if j >= 3
                                && &bytes[j - 3..j] == b"try"
                                && (j == 3 || !bytes[j - 4].is_ascii_alphanumeric())
                            {
                                return true;
                            }
                            // Keep walking outward (this block wasn't a try).
                        }
                    }
                    _ => {}
                }
            }
            search = at + 1;
        }
    }

    let require_resolve_cases = require_specs
        .iter()
        .filter_map(|spec| {
            // A loaded file's identity is its resolved filename, not the
            // original require spelling. Keep builtin and hosted-addon IDs,
            // but never claim that a missing optional file resolved.
            // The @parcel/watcher facade entry points stay native, so their
            // identity is the package id, as for their import above: resolving
            // them to watcher.node names a module whose body is intentionally
            // absent (#11252).
            let resolved = if builtin_requires.contains(spec)
                || is_watcher_facade(spec, compile_packages)
            {
                Some(spec.clone())
            } else {
                resolved_native_addon(source_path, spec, native_addon_paths)
                    .map(|(_, logical_id)| logical_id)
                    .or_else(|| {
                        source_path.parent().and_then(|module_dir| {
                            super::super::collect_modules::static_require_transform::resolve_static_require(
                                module_dir, spec, None,
                            )
                        }).map(|path| perry_hir::source_remap::baked_path_of(&path).into_owned())
                    })
                    .or_else(|| perry_hir::is_native_module_specifier(spec).then(|| spec.clone()))
            }?;
            Some(format!(
                "        if (specifier === {}) return {};",
                serde_json::to_string(spec).expect("specifier is JSON encodable"),
                serde_json::to_string(&resolved).expect("resolved specifier is JSON encodable")
            ))
        })
        .collect::<Vec<_>>()
        .join("\n");

    let mut named_exports = plain_exports.clone();

    for name in reexported {
        if !named_exports.contains(&name) {
            named_exports.push(name);
        }
    }

    // Issue #665: when the CJS body assigns `module.exports = <Ident>` and
    // `<Ident>` names a hoisted class, route the default export to the
    // hoisted class binding directly instead of through `_cjs`. The IIFE
    // still runs (side-effects and `exports.X = ...` keep their semantics),
    // but `import X from "pkg"` resolves to the hoisted class declaration
    // with all its methods on the prototype. Going through `_cjs` (whose
    // declaration is `const _cjs = (function(){...})()` and whose value
    // happens to be the class) loses class identity in HIR — instance
    // methods come back `undefined`. This is the `module.exports = Class`
    // + `extends` shape used by rate-limiter-flexible and most older
    // npm-published CJS classes.
    // A taken top-level `return` can skip the export, which a module-scope
    // binding would still surface.
    let default_export_identifier = extract_single_module_exports_assignment(source)
        .filter(|name| export_class_names.contains(name) && !body_function);

    // Issue #4933 — flat-emit a `module.exports = <Class>` module that we
    // could NOT hoist. The hoist refuses any class whose body references a
    // top-level `const`/`let`/`var` (#2310 — moving the class out of the
    // IIFE would sever its closure over that binding). For a default-export
    // class this is fatal: with the class trapped inside the IIFE, the
    // module's default becomes the opaque `_cjs` result, so compile.rs never
    // registers class identity. The consumer's `import StackUtils` then gets
    // a value whose static methods, `.prototype`, AND closure are all gone
    // (`StackUtils.nodeInternals` / `.prototype.clean` read `undefined`).
    //
    // The IIFE exists only to give the body a function scope (so a CJS
    // top-level `return` is legal). When the body has no top-level `return`
    // we can drop the IIFE entirely and run the body at ESM module scope:
    // the class becomes a real top-level declaration (`export default
    // StackUtils` resolves to it with full identity), every sibling binding
    // it closes over stays in scope, and statement order is preserved
    // verbatim. We only take this path for the case that is *currently
    // broken* (a top-level class that is the single `module.exports = X`
    // target but did not hoist), so working packages are unaffected.
    let flat_default_class = extract_single_module_exports_assignment(source).filter(|name| {
        !hoisted_class_names.contains(name) && top_level.declares_class(name) && !body_function
    });
    let flat = closed_flat || flat_default_class.is_some();

    // A named export whose name is a JS global-builtin VALUE (`Error`,
    // `TypeError`, `Object`, `Promise`, …) and is NOT declared as a module
    // binding in the body is the `module.exports = { Error: Error }` shape: the
    // KEY collides with a global the IIFE body references freely. Emitting
    // `export const Error = _cjs.Error;` puts a module-scope `Error` binding
    // ahead of the global, so the body's `Error` (e.g. bluebird errors.js
    // `inherits(SubError, Error)`) resolves to the `export const`, whose value
    // `_cjs.Error` is `undefined` until the IIFE returns — `Parent.prototype`
    // then threw `Cannot read properties of undefined (reading 'prototype')`.
    // For these, surface the export through a MANGLED module-scope binding and
    // re-export it under the original name (`const __cjsexp_Error = _cjs.Error;
    // export { __cjsexp_Error as Error };`). The value still surfaces for named
    // imports, but no `Error` binding shadows the global in the body.
    // Only a TOP-LEVEL declaration of the name (`function Error() {}` at module
    // scope) makes it a genuine module binding with no global to shadow. A
    // nested declaration (a bundled factory's `const Buffer =
    // require_safe_buffer().Buffer`) does not cover the free global references
    // elsewhere in the body (another factory's `typeof Buffer`), which an
    // `export const Buffer` would capture in its dead zone.
    let builtin_value_global_collision = |n: &str| -> bool {
        is_runtime_global_name(n) && !identifier_declared_at_top_level(source, n)
    };
    let export_snapshot = |n: &str| {
        if flat
            || builtin_value_global_collision(n)
            || hoisted_class_names.iter().any(|class| class == n)
            || hoisted_const_names.iter().any(|k| k == n)
        {
            // Flat emission keeps the original bindings at module scope, and
            // a hoisted class or literal-const copy is a module-scope binding
            // of the same name.
            // Alias all snapshots, including destructuring and multi-declarator
            // bindings the lexical scanner misses. Read the CJS property, which
            // can differ from the same-named original binding.
            format!("const __cjsexp_{n} = _cjs.{n};\nexport {{ __cjsexp_{n} as {n} }};")
        } else {
            format!("export const {n} = _cjs.{n};")
        }
    };

    // Issue #665 follow-up: detect `(?:module\.)?exports\.X = require('Y')`
    // patterns and forward them as direct ESM re-exports of `Y`'s default
    // export. This preserves class identity through index-file aggregators
    // (the rate-limiter-flexible / older-npm shape: an index.js whose only
    // body is a series of `module.exports.RateLimiterMemory =
    // require('./lib/RateLimiterMemory')` lines).
    //
    // Pre-fix the consumer's `import { RateLimiterMemory } from "pkg"` resolved
    // to `export const RateLimiterMemory = _cjs.RateLimiterMemory;` — a
    // runtime property read on the IIFE result. HIR can't see through that
    // read to the class declaration in the required file, so `new
    // RateLimiterMemory(...)` produced an empty object with no methods.
    //
    // Emitting `export { _req_N as RateLimiterMemory };` makes the named
    // export an alias of the default import from `./lib/RateLimiterMemory`,
    // and the compile.rs class propagation (Export::Named arm at
    // compile.rs:2505) walks default-import specifiers and forwards the
    // source module's "default"-keyed class into this module's exported_classes
    // under the aliased name. Class identity survives the indirection.
    // Union of two named-reexport shapes:
    //   (a) `exports.X = require('Y')` direct-assignment (the v0.5.808 fix).
    //   (b) `const X = require('./Y'); module.exports = { X, ... }` object-literal
    //       aggregation — the published shape of `rate-limiter-flexible/index.js`
    //       and many older npm packages (#665 latest comment). The aggregator's
    //       entries are shorthand `{ X }` or longhand `{ X: Y }`; for shorthand
    //       the exported name and the alias name coincide, for longhand we look
    //       up the RHS as a require alias and emit the export under the
    //       property name.
    let mut named_reexport_requires = named_requires.clone();
    for (name, spec) in object_literal_requires.iter().cloned() {
        if !named_reexport_requires.iter().any(|(n, _)| *n == name) {
            named_reexport_requires.push((name, spec));
        }
    }
    let direct_named_reexports = if named_reexport_requires.is_empty() {
        String::new()
    } else {
        named_reexport_requires
            .iter()
            .filter_map(|(name, spec)| {
                if dead_specs.contains(spec) {
                    // A branch that runs can still write the same name.
                    return Some(export_snapshot(name));
                }
                let n = require_specs.iter().position(|s| s == spec)?;
                if lazy_specs.contains(spec) {
                    // A conditional require's export is the actual CommonJS
                    // property: forwarding its import would bypass the branch.
                    Some(export_snapshot(name))
                } else {
                    Some(format!(
                        "export {{ {} as {} }};",
                        import_local_names[n], name
                    ))
                }
            })
            .collect::<Vec<_>>()
            .join("\n")
    };
    let named_reexport_names: Vec<String> = named_reexport_requires
        .iter()
        .map(|(n, _)| n.clone())
        .collect();

    // A hoisted class surfaces as a direct binding (`export { X }`, keeping
    // class identity for the consumer) only under an export key the module
    // actually writes, and only when every write of that key stores the class
    // binding itself (`exports.X = X`) and the binding is never reassigned.
    // A namespace holds exactly the module's exports: a hoisted class the
    // module keeps private is no export, and a key holding another value
    // (`exports.X = wrap(X)`) is read from `module.exports` like any other.
    let direct_class_names: Vec<&String> = export_class_names
        .iter()
        .filter(|n| named_exports.contains(n) && !named_reexport_names.contains(n))
        .filter(|n| export_key_is_own_binding(source, n) && !identifier_is_reassigned(source, n))
        .filter(|_| !body_function)
        .collect();
    let direct_class_exports = direct_class_names
        .iter()
        .map(|n| format!("export {{ {n} }};"))
        .collect::<Vec<_>>()
        .join("\n");
    // Names importers ask of a module whose `module.exports` value the source
    // does not spell out (`CompilationContext::cjs_demanded_exports`): each
    // is a snapshot of that property once the body has run, as for the
    // names read from the source.
    for name in demanded_exports.into_iter().flatten() {
        if !is_js_reserved_word(name)
            && is_identifier_name(name)
            && !named_exports.contains(name)
            && !export_class_names.contains(name)
            && !named_reexport_names.contains(name)
        {
            named_exports.push(name.clone());
        }
    }

    let named_export_decls = named_exports
        .iter()
        .filter(|n| !direct_class_names.contains(n))
        .filter(|n| !named_reexport_names.contains(n))
        .map(|n| export_snapshot(n))
        .collect::<Vec<_>>()
        .join("\n");

    // Refs #488 drizzle-sqlite: cross-file class inheritance bug.
    // The hoisted class block runs at module scope (so consumers can
    // `import { X } from "pkg"` and resolve to the real class), but the
    // class body's `extends import_foo.Bar` / `static [import_baz.key] = …`
    // references rely on the `var import_foo = require("./foo.cjs");`
    // bindings that the original CJS source declares INSIDE the IIFE.
    // Hoisting alone leaves `import_foo` undefined at the hoisted-class
    // location, so the runtime sees `extends undefined.Bar` and the
    // resulting class has no parent — every inherited method (drizzle's
    // `ColumnBuilder.setName`, etc.) reads `undefined` on instances.
    //
    // Fix: surface each `var import_X = require("Y")` as a module-scope
    // alias `const import_X = _req_N;` BEFORE the hoisted class block.
    // We ALSO blank the original `var import_X = require(...)` inside the
    // IIFE body so it doesn't shadow the module-scope alias when the IIFE
    // evaluates — perry's resolver hits the inner `var` first under
    // function scope and the hoisted class loses its parent again
    // otherwise. The IIFE body's existing `import_X.Y` references still
    // resolve via the outer `const import_X` through closure scope, so
    // non-hoisted code paths are unaffected.
    let (import_aliases, alias_strip_ranges) = if hoisted_class_block.is_empty() {
        // No hoisted classes: we don't need to surface module-scope `const
        // alias = _req_N;` lines (body references resolve to the imports via
        // closure), but we MUST still blank any adopted-alias `const alias =
        // require(spec)` lines so they don't shadow the hoisted import (#1721).
        (String::new(), adopted_alias_strip_ranges)
    } else {
        let aliases: Vec<_> = (raw_aliases.iter())
            .filter(|(alias, spec, _)| is_surfaced(alias, spec))
            .cloned()
            .collect();
        let lines = aliases
            .iter()
            .filter_map(|(alias, spec, _range)| {
                let idx = require_specs.iter().position(|s| s == spec)?;
                // When the alias is already the spec's import local name
                // (Issue #665 third pass: we renamed `_req_N` → alias upstream
                // so class-identity propagation works), the const would
                // redeclare the import — skip. Otherwise emit the const so
                // subsequent aliases of the same spec keep their binding.
                if import_local_names[idx] == *alias {
                    None
                } else {
                    Some(format!("const {} = {};", alias, import_local_names[idx]))
                }
            })
            .collect::<Vec<_>>()
            .join("\n");
        let ranges = aliases
            .into_iter()
            .map(|(_, _, range)| range)
            .collect::<Vec<_>>();
        (lines, ranges)
    };

    // Start from the source (with hoisted classes already blanked when there
    // are any), then blank the `<kw> alias = require(...)` lines collected in
    // `alias_strip_ranges` so they don't shadow the module-scope import/alias
    // when the IIFE runs. Applies in both cases now: with classes it strips the
    // surfaced aliases (#665), without classes it strips adopted aliases (#1721).
    let blanked_alias_ranges = alias_strip_ranges.clone();
    let body_for_iife = {
        let mut s = if hoisted_class_block.is_empty() {
            source.to_string()
        } else {
            source_without_hoists
        };
        for (start, end) in alias_strip_ranges.into_iter().rev() {
            let original = &source[start..end];
            let blanked: String = original
                .chars()
                .map(|c| if c == '\n' { '\n' } else { ' ' })
                .collect();
            s.replace_range(start..end, &blanked);
        }
        s
    };
    // Static edges in the body (design CJS_LINK §2.2). Each literal call of
    // the wrapper's own `require` naming a compiled CommonJS module becomes
    // its edge; a blanked alias declaration (its binding is the hoisted
    // import) becomes the edge as a statement, where the declaration ran.
    // Only text the body still holds verbatim is rewritten, and newlines are
    // kept, so original-line mapping (#5247) is unchanged.
    let body_for_iife = {
        let mut edits: Vec<(usize, usize, String)> = Vec::new();
        for (start, end, spec) in &require_sites.calls {
            if let Some(i) = edge_index(spec) {
                if body_for_iife.get(*start..*end) == source.get(*start..*end) {
                    edits.push((*start, *end, format!("__perry_require_static_{i}()")));
                }
            } else if dead_specs.contains(spec)
                && body_for_iife.get(*start..*end) == source.get(*start..*end)
            {
                let spec = serde_json::to_string(spec).expect("specifier is JSON encodable");
                let newlines = "\n".repeat(source[*start..*end].matches('\n').count());
                let call = format!("__perry_cjs_dead_require({spec}{newlines})");
                edits.push((*start, *end, call));
            }
        }
        for (start, end, local) in &builtin_rewrites {
            if body_for_iife.get(*start..*end) == source.get(*start..*end) {
                edits.push((*start, *end, local.clone()));
            }
        }
        for (start, end) in &blanked_alias_ranges {
            let Some(i) = raw_aliases
                .iter()
                .find(|(_, _, range)| range == &(*start, *end))
                .and_then(|(_, spec, _)| edge_index(spec))
            else {
                continue;
            };
            let at = start + (source[*start..*end].len() - source[*start..*end].trim_start().len());
            let newlines: String = body_for_iife[at..*end]
                .chars()
                .filter(|c| *c == '\n')
                .collect();
            edits.push((at, *end, format!("__perry_require_static_{i}();{newlines}")));
        }
        edits.sort_by_key(|(start, _, _)| std::cmp::Reverse(*start));
        let mut body = body_for_iife;
        for (start, end, text) in edits {
            body.replace_range(start..end, &text);
        }
        body
    };
    // Rule CJS-END (`end_exports`): the inert statements before the body's
    // top-level `module.exports = E;` and `E` run before the record's birth,
    // which takes `E` as its `exports`; the body keeps blanks (newlines kept,
    // one space per byte, so original-line mapping #5247 is unchanged). Only
    // a body that still holds that prefix verbatim.
    let end_exports = if is_entry_module || flat_default_class.is_some() {
        None
    } else {
        super::end_exports::end_exports(source, source_path)
    }
    .filter(|e| body_for_iife.get(..e.stmt.1) == source.get(..e.stmt.1));
    let (body_for_iife, end_prelude) = match &end_exports {
        Some(e) => {
            let blanked: String = source[e.window.0..e.stmt.1]
                .chars()
                .map(|c| {
                    if c == '\n' {
                        "\n".to_string()
                    } else {
                        " ".repeat(c.len_utf8())
                    }
                })
                .collect();
            let mut body = body_for_iife;
            body.replace_range(e.window.0..e.stmt.1, &blanked);
            let prelude = format!(
                "    // Rule CJS-END: the body's inert statements before its\n    // `module.exports = E;`, then E, which the record is born with.\n{}\n    const __perry_cjs_end = ({});\n",
                &source[e.window.0..e.window.1],
                &source[e.value.0..e.value.1]
            );
            (body, prelude)
        }
        None => (body_for_iife, String::new()),
    };

    let default_export_decl = match flat_default_class
        .as_ref()
        .or(default_export_identifier.as_ref())
    {
        Some(name) => format!("export default {};", name),
        None => "export default _cjs;".to_string(),
    };

    // #4872: ESM `export * from` declarations for every `__exportStar`
    // call detected above. A JSON file has no names to declare.
    let export_star_decls = export_star_specs
        .iter()
        .filter(|spec| required_file_an_import_misses(spec, source_path).is_none())
        .map(|spec| format!("export * from '{}';", spec))
        .collect::<Vec<_>>()
        .join("\n");

    // #3527 / #4933: the CommonJS runtime preamble (`module` / `exports` /
    // `require` shims). Built once and shared by the IIFE wrap and the flat
    // (#4933) emission so the two paths can never drift. The 4-space indent is
    // written for the in-IIFE position; at module scope (flat) it is purely
    // cosmetic. Embedding `{cjs_preamble}` reproduces the historical IIFE text
    // byte-for-byte.
    // Debug-quoted absolute dir of this module, the starting point for the
    // require.resolve node_modules subpath fallback.
    let module_dir = source_path
        .parent()
        .map(|p| perry_hir::source_remap::baked_path_of(p).into_owned())
        .unwrap_or_default();
    let module_dir_literal = format!("{module_dir:?}");
    let node_modules_literal = format!(
        "{:?}",
        perry_hir::source_remap::baked_child(&module_dir, "node_modules")
    );
    let module_path_literal = format!("{:?}", perry_hir::source_remap::baked_path_of(source_path));
    let module_filename_literal = module_path_literal.clone();
    // The factory a reload after `delete require.cache[...]` runs again. It
    // goes to the runtime's path entry with the partial publication: never a
    // property, so user code cannot read (or stringify) it, and its text (the
    // whole module) is not retained for it. The flat emission (#4933) has no
    // factory.
    let cjs_factory_value = if flat {
        "undefined"
    } else {
        "__perry_cjs_factory"
    };
    // The born `exports` object: an object whose keys are the names this
    // module itself assigns (`exports.X = ...`), each absent until assigned,
    // so every such read and the export snapshots are slots of its layout.
    // It is the contract of this object only: a module that replaces
    // `module.exports` publishes whatever it assigned instead. A name only
    // `Object.defineProperty` writes is no slot of it
    // (`extract_stored_exports_from_source`).
    let exports_init = if end_exports.is_some() {
        "__perry_cjs_end".to_string()
    } else {
        let stored = super::extract_exports::extract_initial_object_exports(source);
        let mut keys: Vec<&str> = Vec::new();
        for name in plain_exports.iter().filter(|name| stored.contains(name)) {
            let ok = !name.is_empty()
                && name.len() <= 64
                && name != "__proto__"
                && name != "constructor"
                && !name.bytes().all(|b| b.is_ascii_digit());
            if ok && !keys.contains(&name.as_str()) {
                keys.push(name);
            }
        }
        if keys.is_empty() {
            "{}".to_string()
        } else {
            let list: Vec<String> = keys
                .iter()
                .map(|k| serde_json::to_string(k).expect("export name is JSON encodable"))
                .collect();
            format!("__perry_declared_keys_object({})", list.join(", "))
        }
    };
    // #10735: `require.main` is the process ENTRY module's record, `module`
    // there and that same record everywhere else (or `undefined` for an ESM
    // entry). The support module (`perry:cjs`, imported first by every wrapped
    // module) births it before any CommonJS body runs, so a dependency that
    // reads `require.main` before the entry's own preamble sees the same
    // object the entry then fills in place.
    let require_main_stmt = if is_entry_module {
        "require.main = module;"
    } else {
        "require.main = __perry_cjs_main;"
    };
    // The record: Node's keys plus the `__perry_cjs_record` marker, in one
    // literal, so it is born with its final layout (a closed-shape class the
    // compiler lays out; `cjs_scaffolding.rs`'s `record_binding` matches it).
    // The entry fills the support module's main record in place instead,
    // field by field: its identity is what dependencies already hold.
    let cjs_module_init_stmt = if is_entry_module {
        format!(
            r#"const __cjs_module = __perry_cjs_main;
    __cjs_module.exports = {exports_init};
    __cjs_module.__perry_cjs_record = true;
    __cjs_module.id = {module_filename_literal};
    __cjs_module.path = {module_dir_literal};
    __cjs_module.filename = {module_filename_literal};
    __cjs_module.loaded = false;
    __cjs_module.children = [];
    __cjs_module.parent = undefined;
    __cjs_module.paths = [{node_modules_literal}];
    __cjs_module.require = undefined;"#
        )
    } else {
        format!(
            r#"const __cjs_module = {{
        exports: {exports_init},
        __perry_cjs_record: true,
        id: {module_filename_literal},
        path: {module_dir_literal},
        filename: {module_filename_literal},
        loaded: false,
        children: [],
        parent: undefined,
        paths: [{node_modules_literal}],
        require: undefined
    }};"#
        )
    };
    // `module.parent` is Node's requiring module from before the body runs.
    // The parent link of an edge runs after the target's init, so a module
    // that reads `module.parent` takes it from the requirer's handoff, which
    // that requirer's edge gives it (`parent_sensitive_require_specs` is the
    // same test). A program that is not closed hands it over for every
    // module, as the runtime's path loader also does.
    let take_parent = if source.contains("module.parent") {
        "    __cjs_module.parent = __perry_cjs_take_pending();"
    } else {
        "    if (__perry_cjs_open()) {\n        __cjs_module.parent = __perry_cjs_take_pending();\n    }"
    };
    // Module scope: the record binding (a `var`: a requiring module reads it
    // before evaluation in a program that is not closed), the cold-path
    // loader, and one link
    // flag and one edge per (this module, target) pair (design CJS_LINK
    // §2.2). Nothing here allocates at startup; the edges are functions of
    // the module, not closures of the factory, and the module scope holds no
    // mutable binding for them (a module binding written from a function
    // costs every per-unit solve). A reload (cold: after a cache deletion)
    // is the program's one loader (`perry:cjs` `loader()`) called by the
    // edge with its literal path, this module pending as the parent, so the
    // new record's parent is this module and the facts keep the path.
    let mut cjs_link_decls = format!(
        r#"export var {record};
"#,
        record = perry_hir::CJS_RECORD_EXPORT,
    );
    if !dead_specs.is_empty() {
        // Not the wrapper's `require`: its computed-path arm can reach every
        // module, which the facts would then have to assume here.
        cjs_link_decls.push_str(
            "function __perry_cjs_dead_require(specifier) { throw __perry_cjs_require_error('error', 'MODULE_NOT_FOUND', \"Cannot find module '\" + specifier + \"'\"); }\n",
        );
    }
    for (i, (spec, target)) in require_specs.iter().zip(edge_targets.iter()).enumerate() {
        let Some(target) = target else { continue };
        if edge_fn[i] != Some(i) {
            continue;
        }
        let path = format!("{:?}", perry_hir::source_remap::baked_path_of(target));
        // #10178: a cyclic target still initialising reports the properties
        // the cycle can read before they exist.
        let names = if cyclic_specs.contains(spec) {
            cyclic_missing_property_names(source, source_path, spec, target)
        } else {
            Vec::new()
        };
        let warn = |record: &str| {
            if names.is_empty() {
                String::new()
            } else {
                format!(
                    "if ({record}.loaded === false) {{ const required = {record}.exports; if (required != null && (typeof required === 'object' || typeof required === 'function')) for (const property of {}) if (!(property in required)) globalThis.process?.emitWarning?.(\"Accessing non-existent property '\" + property + \"' of module exports inside circular dependency\"); }} ",
                    serde_json::to_string(&names).expect("property names are JSON encodable")
                )
            }
        };
        let handoff_init = format!(
            "__perry_cjs_set_pending(__perry_cjs_record);\n        let record;\n        try {{ record = __perry_cjs_init(__perry_cjs_rec_{i}); }} finally {{ __perry_cjs_set_pending(undefined); }}"
        );
        // Only a target that reads `module.parent` in its body needs the
        // parent before its evaluation (the handoff); any other gets it from
        // the link after, as an eagerly evaluated target always did.
        let edge_init = if parent_sensitive_specs.contains(spec) {
            handoff_init
        } else {
            format!("const record = __perry_cjs_init(__perry_cjs_rec_{i});")
        };
        let (warn_cached, warn_record) = (warn("cached"), warn("record"));
        let link_cached = if scan_links {
            "__perry_cjs_link(__perry_cjs_record, cached);"
        } else {
            "if (cached.parent === undefined) cached.parent = __perry_cjs_record; __perry_cjs_record.children.push(cached);"
        };
        let _ = write!(
            cjs_link_decls,
            r#"let __perry_cjs_lk_{i} = false;
function __perry_require_static_{i}() {{
    if (__perry_cjs_open()) {{
        // Not closed: the cache entry is the link (a deletion or replacement
        // is visible) and a deleted entry re-runs the module. The flag says
        // this edge linked the record it found (what Node's updateChildren
        // scan finds): after the first call, one byte test. A reload through
        // this edge links the new record; a reload through another requirer
        // leaves this flag set, so this module's `children` keeps the record
        // it linked where Node's scan would add the new one: the one
        // inexactness, in a program that is not closed and reloads. (A record
        // held in a module binding written here would be exact, and costs
        // every per-unit solve of the program.)
        const cached = __perry_cjs_cache[{path}];
        if (cached !== undefined) {{
            if (__perry_cjs_lk_{i} === false) {{ __perry_cjs_lk_{i} = true; {link_cached} }}
            {warn_cached}return cached.exports;
        }}
        // Evaluated before (its record binding is set) and its entry is gone:
        // Node re-runs it with this module as its parent (the pending
        // record its wrapper takes, set and cleared around the call) through
        // the program's one loader, called here with this edge's literal
        // path, and this edge links the new record. A `var`, so the read
        // before evaluation is `undefined`, with no lookup in the path
        // registry.
        if (__perry_cjs_rec_{i} !== undefined) {{
            __perry_cjs_set_pending(__perry_cjs_record);
            let required;
            try {{ required = __perry_cjs_loader()({path}); }} finally {{ __perry_cjs_set_pending(undefined); }}
            const fresh = __perry_cjs_cache[{path}];
            if (fresh !== undefined) {{ __perry_cjs_lk_{i} = true; __perry_cjs_link(__perry_cjs_record, fresh); }}
            return required;
        }}
        {edge_init}
        if (__perry_cjs_lk_{i} === false) {{
            __perry_cjs_lk_{i} = true;
            if (record.parent === undefined) record.parent = __perry_cjs_record;
            __perry_cjs_record.children.push(record);
        }}
        {warn_record}return record.exports;
    }} else {{
        {edge_init}
        if (__perry_cjs_lk_{i} === false) {{
            __perry_cjs_lk_{i} = true;
            if (record.parent === undefined) record.parent = __perry_cjs_record;
            __perry_cjs_record.children.push(record);
        }}
        {warn_record}return record.exports;
    }}
}}
"#
        );
    }
    // Hoisted require helpers capture private factory cells whose entry value
    // is undefined. Lexical TDZ preallocations would block factory outlining.
    let cjs_preamble = format!(
        r#"    // #3527: `module`/`exports` are reassignable `var`s (mirroring Node, where
    // they are wrapper-function parameters), so CJS bodies that do
    // `var module = X` / `module = X` / `exports = X` — e.g. iconv-lite's
    // `for (...) {{ var module = modules[i]; mergeModules(exports, module); }}`
    // — rebind the local instead of colliding with a `const`. The stable
    // `__cjs_module` is what the module actually exports, read back at the end;
    // a body reassigning its local `module` can't clobber it (Node holds the
    // real module ref the same way), so named/default-export resolution stays
    // correct regardless of what the body does to its `module` local.
    // #6769: the Node `Module` record surface. Set before user code so a
    // recursive load of this module observes the same shape Node exposes.
    {cjs_module_init_stmt}
    // The module's record binding: what a static edge of a requiring module
    // reads, from before the body, so a cycle sees the partial record.
    __perry_cjs_record = __cjs_module;
{take_parent}
    if (__perry_cjs_open()) {{
        // Node populates `module.parent` before the body evaluates, so link
        // it here rather than at the tail's registry publication.
        __perry_link_path_module_parent(__cjs_module);
        // Publish the record before user code, just as at final publication.
        // #10178: esbuild replaces module.exports before requiring its peer.
        // Holding the initial empty object loses that replacement at
        // re-entry; the runtime's record unwrap reads the current exports.
        // Only a program that can require by path or reload (not closed)
        // has a path registry; the factory is held by nobody otherwise.
        __perry_register_path_module_partial({module_path_literal}, __cjs_module, {cjs_factory_value});
    }}
    var module = __cjs_module;
    var exports = __cjs_module.exports;
    // The program's `require.cache` (the support module's object, whose keys
    // are the graph's module paths): this module's key is a slot.
    var __perry_cjs_c = __perry_cjs_cache;
    __perry_cjs_c[{module_filename_literal}] = __cjs_module;
{lazy_cache_decls}
    // This module's own loader for the cold paths of `require` (a computed
    // specifier outside the graph, relative to this module), created on
    // first use: `createRequire` costs ~117k instructions. Only a program
    // that is not closed can compute a specifier or reload.
    var __perry_cjs_reload_require;
    function __perry_cjs_reloader() {{
        if (__perry_cjs_open()) {{
            if (__perry_cjs_reload_require === undefined) __perry_cjs_reload_require = {create_require}({module_filename_literal});
            return __perry_cjs_reload_require;
        }} else {{
            throw __perry_cjs_require_error('error', 'ERR_PERRY_CJS_CLOSED', 'a closed program has no CommonJS loader');
        }}
    }}
{deferred_helper}    function require(specifier) {{
        if (typeof specifier !== 'string') throw __perry_cjs_require_error('type', 'ERR_INVALID_ARG_TYPE', 'The "id" argument must be of type string.');
        if (specifier === '') throw __perry_cjs_require_error('type', 'ERR_INVALID_ARG_VALUE', 'The argument "id" must be a non-empty string.');
        // A switch on the specifier (ECMA-262 14.12.4: the first case whose
        // value is strictly equal), so a call with one literal specifier runs
        // only its own case (wpfacts rule M1, `switch_param_runs`). Every
        // case leaves; a closed program's gated builtin case throws as the
        // default does.
        switch (specifier) {{
{require_cases}
        default:
        // A specifier no case above resolved: builtins, native addons, a
        // compiled module reached by a computed path, a `.json` file, a
        // package outside the graph (`perry:cjs`'s `requireComputed`).
        // A closed program has no computed require and no reload (design
        // CJS_LINK §2.5): no loader surface is linked for it.
        if (__perry_cjs_open()) {{
            return __perry_cjs_require_computed(specifier, {module_dir_literal}, __perry_cjs_reloader);
        }} else {{
            throw __perry_cjs_require_error('error', 'MODULE_NOT_FOUND', "Cannot find module '" + specifier + "'");
        }}
        }}
    }}
    // No `defineProperty(require, 'name', ...)`: a `function require(...)`
    // declaration already carries exactly
    // {{value:'require', writable:false, enumerable:false, configurable:true}},
    // verified identical in Node 26 and Perry. The redundant install also gave
    // the require object OBJ_FLAG_HAS_DESCRIPTORS, which pushed every later
    // `require.resolve = ...` / `require.cache = ...` assignment onto the
    // descriptor-bearing store path (#10287) in every CommonJS module.
    const __perry_cjs_resolve = function resolve(specifier, options) {{
        if (typeof specifier !== 'string') throw __perry_cjs_require_error('type', 'ERR_INVALID_ARG_TYPE', 'The "request" argument must be of type string.');
{require_resolve_cases}
        // `require.resolve` is reachable only through `require` as a value,
        // which a closed program does not have.
        if (__perry_cjs_open()) {{
            if (__perry_is_builtin(specifier)) return specifier;
            var __perry_nm_resolved = __perry_require_resolve_node_modules({module_dir_literal}, specifier);
            if (__perry_nm_resolved !== undefined) return __perry_nm_resolved;
        }}
        throw __perry_cjs_require_error('error', 'MODULE_NOT_FOUND', 'Cannot find module ' + specifier);
    }};
    __perry_cjs_resolve.paths = function paths(specifier) {{
        if (typeof specifier !== 'string') throw __perry_cjs_require_error('type', 'ERR_INVALID_ARG_TYPE', 'The "request" argument must be of type string.');
        return null;
    }};
    require.resolve = __perry_cjs_resolve;
    // `cache`, `extensions` and `main` are the program's (`perry:cjs`): Node's
    // loader reads `Module._cache`, never this property, so reassigning
    // `require.cache` does not redirect loading.
    require.cache = __perry_cjs_c;
    require.extensions = __perry_cjs_extensions;
    {require_main_stmt}"#
    );
    let cjs_preamble = format!(
        "{cjs_preamble}\n    module.require = function moduleRequire(specifier) {{ return require(specifier); }};"
    );

    // Node calls the module function on `module.exports`. A file that reads
    // that `this` gets it as a binding (`perry_hir::lower::CJS_THIS`).
    let cjs_preamble = if require_sites.top_level_this.read {
        format!(
            "{cjs_preamble}\n    const {} = __cjs_module.exports;",
            perry_hir::lower::CJS_THIS
        )
    } else {
        cjs_preamble
    };

    // Wall 54: self-register this compiled module's exports under its absolute
    // source path so a runtime `require(absolutePath.js)` (turbopack/Next.js
    // page+chunk loading) resolves to it. Reuse the exact literal used for the
    // partial publication above so both registry operations have one key.
    // #6769: the FINAL publication is the module RECORD, not bare exports —
    // the runtime unwraps `.exports` for generated `require` sites and keeps
    // the record for `node:module`'s cache/parent/children surface.
    let path_register = format!(
        "__cjs_module.loaded = true; if (__perry_cjs_open()) {{ __perry_register_path_module({module_path_literal}, __cjs_module); }}"
    );
    // E3 (`flat::body_collides`): the flat body must not declare a name the
    // module scope binds or reads outside it.
    if closed_flat
        && super::flat::body_collides(
            &body_for_iife,
            &format!("{imports}\n{cjs_link_decls}\n{import_aliases}"),
            source_path,
        )
    {
        return None;
    }
    let wrapped = if flat {
        // Issue #4933 / R-CJS-FLAT — flat emission. Drop the IIFE and run the
        // CommonJS body at ESM module scope: its top-level declarations are
        // module bindings, so `module.exports = <Class>` resolves to a real
        // top-level class declaration and the consumer's default import keeps
        // full class identity (statics, `.prototype`, and the closure over
        // sibling top-level bindings). `{hoisted_class_block}` carries the
        // classes the hoist took; every other class stays in
        // `{body_for_iife}` and lands at module scope here unchanged. The
        // CJS-END prelude, when the rule applies, runs before the preamble
        // as in the factory.
        format!(
            r#"{imports}
{cjs_link_decls}
{import_aliases}
{hoisted_class_block}
{end_prelude}{cjs_preamble}

{body_for_iife}

const _cjs = __cjs_module.exports;
{path_register}
{default_export_decl}
{direct_class_exports}
{direct_named_reexports}
{named_export_decls}
{export_star_decls}
"#
        )
    } else {
        // A top-level `return` leaves only the body, as from Node's module
        // wrapper: the factory still publishes `module.exports`. The arrow
        // keeps the factory's `this` and `arguments`, and takes the wrapper
        // bindings as parameters, so a body `var module;` keeps their value.
        // The path bindings are parameters only where the body redeclares
        // one: every other read of them folds to a literal.
        let (body_open, body_close) = if body_function {
            let paths = if redeclares_paths {
                ", __dirname, __filename"
            } else {
                ""
            };
            (
                format!("((module, exports, require{paths}) => {{"),
                format!("\n}})(module, exports, require{paths});"),
            )
        } else {
            (String::new(), String::new())
        };
        format!(
            r#"{imports}
{cjs_link_decls}
{import_aliases}
{hoisted_class_block}
const _cjs = (function() {{
function __perry_cjs_factory() {{
{end_prelude}{cjs_preamble}

    {body_open}{body_for_iife}{body_close}

    {path_register}
    return __cjs_module.exports;
}}
return __perry_cjs_factory();
}})();

{default_export_decl}
{direct_class_exports}
{direct_named_reexports}
{named_export_decls}
{export_star_decls}
"#
        )
    };
    // #5247: locate the original body within the wrapped output so callers can
    // translate a wrapped-coordinate byte offset back to original coordinates.
    // `body_for_iife` is interpolated verbatim into `wrapped`, so the first
    // occurrence is its start. Empty body → no mapping.
    let body_offset = if body_for_iife.is_empty() {
        None
    } else {
        wrapped.find(body_for_iife.as_str())
    };
    Some((wrapped, body_offset))
}

/// `require_specs`: `extract_require_specifiers` of the module source.
fn cyclic_require_specs(
    require_specs: &[String],
    source_path: &Path,
) -> std::collections::HashSet<String> {
    let source_key = source_path
        .ask_canonicalize()
        .unwrap_or_else(|_| source_path.to_path_buf());
    // Files whose whole require closure a search for an earlier specifier
    // explored without reaching this module. A later search that meets one
    // cannot reach the module through it, so each file is read and scanned
    // at most once per module instead of once per specifier.
    let mut unreachable = std::collections::HashSet::new();
    require_specs
        .iter()
        .filter(|specifier| {
            let Some(target) =
                super::super::resolve::resolve_relative_require_path(specifier, source_path)
            else {
                return false;
            };
            let mut visited = std::collections::HashSet::new();
            let reaches = require_graph_reaches(&target, &source_key, &mut visited, &unreachable);
            if !reaches {
                // A search that returned false explored every file it
                // visited completely: none of them reaches the module.
                unreachable.extend(visited);
            }
            reaches
        })
        .cloned()
        .collect()
}

/// `require_specs`: `extract_require_specifiers` of the module source.
fn parent_sensitive_require_specs(
    require_specs: &[String],
    source_path: &Path,
) -> std::collections::HashSet<String> {
    require_specs
        .iter()
        .filter(|specifier| {
            super::super::resolve::resolve_relative_require_path(specifier, source_path)
                .and_then(|target| reads::read_to_string(target).ok())
                .is_some_and(|dependency| dependency.contains("module.parent"))
        })
        .cloned()
        .collect()
}

fn cyclic_missing_property_names(
    source: &str,
    source_path: &Path,
    specifier: &str,
    target_path: &Path,
) -> Vec<String> {
    let aliases: Vec<String> = extract_require_aliases_with_ranges(source)
        .into_iter()
        .filter(|(_, required, _)| required == specifier)
        .map(|(alias, _, _)| alias)
        .collect();
    if aliases.is_empty() {
        return Vec::new();
    }
    let Ok(target_source) = reads::read_to_string(target_path) else {
        return Vec::new();
    };
    let cycle_at = extract_require_specifiers(&target_source)
        .into_iter()
        .filter(|required| {
            super::super::resolve::resolve_relative_require_path(required, target_path).is_some_and(
                |resolved| {
                    resolved.ask_canonicalize().unwrap_or(resolved)
                        == source_path
                            .ask_canonicalize()
                            .unwrap_or_else(|_| source_path.to_path_buf())
                },
            )
        })
        .filter_map(|required| {
            let single = format!("require('{required}')");
            let double = format!("require(\"{required}\")");
            target_source
                .find(&single)
                .or_else(|| target_source.find(&double))
        })
        .min()
        .unwrap_or(target_source.len());
    let assigned_before = perry_perex::tooling::Regex::new(
        r#"(?:^|[^A-Za-z0-9_$])(?:exports|module\.exports)\.([A-Za-z_$][A-Za-z0-9_$]*)\s*="#,
    )
    .expect("CJS export assignment regex")
    .captures_iter(&target_source[..cycle_at])
    .filter_map(|capture| capture.get(1).map(|name| name.as_str().to_string()))
    .collect::<std::collections::HashSet<_>>();
    let masked_source = super::detect::strip_comments_and_strings(source);
    let mut candidate_sites = Vec::new();
    for alias in aliases {
        let access = perry_perex::tooling::Regex::new(&format!(
            r#"(?:^|[^A-Za-z0-9_$]){}\.([A-Za-z_$][A-Za-z0-9_$]*)"#,
            perry_perex::tooling::escape(&alias)
        ))
        .expect("CJS cyclic alias access regex");
        for capture in access.captures_iter(&masked_source) {
            if let Some(property) = capture.get(1).map(|name| name.as_str())
                && !assigned_before.contains(property)
            {
                candidate_sites.push((capture.get(0).unwrap().start(), property.to_string()));
            }
        }
    }
    let offsets: Vec<usize> = candidate_sites.iter().map(|(offset, _)| *offset).collect();
    let deferred = super::extract_requires::deferred_function_sites(&masked_source, &offsets);
    let missing: std::collections::BTreeSet<String> = candidate_sites
        .into_iter()
        .filter_map(|(offset, property)| (!deferred.contains(&offset)).then_some(property))
        .collect();
    missing.into_iter().collect()
}

fn require_graph_reaches(
    path: &Path,
    target: &Path,
    visited: &mut std::collections::HashSet<std::path::PathBuf>,
    unreachable: &std::collections::HashSet<std::path::PathBuf>,
) -> bool {
    let path = path
        .ask_canonicalize()
        .unwrap_or_else(|_| path.to_path_buf());
    if path == target {
        return true;
    }
    if unreachable.contains(&path) || !visited.insert(path.clone()) {
        return false;
    }
    let Ok(source) = reads::read_to_string(&path) else {
        return false;
    };
    extract_require_specifiers(&source)
        .into_iter()
        .filter_map(|specifier| {
            super::super::resolve::resolve_relative_require_path(&specifier, &path)
        })
        .any(|dependency| require_graph_reaches(&dependency, target, visited, unreachable))
}

#[cfg(test)]
#[path = "cache_invalidation_tests.rs"]
mod cache_invalidation_tests;

#[cfg(test)]
#[path = "native_addon_tests.rs"]
mod native_addon_tests;

#[cfg(test)]
#[path = "opaque_exports_tests.rs"]
mod opaque_exports_tests;

/// An ASCII JavaScript identifier, usable as `export const <name>`.
fn is_identifier_name(name: &str) -> bool {
    let mut chars = name.chars();
    chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_' || c == '$')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$')
}
