//! Authorize and collect Node-API addon inputs for the authenticated sidecar.

use anyhow::Result;
use perry_parser::reads::{self, AskPath};
mod discovery;
mod imports;
pub(in crate::commands::compile) use discovery::collect_declared_addons;
use std::path::PathBuf;

// Parent (`collect_modules`) private imports are visible to this child module.
use super::ModuleWalk;
use super::has_perry_native_library;
use super::static_require_transform::exported_requests;
use crate::commands::compile::NativeAddonModule;

fn nearest_package_root(path: &std::path::Path) -> Option<PathBuf> {
    let mut dir = path.parent();
    while let Some(candidate) = dir {
        if candidate.join("package.json").ask_exists() {
            return Some(candidate.to_path_buf());
        }
        dir = candidate.parent();
    }
    None
}

fn package_root_for_compile_package(
    ctx: &ModuleWalk<'_>,
    path: &std::path::Path,
) -> Option<PathBuf> {
    ctx.compile_package_dirs()
        .filter(|dir| path.starts_with(dir))
        .max_by_key(|dir| dir.components().count())
        .cloned()
        .or_else(|| nearest_package_root(path))
}

fn package_name_from_package_json(package_root: &std::path::Path) -> Option<String> {
    let package_json = reads::read_to_string(package_root.join("package.json")).ok()?;
    let parsed = serde_json::from_str::<serde_json::Value>(&package_json).ok()?;
    parsed
        .get("name")
        .and_then(|name| name.as_str())
        .map(str::to_string)
}

fn package_identity_from_package_json(package_root: &std::path::Path) -> Option<(String, String)> {
    let package_json = reads::read_to_string(package_root.join("package.json")).ok()?;
    let parsed = serde_json::from_str::<serde_json::Value>(&package_json).ok()?;
    let name = parsed.get("name")?.as_str()?.to_string();
    let version = parsed
        .get("version")
        .and_then(|value| value.as_str())
        .unwrap_or("0.0.0")
        .to_string();
    Some((name, version))
}

fn package_path(node_modules: &std::path::Path, name: &str) -> PathBuf {
    name.split('/')
        .fold(node_modules.to_path_buf(), |path, part| path.join(part))
}

/// Exact allowlisting follows the JS wrapper package through its declared
/// platform payload dependency. This covers napi-rs layouts such as
/// `@napi-rs/foo` -> `@napi-rs/foo-win32-x64-msvc` without letting an
/// unrelated transitive package inherit the permission.
///
/// The wrapper is looked up from the payload's enclosing `node_modules`
/// (npm/yarn layouts) and, failing that, among the wrapper copies the walk
/// entered, resolving the declared dependency from the wrapper's side. An
/// isolated store (the pnpm global virtual store) keeps the wrapper outside
/// every directory above the payload; only the wrapper's own `node_modules`
/// links it.
fn approved_owner_package(
    ctx: &ModuleWalk<'_>,
    package_root: &std::path::Path,
    actual_name: &str,
) -> Option<String> {
    if ctx.config.native_addon_packages.contains(actual_name) {
        return Some(actual_name.to_string());
    }
    for node_modules in package_root.ancestors().filter(|ancestor| {
        ancestor
            .file_name()
            .is_some_and(|name| name == "node_modules")
    }) {
        for allowed in ctx.config.native_addon_packages {
            let manifest =
                reads::read_to_string(package_path(node_modules, allowed).join("package.json"))
                    .ok()
                    .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok());
            let declares_payload = manifest.as_ref().is_some_and(|manifest| {
                ["dependencies", "optionalDependencies"]
                    .iter()
                    .any(|section| {
                        manifest
                            .get(section)
                            .and_then(|value| value.as_object())
                            .is_some_and(|dependencies| dependencies.contains_key(actual_name))
                    })
            });
            if declares_payload {
                return Some(allowed.clone());
            }
        }
    }
    let payload = package_root.ask_canonicalize().ok()?;
    ctx.native_addon_wrapper_roots()
        .into_iter()
        .find_map(|wrapper| {
            declared_dependencies(wrapper)
                .iter()
                .any(|dependency| {
                    dependency == actual_name
                        && resolve_package_from(wrapper, dependency).as_deref()
                            == Some(payload.as_path())
                })
                .then(|| package_name_from_package_json(wrapper))
                .flatten()
        })
}

/// Record the package root of a walked module when it is an allowlisted
/// Node-API wrapper, so its platform payloads can be approved through it.
pub(super) fn note_native_addon_wrapper(ctx: &mut ModuleWalk<'_>, module: &std::path::Path) {
    if ctx.config.native_addon_packages.is_empty() {
        return;
    }
    let Some(root) = nearest_package_root(module) else {
        return;
    };
    if ctx.view.native_addon_wrapper_roots().contains(&root) {
        return;
    }
    if package_name_from_package_json(&root)
        .is_some_and(|name| ctx.config.native_addon_packages.contains(&name))
    {
        ctx.out.native_addon_wrapper_roots.insert(root);
    }
}

/// The modules that `module`, a file of an approved package, may load by a name
/// computed for its platform, so that no import edge leads to them: the
/// JavaScript that stands for an addon (`"./addon.node": "./index.cjs"` in
/// `exports`) and the JSON that a platform package exports. The approved package
/// may itself be the platform package: one that names an `os` or a `cpu`.
pub(super) fn platform_package_modules(
    ctx: &ModuleWalk<'_>,
    module: &std::path::Path,
) -> Vec<PathBuf> {
    if ctx.config.native_addon_packages.is_empty() {
        return Vec::new();
    }
    let Some(root) = nearest_package_root(module).filter(|root| {
        package_name_from_package_json(root)
            .is_some_and(|name| ctx.config.native_addon_packages.contains(&name))
    }) else {
        return Vec::new();
    };
    let platform = dependencies_in(&root, &["optionalDependencies"]);
    wrapper_packages(&root)
        .into_iter()
        .flat_map(|(name, package)| {
            let data = platform.contains(&name) || (name.is_empty() && names_a_platform(&package));
            exported_requests(&package)
                .into_iter()
                .filter(move |(request, file)| {
                    match file.extension().and_then(|extension| extension.to_str()) {
                        Some("node") => false,
                        Some("json") => data,
                        _ => request.ends_with(".node"),
                    }
                })
        })
        .map(|(_, file)| file)
        .collect()
}

fn names_a_platform(package_root: &std::path::Path) -> bool {
    reads::read_to_string(package_root.join("package.json"))
        .ok()
        .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
        .is_some_and(|manifest| manifest.get("os").or(manifest.get("cpu")).is_some())
}

/// The approved package at `root` and the packages it declares, by name.
pub(in crate::commands::compile) fn wrapper_packages(
    root: &std::path::Path,
) -> Vec<(String, PathBuf)> {
    declared_dependencies(root)
        .into_iter()
        .filter_map(|name| {
            let package = resolve_package_from(root, &name)?;
            Some((name, package))
        })
        .chain([(String::new(), root.to_path_buf())])
        .collect()
}

/// The canonical root of package `name` as Node resolves it from package
/// root `from`: the nearest `node_modules/<name>` at or above it.
fn resolve_package_from(from: &std::path::Path, name: &str) -> Option<PathBuf> {
    from.ancestors()
        .map(|ancestor| package_path(&ancestor.join("node_modules"), name))
        .find(|candidate| candidate.join("package.json").ask_is_file())
        .and_then(|candidate| candidate.ask_canonicalize().ok())
}

fn declared_dependencies(package_root: &std::path::Path) -> Vec<String> {
    dependencies_in(package_root, &["dependencies", "optionalDependencies"])
}

fn dependencies_in(package_root: &std::path::Path, sections: &[&str]) -> Vec<String> {
    let Some(manifest) = reads::read_to_string(package_root.join("package.json"))
        .ok()
        .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
    else {
        return Vec::new();
    };
    sections
        .iter()
        .filter_map(|section| manifest.get(section).and_then(|value| value.as_object()))
        .flat_map(|dependencies| dependencies.keys().cloned())
        .collect()
}

fn normalized_relative(path: &std::path::Path) -> String {
    path.components()
        .filter_map(|component| match component {
            std::path::Component::Normal(part) => Some(part.to_string_lossy()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("/")
}

fn forbidden_node_import(name: &str) -> bool {
    let undecorated = name.trim_start_matches('_');
    undecorated.starts_with("uv_")
        || undecorated.starts_with("ZN2v8")
        || undecorated.starts_with("ZN4node")
        || name.contains("@v8@@")
        || name.contains("@node@@")
        || name.contains("Nan::")
}

/// Validate an approved addon binary and read its reach and Node-API imports.
///
/// Perry C host functions are exported for every linked addon because dynamic
/// dependencies can reference them without listing them in this binary's
/// imports.
fn validate_node_api_binary(
    path: &std::path::Path,
) -> Result<(
    std::collections::BTreeSet<perry_runtime_manifest::NodeApiReach>,
    std::collections::BTreeSet<String>,
)> {
    let bytes = reads::read(path)?;
    let file = object::File::parse(&*bytes).map_err(|error| {
        anyhow::anyhow!(
            "approved Node-API addon `{}` is not a supported Mach-O, ELF, or PE binary: {error}",
            path.display()
        )
    })?;
    for name in imports::imported_symbol_names(&file).map_err(|error| {
        anyhow::anyhow!("cannot inspect imports for `{}`: {error}", path.display())
    })? {
        let symbol = String::from_utf8_lossy(name);
        if forbidden_node_import(&symbol) {
            anyhow::bail!(
                "approved addon `{}` imports unsupported symbol `{}`. Perry's Node-API host supports `napi_*` / `node_api_*`, not direct libuv, V8, NAN, or Node C++ APIs.",
                path.display(),
                symbol
            );
        }
    }
    let inspect = |error: anyhow::Error| {
        anyhow::anyhow!("cannot inspect imports for `{}`: {error}", path.display())
    };
    Ok((
        imports::addon_reach(&file).map_err(inspect)?,
        imports::node_api_imports(&file).map_err(inspect)?,
    ))
}

fn path_is_inside_node_modules(path: &std::path::Path) -> bool {
    path.components().any(|component| {
        matches!(component, std::path::Component::Normal(part) if part == "node_modules")
    })
}

/// Whether the project lets this `.node` file run.
pub(super) fn is_approved_addon(ctx: &ModuleWalk<'_>, canonical: &std::path::Path) -> bool {
    ctx.config.native_addon_paths.contains_key(canonical)
        || nearest_package_root(canonical).is_some_and(|root| {
            path_is_inside_node_modules(&root)
                && package_name_from_package_json(&root)
                    .is_some_and(|name| approved_owner_package(ctx, &root, &name).is_some())
        })
}

/// Record an approved `.node` graph member or emit the existing actionable
/// unsupported-addon diagnostic. The returned logical id is the only path
/// that generated code may pass to the authenticated runtime loader.
pub(super) fn collect_node_addon_request(
    ctx: &mut ModuleWalk<'_>,
    canonical: &std::path::Path,
) -> Result<Option<String>> {
    if canonical.extension().and_then(|ext| ext.to_str()) != Some("node") {
        return Ok(None);
    }
    if let Some(project_path) = ctx.config.native_addon_paths.get(canonical).cloned() {
        // Keep project entries in a namespace that cannot collide with the
        // existing `<package>/<entry>` logical-id scheme.
        let logical_id = format!("$project/{project_path}");
        let (reach, node_api_imports) = validate_node_api_binary(canonical)?;
        let package_dir = canonical
            .parent()
            .unwrap_or_else(|| std::path::Path::new("."))
            .to_path_buf();
        let entry_relative = canonical
            .file_name()
            .map(PathBuf::from)
            .ok_or_else(|| anyhow::anyhow!("Node-API addon path has no filename"))?;
        ctx.out
            .native_addons
            .entry(logical_id.clone())
            .or_insert_with(|| NativeAddonModule {
                logical_id: logical_id.clone(),
                package: "$project".to_string(),
                version: "0.0.0".to_string(),
                source_path: canonical.to_path_buf(),
                package_dir,
                entry_relative,
                ship_package_payload: false,
                reach,
                node_api_imports,
                #[cfg(feature = "target-wasi")]
                wasm_archives: Vec::new(),
            });
        return Ok(Some(logical_id));
    }
    let package_root = nearest_package_root(canonical);
    if package_root
        .as_deref()
        .is_some_and(|root| parcel_facade_without_approval(ctx, root))
    {
        return Ok(None);
    }
    let Some(package_root) = package_root.filter(|root| path_is_inside_node_modules(root)) else {
        anyhow::bail!(
            "`{}` is a project-owned Node native addon and is not authorized. Add its exact project-relative path to `perry.nativeAddonPaths` (for example `\"nativeAddonPaths\": [\"native/addon.node\"]`).",
            canonical.display()
        );
    };
    let (actual_package, version) = package_identity_from_package_json(&package_root)
        .unwrap_or_else(|| (package_root.display().to_string(), "0.0.0".to_string()));
    let Some(owner_package) = approved_owner_package(ctx, &package_root, &actual_package) else {
        anyhow::bail!(
            "`{}` is a Node native addon (`{}`).\n\
             Perry executes `.node` / Node-API addons only when the host project lists the owning package in `perry.nativeAddons`. \
             Add an exact `{}` entry, choose a pure JS/TS package, or replace the native boundary with a Perry native binding (`perry.nativeLibrary` / perry-ffi).",
            actual_package,
            canonical.display(),
            actual_package,
        );
    };
    let (reach, node_api_imports) = validate_node_api_binary(canonical)?;
    let entry_relative = canonical
        .strip_prefix(&package_root)
        .unwrap_or(canonical)
        .to_path_buf();
    let logical_id = format!(
        "{}/{}",
        actual_package,
        normalized_relative(&entry_relative)
    );
    ctx.out
        .native_addons
        .entry(logical_id.clone())
        .or_insert_with(|| NativeAddonModule {
            logical_id: logical_id.clone(),
            package: owner_package,
            version,
            source_path: canonical.to_path_buf(),
            package_dir: package_root,
            entry_relative,
            ship_package_payload: true,
            reach,
            node_api_imports,
            #[cfg(feature = "target-wasi")]
            wasm_archives: Vec::new(),
        });
    Ok(Some(logical_id))
}

/// WASI: record the addon at `entry` (a `.node` path inside the approved
/// package at `package_root`) that the program links from its declared wasm32
/// archives. Its logical id is the native one, `<package>/<entry>`, so the same
/// requests resolve to it; no `.node` file needs to exist.
pub(super) fn collect_linked_wasm_addon(
    ctx: &mut ModuleWalk<'_>,
    package_root: &std::path::Path,
    entry: &str,
    _archives: Vec<PathBuf>,
) -> Result<()> {
    let (actual_package, version) = package_identity_from_package_json(package_root)
        .unwrap_or_else(|| (package_root.display().to_string(), "0.0.0".to_string()));
    let Some(owner_package) = approved_owner_package(ctx, package_root, &actual_package) else {
        return Ok(());
    };
    let entry_relative = PathBuf::from(entry);
    let logical_id = format!(
        "{}/{}",
        actual_package,
        normalized_relative(&entry_relative)
    );
    ctx.out
        .native_addons
        .entry(logical_id.clone())
        .or_insert_with(|| NativeAddonModule {
            logical_id,
            package: owner_package,
            version,
            source_path: package_root.join(&entry_relative),
            package_dir: package_root.to_path_buf(),
            entry_relative,
            ship_package_payload: false,
            // The wasm32 archives' imports are not read: open.
            reach: [perry_runtime_manifest::NodeApiReach::World].into(),
            node_api_imports: Default::default(),
            #[cfg(feature = "target-wasi")]
            wasm_archives: _archives,
        });
    Ok(())
}

/// Returns true exactly for `.node` inputs handled as sidecar graph members so
/// the caller can stop before attempting to parse native bytes as source.
pub(super) fn collect_or_refuse_node_addon(
    ctx: &mut ModuleWalk<'_>,
    canonical: &std::path::Path,
    target: Option<&str>,
) -> Result<bool> {
    if canonical.extension().and_then(|ext| ext.to_str()) == Some("node")
        && (nearest_package_root(canonical)
            .as_deref()
            .is_some_and(|root| parcel_facade_without_approval(ctx, root))
            || is_other_target_package_addon(ctx, canonical, target))
    {
        return Ok(true);
    }
    collect_node_addon_request(ctx, canonical).map(|request| request.is_some())
}

/// A package's prebuilt binary for another platform is not part of this
/// target's graph. napi-rs and prebuild loaders name every platform's binary
/// in literal `require` calls and try each in turn; under Node the
/// wrong-platform load throws at runtime and the loader catches it. Such an
/// edge is left unresolved, so its `require` throws the same way. Exact
/// project paths (`perry.nativeAddonPaths`) keep their target check.
pub(super) fn is_other_target_package_addon(
    ctx: &ModuleWalk<'_>,
    canonical: &std::path::Path,
    target: Option<&str>,
) -> bool {
    if ctx.config.native_addon_paths.contains_key(canonical)
        || !nearest_package_root(canonical)
            .as_deref()
            .is_some_and(path_is_inside_node_modules)
    {
        return false;
    }
    discovery::is_other_target_addon(canonical, target)
}

fn parcel_facade_without_approval(ctx: &ModuleWalk<'_>, root: &std::path::Path) -> bool {
    package_is_parcel_watcher_facade(root)
        && package_name_from_package_json(root)
            .is_none_or(|name| approved_owner_package(ctx, root, &name).is_none())
}

fn package_is_parcel_watcher_facade(package_root: &std::path::Path) -> bool {
    package_name_from_package_json(package_root)
        .is_some_and(|name| name == "@parcel/watcher" || name.starts_with("@parcel/watcher-"))
}

fn find_node_addon_file(dir: &std::path::Path, max_depth: usize) -> Option<PathBuf> {
    if max_depth == 0 {
        return None;
    }
    let Ok(entries) = reads::read_dir(dir) else {
        return None;
    };
    for entry in entries {
        let path = entry.path();
        let file_name = entry.file_name();
        let file_name = file_name.to_string_lossy();
        if file_name == "node_modules" || file_name == ".git" {
            continue;
        }
        // The name first: each question to the disk is asked again before a kept
        // build is used, and a wildcard looks at every installed package.
        if path.extension().and_then(|ext| ext.to_str()) == Some("node") && path.ask_is_file() {
            return Some(path);
        }
        if max_depth > 1
            && path.ask_is_dir()
            && let Some(found) = find_node_addon_file(&path, max_depth - 1)
        {
            return Some(found);
        }
    }
    None
}

fn node_addon_marker(package_root: &std::path::Path) -> Option<(&'static str, String)> {
    if let Some(marker) = wildcard_node_addon_marker(package_root) {
        return Some(marker);
    }
    if let Some(node_file) = find_node_addon_file(package_root, 5) {
        return Some(("*.node", node_file.display().to_string()));
    }
    None
}

/// Cheap preflight used while expanding a wildcard across an entire install.
/// Reading package-level markers is bounded; recursively walking every file in
/// thousands of pure JS/TS packages would make source-first startup needlessly
/// expensive. A sidecar package containing a root-level `.node` file is still
/// detected, while the full guard retains its depth-five scan for packages
/// that are actually selected explicitly.
fn wildcard_node_addon_marker(package_root: &std::path::Path) -> Option<(&'static str, String)> {
    let binding_gyp = package_root.join("binding.gyp");
    if binding_gyp.ask_exists() {
        return Some(("binding.gyp", binding_gyp.display().to_string()));
    }
    let prebuilds = package_root.join("prebuilds");
    if prebuilds.ask_is_dir() {
        return Some(("prebuilds/", prebuilds.display().to_string()));
    }
    let package_json_path = package_root.join("package.json");
    if let Ok(package_json) = reads::read_to_string(&package_json_path)
        && let Ok(parsed) = serde_json::from_str::<serde_json::Value>(&package_json)
    {
        if parsed
            .get("gypfile")
            .and_then(|value| value.as_bool())
            .unwrap_or(false)
        {
            return Some((
                "package.json gypfile",
                package_json_path.display().to_string(),
            ));
        }
        if package_json_dependency_uses_native_addon_loader(&parsed, "node-gyp-build")
            || package_json_dependency_uses_native_addon_loader(&parsed, "bindings")
        {
            return Some((
                "native addon loader dependency",
                package_json_path.display().to_string(),
            ));
        }
    }
    if let Some(node_file) = find_node_addon_file(package_root, 1) {
        return Some(("*.node", node_file.display().to_string()));
    }
    None
}

/// Whether wildcard/auto `compilePackages` routing should leave this package
/// off the AOT path. Exact package opt-ins are still checked by
/// `refuse_compile_package_native_addon` and remain hard errors; this helper is
/// for broad automatic selection, where a package may be an optional
/// try/catch-guarded accelerator such as `msgpackr-extract`.
pub(in crate::commands::compile) fn package_has_unsupported_node_addon(
    package_root: &std::path::Path,
) -> bool {
    !has_perry_native_library(package_root)
        && !package_is_parcel_watcher_facade(package_root)
        && wildcard_node_addon_marker(package_root).is_some()
}

fn package_json_dependency_uses_native_addon_loader(
    package_json: &serde_json::Value,
    loader_name: &str,
) -> bool {
    ["dependencies", "optionalDependencies"]
        .iter()
        .any(|section| {
            package_json
                .get(section)
                .and_then(|deps| deps.as_object())
                .is_some_and(|deps| deps.contains_key(loader_name))
        })
}

/// A `.node` file is a compiled N-API addon — a Mach-O/ELF/PE shared object,
/// not source. Both module-read paths in `collect_modules` call
/// `fs::read_to_string`, so reaching one with a `.node` file reports
/// "stream did not contain valid UTF-8", which names neither the real
/// constraint nor the package responsible.
///
/// `refuse_compile_package_native_addon` already covers the case where the
/// addon sits in a package that resolved to a `compilePackages` root, but a
/// platform-specific sidecar package (the napi-rs layout: `@napi-rs/keyring`
/// depends on `@napi-rs/keyring-darwin-arm64`, which contains nothing but the
/// `.node` file and a package.json) can be reached without its root ever being
/// classified. Guard the read itself so the diagnostic is the same either way.
pub(super) fn refuse_compile_package_native_addon(
    ctx: &mut ModuleWalk<'_>,
    canonical: &std::path::Path,
) -> Result<()> {
    let Some(package_root) = package_root_for_compile_package(ctx, canonical) else {
        return Ok(());
    };
    // The host project can legitimately contain exact path-authorized addons
    // (#9606). This package-wide preflight exists for dependencies selected by
    // `compilePackages`; project members are checked individually when their
    // `.node` edge is collected, so scanning the host root here would reject
    // an authorized addon merely because Bun-root routing selected the host
    // JS. Keep checking symlinked/file: dependency roots outside node_modules.
    if ctx.config.cache_root.starts_with(&package_root) {
        return Ok(());
    }
    if !ctx.check_native_addon_root(&package_root) {
        return Ok(());
    }
    if has_perry_native_library(&package_root) {
        return Ok(());
    }
    if package_is_parcel_watcher_facade(&package_root) {
        return Ok(());
    }
    if package_name_from_package_json(&package_root)
        .is_some_and(|name| approved_owner_package(ctx, &package_root, &name).is_some())
    {
        return Ok(());
    }
    let Some((marker, marker_path)) = node_addon_marker(&package_root) else {
        return Ok(());
    };
    let package_name = package_name_from_package_json(&package_root)
        .unwrap_or_else(|| package_root.display().to_string());
    anyhow::bail!(
        "package `{}` is in `perry.compilePackages` but uses a Node native addon ({}) at {}.\n\
         Perry loads `.node` / Node-API addons only through an explicit host policy. \
         Add an exact `{}` entry to `perry.nativeAddons`, remove the package from \
         `perry.compilePackages`, choose a pure JS/TS package, or replace the native \
         boundary with a Perry native binding (`perry.nativeLibrary` / perry-ffi).",
        package_name,
        marker,
        marker_path,
        package_name
    );
}

#[cfg(test)]
mod binary_tests;
#[cfg(test)]
mod scan_tests;
