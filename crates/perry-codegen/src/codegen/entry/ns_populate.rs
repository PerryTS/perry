//! `<prefix>__ns_populate`: a module's namespace object without its body.
//!
//! A module namespace exists from linking, and reading it evaluates nothing
//! (ECMA-262 GetModuleNamespace): its entries are live getters that read each
//! binding, and its temporal dead zone, when read. So a static namespace read
//! calls this instead of `<prefix>__init`, and an import cycle that reads the
//! namespace before the module's body ran gets the namespace, not the body.
//! The init tail calls it too, and the guard makes the second call a no-op.
//!
//! The target of an `import()` builds its namespace before its dependencies and
//! its body evaluate (`before_evaluation`): the call may run in either, where
//! `<prefix>__init` returns at once and the namespace is read next.

use super::*;

/// Whether `<prefix>__ns_populate` builds the namespace itself. Only an
/// eager module's: a deferred or on-demand one (a conditional `require`, an
/// `import()`) is evaluated by the first read of its namespace. A namespace
/// that adopts CommonJS exports needs the body, and a top-level-await program
/// evaluates through the async record. The others keep the populator in the
/// body and their `__ns_populate` runs `<prefix>__init`.
pub(super) fn standalone(hir: &HirModule, cross_module: &CrossModuleCtx) -> bool {
    hir.init_kind == perry_hir::ModuleInitKind::Eager
        && !cross_module.program_has_tla
        && !cross_module.namespace_adopts_cjs_exports
        && (!cross_module.namespace_entries.is_empty() || cross_module.is_dynamic_import_target)
}

/// Whether the namespace is built ahead of the module's evaluation. A
/// top-level-await program settles `import()` through the async record, after
/// the evaluation.
pub(super) fn before_evaluation(cross_module: &CrossModuleCtx) -> bool {
    built_ahead(
        cross_module.is_import_call_target,
        cross_module.program_has_tla,
        cross_module.namespace_adopts_cjs_exports,
    )
}

fn built_ahead(import_call_target: bool, program_has_tla: bool, adopts_cjs_exports: bool) -> bool {
    import_call_target && !program_has_tla && !adopts_cjs_exports
}

/// Makes the classes of a namespace built ahead of the evaluation live
/// entries. A class function takes its parent when it is made, and here the
/// `extends` clause has not run and a native parent is not installed, so
/// making it for the namespace would leave the class without its parent.
pub(crate) fn defer_classes(opts: &mut crate::CompileOptions) {
    if !built_ahead(
        opts.is_import_call_target,
        opts.program_has_tla,
        opts.namespace_adopts_cjs_exports,
    ) {
        return;
    }
    for entry in &mut opts.namespace_entries {
        if let crate::NamespaceEntryKind::LocalClass { class_id } = entry.kind {
            entry.kind = crate::NamespaceEntryKind::LiveClass { class_id };
        }
    }
}

/// The function that builds the namespace once, when the module has one. A
/// module evaluated on demand keeps `__ns_populate` for the read that
/// evaluates it and builds in a function of its own.
pub(super) fn builder(
    hir: &HirModule,
    cross_module: &CrossModuleCtx,
    prefix: &str,
) -> Option<String> {
    if standalone(hir, cross_module) {
        Some(format!("{prefix}__ns_populate"))
    } else if before_evaluation(cross_module) {
        Some(format!("{prefix}__ns_build"))
    } else {
        None
    }
}

fn guard_global(prefix: &str) -> String {
    format!("__perry_ns_built_{prefix}")
}

/// The once-flag of a `builder`, per agent as the namespace is.
pub(super) fn declare_guard(llmod: &mut LlModule, prefix: &str) {
    let guard = guard_global(prefix);
    if llmod.slots_per_agent() {
        llmod.add_internal_thread_local_global(&guard, I8, "0");
    } else {
        llmod.add_internal_global(&guard, I8, "0");
    }
}

/// Defines `<prefix>__ns_populate`, and the `builder` when it is another
/// function, beside the init body `ctx` lowers.
pub(super) fn define(
    ctx: &mut FnCtx<'_>,
    hir: &HirModule,
    cross_module: &CrossModuleCtx,
    key_globals: &[(String, usize)],
    prefix: &str,
    permanent_image: bool,
) {
    if !standalone(hir, cross_module) {
        let mut f = ctx.func.sibling(format!("{prefix}__ns_populate"), VOID);
        let b = f.create_block("entry");
        b.call_void(&format!("{prefix}__init"), &[]);
        b.ret_void();
        ctx.pending_helpers.push(f);
    }
    let Some(name) = builder(hir, cross_module, prefix) else {
        return;
    };
    let mut f = ctx.func.sibling(&name, VOID);
    let guard = format!("@{}", guard_global(prefix));
    f.create_block("entry");
    f.create_block("build");
    f.create_block("done");
    let build = f.block_mut(1).unwrap().label.clone();
    let done = f.block_mut(2).unwrap().label.clone();
    let b = f.block_mut(0).unwrap();
    let built = b.load(I8, &guard);
    let built = b.icmp_ne(I8, &built, "0");
    b.cond_br(&built, &done, &build);
    f.block_mut(2).unwrap().ret_void();
    f.block_mut(1).unwrap().store(I8, "1", &guard);
    // The populator lowers through the init body's context into `f`, with a
    // temp-root pool of its own: the init body's slots live in its frame.
    let init_roots = std::mem::take(&mut ctx.temp_roots);
    std::mem::swap(ctx.func, &mut f);
    let resume = std::mem::replace(&mut ctx.current_block, 1);
    emit_namespace_populator(
        ctx,
        &cross_module.namespace_entries,
        key_globals,
        prefix,
        permanent_image,
        false,
    );
    if !ctx.block().is_terminated() {
        ctx.block().ret_void();
    }
    ctx.current_block = resume;
    ctx.temp_roots = init_roots;
    std::mem::swap(ctx.func, &mut f);
    ctx.pending_helpers.push(f);
}
