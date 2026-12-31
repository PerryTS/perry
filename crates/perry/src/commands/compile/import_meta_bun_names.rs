//! Which programs have Bun's `import.meta.dir`, `file` and `path`.

use super::CompilationContext;
use super::collect_modules::feature_detect::module_uses_bun;

/// Give the program the names if one of its modules imports from Bun. Returns whether
/// a module was lowered without them, so that the program must be lowered
/// again. The modules are only searched when one of them could have read a
/// name.
pub(super) fn settle(ctx: &mut CompilationContext) -> bool {
    if ctx.import_meta_bun_names
        || !ctx.import_meta_bun_names_missed
        || !ctx.native_modules.values().any(module_uses_bun)
    {
        return false;
    }
    ctx.import_meta_bun_names = true;
    true
}
