//! The compile's one activation pass over the final module graph (#2309):
//! tree-shaking, then the modules only unreachable `import()` sites load.

use super::*;

pub(super) fn run(
    args: &CompileArgs,
    ctx: &mut CompilationContext,
) -> Result<(Option<perry_wpfacts::Activation>, Vec<PathBuf>)> {
    let entry_canonical = ctx.entry_canonical.clone().unwrap_or_else(|| {
        args.input
            .canonicalize()
            .unwrap_or_else(|_| args.input.clone())
    });
    reachability::tree_shake(ctx, &entry_canonical)?;
    // DCE layer 2: modules only unreachable `import()` sites load.
    let mut roots = vec![entry_canonical.clone()];
    roots.extend(
        super::super::program_facts::module_roots(&ctx)
            .into_iter()
            .map(PathBuf::from),
    );
    if let Some(ext_dir) = &args.bundle_extensions {
        for (entry_path, _) in super::super::resolve::discover_extension_entries(ext_dir)? {
            roots.push(entry_path.canonicalize().unwrap_or(entry_path));
        }
    }
    let activation = super::super::dynamic_reach::prune(ctx, &roots, args.target.as_deref())?;
    Ok((activation, roots))
}
