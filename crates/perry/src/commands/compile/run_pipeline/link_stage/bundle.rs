//! What follows a successful link: the iOS, visionOS, watchOS, tvOS and macOS
//! app bundles, or the resource copy and success report for a bare executable.

use super::super::*;
use super::TailContext;

/// The link that a bundle follows.
pub(super) struct BundleLink<'a> {
    pub(super) cache_status: &'a super::super::super::link::LinkCacheStatus,
    pub(super) macos_layout: &'a Option<super::super::super::bundle_macos::MacosBundleLayout>,
    pub(super) object_bytes_materialized: usize,
    pub(super) object_cache_paths_reused: usize,
    pub(super) object_cache_paths_stored: usize,
    pub(super) object_temp_writes: usize,
}

pub(super) fn finish(
    cx: &TailContext<'_>,
    build_cache_stats: &BuildCacheStats,
    link: BundleLink<'_>,
    exe_path: &PathBuf,
    i18n: BundleI18n<'_>,
    stem: &str,
) -> Result<(Option<String>, Option<PathBuf>)> {
    let TailContext {
        args,
        ctx,
        format,
        object_cache,
        target,
        ..
    } = *cx;
    let BundleLink {
        cache_status: link_cache_status,
        macos_layout: macos_bundle_layout,
        object_bytes_materialized,
        object_cache_paths_reused,
        object_cache_paths_stored,
        object_temp_writes,
    } = link;
    let LinkPlatform {
        is_harmonyos,
        is_ios,
        is_tvos,
        is_visionos,
        is_watchos,
        ..
    } = LinkPlatform::of(target.as_deref());

    // Track Apple bundle info for CompileResult
    let mut result_bundle_id: Option<String> = None;
    let mut result_app_dir: Option<PathBuf> = None;

    // A link that PERRY_EXTRA_LINK_ARGS makes a shared library (the agent framework's
    // image) is embedded by a host app; it is left as the linked file, with no bundle.
    let library = super::super::super::link::extra_link_args_link_a_library();
    let (is_ios, is_visionos, is_watchos, is_tvos) = (
        is_ios && !library,
        is_visionos && !library,
        is_watchos && !library,
        is_tvos && !library,
    );
    let macos_bundle_layout = if library { &None } else { macos_bundle_layout };

    let bundle = AppBundle {
        exe_path,
        stem,
        target: target.as_deref(),
        input: &args.input,
        app_bundle_id: args.app_bundle_id.as_deref(),
        ctx,
        i18n,
        format,
    };

    // For iOS targets, create a .app bundle
    if is_ios {
        let (app_dir, bundle_id) = build_ios_app_bundle(&bundle)?;
        result_bundle_id = Some(bundle_id);
        result_app_dir = Some(app_dir);
    } else if is_visionos {
        let (app_dir, bundle_id) = bundle_for_visionos(&bundle)?;
        result_bundle_id = Some(bundle_id);
        result_app_dir = Some(app_dir);
    } else if is_watchos {
        let (app_dir, bundle_id) = bundle_for_watchos(&bundle)?;
        result_bundle_id = Some(bundle_id);
        result_app_dir = Some(app_dir);
    } else if is_tvos {
        let (app_dir, bundle_id) =
            bundle_for_tvos(exe_path, stem, target.as_deref(), &args.input, ctx, format)?;
        result_bundle_id = Some(bundle_id);
        result_app_dir = Some(app_dir);
    } else if let Some(layout) = macos_bundle_layout.as_ref() {
        if *exe_path != layout.executable {
            post_link::emit_sandbox_sidecar(ctx, exe_path, format);
        }
        let (app_dir, bundle_id) = bundle_macos::bundle_for_macos(layout, &bundle)?;
        result_bundle_id = Some(bundle_id);
        result_app_dir = Some(app_dir);
    } else {
        // For Windows/Linux (non-bundle targets), copy asset directories next to the exe
        // so that perry_ui::assets can find them relative to the executable.
        if let Some(output_dir) = exe_path.parent() {
            resources::copy_standalone_resource_dirs(&args.input, output_dir);
            if !is_harmonyos {
                resources::stage_native_library_artifacts(ctx, output_dir, format)?;
            }
        }

        match format {
            OutputFormat::Text => println!("Wrote executable: {}", exe_path.display()),
            OutputFormat::Json => {
                let codegen_cache = summarize_codegen_cache_stats(object_cache).map(
                    |(hits, misses, stores, store_errors)| {
                        serde_json::json!({
                            "hits": hits,
                            "misses": misses,
                            "stores": stores,
                            "store_errors": store_errors,
                            "path_reuses": object_cache.path_reuses(),
                            "hit_bytes_materialized": object_cache.bytes_materialized(),
                            "object_temp_writes": object_temp_writes,
                            "object_bytes_materialized": object_bytes_materialized,
                            "object_cache_paths_reused": object_cache_paths_reused,
                            "object_cache_paths_stored": object_cache_paths_stored,
                        })
                    },
                );
                let link_cache_stats = link_cache_status.stats();
                let result = serde_json::json!({
                    "success": true,
                    "output": exe_path.to_string_lossy(),
                    "native_modules": ctx.native_modules.len(),
                    "js_modules": ctx.js_modules.len(),
                    "build_cache": {
                        "hit": false,
                        "miss_reason": build_cache_stats.reason,
                    },
                    "codegen_cache": codegen_cache,
                    "link_cache": {
                        "linked": link_cache_stats.linked,
                        "skipped": link_cache_stats.skipped,
                        "object_fingerprints_used": link_cache_stats.object_fingerprints_used,
                        "object_files_hashed": link_cache_stats.object_files_hashed,
                        "external_inputs_hashed": link_cache_stats.external_inputs_hashed,
                    },
                });
                println!("{}", serde_json::to_string(&result)?);
            }
        }

        post_link::emit_sandbox_sidecar(ctx, exe_path, format);
    }
    Ok((result_bundle_id, result_app_dir))
}
