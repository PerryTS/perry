//! Stubs for symbols no linked object or archive defines (unresolved imports).

use super::super::*;

#[allow(clippy::too_many_arguments)]
pub(super) fn generate(
    ctx: &CompilationContext,
    format: OutputFormat,
    obj_cleanup_paths: &mut Vec<PathBuf>,
    obj_fingerprints: &mut Vec<Option<String>>,
    obj_paths: &mut Vec<PathBuf>,
    object_output_dir: &PathBuf,
    optimized_libs: &OptimizedLibs,
    stdlib_lib_resolved: &Option<PathBuf>,
    target: &Option<String>,
    wasm_host_lib_resolved: &Option<PathBuf>,
) -> Result<()> {
    {
        use std::collections::{BTreeSet, HashSet};
        let mut undefined_syms: HashSet<String> = HashSet::new();
        let mut defined_syms: HashSet<String> = HashSet::new();
        let mut emitted_ext_syms: BTreeSet<String> = BTreeSet::new();
        // The symbol-stub scan and the final link see the same artifact.
        let runtime_lib_path = find_runtime_library(target.as_deref()).ok();
        let stdlib_lib_path = stdlib_lib_resolved.clone();
        // Check if stdlib will be linked - if so, it provides perry_runtime symbols (no stubs needed)
        let target_is_windows = is_windows_target(target.as_deref());
        let will_link_stdlib = (ctx.needs_stdlib || target_is_windows) && stdlib_lib_path.is_some();
        // Issue #76 — when the wasm host is
        // being linked, scan its archive so the `perry_wasm_host_*` symbols
        // are recognised as defined and we don't synthesise empty stubs that
        // would shadow the real implementations.
        let wasm_host_lib_path = wasm_host_lib_resolved.clone();
        let mut all_scan_paths: Vec<PathBuf> = obj_paths.clone();
        if let Some(ref p) = runtime_lib_path {
            all_scan_paths.push(p.clone());
        }
        if ctx.needs_stdlib {
            if let Some(ref p) = stdlib_lib_path {
                all_scan_paths.push(p.clone());
            }
        }
        if let Some(ref p) = wasm_host_lib_path {
            all_scan_paths.push(p.clone());
        }
        // Wrapper archives can contain more than one provider's symbols
        // through static dependencies. Count their definitions before
        // reporting a missing wrapper for an emitted FFI call.
        let ext_scan_start = all_scan_paths.len();
        all_scan_paths.extend(optimized_libs.well_known_libs.iter().cloned());
        let ext_scan_end = all_scan_paths.len();
        // Scan UI library for defined symbols so we don't generate stubs for
        // functions that exist in the platform UI library (e.g. screen detection FFI)
        if ctx.needs_ui {
            if let Some(ui_lib) = find_ui_library(target.as_deref()) {
                all_scan_paths.push(ui_lib);
            }
        }
        // Mark native library FFI functions as defined so we don't generate stubs
        // that would shadow the real implementations in the native library .a/.so
        for native_lib in &ctx.native_libraries {
            for func in &native_lib.functions {
                defined_syms.insert(func.name.clone());
            }
        }
        // Platform detection for nm tool and symbol prefix
        let _is_ios = matches!(target.as_deref(), Some("ios-simulator") | Some("ios"));
        let is_android = is_android_target(target.as_deref());
        let is_harmonyos = matches!(
            target.as_deref(),
            Some("harmonyos") | Some("harmonyos-simulator")
        );
        let is_linux = matches!(target.as_deref(), Some(t) if t.starts_with("linux"))
            || (!cfg!(target_os = "macos") && !cfg!(target_os = "windows") && target.is_none());
        let is_windows = is_windows_target(target.as_deref());
        // Symbol prefix depends on object format:
        // Mach-O targets (macOS, iOS, watchOS, tvOS): nm shows `_` prefix
        // COFF (Windows targets): no prefix
        // ELF (Linux/Android/HarmonyOS targets): no prefix
        // Use TARGET (what we're compiling to), not HOST (what we're running on)
        let is_macho = matches!(
            target.as_deref(),
            Some("ios")
                | Some("ios-simulator")
                | Some("ios-widget")
                | Some("ios-widget-simulator")
                | Some("visionos")
                | Some("visionos-simulator")
                | Some("macos")
                | Some("watchos")
                | Some("watchos-simulator")
                | Some("tvos")
                | Some("tvos-simulator")
        ) || (!is_windows
            && !is_linux
            && !is_android
            && !is_harmonyos
            && cfg!(target_os = "macos"));
        // Find the nm tool: use llvm-nm when cross-compiling (host nm can't read foreign object formats)
        let needs_llvm_nm = is_windows || (is_macho && !cfg!(target_os = "macos"));
        let nm_cmd = if needs_llvm_nm {
            find_llvm_tool("llvm-nm")
                .map(|p| p.to_string_lossy().to_string())
                .unwrap_or_else(|| "nm".to_string())
        } else {
            "nm".to_string()
        };
        // Scan object files in parallel for symbol resolution
        let scan_results: Vec<(HashSet<String>, HashSet<String>, HashSet<String>)> = all_scan_paths
            .par_iter()
            .enumerate()
            .map(|(index, scan_path)| {
                let mut local_undef = HashSet::new();
                let mut local_def = HashSet::new();
                let mut local_ext = HashSet::new();
                if let Ok(output) = std::process::Command::new(&nm_cmd)
                    .arg("-g")
                    .arg(scan_path)
                    .output()
                {
                    for line in String::from_utf8_lossy(&output.stdout).lines() {
                        let parts: Vec<&str> = line.split_whitespace().collect();
                        if parts.len() >= 2 {
                            let (st, sn) = if parts.len() == 3 {
                                (parts[1], parts[2])
                            } else {
                                (parts[0], parts[1])
                            };
                            let cn = if is_macho {
                                sn.strip_prefix('_').unwrap_or(sn)
                            } else {
                                sn
                            };
                            if st == "U" {
                                // Wrapper-private references do not need the
                                // app's generated missing-symbol stubs.
                                if (ext_scan_start..ext_scan_end).contains(&index) {
                                    continue;
                                }
                                if index < obj_paths.len()
                                    && perry_codegen::ext_registry::well_known_owner_for_symbol(cn)
                                        .is_some()
                                {
                                    local_ext.insert(cn.to_string());
                                }
                                if cn.starts_with("__export_") || cn.starts_with("__wrapper_") {
                                    local_undef.insert(cn.to_string());
                                } else if !will_link_stdlib
                                    && (cn == "js_call_function"
                                        || cn == "js_load_module"
                                        || cn == "js_new_from_handle"
                                        || cn == "js_new_instance"
                                        || cn == "js_create_callback"
                                        || cn == "js_runtime_init"
                                        || cn == "js_set_property"
                                        || cn == "js_get_export"
                                        || cn == "js_await_js_promise")
                                {
                                    local_undef.insert(cn.to_string());
                                } else if is_windows
                                    && (cn.starts_with("perry_ui_")
                                        || cn.starts_with("perry_system_")
                                        || cn.starts_with("perry_plugin_")
                                        || cn.starts_with("perry_get_"))
                                {
                                    local_undef.insert(cn.to_string());
                                }
                            } else if matches!(st, "T" | "t" | "D" | "d" | "S" | "s" | "B" | "b") {
                                local_def.insert(cn.to_string());
                            }
                        }
                    }
                }
                (local_undef, local_def, local_ext)
            })
            .collect();

        // Merge parallel scan results
        for (local_undef, local_def, local_ext) in scan_results {
            undefined_syms.extend(local_undef);
            defined_syms.extend(local_def);
            emitted_ext_syms.extend(local_ext);
        }
        let missing_ext = optimized_libs::missing_ext_archive_diagnostics(
            &emitted_ext_syms,
            &defined_syms,
            &optimized_libs.well_known_libs,
            target.as_deref(),
        );
        if !missing_ext.is_empty() {
            return Err(anyhow!(missing_ext.join("\n")));
        }
        let missing: Vec<String> = undefined_syms.difference(&defined_syms).cloned().collect();
        if !missing.is_empty() {
            let (mut md, mut mf, mut mi) = (Vec::new(), Vec::new(), Vec::new());
            for s in &missing {
                if s.starts_with("__export_") {
                    md.push(s.clone());
                } else if s == "js_await_any_promise" {
                    // Identity stub: takes f64, returns it as-is (pass-through for standalone builds)
                    mi.push(s.clone());
                } else {
                    mf.push(s.clone());
                }
            }
            if let OutputFormat::Text = format {
                eprintln!("  Generating stubs for {} missing symbols ({} data, {} functions, {} identity)", missing.len(), md.len(), mf.len(), mi.len());
                for s in &missing {
                    eprintln!("    - {}", s);
                }
            }
            let stub_bytes =
                perry_codegen::stubs::generate_stub_object(&md, &mf, &mi, target.as_deref())?;
            let stub_path = object_output_dir.join("_perry_stubs.o");
            fs::write(&stub_path, &stub_bytes)?;
            obj_cleanup_paths.push(stub_path.clone());
            obj_paths.push(stub_path);
            obj_fingerprints.push(None);
        }
    }
    Ok(())
}
