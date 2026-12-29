//! The native link set: optimized runtime/stdlib archives, the component host
//! library and the runtime call-effect table codegen keys on.

use super::*;

/// The native link set module codegen keys on: the prebuilt archives and the
/// runtime call-effect table.
pub(super) struct LinkSet {
    pub(super) optimized_libs: Option<OptimizedLibs>,
    pub(super) component_host_lib: Option<PathBuf>,
    pub(super) gc_effects: std::sync::Arc<perry_codegen::GcEffects>,
}

pub(super) fn resolve(
    args: &CompileArgs,
    compiled_features: &Vec<String>,
    ctx: &CompilationContext,
    format: OutputFormat,
    native_link_set_skipped: bool,
    target: &Option<String>,
    verbose: u8,
) -> Result<LinkSet> {
    // Link the prebuilt runtime/stdlib/wrapper archives; the installer
    // generated after codegen installs exactly the optional features this
    // program needs, and the linker drops the rest. `--no-auto-optimize` and
    // `--minimal-stdlib` change nothing here: they only turn off the tiny program.
    let _ = args.no_auto_optimize;
    let mut optimized_libs: Option<OptimizedLibs> = if native_link_set_skipped {
        None
    } else {
        Some(build_optimized_libs(
            &ctx,
            target.as_deref(),
            &compiled_features,
            format,
            verbose,
        ))
    };
    let component_host_lib = super::super::component_host::library(&ctx, target.as_deref())?;
    if let (Some(libs), Some(component)) = (&mut optimized_libs, &component_host_lib) {
        // Reuse the optional-archive path: symbol scanning, deduplication,
        // link grouping and cache fingerprints must all see this archive.
        libs.well_known_libs.push(component.clone());
    }
    // The runtime call-effect table, one per compilation (GC effects design
    // §4.3, slice 6): read from the sidecar of the archives the link set just
    // resolved, before codegen. Every module is lowered under it and its digest
    // is in each module's object-cache key. `--no-link` resolves the same set.
    let gc_effects = {
        use super::super::gc_effects_sidecar::{
            EffectsLinkSet, compilation_gc_effects, stdlib_on_link_line,
        };
        let link_set = if native_link_set_skipped {
            EffectsLinkSet::Undescribed("no native link set (WASI)")
        } else if ctx.needs_geisterhand {
            // Geisterhand builds its runtime with cargo after codegen.
            EffectsLinkSet::Undescribed("Geisterhand builds its runtime after codegen")
        } else if super::super::link::ui_lib_provides_runtime(ctx.needs_ui, target.as_deref()) {
            // The UI library's bundled runtime copy links, not the archive
            // a sidecar describes (a UI-lib sidecar is #12744).
            EffectsLinkSet::Undescribed("the UI library bundles the runtime that links")
        } else {
            EffectsLinkSet::Prebuilt {
                with_stdlib: stdlib_on_link_line(ctx.needs_stdlib, ctx.needs_ui, target.as_deref()),
            }
        };
        compilation_gc_effects(
            link_set,
            target.as_deref(),
            find_perry_workspace_root().is_some(),
            verbose,
        )?
    };
    Ok(LinkSet {
        optimized_libs,
        component_host_lib,
        gc_effects,
    })
}
