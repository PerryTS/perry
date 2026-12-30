//! Embedded static assets: resolving `--embed` and graph-discovered assets, and
//! the registration object linked beside the program objects.

use super::super::*;
use super::{LinkObjects, TailContext};

pub(super) fn link_object(
    cx: &TailContext<'_>,
    bunfs_text_modules: &HashSet<String>,
    embedded_assets: &[(String, PathBuf)],
    objects: &mut LinkObjects,
) -> Result<()> {
    let TailContext {
        args,
        ctx,
        format,
        object_output_dir,
        target,
        ..
    } = *cx;
    let LinkObjects {
        cleanup_paths: obj_cleanup_paths,
        fingerprints: obj_fingerprints,
        paths: obj_paths,
    } = objects;

    if !embedded_assets.is_empty() || args.sea || args.output_type == "staticlib" {
        if let Some(obj) = embed::generate_embedded_asset_object(
            embedded_assets,
            object_output_dir,
            bunfs_text_modules,
            ctx.bun_platform,
            args.sea,
            target.as_deref(),
        )? {
            obj_cleanup_paths.push(obj.clone());
            obj_paths.push(obj);
            obj_fingerprints.push(None);
        }
        let total: u64 = embedded_assets
            .iter()
            .filter_map(|(_, p)| fs::metadata(p).ok().map(|m| m.len()))
            .sum();
        if !embedded_assets.is_empty()
            && let OutputFormat::Text = format
        {
            println!(
                "Embedding {} asset(s) ({} bytes) into the executable",
                embedded_assets.len(),
                total
            );
        }
    }

    // SNAP census compiles: the TLS anchors around the program objects (begin
    // first, end after every other compiled object, before the pads and the
    Ok(())
}

pub(super) fn resolve(
    args: &CompileArgs,
    ctx: &CompilationContext,
) -> Result<Vec<(String, PathBuf)>> {
    // compile-only workflows too.
    let mut embedded_assets = embed::resolve_embedded_assets(&args.embed, &ctx.cache_root)?;
    for (name, path) in &ctx.embedded_assets {
        if !embedded_assets
            .iter()
            .any(|(existing_name, _)| existing_name == name)
        {
            embedded_assets.push((name.clone(), path.clone()));
        }
    }
    embedded_assets.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(embedded_assets)
}
