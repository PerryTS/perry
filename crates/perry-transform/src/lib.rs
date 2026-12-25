//! IR Transformations for Perry
//!
//! This crate contains transformation passes that run on the HIR:
//! - Closure conversion
//! - Async/await lowering
//! - Optimization passes (function inlining)
//! - i18n string localization

mod aggregate_scalar;
mod arg_read_order;
mod async_generator_return;
pub mod async_to_generator;
mod class_field_push;
mod closure_local_inline;
mod counted_while;
mod crypto_hash_chain;
pub mod deforest;
pub mod effects;
mod field_forward;
mod field_push_local_bind;
pub mod finally_inline;
pub mod generator;
mod guard_bind;
pub mod i18n;
mod immutable_numeric_arrays;
pub mod inline;
pub mod install_paths;
mod local_copies;
mod local_occurrences;
pub mod module_const_fold;
pub mod prop_cse;
mod prototype_birth;
mod regex_projection;
mod scoped_copies;
mod source_spans;
pub mod state_desugar;
pub mod static_write_keys;
mod suspending_iife;
mod suspension_order;
pub mod unroll;

// Re-export main transformation functions
pub use async_to_generator::transform_async_to_generator;
mod async_module;
pub use async_module::lower_async_module_body;
pub use finally_inline::inline_finally_into_returns;
pub use generator::{transform_generators, transform_generators_without_private_frames};
pub use i18n::{apply_i18n, I18nDiagnostic, I18nStringTable};
pub use inline::{
    gather_cross_module_anon_classes, gather_cross_module_functions, gather_cross_module_methods,
    gather_cross_module_methods_with_extern_imports, inline_functions, FunctionCandidate,
    MethodCandidate, RequiredExternImport,
};
pub use suspension_order::{assigned_exports, set_imported_names, ImportedName};
pub use unroll::unroll_static_loops;

/// Post-inline HIR cleanups, in the one order that works for both.
///
/// [`unroll_static_loops`] and [`prop_cse::run`] share their ordering
/// constraint, so the driver runs them through a single entry point rather
/// than repeating the constraint at each call site:
///
/// * **After the inliner** — both want the inlined callee bodies. The unroller
///   gets their loops; `prop_cse` gets the guard chains an inlined body
///   contributes, and the copies the unroller then makes.
/// * **Before the async/generator transforms** — those rewrite control flow
///   into state-machine shapes the unroll match no longer recognizes, and they
///   box every body local into a shared mutable `Any` cell, which would turn a
///   hoisted `const` into one more boxed cell instead of a register.
///   (`prop_cse` skips async/generator bodies for exactly that reason; keeping
///   the order here stops the two facts from drifting apart.)
pub fn post_inline_cleanups(module: &mut perry_hir::Module) {
    unroll_static_loops(module);
    aggregate_scalar::run(module);
    closure_local_inline::run(module);
    field_push_local_bind::run(module);
    class_field_push::run(module);
    prop_cse::run(module);
    // Let the shape-specific passes consume their bindings first, then remove
    // plain copies before codegen attaches string-sharing and root barriers.
    local_copies::run(module);
    // The same fold where control flow is involved: an inlined call in a loop
    // leaves a copy of each argument behind.
    scoped_copies::run(module);
    // On the folded names: a value stored into a field of a local object is
    // what later reads of that field give back.
    field_forward::run(module);
    prototype_birth::run(module);
    // #11516: after the copy cleanup (an alias it folds is one less escape)
    // and before the async/generator transforms (which box locals and split
    // expressions at `await`).
    crypto_hash_chain::run(module);
    regex_projection::run(module);
    // Last: the loop spelling codegen's loop tiers match. After the unroller,
    // which must see the source's own `for` loops only.
    counted_while::run(module);
    // After the copy folds (a guard that tests a copy of a difference is the
    // guard of the difference only then) and after the loops have their
    // final spelling: it adds one statement to a body's own list.
    guard_bind::run(module);
}

mod native_function_provenance;
