//! Build and run the executable link command.
//!
//! Tier 2.1 final extraction (v0.5.342) — moves the per-platform link command
//! construction out of `crates/perry/src/commands/compile.rs::run_with_parse_cache`.
//! Pre-extraction, the link logic was a ~1240-LOC inline block inside the
//! orchestrator, fanning out across macOS / iOS / tvOS / visionOS / watchOS /
//! Android / Linux / Windows / cross-compile permutations. Co-locating it here
//! lets the orchestrator stay focused on parse / lower / codegen / cache / link
//! sequencing instead of churning the same file every time a platform-specific
//! link flag changes.
//!
//! The `dylib` link path stays inline in compile.rs because it returns early
//! with a `CompileResult`. Per-platform `.app` bundling and Android companion
//! `.so` copying also stay in compile.rs — they happen after the link
//! returns and need access to many post-link variables (`exe_path`,
//! `result_bundle_id`, etc.) that don't belong in this module.
//!
//! Wave 4 split (v0.5.x) — the per-platform linker-`Command` selection (~615
//! LOC of `if is_watchos { swiftc … } else if is_ios { clang … } else if …`)
//! moved into `platform_cmd.rs` so this file stays under the 2k-LOC soft
//! ceiling. The orchestrator below still drives the full link line; only the
//! initial `Command::new(<toolchain>)` + sysroot/triple/entry-rewrite prelude
//! lives in the sibling module.

use anyhow::{Result, anyhow};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::OutputFormat;

use super::{
    CompilationContext, StdlibEvidence, WindowsTargetArch, android_target, apple_sdk_version,
    dedup_native_lib_for_tier3, dedup_runtime_for_tier3, dedup_stdlib_for_tier3,
    dedup_ui_lib_against_linked_libs, find_lld_link, find_llvm_tool, find_msvc_lib_paths,
    find_msvc_link_exe, find_perry_windows_sdk, find_stdlib_library, find_ui_library,
    find_visionos_swift_runtime, find_watchos_swift_runtime, is_android_target,
    is_native_windows_target, is_windows_target, localize_bundled_jni_in_stdlib,
    localize_stdlib_stub_symbols, rust_target_triple, strip_bundled_runtime_from_well_known_lib,
    strip_bundled_shared_deps_from_well_known_lib, strip_duplicate_objects_from_lib_with_evidence,
    strip_duplicate_objects_from_well_known_lib, windows_pe_subsystem_flag,
    windows_subsystem_needs_ui, windows_target_arch,
};

mod archive_cache;
mod build_and_run;
mod elf_linker;
mod function_layout;
mod glibc_version;
mod handed_imports;
mod harmonyos_objects;
mod hot_data_order;
mod hot_text_order;
mod hot_text_order_macho;
mod hot_text_start;
pub(crate) mod lazy_imports;
mod link_cache;
mod link_inputs;
mod linux_dylib_libs;
mod linux_ui_libs;
mod macos_libs;
mod mobile_system_libs;
mod native_features;
mod pkg_config;
mod platform;
mod platform_cmd;
#[cfg(feature = "target-wasi")]
mod primitive_program;
mod sanitizer;
mod staticlib;
#[cfg(feature = "target-wasi")]
pub(super) mod wasi;
#[cfg(feature = "target-wasi")]
mod wasm_symbols;
mod watchos_frameworks;
pub(super) mod windows_link;
mod winui_assets;

use archive_cache::{PreparedArchiveInputs, prepare_well_known_archives};
pub(super) use build_and_run::{LinkInvocation, build_and_run_link};
pub(super) use elf_linker::debug_build_linker;
pub(super) use link_cache::{
    ByStamp, KeptLink, LinkCacheStatus, file_stamp, input_file_digest, is_archive, keep_link,
};
use link_cache::{LinkObjects, prepare_link_cache_status};
pub(super) use link_inputs::{LinkInputState, LinkInputs};
pub(super) use linux_dylib_libs::push_unix_dylib_output;
pub(crate) use platform::LinkPlatform;
pub use platform_cmd::select_linker_command;
pub(super) use staticlib::staticlib_link_args;
#[cfg(test)]
pub(super) use windows_link::WINDOWS_APP_MANIFEST; // consumed only by windows_link_tests
#[cfg(test)]
pub(super) use windows_link::{embed_app_manifest, linker_is_msvc_link_exe};

/// Whether the final link takes perry-runtime from the UI library instead of
/// `libperry_runtime`: Android, watchOS and visionOS link the UI staticlib,
/// which bundles its own copy of the runtime, and leave the standalone runtime
/// archive off the link line (ELF would pick either copy; swiftc rejects the
/// duplicates). watchOS links the UI library even without `needs_ui`
/// (#607). The link and the GC effects table (`gc_effects_sidecar`) both ask
/// this one question, so the table always describes the runtime that links.
pub(super) fn ui_lib_provides_runtime(needs_ui: bool, target: Option<&str>) -> bool {
    let is_watchos = matches!(target, Some("watchos") | Some("watchos-simulator"));
    let is_visionos = matches!(target, Some("visionos-simulator") | Some("visionos"));
    (is_android_target(target) || is_watchos || is_visionos)
        && (needs_ui || is_watchos)
        && find_ui_library(target).is_some()
}

/// Symbols a plugin host must export so `dlopen`'d / `LoadLibrary`'d plugin
/// shared libraries can resolve them against the host process at load time.
///
/// Plugins (`.dylib` / `.so` / `.dll`) link against the host's copies of
/// these symbols rather than bringing their own — see
/// `crates/perry-runtime/src/plugin.rs::perry_plugin_load`. On macOS we
/// use `-Wl,-u,_<sym>` to force the linker to keep them past dead-strip;
/// on Linux `-rdynamic` exports the whole set; on Windows we write a
/// `.def` file and pass `/DEF:<path>` to `link.exe` (the MSVC equivalent
/// of `-rdynamic`).
pub(super) const PLUGIN_HOST_SYMBOLS: &[&str] = &[
    // Runtime allocation / value primitives
    "js_array_alloc",
    "js_array_from_f64",
    // The inline push tier's no-collect growth (`expr/array_push.rs`).
    "js_array_grow_for_push",
    "js_array_push_f64",
    "js_bigint_is_zero",
    "js_closure_alloc",
    "js_console_log_spread",
    "js_dynamic_object_get_property",
    "js_dynamic_string_equals",
    "js_gc_register_global_root",
    "js_is_truthy",
    "js_jsvalue_compare",
    "js_jsvalue_equals",
    "js_nanbox_get_pointer",
    "js_nanbox_pointer",
    "js_nanbox_string",
    "js_native_call_method",
    "js_object_alloc_class_with_keys",
    "js_object_alloc_with_shape",
    "js_register_class_declaration",
    "js_string_char_code_at",
    "js_string_from_bytes",
    "js_string_length",
    "perry_debug_trace_init",
    "perry_debug_trace_init_done",
    "perry_init_guard_check_and_set",
    // Plugin manager (perry-plugin)
    "perry_plugin_load",
    "perry_plugin_unload",
    "perry_plugin_emit_hook",
    "perry_plugin_emit_event",
    "perry_plugin_invoke_tool",
    "perry_plugin_register_hook",
    "perry_plugin_register_hook_ex",
    "perry_plugin_unregister_hook",
    "perry_plugin_register_tool",
    "perry_plugin_unregister_tool",
    "perry_plugin_register_service",
    "perry_plugin_unregister_service",
    "perry_plugin_register_route",
    "perry_plugin_unregister_route",
    "perry_plugin_list_plugins",
    "perry_plugin_list_hooks",
    "perry_plugin_list_tools",
    "perry_plugin_count",
    "perry_plugin_set_metadata",
    "perry_plugin_get_config",
    "perry_plugin_on",
    "perry_plugin_off",
    "perry_plugin_emit",
    "perry_plugin_log",
    "perry_plugin_set_config",
    "perry_plugin_discover",
    "perry_plugin_init",
];

/// Runtime function behind the Node-API names a Windows host does not link.
const NODE_API_REFUSAL: &str = "perry_node_api_unlinked";

fn add_node_api_host_link_args(
    cmd: &mut Command,
    ctx: &CompilationContext,
    is_windows: bool,
    is_linux: bool,
    is_android: bool,
    is_harmonyos: bool,
    is_cross_macos: bool,
) -> Result<()> {
    // Export the addons' Node-API imports, Perry's supplemental C surface and
    // the `@tool` entry points.
    // An open addon can still reach the full Node-API host.
    let mut exports = ctx.node_api_host_exports();
    exports.extend(ctx.perry_c_host_exports());
    exports.extend(ctx.tool_host_exports());
    if exports.is_empty() {
        return Ok(());
    }
    if is_windows {
        for symbol in &exports {
            cmd.arg(format!("/INCLUDE:{symbol}"));
            cmd.arg(format!("/EXPORT:{symbol}"));
        }
        for symbol in ctx.node_api_host_refusals() {
            cmd.arg(format!("/EXPORT:{symbol}={NODE_API_REFUSAL}"));
        }
    } else if is_linux || is_android || is_harmonyos {
        for symbol in &exports {
            cmd.arg(format!("-Wl,-u,{symbol}"));
            cmd.arg(format!("-Wl,--export-dynamic-symbol={symbol}"));
        }
    } else {
        let exports_path = ctx.cache_dir.join("node-api-host-exports.txt");
        if let Some(parent) = exports_path.parent() {
            fs::create_dir_all(parent)?;
        }
        // An exported-symbols list hides every name it omits, `-u` included,
        // so a plugin host lists its API here too.
        let mut listed: Vec<&str> = exports.clone();
        if ctx.needs_plugins {
            listed.extend(PLUGIN_HOST_SYMBOLS);
            for native_lib in &ctx.native_libraries {
                if native_lib.module.contains("plugin") {
                    listed.extend(native_lib.functions.iter().map(|f| f.name.as_str()));
                }
            }
        }
        let list = listed
            .iter()
            .map(|symbol| format!("_{symbol}\n"))
            .collect::<String>();
        fs::write(&exports_path, list)?;
        if is_cross_macos {
            cmd.arg("-exported_symbols_list").arg(&exports_path);
            for symbol in &exports {
                cmd.arg("-u").arg(format!("_{symbol}"));
            }
        } else {
            cmd.arg(format!(
                "-Wl,-exported_symbols_list,{}",
                exports_path.display()
            ));
            for symbol in &exports {
                cmd.arg(format!("-Wl,-u,_{symbol}"));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod host_export_list_tests {
    use super::*;

    #[test]
    fn a_macos_plugin_host_with_tools_lists_both_apis() {
        let dir = tempfile::tempdir().unwrap();
        let mut ctx = CompilationContext::new(dir.path().to_path_buf());
        ctx.cache_dir = dir.path().join("cache");
        ctx.declares_tools = true;
        ctx.needs_plugins = true;
        let mut cmd = Command::new("cc");
        add_node_api_host_link_args(&mut cmd, &ctx, false, false, false, false, false).unwrap();
        let list = fs::read_to_string(ctx.cache_dir.join("node-api-host-exports.txt")).unwrap();
        let listed: Vec<&str> = list.lines().collect();
        for symbol in [
            "_perry_intent_dispatch",
            "_perry_intent_free",
            "_perry_plugin_load",
        ] {
            assert!(listed.contains(&symbol), "{symbol} missing from {listed:?}");
        }
    }
}

#[cfg(test)]
mod node_api_symbol_inventory_tests {
    use perry_runtime_manifest::{node_api_host_symbols, perry_c_host_symbols};
    use std::collections::BTreeSet;

    #[test]
    fn checked_in_inventory_matches_every_exported_host_function() {
        let source = [
            include_str!("../../../../../perry-runtime/src/node_api_host/async_work.rs"),
            include_str!("../../../../../perry-runtime/src/node_api_host/bigint.rs"),
            include_str!("../../../../../perry-runtime/src/node_api_host/buffers.rs"),
            include_str!("../../../../../perry-runtime/src/node_api_host/functions.rs"),
            include_str!("../../../../../perry-runtime/src/node_api_host/lifecycle.rs"),
            include_str!("../../../../../perry-runtime/src/node_api_host/loader.rs"),
            include_str!("../../../../../perry-runtime/src/node_api_host/metadata.rs"),
            include_str!("../../../../../perry-runtime/src/node_api_host/mod.rs"),
            include_str!("../../../../../perry-runtime/src/node_api_host/modules.rs"),
            include_str!("../../../../../perry-runtime/src/node_api_host/promises.rs"),
            include_str!("../../../../../perry-runtime/src/node_api_host/properties.rs"),
            include_str!("../../../../../perry-runtime/src/node_api_host/scopes.rs"),
            include_str!("../../../../../perry-runtime/src/node_api_host/tsfn.rs"),
            include_str!("../../../../../perry-runtime/src/node_api_host/values.rs"),
        ]
        .join("\n");
        let export_re = perry_perex::tooling::Regex::new(
            r#"(?s)#\[unsafe\(no_mangle\)\]\s*pub(?:\([^)]*\))?\s+(?:unsafe\s+)?extern\s+"C"\s+fn\s+((?:napi|node_api)_[A-Za-z0-9_]+)"#,
        )
        .unwrap();
        let source_exports = export_re
            .captures_iter(&source)
            .map(|capture| capture[1].to_string())
            .collect::<BTreeSet<_>>();
        let inventory = node_api_host_symbols()
            .map(str::to_string)
            .collect::<BTreeSet<_>>();
        assert_eq!(inventory, source_exports);
    }

    #[test]
    fn perry_c_inventory_matches_exported_runtime_functions() {
        let source = include_str!("../../../../../perry-runtime/src/embedded.rs");
        let export_re = perry_perex::tooling::Regex::new(
            r#"(?s)#\[unsafe\(no_mangle\)\]\s*pub(?:\([^)]*\))?\s+(?:unsafe\s+)?extern\s+"C"\s+fn\s+(perry_[A-Za-z0-9_]+)"#,
        )
        .unwrap();
        let source_exports = export_re
            .captures_iter(source)
            .map(|capture| capture[1].to_string())
            .collect::<BTreeSet<_>>();
        let inventory = perry_c_host_symbols()
            .map(str::to_string)
            .collect::<BTreeSet<_>>();
        assert_eq!(inventory, source_exports);
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct NativeBackendLinkMetadata {
    backend: super::NativeBackend,
    prebuilt: Option<PathBuf>,
    frameworks: Vec<String>,
    libs: Vec<String>,
    lib_dirs: Vec<PathBuf>,
    pkg_config: Vec<String>,
}

fn select_available_backend_link_metadata(
    target_config: &super::TargetNativeConfig,
) -> Vec<NativeBackendLinkMetadata> {
    if !target_config.available {
        return Vec::new();
    }

    target_config
        .backends
        .iter()
        .filter(|backend| backend.available)
        .map(|backend| NativeBackendLinkMetadata {
            backend: backend.backend,
            prebuilt: backend.prebuilt.clone(),
            frameworks: backend.frameworks.clone(),
            libs: backend.libs.clone(),
            lib_dirs: backend.lib_dirs.clone(),
            pkg_config: backend.pkg_config.clone(),
        })
        .collect()
}

/// Windows system libraries that wgpu's graphics backends reference but
/// the wgpu crate's own `#[link]` attrs don't cover (#5812 item 2):
///
/// - `d3dcompiler.lib` — the d3d12 backend calls `D3DCompile` (HLSL →
///   DXBC shader compilation).
/// - `opengl32.lib` — wgpu's gl backend (compiled in alongside
///   d3d12/vulkan on Windows) calls the `wgl*` context entry points.
///
/// Without these, a Windows app linking a wgpu-backed native ext fails
/// with LNK2019 unresolved externals. Keyed off the manifest's *declared*
/// backends (not the `available` prebuilt flag): the unresolved symbols
/// come from the main staticlib's references, and appending an
/// unreferenced `.lib` is harmless on MSVC (only referenced objects are
/// pulled). d3d12 is Windows-only, so its presence reliably signals the
/// ext pulls wgpu's d3d12 + gl backends; vulkan-on-Windows still compiles
/// the gl fallback, so it needs `opengl32` too. Returns the `.lib` names
/// in link order.
fn windows_wgpu_backend_syslibs(target_config: &super::TargetNativeConfig) -> Vec<&'static str> {
    let has_d3d12 = target_config
        .backends
        .iter()
        .any(|backend| backend.backend.as_str() == "d3d12");
    let has_vulkan = target_config
        .backends
        .iter()
        .any(|backend| backend.backend.as_str() == "vulkan");
    let mut libs = Vec::new();
    if has_d3d12 {
        libs.push("d3dcompiler.lib");
    }
    if has_d3d12 || has_vulkan {
        libs.push("opengl32.lib");
    }
    libs
}

#[cfg(test)]
mod native_package_selection_tests {
    use super::*;
    use crate::commands::compile::{
        NativeBackend, NativeBackendConfig, NativeBackendPackageMetadata, TargetNativeConfig,
    };

    fn target_config() -> TargetNativeConfig {
        TargetNativeConfig {
            available: true,
            unavailable_reason: None,
            crate_path: PathBuf::from("crate"),
            lib_name: "demo".to_string(),
            prebuilt: Some(PathBuf::from("target/libdemo.a")),
            frameworks: vec!["Metal".to_string()],
            optional_frameworks: Vec::new(),
            frameworks_env: None,
            libs: vec!["z".to_string()],
            lib_dirs: vec![PathBuf::from("vendor/lib")],
            pkg_config: vec!["openssl".to_string()],
            resources: vec![PathBuf::from("resources/common.dat")],
            shader_outputs: vec![PathBuf::from("shaders/common.spv")],
            backends: Vec::new(),
            swift_sources: Vec::new(),
            metal_sources: vec![PathBuf::from("shaders/default.metal")],
            host_surface: None,
        }
    }

    fn backend_config(backend: NativeBackend, available: bool) -> NativeBackendConfig {
        NativeBackendConfig {
            backend,
            available,
            unavailable_reason: if available {
                None
            } else {
                Some("not shipped".to_string())
            },
            prebuilt: Some(PathBuf::from(format!("backend/{}.a", backend.as_str()))),
            frameworks: vec![format!("{}Framework", backend.as_str())],
            libs: vec![format!("{}_sys", backend.as_str())],
            lib_dirs: vec![PathBuf::from(format!("vendor/{}/lib", backend.as_str()))],
            pkg_config: vec![format!("{}-pkg", backend.as_str())],
            shader_sources: vec![PathBuf::from(format!("shaders/{}.src", backend.as_str()))],
            shader_outputs: vec![PathBuf::from(format!("shaders/{}.bin", backend.as_str()))],
            resources: vec![PathBuf::from(format!("resources/{}", backend.as_str()))],
            package: NativeBackendPackageMetadata {
                name: Some(format!("demo-{}", backend.as_str())),
                version: Some("1.0.0".to_string()),
                kind: Some("shader-package".to_string()),
            },
        }
    }

    #[test]
    fn selection_includes_available_backend_link_metadata() {
        let mut tc = target_config();
        tc.backends
            .push(backend_config(NativeBackend::Vulkan, true));
        tc.backends
            .push(backend_config(NativeBackend::D3d12, false));

        let selection = select_available_backend_link_metadata(&tc);

        assert_eq!(selection.len(), 1);
        let backend = &selection[0];
        assert_eq!(backend.backend, NativeBackend::Vulkan);
        assert_eq!(backend.prebuilt, Some(PathBuf::from("backend/vulkan.a")));
        assert_eq!(backend.frameworks, vec!["vulkanFramework".to_string()]);
        assert_eq!(backend.libs, vec!["vulkan_sys".to_string()]);
        assert_eq!(backend.lib_dirs, vec![PathBuf::from("vendor/vulkan/lib")]);
        assert_eq!(backend.pkg_config, vec!["vulkan-pkg".to_string()]);
    }

    #[test]
    fn unavailable_target_selects_no_backend_link_metadata() {
        let mut tc = target_config();
        tc.available = false;
        tc.backends
            .push(backend_config(NativeBackend::Vulkan, true));

        let selection = select_available_backend_link_metadata(&tc);

        assert!(selection.is_empty());
    }

    /// #5812 item 2 — a d3d12 backend pulls both `D3DCompile`
    /// (d3dcompiler.lib) and wgpu's gl fallback (opengl32.lib).
    #[test]
    fn d3d12_backend_appends_d3dcompiler_and_opengl32() {
        let mut tc = target_config();
        tc.backends.push(backend_config(NativeBackend::D3d12, true));
        assert_eq!(
            super::windows_wgpu_backend_syslibs(&tc),
            vec!["d3dcompiler.lib", "opengl32.lib"]
        );
    }

    /// vulkan-on-Windows still compiles wgpu's gl fallback (opengl32.lib)
    /// but does not need d3dcompiler.
    #[test]
    fn vulkan_backend_appends_only_opengl32() {
        let mut tc = target_config();
        tc.backends
            .push(backend_config(NativeBackend::Vulkan, true));
        assert_eq!(
            super::windows_wgpu_backend_syslibs(&tc),
            vec!["opengl32.lib"]
        );
    }

    /// The syslibs are keyed off *declared* backends, not the `available`
    /// prebuilt flag — the unresolved symbols come from the main staticlib,
    /// and an unreferenced `.lib` is harmless on MSVC.
    #[test]
    fn d3d12_backend_appends_syslibs_even_when_unavailable() {
        let mut tc = target_config();
        tc.backends
            .push(backend_config(NativeBackend::D3d12, false));
        assert_eq!(
            super::windows_wgpu_backend_syslibs(&tc),
            vec!["d3dcompiler.lib", "opengl32.lib"]
        );
    }

    /// A non-graphics native lib (no wgpu backends) gets no extra syslibs.
    #[test]
    fn no_backends_appends_no_syslibs() {
        let tc = target_config();
        assert!(super::windows_wgpu_backend_syslibs(&tc).is_empty());
    }

    /// Metal is Apple-only and never triggers the Windows wgpu syslibs.
    #[test]
    fn metal_backend_appends_no_windows_syslibs() {
        let mut tc = target_config();
        tc.backends.push(backend_config(NativeBackend::Metal, true));
        assert!(super::windows_wgpu_backend_syslibs(&tc).is_empty());
    }
}

/// Walk up from the entry `.ts` to the directory holding `perry.toml`.
/// Mirrors `widget_build::project_root_for` — kept local so the link
/// module doesn't reach across sibling modules for one path lookup.
fn find_project_root_for(input: &Path) -> Option<PathBuf> {
    let mut dir = input.canonicalize().ok()?;
    for _ in 0..8 {
        dir = dir.parent()?.to_path_buf();
        if dir.join("perry.toml").exists() {
            return Some(dir);
        }
    }
    None
}

/// Resolve the vendored optional-framework search directory for a native
/// library that gates an SDK on `frameworks_env` (issue #1303 — e.g.
/// `@perryts/google-auth`'s `PERRY_GOOGLE_SIGN_IN_FRAMEWORK_DIR`).
///
/// Precedence (matches the issue's contract):
///   1. The `frameworks_env` env var, when set in the process environment
///      — today's local `perry compile` behavior. Returned verbatim.
///   2. `perry.toml [google_auth].framework_dir`, resolved relative to the
///      project root → absolute. This is what survives the `perry publish`
///      worker round-trip: the dev's shell env doesn't transfer and an
///      absolute local path wouldn't exist on the worker, but perry.toml +
///      the project-relative dir are both uploaded with `--project`, so the
///      worker's `perry compile` re-resolves the same dir.
///
/// Returns `None` when neither source yields a path. Callers still check
/// `is_dir()` before linking, so a stale/misspelled path skips silently
/// (the wrapper's `#if canImport(...)` fallback keeps the link valid).
fn resolve_optional_framework_dir(env_name: &str, args_input: &Path) -> Option<PathBuf> {
    // 1. Explicit env var wins (today's behavior).
    if let Some(dir) = std::env::var_os(env_name)
        && !dir.is_empty()
    {
        return Some(PathBuf::from(dir));
    }
    // 2. Project-relative `perry.toml [google_auth].framework_dir`.
    let project_root = find_project_root_for(args_input)?;
    let content = fs::read_to_string(project_root.join("perry.toml")).ok()?;
    let doc = content.parse::<toml::Table>().ok()?;
    let rel = doc
        .get("google_auth")?
        .as_table()?
        .get("framework_dir")?
        .as_str()?;
    Some(project_root.join(rel))
}

/// `PERRY_EXTRA_LINK_ARGS`: whitespace-separated arguments appended verbatim,
/// last, to every final link perry runs: the executable, the dylib, the proven
/// tiny program and the WASI component. A diagnostic input (e.g.
/// `-Wl,-why_live,_js_fs_open` to ask ld64 why a symbol survived dead-strip,
/// or a layout-pad object for startup A/Bs); not part of any documented
/// stable surface. One reader, so no link path silently drops it.
pub(super) fn extra_link_args() -> Vec<String> {
    split_link_env("PERRY_EXTRA_LINK_ARGS")
}

/// `PERRY_LINK_PAD`: whitespace-separated pad objects placed on the link line
/// right after the compiled objects and before the runtime archive (and any
/// other library), on every final link perry runs. A measurement input for
/// startup A/Bs: the linker lays input sections out in command-line order, so
/// a pad here moves every runtime byte of the section it pads, which an
/// input appended last (`PERRY_EXTRA_LINK_ARGS`) cannot do. Not part of any
/// documented stable surface; unset, the link line is unchanged. One reader,
/// so no link path silently drops it.
pub(super) fn link_pad_args() -> Vec<String> {
    split_link_env("PERRY_LINK_PAD")
}

/// Whether `PERRY_EXTRA_LINK_ARGS` turns the executable link into a shared library
/// (`-dynamiclib` on Apple, `-shared` on ELF): the image is then a library a host
/// loads (the agent framework), not an app, so no app bundle is built around it.
pub(super) fn extra_link_args_link_a_library() -> bool {
    links_a_library(&extra_link_args())
}

fn links_a_library(args: &[String]) -> bool {
    args.iter()
        .any(|arg| arg == "-dynamiclib" || arg == "-shared")
}

#[cfg(test)]
#[test]
fn a_dynamiclib_or_shared_link_arg_links_a_library() {
    let args = |s: &str| s.split_whitespace().map(str::to_string).collect::<Vec<_>>();
    assert!(links_a_library(&args(
        "-dynamiclib -Wl,-install_name,@rpath/A.framework/A"
    )));
    assert!(links_a_library(&args("-shared")));
    assert!(!links_a_library(&args(
        "-Wl,-why_live,_js_fs_open -Wl,-shared_region"
    )));
    assert!(!links_a_library(&[]));
}

fn split_link_env(name: &str) -> Vec<String> {
    std::env::var(name)
        .map(|value| value.split_whitespace().map(str::to_string).collect())
        .unwrap_or_default()
}

/// Quote one linker argument for a response file. `msvc` selects `link.exe` /
/// `lld-link` rules (a `"` toggles a quoted run; backslashes are literal Windows
/// path separators, so they are NOT escaped — only an embedded `"` is escaped as
/// `\"`); otherwise GNU/clang rules (`\` and `"` escape the next character, both
/// inside and outside double quotes, so both are backslash-escaped). An argument
/// with no whitespace/quote and no backslash needs no quoting in either dialect —
/// the common case (long object/lib paths).
pub(super) fn quote_response_arg(arg: &str, msvc: bool) -> String {
    let needs_quote = arg.is_empty()
        || arg
            .bytes()
            .any(|b| matches!(b, b' ' | b'\t' | b'\n' | b'\r' | b'"'));
    if !needs_quote {
        // #5740 / #6333 — GNU-style tokenizers (clang, gcc, ld: everything
        // reached through a non-MSVC driver) treat `\` as an escape character
        // *outside* quotes too, not just inside them. A plain Windows object
        // path has no spaces, so it took this early return verbatim and the
        // driver ate every separator: `C:\Users\me\AppData\...\app_ts.o` came
        // back out of the tokenizer as `C:UsersmeAppData...app_ts.o` ("it seems
        // the dir replace the \ split"). This bites the Windows-host →
        // Android/HarmonyOS/Linux cross-links, which use the NDK/SDK clang
        // driver (GNU rules) while the response-file path itself is taken on
        // every Windows host.
        //
        // Escape rather than rewrite to `/`: doubling the backslash round-trips
        // the argument byte-for-byte through the tokenizer on *any* host, so a
        // POSIX file whose name legitimately contains a backslash still links
        // (a blanket `\` → `/` substitution would corrupt it).
        if !msvc && arg.contains('\\') {
            return arg.replace('\\', "\\\\");
        }
        return arg.to_string();
    }
    let mut out = String::with_capacity(arg.len() + 2);
    out.push('"');
    for c in arg.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' if !msvc => out.push_str("\\\\"),
            _ => out.push(c),
        }
    }
    out.push('"');
    out
}

/// Argument bytes above which a link goes through a response file on every
/// host. macOS caps a spawn's argument vector plus environment at 1 MiB
/// (`ARG_MAX`), and a large program's object list passes that: opencode's
/// ~7,000 modules failed with `Argument list too long (os error 7)`. Linux
/// allows more in total, but this keeps every host far from its limit.
pub(super) const INLINE_LINK_ARG_BYTES_MAX: usize = 256 * 1024;

/// Do these link arguments need a response file instead of the command line?
pub(super) fn link_args_need_response_file<'a>(
    args: impl IntoIterator<Item = &'a std::ffi::OsStr>,
) -> bool {
    args.into_iter().map(|a| a.len() + 1).sum::<usize>() > INLINE_LINK_ARG_BYTES_MAX
}

/// Render a linker `Command`'s full argument vector as response-file content
/// (one quoted arg per line). Pure + unit-tested; the `\n` separator and
/// per-arg quoting are what `link.exe`/`lld-link`/`clang` accept via `@file`.
pub(super) fn response_file_contents(args: &[String], msvc: bool) -> String {
    let mut s = String::new();
    for a in args {
        s.push_str(&quote_response_arg(a, msvc));
        s.push('\n');
    }
    s
}

/// `link.exe` reads a file without a byte order mark in the ANSI code page, so a
/// path with a letter outside ASCII would name another file.
fn response_file_bytes(contents: String, msvc: bool) -> Vec<u8> {
    if !msvc {
        return contents.into_bytes();
    }
    let marked = std::iter::once(0xFEFF).chain(contents.encode_utf16());
    marked.flat_map(u16::to_le_bytes).collect()
}

/// Path to the Android NDK's `clang` driver for the current build host.
///
/// #1508 — the host tag names the *build* machine's prebuilt toolchain, not the
/// target; a Windows host must not fall through to `linux-x86_64`, a path the NDK
/// doesn't ship.
///
/// #5740 — this drives `clang` itself rather than the NDK's per-target wrapper
/// (`<triple>24-clang`), which is a two-line shim that execs
/// `clang --target=<triple>24 "$@"`. Every caller here already passes the
/// architecture-specific `-target` explicitly, so the two are
/// equivalent — except on Windows, where the wrapper is a `.cmd` batch file:
/// Rust's `Command` can only spawn a batch file through `cmd.exe`, which layers
/// a second round of command-line quoting (plus the batch-escaping restrictions
/// from the CVE-2024-24576 fix) over an already-long link line.
pub(super) fn ndk_clang_path(ndk_home: &str) -> String {
    let host_tag = if cfg!(target_os = "macos") {
        "darwin-x86_64"
    } else if cfg!(target_os = "windows") {
        "windows-x86_64"
    } else {
        "linux-x86_64"
    };
    format!(
        "{}/toolchains/llvm/prebuilt/{}/bin/clang{}",
        ndk_home,
        host_tag,
        if cfg!(target_os = "windows") {
            ".exe"
        } else {
            ""
        }
    )
}

/// Render the `@<file>` argument that points the linker at the response file.
///
/// This one is passed on the *command line*, so it is not subject to the
/// response-file tokenizer — but on a Windows host it may still travel through
/// a `cmd.exe`-mediated driver wrapper (the NDK ships `.cmd` shims, and Rust
/// spawns those via `cmd.exe`). Every non-MSVC driver we hand it to (clang,
/// gcc, ld) accepts `/` as a path separator on Windows, so normalizing the
/// separators there sidesteps that whole layer of quoting (#5740).
///
/// `windows_host` gates the rewrite: on POSIX a backslash is a legal filename
/// character, so the path is passed through untouched.
pub(super) fn response_file_arg(rsp_display: &str, msvc: bool, windows_host: bool) -> String {
    if !msvc && windows_host {
        format!("@{}", rsp_display.replace('\\', "/"))
    } else {
        format!("@{}", rsp_display)
    }
}

/// Rewrite a linker invocation to pass its arguments via a response file
/// (`<linker> @<file>`) instead of inline, dodging the Windows `CreateProcess`
/// command-line length cap (os error 206) on links with many object files.
/// Preserves program, env overrides, and working directory. The response file
/// goes in the OS temp dir under a per-process/-output unique name (so parallel
/// links don't clobber each other) and the caller deletes it after the link.
/// Returns `None` if there's nothing to gain (no args) or the file can't be
/// written — the caller then keeps the original inline command.
fn rewrite_link_with_response_file(cmd: &Command, msvc: bool) -> Option<(Command, PathBuf)> {
    let args: Vec<String> = cmd
        .get_args()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    if args.is_empty() {
        return None;
    }
    let contents = response_file_bytes(response_file_contents(&args, msvc), msvc);
    let rsp = std::env::temp_dir().join(format!("perry-link-{}.rsp", std::process::id()));
    fs::write(&rsp, contents).ok()?;

    let mut new_cmd = Command::new(cmd.get_program());
    new_cmd.arg(response_file_arg(
        &rsp.display().to_string(),
        msvc,
        cfg!(target_os = "windows"),
    ));
    // Preserve env overrides (e.g. MSVC LIB/PATH set by select_linker_command)
    // and the working directory the original command was configured with.
    for (key, val) in cmd.get_envs() {
        match val {
            Some(v) => {
                new_cmd.env(key, v);
            }
            None => {
                new_cmd.env_remove(key);
            }
        }
    }
    if let Some(cwd) = cmd.get_current_dir() {
        new_cmd.current_dir(cwd);
    }
    Some((new_cmd, rsp))
}

/// `--start-group` / `--end-group` around the perry static-archive block on
/// ELF links (#8930).
///
/// GNU `ld` scans each archive on the command line exactly once, left to
/// right, and pulls only the members that resolve symbols undefined *at that
/// moment*. The perry archive block is mutually recursive, and the direction
/// of that recursion is the opposite of the command-line order:
///
///   * the user objects reference `js_*` symbols that **perry-stdlib**
///     provides, so the well-known wrapper archives listed BEFORE stdlib
///     resolve nothing at all — in the #8930 repro not one of the 92
///     eventually-linked wrapper members was pulled from that first listing;
///   * every wrapper member came from the repeat AFTER stdlib, on references
///     that stdlib's own members had just opened (`js_node_http_*`, …);
///   * those wrapper members then reference back INTO stdlib, which `ld` has
///     already walked past and never revisits.
///
/// While a wrapper archive bundled its own copy of everything it closed over,
/// the third step was invisible. It turns into a hard error the moment
/// `strip_bundled_shared_deps_from_well_known_lib` drops a bundled member
/// *because stdlib provides it* — a correct decision by the archive index,
/// but one that only holds if `ld` can still get back to stdlib. #8930 is
/// exactly that shape: `futures_channel::mpsc::SenderTask::notify`, exported
/// by the linked `libperry_stdlib.a`'s own `futures_channel` member and
/// referenced by a kept `perry_ext_http` codegen unit, with no path from the
/// one to the other.
///
/// A group makes `ld` re-scan the block until it reaches a fixed point, which
/// is the guarantee a mutually recursive archive set needs. Repeating a single
/// archive (the codebase's usual "archive twice" trick — see the GTK4 stdlib
/// re-link) only covers a one-step cycle, and this graph is LTO-partitioned
/// across hundreds of codegen units on both sides. Symbol precedence is
/// unchanged: members are still pulled left to right, so the
/// wrappers-before-stdlib and localized-runtime-last first-definition-wins
/// ordering keeps working.
///
/// ELF only. Mach-O's `ld64` already resolves archives to a fixed point (and
/// rejects the flag); `lld-link` / MSVC `link.exe` have no group concept.
pub(super) struct ElfArchiveGroup {
    opened: bool,
}

impl ElfArchiveGroup {
    /// Emit `-Wl,--start-group` when this is an ELF link that will actually
    /// receive archives. `has_archives` keeps an empty group off the command
    /// line for the link shapes that add none.
    pub(super) fn open(cmd: &mut Command, is_elf: bool, has_archives: bool) -> Self {
        let opened = is_elf && has_archives;
        if opened {
            cmd.arg("-Wl,--start-group");
        }
        Self { opened }
    }

    /// Close a group opened by [`ElfArchiveGroup::open`]. Takes `self` by
    /// value so the marker cannot be emitted twice.
    pub(super) fn close(self, cmd: &mut Command) {
        if self.opened {
            cmd.arg("-Wl,--end-group");
        }
    }
}

#[cfg(test)]
mod elf_archive_group_tests {
    use super::ElfArchiveGroup;
    use std::process::Command;

    fn args(is_elf: bool, archives: &[&str]) -> Vec<String> {
        let mut cmd = Command::new("cc");
        let group = ElfArchiveGroup::open(&mut cmd, is_elf, !archives.is_empty());
        for archive in archives {
            cmd.arg(archive);
        }
        group.close(&mut cmd);
        cmd.get_args()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect()
    }

    /// #8930 — an ELF link brackets the archive block so `ld` re-scans it to a
    /// fixed point instead of dying on a stdlib symbol it already walked past.
    #[test]
    fn elf_link_brackets_the_archive_block() {
        assert_eq!(
            args(true, &["wrapper.a", "libperry_stdlib.a", "wrapper.a"]),
            vec![
                "-Wl,--start-group",
                "wrapper.a",
                "libperry_stdlib.a",
                "wrapper.a",
                "-Wl,--end-group",
            ]
        );
    }

    /// Mach-O's `ld64` rejects the flag and needs no group; `lld-link` / MSVC
    /// have no group concept. Those command lines must come out unchanged.
    #[test]
    fn non_elf_link_is_untouched() {
        assert_eq!(
            args(false, &["libperry_stdlib.a"]),
            vec!["libperry_stdlib.a"]
        );
    }

    /// A link shape that contributes no archive must not emit an empty group.
    #[test]
    fn empty_archive_block_emits_no_group() {
        assert!(args(true, &[]).is_empty());
    }
}

#[cfg(test)]
mod link_input_env_tests {
    use super::split_link_env;

    /// The pad and extra-argument inputs share one reader: whitespace-separated, empty when unset.
    /// (A name no perry code reads, so parallel tests cannot see it.)
    #[test]
    fn link_inputs_split_on_whitespace_and_default_to_empty() {
        const NAME: &str = "PERRY_TEST_LINK_INPUT_SPLIT_ONLY";
        unsafe { std::env::remove_var(NAME) };
        assert!(split_link_env(NAME).is_empty());
        unsafe { std::env::set_var(NAME, "  a.o\t-Wl,-x  b.o\n") };
        assert_eq!(split_link_env(NAME), ["a.o", "-Wl,-x", "b.o"]);
        unsafe { std::env::remove_var(NAME) };
    }
}

#[cfg(test)]
mod optional_framework_dir_tests;

#[cfg(test)]
mod response_file_tests {
    use super::{
        INLINE_LINK_ARG_BYTES_MAX, link_args_need_response_file, quote_response_arg,
        response_file_arg, response_file_bytes, response_file_contents,
    };

    #[test]
    fn link_exe_gets_its_arguments_as_marked_utf16() {
        let path = "C:\\ñ\\a.o";
        let bytes = response_file_bytes(path.into(), true);
        let units: Vec<u16> = bytes
            .as_chunks()
            .0
            .iter()
            .map(|&unit| u16::from_le_bytes(unit))
            .collect();
        assert_eq!(units[0], 0xFEFF);
        assert_eq!(String::from_utf16(&units[1..]).unwrap(), path);
        assert_eq!(response_file_bytes(path.into(), false), path.as_bytes());
    }

    #[test]
    fn large_link_argument_lists_take_a_response_file() {
        use std::ffi::OsStr;
        let small = ["-o", "out", "a.o"].map(OsStr::new);
        assert!(!link_args_need_response_file(small));
        let object = "/private/tmp/perry/very/long/object/path/module_000000.o";
        let count = INLINE_LINK_ARG_BYTES_MAX / (object.len() + 1) + 1;
        let many = vec![OsStr::new(object); count];
        assert!(link_args_need_response_file(many));
        let fits = vec![OsStr::new(object); count - 1];
        assert!(!link_args_need_response_file(fits));
    }

    #[test]
    fn plain_paths_are_unquoted_in_both_dialects() {
        assert_eq!(quote_response_arg("/tmp/a_ts.o", false), "/tmp/a_ts.o");
        assert_eq!(
            quote_response_arg(r"C:\build\d0449_ts.o", true),
            r"C:\build\d0449_ts.o"
        );
        // /OPT:REF etc. — no whitespace, untouched.
        assert_eq!(quote_response_arg("/OPT:REF", true), "/OPT:REF");
    }

    /// #5740 / #6333. A Windows object path has no spaces, but the GNU tokenizer in
    /// clang/gcc/ld consumes each `\` as an escape and would collapse the path to
    /// `C:Usersme...`. Every separator must come out the other side, so each one is doubled.
    #[test]
    fn gnu_escapes_backslashes_in_unquoted_windows_paths() {
        assert_eq!(
            quote_response_arg(r"C:\Users\me\AppData\Local\Temp\app_ts.o", false),
            r"C:\\Users\\me\\AppData\\Local\\Temp\\app_ts.o"
        );
        // Same for flags that embed a path (`-Wl,-rpath,C:\lib`).
        assert_eq!(
            quote_response_arg(r"-Wl,--out-implib,C:\build\app.lib", false),
            r"-Wl,--out-implib,C:\\build\\app.lib"
        );
        // MSVC keeps backslashes literal — link.exe/lld-link do not escape.
        assert_eq!(
            quote_response_arg(r"C:\Users\me\app_ts.o", true),
            r"C:\Users\me\app_ts.o"
        );
        // Unix paths have no backslash to escape: byte-identical passthrough.
        assert_eq!(
            quote_response_arg("/tmp/perry/app_ts.o", false),
            "/tmp/perry/app_ts.o"
        );
    }

    /// The `@<file>` arg rides the command line, not the response file. On a
    /// Windows host with a non-MSVC driver it is normalized to `/` separators
    /// (clang/gcc accept them, and it survives any `cmd.exe` wrapper); on POSIX
    /// a backslash is a legal filename character and must survive untouched.
    #[test]
    fn response_file_arg_normalizes_only_on_windows_host_gnu_driver() {
        assert_eq!(
            response_file_arg(r"C:\Temp\perry-link-1.rsp", false, true),
            "@C:/Temp/perry-link-1.rsp"
        );
        // MSVC driver on Windows: backslashes are the native separator.
        assert_eq!(
            response_file_arg(r"C:\Temp\perry-link-1.rsp", true, true),
            r"@C:\Temp\perry-link-1.rsp"
        );
        // POSIX host: never rewrite (a `\` here is part of the filename).
        assert_eq!(
            response_file_arg(r"/tmp/we\ird/perry-link-1.rsp", false, false),
            r"@/tmp/we\ird/perry-link-1.rsp"
        );
        assert_eq!(
            response_file_arg("/tmp/perry-link-1.rsp", false, false),
            "@/tmp/perry-link-1.rsp"
        );
    }

    #[test]
    fn msvc_quotes_spaces_keeps_backslashes_literal() {
        // Windows path with a space: quoted, backslashes NOT escaped.
        assert_eq!(
            quote_response_arg(r"C:\Program Files\x.lib", true),
            "\"C:\\Program Files\\x.lib\""
        );
    }

    #[test]
    fn gnu_quotes_and_escapes_backslashes() {
        assert_eq!(quote_response_arg("/a b/x.o", false), "\"/a b/x.o\"");
        assert_eq!(
            quote_response_arg(r"/a\b c/x.o", false),
            "\"/a\\\\b c/x.o\""
        );
    }

    #[test]
    fn embedded_quote_is_escaped() {
        assert_eq!(quote_response_arg("a\"b", true), "\"a\\\"b\"");
        assert_eq!(quote_response_arg("a\"b", false), "\"a\\\"b\"");
    }

    /// #5740 — the Android link and the JNI-stub compile must both drive the
    /// NDK's `clang` driver, never the per-target wrapper: on Windows that
    /// wrapper is a `.cmd` batch file, which Rust can only spawn through
    /// `cmd.exe`. (The `--target` the wrapper would have added is passed
    /// explicitly by both call sites.)
    #[test]
    fn ndk_clang_path_bypasses_the_per_target_wrapper() {
        let p = super::ndk_clang_path("/ndk");
        assert!(!p.contains("aarch64-linux-android29-clang"), "{p}");
        assert!(!p.ends_with(".cmd"), "{p}");
        assert!(p.starts_with("/ndk/toolchains/llvm/prebuilt/"), "{p}");
        #[cfg(target_os = "macos")]
        assert_eq!(p, "/ndk/toolchains/llvm/prebuilt/darwin-x86_64/bin/clang");
        #[cfg(target_os = "windows")]
        assert_eq!(
            p,
            "/ndk/toolchains/llvm/prebuilt/windows-x86_64/bin/clang.exe"
        );
        #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
        assert_eq!(p, "/ndk/toolchains/llvm/prebuilt/linux-x86_64/bin/clang");
    }

    #[test]
    fn contents_is_one_arg_per_line() {
        let args = vec![
            "/tmp/main.o".to_string(),
            "/tmp/mod 1.o".to_string(),
            "-lperry".to_string(),
        ];
        assert_eq!(
            response_file_contents(&args, false),
            "/tmp/main.o\n\"/tmp/mod 1.o\"\n-lperry\n"
        );
    }
}
