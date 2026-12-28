//! An import that names a module Perry cannot find fails the compile, as
//! Node refuses to start such a program (`ERR_MODULE_NOT_FOUND`) before any
//! of it runs. Every unresolved static import of the walk is reported in one
//! error, each with the importing file and line and the places searched.
//!
//! What Node does at RUN time stays at run time: a `require(...)` call throws
//! `MODULE_NOT_FOUND` when it runs (the CommonJS shim and the runtime
//! `require` do that, `cjs_wrap::wrap`), and a dynamic `import()` rejects
//! its promise. Those keep the compile warning only.

use std::collections::HashSet;
use std::path::Path;

use anyhow::Result;
use perry_hir::{Import, ImportSpecifier};

use super::super::types::CompilationContext;

/// Must this unresolved import fail the compile? Only a static ESM import
/// does. Imports the CommonJS transforms synthesized from a `require` call
/// (every import of a wrapped module, or a transform's own binding name in
/// an ESM module) are run-time requires; `import()` edges are run-time;
/// type-only imports are erased. A Node builtin or a `bun:` module that
/// Perry has no backing for is a gap in Perry, not a missing package, so it
/// keeps the warning.
pub(super) fn must_resolve(import: &Import, was_cjs_wrapped: bool) -> bool {
    if was_cjs_wrapped
        || import.is_dynamic
        || import.type_only
        || import.runtime_erased
        || import.is_native
        || import.is_adopted_require
        || import.is_deferred_require
    {
        return false;
    }
    let source = import.source.as_str();
    if source.starts_with("bun:")
        || perry_hir::is_node_builtin_module(source.strip_prefix("node:").unwrap_or(source))
    {
        return false;
    }
    !import.specifiers.iter().any(|s| {
        let local = match s {
            ImportSpecifier::Default { local }
            | ImportSpecifier::Namespace { local }
            | ImportSpecifier::Named { local, .. } => local.as_str(),
        };
        is_require_binding(local)
    })
}

/// Does TypeScript drop this import? It does when the importer is TypeScript
/// (`values` is its set of value references, `None` for JavaScript) and no
/// binding of the import is read as a value: an interface, a type alias, a
/// name used only in annotations. A side-effect import (`import "x"`) is
/// never dropped.
pub(super) fn elided(import: &Import, values: Option<&HashSet<String>>) -> bool {
    let Some(values) = values else {
        return false;
    };
    !import.specifiers.is_empty()
        && import.specifiers.iter().all(|s| {
            let local = match s {
                ImportSpecifier::Default { local }
                | ImportSpecifier::Namespace { local }
                | ImportSpecifier::Named { local, .. } => local,
            };
            !values.contains(local)
        })
}

/// The binding names the require transforms give the imports they write
/// (`static_require_transform`, the CommonJS wrap's lazy requires).
fn is_require_binding(local: &str) -> bool {
    local.starts_with("_lazyreq_")
        || local.starts_with("__perry_static_require_")
        || local.starts_with("__perry_cjs_rec_")
}

/// One line of the error: the specifier, `file:line`, and where it was looked
/// for (the `node_modules` directories for a package, the file tried for a
/// relative path).
pub(super) fn describe(source: &str, importer: &Path) -> String {
    let line = std::fs::read_to_string(importer)
        .ok()
        .and_then(|text| import_line(&text, source));
    let at = match line {
        Some(line) => format!("{}:{}", importer.display(), line),
        None => importer.display().to_string(),
    };
    // Node's own wording: a package by its name, a path by the file tried.
    let tried = crate::commands::compile::resolve::attempted_relative_import_path(source, importer);
    let what = match &tried {
        Some(path) => format!("module '{}'", path.display()),
        None if source.starts_with('.') || source.starts_with('/') => format!("module '{source}'"),
        None => format!("package '{}'", package_name(source)),
    };
    let searched = if tried.is_some() || source.starts_with('.') || source.starts_with('/') {
        String::new()
    } else {
        let dirs = importer
            .parent()
            .map(crate::commands::compile::resolve::ancestor_node_modules_dirs)
            .unwrap_or_default();
        let dirs: Vec<String> = dirs.iter().map(|d| d.display().to_string()).collect();
        if dirs.is_empty() {
            "no node_modules directory above the importing file".to_string()
        } else {
            format!("searched {}", dirs.join(", "))
        }
    };
    let line = format!("  Cannot find {what} imported from {at} (`{source}`)");
    if searched.is_empty() {
        line
    } else {
        format!("{line}\n      {searched}")
    }
}

/// `pkg` of `pkg/sub`, `@scope/pkg` of `@scope/pkg/sub`.
fn package_name(source: &str) -> &str {
    let mut ends = source.match_indices('/').map(|(i, _)| i);
    let end = if source.starts_with('@') {
        ends.nth(1)
    } else {
        ends.next()
    };
    end.map_or(source, |end| &source[..end])
}

/// The 1-based line of the import or export statement naming `source`: the
/// first line holding the quoted specifier next to `import`, `from` or
/// `export`, else the first line holding the quoted specifier at all.
pub(in crate::commands::compile) fn import_line(text: &str, source: &str) -> Option<usize> {
    let quoted = [format!("\"{source}\""), format!("'{source}'")];
    let holds = |line: &str| quoted.iter().any(|q| line.contains(q.as_str()));
    let lines: Vec<&str> = text.lines().collect();
    lines
        .iter()
        .position(|line| {
            holds(line)
                && (line.contains("import") || line.contains("from") || line.contains("export"))
        })
        .or_else(|| lines.iter().position(|line| holds(line)))
        .map(|index| index + 1)
}

/// Fail the walk when it found unresolved static imports, naming all of them.
pub(super) fn report(ctx: &mut CompilationContext) -> Result<()> {
    if ctx.unresolved_imports.is_empty() {
        return Ok(());
    }
    let found = std::mem::take(&mut ctx.unresolved_imports);
    let count = found.len();
    anyhow::bail!(
        "{count} unresolved import{s}: Node refuses to start this program \
         (ERR_MODULE_NOT_FOUND), so Perry does not compile it.\n{list}\n\
         Install the missing package, fix the path, or remove the import.",
        s = if count == 1 { "" } else { "s" },
        list = found
            .into_iter()
            .map(|(line, _)| line)
            .collect::<Vec<_>>()
            .join("\n"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use perry_hir::ModuleKind;

    fn import(source: &str, specifiers: Vec<ImportSpecifier>) -> Import {
        Import {
            source: source.to_string(),
            specifiers,
            is_native: false,
            module_kind: ModuleKind::NativeCompiled,
            resolved_path: None,
            type_only: false,
            runtime_erased: false,
            is_dynamic: false,
            is_deferred: false,
            is_dynamic_target: false,
            is_deferred_require: false,
            is_adopted_require: false,
        }
    }

    fn default(local: &str) -> Vec<ImportSpecifier> {
        vec![ImportSpecifier::Default {
            local: local.to_string(),
        }]
    }

    #[test]
    fn static_imports_must_resolve() {
        // import x from "pkg"; import { a } from "pkg"; import "pkg";
        // import defer * as ns from "pkg"; import "./missing.js"
        assert!(must_resolve(&import("pkg", default("x")), false));
        let named = vec![ImportSpecifier::Named {
            imported: "a".into(),
            local: "a".into(),
        }];
        assert!(must_resolve(&import("pkg", named), false));
        assert!(must_resolve(&import("pkg", Vec::new()), false));
        let mut deferred = import("pkg", Vec::new());
        deferred.is_deferred = true;
        assert!(must_resolve(&deferred, false));
        assert!(must_resolve(&import("./missing.js", Vec::new()), false));
        assert!(must_resolve(&import("@scope/pkg/sub", default("x")), false));
    }

    #[test]
    fn requires_stay_run_time() {
        // Every import of a CommonJS-wrapped module comes from a require.
        assert!(!must_resolve(&import("pkg", default("_req_0")), true));
        assert!(!must_resolve(&import("pkg", default("alias")), true));
        // The require transforms' own bindings in an ESM module.
        assert!(!must_resolve(
            &import("pkg", default("_lazyreq_static_0")),
            false
        ));
        assert!(!must_resolve(
            &import("pkg", default("__perry_static_require_1")),
            false
        ));
        assert!(!must_resolve(
            &import("pkg", default("__perry_cjs_rec_2")),
            false
        ));
        assert!(!must_resolve(&import("pkg", default("_lazyreq_3")), false));
        let mut tagged = import("pkg", default("x"));
        tagged.is_adopted_require = true;
        assert!(!must_resolve(&tagged, false));
        let mut lazy = import("pkg", default("x"));
        lazy.is_deferred_require = true;
        assert!(!must_resolve(&lazy, false));
    }

    #[test]
    fn dynamic_import_stays_run_time() {
        let mut dynamic = import("pkg", Vec::new());
        dynamic.is_dynamic = true;
        assert!(!must_resolve(&dynamic, false));
    }

    #[test]
    fn erased_and_builtin_imports_are_not_errors() {
        let mut type_only = import("pkg", default("T"));
        type_only.type_only = true;
        assert!(!must_resolve(&type_only, false));
        let mut erased = import("pkg", Vec::new());
        erased.runtime_erased = true;
        assert!(!must_resolve(&erased, false));
        let mut native = import("mysql2", default("m"));
        native.is_native = true;
        assert!(!must_resolve(&native, false));
        assert!(!must_resolve(&import("node:fs", default("fs")), false));
        assert!(!must_resolve(&import("fs", default("fs")), false));
        assert!(!must_resolve(&import("bun:jsc", default("jsc")), false));
    }

    #[test]
    fn typescript_drops_imports_used_only_as_types() {
        let values: HashSet<String> = ["used".to_string()].into_iter().collect();
        let named = |local: &str| {
            vec![ImportSpecifier::Named {
                imported: local.into(),
                local: local.into(),
            }]
        };
        // TypeScript importer: `import { T }` with T only in annotations.
        assert!(elided(&import("types-pkg", named("T")), Some(&values)));
        // A binding read as a value keeps the import.
        assert!(!elided(&import("pkg", named("used")), Some(&values)));
        // `import "pkg"` is never dropped.
        assert!(!elided(&import("pkg", Vec::new()), Some(&values)));
        // JavaScript importer: nothing is dropped.
        assert!(!elided(&import("types-pkg", named("T")), None));
    }

    #[test]
    fn package_names() {
        assert_eq!(package_name("effect"), "effect");
        assert_eq!(package_name("effect/Schema"), "effect");
        assert_eq!(package_name("@scope/pkg"), "@scope/pkg");
        assert_eq!(package_name("@scope/pkg/sub/x"), "@scope/pkg");
    }

    #[test]
    fn line_of_the_import_statement() {
        let text =
            "// uses 'pkg'\nconst a = 1;\nimport x from 'pkg';\nexport { y } from \"other\";\n";
        assert_eq!(import_line(text, "pkg"), Some(3));
        assert_eq!(import_line(text, "other"), Some(4));
        assert_eq!(import_line(text, "absent"), None);
        // Multi-line import: the `from` line names it.
        let text = "import {\n  a,\n} from \"pkg\";\n";
        assert_eq!(import_line(text, "pkg"), Some(3));
    }

    #[test]
    fn describe_names_file_line_and_search_dirs() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("node_modules")).unwrap();
        let main = dir.path().join("main.ts");
        std::fs::write(
            &main,
            "import { Effect } from \"effect\";\nimport \"./gone.js\";\n",
        )
        .unwrap();
        let bare = describe("effect", &main);
        assert!(
            bare.contains("Cannot find package 'effect' imported from"),
            "{bare}"
        );
        assert!(bare.contains(&format!("{}:1", main.display())), "{bare}");
        assert!(
            bare.contains(&dir.path().join("node_modules").display().to_string()),
            "{bare}"
        );
        let relative = describe("./gone.js", &main);
        assert!(
            relative.contains(&format!("{}:2", main.display())),
            "{relative}"
        );
        assert!(
            relative.contains(&format!(
                "Cannot find module '{}'",
                dir.path().join("gone.js").display()
            )),
            "{relative}"
        );
    }

    #[test]
    fn report_lists_every_import_once_and_clears() {
        let dir = tempfile::tempdir().unwrap();
        let mut ctx = CompilationContext::new(dir.path().to_path_buf());
        assert!(report(&mut ctx).is_ok());
        ctx.unresolved_imports
            .insert(("  Cannot find package 'a'".into(), "/a.ts".into()));
        ctx.unresolved_imports
            .insert(("  Cannot find package 'b'".into(), "/b.ts".into()));
        let error = report(&mut ctx).unwrap_err().to_string();
        assert!(error.starts_with("2 unresolved imports"), "{error}");
        assert!(error.contains("'a'") && error.contains("'b'"), "{error}");
        assert!(ctx.unresolved_imports.is_empty());
    }
}
