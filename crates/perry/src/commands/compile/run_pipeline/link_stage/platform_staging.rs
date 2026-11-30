//! HarmonyOS and Android output staging: the ArkTS shim, the `.hap` and the
//! companion shared libraries next to the binary.

use super::super::*;

#[allow(clippy::too_many_arguments)]
pub(super) fn stage(
    args: &CompileArgs,
    ctx: &CompilationContext,
    exe_path: &PathBuf,
    format: OutputFormat,
    is_android: bool,
    is_harmonyos: bool,
    project_root: &PathBuf,
    target: &Option<String>,
) -> Result<()> {
    // HarmonyOS: emit the ArkTS EntryAbility + Index page next to the .so,
    // then bundle everything into a .hap. The ArkTS shim's import name is
    // templated off the actual .so filename so it matches at dlopen time.
    if is_harmonyos {
        if let Some(output_dir) = exe_path.parent() {
            let so_filename = exe_path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("libperry_app.so");
            let stem = exe_path
                .file_stem()
                .and_then(|n| n.to_str())
                .unwrap_or("app")
                .trim_start_matches("lib");
            // Phase 2 v1 caveat: the destructive Index.ets harvest now happens
            // BEFORE codegen (see the harmonyos branch right after the i18n
            // transform pass). By the time we reach the post-link block here,
            // ctx.harmonyos_index_ets has the harvested ArkUI (if any). We just
            // pass it through to the EntryAbility/Index.ets writer.
            let index_ets = ctx.harmonyos_index_ets.as_deref();
            resources::stage_native_library_artifacts(&ctx, output_dir, format)?;
            let native_resources_dir = output_dir.join("NativeLibraries");
            match emit_harmonyos_arkts_stubs(output_dir, so_filename, index_ets) {
                Err(e) => eprintln!("Warning: failed to emit ArkTS shim: {}", e),
                Ok(()) => {
                    if matches!(format, OutputFormat::Text) {
                        println!("Wrote ArkTS shim: {}/ets/", output_dir.display());
                    }
                    let sdk = find_harmonyos_sdk();
                    // Locate the user's `assets/` folder so harmonyos_hap can
                    // copy it into the HAP's `resources/rawfile/`. Walk up
                    // from the entry file's directory looking for `assets/`
                    // — handles the common shape `<root>/src/app.ts` +
                    // `<root>/assets/icon.png` and the simpler in-root case.
                    let assets_dir = {
                        let mut probe = project_root.clone();
                        let mut found: Option<PathBuf> = None;
                        for _ in 0..4 {
                            let candidate = probe.join("assets");
                            if candidate.is_dir() {
                                found = Some(candidate);
                                break;
                            }
                            if !probe.pop() {
                                break;
                            }
                        }
                        found
                    };
                    let hap_args = crate::commands::harmonyos_hap::HapBuildArgs {
                        so_path: &exe_path,
                        ets_dir: &output_dir.join("ets"),
                        stem,
                        sdk_native: sdk.as_deref(),
                        quiet: !matches!(format, OutputFormat::Text),
                        // Phase 2 v7: forward CLI signing flags through to
                        // sign_hap. Each is None when the user didn't pass
                        // the flag; sign_hap then falls through to env var
                        // → saved config → bail.
                        p12_keystore: args.p12_keystore.as_deref(),
                        p12_password: args.p12_password.as_deref(),
                        cert_chain: args.harmonyos_cert.as_deref(),
                        profile: args.harmonyos_profile.as_deref(),
                        key_alias: args.harmonyos_key_alias.as_deref(),
                        assets_dir: assets_dir.as_deref(),
                        native_resources_dir: Some(native_resources_dir.as_path()),
                    };
                    match crate::commands::harmonyos_hap::build_hap(&hap_args) {
                        Ok(res) => {
                            if matches!(format, OutputFormat::Text) {
                                println!(
                                    "Wrote HAP: {} ({}, ets: {})",
                                    res.hap_path.display(),
                                    if res.signed { "signed" } else { "unsigned" },
                                    if res.abc_compiled {
                                        "bytecode"
                                    } else {
                                        "source"
                                    },
                                );
                            }
                        }
                        Err(e) => eprintln!("Warning: HAP assembly failed: {}", e),
                    }
                }
            }
        }
    }

    // For Android and HarmonyOS, copy companion shared libraries (.so) next to
    // the output binary so the downstream bundler (APK/AAB for Android, HAP for
    // HarmonyOS in PR B.3) can pick them up from the staging dir.
    if is_android || is_harmonyos {
        if let Some(output_dir) = exe_path.parent() {
            for native_lib in &ctx.native_libraries {
                if let Some(ref target_config) = native_lib.target_config {
                    let lib_name = &target_config.lib_name;
                    if lib_name.ends_with(".so") {
                        // Refs #564: use the shared probe helper so we also
                        // catch `target/<host-triple>/release/` when cargo
                        // is configured with a pinned default target.
                        let crate_target_dir = target_config.crate_path.join("target");
                        let candidate = library_search::locate_native_lib_artifact(
                            &crate_target_dir,
                            target.as_deref(),
                            lib_name,
                        );
                        if let Some(candidate) = candidate {
                            let dest = output_dir.join(lib_name);
                            if let Err(e) = fs::copy(&candidate, &dest) {
                                eprintln!(
                                    "Warning: failed to copy companion library {}: {}",
                                    lib_name, e
                                );
                            } else {
                                match format {
                                    OutputFormat::Text => {
                                        println!("Copied companion library: {}", lib_name)
                                    }
                                    OutputFormat::Json => {}
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    Ok(())
}
