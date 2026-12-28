//! Small standalone helpers extracted from `compile.rs` (pure code move).
//!
//! These were free functions / a tiny artifact struct living at the top of the
//! orchestrator. They are pulled into their own module so the trunk stays small;
//! visibility is widened to `pub(crate)` so the relocated pipeline (and the
//! trunk) can still reach them via `use super::*`.

use super::*;

use anyhow::Result;
use perry_parser::reads::AskPath;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

use crate::OutputFormat;

/// Error text for a `--target` whose codegen backend was compiled out (#5422).
/// Defined exactly when one of the `#[cfg(not(feature = ...))]` routing arms in
/// `run_pipeline.rs` exists to call it.
#[cfg(any(
    not(feature = "backend-wasm"),
    not(feature = "backend-swiftui"),
    not(feature = "backend-glance"),
    not(feature = "backend-wear-tiles")
))]
pub(crate) fn backend_disabled_msg(target: &str, feature: &str) -> String {
    format!(
        "target '{target}' needs the '{feature}' codegen backend, but this perry \
         was built without it. Rebuild with `--features {feature}` (or the default \
         `full-cli` / `all-codegen-backends`)."
    )
}

pub(crate) struct NativeObjectArtifact {
    pub(crate) path: PathBuf,
    pub(crate) bytes: Option<Vec<u8>>,
    pub(crate) fingerprint: String,
    pub(crate) cleanup_after_link: bool,
    pub(crate) reused_cache_path: bool,
    pub(crate) stored_cache_path: bool,
}

impl NativeObjectArtifact {
    pub(crate) fn materialized_bytes(&self) -> usize {
        self.bytes.as_ref().map_or(0, Vec::len)
    }
}

pub(crate) fn native_object_file_stem(module_name: &str) -> String {
    let mut stem = module_name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect::<String>()
        .trim_matches('_')
        .to_string();

    if stem.is_empty() {
        stem.push('_');
    }

    #[cfg(windows)]
    if is_windows_reserved_file_stem(&stem) {
        stem.push('_');
    }

    stem
}

#[cfg(windows)]
pub(crate) fn is_windows_reserved_file_stem(stem: &str) -> bool {
    let lower = stem.to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "con"
            | "prn"
            | "aux"
            | "nul"
            | "com1"
            | "com2"
            | "com3"
            | "com4"
            | "com5"
            | "com6"
            | "com7"
            | "com8"
            | "com9"
            | "lpt1"
            | "lpt2"
            | "lpt3"
            | "lpt4"
            | "lpt5"
            | "lpt6"
            | "lpt7"
            | "lpt8"
            | "lpt9"
    )
}

pub(crate) fn canonical_class_source_prefix(
    class: &perry_hir::Class,
    class_canonical_path: &HashMap<usize, String>,
    project_root: &Path,
    prefix_overrides: &HashMap<String, String>,
    fallback_prefix: &str,
) -> String {
    // Large cached/parallel source graphs can reuse a ClassId. Key canonical
    // provenance by the stable address of the HIR class stored in
    // `native_modules` instead: even two platform variants with the same id
    // AND name (OpenTUI's node/bun BoxRenderable classes) remain distinct.
    class_canonical_path
        .get(&(class as *const perry_hir::Class as usize))
        .map(|path| compute_module_prefix(path, project_root, prefix_overrides))
        .unwrap_or_else(|| fallback_prefix.to_string())
}

/// Fold the `--libc <glibc|musl>` flag into the effective `--target` (#4826).
///
/// `--libc musl` upgrades a Linux target to its fully-static musl variant:
/// `linux`/`linux-x86_64`/native-host-default → `linux-musl`, and
/// `linux-aarch64`/`linux-arm64` → `linux-aarch64-musl`. It is a no-op for an
/// already-musl target. `glibc`/`gnu` (or no flag) leave the target untouched.
/// `--libc musl` against a non-Linux target is a hard error rather than a
/// silently-ignored flag.
pub(crate) fn apply_libc_to_target(
    target: Option<String>,
    libc: Option<&str>,
) -> Result<Option<String>> {
    let libc = match libc {
        None => return Ok(target),
        Some(l) => l.trim().to_ascii_lowercase(),
    };
    match libc.as_str() {
        // Default / explicit glibc: nothing to do.
        "glibc" | "gnu" | "" => Ok(target),
        "musl" => match target.as_deref() {
            // Default (native host) or explicit x86_64 Linux → x86_64 musl.
            None | Some("linux") | Some("linux-x86_64") => Ok(Some("linux-musl".to_string())),
            Some("linux-aarch64") | Some("linux-arm64") => {
                Ok(Some("linux-aarch64-musl".to_string()))
            }
            // Already a musl target — idempotent.
            Some("linux-musl") | Some("linux-x86_64-musl") | Some("linux-aarch64-musl") => {
                Ok(target)
            }
            Some(other) => anyhow::bail!(
                "--libc musl only applies to Linux targets, but --target is \
                 '{other}'. Drop --libc musl, or build a Linux target \
                 (e.g. --target linux)."
            ),
        },
        other => {
            anyhow::bail!("unknown --libc value '{other}'. Supported: glibc (default) or musl.")
        }
    }
}

pub(crate) fn object_cache_project_root(input: &Path, fallback_project_root: &Path) -> PathBuf {
    let input_parent = input
        .canonicalize()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf));

    if let Some(mut dir) = input_parent.clone() {
        loop {
            if dir.join("package.json").ask_exists() || dir.join("perry.toml").ask_exists() {
                return dir;
            }
            if !dir.pop() {
                break;
            }
        }
    }

    if let (Some(input_parent), Ok(cwd)) = (input_parent, std::env::current_dir()) {
        let cwd = cwd.canonicalize().unwrap_or(cwd);
        if input_parent.starts_with(&cwd) {
            return cwd;
        }
    }

    fallback_project_root.to_path_buf()
}

/// #5206 / #5230: print the end-of-compile notice for ahead-of-time-unsupported
/// sites (runtime-unknown `eval(...)` / `new Function(...)`, and non-resolvable
/// dynamic `import(...)`) that were compiled to deferred runtime errors. Drains
/// the shared process-global sink (so re-running a compile in the same process
/// starts fresh) and prints a single stand-out block. No-op when there are no
/// such sites or for JSON output.
pub(crate) fn print_deferred_eval_notice(format: OutputFormat) {
    let sites: Vec<_> = perry_hir::take_deferred_eval_sites()
        .into_iter()
        .filter(|s| {
            !matches!(
                s.kind.as_str(),
                "eval(...)" | "Function(...)" | "new Function(...)"
            )
        })
        .collect();
    if !matches!(format, OutputFormat::Text) {
        return;
    }
    // Sort for deterministic output (kind then location).
    let mut sites = sites;
    sites.sort_by(|a, b| (&a.kind, &a.location).cmp(&(&b.kind, &b.location)));
    let (url_imports, sites): (Vec<_>, Vec<_>) = sites
        .into_iter()
        .partition(|site| site.kind == perry_hir::URL_IMPORT_KIND);
    for site in &url_imports {
        perry_parser::say!(
            "  Import by URL: {} (compiled in; {} loads it when the address computed at run time \
             is this file)",
            site.detail.as_deref().unwrap_or(""),
            site.location
        );
    }
    if sites.is_empty() {
        return;
    }
    let n = sites.len();
    let plural = if n == 1 { "site" } else { "sites" };
    // ANSI yellow + bold so the notice stands out from the surrounding build
    // log; degrade to plain text when stderr isn't a TTY.
    let tty = crate::compile_line::active() || std::io::IsTerminal::is_terminal(&std::io::stderr());
    let (y, b, r) = if tty {
        ("\x1b[33m", "\x1b[1m", "\x1b[0m")
    } else {
        ("", "", "")
    };
    perry_parser::say!("");
    perry_parser::say!(
        "{y}{b}notice:{r}{y} {n} ahead-of-time-unsupported {plural} handled at runtime:{r}"
    );
    // Align the locations into a column for readability. #6559: dynamic-code
    // sites (`eval(...)` / `new Function(...)`) now run on the runtime
    // interpreter; every other kind still compiles to a deferred runtime
    // error that throws only if reached.
    let kind_width = sites.iter().map(|s| s.kind.len()).max().unwrap_or(0);
    let loc_width = sites.iter().map(|s| s.location.len()).max().unwrap_or(0);
    // #7204: the symbol column. An `unimplemented API` line used to name only
    // a file and a line number, so a shimmed-module member that silently went
    // missing (`lodash.omit`, served by Perry's partial lodash shim) produced
    // a notice a reader could not act on — and if the call site swallowed the
    // deferred throw, the notice was the ONLY evidence the program was broken.
    let detail_width = sites
        .iter()
        .filter_map(|s| s.detail.as_ref())
        .map(|d| d.len())
        .max()
        .unwrap_or(0);
    for s in &sites {
        let disposition = if s.kind.contains("eval") || s.kind.contains("Function") {
            "runtime interpreter (#6559)"
        } else {
            "deferred runtime error (throws only if reached)"
        };
        let detail = s.detail.as_deref().unwrap_or("");
        perry_parser::say!(
            "  - {:<kw$}   {:<dw$}   {:<lw$}   → {disposition}",
            s.kind,
            detail,
            s.location,
            kw = kind_width,
            dw = detail_width,
            lw = loc_width,
        );
    }
    // One remedy block per distinct package, not per site — a program calling
    // four missing lodash helpers needs the `compilePackages` line once.
    let mut shown: Vec<&str> = Vec::new();
    for s in &sites {
        let Some(remedy) = s.remedy.as_deref() else {
            continue;
        };
        if shown.contains(&remedy) {
            continue;
        }
        shown.push(remedy);
        perry_parser::say!("  {y}{remedy}{r}");
    }
    perry_parser::say!(
        "  Pass {b}--strict-unimplemented{r}/{b}--strict-dynamic-import{r} (or set {b}perry.strict = true{r}) to make these a compile-time error instead."
    );
    perry_parser::say!("");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canonical_class_source_prefix_prefers_defining_path() {
        let class = perry_hir::Class {
            id: 7,
            name: "Observable".to_string(),
            type_params: Vec::new(),
            extends: None,
            extends_name: None,
            native_extends: None,
            extends_expr: None,
            heritage_lexically_shadowed: false,
            fields: Vec::new(),
            constructor: None,
            methods: Vec::new(),
            getters: Vec::new(),
            setters: Vec::new(),
            static_accessor_names: Vec::new(),
            static_accessor_fn_ids: Vec::new(),
            static_fields: Vec::new(),
            static_methods: Vec::new(),
            computed_members: Vec::new(),
            decorators: Vec::new(),
            is_exported: true,
            is_nested: false,
            decl_stmt: None,
            alloc_width_hint: 0,
            specialized_from: None,
            aliases: Vec::new(),
        };
        let project_root = PathBuf::from("/repo");
        let mut class_canonical_path = HashMap::new();
        class_canonical_path.insert(
            &class as *const perry_hir::Class as usize,
            "/repo/node_modules/rxjs/src/internal/Observable.ts".to_string(),
        );

        assert_eq!(
            canonical_class_source_prefix(
                &class,
                &class_canonical_path,
                &project_root,
                &HashMap::new(),
                "node_modules_rxjs_src_index_ts",
            ),
            "node_modules_rxjs_src_internal_Observable_ts"
        );
    }

    #[test]
    fn canonical_class_source_prefix_falls_back_on_identity_collision() {
        // A cached ClassId collision must not silently misattribute the class,
        // even when both platform variants also share the same class name.
        let class = perry_hir::Class {
            id: 7,
            name: "ClientAbort".to_string(),
            type_params: Vec::new(),
            extends: None,
            extends_name: None,
            native_extends: None,
            extends_expr: None,
            heritage_lexically_shadowed: false,
            fields: Vec::new(),
            constructor: None,
            methods: Vec::new(),
            getters: Vec::new(),
            setters: Vec::new(),
            static_accessor_names: Vec::new(),
            static_accessor_fn_ids: Vec::new(),
            static_fields: Vec::new(),
            static_methods: Vec::new(),
            computed_members: Vec::new(),
            decorators: Vec::new(),
            is_exported: true,
            is_nested: false,
            decl_stmt: None,
            alloc_width_hint: 0,
            specialized_from: None,
            aliases: Vec::new(),
        };
        let project_root = PathBuf::from("/repo");
        let mut class_canonical_path = HashMap::new();
        let colliding_class = perry_hir::Class {
            name: "ClientAbort".to_string(),
            ..class.clone()
        };
        // Same id AND name, but a distinct HIR class object. This is the
        // platform-sibling collision that an id/name key cannot distinguish.
        class_canonical_path.insert(
            &colliding_class as *const perry_hir::Class as usize,
            "/repo/node_modules/opentui/chunk-bun.js".to_string(),
        );

        assert_eq!(
            canonical_class_source_prefix(
                &class,
                &class_canonical_path,
                &project_root,
                &HashMap::new(),
                "node_modules_effect_src_unstable_rpc_RpcSchema_ts",
            ),
            "node_modules_effect_src_unstable_rpc_RpcSchema_ts",
            "a same-id, same-name class must not steal this class's provenance"
        );
    }

    #[test]
    fn native_object_file_stem_sanitizes_module_names() {
        assert_eq!(
            native_object_file_stem("table-parser/lib/index"),
            "table_parser_lib_index"
        );
        assert_eq!(native_object_file_stem("///"), "_");
    }

    #[cfg(windows)]
    #[test]
    fn native_object_file_stem_avoids_windows_reserved_names() {
        assert_eq!(native_object_file_stem("con"), "con_");
        assert_eq!(
            native_object_file_stem("connected-domain"),
            "connected_domain"
        );
        assert_eq!(native_object_file_stem("aux"), "aux_");
        assert_eq!(native_object_file_stem("COM1"), "COM1_");
    }

    #[test]
    fn object_cache_root_prefers_package_ancestor() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("src");
        std::fs::create_dir_all(&src).unwrap();
        std::fs::write(dir.path().join("package.json"), "{}\n").unwrap();
        let input = src.join("main.ts");
        std::fs::write(&input, "console.log(1);\n").unwrap();

        assert_eq!(
            object_cache_project_root(&input, &src),
            dir.path().canonicalize().unwrap()
        );
    }
}
