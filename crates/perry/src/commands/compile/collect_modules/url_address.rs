//! The file named by `import(new URL("<relative path>", <base>))`.
//!
//! The base is often known only at run time (`process.argv[1]`, a helper that
//! asks each host for its location), but the relative path is in the source.
//! When a script stands at that path from the importing module, it is compiled
//! into the program under its absolute path. The run-time address selects it
//! only when it is the `file:` URL of that path
//! (`js_module_dynamic_import_names_file`), so this guess never changes which
//! module an address names.
//!
//! The guess never fails the compile either: a file whose static imports
//! cannot be linked leaves the program again ([`drop_unlinkable`]).

use std::collections::BTreeSet;

use super::super::dynamic_reach::{ModuleEdges, module_edges};
use super::super::reachability::rewrite_pruned_edges;
use super::super::resolve::resolve_import_with_context;
use super::*;

const SCRIPT_EXTENSIONS: [&str; 7] = ["js", "mjs", "cjs", "ts", "mts", "cts", "tsx"];

/// The absolute path of the script `arg` names from the module at `canonical`.
/// `None` when `arg` is no such address, when the file does not exist, or when
/// the resolver would compile another file in its place.
pub(super) fn named_file(
    arg: &perry_hir::Expr,
    lexical_path: &Path,
    canonical: &Path,
    ctx: &mut ModuleWalk<'_>,
) -> Option<PathBuf> {
    let (relative, base) = perry_hir::import_url_address(arg)?;
    // A constant base of another scheme never leads to a file.
    if matches!(base, perry_hir::Expr::String(base) if !base.starts_with("file:")) {
        return None;
    }
    let file = beside(relative, canonical)?;
    let target = file.ask_canonicalize().ok()?;
    let source = file.to_str()?;
    let resolved = cached_resolve_import_with_lexical_base(source, lexical_path, canonical, ctx)?;
    (resolved.canonical_path == target && resolved.kind == ModuleKind::NativeCompiled)
        .then_some(file)
}

/// The script at the URL path `relative` from the module at `importer`.
fn beside(relative: &str, importer: &Path) -> Option<PathBuf> {
    let has_scheme = url::Url::parse(relative).is_ok();
    if has_scheme || relative.starts_with(['/', '\\']) || relative.contains(['?', '#']) {
        return None;
    }
    let url = url::Url::from_file_path(importer).ok()?;
    let encoded_separator = ["%2f", "%5c"]
        .iter()
        .any(|code| relative.to_ascii_lowercase().contains(code));
    let file = url.join(relative).ok()?.to_file_path().ok()?;
    let is_script = file
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| SCRIPT_EXTENSIONS.contains(&extension));
    (is_script && !encoded_separator && file.ask_is_file()).then_some(file)
}

/// Modules that did not compile, in the order the walk met them.
pub(super) type Failed = Vec<(PathBuf, anyhow::Error)>;

/// The files `module` names only by URL: a site with both a file and a
/// deferral message (`DynImportOutcome::File`).
pub(super) fn url_files(module: &perry_hir::Module) -> HashSet<String> {
    let (mut by_url, mut otherwise) = (HashSet::new(), HashSet::new());
    let mut imports = module.imports.iter();
    if !imports.any(|i| i.is_dynamic && Path::new(&i.source).is_absolute()) {
        return by_url;
    }
    perry_hir::for_each_dynamic_import(module, &mut |expr| {
        if let perry_hir::Expr::DynamicImport {
            paths,
            deferred_error,
            ..
        } = expr
        {
            let found = if deferred_error.is_some() {
                &mut by_url
            } else {
                &mut otherwise
            };
            found.extend(paths.iter().cloned());
        }
    });
    by_url.retain(|file| !otherwise.contains(file));
    by_url
}

/// Take out every file named by URL that cannot be linked, because a module it
/// needs did not compile (`failed`) or imports a package that is not installed,
/// with the modules only it reaches. Node starts such a program and rejects
/// the `import()`; so does the deferred site that is left. A broken module the
/// program reaches in any other way still fails the compile, as every broken
/// module does under the strict policy.
pub(super) fn drop_unlinkable(
    ctx: &mut CompilationContext,
    entry: &Path,
    mut failed: Failed,
    format: OutputFormat,
) -> Result<()> {
    let mut by_url: HashSet<(String, String)> = HashSet::new();
    if !ctx.strict_dynamic_import {
        for (path, module) in &ctx.native_modules {
            let name = path.display().to_string();
            by_url.extend(url_files(module).into_iter().map(|f| (name.clone(), f)));
        }
    }
    if by_url.is_empty() {
        return failed.into_iter().next().map_or(Ok(()), |(_, e)| Err(e));
    }
    let mut modules: HashSet<PathBuf> = ctx.native_modules.keys().cloned().collect();
    modules.extend(failed.iter().map(|(path, _)| path.clone()));
    let edges = module_edges(ctx, &modules);
    let is_url =
        |site: &Option<(String, String)>| site.as_ref().is_some_and(|s| by_url.contains(s));
    let targets: BTreeSet<&PathBuf> = edges
        .values()
        .flatten()
        .filter(|(_, site)| is_url(site))
        .map(|(target, _)| target)
        .collect();
    let mut missing = ctx.unresolved_imports.clone();
    for path in reach(&edges, targets.iter().copied(), |_, _| true) {
        missing.extend(missing_reexports(ctx, &path).map(|line| (line, path.clone())));
    }
    let broken: HashSet<PathBuf> = failed
        .iter()
        .map(|(path, _)| path)
        .chain(missing.iter().map(|(_, importer)| importer))
        .cloned()
        .collect();
    let unlinkable: BTreeSet<&PathBuf> = targets
        .into_iter()
        .filter(|target| !reach(&edges, [*target], |_, site| !is_url(site)).is_disjoint(&broken))
        .collect();
    let entered: HashSet<&PathBuf> = edges.values().flatten().map(|(target, _)| target).collect();
    let starts = modules
        .iter()
        .filter(|path| path.as_path() == entry || !entered.contains(path));
    let live = reach(&edges, starts, |target, site| {
        !(is_url(site) && unlinkable.contains(target))
    });
    let mut dropped = reach(&edges, unlinkable.iter().copied(), |_, _| true);
    dropped.retain(|path| !live.contains(path));

    if let Some(at) = failed.iter().position(|(path, _)| !dropped.contains(path)) {
        return Err(failed.swap_remove(at).1);
    }
    if dropped.is_empty() {
        return Ok(());
    }
    let reasons: Vec<String> = failed
        .iter()
        .map(|(path, error)| format!("  {}: {error:#}", path.display()))
        .chain(
            missing
                .into_iter()
                .filter(|(_, importer)| dropped.contains(importer))
                .map(|(line, _)| line),
        )
        .collect();
    ctx.unresolved_imports
        .retain(|(_, importer)| !dropped.contains(importer));

    // A site keeps its deferral message, which is all that is left of it.
    let mut files: BTreeSet<String> = BTreeSet::new();
    for (from, out) in &edges {
        for (target, site) in out {
            if let Some((_, file)) = site
                && is_url(site)
                && unlinkable.contains(target)
            {
                files.insert(file.clone());
                if let Some(module) = ctx.native_modules.get_mut(from) {
                    module
                        .imports
                        .retain(|i| !i.is_dynamic || &i.source != file);
                    perry_hir::for_each_dynamic_import_mut(module, &mut |expr| {
                        if let perry_hir::Expr::DynamicImport { paths, .. } = expr {
                            paths.retain(|path| path != file);
                        }
                    });
                }
            }
        }
    }
    rewrite_pruned_edges(ctx, &dropped);
    ctx.native_modules.retain(|path, _| !dropped.contains(path));
    for file in &files {
        perry_hir::defer_url_imports_of(file);
    }
    if matches!(format, OutputFormat::Text) {
        let files: Vec<String> = files.iter().map(|file| format!("  {file}")).collect();
        eprintln!(
            "  Warning: named by import(new URL(...)), but not compiled in because it cannot be \
             linked; the import rejects at run time:\n{}\n  because:\n{}",
            files.join("\n"),
            reasons.join("\n")
        );
    }
    Ok(())
}

/// The re-exports of the module at `path` from a module that is not there. The
/// walk records unresolved imports only.
fn missing_reexports<'a>(
    ctx: &'a CompilationContext,
    path: &'a Path,
) -> impl Iterator<Item = String> + 'a {
    let exports = ctx.native_modules.get(path).into_iter();
    let sources = exports
        .flat_map(|module| &module.exports)
        .filter_map(super::super::import_cycles::export_source);
    sources
        .filter(move |source| {
            !source.starts_with("bun:")
                && !perry_hir::is_native_module(source)
                && !perry_hir::is_node_builtin_module(
                    source.strip_prefix("node:").unwrap_or(source),
                )
                && resolve_import_with_context(source, path, ctx).is_none()
        })
        .map(move |source| super::unresolved::describe(source, path))
}

/// The modules reached from `starts` over the edges `follow` accepts.
fn reach<'a>(
    edges: &ModuleEdges,
    starts: impl IntoIterator<Item = &'a PathBuf>,
    follow: impl Fn(&PathBuf, &Option<(String, String)>) -> bool,
) -> HashSet<PathBuf> {
    let mut reached: HashSet<PathBuf> = starts.into_iter().cloned().collect();
    let mut work: Vec<PathBuf> = reached.iter().cloned().collect();
    while let Some(from) = work.pop() {
        for (target, site) in edges.get(&from).into_iter().flatten() {
            if follow(target, site) && reached.insert(target.clone()) {
                work.push(target.clone());
            }
        }
    }
    reached
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_relative_url_path_names_a_script_beside_the_module() {
        let dir = tempfile::tempdir().unwrap();
        let dir = dir.path().canonicalize().unwrap();
        std::fs::create_dir(dir.join("lib")).unwrap();
        for name in ["a b.mjs", "main.mjs", "data.json", "lib/c.js"] {
            std::fs::write(dir.join(name), "").unwrap();
        }
        let importer = dir.join("main.mjs");
        // A URL has no verbatim prefix, so on Windows the path it names has none.
        let named = |relative: &str| beside(relative, &importer)?.canonicalize().ok();
        assert_eq!(named("./a%20b.mjs"), Some(dir.join("a b.mjs")));
        assert_eq!(named("a b.mjs"), Some(dir.join("a b.mjs")));
        assert_eq!(named("./lib/../lib/c.js"), Some(dir.join("lib/c.js")));
        for other in [
            "./missing.mjs",
            "./data.json",
            "./lib",
            "./lib%2fc.js",
            "./main.mjs?v=1",
            "./main.mjs#x",
            "https://example.com/main.mjs",
            "//host/main.mjs",
        ] {
            assert_eq!(named(other), None, "{other}");
        }
        let absolute = dir.join("main.mjs");
        assert_eq!(named(absolute.to_str().unwrap()), None);
    }
}
