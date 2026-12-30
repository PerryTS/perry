//! Whole-program facts applied to the lowered HIR before any transform,
//! codegen or facts pass.

use super::CompilationContext;

pub(super) fn settle(ctx: &mut CompilationContext) -> anyhow::Result<()> {
    // CommonJS closed world (`cjs_link`): one bit for the program, applied to
    // the wrapper's escape forms.
    ctx.cjs_closed = super::cjs_link::program_is_closed(&ctx.native_modules);
    // R-CJS-FLAT: the wrap emitted the modules flat for a program the first
    // walk found closed. The second walk lowers the same sources, so the bit
    // cannot clear; if it did, a flat module would have no factory to rerun.
    if ctx.cjs_wrap_closed && !ctx.cjs_closed {
        anyhow::bail!(
            "internal compiler error: CommonJS modules were emitted flat for a closed program, but the program lowered from them is not closed"
        );
    }
    let closed = ctx.cjs_closed;
    let resolved = ctx.module_pool.edit(&mut ctx.native_modules, |_, module| {
        super::cjs_link::resolve_open_sites(module, closed)
    });
    resolved.into_iter().collect::<anyhow::Result<()>>()?;
    // reflect-metadata patches the realm's Reflect, which any module can read
    // while it loads, so every module starts with the install.
    ctx.reflect_metadata_installed = ctx
        .native_modules
        .values()
        .any(perry_hir::installs_reflect_metadata);
    if ctx.reflect_metadata_installed {
        ctx.native_modules
            .values_mut()
            .for_each(perry_hir::prepend_reflect_metadata_install);
    }
    Ok(())
}
