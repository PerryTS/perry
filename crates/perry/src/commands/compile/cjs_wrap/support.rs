//! The CommonJS support module (`perry:cjs`): the program-wide part of the
//! CommonJS machinery as one ordinary compiled module.
//!
//! Every wrapped module imports it first, so it evaluates before any
//! CommonJS body (the module graph orders it; no runtime hook does). It holds
//! what Node keeps once per process:
//!
//! * `cache`, the program's `require.cache` (`Module._cache`): an object whose
//!   keys are exactly the graph's module paths, each absent until its module
//!   publishes its record (`__perry_declared_keys`), with a null prototype.
//!   A wrapper's `require.cache["<path>"]` is a load at a known slot.
//! * `main`, the entry's record (`require.main`), born here so dependencies
//!   that run before the entry's own preamble hold the same object; the
//!   entry fills it in place. `undefined` when the entry is not CommonJS.
//! * the deferred-require parent link (`setPending` / `takePending`), the
//!   shared `createRequire` for builtins, and the helpers every wrapper used
//!   to carry a copy of (`link`, `requireComputed`, `requireError`).
//!
//! The source depends only on the graph (its CommonJS module paths, in static
//! load order, and whether the entry is one of them), so a build
//! reproduces it byte for byte.

use std::fmt::Write as _;

/// The specifier wrapped modules import the support module by.
pub(crate) const SPECIFIER: &str = "perry:cjs";

/// The import every wrapped module carries first.
pub(super) const SUPPORT_IMPORT: &str = "import { cache as __perry_cjs_cache, main as __perry_cjs_main, extensions as __perry_cjs_extensions, setPending as __perry_cjs_set_pending, takePending as __perry_cjs_take_pending, link as __perry_cjs_link, requireComputed as __perry_cjs_require_computed, requireError as __perry_cjs_require_error, loader as __perry_cjs_loader } from 'perry:cjs';";

/// The support module's source for a graph whose CommonJS modules are
/// `paths` (canonical source paths, as the wrapper spells its cache key), in
/// the order `init_order::cjs_load_order` gives.
/// `entry_is_cjs`: the program entry is one of them (`require.main` is its
/// record; otherwise `undefined`, as for an ESM entry in Node).
pub(crate) fn source(paths: &[String], entry_is_cjs: bool) -> String {
    let mut keys = String::new();
    for (i, p) in paths.iter().enumerate() {
        if i > 0 {
            keys.push_str(", ");
        }
        let _ = write!(
            keys,
            "{}",
            serde_json::to_string(p).expect("path is JSON encodable")
        );
    }
    let main = if entry_is_cjs {
        "{ exports: undefined, __perry_cjs_record: true, id: undefined, path: undefined, filename: undefined, loaded: false, children: undefined, parent: undefined, paths: undefined, require: undefined }"
    } else {
        "undefined"
    };
    // The shared loader for builtins is bound to a path only for its
    // `require.resolve` base, which builtins never use.
    let base_path = serde_json::to_string(paths.first().map_or("/", String::as_str))
        .expect("path is JSON encodable");
    format!(
        r#"import {{ createRequire as __perry_cjs_support_create_require }} from 'node:module';
export const cache = __perry_declared_keys({keys});
export const main = {main};
// The runtime's `Module._cache`, `process.mainModule` and
// `require.extensions` exist only for a program that can reach them (not
// closed): a closed program reads none of them by census.
export let extensions;
if (__perry_cjs_open()) {{
    extensions = __perry_cjs_install(cache, main);
}}
let pendingParent;
export function setPending(record) {{
    pendingParent = record;
}}
export function takePending() {{
    const record = pendingParent;
    pendingParent = undefined;
    return record;
}}
let base;
// A static edge whose target was evaluated and then deleted from the cache
// re-runs it, as Node does, with the requiring module as its parent (the
// handoff its record reads). The program has one loader, created on first
// use; the edge's path is absolute, so the base it is bound to does not
// matter. The edge calls it itself with its own literal path: a shared body
// taking the path as a parameter would join every edge's path in the facts,
// and every module's reload would reach every other module's target (the
// whole graph in one activation set). The edge links the new record: it
// reads the cache by its literal path, a declared slot. A read here by a
// parameter is a computed key that reaches `Object.prototype` (its
// `constructor`), and the link would store the parent on it.
let reloader;
export function loader() {{
    if (__perry_cjs_open()) {{
        if (reloader === undefined) reloader = __perry_cjs_support_create_require({base_path});
        return reloader;
    }} else {{
        throw requireError('error', 'ERR_PERRY_CJS_CLOSED', 'a closed program has no CommonJS loader');
    }}
}}
// A literal builtin `require` is a static native binding (#13296); only a
// computed specifier reaches this loader, and only a program that is not
// closed has one. A closed program links no `createRequire`.
export function builtin(specifier) {{
    if (__perry_cjs_open()) {{
        if (base === undefined) base = __perry_cjs_support_create_require({base_path});
        return base(specifier);
    }} else {{
        throw requireError('error', 'MODULE_NOT_FOUND', "Cannot find module '" + specifier + "'");
    }}
}}
// Node's updateChildren: a required child is linked once to its first parent
// and appears once in each requiring module's children.
export function link(module, child) {{
    if (!child) return;
    if (child.parent === undefined) child.parent = module;
    if (module.children.indexOf(child) === -1) module.children.push(child);
}}
// A path module's live record, or its fresh evaluation after a deletion
// through the requiring module's own loader. (A wrapper's static cases do the
// same with their literal path, so each reads its own cache slot.)
function refresh(path, value, reloader) {{
    if (__perry_cjs_open()) {{
        const cached = cache[path];
        if (cached !== undefined) return cached.exports;
        if (!__perry_has_path_module(path)) return value;
        return reloader()(path);
    }} else {{
        return value;
    }}
}}
// The loader's errors are Node's own: they keep the constructors of program
// start, whatever the program stores on the global object later.
const LoaderError = Error;
const LoaderTypeError = TypeError;
export function requireError(kind, code, message) {{
    const err = kind === 'type' ? new LoaderTypeError(message) : new LoaderError(message);
    err.code = code;
    return err;
}}
export function requireComputed(specifier, dir, reloader) {{
    // A closed program has no computed require (design CJS_LINK §2.5).
    if (__perry_cjs_open()) {{
    // Builtins not hoisted as static imports resolve through createRequire,
    // which calls js_create_native_module_namespace, as Node's
    // require("process") does. The original spelling is kept: prefix-only
    // builtins are packages when requested without `node:` (#10410).
    if (__perry_is_builtin(specifier)) return builtin(specifier);
    // Native addons resolve through the same authenticated manifest and cache
    // as createRequire and process.dlopen, including computed paths.
    if (specifier.slice(-5) === '.node') return reloader()(specifier);
    // A module Perry compiled but that is reachable only by a computed path.
    // Next's webpack runtime uses absolute page paths and relative chunk
    // paths (`./chunks/` + id): a relative specifier joins the requiring
    // module's directory, as Node's per-module `require` does. The `./`
    // prefix is stripped textually: canonicalization only normalizes a path
    // that exists on disk, and deployed images may lack the sources.
    // An absolute `.json` path computed at run time (Next.js manifests) is a
    // module of the program's loader, as in Node: one record per resolved
    // filename in `require.cache`, read and parsed once, the same object on
    // every later require, read again only after `delete require.cache[k]`.
    // The loader also answers a JSON that is a compiled path module.
    if ((specifier.charCodeAt(0) === 47 || (specifier.length > 2 && specifier.charCodeAt(1) === 58)) && specifier.slice(-5) === '.json') {{
        return reloader()(specifier);
    }}
    let path = specifier;
    if (specifier.charCodeAt(0) === 46) {{
        if (specifier.charCodeAt(1) === 47) {{
            path = dir + '/' + specifier.slice(2);
        }} else if (specifier.charCodeAt(1) === 46 && specifier.charCodeAt(2) === 47) {{
            path = dir + '/' + specifier;
        }} else if (specifier === '.' || specifier === '..') {{
            // Bare directory specifiers resolve through the directory's
            // `index.js` / package `main` (`js_require_path_module`'s
            // directory-candidate fallback).
            path = dir + '/' + specifier;
        }}
    }}
    const pathModule = __perry_require_path_module(path);
    if (pathModule !== undefined || __perry_has_path_module(path)) return refresh(path, pathModule, reloader);
    // A computed bare platform package can name a manifest-listed addon
    // through package.json main, without a .node suffix in the request.
    return reloader()(specifier);
    }} else {{
        throw requireError('error', 'MODULE_NOT_FOUND', "Cannot find module '" + specifier + "'");
    }}
}}
"#
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn closed_support_has_no_loader_import_or_call() {
        let source = source(&["/p/main.cjs".into()], true);
        let ast = perry_parser::parse_typescript(&source, "support.mjs").unwrap();
        let original = perry_hir::lower_module(&ast, "support", "/p/support.mjs").unwrap();
        for closed in [false, true] {
            let mut module = original.clone();
            super::super::super::cjs_link::resolve_open_sites(&mut module, closed).unwrap();
            assert_eq!(
                module
                    .imports
                    .iter()
                    .any(|i| i.source.strip_prefix("node:").unwrap_or(&i.source) == "module"),
                !closed
            );
            let mut loader = false;
            perry_hir::tdz_check::for_each_module_expr(&module, &mut |e| {
                loader |= matches!(e, perry_hir::Expr::NativeMethodCall { module, method, .. }
                    if module == "module" && method == "createRequire");
            });
            assert_eq!(loader, !closed);
        }
    }

    #[test]
    fn the_source_is_a_function_of_the_graph_only() {
        let paths = vec!["/p/a.js".to_string(), "/p/b.js".to_string()];
        assert_eq!(source(&paths, true), source(&paths, true));
        let s = source(&paths, true);
        assert!(
            s.contains(r#"__perry_declared_keys("/p/a.js", "/p/b.js")"#),
            "{s}"
        );
        assert!(
            s.contains("export const main = { exports: undefined"),
            "{s}"
        );
        assert!(source(&paths, false).contains("export const main = undefined;"));
    }

    #[test]
    fn the_support_module_is_not_recognised_as_a_wrapped_module() {
        // `is_cjs_wrapped_module` keys on the wrapper's createRequire alias.
        let s = source(&["/p/a.js".to_string()], false);
        assert!(!s.contains("__perry_cjs_create_require"));
        assert!(!s.contains("__perry_cjs_strict_require"));
    }
}
