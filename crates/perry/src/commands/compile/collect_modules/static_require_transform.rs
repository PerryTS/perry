use perry_parser::reads::{self, AskPath};
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::OnceLock;

use perry_perex::tooling::Regex;

use crate::commands::compile::require_scan::{declares_require, literal_calls};
use serde::Deserialize;
use serde::de::{MapAccess, SeqAccess, Visitor};

use super::parse_package_specifier;
use crate::commands::compile::cjs_wrap::detect::strip_comments_and_strings;

#[cfg(test)]
fn transform_static_literal_requires(
    source: &str,
    compile_packages: &HashSet<String>,
    module_dir: &Path,
) -> String {
    transform_static_literal_requires_with_bunfs(
        source,
        compile_packages,
        module_dir,
        &module_dir.join("index.js"),
        None,
        false,
    )
    .0
}

/// The source, and the modules it now imports because a request for them stays
/// a call at run time.
///
/// `replace_json_requires`: the module is one the CommonJS wrapper does not
/// rewrite (its `require` is the ambient one, with no per-module shim).
pub(super) fn transform_static_literal_requires_with_bunfs(
    source: &str,
    compile_packages: &HashSet<String>,
    module_dir: &Path,
    source_path: &Path,
    bunfs_root: Option<&Path>,
    replace_json_requires: bool,
) -> (String, HashSet<std::path::PathBuf>) {
    let create_require_aliases = collect_create_require_aliases(source);
    let mut require_aliases =
        collect_create_require_aliases_from_decls(source, &create_require_aliases);
    // `createRequire(import.meta.url)("pkg")` with no binding in between: the
    // call expression itself is the module-relative require.
    for create_alias in &create_require_aliases {
        for call in create_require_call_re(create_alias).find_iter(source) {
            require_aliases.insert(call.as_str().to_string());
        }
    }
    // #9202: `const require = createRequire(import.meta.url)` binds a
    // module-relative alias, not the ambient global — it must not take the
    // bare-global JSON replacement below (whose whole point is that a global
    // `require` has NO module-relative base to resolve against).
    let require_is_create_require_bound = require_aliases.contains("require");
    if !require_is_shadowed_by_non_create_require(source, &require_aliases) {
        require_aliases.insert("require".to_string());
    }
    // Each alias's `alias.resolve("spec")` and `alias("spec")` sites.
    let sites: Vec<_> = require_aliases
        .into_iter()
        .map(|alias| {
            let resolves = literal_calls(source, &format!("{alias}.resolve"));
            let calls = literal_calls(source, &alias);
            (alias, resolves, calls)
        })
        .collect();
    if sites
        .iter()
        .all(|(_, resolves, calls)| resolves.is_empty() && calls.is_empty())
    {
        return (source.to_string(), HashSet::new());
    }

    let masked_source = strip_comments_and_strings(source);

    // #6873: classify each specifier as OPTIONAL — every one of its call sites
    // sits inside a `try` block. One unguarded use makes it load-bearing, so
    // the whole specifier stays mandatory.
    let mut optional_specs: HashMap<String, bool> = HashMap::new();
    for (_, _, calls) in &sites {
        for call in calls {
            // Skip matches that only exist inside a comment or string literal
            // — their span is blank in the masked copy. Same filter the
            // hoisting loop below applies. Without it a phantom mention like
            // `// fallback: require("./generated")` outside a `try` would
            // flip a genuinely optional specifier back to mandatory and
            // reintroduce the #6873 hard error.
            if !is_bare_call(&masked_source, call.start, call.end) {
                continue;
            }
            let in_try = is_inside_try_block(&masked_source, call.start);
            optional_specs
                .entry(call.spec.to_string())
                .and_modify(|all_in_try| *all_in_try &= in_try)
                .or_insert(in_try);
        }
    }

    let mut imported_specs = HashMap::new();
    let mut imports = Vec::new();
    let mut discovered_side_effects = HashSet::new();
    let mut commonjs_targets = HashMap::new();
    let mut replacements = Vec::new();
    let mut next_id = 0usize;
    // One static edge function per target (`__perry_require_static_N`).
    let mut edges: HashMap<std::path::PathBuf, String> = HashMap::new();
    let mut edge_fns = String::new();
    for (alias, resolves, calls) in sites {
        for call in resolves {
            if !is_bare_call(&masked_source, call.start, call.end) {
                continue;
            }
            let specifier = call.spec;
            if let Some(target) = resolve_static_require(module_dir, specifier, bunfs_root)
                && discovered_side_effects.insert(target.clone())
            {
                let binding = unique_lazy_require_name(source, &mut next_id);
                imports.push(format!(
                    "import {binding} from {:?};",
                    target.to_string_lossy()
                ));
            }
        }
        for call in calls {
            if !is_bare_call(&masked_source, call.start, call.end) {
                continue;
            }
            let specifier = call.spec;
            // A package Perry implements natively is one module for every
            // loader: the resolver sends the specifier to the native bucket,
            // and the call binds the value a bare `require` literal lowers to
            // (`register_require_namespace_binding`). That is the module's
            // CommonJS default namespace when it has one (`import x from`
            // binds the same view), else its namespace. The package's npm
            // files are not part of the program.
            if is_native_package_specifier(specifier, compile_packages) {
                let temp = imported_specs
                    .entry(specifier.to_string())
                    .or_insert_with(|| {
                        let temp = unique_temp_name(source, &mut next_id);
                        imports.push(if perry_dispatch::has_cjs_default_namespace(specifier) {
                            format!("import {temp} from {:?};", specifier)
                        } else {
                            format!("import * as {temp} from {:?};", specifier)
                        });
                        temp
                    })
                    .clone();
                replacements.push((call.start, call.end, temp));
                continue;
            }
            let require_target = resolve_static_require(module_dir, specifier, bunfs_root);
            if should_leave_runtime_require(specifier, compile_packages) {
                if let Some(target) = require_target.as_ref()
                    && discovered_side_effects.insert(target.clone())
                {
                    let binding = unique_lazy_require_name(source, &mut next_id);
                    imports.push(format!(
                        "import {binding} from {:?};",
                        target.to_string_lossy()
                    ));
                }
                continue;
            }
            // A missing file or an exports-blocked package subpath is a runtime
            // createRequire error, never a hard AOT import. This also covers
            // callbacks declared outside the `try` that eventually invokes
            // them; lexical try detection alone cannot see that control flow.
            if alias != "require"
                && require_target.is_none()
                && (is_relative_or_absolute_specifier(specifier)
                    || package_subpath_is_blocked(module_dir, specifier))
            {
                continue;
            }
            // #6873: hoisting `try { x = require("./gen") } catch {}` to a
            // top-level `import * as` discards both the guard and the catch,
            // and an unresolvable namespace import is a hard build error
            // (#629). Node and Bun instead throw at the call and let the catch
            // swallow it. When an optional specifier does not resolve on disk,
            // leave the call as a runtime `require` — that path already
            // reproduces Node exactly (it is what bare package specifiers do).
            //
            // Resolvable optional requires keep being hoisted, so a module
            // that IS present still gets compiled in and loads.
            if optional_specs.get(specifier).copied().unwrap_or(false) && require_target.is_none() {
                continue;
            }
            // CJS, JSON, native addons, and custom extensions need the runtime
            // `require` path: it owns Node's cache/record/extension-hook
            // semantics. The side-effect import only makes the statically-known
            // module part of the AOT graph.
            if let Some(target) = require_target.as_ref() {
                let is_native_addon =
                    target.extension().and_then(|extension| extension.to_str()) == Some("node");
                // #10758: an ESM-shaped TypeScript source can still contain a
                // literal `require("./data.json")` (mongodb reads its own
                // package.json this way). Unlike a CJS-wrapped source it has
                // no per-module `require` shim, so leaving the call in place
                // resolves it relative to the process entry instead of the
                // importing module. The JSON loader's default export is the
                // same cached object a static require returns, so use that
                // binding directly for unwrapped ESM modules.
                // #9202: only the AMBIENT global takes this shortcut. A
                // `createRequire`-derived alias already carries the
                // module-relative base into the runtime `require` closure, so
                // its JSON call must go through the runtime loader — the sole
                // owner of `require.cache` (`module_require.rs`'s
                // `cache_exports`/`require_path`). Replacing it with a static
                // import left `require.cache[resolved]` undefined and made the
                // fixture's own `cache!.exports` read throw.
                if replace_json_requires
                    && alias == "require"
                    && !require_is_create_require_bound
                    && target.extension().and_then(|extension| extension.to_str()) == Some("json")
                {
                    let binding = unique_temp_name(source, &mut next_id);
                    imports.push(format!(
                        "import {binding} from {:?};",
                        target.to_string_lossy()
                    ));
                    replacements.push((call.start, call.end, binding));
                    continue;
                }
                if !matches!(
                    target.extension().and_then(|e| e.to_str()),
                    Some("ts" | "tsx" | "mts" | "cts" | "js" | "mjs")
                ) || *commonjs_targets.entry(target.clone()).or_insert_with(|| {
                    // A .js/.ts CommonJS target also needs the lazy loader:
                    // an ESM namespace is not its module.exports value, and
                    // hoisting the load would execute conditional requires.
                    reads::read_to_string(target).is_ok_and(|source| {
                        crate::commands::compile::cjs_wrap::is_commonjs_file(&source, target)
                    })
                }) {
                    if !is_native_addon && discovered_side_effects.insert(target.clone()) {
                        let binding = unique_lazy_require_name(source, &mut next_id);
                        imports.push(format!(
                            "import {binding} from {:?};",
                            target.to_string_lossy()
                        ));
                    }
                    // In a module the wrapper does not rewrite, the ambient
                    // `require` of a compiled CommonJS module is the same
                    // static edge the wrapper writes (design CJS_LINK §2.2):
                    // the census counts a literal require as exact, so in a
                    // closed program nothing publishes into the loader's path
                    // registry and the call must read the target's record.
                    // A program that is not closed keeps the loader call.
                    if replace_json_requires
                        && alias == "require"
                        && !require_is_create_require_bound
                        && let Some(edge_target) =
                            crate::commands::compile::cjs_wrap::static_edge_target(
                                specifier,
                                source_path,
                                Some(compile_packages.into()),
                                None,
                            )
                    {
                        let edge = edges
                                .entry(edge_target.clone())
                                .or_insert_with(|| {
                                    let (record, edge) = unique_static_edge_names(source, &mut next_id);
                                    imports.push(format!(
                                        "import {{ {} as {record} }} from {:?};",
                                        perry_hir::CJS_RECORD_EXPORT,
                                        edge_target.to_string_lossy()
                                    ));
                                    edge_fns.push_str(&format!(
                                        "\nfunction {edge}() {{ if (__perry_cjs_open()) {{ return require({}); }} else {{ return __perry_cjs_init({record}).exports; }} }}",
                                        serde_json::to_string(specifier).expect("specifier is JSON encodable")
                                    ));
                                    edge
                                })
                                .clone();
                        replacements.push((call.start, call.end, format!("{edge}()")));
                    }
                    continue;
                }
            }
            let temp = imported_specs
                .entry(specifier.to_string())
                .or_insert_with(|| {
                    let temp = unique_temp_name(source, &mut next_id);
                    let source = format!("{specifier:?}");
                    imports.push(match &require_target {
                        Some(target) => {
                            crate::commands::compile::cjs_wrap::required_esm::import_statement(
                                target, &temp, &source,
                            )
                        }
                        None => format!("import * as {temp} from {source};"),
                    });
                    temp
                })
                .clone();
            replacements.push((call.start, call.end, temp));
        }
    }

    if imports.is_empty() {
        return (source.to_string(), HashSet::new());
    }
    replacements.sort_by_key(|(start, _, _)| *start);
    let mut transformed = source.to_string();
    for (start, end, replacement) in replacements.into_iter().rev() {
        transformed.replace_range(start..end, &replacement);
    }
    // Function declarations hoist: appended, they shift no source line.
    transformed.push_str(&edge_fns);
    (
        prepend_imports_preserving_shebang(&transformed, &imports),
        discovered_side_effects,
    )
}

fn is_bare_call(masked_source: &str, start: usize, end: usize) -> bool {
    // The scan excludes an adjacent dot, but whitespace/comments can separate
    // it from the method name. Keep `import.meta . require(...)` and ordinary
    // object methods intact; only identifier calls belong to this transform.
    !masked_source[..start].trim_end().ends_with('.')
        && !masked_source[start..end]
            .bytes()
            .all(|b| b.is_ascii_whitespace())
}

pub(in crate::commands::compile) fn resolve_static_require(
    module_dir: &Path,
    specifier: &str,
    bunfs_root: Option<&Path>,
) -> Option<std::path::PathBuf> {
    if specifier.starts_with(crate::commands::compile::resolve::BUNFS_ROOT_PREFIX) {
        return bunfs_root.and_then(|root| {
            crate::commands::compile::resolve::resolve_bunfs_import_path(specifier, root)
        });
    }
    if is_relative_or_absolute_specifier(specifier) {
        let base = if std::path::Path::new(specifier).is_absolute() {
            std::path::PathBuf::from(specifier)
        } else {
            module_dir.join(specifier)
        };
        return resolve_require_path(&base);
    }

    let (package, subpath) = super::parse_package_specifier(specifier);
    for node_modules in crate::commands::compile::resolve::ancestor_node_modules_dirs(module_dir) {
        let package_dir = node_modules.join(&package);
        if !package_dir.ask_is_dir() {
            continue;
        }
        let package_json = reads::read_to_string(package_dir.join("package.json")).ok();
        if let Some(text) = package_json {
            let manifest: PackageManifest = serde_json::from_str(&text).ok()?;
            if let Some(exports) = manifest.exports.as_ref() {
                let key = subpath
                    .as_deref()
                    .map(|s| format!("./{s}"))
                    .unwrap_or_else(|| ".".to_string());
                let target = resolve_require_exports(exports, &key)?;
                return resolve_require_path(&package_dir.join(target));
            }
            if let Some(subpath) = subpath.as_deref() {
                return resolve_require_path(&package_dir.join(subpath));
            }
        }
        return resolve_require_path(&package_dir);
    }
    None
}

/// Each request that the `exports` map of the package at `package_dir` names in
/// full, and the file a `require` of it loads. A pattern (`./*`) names none.
pub(in crate::commands::compile) fn exported_requests(
    package_dir: &Path,
) -> Vec<(String, std::path::PathBuf)> {
    let Some(PackageManifest {
        name: Some(name),
        exports: Some(exports),
        ..
    }) = reads::read_to_string(package_dir.join("package.json"))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
    else {
        return Vec::new();
    };
    let keys: Vec<&str> = match &exports {
        OrderedJson::Object(map) if map.iter().any(|(key, _)| key.starts_with('.')) => {
            map.iter().map(|(key, _)| key.as_str()).collect()
        }
        _ => vec!["."],
    };
    keys.into_iter()
        .filter(|key| key.starts_with('.') && !key.contains('*'))
        .filter_map(|key| {
            let target = resolve_require_exports(&exports, key)?;
            let file = require_file(&package_dir.join(target))?;
            Some((format!("{name}{}", &key[1..]), file))
        })
        .collect()
}

fn package_subpath_is_blocked(module_dir: &Path, specifier: &str) -> bool {
    if is_relative_or_absolute_specifier(specifier) {
        return false;
    }
    let (package, subpath) = super::parse_package_specifier(specifier);
    for node_modules in crate::commands::compile::resolve::ancestor_node_modules_dirs(module_dir) {
        let package_dir = node_modules.join(&package);
        if !package_dir.ask_is_dir() {
            continue;
        }
        let Ok(text) = reads::read_to_string(package_dir.join("package.json")) else {
            return false;
        };
        let Ok(manifest) = serde_json::from_str::<PackageManifest>(&text) else {
            return false;
        };
        let Some(exports) = manifest.exports.as_ref() else {
            return false;
        };
        let key = subpath
            .as_deref()
            .map(|path| format!("./{path}"))
            .unwrap_or_else(|| ".".to_string());
        return resolve_require_exports(exports, &key).is_none();
    }
    false
}

fn resolve_require_path(path: &Path) -> Option<std::path::PathBuf> {
    if let Some(file) = require_file(path) {
        return Some(file);
    }
    if !path.ask_is_dir() {
        return None;
    }
    let main = reads::read_to_string(path.join("package.json"))
        .ok()
        .and_then(|text| serde_json::from_str::<PackageManifest>(&text).ok())
        .and_then(|manifest| manifest.main?.as_str().map(str::to_string));
    // Node reads no second `package.json` for what "main" names, so a "main"
    // that leads back to this directory ends.
    main.filter(|main| !main.is_empty())
        .and_then(|main| {
            let target: std::path::PathBuf = path.join(main).components().collect();
            require_file(&target).or_else(|| require_index(&target))
        })
        .or_else(|| require_index(path))
}

const REQUIRE_EXTENSIONS: [&str; 7] = ["ts", "tsx", "mts", "cts", "js", "json", "node"];

fn require_file(path: &Path) -> Option<std::path::PathBuf> {
    if path.ask_is_file() {
        return path.ask_canonicalize().ok();
    }
    for ext in REQUIRE_EXTENSIONS {
        let mut candidate = path.as_os_str().to_os_string();
        candidate.push(".");
        candidate.push(ext);
        let candidate = std::path::PathBuf::from(candidate);
        if candidate.ask_is_file() {
            return candidate.ask_canonicalize().ok();
        }
    }
    None
}

fn require_index(dir: &Path) -> Option<std::path::PathBuf> {
    REQUIRE_EXTENSIONS
        .iter()
        .map(|ext| dir.join(format!("index.{ext}")))
        .find(|candidate| candidate.ask_is_file())
        .and_then(|index| index.ask_canonicalize().ok())
}

#[derive(Deserialize)]
struct PackageManifest {
    name: Option<String>,
    main: Option<serde_json::Value>,
    exports: Option<OrderedJson>,
}

enum OrderedJson {
    String(String),
    Array(Vec<Self>),
    Object(Vec<(String, Self)>),
    Other,
}

impl<'de> Deserialize<'de> for OrderedJson {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        struct OrderedJsonVisitor;

        impl<'de> Visitor<'de> for OrderedJsonVisitor {
            type Value = OrderedJson;

            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("a JSON value")
            }

            fn visit_str<E>(self, value: &str) -> Result<Self::Value, E> {
                Ok(OrderedJson::String(value.to_owned()))
            }

            fn visit_string<E>(self, value: String) -> Result<Self::Value, E> {
                Ok(OrderedJson::String(value))
            }

            fn visit_seq<A>(self, mut seq: A) -> Result<Self::Value, A::Error>
            where
                A: SeqAccess<'de>,
            {
                let mut values = Vec::new();
                while let Some(value) = seq.next_element()? {
                    values.push(value);
                }
                Ok(OrderedJson::Array(values))
            }

            fn visit_map<A>(self, mut map: A) -> Result<Self::Value, A::Error>
            where
                A: MapAccess<'de>,
            {
                let mut values = Vec::new();
                while let Some(value) = map.next_entry()? {
                    values.push(value);
                }
                Ok(OrderedJson::Object(values))
            }

            fn visit_bool<E>(self, _: bool) -> Result<Self::Value, E> {
                Ok(OrderedJson::Other)
            }

            fn visit_i64<E>(self, _: i64) -> Result<Self::Value, E> {
                Ok(OrderedJson::Other)
            }

            fn visit_u64<E>(self, _: u64) -> Result<Self::Value, E> {
                Ok(OrderedJson::Other)
            }

            fn visit_f64<E>(self, _: f64) -> Result<Self::Value, E> {
                Ok(OrderedJson::Other)
            }

            fn visit_unit<E>(self) -> Result<Self::Value, E> {
                Ok(OrderedJson::Other)
            }
        }

        deserializer.deserialize_any(OrderedJsonVisitor)
    }
}

/// The target of the pattern key (`./sub/*`) that names `key` most closely, and
/// what the star stands for.
fn pattern_target<'a, 'k>(
    entries: &'a [(String, OrderedJson)],
    key: &'k str,
) -> Option<(&'a OrderedJson, &'k str)> {
    entries
        .iter()
        .filter_map(|(name, target)| {
            let (prefix, suffix) = name.split_once('*')?;
            let matched = key.strip_prefix(prefix)?.strip_suffix(suffix)?;
            (!matched.is_empty()).then_some((prefix.len(), name.len(), target, matched))
        })
        .max_by_key(|(prefix, name, ..)| (*prefix, *name))
        .map(|(_, _, target, matched)| (target, matched))
}

fn resolve_require_exports(exports: &OrderedJson, key: &str) -> Option<String> {
    match exports {
        OrderedJson::String(target) => Some(target.clone()),
        OrderedJson::Array(items) => items
            .iter()
            .find_map(|item| resolve_require_exports(item, key)),
        OrderedJson::Object(map) => {
            if let Some((_, target)) = map.iter().find(|(name, _)| name == key) {
                return resolve_require_exports(target, key);
            }
            if let Some((target, matched)) = pattern_target(map, key) {
                return resolve_require_exports(target, key)
                    .map(|target| target.replace('*', matched));
            }
            for (condition, target) in map {
                if matches!(condition.as_str(), "node" | "require" | "default")
                    && let Some(resolved) = resolve_require_exports(target, key)
                {
                    return Some(resolved);
                }
            }
            None
        }
        _ => None,
    }
}

fn prepend_imports_preserving_shebang(source: &str, imports: &[String]) -> String {
    let mut prefix = imports.join("\n");
    prefix.push('\n');
    if source.starts_with("#!") {
        if let Some(line_end) = source.find('\n') {
            let mut out = String::new();
            out.push_str(&source[..=line_end]);
            out.push_str(&prefix);
            out.push_str(&source[line_end + 1..]);
            return out;
        }
        return format!("{source}\n{prefix}");
    }
    prefix.push_str(source);
    prefix
}

const ID: &str = r"[A-Za-z_$][A-Za-z0-9_$]*";
const DOT: &str = r"\s*\??\.\s*";
/// An optional type annotation of a binding.
const ANNOTATION: &str = r"(?:\s*:\s*[^=;\n]+)?";
/// What may follow an initializer that is the whole value of its binding: a
/// type assertion, then the end of the statement or a comment.
const INITIALIZER_END: &str = r"!?(?:[^\S\n]+as[^\S\n][^;\n]*)?[^\S\n]*(?:;|$|//|/\*)";

/// Every name a `createRequire` from `"module"` is reachable under: ESM named,
/// default and namespace imports, and destructuring, bindings and inline uses
/// of an expression that evaluates to the module: `require("module")` or
/// `process.getBuiltinModule("module")`.
/// A literal require through any of them is the same module-relative require
/// (one specifier, one resolution), so each one must be recognised.
fn collect_create_require_aliases(source: &str) -> HashSet<String> {
    // Only a `createRequire` that is named somewhere yields an alias: skip the
    // regex scans over a source that never names it.
    if !source.contains("createRequire") {
        return HashSet::new();
    }
    const MODULE: &str = r#"['"](?:node:)?module['"]"#;
    static IMPORT_RE: OnceLock<Regex> = OnceLock::new();
    let import_re = IMPORT_RE.get_or_init(|| {
        Regex::new(&format!(
            r"(?m)^[^\S\n]*import\s+(?:(?P<def>{ID})\s*,?\s*)?(?:\*\s*as\s+(?P<ns>{ID})|\{{(?P<specs>[^}}]*)\}})?\s*from\s*{MODULE}"
        ))
        .expect("module import regex")
    });
    let mut loaders = builtin_module_loaders(source);
    loaders.push("require".to_string());
    // No boundary before the loader: every use of an alias checks its own.
    let module_expr = format!(
        r"(?:{})\s*(?:\?\.\s*)?\(\s*{MODULE}\s*\)",
        loaders.join("|")
    );
    let destructure_re = Regex::new(&format!(
        r"(?m)^[^\S\n]*(?:const|let|var)\s*\{{(?P<specs>[^}}]*)\}}{ANNOTATION}\s*=\s*{module_expr}"
    ))
    .expect("module destructuring regex");
    let binding_re = Regex::new(&format!(
        r"(?m)^[^\S\n]*(?:const|let|var)\s+(?P<ns>{ID}){ANNOTATION}\s*=\s*{module_expr}{INITIALIZER_END}"
    ))
    .expect("module binding regex");
    let inline_re = Regex::new(&format!(r"{module_expr}!?{DOT}createRequire"))
        .expect("inline module createRequire regex");

    let mut aliases = HashSet::new();
    for cap in import_re.captures_iter(source) {
        // `import type { createRequire } from "module"` binds no value.
        if let Some(default) = cap.name("def").filter(|name| name.as_str() != "type") {
            aliases.insert(format!("{}.createRequire", default.as_str()));
        }
        if let Some(namespace) = cap.name("ns") {
            aliases.insert(format!("{}.createRequire", namespace.as_str()));
        }
        if let Some(specs) = cap.name("specs") {
            aliases.extend(names_bound_to("createRequire", specs.as_str(), "as "));
        }
    }
    for cap in destructure_re.captures_iter(source) {
        if let Some(specs) = cap.name("specs") {
            aliases.extend(names_bound_to("createRequire", specs.as_str(), ":"));
        }
    }
    for cap in binding_re.captures_iter(source) {
        if let Some(namespace) = cap.name("ns") {
            aliases.insert(format!("{}.createRequire", namespace.as_str()));
        }
    }
    for inline in inline_re.find_iter(source) {
        aliases.insert(inline.as_str().to_string());
    }
    aliases
}

/// The local names a specifier list (`{ a, b as c }` or `{ a, b: c }`) binds
/// the export `name` to.
fn names_bound_to<'a>(
    name: &'a str,
    specs: &'a str,
    separator: &'a str,
) -> impl Iterator<Item = String> + 'a {
    specs.split(',').filter_map(move |part| {
        let rest = part.trim().strip_prefix(name)?;
        let local = if rest.is_empty() {
            name
        } else {
            rest.trim_start().strip_prefix(separator)?.trim()
        };
        is_identifier(local).then(|| local.to_string())
    })
}

/// Regex sources for the callees that are Node's `process.getBuiltinModule`:
/// the member of the global `process`, and the local names bound to it. A
/// method of the same name on any other object is the program's own loader,
/// whose calls must reach it at run time.
fn builtin_module_loaders(source: &str) -> Vec<String> {
    if !source.contains("getBuiltinModule") {
        return Vec::new();
    }
    const PROCESS_MODULE: &str = r#"['"](?:node:)?process['"]"#;
    const GLOBAL: &str = r"(?:globalThis|global|\(\s*(?:globalThis|global)\s+as\s[^()\n]*\))";
    let global_process = format!(r"{GLOBAL}!?{DOT}process");
    // A module that declares its own `process` reaches Node's only through
    // the global object, unless the declaration is that same object.
    let process_decl_re = Regex::new(&format!(
        r"(?m)^[^\S\n]*(?:function|class|const|let|var)\s+process\b(?P<node>{ANNOTATION}\s*=\s*(?:{global_process}|require\s*\(\s*{PROCESS_MODULE}\s*\)){INITIALIZER_END})?"
    ))
    .expect("process declaration regex");
    let shadowed = process_decl_re
        .captures_iter(source)
        .any(|cap| cap.name("node").is_none());
    let process = if shadowed {
        global_process
    } else {
        format!(r"(?:{global_process}|process|\(\s*process\s+as\s[^()\n]*\))")
    };
    let member = format!(r"{process}!?{DOT}getBuiltinModule");

    let binding_re = Regex::new(&format!(
        r"(?m)^[^\S\n]*(?:const|let|var)\s+(?P<name>{ID}){ANNOTATION}\s*=\s*{member}{INITIALIZER_END}"
    ))
    .expect("getBuiltinModule binding regex");
    let destructure_re = Regex::new(&format!(
        r"(?m)^[^\S\n]*(?:const|let|var)\s*\{{(?P<specs>[^}}]*)\}}{ANNOTATION}\s*=\s*{process}{INITIALIZER_END}"
    ))
    .expect("process destructuring regex");
    let import_re = Regex::new(&format!(
        r"(?m)^[^\S\n]*import\s+(?:{ID}\s*,\s*)?\{{(?P<specs>[^}}]*)\}}\s*from\s*{PROCESS_MODULE}"
    ))
    .expect("process import regex");

    let mut names: Vec<String> = binding_re
        .captures_iter(source)
        .filter_map(|cap| Some(cap.name("name")?.as_str().to_string()))
        .collect();
    for (re, separator) in [(&destructure_re, ":"), (&import_re, "as ")] {
        for cap in re.captures_iter(source) {
            if let Some(specs) = cap.name("specs") {
                names.extend(names_bound_to(
                    "getBuiltinModule",
                    specs.as_str(),
                    separator,
                ));
            }
        }
    }
    let mut loaders = vec![member];
    loaders.extend(names.iter().map(|name| perry_perex::tooling::escape(name)));
    loaders
}

fn collect_create_require_aliases_from_decls(
    source: &str,
    create_require_aliases: &HashSet<String>,
) -> HashSet<String> {
    let mut out = HashSet::new();
    for create_alias in create_require_aliases {
        let decl_re = create_require_decl_re(create_alias);
        for cap in decl_re.captures_iter(source) {
            if let Some(alias) = cap.name("alias").map(|m| m.as_str()) {
                out.insert(alias.to_string());
            }
        }
    }
    out
}

/// The `createRequire` arguments that name this module's own location, so the
/// require they make resolves exactly like this module's literal `require`:
/// its URL or path, or its directory as a URL (`new URL(".", import.meta.url)`).
/// A directory path without a trailing separator (`import.meta.dirname`,
/// `__dirname`) names a file in the parent directory to Node and is not one.
const THIS_MODULE_BASE: &str = r#"(?:import\.meta\.url|import\.meta\.filename|__filename|(?:[A-Za-z_$][A-Za-z0-9_$]*\s*\.\s*)?fileURLToPath\s*\(\s*import\.meta\.url\s*\)|new\s+URL\s*\(\s*(?:['"]\.\/?['"]\s*,\s*)?import\.meta\.url\s*\))"#;

/// `<createRequire alias>(<this module>)`.
fn create_require_call_re(create_alias: &str) -> Regex {
    Regex::new(&format!(
        r"{}\s*\(\s*{THIS_MODULE_BASE}\s*\)",
        perry_perex::tooling::escape(create_alias)
    ))
    .expect("createRequire call regex")
}

fn create_require_decl_re(create_alias: &str) -> Regex {
    Regex::new(&format!(
        r#"(?m)^[^\S\n]*(?:const|let|var)\s+(?P<alias>[A-Za-z_$][A-Za-z0-9_$]*)(?:\s*:\s*[^=;]+)?\s*=\s*{}\s*\(\s*{THIS_MODULE_BASE}\s*\)\s*;?"#,
        perry_perex::tooling::escape(create_alias)
    ))
    .expect("createRequire declaration regex")
}

/// A package (not a Node builtin) that Perry implements natively and the
/// project did not opt into `perry.compilePackages`. The static resolver
/// sends such a specifier to the native bucket (`resolve.rs`). Builtins stay
/// runtime requires: the runtime loader resolves them by name.
fn is_native_package_specifier(specifier: &str, compile_packages: &HashSet<String>) -> bool {
    if specifier.starts_with("node:") || perry_hir::is_node_builtin_module(specifier) {
        return false;
    }
    let (package_name, _) = parse_package_specifier(specifier);
    perry_hir::is_native_module_specifier(specifier) && !compile_packages.contains(&package_name)
}

fn should_leave_runtime_require(specifier: &str, compile_packages: &HashSet<String>) -> bool {
    if perry_hir::is_native_module(specifier) {
        return true;
    }
    if is_relative_or_absolute_specifier(specifier) {
        return false;
    }
    let (package_name, _) = parse_package_specifier(specifier);
    !compile_packages.contains(&package_name)
}

pub(super) fn is_relative_or_absolute_specifier(specifier: &str) -> bool {
    specifier.starts_with("./")
        || specifier.starts_with("../")
        || (cfg!(windows) && (specifier.starts_with(".\\") || specifier.starts_with("..\\")))
        || specifier.starts_with('/')
        || specifier.starts_with('\\')
        || specifier.as_bytes().get(1) == Some(&b':')
}

fn require_is_shadowed_by_non_create_require(
    source: &str,
    create_require_aliases: &HashSet<String>,
) -> bool {
    if create_require_aliases.contains("require") {
        return false;
    }
    declares_require(source)
}

fn unique_temp_name(source: &str, next_id: &mut usize) -> String {
    loop {
        let name = format!("__perry_static_require_{}", *next_id);
        *next_id += 1;
        if !source.contains(&name) {
            return name;
        }
    }
}

/// The record binding (`__perry_cjs_rec_N`, the name the collector and the
/// init order read as an edge) and the edge function of one static edge.
fn unique_static_edge_names(source: &str, next_id: &mut usize) -> (String, String) {
    loop {
        let (record, edge) = (
            format!("__perry_cjs_rec_{}", *next_id),
            format!("__perry_require_static_{}", *next_id),
        );
        *next_id += 1;
        if !source.contains(&record) && !source.contains(&edge) {
            return (record, edge);
        }
    }
}

fn unique_lazy_require_name(source: &str, next_id: &mut usize) -> String {
    loop {
        let name = format!("_lazyreq_static_{}", *next_id);
        *next_id += 1;
        if !source.contains(&name) {
            return name;
        }
    }
}

/// Is byte offset `at` lexically inside the block of a `try { ... }`?
///
/// `masked` is the comment/string-blanked copy of the source (identical byte
/// offsets), so braces and the `try` keyword match textually without tripping
/// over literals.
///
/// A miss either way is safe: a false negative keeps today's hoisting, and a
/// false positive only downgrades an unresolvable module to a runtime require —
/// which is what Node does anyway.
fn is_inside_try_block(masked: &str, at: usize) -> bool {
    let bytes = masked.as_bytes();
    // One entry per open brace, recording whether it opened a `try` block.
    let mut stack: Vec<bool> = Vec::new();
    for (i, &b) in bytes.iter().enumerate().take(at.min(bytes.len())) {
        match b {
            b'{' => stack.push(brace_opens_try_block(masked, i)),
            b'}' => {
                stack.pop();
            }
            _ => {}
        }
    }
    stack.iter().any(|&is_try| is_try)
}

/// Does the `{` at `brace_idx` open a `try` block — is the immediately
/// preceding token the `try` keyword?
fn brace_opens_try_block(masked: &str, brace_idx: usize) -> bool {
    let bytes = masked.as_bytes();
    let mut i = brace_idx;
    while i > 0 && bytes[i - 1].is_ascii_whitespace() {
        i -= 1;
    }
    let Some(start) = i.checked_sub(3) else {
        return false;
    };
    if !masked.is_char_boundary(start) || &masked[start..i] != "try" {
        return false;
    }
    // `retry {` / `o.try {` must not match — require a token boundary before.
    match start.checked_sub(1).map(|p| bytes[p]) {
        None => true,
        Some(prev) => {
            !(prev.is_ascii_alphanumeric() || prev == b'_' || prev == b'$' || prev == b'.')
        }
    }
}

fn is_identifier(value: &str) -> bool {
    let mut chars = value.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !(first == '_' || first == '$' || first.is_ascii_alphabetic()) {
        return false;
    }
    chars.all(|ch| ch == '_' || ch == '$' || ch.is_ascii_alphanumeric())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_closest_exports_pattern_names_a_subpath() {
        let exports: OrderedJson = serde_json::from_str(
            r#"{"./*": "./lib/*.js", "./sub/*": {"import": "./esm/*.js", "require": "./cjs/*.cjs"},
            "./sub/private/*": null, "./sub/exact": "./exact.js"}"#,
        )
        .unwrap();
        for (key, target) in [
            ("./a", Some("./lib/a.js")),
            ("./sub/b/c", Some("./cjs/b/c.cjs")),
            ("./sub/exact", Some("./exact.js")),
            ("./sub/private/x", None),
            (".", None),
        ] {
            assert_eq!(resolve_require_exports(&exports, key).as_deref(), target);
        }
    }

    /// Both resolvers follow "main" as node does: what it names is a file or a
    /// directory's index, never a second `package.json`.
    #[test]
    fn a_main_that_leads_back_ends_at_an_index_file() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let write = |path: &str, text: &str| {
            let path = root.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        };
        let manifest = |name: &str, main: &str| {
            write(
                &format!("node_modules/{name}/package.json"),
                &format!(r#"{{"name":"{name}","main":"{main}"}}"#),
            );
        };
        let check = |specifier: &str, expected: Option<&str>| {
            let expected = expected.map(|path| root.join("node_modules").join(path));
            assert_eq!(
                resolve_static_require(&root, specifier, None),
                expected,
                "require({specifier:?})"
            );
            let package = root.join("node_modules").join(specifier);
            assert_eq!(
                crate::commands::compile::resolve::resolve_package_entry(&package, None)
                    .map(|path| path.canonicalize().unwrap()),
                expected,
                "import {specifier:?}"
            );
        };
        for (name, main) in [("empty", ""), ("dot", "."), ("slash", "./")] {
            manifest(name, main);
            check(name, None);
            write(&format!("node_modules/{name}/index.js"), "");
            check(name, Some(&format!("{name}/index.js")));
        }

        manifest("there", "../back");
        manifest("back", "../there");
        check("there", None);
        check("back", None);
        write("node_modules/there/index.js", "");
        // `back` has no index, so `there` falls back to its own, which is also
        // what the "main" of `back` names.
        check("there", Some("there/index.js"));
        check("back", Some("there/index.js"));
        write("node_modules/back/index.js", "");
        check("there", Some("back/index.js"));
        check("back", Some("there/index.js"));

        manifest("nested", "./lib");
        write(
            "node_modules/nested/lib/package.json",
            r#"{"main":"other.js"}"#,
        );
        write("node_modules/nested/lib/other.js", "");
        write("node_modules/nested/lib/index.js", "");
        check("nested", Some("nested/lib/index.js"));
    }

    #[test]
    fn member_calls_with_whitespace_are_not_bare_requires() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("dep.js"), "export const answer = 42;").unwrap();
        for source in [
            "const dep = import.meta . require('./dep.js');",
            "const dep = import.meta. /* gap */ require('./dep.js');",
            "const dep = object . require('./dep.js');",
            "const dep = object . require.resolve('./dep.js');",
            "// require('./dep.js')\nexport {};",
        ] {
            assert_eq!(
                transform_static_literal_requires(source, &HashSet::new(), dir.path()),
                source
            );
        }
    }

    #[test]
    fn hoists_direct_relative_literal_require() {
        let source = r#"
const local = require("./local");
const { Client } = require("../client");
"#;
        let got = transform_static_literal_requires(
            source,
            &HashSet::new(),
            Path::new("/nonexistent-test-dir"),
        );
        assert!(got.contains(r#"import * as __perry_static_require_0 from "./local";"#));
        assert!(got.contains(r#"import * as __perry_static_require_1 from "../client";"#));
        assert!(got.contains("const local = __perry_static_require_0;"));
        assert!(got.contains("const { Client } = __perry_static_require_1;"));
    }

    // #6873 ------------------------------------------------------------------

    /// A try-wrapped require of a module that is NOT on disk must stay a
    /// runtime `require`. Hoisting it would drop the guard and the catch, and
    /// an unresolvable namespace import is a hard build error (#629) — so a
    /// gitignored/generated optional file made the whole build fail.
    #[test]
    fn leaves_optional_try_wrapped_require_of_missing_module() {
        let source = r#"
export const X = 1;
let B = null;
try { B = require("./absent-generated").DATA; } catch {}
"#;
        let got = transform_static_literal_requires(
            source,
            &HashSet::new(),
            Path::new("/nonexistent-test-dir"),
        );
        assert!(
            !got.contains("import * as"),
            "optional missing require must not be hoisted, got:\n{got}"
        );
        assert!(got.contains(r#"require("./absent-generated")"#));
    }

    /// The same shape, but the module EXISTS: keep hoisting so it is compiled
    /// in and actually loads.
    #[test]
    fn hoists_optional_try_wrapped_require_when_module_exists() {
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::write(dir.path().join("present.ts"), "export const DATA = 1;\n")
            .expect("write present.ts");
        let source = r#"
let B = null;
try { B = require("./present").DATA; } catch {}
"#;
        let got = transform_static_literal_requires(source, &HashSet::new(), dir.path());
        assert!(
            got.contains(r#"import * as __perry_static_require_0 from "./present";"#),
            "resolvable optional require must still be hoisted, got:\n{got}"
        );
    }

    /// One unguarded call site makes the specifier load-bearing: it is not
    /// optional, so it keeps being hoisted even though another site is inside
    /// a `try`.
    #[test]
    fn require_used_outside_try_is_not_optional() {
        let source = r#"
const eager = require("./shared");
try { const lazy = require("./shared"); } catch {}
"#;
        let got = transform_static_literal_requires(
            source,
            &HashSet::new(),
            Path::new("/nonexistent-test-dir"),
        );
        assert!(
            got.contains(r#"import * as __perry_static_require_0 from "./shared";"#),
            "specifier with an unguarded use must stay hoisted, got:\n{got}"
        );
    }

    /// A `require(...)` mention that exists only inside a comment or a string
    /// is not a call site, so it must not drag a genuinely optional specifier
    /// back to mandatory. Before the masked-span filter in the classification
    /// loop, the commented mention below (outside any `try`) flipped
    /// `./absent-generated` to non-optional and the hoist reintroduced the
    /// exact #6873 hard error this change removes.
    #[test]
    fn comment_and_string_mentions_do_not_defeat_optional_classification() {
        let source = r#"
// fallback: require("./absent-generated")
const doc = 'see require("./absent-generated") for details';
let B = null;
try { B = require("./absent-generated").DATA; } catch {}
"#;
        let got = transform_static_literal_requires(
            source,
            &HashSet::new(),
            Path::new("/nonexistent-test-dir"),
        );
        assert!(
            !got.contains("import * as"),
            "comment/string mentions must not make the specifier mandatory, got:\n{got}"
        );
    }

    /// `try` must be matched as a keyword, not a suffix — `retry { ... }` does
    /// not make an enclosed require optional.
    #[test]
    fn identifier_ending_in_try_does_not_open_a_try_block() {
        let source = r#"
retry { const m = require("./absent-generated"); }
"#;
        let got = transform_static_literal_requires(
            source,
            &HashSet::new(),
            Path::new("/nonexistent-test-dir"),
        );
        assert!(
            got.contains(r#"import * as __perry_static_require_0 from "./absent-generated";"#),
            "`retry {{` must not count as a try block, got:\n{got}"
        );
    }

    #[test]
    fn hoists_inline_member_literal_require() {
        let source = r#"
console.log(require("./local").value);
"#;
        let got = transform_static_literal_requires(
            source,
            &HashSet::new(),
            Path::new("/nonexistent-test-dir"),
        );
        assert!(got.contains(r#"import * as __perry_static_require_0 from "./local";"#));
        assert!(got.contains("console.log(__perry_static_require_0.value);"));
    }

    #[test]
    fn replaces_resolved_json_require_in_unwrapped_esm_module() {
        let dir = tempfile::tempdir().expect("tempdir");
        let module_dir = dir.path().join("src/cmap/handshake");
        std::fs::create_dir_all(&module_dir).expect("create nested module dir");
        let package_json = dir.path().join("package.json");
        std::fs::write(&package_json, r#"{"version":"7.5.0"}"#).expect("write package.json");
        let source = r#"
import { marker } from "./marker";
export const version = require("../../../package.json").version + marker;
"#;

        let got = transform_static_literal_requires_with_bunfs(
            source,
            &HashSet::new(),
            &module_dir,
            &module_dir.join("index.js"),
            None,
            true,
        )
        .0;

        assert!(
            got.contains(&format!(
                "import __perry_static_require_0 from {:?};",
                package_json
                    .canonicalize()
                    .expect("canonicalize package.json")
                    .to_string_lossy()
            )),
            "got:\n{got}"
        );
        assert!(got.contains("export const version = __perry_static_require_0.version + marker;"));
        assert!(!got.contains(r#"require("../../../package.json")"#));
    }

    /// #9202: the SAME resolved JSON require, reached through a
    /// `createRequire`-derived alias, must keep its runtime call. The alias's
    /// closure already resolves module-relative, and the runtime loader is the
    /// only owner of `require.cache` — replacing the call with a static import
    /// left `require.cache[resolved]` undefined, so the fixture's own
    /// `cache!.exports` read threw `TypeError`.
    #[test]
    fn leaves_json_require_on_a_create_require_alias_for_the_runtime_loader() {
        let dir = tempfile::tempdir().expect("tempdir");
        let module_dir = dir.path().join("src/cmap/handshake");
        std::fs::create_dir_all(&module_dir).expect("create nested module dir");
        let package_json = dir.path().join("package.json");
        std::fs::write(&package_json, r#"{"version":"7.5.0"}"#).expect("write package.json");
        let source = r#"
import { createRequire } from "node:module";
const req = createRequire(import.meta.url);
const cached = req.cache[req.resolve("../../../package.json")];
console.log(cached.exports.version, req("../../../package.json").version);
"#;

        let got = transform_static_literal_requires_with_bunfs(
            source,
            &HashSet::new(),
            &module_dir,
            &module_dir.join("index.js"),
            None,
            true,
        )
        .0;

        assert!(
            got.contains(r#"req("../../../package.json")"#),
            "a createRequire alias must keep its runtime require call, got:\n{got}"
        );
        assert!(
            got.contains(&format!(
                "from {:?};",
                package_json
                    .canonicalize()
                    .expect("canonicalize package.json")
                    .to_string_lossy()
            )),
            "the JSON must still join the AOT graph via a side-effect import, got:\n{got}"
        );
        assert!(
            !got.contains("__perry_static_require_"),
            "no static JSON import may replace the alias call, got:\n{got}"
        );
    }

    #[test]
    fn hoists_allowed_package_literal_require() {
        let source = r#"
const Discord = require("discord.js");
"#;
        let mut compile_packages = HashSet::new();
        compile_packages.insert("discord.js".to_string());
        let got = transform_static_literal_requires(
            source,
            &compile_packages,
            Path::new("/nonexistent-test-dir"),
        );
        assert!(got.contains(r#"import * as __perry_static_require_0 from "discord.js";"#));
        assert!(got.contains("const Discord = __perry_static_require_0;"));
    }

    #[test]
    fn leaves_disallowed_package_and_builtin_requires() {
        let source = r#"
const Discord = require("discord.js");
const path = require("node:path");
"#;
        let got = transform_static_literal_requires(
            source,
            &HashSet::new(),
            Path::new("/nonexistent-test-dir"),
        );
        assert!(!got.contains("__perry_static_require_"));
        assert!(got.contains(r#"const Discord = require("discord.js");"#));
        assert!(got.contains(r#"const path = require("node:path");"#));
    }

    #[test]
    fn supports_namespace_and_immediate_create_require() {
        let dir = tempfile::tempdir().unwrap();
        let package = dir.path().join("node_modules/demo-js");
        std::fs::create_dir_all(&package).unwrap();
        std::fs::write(
            package.join("package.json"),
            r#"{"name":"demo-js","main":"index.js"}"#,
        )
        .unwrap();
        std::fs::write(
            package.join("index.js"),
            "module.exports = { answer: 42 };\n",
        )
        .unwrap();
        let source = r#"import * as NodeModule from "node:module";
const requireDemo = NodeModule.createRequire(import.meta.url);
const a = requireDemo("demo-js");
const { answer } = NodeModule.createRequire(import.meta.url)("demo-js");
"#;
        let compile_packages: HashSet<String> = ["demo-js".to_string()].into_iter().collect();
        let got = transform_static_literal_requires_with_bunfs(
            source,
            &compile_packages,
            dir.path(),
            &dir.path().join("main.mjs"),
            None,
            false,
        )
        .0;
        // Both forms make the package part of the AOT graph.
        assert!(got.contains("import "), "got:\n{got}");
        assert!(
            got.contains("demo-js") && got.matches("index.js").count() >= 1,
            "got:\n{got}"
        );
    }

    /// `source` with the escaped separators of a Windows path as `/`.
    fn with_slashes(source: &str) -> String {
        source.replace(r"\\", "/")
    }

    /// Every way a module obtains `createRequire` from `"module"`, and every
    /// argument that names the module itself, makes a literal require through
    /// it resolve like the module's own literal `require`: the package joins
    /// the program.
    #[test]
    fn every_create_require_form_of_this_module_is_recognised() {
        let dir = tempfile::tempdir().unwrap();
        let package = dir.path().join("node_modules/plain-cjs");
        std::fs::create_dir_all(package.join("lib")).unwrap();
        std::fs::write(
            package.join("package.json"),
            r#"{"name":"plain-cjs","main":"lib/index.js"}"#,
        )
        .unwrap();
        std::fs::write(package.join("lib/index.js"), "exports.answer = 42;\n").unwrap();
        let forms = [
            "import Module from \"node:module\";\nconst req = Module.createRequire(import.meta.url);\nreq(\"plain-cjs\");\n",
            "import Module, { createRequire } from \"module\";\nModule.createRequire(import.meta.url)(\"plain-cjs\");\n",
            "import { createRequire } from \"node:module\";\nconst req = createRequire(new URL(\".\", import.meta.url));\nreq(\"plain-cjs\");\n",
            "import { createRequire } from \"node:module\";\nimport { fileURLToPath } from \"node:url\";\nconst req = createRequire(fileURLToPath(import.meta.url));\nreq(\"plain-cjs\");\n",
            "import { createRequire } from \"node:module\";\nconst req = createRequire(import.meta.filename);\nreq(\"plain-cjs\");\n",
            "const { createRequire } = require(\"module\");\nconst req = createRequire(__filename);\nreq(\"plain-cjs\");\n",
            "const { createRequire: make } = require(\"node:module\");\nmake(__filename)(\"plain-cjs\");\n",
            "const NodeModule = require(\"node:module\");\nconst req = NodeModule.createRequire(__filename);\nreq(\"plain-cjs\");\n",
            "const req = require(\"node:module\").createRequire(__filename);\nreq(\"plain-cjs\");\n",
            "const getBuiltinModule = (globalThis as any).process?.getBuiltinModule;\nconst req = getBuiltinModule('module').createRequire(import.meta.url);\ntry { req(\"plain-cjs\"); } catch {}\n",
            "const load = process.getBuiltinModule;\nload(\"node:module\").createRequire(import.meta.url)(\"plain-cjs\");\n",
            "const req = process.getBuiltinModule(\"module\").createRequire(import.meta.url);\nreq(\"plain-cjs\");\n",
            "const req = (globalThis as any).process.getBuiltinModule(\"module\").createRequire(__filename);\nreq(\"plain-cjs\");\n",
            "const NodeModule = process.getBuiltinModule(\"node:module\");\nconst req = NodeModule.createRequire(import.meta.url);\nreq(\"plain-cjs\");\n",
            "const NodeModule = require(\"node:module\"); // module object\nconst req = NodeModule.createRequire(import.meta.url);\nreq(\"plain-cjs\");\n",
            "const load = process.getBuiltinModule; // builtin loader\nconst req = load(\"module\").createRequire(import.meta.url);\nreq(\"plain-cjs\");\n",
            "const NodeModule = process.getBuiltinModule(\"module\"); /* module object */\nconst req = NodeModule.createRequire(import.meta.url);\nreq(\"plain-cjs\");\n",
            "const NodeModule = process.getBuiltinModule(\"module\") as typeof import(\"module\");\nconst req = NodeModule.createRequire(import.meta.url);\nreq(\"plain-cjs\");\n",
            "const $load = process.getBuiltinModule;\nconst req = $load(\"module\").createRequire(import.meta.url);\nreq(\"plain-cjs\");\n",
            "const { createRequire } = process.getBuiltinModule(\"module\"); // destructured\nconst req = createRequire(import.meta.url);\nreq(\"plain-cjs\");\n",
            "const { createRequire: make } = process.getBuiltinModule(\"module\");\nconst req = make(import.meta.url);\nreq(\"plain-cjs\");\n",
            "const { getBuiltinModule: load } = process;\nconst req = load(\"module\").createRequire(import.meta.url);\nreq(\"plain-cjs\");\n",
            "import { getBuiltinModule } from \"node:process\";\nconst req = getBuiltinModule(\"module\").createRequire(import.meta.url);\nreq(\"plain-cjs\");\n",
            "const process = globalThis.process;\nconst req = process.getBuiltinModule(\"module\").createRequire(import.meta.url);\nreq(\"plain-cjs\");\n",
            "const req = globalThis.process?.getBuiltinModule?.(\"module\")?.createRequire(import.meta.url);\nreq(\"plain-cjs\");\n",
        ];
        for source in forms {
            let got = transform_static_literal_requires(source, &HashSet::new(), dir.path());
            assert!(
                with_slashes(&got).contains("plain-cjs/lib/index.js"),
                "the package must join the program for:\n{source}\ngot:\n{got}"
            );
        }
    }

    /// A `getBuiltinModule` that is not the one of Node's `process` is the
    /// program's own loader: its calls are left to the runtime.
    #[test]
    fn a_custom_get_builtin_module_is_not_a_module_loader() {
        let dir = tempfile::tempdir().unwrap();
        let package = dir.path().join("node_modules/plain-cjs");
        std::fs::create_dir_all(&package).unwrap();
        std::fs::write(package.join("index.js"), "exports.answer = 42;\n").unwrap();
        let forms = [
            "const req = other.getBuiltinModule(\"module\").createRequire(import.meta.url);\nreq(\"plain-cjs\");\n",
            "const load = other.getBuiltinModule;\nconst req = load(\"module\").createRequire(import.meta.url);\nreq(\"plain-cjs\");\n",
            "const NodeModule = other.getBuiltinModule(\"module\");\nconst req = NodeModule.createRequire(import.meta.url);\nreq(\"plain-cjs\");\n",
            "const { createRequire } = other.getBuiltinModule(\"module\");\nconst req = createRequire(import.meta.url);\nreq(\"plain-cjs\");\n",
            "const req = other.process.getBuiltinModule(\"module\").createRequire(import.meta.url);\nreq(\"plain-cjs\");\n",
            "const req = x$getBuiltinModule(\"module\").createRequire(import.meta.url);\nreq(\"plain-cjs\");\n",
            "const load = process.getBuiltinModule;\nconst req = x$load(\"module\").createRequire(import.meta.url);\nreq(\"plain-cjs\");\n",
            "const getBuiltinModule = () => custom;\nconst req = getBuiltinModule(\"module\").createRequire(import.meta.url);\nreq(\"plain-cjs\");\n",
            "const process = { getBuiltinModule: () => custom };\nconst req = process.getBuiltinModule(\"module\").createRequire(import.meta.url);\nreq(\"plain-cjs\");\n",
            "other.process.getBuiltinModule(\"module\").createRequire(import.meta.url)(\"plain-cjs\");\n",
        ];
        for source in forms {
            assert_eq!(
                transform_static_literal_requires(source, &HashSet::new(), dir.path()),
                source
            );
        }
    }

    /// A `createRequire` whose base is not this module (a directory path
    /// without a trailing separator names a file in its parent to Node)
    /// resolves elsewhere and is left to the runtime.
    #[test]
    fn create_require_of_another_base_is_not_this_module() {
        let dir = tempfile::tempdir().unwrap();
        let source = "import { createRequire } from \"node:module\";\nconst req = createRequire(import.meta.dirname);\nreq(\"plain-cjs\");\n";
        assert_eq!(
            transform_static_literal_requires(source, &HashSet::new(), dir.path()),
            source
        );
    }

    #[test]
    fn supports_create_require_aliases() {
        let source = r#"
import { createRequire as makeRequire } from "module";
const req = makeRequire(import.meta.url);
const { Client } = req("mini");
"#;
        let mut compile_packages = HashSet::new();
        compile_packages.insert("mini".to_string());
        let got = transform_static_literal_requires(
            source,
            &compile_packages,
            Path::new("/nonexistent-test-dir"),
        );
        assert!(got.contains(r#"import * as __perry_static_require_0 from "mini";"#));
        assert!(got.contains("const { Client } = __perry_static_require_0;"));
    }

    /// A `createRequire` call of a package Perry implements natively binds the
    /// same namespace a static import gets; the package's npm files on disk
    /// must not join the program.
    #[test]
    fn create_require_of_native_package_binds_the_native_namespace() {
        let dir = tempfile::tempdir().expect("tempdir");
        let package = dir.path().join("node_modules/node-pty");
        std::fs::create_dir_all(&package).expect("create stub package");
        std::fs::write(
            package.join("package.json"),
            r#"{"name":"node-pty","version":"1.0.0","main":"index.js"}"#,
        )
        .expect("write stub manifest");
        std::fs::write(
            package.join("index.js"),
            "exports.spawn = function () {};\n",
        )
        .expect("write stub entry");
        let source = r#"
import * as NodeModule from "node:module";
const requirePty = NodeModule.createRequire(import.meta.url);
const pty = requirePty("node-pty");
const again = requirePty("node-pty").spawn;
const third = NodeModule.createRequire(import.meta.url)("node-pty");
"#;
        let got = transform_static_literal_requires(source, &HashSet::new(), dir.path());
        assert!(
            got.contains(r#"import __perry_static_require_0 from "node-pty";"#),
            "the call must bind the CommonJS default namespace, got:\n{got}"
        );
        assert!(got.contains("const pty = __perry_static_require_0;"));
        assert!(got.contains("const again = __perry_static_require_0.spawn;"));
        assert!(got.contains("const third = __perry_static_require_0;"));
        assert!(
            !got.contains("node_modules"),
            "the stub package files must not be imported, got:\n{got}"
        );

        // A native package without a distinct CommonJS default namespace
        // binds its namespace.
        let source = r#"
import { createRequire } from "node:module";
const req = createRequire(import.meta.url);
const bcrypt = req("bcrypt");
"#;
        let got = transform_static_literal_requires(source, &HashSet::new(), dir.path());
        assert!(
            got.contains(r#"import * as __perry_static_require_0 from "bcrypt";"#),
            "got:\n{got}"
        );
        assert!(got.contains("const bcrypt = __perry_static_require_0;"));
    }

    /// Opting the package into `perry.compilePackages` keeps its npm files
    /// (and a Node-API addon they load) as the module.
    #[test]
    fn create_require_of_compiled_native_package_keeps_its_files() {
        let dir = tempfile::tempdir().expect("tempdir");
        let package = dir.path().join("node_modules/node-pty");
        std::fs::create_dir_all(&package).expect("create stub package");
        std::fs::write(
            package.join("package.json"),
            r#"{"name":"node-pty","version":"1.0.0","main":"index.js"}"#,
        )
        .expect("write stub manifest");
        std::fs::write(
            package.join("index.js"),
            "exports.spawn = function () {};\n",
        )
        .expect("write stub entry");
        let source = r#"
import { createRequire } from "node:module";
const req = createRequire(import.meta.url);
const pty = req("node-pty");
"#;
        let mut compile_packages = HashSet::new();
        compile_packages.insert("node-pty".to_string());
        let got = transform_static_literal_requires(source, &compile_packages, dir.path());
        assert!(
            !got.contains(r#"from "node-pty";"#),
            "a compiled package is not the native module, got:\n{got}"
        );
        assert!(
            with_slashes(&got).contains("node_modules/node-pty/index.js"),
            "the compiled package's entry joins the program, got:\n{got}"
        );
    }

    #[test]
    fn direct_require_is_not_transformed_when_shadowed() {
        let source = r#"
function require(name) {
  return name;
}
const local = require("./local");
"#;
        let got = transform_static_literal_requires(
            source,
            &HashSet::new(),
            Path::new("/nonexistent-test-dir"),
        );
        assert_eq!(got, source);
    }

    #[test]
    fn ignores_require_mentions_in_comments_and_strings() {
        let source = r#"
// const local = require("./local");
const text = 'require("./local")';
"#;
        let got = transform_static_literal_requires(
            source,
            &HashSet::new(),
            Path::new("/nonexistent-test-dir"),
        );
        assert_eq!(got, source);
    }
    /// In a module the CommonJS wrapper does not rewrite, a literal `require`
    /// of a compiled CommonJS module is the wrapper's static edge: the record
    /// import and an edge function whose closed arm runs the target's init
    /// and returns its exports. (worker_deferred_require: the call stayed a
    /// loader call, the census counted it exact, the program was closed, the
    /// target never published, and the require threw MODULE_NOT_FOUND.)
    #[test]
    fn a_literal_require_of_a_compiled_commonjs_module_is_a_static_edge() {
        let dir = tempfile::tempdir().unwrap();
        let dom = dir.path().join("node_modules").join("fakedom");
        std::fs::create_dir_all(dom.join("lib")).unwrap();
        std::fs::write(
            dom.join("package.json"),
            r#"{ "name": "fakedom", "main": "./lib" }"#,
        )
        .unwrap();
        std::fs::write(
            dom.join("lib").join("index.js"),
            "exports.parse = (s) => s;",
        )
        .unwrap();
        let source = r#"
function createParser() { var Dom = require("fakedom"); return Dom.parse; }
function again() { return require("fakedom"); }
export default createParser();
"#;
        let mut packages = HashSet::new();
        packages.insert("fakedom".to_string());
        let parser = dir.path().join("parser.es.js");
        let got = transform_static_literal_requires_with_bunfs(
            source,
            &packages,
            dir.path(),
            &parser,
            None,
            true,
        )
        .0;
        let target = dom.join("lib").join("index.js").canonicalize().unwrap();
        assert!(
            got.contains(&format!(
                "import {{ __perry_cjs_record as __perry_cjs_rec_1 }} from {:?};",
                target.to_string_lossy()
            )),
            "{got}"
        );
        assert!(
            got.contains("var Dom = __perry_require_static_1();"),
            "{got}"
        );
        assert!(
            got.contains("return __perry_require_static_1(); }"),
            "{got}"
        );
        assert_eq!(
            got.matches("function __perry_require_static_1()").count(),
            1,
            "{got}"
        );
        assert!(
            got.contains(r#"if (__perry_cjs_open()) { return require("fakedom"); } else { return __perry_cjs_init(__perry_cjs_rec_1).exports; }"#),
            "{got}"
        );
        // A wrapped module keeps its call: the wrapper wrote its edge.
        let wrapped = transform_static_literal_requires_with_bunfs(
            source,
            &packages,
            dir.path(),
            &parser,
            None,
            false,
        )
        .0;
        assert!(!wrapped.contains("__perry_require_static_"), "{wrapped}");
    }

    /// Only a computed specifier is a loader use in a module the wrapper does
    /// not rewrite: the transform leaves the call and the census counts it,
    /// so the program is not closed (as with `createRequire`).
    #[test]
    fn a_require_left_to_the_runtime_loader_is_counted() {
        let source = r#"
function load(name) { return require(name); }
export default load("fakedom");
"#;
        let got = transform_static_literal_requires_with_bunfs(
            source,
            &HashSet::new(),
            Path::new("/nonexistent-test-dir"),
            Path::new("/nonexistent-test-dir/parser.es.js"),
            None,
            true,
        )
        .0;
        assert_eq!(got, source);
        let census = crate::commands::compile::cjs_wrap::family_syntax::analyze(source);
        assert_eq!(census.module_capability_uses, 1);
        let literal = crate::commands::compile::cjs_wrap::family_syntax::analyze(
            "function load() { return require(\"fakedom\"); }\nexport default load();\n",
        );
        assert_eq!(literal.module_capability_uses, 0);
    }
}
