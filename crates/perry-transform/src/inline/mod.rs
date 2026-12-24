//! Function and Method Inlining Pass for Perry HIR
//!
//! Split from a single 5,818-line file into topical sub-modules in
//! v0.5.1019 to satisfy the file-size CI gate. mod.rs is the entry
//! point: it owns the public API (`inline_functions`, `MethodCandidate`,
//! the cross-module `gather_*` helpers re-exported below) and the
//! top-level driver loop; sub-modules hold the analysis, dispatch,
//! and rewrite phases.

mod analysis;
#[cfg(test)]
mod argument_order_tests;
mod call_inliner;
mod clamp;
mod closure_analysis;
mod cross_module;
mod discarded_result;
mod exact_receivers;
mod extern_imports;
mod factory_specialize;
mod imul;
mod loop_helper;
pub(crate) use loop_helper::Copies as LoopHelperCopies;
pub use loop_helper::{program_growth, set_frames_named, set_program_growth, ProgramGrowth};
mod numeric_loop;
mod operand_order;
mod substitute;
mod super_detect;
// Public re-exports (explicit named — globs don't propagate transitively
// through `pub(crate) use crate::inline::*` consumers).
pub use cross_module::{
    gather_cross_module_anon_classes, gather_cross_module_functions, gather_cross_module_methods,
    gather_cross_module_methods_with_extern_imports, is_cross_module_safe,
};
pub use extern_imports::ImportOrigin;
// Internal-to-crate re-exports for cross-sibling access via `use super::*;`.
pub(crate) use analysis::{
    find_max_local_id_in_module, is_inlinable, is_inlinable_method, method_lookup_is_unshadowed,
    scalar_aggregate_loop_param,
};
pub(crate) use call_inliner::{inline_calls_in_stmts, scalar_aggregate_call_len};
pub(crate) use clamp::{is_clamp3, is_clamp_u8};
pub(crate) use closure_analysis::{
    body_contains_closure_capturing, body_contains_super_call, body_references_dynamic_this,
    collect_closure_captured_local_ids, collect_declared_local_ids, collect_mutated_local_ids,
    find_max_local_id, has_simple_control_flow, is_pure_function,
    method_body_blocks_this_substitution,
};
pub(crate) use exact_receivers::{
    apply_exact_receiver_stmt_effect, apply_exact_receiver_stmt_effects,
    collect_module_prototype_facts, intersect_exact_receiver_facts,
    invalidate_exact_receivers_for_expr, kill_referenced_exact_receivers,
};
pub(crate) use factory_specialize::fresh_export_dynamic_heritage_factories;
pub(crate) use imul::{detect_math_imul_polyfill, rewrite_imul_calls_in_stmts};
pub(crate) use substitute::{
    collect_body_local_ids, substitute_locals, substitute_locals_in_stmts, substitute_this,
    substitute_this_in_stmts,
};
#[cfg(test)]
pub(crate) use super_detect::MAX_INLINE_EXPR_RECURSION_DEPTH;
pub(crate) use super_detect::{enter_inline_expr_recursion, method_contains_lexical_super};

use crate::local_occurrences::WriteCensus;
use perry_hir::source_positions::ForeignPositions;
use perry_hir::types::{FuncId, LocalId, Type};
use perry_hir::{Class, Expr, Function, Module, Stmt};
use std::collections::{HashMap, HashSet};

/// Maximum number of statements for a function to be considered for inlining
pub(crate) const MAX_INLINE_STMTS: usize = 10;

/// Information about a method that can be inlined
#[derive(Clone, Debug)]
pub struct MethodCandidate {
    pub func: Function,
    /// The index of the `this` parameter (if present)
    pub this_param_id: Option<LocalId>,
    /// True only when a direct prototype-method inline preserves normal
    /// property lookup for this method name. Instance fields, computed fields,
    /// and accessors can all shadow `obj.method` before the prototype method.
    pub method_lookup_safe: bool,
    /// Imports referenced by this method, installed only when a call site
    /// actually inlines it (#11244).
    pub required_extern_imports: Vec<(String, ImportOrigin)>,
}

/// One named import used by a cross-module function candidate.
///
/// Keeping both names matters for aliased imports: the candidate body refers
/// to `local`, while a destination module must import `imported` from the
/// resolved source module (possibly under a fresh collision-free alias).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct RequiredExternImport {
    pub local: String,
    pub imported: String,
    pub origin: ImportOrigin,
}
/// A small exported function plus the bounded same-module helper graph it
/// needs. The graph is localized into an importing module under fresh IDs,
/// which gives the ordinary inliner a valid fallback call if a particular
/// call site cannot be expanded.
#[derive(Clone, Debug)]
pub struct FunctionCandidate {
    pub source_module: String,
    pub native_function_kinds: HashMap<FuncId, u32>,
    pub native_function_sources: HashMap<FuncId, perry_hir::NativeFunctionSource>,
    pub source_texts: HashMap<FuncId, perry_hir::FunctionSourceMetadata>,
    pub root_id: FuncId,
    pub functions: Vec<Function>,
    pub required_extern_imports: Vec<RequiredExternImport>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ExactReceiverFact {
    pub(crate) class_name: String,
}

pub(crate) type ExactReceiverFacts = HashMap<LocalId, ExactReceiverFact>;
/// Inline small functions and methods in the module.
///
/// `extra_methods` carries inlinable methods harvested from previously-
/// compiled modules. The driver in `collect_modules.rs` assembles it from
/// `ctx.native_modules` so that when a method body in module M calls
/// `imported_world.set(...)`, the inliner can look up `("World", "set")`
/// even though `World` isn't defined in M. Only "cross-module safe"
/// methods (no FuncRef / ExternFuncRef / GlobalGet — i.e. nothing whose
/// resolution would dangle in another module's symbol space) appear in
/// `extra_methods`; the safety filter is `gather_cross_module_methods`
/// below.
pub fn inline_functions(
    module: &mut Module,
    extra_methods: &HashMap<(String, String), MethodCandidate>,
    extra_functions: &HashMap<(String, String), FunctionCandidate>,
    extra_class_fields: &HashMap<(String, String), String>,
    extra_anon_classes: &HashMap<String, &Class>,
) {
    let mut next_class_id = module.classes.iter().map(|c| c.id).max().unwrap_or(0) + 1;
    inline_functions_with_class_ids(
        module,
        extra_methods,
        extra_functions,
        extra_class_fields,
        extra_anon_classes,
        &mut next_class_id,
        true,
    );
}

/// Inline using the collection driver's program-wide class identity allocator.
/// Copied shape definitions are local implementations with fresh ownership;
/// references to those closed shapes resolve by name in the destination module.
/// `inline_calls: false` inlines no call but still runs the passes the program
/// needs (captured-class factory specialization among them).
pub fn inline_functions_with_class_ids(
    module: &mut Module,
    extra_methods: &HashMap<(String, String), MethodCandidate>,
    extra_functions: &HashMap<(String, String), FunctionCandidate>,
    extra_class_fields: &HashMap<(String, String), String>,
    extra_anon_classes: &HashMap<String, &Class>,
    next_class_id: &mut u32,
    inline_calls: bool,
) {
    cross_module::localize_cross_module_functions(module, extra_functions);
    let first_fresh_id = find_max_local_id_in_module(module).saturating_add(1);
    let span_remaps = crate::source_spans::RemapSession::start(first_fresh_id);
    let _effects = crate::effects::Session::start(module);
    let mut positions = ForeignPositions::new(module);
    inline_functions_inner(
        module,
        extra_methods,
        extra_class_fields,
        extra_anon_classes,
        next_class_id,
        &mut positions,
        inline_calls,
    );
    positions.settle(module);
    span_remaps.finish(&mut module.local_source_spans);
}

/// Module init caches globals in locals, so an ordinary call between an
/// inlined impure consumer and its next use could observe stale backing
/// storage. Admit the #8691 init path only when every executable call is an
/// eligible call to this one consumer, apart from `console.log` (whose
/// arguments are evaluated from the cached locals before entering runtime).
fn impure_scalar_aggregate_init_is_safe(stmts: &[Stmt], target: &Function) -> bool {
    fn is_console_log(expr: &Expr) -> bool {
        matches!(
            expr,
            Expr::PropertyGet { object, property, .. }
                if property == "log" && matches!(object.as_ref(), Expr::GlobalGet(_))
        )
    }

    fn expr_is_safe(expr: &Expr, target: &Function, saw_target: &mut bool) -> bool {
        match expr {
            Expr::Call { callee, args, .. } | Expr::RegionCall { callee, args, .. } if matches!(callee.as_ref(), Expr::FuncRef(id) if *id == target.id) =>
            {
                *saw_target = true;
                scalar_aggregate_call_len(target, args).is_some()
                    && args.iter().all(|arg| expr_is_safe(arg, target, saw_target))
            }
            Expr::Call { callee, args, .. } | Expr::RegionCall { callee, args, .. }
                if is_console_log(callee) =>
            {
                args.iter().all(|arg| expr_is_safe(arg, target, saw_target))
            }
            Expr::Call { .. } | Expr::RegionCall { .. } | Expr::CallSpread { .. } => false,
            Expr::New {
                class_name,
                args,
                cap_args_appended: 0,
                ..
            } if class_name.starts_with("__AnonShape_") => {
                args.iter().all(|arg| expr_is_safe(arg, target, saw_target))
            }
            Expr::New { .. } => false,
            // Creating a closure does not execute its body. A later call would
            // itself be rejected above, so its body is irrelevant here.
            Expr::Closure { .. } => true,
            _ => {
                let mut safe = true;
                perry_hir::walker::walk_expr_children(expr, &mut |child| {
                    safe &= expr_is_safe(child, target, saw_target);
                });
                safe
            }
        }
    }

    fn stmts_are_safe(stmts: &[Stmt], target: &Function, saw_target: &mut bool) -> bool {
        stmts.iter().all(|stmt| match stmt {
            Stmt::Let { init, .. } => init
                .as_ref()
                .is_none_or(|expr| expr_is_safe(expr, target, saw_target)),
            Stmt::Expr(expr) | Stmt::Throw(expr) => expr_is_safe(expr, target, saw_target),
            Stmt::Return(value, _) => value
                .as_ref()
                .is_none_or(|expr| expr_is_safe(expr, target, saw_target)),
            Stmt::If {
                condition,
                then_branch,
                else_branch,
            } => {
                expr_is_safe(condition, target, saw_target)
                    && stmts_are_safe(then_branch, target, saw_target)
                    && else_branch
                        .as_deref()
                        .is_none_or(|branch| stmts_are_safe(branch, target, saw_target))
            }
            Stmt::While { condition, body } | Stmt::DoWhile { body, condition } => {
                expr_is_safe(condition, target, saw_target)
                    && stmts_are_safe(body, target, saw_target)
            }
            Stmt::For {
                init,
                condition,
                update,
                body,
            } => {
                init.as_deref().is_none_or(|stmt| {
                    stmts_are_safe(std::slice::from_ref(stmt), target, saw_target)
                }) && condition
                    .as_ref()
                    .is_none_or(|expr| expr_is_safe(expr, target, saw_target))
                    && update
                        .as_ref()
                        .is_none_or(|expr| expr_is_safe(expr, target, saw_target))
                    && stmts_are_safe(body, target, saw_target)
            }
            Stmt::Try {
                body,
                catch,
                finally,
                ..
            } => {
                stmts_are_safe(body, target, saw_target)
                    && catch
                        .as_ref()
                        .is_none_or(|catch| stmts_are_safe(&catch.body, target, saw_target))
                    && finally
                        .as_deref()
                        .is_none_or(|body| stmts_are_safe(body, target, saw_target))
            }
            Stmt::Switch {
                discriminant,
                cases,
                ..
            } => {
                expr_is_safe(discriminant, target, saw_target)
                    && cases.iter().all(|case| {
                        case.test
                            .as_ref()
                            .is_none_or(|test| expr_is_safe(test, target, saw_target))
                            && stmts_are_safe(&case.body, target, saw_target)
                    })
            }
            Stmt::Labeled { body, .. } => {
                stmts_are_safe(std::slice::from_ref(body.as_ref()), target, saw_target)
            }
            Stmt::Break
            | Stmt::Continue
            | Stmt::LabeledBreak(_)
            | Stmt::LabeledContinue(_)
            | Stmt::PreallocateBoxes(_)
            | Stmt::PreallocateTdzBoxes(_)
            | Stmt::ReleaseBoxes(_) => true,
        })
    }

    let mut saw_target = false;
    stmts_are_safe(stmts, target, &mut saw_target) && saw_target
}

fn inline_functions_inner(
    module: &mut Module,
    extra_methods: &HashMap<(String, String), MethodCandidate>,
    extra_class_fields: &HashMap<(String, String), String>,
    extra_anon_classes: &HashMap<String, &Class>,
    next_class_id: &mut u32,
    positions: &mut ForeignPositions,
    inline_calls: bool,
) {
    // ── Cross-module anon-class propagation ──
    // Anon-shape classes (`__AnonShape_<hash>`) are content-addressed by
    // their canonical shape key, so the same shape across modules produces
    // the same name. But each source module materializes its own class
    // definition and the cross-module method inliner copies bodies that
    // reference these classes by name. If the destination module never
    // synthesized that shape itself, codegen later finds no class entry
    // for `__AnonShape_<hash>` and falls into a generic-object path —
    // which silently drops fields (the symptom that masked
    // `world.query([T]).length === 0` after `world.sync()`).
    //
    // Pull in every anon class referenced by any cross-module-inlinable
    // candidate that the destination module hasn't already synthesized
    // locally. Hash-named, so dedup is by-name and definitionally safe.
    {
        use perry_hir::walker::walk_expr_children;
        fn collect_anon_refs(stmts: &[Stmt], out: &mut HashSet<String>) {
            for s in stmts {
                walk_stmt_exprs(s, &mut |e| collect_anon_refs_in_expr(e, out));
            }
        }
        fn collect_anon_refs_in_expr(e: &Expr, out: &mut HashSet<String>) {
            if let Expr::New { class_name, .. } = e {
                if class_name.starts_with("__AnonShape_") {
                    out.insert(class_name.clone());
                }
            }
            walk_expr_children(e, &mut |c| collect_anon_refs_in_expr(c, out));
        }
        fn walk_stmt_exprs(s: &Stmt, f: &mut impl FnMut(&Expr)) {
            match s {
                Stmt::Let { init, .. } => {
                    if let Some(e) = init {
                        f(e);
                    }
                }
                Stmt::Expr(e) | Stmt::Throw(e) | Stmt::Return(Some(e), _) => f(e),
                Stmt::Return(None, _) | Stmt::Break | Stmt::Continue => {}
                Stmt::LabeledBreak(_) | Stmt::LabeledContinue(_) => {}
                Stmt::If {
                    condition,
                    then_branch,
                    else_branch,
                } => {
                    f(condition);
                    for s in then_branch {
                        walk_stmt_exprs(s, f);
                    }
                    if let Some(eb) = else_branch {
                        for s in eb {
                            walk_stmt_exprs(s, f);
                        }
                    }
                }
                Stmt::While { condition, body } | Stmt::DoWhile { body, condition } => {
                    f(condition);
                    for s in body {
                        walk_stmt_exprs(s, f);
                    }
                }
                Stmt::For {
                    init,
                    condition,
                    update,
                    body,
                } => {
                    if let Some(s) = init {
                        walk_stmt_exprs(s, f);
                    }
                    if let Some(c) = condition {
                        f(c);
                    }
                    if let Some(u) = update {
                        f(u);
                    }
                    for s in body {
                        walk_stmt_exprs(s, f);
                    }
                }
                Stmt::Switch {
                    discriminant,
                    cases,
                    ..
                } => {
                    f(discriminant);
                    for c in cases {
                        if let Some(t) = &c.test {
                            f(t);
                        }
                        for s in &c.body {
                            walk_stmt_exprs(s, f);
                        }
                    }
                }
                Stmt::Try {
                    body,
                    catch,
                    finally,
                    ..
                } => {
                    for s in body {
                        walk_stmt_exprs(s, f);
                    }
                    if let Some(c) = catch {
                        for s in &c.body {
                            walk_stmt_exprs(s, f);
                        }
                    }
                    if let Some(fi) = finally {
                        for s in fi {
                            walk_stmt_exprs(s, f);
                        }
                    }
                }
                Stmt::Labeled { body, .. } => walk_stmt_exprs(body.as_ref(), f),
                Stmt::PreallocateBoxes(_)
                | Stmt::PreallocateTdzBoxes(_)
                | Stmt::ReleaseBoxes(_) => {}
            }
        }

        let mut needed: HashSet<String> = HashSet::new();
        for cand in extra_methods.values() {
            collect_anon_refs(&cand.func.body, &mut needed);
        }
        // Cross-module free-function candidates have already been localized
        // into `module.functions` before this pass. Scan the destination's
        // function bodies as well so any content-addressed result-record
        // shapes referenced by those private clones receive their class
        // definitions before codegen.
        for function in &module.functions {
            collect_anon_refs(&function.body, &mut needed);
        }
        let already_present: HashSet<String> =
            module.classes.iter().map(|c| c.name.clone()).collect();
        // A copied shape class carries the source module's numbering of its
        // constructor and that constructor's bindings. An id means something
        // in its own module only: here it names an unrelated function or
        // local (a boxed one read as a plain slot, a constructor analysed in
        // place of a function). So the copy gets ids of this module.
        let mut frame_ids: Option<perry_hir::lexical_frames::FrameIds> = None;
        let mut needed_names: Vec<String> = needed.into_iter().collect();
        needed_names.sort();
        for name in needed_names {
            if already_present.contains(&name) {
                continue;
            }
            if let Some(src_cls) = extra_anon_classes.get(&name) {
                let mut cloned = (**src_cls).clone();
                cloned.id = *next_class_id;
                *next_class_id = next_class_id
                    .checked_add(1)
                    .expect("class identity overflow");
                let frame_ids = frame_ids
                    .get_or_insert_with(|| perry_hir::lexical_frames::FrameIds::new(module));
                perry_hir::lexical_frames::relocated_class(&mut cloned, frame_ids);
                positions.class(&mut cloned);
                module.classes.push(cloned);
            }
        }
    }

    // Issue #740: captured-class-factory specialization.
    //
    // Pattern:
    //   function makeFactory<T>(tag: T) {
    //     class Inner { readonly _tag = tag; }   // captures outer `tag`
    //     return Inner;
    //   }
    //   const Cls = makeFactory("MyTag");
    //   const inst = new Cls();
    //   inst._tag  // expected: "MyTag"
    //
    // `class Inner` is hoisted to `module.classes` during HIR lowering with a
    // synthesized `__perry_cap_<outer_id>` ctor param + matching field, and
    // field initializers that reference outer locals are rewritten to read
    // those ctor params. The `tag` value reaches the field only when the
    // ctor receives it as an argument — which the standalone `new Cls()`
    // call site can't supply because `Cls` is just `ClassRef("Inner")` and
    // the outer scope's `tag` doesn't exist at the module level.
    //
    // Fix: specialize the class per call site. For each
    //   `Let { name: X, init: Call(FuncRef(f), args) }`
    // where `f`'s body is `Return(Some(ClassRef(C)))` and `C` has
    // `__perry_cap_*` ctor params, clone `C` to `C_inline_<n>` with the
    // captures baked in as constants (substituting the ctor-param ids in
    // method/getter/setter/field-init bodies with the call's matching arg).
    // Then drop the capture ctor param + matching field + the assignment in
    // the ctor body. Replace the Let's init with `ClassRef(C_inline_<n>)`.
    // The standalone `new Cls()` then works with no args because Cls is now
    // bound to a class with no captures left to bind.
    //
    factory_specialize::specialize_captured_class_factories(module, next_class_id);

    // #10455: same-module call sites above are cloned per call site;
    // an EXPORTED factory also needs real per-evaluation identity for
    // callers outside this module, which no per-module call-site pass
    // can see. See `fresh_export_dynamic_heritage_factories`'s own doc
    // comment for the exact shape and why it's safe to run after the
    // pass above.
    fresh_export_dynamic_heritage_factories(module);

    // Phases 0 + 1 fused (Tier 4.1, v0.5.335): single iteration over
    // module.functions collects both Math.imul polyfill ids AND
    // inlinable-function candidates. Pre-Tier-4 these were two separate
    // `module.functions.iter()` passes back-to-back. Math.imul detection
    // and `is_inlinable` are independent reads with no ordering
    // dependency, so fusing is safe and saves one full module scan.
    let mut imul_polyfill_ids: HashSet<FuncId> = HashSet::new();
    let mut func_candidates: HashMap<FuncId, Function> = HashMap::new();
    let helper_copies = loop_helper::candidates(module);
    let loop_helpers = helper_copies.helpers();
    for f in module.functions.iter() {
        if detect_math_imul_polyfill(f) {
            imul_polyfill_ids.insert(f.id);
        }
        // (Issue #436 plan #1) Clamp-pattern functions (`if (v<lo)
        // return lo; if (v>hi) return hi; return v;` and the 1-arg
        // `clampU8` variant) are deliberately NOT inlined here. The
        // codegen recognizes them by id and emits a branchless
        // `@llvm.smin.i32` / `@llvm.smax.i32` chain at every call site
        // (`crates/perry-codegen/src/expr.rs::lower_expr_as_i32` for
        // i32-required contexts, plus the f64-context arm in
        // `lower_call.rs::lower_call`). Inlining replaces the
        // `Expr::Call { callee: FuncRef(clamp_fn_id) }` shape with a
        // `do { ... } while (false)` block carrying `if/break` rewrites
        // of the original `return`s — IR shape that LLVM's auto-vec
        // refuses to lift. Skipping the inline keeps the recognizable
        // pattern intact for codegen.
        if is_clamp3(f) || is_clamp_u8(f) {
            continue;
        }
        if is_inlinable(f)
            || scalar_aggregate_loop_param(f).is_some()
            || loop_helpers.contains(&f.id)
        {
            func_candidates.insert(f.id, f.clone());
        }
    }

    // Phase 0 mutation pass: rewrite imul call sites in every body.
    // Must run BEFORE the inliner expands those calls, so the polyfill
    // body is never decomposed into 5+ operations — the codegen emits a
    // single `mul i32` instead. Conditional on at least one polyfill
    // being detected so we don't traverse for nothing.
    if !imul_polyfill_ids.is_empty() {
        rewrite_imul_calls_in_stmts(&mut module.init, &imul_polyfill_ids);
        for func in &mut module.functions {
            if !imul_polyfill_ids.contains(&func.id) {
                rewrite_imul_calls_in_stmts(&mut func.body, &imul_polyfill_ids);
            }
        }
        for class in &mut module.classes {
            if let Some(ref mut ctor) = class.constructor {
                rewrite_imul_calls_in_stmts(&mut ctor.body, &imul_polyfill_ids);
            }
            for method in &mut class.methods {
                rewrite_imul_calls_in_stmts(&mut method.body, &imul_polyfill_ids);
            }
        }
    }

    // Phases 2 + 3 fused (Tier 4.1): single iteration over
    // module.classes builds both the inlinable-method map AND the
    // class-name lookup. class_names is unconditional (covers every
    // class regardless of native_extends), so it lives at the top of
    // the loop body before the native_extends short-circuit for method
    // collection.
    // A fresh exact receiver still observes later prototype replacement. The
    // receiver proof used by the call inliner therefore needs an independent,
    // module-wide stable-method-table proof (#9239).
    let prototype_facts = collect_module_prototype_facts(module);
    let mut method_candidates: HashMap<(String, String), MethodCandidate> = HashMap::new();
    let mut class_names: HashMap<String, String> = HashMap::new();
    // (class_name, field_name) → field's class type (when the field is
    // declared as `Type::Named(class)`). Populated from this module's local
    // classes plus any cross-module classes the driver supplies via
    // `extra_class_fields`. Used by the receiver-class resolver to decide
    // whether to inline `someLocal.field.method(...)` chains.
    let mut class_field_types: HashMap<(String, String), String> = HashMap::new();
    for (k, v) in extra_class_fields {
        class_field_types.insert(k.clone(), v.clone());
    }
    for class in &module.classes {
        for f in &class.fields {
            if let Type::Named(field_class) = &f.ty {
                class_field_types.insert((class.name.clone(), f.name.clone()), field_class.clone());
            }
        }
    }
    // An inlined body reads its imports by name alone, so a name that means
    // another binding here is renamed. A requirement the destination already
    // imports needs no new import.
    let names = extern_imports::DestinationNames::new(module, extra_methods);
    // Admitting a candidate only makes it AVAILABLE to call sites; most
    // admitted candidates are never inlined here. So a missing requirement is
    // only queued now, and `pending_extern_imports.apply` adds the import
    // after the inlining phases, and only if an inlined body now references
    // the name (#11244). Each synthesized import is a static init edge, so
    // adding one eagerly ran module bodies Node runs later or never, and in
    // an import cycle re-entered a module whose exports were not populated.
    let mut pending_extern_imports = extern_imports::PendingExternImports::default();
    // In the order of their names: the positions a candidate gets are the
    // same in every compile.
    let mut foreign: Vec<_> = extra_methods.iter().collect();
    foreign.sort_unstable_by_key(|&(k, _)| k);
    method_candidates.extend(foreign.into_iter().filter_map(|(k, v)| {
        if !prototype_facts.method_table_is_stable(&module.classes, &k.0) {
            return None;
        }
        // A path that names a module not in `ctx.native_modules` would still
        // fail at codegen, but the harvester never populates
        // `required_extern_imports` from such a path.
        let mut candidate = v.clone();
        let mut renames = HashMap::new();
        for (name, origin) in &v.required_extern_imports {
            let (local, missing) = names.local_for(name, origin);
            if missing {
                pending_extern_imports.queue(&local, name, origin);
            }
            if local != *name {
                renames.insert(name.clone(), local);
            }
        }
        if !renames.is_empty() {
            cross_module::rename_externs(&mut candidate.func.body, &renames);
        }
        positions.provisional(&mut candidate.func);
        Some((k.clone(), candidate))
    }));
    for class in &module.classes {
        class_names.insert(class.name.clone(), class.name.clone());

        // Don't inline methods from classes with native parents (e.g.,
        // EventEmitter) — the `this` reference needs special handling
        // in those contexts. The class_name lookup above still records
        // the type so other passes can reference it.
        if class.native_extends.is_some()
            || !prototype_facts.method_table_is_stable(&module.classes, &class.name)
        {
            continue;
        }
        for method in &class.methods {
            if is_inlinable_method(method) {
                // Methods don't have 'this' as a parameter in the HIR;
                // they access it via Expr::This. So this_param_id is
                // None.
                method_candidates.insert(
                    (class.name.clone(), method.name.clone()),
                    MethodCandidate {
                        func: method.clone(),
                        this_param_id: None,
                        method_lookup_safe: method_lookup_is_unshadowed(
                            &module.classes,
                            &class.name,
                            &method.name,
                        ),
                        required_extern_imports: Vec::new(),
                    },
                );
            }
        }
    }
    if !inline_calls {
        func_candidates.clear();
        method_candidates.clear();
    }

    // Compute a MODULE-WIDE max LocalId used as the starting point for all
    // inliner-allocated local IDs. CRITICAL: LocalIds are globally unique across
    // the whole module (HIR lowering uses a single `fresh_local` counter), so any
    // newly allocated ID must exceed the max used ANYWHERE in the module — not
    // just in the current scope (init / function body / method body). Otherwise
    // the inliner can produce a module-level Let whose id collides with a class
    // method's parameter id, and the subsequent module_var_data_ids loader in
    // codegen silently skips loading the global (because `locals.contains_key(id)`
    // is already true for the method parameter), leaving the method reading the
    // wrong value from the class field.
    let module_max_id = find_max_local_id_in_module(module);
    // Which locals anything writes, for the argument-substitution rule
    // (`WriteCensus::substitutes_arg`). Inlining keeps it true for the ids it
    // covers: a copied body writes only locals already counted, and every
    // id minted below is past its limit.
    let census = &WriteCensus::of(module).with_helpers(module, loop_helpers, helper_copies);

    // Phase 4: Inline calls in init statements.
    // Method calls are always safe (they access `this.field` via pointer indirection).
    // Standalone functions are safe ONLY if they are "pure" — i.e. they don't read or
    // write module-level variables. Module-level variables are cached in locals during
    // compile_init, so an inlined function that reads a module variable modified by a
    // prior call would see the stale cached value. Pure functions (which only use their
    // own parameters and body locals) avoid this problem entirely.
    {
        let pure_func_candidates: HashMap<FuncId, Function> = func_candidates
            .iter()
            // A loop over module-level locals gains nothing.
            .filter(|(id, _)| !census.is_helper(**id))
            .filter(|(_, f)| {
                is_pure_function(f)
                    || (scalar_aggregate_loop_param(f).is_some()
                        && impure_scalar_aggregate_init_is_safe(&module.init, f))
            })
            .map(|(id, f)| (*id, f.clone()))
            .collect();
        let mut next_local_id = module_max_id + 1;
        let mut local_types: HashMap<LocalId, String> = HashMap::new();
        let mut exact_receiver_facts = ExactReceiverFacts::new();
        inline_calls_in_stmts(
            &mut module.init,
            &pure_func_candidates,
            &method_candidates,
            &class_names,
            &mut local_types,
            &mut exact_receiver_facts,
            &mut next_local_id,
            census,
            None,
            &class_field_types,
            false,
        );
    }

    // Phase 5: Inline calls in function bodies
    //
    // Each function body now uses a private ID counter that starts after the
    // module-wide max AND any IDs previously allocated by the init-phase inliner.
    // We maintain a running `next_module_id` so each phase advances the shared
    // counter, preventing collisions between phases.
    let mut next_module_id = module_max_id + 1;
    // Advance past any IDs consumed by the init phase by re-scanning the module.
    next_module_id = next_module_id.max(find_max_local_id_in_module(module) + 1);
    for func in &mut module.functions {
        if func_candidates.contains_key(&func.id) {
            continue;
        }
        let mut local_id = next_module_id;
        let mut local_types: HashMap<LocalId, String> = HashMap::new();
        let mut exact_receiver_facts = ExactReceiverFacts::new();
        // Add function parameters to local_types
        for param in &func.params {
            if let Type::Named(class_name) = &param.ty {
                local_types.insert(param.id, class_name.clone());
            }
        }
        let candidates = if func.is_async || func.is_generator {
            loop_helper::without_helpers(&func_candidates, census)
        } else {
            std::borrow::Cow::Borrowed(&func_candidates)
        };
        inline_calls_in_stmts(
            &mut func.body,
            &candidates,
            &method_candidates,
            &class_names,
            &mut local_types,
            &mut exact_receiver_facts,
            &mut local_id,
            census,
            None,
            &class_field_types,
            false,
        );
        next_module_id = local_id;
    }

    // Phase 6: Inline calls in class method bodies. Pass the enclosing class
    // name so `this.someMethod()` calls inside a method body (which the HIR
    // represents as `Expr::Call { callee: PropertyGet { object: Expr::This,
    // property } }`) can be resolved against `method_candidates` and inlined.
    // This is the load-bearing case for the ECS perf workloads, where
    // `World.set` calls `this.resolveSetOperation(...)` 10k times per round
    // — without inlining each call goes through `js_native_call_method`
    // dispatch + heap-allocates the returned `{entityId, componentType,
    // component}` literal.
    // A method that is itself an inline candidate must not see the method
    // candidate map while its own body is optimized: a direct or mutual
    // method call could recursively expand without a stable fixed point.
    // Standalone functions already use the ordinary self-recursion rejection
    // and bounded nested-inline machinery, and skipping them used to leave
    // ordinary calls inside small candidate methods permanently outlined.
    // That is particularly costly when the helper returns an anonymous record
    // which the later aggregate-scalar pass could otherwise eliminate.
    let no_method_candidates: HashMap<(String, String), MethodCandidate> = HashMap::new();
    for class in &mut module.classes {
        let class_name = class.name.clone();
        for method in &mut class.methods {
            let method_candidates_for_body =
                if method_candidates.contains_key(&(class_name.clone(), method.name.clone())) {
                    &no_method_candidates
                } else {
                    &method_candidates
                };
            let mut local_id = next_module_id;
            let mut local_types: HashMap<LocalId, String> = HashMap::new();
            let mut exact_receiver_facts = ExactReceiverFacts::new();
            for param in &method.params {
                if let Type::Named(class_name) = &param.ty {
                    local_types.insert(param.id, class_name.clone());
                }
            }
            let candidates = if method.is_async || method.is_generator {
                loop_helper::without_helpers(&func_candidates, census)
            } else {
                std::borrow::Cow::Borrowed(&func_candidates)
            };
            inline_calls_in_stmts(
                &mut method.body,
                &candidates,
                method_candidates_for_body,
                &class_names,
                &mut local_types,
                &mut exact_receiver_facts,
                &mut local_id,
                census,
                Some(&class_name),
                &class_field_types,
                false,
            );
            next_module_id = local_id;
        }
    }

    // Every inlining phase is done: import only what an inlined body uses.
    pending_extern_imports.apply(module);
    loop_helper::report(module);
    loop_helper::drop_bodies(module, census);
}

#[cfg(test)]
mod tests {
    use super::*;
    use perry_hir::{ImportSpecifier, ModuleKind, Param};

    fn function(id: FuncId, body: Vec<Stmt>) -> Function {
        Function {
            byte_offset: 0,
            id,
            name: format!("f{}", id),
            type_params: Vec::new(),
            params: Vec::new(),
            return_type: Type::Void,
            body,
            is_async: false,
            is_generator: false,
            is_exported: false,
            captures: Vec::new(),
            decorators: Vec::new(),
            was_plain_async: false,
            was_unrolled: false,
            construct_only: false,
            is_strict: false,
        }
    }

    fn candidate(
        id: FuncId,
        body: Vec<Stmt>,
        required_extern_imports: Vec<(String, String)>,
    ) -> MethodCandidate {
        MethodCandidate {
            func: function(id, body),
            this_param_id: None,
            method_lookup_safe: true,
            required_extern_imports: required_extern_imports
                .into_iter()
                .map(|(name, path)| (name, ImportOrigin::new(&path, &path)))
                .collect(),
        }
    }

    fn anon_class(id: u32, name: &str) -> Class {
        Class {
            id,
            name: name.to_string(),
            type_params: Vec::new(),
            extends: None,
            extends_name: None,
            native_extends: None,
            extends_expr: None,
            heritage_lexically_shadowed: false,
            fields: Vec::new(),
            constructor: None,
            methods: Vec::new(),
            getters: Vec::new(),
            setters: Vec::new(),
            static_accessor_names: Vec::new(),
            static_accessor_fn_ids: Vec::new(),
            static_fields: Vec::new(),
            static_methods: Vec::new(),
            computed_members: Vec::new(),
            decorators: Vec::new(),
            is_exported: false,
            aliases: Vec::new(),
            is_nested: false,
            decl_stmt: None,
            alloc_width_hint: 0,
            specialized_from: None,
        }
    }

    fn anon_new(name: &str) -> Stmt {
        Stmt::Expr(Expr::New {
            byte_end: 0,
            class_name: name.to_string(),
            args: Vec::new(),
            type_args: Vec::new(),
            byte_offset: 0,
            cap_args_appended: 0,
        })
    }

    #[test]
    fn prototype_mutation_facts_are_module_wide_and_class_specific() {
        let base = anon_class(1, "Base");
        let mut derived = anon_class(2, "Derived");
        derived.extends_name = Some("Base".to_string());
        let unrelated = anon_class(3, "Unrelated");

        let mut module = Module::new("prototype-facts");
        module.classes = vec![base, derived, unrelated];
        module.functions.push(function(
            10,
            vec![Stmt::Expr(Expr::RegisterPrototypeMethod {
                class_name: "Base".to_string(),
                method_name: "m".to_string(),
                value: Box::new(Expr::Integer(1)),
            })],
        ));

        let facts = collect_module_prototype_facts(&module);
        assert!(!facts.method_table_is_stable(&module.classes, "Base"));
        assert!(!facts.method_table_is_stable(&module.classes, "Derived"));
        assert!(facts.method_table_is_stable(&module.classes, "Unrelated"));
    }

    #[test]
    fn pod_value_parameters_preserve_the_call_copy_boundary() {
        let mut func = function(1, vec![Stmt::Return(None, 0)]);
        func.params.push(Param {
            byte_offset: 0,
            id: 1,
            name: "value".to_string(),
            ty: Type::Generic {
                base: "PerryPod".to_string(),
                type_args: vec![Type::Object(Default::default())],
            },
            default: None,
            decorators: Vec::new(),
            is_rest: false,
            arguments_object: None,
        });

        assert!(!is_inlinable(&func));
        assert!(!is_inlinable_method(&func));
    }

    #[test]
    fn a_method_that_finds_its_class_evaluation_through_its_receiver_stays_a_call() {
        let read = |guarded| {
            function(
                1,
                vec![Stmt::Return(
                    Some(Expr::ClassEnvGet {
                        class_name: "C".to_string(),
                        index: 0,
                        guarded,
                    }),
                    0,
                )],
            )
        };
        assert!(is_inlinable_method(&read(false)));
        assert!(!is_inlinable_method(&read(true)));
    }

    #[test]
    fn nonprimitive_local_inline_argument_keeps_a_parameter_binding() {
        let params = vec![Param {
            byte_offset: 0,
            id: 1,
            name: "value".to_string(),
            ty: Type::Any,
            default: None,
            decorators: Vec::new(),
            is_rest: false,
            arguments_object: None,
        }];
        let mut next_local_id = 100;
        let (setup, param_map) = call_inliner::build_inline_arg_bindings(
            &params,
            &[],
            &[Expr::LocalGet(42)],
            &HashSet::new(),
            &HashSet::new(),
            &mut next_local_id,
            &WriteCensus::unwritten(),
        )
        .unwrap();

        assert!(matches!(
            setup.as_slice(),
            [Stmt::Let {
                id: 100,
                ty: Type::Any,
                init: Some(Expr::LocalGet(42)),
                ..
            }]
        ));
        assert!(matches!(param_map.get(&1), Some(Expr::LocalGet(100))));
    }

    #[test]
    fn typed_array_inline_argument_keeps_reference_substitution() {
        let params = vec![Param {
            byte_offset: 0,
            id: 1,
            name: "values".to_string(),
            ty: Type::Named("Int32Array".to_string()),
            default: None,
            decorators: Vec::new(),
            is_rest: false,
            arguments_object: None,
        }];
        let mut next_local_id = 100;
        let (setup, param_map) = call_inliner::build_inline_arg_bindings(
            &params,
            &[],
            &[Expr::LocalGet(42)],
            &HashSet::new(),
            &HashSet::new(),
            &mut next_local_id,
            &WriteCensus::unwritten(),
        )
        .unwrap();

        assert!(setup.is_empty());
        assert!(matches!(param_map.get(&1), Some(Expr::LocalGet(42))));
        assert_eq!(next_local_id, 100);
    }

    fn extern_ref(name: &str) -> Expr {
        Expr::ExternFuncRef {
            name: name.to_string(),
            param_types: Vec::new(),
            return_type: Type::Any,
        }
    }

    /// A method body's `KEY` is its own module's import. In a module whose
    /// `KEY` is another import it goes by another name, and each name keeps the
    /// one binding it had.
    #[test]
    fn an_inlined_body_keeps_the_meaning_of_its_import_names() {
        let import = |path: &str, imported: &str, local: &str| perry_hir::Import {
            source: path.into(),
            specifiers: vec![perry_hir::ImportSpecifier::Named {
                imported: imported.into(),
                local: local.into(),
            }],
            is_native: false,
            module_kind: perry_hir::ModuleKind::NativeCompiled,
            resolved_path: Some(path.into()),
            type_only: false,
            runtime_erased: false,
            is_dynamic: false,
            is_deferred: false,
            is_dynamic_target: false,
            is_deferred_require: false,
            is_adopted_require: false,
        };
        let mut dest = Module::new("dest");
        dest.imports = vec![
            import("/b.ts", "KEY", "KEY"),
            import("/c.ts", "SAME", "SAME"),
        ];
        let needs = |name: &str, path: &str| {
            candidate(1, Vec::new(), vec![(name.to_string(), path.to_string())])
        };
        let candidates = HashMap::from([
            (("A".to_string(), "m".to_string()), needs("KEY", "/a.ts")),
            (("C".to_string(), "m".to_string()), needs("SAME", "/c.ts")),
            (("D".to_string(), "m".to_string()), needs("FREE", "/d.ts")),
        ]);
        let names = extern_imports::DestinationNames::new(&dest, &candidates);
        let origin = |path: &str| ImportOrigin::new(path, path);
        assert_eq!(
            names.local_for("SAME", &origin("/c.ts")),
            ("SAME".to_string(), false)
        );
        assert_eq!(
            names.local_for("FREE", &origin("/d.ts")),
            ("FREE".to_string(), true)
        );
        let (renamed, missing) = names.local_for("KEY", &origin("/a.ts"));
        assert!(missing && renamed != "KEY", "{renamed}");
        assert_eq!(
            names.local_for("KEY", &origin("/b.ts")),
            ("KEY".to_string(), false)
        );
    }

    #[test]
    fn cross_module_synthetic_imports_are_sorted() {
        let mut module = Module::new("dest");
        // Imports are synthesized only for names an inlined body left in the
        // module (#11244); stand in for those bodies directly.
        module.init = ["z", "a", "b", "a2"]
            .into_iter()
            .map(|name| Stmt::Expr(extern_ref(name)))
            .collect();
        let mut extra_methods = HashMap::new();
        extra_methods.insert(
            ("B".to_string(), "m".to_string()),
            candidate(
                1,
                Vec::new(),
                vec![
                    ("z".to_string(), "/z.ts".to_string()),
                    ("a".to_string(), "/a.ts".to_string()),
                ],
            ),
        );
        extra_methods.insert(
            ("A".to_string(), "m".to_string()),
            candidate(
                2,
                Vec::new(),
                vec![
                    ("b".to_string(), "/b.ts".to_string()),
                    ("a2".to_string(), "/a.ts".to_string()),
                ],
            ),
        );

        inline_functions(
            &mut module,
            &extra_methods,
            &HashMap::new(),
            &HashMap::new(),
            &HashMap::new(),
        );

        let sources: Vec<&str> = module.imports.iter().map(|i| i.source.as_str()).collect();
        assert_eq!(sources, vec!["/a.ts", "/b.ts", "/z.ts"]);
        assert!(module.imports.iter().all(|i| {
            !i.is_native
                && i.module_kind == ModuleKind::NativeCompiled
                && i.resolved_path.as_deref() == Some(i.source.as_str())
                && !i.type_only
                && !i.is_dynamic
                && !i.is_dynamic_target
                // Binds names for codegen only; never an init edge (#11244).
                && i.is_deferred_require
        }));

        let first_specifiers: Vec<(&str, &str)> = module.imports[0]
            .specifiers
            .iter()
            .map(|s| match s {
                ImportSpecifier::Named { imported, local } => (imported.as_str(), local.as_str()),
                _ => panic!("expected named import"),
            })
            .collect();
        assert_eq!(first_specifiers, vec![("a", "a"), ("a2", "a2")]);
    }

    /// #11244: an admitted candidate that no call site inlines must not give
    /// the destination an import, because every import is an init edge.
    #[test]
    fn cross_module_candidate_not_inlined_adds_no_import() {
        let mut module = Module::new("dest");
        module.init = vec![Stmt::Expr(Expr::Integer(1))];
        let mut extra_methods = HashMap::new();
        extra_methods.insert(
            ("ParseError".to_string(), "code".to_string()),
            candidate(
                1,
                vec![Stmt::Return(Some(extern_ref("CODE")), 0)],
                vec![("CODE".to_string(), "/util.ts".to_string())],
            ),
        );

        inline_functions(
            &mut module,
            &extra_methods,
            &HashMap::new(),
            &HashMap::new(),
            &HashMap::new(),
        );

        assert!(
            module.imports.is_empty(),
            "unused candidate synthesized imports: {:?}",
            module.imports
        );
    }

    /// The counterpart: when a call site does inline the candidate, the
    /// destination gains exactly the import the inlined body reads.
    #[test]
    fn cross_module_inlined_candidate_adds_its_import() {
        let mut module = Module::new("dest");
        module.init = vec![
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 1,
                name: "p".to_string(),
                ty: Type::Any,
                mutable: false,
                init: Some(Expr::New {
                    byte_end: 0,
                    class_name: "ParseError".to_string(),
                    args: Vec::new(),
                    type_args: Vec::new(),
                    byte_offset: 0,
                    cap_args_appended: 0,
                }),
            },
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 2,
                name: "r".to_string(),
                ty: Type::Any,
                mutable: false,
                init: Some(Expr::Call {
                    byte_end: 0,
                    callee: Box::new(Expr::PropertyGet {
                        byte_end: 0,
                        object: Box::new(Expr::LocalGet(1)),
                        property: "code".to_string(),
                        byte_offset: 0,
                    }),
                    args: Vec::new(),
                    type_args: Vec::new(),
                    byte_offset: 0,
                    callee_text: None,
                }),
            },
        ];
        let mut extra_methods = HashMap::new();
        extra_methods.insert(
            ("ParseError".to_string(), "code".to_string()),
            candidate(
                1,
                vec![Stmt::Return(Some(extern_ref("CODE")), 0)],
                vec![("CODE".to_string(), "/util.ts".to_string())],
            ),
        );
        // A second admitted candidate this module never calls.
        extra_methods.insert(
            ("Other".to_string(), "m".to_string()),
            candidate(
                2,
                vec![Stmt::Return(Some(extern_ref("UNUSED")), 0)],
                vec![("UNUSED".to_string(), "/unused.ts".to_string())],
            ),
        );

        inline_functions(
            &mut module,
            &extra_methods,
            &HashMap::new(),
            &HashMap::new(),
            &HashMap::new(),
        );

        let dump = format!("{:?}", module.init);
        assert!(
            !dump.contains("property: \"code\""),
            "method call was not inlined: {dump}"
        );
        let imports: Vec<(&str, Vec<&str>)> = module
            .imports
            .iter()
            .map(|import| {
                (
                    import.source.as_str(),
                    import
                        .specifiers
                        .iter()
                        .map(|s| match s {
                            ImportSpecifier::Named { local, .. } => local.as_str(),
                            _ => panic!("expected named import"),
                        })
                        .collect(),
                )
            })
            .collect();
        assert_eq!(imports, vec![("/util.ts", vec!["CODE"])]);
    }

    #[test]
    fn cross_module_anon_classes_receive_program_owned_ids_in_name_order() {
        let mut module = Module::new("dest");
        let mut extra_methods = HashMap::new();
        extra_methods.insert(
            ("B".to_string(), "m".to_string()),
            candidate(1, vec![anon_new("__AnonShape_bbb")], Vec::new()),
        );
        extra_methods.insert(
            ("A".to_string(), "m".to_string()),
            candidate(2, vec![anon_new("__AnonShape_aaa")], Vec::new()),
        );
        let anon_bbb = anon_class(2, "__AnonShape_bbb");
        let anon_aaa = anon_class(1, "__AnonShape_aaa");
        let mut extra_anon_classes = HashMap::new();
        extra_anon_classes.insert("__AnonShape_bbb".to_string(), &anon_bbb);
        extra_anon_classes.insert("__AnonShape_aaa".to_string(), &anon_aaa);

        let mut next_class_id = 91;
        inline_functions_with_class_ids(
            &mut module,
            &extra_methods,
            &HashMap::new(),
            &HashMap::new(),
            &extra_anon_classes,
            &mut next_class_id,
            true,
        );

        let class_names: Vec<&str> = module.classes.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(class_names, vec!["__AnonShape_aaa", "__AnonShape_bbb"]);
        assert_eq!(
            module.classes.iter().map(|c| c.id).collect::<Vec<_>>(),
            vec![91, 92]
        );
        assert_eq!(next_class_id, 93);
        assert_eq!(
            (anon_aaa.id, anon_bbb.id),
            (1, 2),
            "source ownership remains distinct"
        );
        let mut second = Module::new("second");
        inline_functions_with_class_ids(
            &mut second,
            &extra_methods,
            &HashMap::new(),
            &HashMap::new(),
            &extra_anon_classes,
            &mut next_class_id,
            true,
        );
        assert_eq!(
            second.classes.iter().map(|c| c.id).collect::<Vec<_>>(),
            vec![93, 94]
        );
    }

    #[test]
    fn factory_specializations_use_the_program_allocator() {
        fn fixture() -> Module {
            let mut module = Module::new("factory");
            let mut template = anon_class(1, "Inner");
            template.extends_expr = Some(Box::new(Expr::LocalGet(10)));
            module.classes = vec![template, anon_class(2, "Base")];
            let mut factory = function(
                1,
                vec![Stmt::Return(Some(Expr::ClassRef("Inner".into())), 0)],
            );
            factory.params.push(Param {
                id: 10,
                name: "base".into(),
                ty: Type::Any,
                default: None,
                decorators: Vec::new(),
                is_rest: false,
                arguments_object: None,
                byte_offset: 0,
            });
            module.functions.push(factory);
            module.init.push(Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 11,
                name: "Result".into(),
                ty: Type::Any,
                mutable: false,
                init: Some(Expr::Call {
                    callee: Box::new(Expr::FuncRef(1)),
                    args: vec![Expr::ClassRef("Base".into())],
                    type_args: Vec::new(),
                    byte_offset: 0,
                    byte_end: 0,
                    callee_text: None,
                }),
            });
            module
        }
        let mut next = 91;
        for expected in [91, 92] {
            let mut module = fixture();
            factory_specialize::specialize_captured_class_factories(&mut module, &mut next);
            assert_eq!(module.classes.len(), 3, "factory specialization must run");
            let specialized = module.classes.last().unwrap();
            assert_eq!(specialized.id, expected);
            assert_eq!(specialized.extends, Some(2));
            assert_eq!(specialized.extends_name.as_deref(), Some("Base"));
        }
        assert_eq!(next, 93);
    }

    #[test]
    fn cross_module_free_function_graph_is_localized_and_inlined() {
        let mut source = Module::new("/src/ops.ts");
        source.imports.push(perry_hir::Import {
            source: "./predicate".to_string(),
            specifiers: vec![ImportSpecifier::Named {
                imported: "predicate".to_string(),
                local: "sourcePredicate".to_string(),
            }],
            is_native: false,
            module_kind: ModuleKind::NativeCompiled,
            resolved_path: Some("/src/predicate.ts".to_string()),
            type_only: false,
            runtime_erased: false,
            is_dynamic: false,
            is_deferred: false,
            is_dynamic_target: false,
            is_deferred_require: false,
            is_adopted_require: false,
        });
        let helper = function(
            1,
            vec![Stmt::Return(
                Some(Expr::Call {
                    byte_end: 0,
                    callee: Box::new(Expr::ExternFuncRef {
                        name: "sourcePredicate".to_string(),
                        param_types: Vec::new(),
                        return_type: Type::Any,
                    }),
                    args: Vec::new(),
                    type_args: Vec::new(),
                    byte_offset: 0,
                    callee_text: None,
                }),
                0,
            )],
        );
        let mut root = function(
            2,
            vec![Stmt::Return(
                Some(Expr::Call {
                    byte_end: 0,
                    callee: Box::new(Expr::FuncRef(1)),
                    args: Vec::new(),
                    type_args: Vec::new(),
                    byte_offset: 0,
                    callee_text: None,
                }),
                0,
            )],
        );
        root.name = "operation".to_string();
        root.is_exported = true;
        source.functions.extend([helper, root]);
        source.exported_functions.push(("operation".to_string(), 2));

        let gathered = gather_cross_module_functions(&source);
        let candidate = gathered
            .get("operation")
            .expect("exported helper graph should be harvested")
            .clone();
        assert_eq!(candidate.functions.len(), 2);
        assert_eq!(
            candidate.required_extern_imports,
            vec![RequiredExternImport {
                local: "sourcePredicate".to_string(),
                imported: "predicate".to_string(),
                origin: ImportOrigin::new("./predicate", "/src/predicate.ts"),
            }]
        );

        let mut destination = Module::new("/src/main.ts");
        destination.imports.push(perry_hir::Import {
            source: "./ops".to_string(),
            specifiers: vec![ImportSpecifier::Named {
                imported: "operation".to_string(),
                local: "runOperation".to_string(),
            }],
            is_native: false,
            module_kind: ModuleKind::NativeCompiled,
            resolved_path: Some("/src/ops.ts".to_string()),
            type_only: false,
            runtime_erased: false,
            is_dynamic: false,
            is_deferred: false,
            is_dynamic_target: false,
            is_deferred_require: false,
            is_adopted_require: false,
        });
        destination.imports.push(perry_hir::Import {
            source: "./predicate".to_string(),
            specifiers: vec![ImportSpecifier::Named {
                imported: "predicate".to_string(),
                local: "destinationPredicate".to_string(),
            }],
            is_native: false,
            module_kind: ModuleKind::NativeCompiled,
            resolved_path: Some("/src/predicate.ts".to_string()),
            type_only: false,
            runtime_erased: false,
            is_dynamic: false,
            is_deferred: false,
            is_dynamic_target: false,
            is_deferred_require: false,
            is_adopted_require: false,
        });
        // A path import of the same file cannot supply a package's manifest.
        let mut package_source = source.clone();
        package_source.imports[0].source = "predicate-lib".into();
        let package_candidates = gather_cross_module_functions(&package_source)
            .into_iter()
            .map(|(name, candidate)| (("/src/ops.ts".to_string(), name), candidate))
            .collect();
        let mut package_destination = destination.clone();
        cross_module::localize_cross_module_functions(
            &mut package_destination,
            &package_candidates,
        );
        let dependency = package_destination
            .imports
            .iter()
            .find(|i| i.source == "predicate-lib")
            .expect("generated import must retain the package specifier");
        assert_eq!(
            dependency.resolved_path.as_deref(),
            Some("/src/predicate.ts")
        );
        assert!(matches!(dependency.specifiers.as_slice(),
            [ImportSpecifier::Named { imported, local }]
                if imported == "predicate" && local != "destinationPredicate"));

        let call = Stmt::Let {
            lexical: false,
            byte_offset: 0,
            id: 1,
            name: "result".to_string(),
            ty: Type::Any,
            mutable: false,
            init: Some(Expr::Call {
                byte_end: 0,
                callee: Box::new(Expr::ExternFuncRef {
                    name: "runOperation".to_string(),
                    param_types: Vec::new(),
                    return_type: Type::Any,
                }),
                args: Vec::new(),
                type_args: Vec::new(),
                byte_offset: 0,
                callee_text: None,
            }),
        };
        let mut caller_body = vec![Stmt::Expr(Expr::Integer(0)); MAX_INLINE_STMTS];
        caller_body.push(call);
        let mut caller = function(50, caller_body);
        caller.name = "caller".to_string();
        destination.functions.push(caller);
        let mut extra_functions = HashMap::new();
        extra_functions.insert(
            ("/src/ops.ts".to_string(), "operation".to_string()),
            candidate,
        );

        inline_functions(
            &mut destination,
            &HashMap::new(),
            &extra_functions,
            &HashMap::new(),
            &HashMap::new(),
        );

        let dump = format!("{:?}", destination.functions[0].body);
        assert!(
            !dump.contains("runOperation"),
            "root call was not localized: {dump}"
        );
        assert!(
            !dump.contains("callee: FuncRef("),
            "helper call was not inlined: {dump}"
        );
        assert!(
            dump.contains("destinationPredicate"),
            "source import alias was not rebound to the destination: {dump}"
        );
    }

    #[test]
    fn cross_module_imported_static_receiver_stays_in_source_module() {
        // HIR also uses StaticMethodCall for uppercase imported object values.
        // #9023 deliberately keeps class-bearing calls at their source, where
        // the receiver import is available; do not require the old localizer
        // strategy merely because it also avoided the dangling receiver.
        let mut source = Module::new("/accessor.js");
        source.imports.push(perry_hir::Import {
            source: "/state.js".to_string(),
            specifiers: vec![ImportSpecifier::Named {
                imported: "Settings".to_string(),
                local: "Registry".to_string(),
            }],
            is_native: false,
            module_kind: ModuleKind::NativeCompiled,
            resolved_path: Some("/state.js".to_string()),
            type_only: false,
            runtime_erased: false,
            is_dynamic: false,
            is_deferred: false,
            is_dynamic_target: false,
            is_deferred_require: false,
            is_adopted_require: false,
        });
        let mut root = function(
            1,
            vec![Stmt::Return(
                Some(Expr::StaticMethodCall {
                    byte_offset: 0,
                    callee_text: None,
                    class_name: "Registry".to_string(),
                    method_name: "of".to_string(),
                    args: vec![Expr::Object(Vec::new())],
                }),
                0,
            )],
        );
        root.name = "store".to_string();
        root.is_exported = true;
        source.functions.push(root);
        source.exported_functions.push(("store".to_string(), 1));
        assert!(gather_cross_module_functions(&source).is_empty());
        assert!(matches!(
            &source.functions[0].body[0],
            Stmt::Return(Some(Expr::StaticMethodCall { class_name, .. }), _)
                if class_name == "Registry"
        ));
    }

    #[test]
    fn cross_module_free_function_cycle_is_rejected() {
        let mut source = Module::new("/src/cycle.ts");
        let call = |id| {
            vec![Stmt::Return(
                Some(Expr::Call {
                    byte_end: 0,
                    callee: Box::new(Expr::FuncRef(id)),
                    args: Vec::new(),
                    type_args: Vec::new(),
                    byte_offset: 0,
                    callee_text: None,
                }),
                0,
            )]
        };
        let mut first = function(1, call(2));
        first.is_exported = true;
        source.functions.extend([first, function(2, call(1))]);
        source.exported_functions.push(("first".to_string(), 1));

        assert!(gather_cross_module_functions(&source).is_empty());
    }

    #[test]
    fn cross_module_free_function_graph_with_shape_barrier_is_rejected() {
        let mut source = Module::new("/src/reshape.ts");
        let mut helper = function(
            1,
            vec![Stmt::Return(
                Some(Expr::Delete(Box::new(Expr::PropertyGet {
                    byte_end: 0,
                    object: Box::new(Expr::LocalGet(10)),
                    property: "removed".to_string(),
                    byte_offset: 0,
                }))),
                0,
            )],
        );
        helper.params.push(Param {
            byte_offset: 0,
            id: 10,
            name: "value".to_string(),
            ty: Type::Any,
            default: None,
            decorators: Vec::new(),
            is_rest: false,
            arguments_object: None,
        });
        let mut root = function(
            2,
            vec![Stmt::Return(
                Some(Expr::Call {
                    byte_end: 0,
                    callee: Box::new(Expr::FuncRef(1)),
                    args: vec![Expr::Undefined],
                    type_args: Vec::new(),
                    byte_offset: 0,
                    callee_text: None,
                }),
                0,
            )],
        );
        root.name = "reshape".to_string();
        root.is_exported = true;
        source.functions.extend([helper, root]);
        source.exported_functions.push(("reshape".to_string(), 2));

        let mut barrier_free = source.clone();
        barrier_free.functions[0].body = vec![Stmt::Return(
            Some(Expr::PropertyGet {
                byte_end: 0,
                object: Box::new(Expr::LocalGet(10)),
                property: "removed".to_string(),
                byte_offset: 0,
            }),
            0,
        )];
        assert!(
            gather_cross_module_functions(&barrier_free).contains_key("reshape"),
            "the helper graph must otherwise be eligible for localization"
        );
        assert!(
            gather_cross_module_functions(&source).is_empty(),
            "a transitive shape barrier must keep the helper graph outlined"
        );
    }

    #[test]
    fn cross_module_imported_class_dependencies_stay_in_the_source_module() {
        for (specifier, class_name) in [
            (
                ImportSpecifier::Named {
                    imported: "Bag".into(),
                    local: "ImportedBag".into(),
                },
                "ImportedBag",
            ),
            (
                ImportSpecifier::Default {
                    local: "ImportedBag".into(),
                },
                "ImportedBag",
            ),
            (
                ImportSpecifier::Namespace {
                    local: "bags".into(),
                },
                "bags.Bag",
            ),
        ] {
            let mut source = Module::new("/src/helpers.ts");
            source.imports.push(perry_hir::Import {
                source: "./bag".into(),
                specifiers: vec![specifier],
                is_native: false,
                module_kind: ModuleKind::NativeCompiled,
                resolved_path: Some("/src/bag.ts".into()),
                type_only: false,
                runtime_erased: false,
                is_dynamic: false,
                is_deferred: false,
                is_dynamic_target: false,
                is_deferred_require: false,
                is_adopted_require: false,
            });
            let mut factory = function(1, vec![anon_new(class_name)]);
            factory.name = "make".into();
            factory.is_exported = true;
            source.functions.push(factory.clone());
            source.exported_functions.push(("make".into(), 1));

            // There is no class declaration in this module: the old local-only
            // dependency census admitted the imported constructor.
            assert!(
                gather_cross_module_functions(&source).is_empty(),
                "{class_name}"
            );

            let mut builder = anon_class(2, "Builder");
            builder.is_exported = true;
            builder.methods.push(factory);
            source.classes.push(builder);
            assert!(
                gather_cross_module_methods(&source).is_empty(),
                "{class_name}"
            );
            assert!(
                gather_cross_module_methods_with_extern_imports(&source).is_empty(),
                "{class_name}"
            );

            let Stmt::Expr(constructor) = anon_new(class_name) else {
                unreachable!()
            };
            source.functions[0].body = vec![Stmt::Return(Some(Expr::LocalGet(1)), 0)];
            source.functions[0].params.push(Param {
                byte_offset: 0,
                id: 1,
                name: "value".into(),
                ty: Type::Any,
                default: Some(constructor),
                decorators: Vec::new(),
                is_rest: false,
                arguments_object: None,
            });
            assert!(
                gather_cross_module_functions(&source).is_empty(),
                "default {class_name}"
            );

            // Importing a class must not disable unrelated helper inlining.
            source.functions[0].params[0].default = Some(Expr::Integer(7));
            assert!(
                gather_cross_module_functions(&source).contains_key("make"),
                "independent {class_name}"
            );
        }
    }

    #[test]
    fn cross_module_free_function_with_module_local_is_rejected() {
        let mut source = Module::new("/src/constants.ts");
        let mut reads_module_binding = function(1, vec![Stmt::Return(Some(Expr::LocalGet(99)), 0)]);
        reads_module_binding.name = "withinLimit".to_string();
        reads_module_binding.is_exported = true;
        source.functions.push(reads_module_binding);
        source
            .exported_functions
            .push(("withinLimit".to_string(), 1));

        assert!(gather_cross_module_functions(&source).is_empty());
    }

    #[test]
    fn cross_module_enum_members_stay_in_the_source_module() {
        let enum_member = Expr::EnumMember {
            enum_name: "CharacterCode".to_string(),
            member_name: "Lt".to_string(),
        };

        let mut source = Module::new("/src/utils.ts");
        let mut helper = function(1, vec![Stmt::Return(Some(enum_member.clone()), 0)]);
        helper.name = "isHtml".to_string();
        helper.is_exported = true;
        source.functions.push(helper.clone());
        source
            .exported_functions
            .push(("isHtml".to_string(), helper.id));

        assert!(
            gather_cross_module_functions(&source).is_empty(),
            "free functions that depend on a source enum must remain outlined"
        );

        let mut class = anon_class(2, "Probe");
        class.is_exported = true;
        class.methods.push(helper);
        source.classes.push(class);

        assert!(
            gather_cross_module_methods(&source).is_empty(),
            "strict method harvesting must reject source enum references"
        );
        assert!(
            gather_cross_module_methods_with_extern_imports(&source).is_empty(),
            "extern-aware method harvesting must reject source enum references"
        );
    }

    #[test]
    fn cross_module_free_function_with_dynamic_require_is_rejected() {
        let mut source = Module::new("/src/package/index.ts");
        let mut loads_relative_module = function(
            1,
            vec![Stmt::Return(
                Some(Expr::DynamicImport {
                    paths: vec!["./alpha".to_string()],
                    arg: Box::new(Expr::String("./alpha".to_string())),
                    options: None,
                    byte_offset: 0,
                    deferred_error: None,
                    synchronous: true,
                    deferred: false,
                }),
                0,
            )],
        );
        loads_relative_module.name = "loadAlpha".to_string();
        loads_relative_module.is_exported = true;
        source.functions.push(loads_relative_module);
        source.exported_functions.push(("loadAlpha".to_string(), 1));

        assert!(gather_cross_module_functions(&source).is_empty());
    }

    #[test]
    fn cross_module_free_function_with_worker_target_is_rejected() {
        let mut source = Module::new("/src/package/index.ts");
        let mut starts_relative_worker = function(
            1,
            vec![Stmt::Return(
                Some(Expr::WorkerNew {
                    partial: false,
                    paths: vec!["./worker.ts".to_string()],
                    filename: Box::new(Expr::String("./worker.ts".to_string())),
                    options: None,
                    is_eval: false,
                }),
                0,
            )],
        );
        starts_relative_worker.name = "startWorker".to_string();
        starts_relative_worker.is_exported = true;
        source.functions.push(starts_relative_worker);
        source
            .exported_functions
            .push(("startWorker".to_string(), 1));

        assert!(gather_cross_module_functions(&source).is_empty());
    }

    #[test]
    fn cross_module_runtime_import_does_not_reuse_type_only_import() {
        let mut root = function(
            1,
            vec![Stmt::Return(
                Some(Expr::Call {
                    byte_end: 0,
                    callee: Box::new(Expr::ExternFuncRef {
                        name: "sourcePredicate".to_string(),
                        param_types: Vec::new(),
                        return_type: Type::Any,
                    }),
                    args: Vec::new(),
                    type_args: Vec::new(),
                    byte_offset: 0,
                    callee_text: None,
                }),
                0,
            )],
        );
        root.name = "operation".to_string();
        let candidate = FunctionCandidate {
            source_module: "source".into(),
            native_function_kinds: HashMap::new(),
            native_function_sources: HashMap::new(),
            source_texts: HashMap::new(),
            root_id: 1,
            functions: vec![root],
            required_extern_imports: vec![RequiredExternImport {
                local: "sourcePredicate".to_string(),
                imported: "predicate".to_string(),
                origin: ImportOrigin::new("./predicate", "/src/predicate.ts"),
            }],
        };

        let mut destination = Module::new("/src/main.ts");
        destination.imports.push(perry_hir::Import {
            source: "./ops".to_string(),
            specifiers: vec![ImportSpecifier::Named {
                imported: "operation".to_string(),
                local: "runOperation".to_string(),
            }],
            is_native: false,
            module_kind: ModuleKind::NativeCompiled,
            resolved_path: Some("/src/ops.ts".to_string()),
            type_only: false,
            runtime_erased: false,
            is_dynamic: false,
            is_deferred: false,
            is_dynamic_target: false,
            is_deferred_require: false,
            is_adopted_require: false,
        });
        destination.imports.push(perry_hir::Import {
            source: "./predicate".to_string(),
            specifiers: vec![ImportSpecifier::Named {
                imported: "Predicate".to_string(),
                local: "Predicate".to_string(),
            }],
            is_native: false,
            module_kind: ModuleKind::NativeCompiled,
            resolved_path: Some("/src/predicate.ts".to_string()),
            type_only: true,
            runtime_erased: false,
            is_dynamic: false,
            is_deferred: false,
            is_dynamic_target: false,
            is_deferred_require: false,
            is_adopted_require: false,
        });
        let mut candidates = HashMap::new();
        candidates.insert(
            ("/src/ops.ts".to_string(), "operation".to_string()),
            candidate,
        );

        cross_module::localize_cross_module_functions(&mut destination, &candidates);

        let predicate_imports: Vec<_> = destination
            .imports
            .iter()
            .filter(|import| import.resolved_path.as_deref() == Some("/src/predicate.ts"))
            .collect();
        assert_eq!(predicate_imports.len(), 2);
        assert!(predicate_imports.iter().any(|import| import.type_only
            && import.specifiers.len() == 1
            && matches!(
                &import.specifiers[0],
                ImportSpecifier::Named { imported, local }
                    if imported == "Predicate" && local == "Predicate"
            )));
        assert!(predicate_imports.iter().any(|import| !import.type_only
            && import.specifiers.iter().any(|specifier| {
                matches!(specifier, ImportSpecifier::Named { imported, .. } if imported == "predicate")
            })));
    }

    #[test]
    fn cross_module_runtime_import_does_not_reuse_runtime_erased_import() {
        let mut root = function(
            1,
            vec![Stmt::Return(
                Some(Expr::Call {
                    byte_end: 0,
                    callee: Box::new(Expr::ExternFuncRef {
                        name: "sourcePredicate".to_string(),
                        param_types: Vec::new(),
                        return_type: Type::Any,
                    }),
                    args: Vec::new(),
                    type_args: Vec::new(),
                    byte_offset: 0,
                    callee_text: None,
                }),
                0,
            )],
        );
        root.name = "operation".to_string();
        let candidate = FunctionCandidate {
            source_module: "source".into(),
            native_function_kinds: HashMap::new(),
            native_function_sources: HashMap::new(),
            source_texts: HashMap::new(),
            root_id: 1,
            functions: vec![root],
            required_extern_imports: vec![RequiredExternImport {
                local: "sourcePredicate".to_string(),
                imported: "predicate".to_string(),
                origin: ImportOrigin::new("./predicate", "/src/predicate.ts"),
            }],
        };

        let mut destination = Module::new("/src/main.ts");
        destination.imports.push(perry_hir::Import {
            source: "./ops".to_string(),
            specifiers: vec![ImportSpecifier::Named {
                imported: "operation".to_string(),
                local: "runOperation".to_string(),
            }],
            is_native: false,
            module_kind: ModuleKind::NativeCompiled,
            resolved_path: Some("/src/ops.ts".to_string()),
            type_only: false,
            runtime_erased: false,
            is_dynamic: false,
            is_deferred: false,
            is_dynamic_target: false,
            is_deferred_require: false,
            is_adopted_require: false,
        });
        destination.imports.push(perry_hir::Import {
            source: "./predicate".to_string(),
            specifiers: vec![ImportSpecifier::Named {
                imported: "Predicate".to_string(),
                local: "Predicate".to_string(),
            }],
            is_native: false,
            module_kind: ModuleKind::NativeCompiled,
            resolved_path: Some("/src/predicate.ts".to_string()),
            type_only: false,
            runtime_erased: true,
            is_dynamic: false,
            is_deferred: false,
            is_dynamic_target: false,
            is_deferred_require: false,
            is_adopted_require: false,
        });
        let mut candidates = HashMap::new();
        candidates.insert(
            ("/src/ops.ts".to_string(), "operation".to_string()),
            candidate,
        );

        cross_module::localize_cross_module_functions(&mut destination, &candidates);

        let predicate_imports: Vec<_> = destination
            .imports
            .iter()
            .filter(|import| import.resolved_path.as_deref() == Some("/src/predicate.ts"))
            .collect();
        assert_eq!(predicate_imports.len(), 2);
        assert!(predicate_imports.iter().any(|import| import.runtime_erased
            && import.specifiers.len() == 1
            && matches!(
                &import.specifiers[0],
                ImportSpecifier::Named { imported, local }
                    if imported == "Predicate" && local == "Predicate"
            )));
        assert!(predicate_imports.iter().any(|import| !import.runtime_erased
            && import.specifiers.iter().any(|specifier| {
                matches!(specifier, ImportSpecifier::Named { imported, .. } if imported == "predicate")
            })));
    }

    #[test]
    fn inlines_record_call_hidden_by_destructure_coercion() {
        let record = |value| Expr::New {
            byte_end: 0,
            class_name: "__AnonShape_result".to_string(),
            args: vec![Expr::Integer(value)],
            type_args: Vec::new(),
            byte_offset: 0,
            cap_args_appended: 0,
        };
        let mut resolver = function(
            1,
            vec![
                Stmt::If {
                    condition: Expr::Bool(false),
                    then_branch: vec![Stmt::Return(Some(record(1)), 0)],
                    else_branch: None,
                },
                Stmt::Return(Some(record(2)), 0),
            ],
        );
        resolver.name = "resolve".to_string();

        let wrapped_call = Expr::NativeMethodCall {
            byte_offset: 0,
            module: "__perry_runtime".to_string(),
            class_name: None,
            object: None,
            method: "requireObjectCoercible".to_string(),
            args: vec![
                Expr::Call {
                    byte_end: 0,
                    callee: Box::new(Expr::FuncRef(1)),
                    args: Vec::new(),
                    type_args: Vec::new(),
                    byte_offset: 0,
                    callee_text: None,
                },
                Expr::Number(10.0),
            ],
        };
        let mut method_body = vec![Stmt::Expr(Expr::Integer(0)); MAX_INLINE_STMTS + 1];
        method_body.push(Stmt::Let {
            lexical: false,
            byte_offset: 0,
            id: 1,
            name: "__destruct_1".to_string(),
            ty: Type::Any,
            mutable: false,
            init: Some(wrapped_call),
        });
        let mut method = function(2, method_body);
        method.name = "consume".to_string();
        let mut class = anon_class(1, "Consumer");
        class.methods.push(method);
        let mut module = Module::new("destructure-inline.ts");
        module.functions.push(resolver);
        module.classes.push(class);

        inline_functions(
            &mut module,
            &HashMap::new(),
            &HashMap::new(),
            &HashMap::new(),
            &HashMap::new(),
        );

        let dump = format!("{:?}", module.classes[0].methods[0].body);
        assert!(!dump.contains("requireObjectCoercible"), "{dump}");
        assert!(!dump.contains("FuncRef(1)"), "{dump}");
        assert!(dump.contains("DoWhile"), "{dump}");
    }

    #[test]
    fn candidate_method_still_inlines_standalone_record_helper() {
        let record = |value| Expr::New {
            byte_end: 0,
            class_name: "__AnonShape_result".to_string(),
            args: vec![Expr::Integer(value)],
            type_args: Vec::new(),
            byte_offset: 0,
            cap_args_appended: 0,
        };
        let mut resolver = function(
            1,
            vec![
                Stmt::If {
                    condition: Expr::Bool(false),
                    then_branch: vec![Stmt::Return(Some(record(1)), 0)],
                    else_branch: None,
                },
                Stmt::Return(Some(record(2)), 0),
            ],
        );
        resolver.name = "resolve".to_string();

        let mut method = function(
            2,
            vec![
                Stmt::Let {
                    lexical: false,
                    byte_offset: 0,
                    id: 10,
                    name: "result".to_string(),
                    ty: Type::Any,
                    mutable: false,
                    init: Some(Expr::Call {
                        byte_end: 0,
                        callee: Box::new(Expr::FuncRef(1)),
                        args: Vec::new(),
                        type_args: Vec::new(),
                        byte_offset: 0,
                        callee_text: None,
                    }),
                },
                Stmt::Return(
                    Some(Expr::PropertyGet {
                        byte_end: 0,
                        object: Box::new(Expr::LocalGet(10)),
                        property: "type".to_string(),
                        byte_offset: 0,
                    }),
                    0,
                ),
            ],
        );
        method.name = "exists".to_string();
        assert!(is_inlinable_method(&method));

        let mut class = anon_class(1, "Store");
        class.methods.push(method);
        let mut module = Module::new("candidate-method-helper.ts");
        module.functions.push(resolver);
        module.classes.push(class);

        inline_functions(
            &mut module,
            &HashMap::new(),
            &HashMap::new(),
            &HashMap::new(),
            &HashMap::new(),
        );

        let dump = format!("{:?}", module.classes[0].methods[0].body);
        assert!(!dump.contains("FuncRef(1)"), "{dump}");
        assert!(dump.contains("DoWhile"), "{dump}");
    }

    #[test]
    fn inlined_body_local_keeps_its_source_span() {
        let original_id = 7;
        let span = perry_hir::LocalSourceSpan { start: 30, end: 35 };
        let body = vec![
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: original_id,
                name: "boxed".into(),
                ty: Type::Any,
                mutable: false,
                init: Some(Expr::Object(Vec::new())),
            },
            Stmt::Return(Some(Expr::LocalGet(original_id)), 0),
        ];
        let mut module = Module::new("inline-spans.ts");
        module.functions.push(function(1, body));
        module.init.push(Stmt::Expr(Expr::Call {
            byte_end: 0,
            callee: Box::new(Expr::FuncRef(1)),
            args: Vec::new(),
            type_args: Vec::new(),
            byte_offset: 0,
            callee_text: None,
        }));
        module.local_source_spans.insert(original_id, span);

        inline_functions(
            &mut module,
            &HashMap::new(),
            &HashMap::new(),
            &HashMap::new(),
            &HashMap::new(),
        );

        let cloned_id = module
            .init
            .iter()
            .find_map(|stmt| match stmt {
                Stmt::Let { id, name, .. } if name == "boxed" => Some(*id),
                _ => None,
            })
            .expect("the function body should be inlined into module init");
        assert_ne!(cloned_id, original_id);
        assert_eq!(module.local_source_spans.get(&cloned_id), Some(&span));
    }
}
