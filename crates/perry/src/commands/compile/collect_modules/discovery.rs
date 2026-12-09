//! Module-graph discovery helpers: filesystem walks and the predicates that
//! decide whether a discovered file belongs in the native AOT graph.

use std::fs;
use std::path::{Path, PathBuf};

use super::CompilationContext;

/// Next.js wall 54 (part 2): recursively gather every `*.js` file under `dir`
/// (page/route loaders + turbopack chunks). Symlinks are not followed; errors
/// reading a subdirectory are skipped silently (best-effort discovery).
pub(super) fn collect_js_files_recursive(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if file_type.is_dir() {
            collect_js_files_recursive(&path, out);
        } else if file_type.is_file() && path.extension().and_then(|e| e.to_str()) == Some("js") {
            out.push(path);
        }
    }
}

/// Next.js wall 54 (part 2): the `.next/server/**` predicate, shared with
/// codegen (the entry decides the `globalThis.AsyncLocalStorage` seed by it).
pub(crate) use perry_codegen::is_nextjs_runtime_module;

/// #6769 / #8518: a statically resolved import must be compiled natively —
/// Perry has no runtime JavaScript engine for it to fall back to. Promote the
/// FILE alone when the host trust policy allows its package. `compilePackages`
/// remains an eager whole-package routing hint, but it must not also be a
/// second, ever-growing list of every ordinary JS file reached by the graph.
/// A runtime-computed load inside an unauthorized package still routes to the
/// V8-free refusal gate. Both promotion sites — the import walk and the
/// re-export walk — ask this, so the boundary cannot drift between them.
pub(super) fn aot_promotion_is_authorized(resolved_path: &Path, ctx: &CompilationContext) -> bool {
    super::super::audit_manifest::package_name_for_path(&resolved_path.to_string_lossy())
        .is_none_or(|package| {
            super::super::allowlist_matches(&package, &ctx.allow_compile_packages)
                // Automatic whole-package routing deliberately omits Node
                // native addons, but a package can expose a pure JS/TS helper
                // subpath. A static edge to that exact file is safe to
                // AOT-promote; collection still rejects any `.node` file it
                // actually reaches.
                || ctx.auto_skipped_node_addon_packages.contains(&package)
        })
}
