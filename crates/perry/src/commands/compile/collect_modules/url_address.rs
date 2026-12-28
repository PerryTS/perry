//! The file named by `import(new URL("<relative path>", <base>))`.
//!
//! The base is often known only at run time (`process.argv[1]`, a helper that
//! asks each host for its location), but the relative path is in the source.
//! When a script stands at that path from the importing module, it is compiled
//! into the program under its absolute path. The run-time address selects it
//! only when it is the `file:` URL of that path
//! (`js_module_dynamic_import_names_file`), so this guess never changes which
//! module an address names.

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
        let named = |relative: &str| beside(relative, &importer);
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
