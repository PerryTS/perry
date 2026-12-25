//! Contextual OpenTUI conditions and Solid client-build selection (#10099).

use perry_parser::reads::{self, AskPath};
use std::borrow::Cow;

use super::*;

/// The conditions an edge resolves under.
pub(in crate::commands::compile) struct ResolveScope<'a> {
    ctx: &'a CompilationContext,
    compile_package_dirs: Cow<'a, BTreeSet<PathBuf>>,
    solid_client: bool,
}

impl<'a> ResolveScope<'a> {
    pub(in crate::commands::compile) fn of(ctx: &'a CompilationContext) -> Self {
        Self {
            ctx,
            compile_package_dirs: Cow::Borrowed(&ctx.compile_package_dirs),
            solid_client: ctx.solid_client,
        }
    }

    /// The conditions once `dirs` and `solid_client` join the program's.
    pub(in crate::commands::compile) fn with(
        mut self,
        dirs: &BTreeSet<PathBuf>,
        solid_client: bool,
    ) -> Self {
        if !dirs.is_empty() {
            self.compile_package_dirs
                .to_mut()
                .extend(dirs.iter().cloned());
        }
        self.solid_client |= solid_client;
        self
    }

    pub(in crate::commands::compile) fn resolve(
        &self,
        source: &str,
        importer: &Path,
    ) -> Option<(PathBuf, ModuleKind)> {
        let ctx = self.ctx;
        // `--module-alias`: a specifier names its file directly; a module file
        // named by a file alias is swapped for its replacement wherever an edge
        // resolves to it.
        let aliased = ctx.module_aliases.get(source).map(|t| t.to_string_lossy());
        let source = aliased.as_deref().unwrap_or(source);
        let (path, kind) = resolve_import_with_bunfs(
            source,
            importer,
            &ctx.project_root,
            &ctx.compile_packages,
            &self.compile_package_dirs,
            ctx.bunfs_root.as_deref(),
        )?;
        let (path, kind) = match ctx.module_file_aliases.get(&path) {
            Some(replacement) if is_ts_file(replacement) => {
                (replacement.clone(), ModuleKind::NativeCompiled)
            }
            Some(replacement) => (replacement.clone(), kind),
            None => (path, kind),
        };
        let path = if ctx.bun_platform && parse_package_specifier(source).0 == "@opentui/solid" {
            opentui_bun_entry(source, &path).unwrap_or(path)
        } else {
            path
        };
        Some((
            if self.solid_client {
                client_entry(&path).unwrap_or(path)
            } else {
                path
            },
            kind,
        ))
    }
}

/// Every graph pass must use the same conditions, including re-export fixups
/// and initialization ordering which resolve edges again after collection.
pub(in crate::commands::compile) fn resolve_import_with_context(
    source: &str,
    importer: &Path,
    ctx: &CompilationContext,
) -> Option<(PathBuf, ModuleKind)> {
    ResolveScope::of(ctx).resolve(source, importer)
}

fn opentui_bun_entry(source: &str, path: &Path) -> Option<PathBuf> {
    // Start from the resolved copy, preserving nested versions / symlink identity.
    for dir in path.parent()?.ancestors() {
        let package = dir.join("package.json");
        let Ok(content) = reads::read_to_string(package) else {
            continue;
        };
        let json: serde_json::Value = serde_json::from_str(&content).ok()?;
        if json.get("name")?.as_str()? != "@opentui/solid" {
            return None;
        }
        let (_, subpath) = parse_package_specifier(source);
        let key = subpath
            .map(|s| format!("./{s}"))
            .unwrap_or_else(|| ".".into());
        let entry = resolve_exports_with_conditions(
            json.get("exports")?,
            &key,
            &["bun", "node", "import", "default"],
        )?;
        return resolve_with_extensions(&dir.join(entry))?
            .ask_canonicalize()
            .ok();
    }
    None
}

fn client_entry(path: &Path) -> Option<PathBuf> {
    // Mirror OpenTUI's onLoad swap, including explicit/relative imports of the
    // SSR files. Never enable the browser condition for unrelated packages.
    if path.file_name()? != "server.js" || path.parent()?.file_name()? != "dist" {
        return None;
    }
    let base = path.parent()?.parent()?;
    let (package, client) = if base.file_name()? == "store" {
        (base.parent()?, "store.js")
    } else {
        (base, "solid.js")
    };
    let json: serde_json::Value =
        serde_json::from_str(&reads::read_to_string(package.join("package.json")).ok()?).ok()?;
    if json.get("name")?.as_str()? != "solid-js" {
        return None;
    }
    path.with_file_name(client).ask_canonicalize().ok()
}

#[cfg(test)]
mod tests;
