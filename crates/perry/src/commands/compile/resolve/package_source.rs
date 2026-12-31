//! Where a package's readable source is: source maps, hybrid CJS emit and the TypeScript source entry.

use perry_parser::reads::{self, AskPath, Remembered};

use super::super::cjs_wrap::detect;
use super::*;

/// Append `.map` to a path's file name (`index.js` → `index.js.map`,
/// `index.d.ts` → `index.d.ts.map`). `Path::with_extension` cannot be used —
/// it would rewrite the trailing component instead (`index.d.ts` →
/// `index.d.map`).
pub(super) fn append_map_extension(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_os_string();
    name.push(".map");
    PathBuf::from(name)
}

/// Parse a source/declaration map and return the canonical path of its single
/// original source, when that source exists on disk and is a real TypeScript
/// source (`.ts`/`.tsx`/`.mts`/`.cts`, never a `.d.ts`).
///
/// Only a 1:1 emit is honored — a map carrying exactly one `sources` entry.
/// A bundler that folds many inputs into one output lists several `sources`,
/// and compiling any single one in place of the bundle would silently drop the
/// rest, so those are left to the emitted-file path.
pub(super) fn original_source_from_map_file(map_path: &Path) -> Option<PathBuf> {
    let content = reads::read_to_string(map_path).ok()?;
    let map: serde_json::Value = serde_json::from_str(&content).ok()?;
    let sources = map.get("sources")?.as_array()?;
    if sources.len() != 1 {
        return None;
    }
    let source = sources[0].as_str()?;
    let source_root = map
        .get("sourceRoot")
        .and_then(|v| v.as_str())
        .unwrap_or_default();
    // `sources` / `sourceRoot` are resolved relative to the map file's own
    // directory (the tsc / Node source-map convention). An absolute `source`
    // (or absolute `sourceRoot`) makes `join` discard the base, as intended.
    let map_dir = map_path.parent()?;
    let relative = if source_root.is_empty() {
        PathBuf::from(source)
    } else {
        Path::new(source_root).join(source)
    };
    // canonicalize both proves the file exists and normalizes the `../` hops a
    // `dist/ → src/` map almost always contains. A `webpack://`-style or other
    // non-filesystem `source` simply fails to canonicalize and is skipped.
    let canonical = map_dir.join(relative).ask_canonicalize().ok()?;
    if is_declaration_file(&canonical) {
        return None;
    }
    let is_ts_source = matches!(
        canonical.extension().and_then(|e| e.to_str()),
        Some("ts" | "tsx" | "mts" | "cts")
    );
    is_ts_source.then_some(canonical)
}

/// Recover the ORIGINAL TypeScript source that a compiled package entry was
/// emitted from by reading the declaration map (`*.d.ts.map`) or source map
/// (`*.js.map`) written next to it. This is the authoritative pointer to the
/// source — it survives non-`src/` layouts the name-based conventions in
/// [`resolve_package_source_entry`] cannot guess. (Issue #2569 step 5: prefer
/// original TS sources via source maps or declaration maps.)
///
/// The declaration map is consulted first: it exists specifically to link a
/// `.d.ts` back to the `.ts` it describes, so its `sources` are the cleanest
/// path to the original source. The JS source map is the fallback.
pub(super) fn original_source_via_map(entry: &Path) -> Option<PathBuf> {
    match source_named_by_maps(entry) {
        NamedSource::File(source) => Some(source),
        NamedSource::OneOfABundle | NamedSource::None => None,
    }
}

enum NamedSource {
    File(PathBuf),
    /// The declaration map names one source, the JavaScript map several.
    OneOfABundle,
    None,
}

/// A bundle has no single source, whatever its declaration map says: a bundled
/// declaration's map omits an entry file that only re-exports, and then lists
/// just the module behind it, whose export names can differ (#15179,
/// `@ai-sdk/provider-utils/experimental-decision`).
fn source_named_by_maps(entry: &Path) -> NamedSource {
    let js_map = append_map_extension(entry);
    let declared = declaration_sidecar_for_implementation(entry)
        .and_then(|declaration| original_source_from_map_file(&append_map_extension(&declaration)));
    match declared {
        Some(_) if map_lists_several_sources(&js_map) => NamedSource::OneOfABundle,
        Some(source) => NamedSource::File(source),
        None => original_source_from_map_file(&js_map).map_or(NamedSource::None, NamedSource::File),
    }
}

fn map_lists_several_sources(map_path: &Path) -> bool {
    reads::read_to_string(map_path)
        .ok()
        .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
        .and_then(|map| map.get("sources")?.as_array().map(|s| s.len() > 1))
        .unwrap_or(false)
}

/// A published CommonJS package can ship a TypeScript input that is not
/// directly executable as a Perry module, in which case Perry should keep
/// the package on its compiled JS emit instead of the raw source (matching
/// what Node actually runs) rather than following a source map / `src/`
/// convention to that source. Two known shapes trigger this, both narrow and
/// evidence-driven rather than a general "prefer JS" default:
///
/// - **ESM-plus-CJS-epilogue hybrid** (#6586): normal ESM declarations for
///   TypeScript plus a top-level `module.exports = ...` interop epilogue.
///   ESM classification leaves `module` unbound, while CJS wrapping would
///   move its `export` declarations inside an IIFE — neither executes.
/// - **Namespace/function declaration merging via `export =`** (#10662):
///   `namespace X { export class Y extends Z {} }` merged onto a same-named
///   `function X() {}` and exported with `export = X` — the shape
///   `agent-base` (an `axios` → `https-proxy-agent` transitive dependency)
///   uses. Perry's HIR lowers the namespace's exported members as static
///   fields against a synthetic class entity that is not the SAME runtime
///   value `export =` ends up exporting, so e.g. `pkg.Agent` reads back as
///   `undefined` and a downstream `class X extends pkg.Agent` throws "Class
///   extends value is not a constructor". Node can't run this non-erasable
///   TS syntax directly either (`--experimental-strip-types` rejects
///   `namespace`/`export =`), so such a package is never executed from its
///   raw `.ts` source in practice — only via its compiled emit.
pub(super) fn is_hybrid_cjs_emit_input(path: &Path) -> bool {
    static CACHE: OnceLock<Remembered<PathBuf, bool>> = OnceLock::new();

    let Ok(path) = path.ask_canonicalize() else {
        return false;
    };
    CACHE
        .get_or_init(Remembered::default)
        .get_or(path.clone(), || {
            let Ok(source) = reads::read_to_string(&path) else {
                return false;
            };
            let stripped = detect::strip_comments_and_strings(&source);
            (detect::has_top_level_esm(&stripped)
                && detect::has_top_level_module_exports_assignment(&stripped))
                || (detect::has_top_level_namespace_or_module_block(&stripped)
                    && detect::has_top_level_export_equals(&stripped))
        })
}

/// If a package's root TypeScript source is a hybrid CJS-emit input, keep the
/// entire package graph on its published JavaScript. Mixing a `dist` root with
/// source-mapped TypeScript subpaths creates duplicate module identities and
/// reintroduces source-only semantics that Node never executes (Ajv's
/// `dist/ajv.js` plus `lib/compile/codegen/index.ts` was the #6585/#6586
/// combination).
pub(super) fn package_entry_requires_cjs_emit(package_dir: &Path) -> bool {
    if let Some(entry) = resolve_package_entry(package_dir, None) {
        if is_js_file(&entry) {
            if original_source_via_map(&entry).is_some_and(|src| is_hybrid_cjs_emit_input(&src)) {
                return true;
            }
        } else if is_hybrid_cjs_emit_input(&entry) {
            return true;
        }
    }

    let src_index = package_dir.join("src").join("index");
    resolve_with_extensions(&src_index)
        .is_some_and(|src| !is_js_file(&src) && is_hybrid_cjs_emit_input(&src))
}

/// A package's TypeScript sources stand in for its published JavaScript
/// only when they are self-contained: every import of every source reachable
/// (by relative imports) from the sources its manifest's JavaScript targets
/// map to or mirror resolves, relatively, to a package installed beside it, or to a
/// built-in. Sources written against their monorepo do not run as shipped:
/// `tsconfig` path aliases (`@posthog/core`'s `@/utils`) and unpublished
/// workspace packages the published build bundles (`@supabase/supabase-js`'s
/// `@supabase/tracing`) left those imports unbound and the link failed on
/// symbols named after their bindings. Node runs the JavaScript; so does
/// Perry then, for the whole package (one identity per module, #6585).
/// Type-only statements are erased and not counted.
pub(super) fn package_sources_self_contained(package_dir: &Path) -> bool {
    static CACHE: OnceLock<Remembered<PathBuf, bool>> = OnceLock::new();
    let Ok(dir) = package_dir.ask_canonicalize() else {
        return true;
    };
    CACHE
        .get_or_init(Remembered::default)
        .get_or(dir.clone(), || sources_resolve(&dir))
}

pub(super) fn sources_resolve(package_dir: &Path) -> bool {
    let Some(manifest) = reads::read_to_string(package_dir.join("package.json"))
        .ok()
        .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
    else {
        return true;
    };
    let mut targets = Vec::new();
    for field in ["main", "module"] {
        if let Some(t) = manifest.get(field).and_then(|v| v.as_str()) {
            targets.push(t.to_string());
        }
    }
    fn leaves(v: &serde_json::Value, out: &mut Vec<String>) {
        match v {
            serde_json::Value::String(s) => out.push(s.clone()),
            serde_json::Value::Array(a) => a.iter().for_each(|x| leaves(x, out)),
            serde_json::Value::Object(o) => o.values().for_each(|x| leaves(x, out)),
            _ => {}
        }
    }
    if let Some(exports) = manifest.get("exports") {
        leaves(exports, &mut targets);
    }
    let entries = targets
        .iter()
        .filter(|t| !t.contains('*'))
        .filter_map(|t| resolve_with_extensions(&package_dir.join(t.trim_start_matches("./"))))
        .filter(|entry| is_js_file(entry));
    let mut queue: Vec<PathBuf> = Vec::new();
    for entry in entries {
        let named = source_named_by_maps(&entry);
        let bundled = matches!(named, NamedSource::OneOfABundle);
        let source = match named {
            NamedSource::File(source) => Some(source),
            _ => prefer_ts_source_for_package_entry(package_dir, entry),
        };
        match source {
            Some(source) => queue.push(source),
            // This target runs its bundle: other targets on their sources
            // would load the modules they share with it a second time.
            None if bundled => return false,
            None => {}
        }
    }
    queue.extend(resolve_with_extensions(
        &package_dir.join("src").join("index"),
    ));
    let mut seen: HashSet<PathBuf> = HashSet::new();
    queue.retain(|source| is_typescript_source(source) && seen.insert(source.clone()));
    while let Some(file) = queue.pop() {
        let Ok(text) = reads::read_to_string(&file) else {
            continue;
        };
        // `import.meta.env` is a bundler define: the published build replaced
        // it (`@better-auth/core`'s `BETTER_AUTH_VERSION`), and Node, which
        // provides no `import.meta.env`, runs that JavaScript; so does Perry.
        if reads_import_meta_env(&text) {
            return false;
        }
        for specifier in value_import_specifiers(&text) {
            if is_relative_specifier(&specifier) {
                match resolve_relative_import_path(&specifier, &file) {
                    Some(next) => {
                        if !is_js_file(&next)
                            && !is_declaration_file(&next)
                            && seen.insert(next.clone())
                        {
                            queue.push(next);
                        }
                    }
                    None => return false,
                }
                continue;
            }
            let bare = specifier.strip_prefix("node:").unwrap_or(&specifier);
            if specifier.starts_with("node:")
                || perry_hir::is_node_builtin_module(bare)
                || perry_hir::is_bare_prefix_only_builtin(&specifier)
                || specifier == "bun"
                || specifier.starts_with("bun:")
                || specifier.starts_with("perry/")
            {
                continue;
            }
            let (package, subpath) = parse_package_specifier(&specifier);
            let installed = file.ancestors().find_map(|dir| {
                let dep = package
                    .split('/')
                    .fold(dir.join("node_modules"), |path, part| path.join(part));
                dep.join("package.json").ask_is_file().then_some(dep)
            });
            let Some(dep) = installed else {
                return false;
            };
            // A `const enum` crosses a package boundary only at type level:
            // the published build inlined its members and the dependency's
            // JavaScript exports no such binding (`tldts` imports `FLAG` from
            // `tldts-core`). Node runs that JavaScript; so does Perry then.
            let names = named_imports_from(&text, &specifier);
            if !names.is_empty() && declares_const_enum(&dep, subpath.as_deref(), &names) {
                return false;
            }
        }
    }
    true
}

/// True when a module's code (not its comments or strings) reads
/// `import.meta.env`; a member chain ending in `.import.meta.env` is no
/// meta-property.
pub(super) fn reads_import_meta_env(text: &str) -> bool {
    static ENV: OnceLock<Option<perry_perex::tooling::Regex>> = OnceLock::new();
    let env = ENV.get_or_init(|| {
        perry_perex::tooling::Regex::new(r"(?:^|[^.$\w])import\s*\.\s*meta\s*(?:\?\.|\.)\s*env\b")
            .ok()
    });
    env.as_ref().is_some_and(|re| {
        re.is_match(&super::super::cjs_wrap::detect::strip_comments_and_strings(
            text,
        ))
    })
}

/// The specifiers of a module's value imports and re-exports (`import ..
/// from`, `export .. from`, `import "x"`, `import("x")`), not its `import
/// type` / `export type` statements.
pub(super) fn value_import_specifiers(text: &str) -> Vec<String> {
    static FROM: OnceLock<Option<perry_perex::tooling::Regex>> = OnceLock::new();
    static BARE: OnceLock<Option<perry_perex::tooling::Regex>> = OnceLock::new();
    let from = FROM.get_or_init(|| {
        perry_perex::tooling::Regex::new(
            r#"\b(?:import|export)(\s+type\b)?[^'";]*?\bfrom\s*['"]([^'"\n]+)['"]"#,
        )
        .ok()
    });
    let bare = BARE.get_or_init(|| {
        perry_perex::tooling::Regex::new(r#"\bimport\s*\(?\s*['"]([^'"\n]+)['"]"#).ok()
    });
    let mut out = Vec::new();
    if let Some(re) = from {
        for cap in re.captures_iter(text) {
            if cap.get(1).is_none()
                && let Some(m) = cap.get(2)
            {
                out.push(m.as_str().to_string());
            }
        }
    }
    if let Some(re) = bare {
        for cap in re.captures_iter(text) {
            if let Some(m) = cap.get(1) {
                out.push(m.as_str().to_string());
            }
        }
    }
    out
}

/// The names a module imports or re-exports by name from `specifier`
/// (`import { A, B as C } from "x"`, `import D, { A } from "x"`,
/// `export { A } from "x"`), not `import type` / `export type` ones nor
/// `type`-marked specifiers.
pub(super) fn named_imports_from(text: &str, specifier: &str) -> Vec<String> {
    static NAMED: OnceLock<Option<perry_perex::tooling::Regex>> = OnceLock::new();
    let named = NAMED.get_or_init(|| {
        perry_perex::tooling::Regex::new(
            r#"\b(?:import|export)\s+(?:[\w$]+\s*,\s*)?\{([^}]*)\}\s*from\s*['"]([^'"\n]+)['"]"#,
        )
        .ok()
    });
    let mut out = Vec::new();
    let Some(re) = named else {
        return out;
    };
    for cap in re.captures_iter(text) {
        if cap.get(2).map(|m| m.as_str()) != Some(specifier) {
            continue;
        }
        let Some(list) = cap.get(1) else {
            continue;
        };
        for item in list.as_str().split(',') {
            let item = item.trim();
            if item.is_empty() || item.starts_with("type ") {
                continue;
            }
            let name = item.split_whitespace().next().unwrap_or("");
            if !name.is_empty() {
                out.push(name.to_string());
            }
        }
    }
    out
}

/// True when the declarations of the installed package `package_dir` (its
/// `types` entry for `subpath` and the declaration files it re-exports)
/// declare one of `names` as a `const enum`.
pub(super) fn declares_const_enum(
    package_dir: &Path,
    subpath: Option<&str>,
    names: &[String],
) -> bool {
    let patterns: Vec<perry_perex::tooling::Regex> = names
        .iter()
        .filter_map(|name| {
            perry_perex::tooling::Regex::new(&format!(
                r"\bconst\s+enum\s+{}(?:[^\w$]|$)",
                perry_perex::tooling::escape(name)
            ))
            .ok()
        })
        .collect();
    let Some(entry) = resolve_package_declaration_entry(package_dir, subpath, None) else {
        return false;
    };
    any_declaration(entry, |text| patterns.iter().any(|re| re.is_match(text)))
}

/// True when `matches` holds for the text of the declaration file `entry` or
/// of one it reaches by relative re-exports and imports, each read once.
pub(super) fn any_declaration(entry: PathBuf, mut matches: impl FnMut(&str) -> bool) -> bool {
    static FROM: OnceLock<Option<perry_perex::tooling::Regex>> = OnceLock::new();
    let from = FROM
        .get_or_init(|| perry_perex::tooling::Regex::new(r#"\bfrom\s*['"](\.[^'"\n]*)['"]"#).ok());
    let mut queue = vec![entry];
    let mut seen: HashSet<PathBuf> = HashSet::new();
    while let Some(declaration) = queue.pop() {
        // Folders that import each other through `../` spell one file in ever
        // longer ways: only its canonical path ends the walk.
        let Ok(declaration) = declaration.ask_canonicalize() else {
            continue;
        };
        if !seen.insert(declaration.clone()) {
            continue;
        }
        let Ok(text) = reads::read_to_string(&declaration) else {
            continue;
        };
        if matches(&text) {
            return true;
        }
        let (Some(re), Some(dir)) = (from.as_ref(), declaration.parent()) else {
            continue;
        };
        for cap in re.captures_iter(&text) {
            let Some(spec) = cap.get(1) else {
                continue;
            };
            let spec = spec.as_str();
            let stem = spec
                .strip_suffix(".js")
                .or_else(|| spec.strip_suffix(".mjs"))
                .or_else(|| spec.strip_suffix(".cjs"))
                .unwrap_or(spec);
            let base = dir.join(stem);
            let declaration_file = base
                .file_name()
                .map(|n| base.with_file_name(format!("{}.d.ts", n.to_string_lossy())));
            for candidate in [declaration_file, Some(base.join("index.d.ts"))]
                .into_iter()
                .flatten()
            {
                if candidate.ask_is_file() {
                    queue.push(candidate);
                    break;
                }
            }
        }
    }
    false
}

/// Only TypeScript stands in for a package's published JavaScript: a data file
/// of the same name beside the sources is another module.
fn is_typescript_source(path: &Path) -> bool {
    !is_declaration_file(path)
        && path
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| matches!(ext, "ts" | "tsx" | "mts" | "cts"))
}

/// Resolve package entry preferring TypeScript source over compiled JS output.
/// Used for compile_packages where we want to compile from TS source, not bundled JS.
pub(in crate::commands::compile) fn resolve_package_source_entry(
    package_dir: &Path,
    subpath: Option<&str>,
) -> Option<PathBuf> {
    if package_entry_requires_cjs_emit(package_dir) || !package_sources_self_contained(package_dir)
    {
        return None;
    }

    let normal_entry = resolve_package_entry(package_dir, subpath);

    // #2569 step 5: the most authoritative pointer to a package's original
    // TypeScript source is the declaration/source map its build wrote next to
    // the emitted entry — it records the exact source path even when the
    // layout does not follow the `src/` ⇄ `dist/` naming the heuristics below
    // assume. Consult it for the actual resolved entry first; fall through to
    // the name-based conventions when no usable map is present.
    if let Some(entry) = normal_entry.as_ref()
        && is_js_file(entry)
        && let Some(original) = original_source_via_map(entry)
        && !is_hybrid_cjs_emit_input(&original)
    {
        return Some(original);
    }

    // For subpaths, a package.json "exports" entry that names the subpath is
    // authoritative, as in Node and Bun: when it points at TypeScript source,
    // or at an emit whose source mirror exists, that file is the module.
    // `@opencode/tui` maps `./mini/tool` to `src/mini/tool.public.ts` next to
    // an unrelated `src/mini/tool.ts`; guessing `src/<subpath>` first bound
    // importers to the wrong file. The `src/<subpath>` shorthand is only a
    // fallback for a subpath whose exports target is JS with no source
    // mirror, or that exports does not define. Falling back to src/index.ts
    // for a subpath misroutes imports like `@tanstack/router-core/isServer`
    // to the root barrel and leaves callers linked against symbols that the
    // root never exports.
    if let Some(sub) = subpath {
        if package_exports_define(package_dir, &format!("./{sub}"))
            && let Some(source) = normal_entry
                .clone()
                .and_then(|entry| prefer_ts_source_for_package_entry(package_dir, entry))
        {
            return Some(source);
        }
        let src_path = package_dir.join("src").join(sub);
        if let Some(resolved) = resolve_with_extensions(&src_path)
            && is_typescript_source(&resolved)
            && !is_hybrid_cjs_emit_input(&resolved)
        {
            return Some(resolved);
        }

        let normal_entry = normal_entry?;
        return prefer_ts_source_for_package_entry(package_dir, normal_entry);
    }

    // Try src/index.ts (most common TS source entry)
    let src_index = package_dir.join("src").join("index");
    if let Some(resolved) = resolve_with_extensions(&src_index)
        && is_typescript_source(&resolved)
        && !is_hybrid_cjs_emit_input(&resolved)
    {
        return Some(resolved);
    }

    // Try using normal entry resolution but prefer TS over JS
    let normal_entry = normal_entry?;
    prefer_ts_source_for_package_entry(package_dir, normal_entry)
}

/// True when the package.json `exports` field of `package_dir` is a subpath
/// map (keys start with `.`) with an entry for `export_key`, exact or by
/// pattern. The sugar forms (a string, an array or a condition object) only
/// define the package root `.`.
pub(super) fn package_exports_define(package_dir: &Path, export_key: &str) -> bool {
    let Ok(content) = reads::read_to_string(package_dir.join("package.json")) else {
        return false;
    };
    let Ok(pkg) = serde_json::from_str::<serde_json::Value>(&content) else {
        return false;
    };
    let Some(exports) = pkg.get("exports") else {
        return false;
    };
    let is_subpath_map = exports
        .as_object()
        .is_some_and(|map| map.keys().all(|key| key.starts_with('.')));
    is_subpath_map && !resolve_exports_candidates(exports, export_key).is_empty()
}

pub(super) fn prefer_ts_source_for_package_entry(
    package_dir: &Path,
    normal_entry: PathBuf,
) -> Option<PathBuf> {
    if !is_js_file(&normal_entry) {
        return Some(normal_entry);
    }

    // Try native TypeScript equivalents of the JS entry first, in the
    // same preference order used by resolve_with_extensions.
    for ext in ["ts", "tsx", "mts"] {
        let ts_path = normal_entry.with_extension(ext);
        if ts_path.ask_is_file() && !is_hybrid_cjs_emit_input(&ts_path) {
            return Some(ts_path);
        }
    }
    // Check src/ directory mirror of lib/ or dist/ path
    if let Ok(rel) = normal_entry.strip_prefix(package_dir) {
        let rel_str = rel.to_string_lossy();
        if rel_str.starts_with("lib") || rel_str.starts_with("dist") {
            let stripped = if rel_str.starts_with("lib") {
                rel.strip_prefix("lib")
            } else {
                rel.strip_prefix("dist")
            };
            if let Ok(rest) = stripped {
                for ext in ["ts", "tsx", "mts"] {
                    let src_equiv = package_dir.join("src").join(rest).with_extension(ext);
                    if src_equiv.ask_is_file() && !is_hybrid_cjs_emit_input(&src_equiv) {
                        return Some(src_equiv);
                    }
                }
            }
        }
    }

    None
}
