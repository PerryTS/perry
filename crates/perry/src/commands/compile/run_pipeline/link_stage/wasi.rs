//! Standalone WASI links against the wasm32 runtime.

use super::super::*;
use super::{LinkObjects, TailContext};

pub(super) fn link(
    cx: &TailContext<'_>,
    flavour: super::super::super::wasi_flavour::Flavour,
    web_runtime: bool,
    web_loop: bool,
    objects: LinkObjects,
    seed_path: Option<PathBuf>,
) -> Result<CompileResult> {
    let TailContext {
        args,
        compiled_features,
        ctx,
        format,
        object_output_dir,
        verbose,
        ..
    } = *cx;
    let LinkObjects {
        cleanup_paths: mut obj_cleanup_paths,
        paths: mut obj_paths,
        ..
    } = objects;

    use super::super::super::wasi_flavour::Flavour;
    if args.output_type == "dylib" {
        return Err(anyhow!(
            "WASI library components use --output-type staticlib and a canonical WIT adapter"
        ));
    }
    if args.output_type == "staticlib" && flavour == Flavour::P1 {
        return Err(anyhow!(
            "--target wasi --wasi-preview 1 does not support --output-type staticlib: library components are P2 only (use --target wasi)"
        ));
    }
    let is_staticlib = args.output_type == "staticlib";
    let stem = args
        .input
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("output");
    let stem = super::super::super::super::sanitize::sanitize_for_linker_argv(stem);
    let exe_path = args.output.clone().unwrap_or_else(|| {
        output_path::default_output_path(false, is_staticlib, Some(flavour.target()), &stem)
    });
    // `--no-link`: the objects, already written where `-o` points
    // (#7167), are the product. Linking would read that object and
    // overwrite it with the component.
    if !args.no_link {
        let runtime_lib = find_runtime_library(Some(flavour.target()))?;
        ensure_runtime_library_compatible(&runtime_lib)?;
        let installer = super::super::super::link::wasi::feature_installer(
            flavour,
            ctx,
            compiled_features,
            &obj_paths,
            web_loop,
            object_output_dir,
            verbose,
        )?;
        obj_cleanup_paths.push(installer.clone());
        obj_paths.push(installer);
        for input in super::super::super::link::wasi::addon_link_inputs(
            flavour,
            ctx,
            object_output_dir,
            verbose,
        )? {
            if input.starts_with(object_output_dir) {
                obj_cleanup_paths.push(input.clone());
            }
            obj_paths.push(input);
        }
        if let Some(seed_path) = seed_path {
            obj_cleanup_paths.push(seed_path.clone());
            obj_paths.push(seed_path);
        }
        if is_staticlib {
            super::super::super::link::wasi::archive_library(
                &obj_paths,
                &runtime_lib,
                &exe_path,
                verbose,
            )?;
        } else {
            super::super::super::link::wasi::link_wasi(
                flavour,
                super::super::super::link::wasi::WebRuntime {
                    host: web_runtime,
                    event_loop: web_loop,
                    dom: web_loop && ctx.needs_ui,
                    ffi: ctx.web_ffi,
                },
                &obj_paths,
                &runtime_lib,
                &exe_path,
                verbose,
            )?;
        }
        if let OutputFormat::Text = format {
            println!(
                "Wrote WASI {}: {}",
                match (is_staticlib, flavour) {
                    (true, _) => "static archive",
                    (false, Flavour::P2) => "component",
                    (false, Flavour::P1) => "module",
                },
                exe_path.display()
            );
        }
    }
    Ok(CompileResult {
        output_path: exe_path,
        target: flavour.target().to_string(),
        bundle_id: None,
        codegen_cache_stats: None,
    })
}
