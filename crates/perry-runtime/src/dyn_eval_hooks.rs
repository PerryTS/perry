//! The script evaluator's (`crate::dyn_eval`) touch points in always-live code.
//!
//! The `Function` constructor, dynamic `import()` of a JavaScript `data:` URL,
//! and the GC (a root scanner, the move hook, the dead-owner prune) reach the
//! interpreter. Those callers are live in
//! every program, so they must not name `crate::dyn_eval` directly, or the
//! prebuilt full-feature runtime keeps the interpreter and the JS parser behind
//! it in every binary. They call these forwarders, which reach it only through
//! slots the `dyn-eval` install fills (see `crate::feature_hooks`).
//!
//! The compiler-selected install runs before user code and registers the
//! evaluator's roots for the current agent. Later agents register them through
//! the installed root callback in `gc_init`. Empty slots provide the absence
//! behavior: no function, no scan, no move bookkeeping.

use crate::feature_hooks::Hook;

static FUNCTION_FROM_STRINGS: Hook<fn(&[String]) -> f64> = Hook::empty();
static DATA_URL_IMPORT: Hook<fn(&str) -> Option<f64>> = Hook::empty();

/// `new Function(...params, body)` from strings; `None` without the evaluator.
pub(crate) fn function_from_strings(args: &[String]) -> Option<f64> {
    FUNCTION_FROM_STRINGS.get().map(|f| f(args))
}

/// Dynamic `import()` of a JavaScript `data:` URL; `None` without the
/// evaluator, which leaves the loader's "cannot find module" path.
pub(crate) fn dynamic_import_data_url(specifier: &str) -> Option<f64> {
    DATA_URL_IMPORT.get().and_then(|f| f(specifier))
}

type ConstructDerivedFn = fn(f64, &[f64], f64) -> Option<f64>;
static CONSTRUCT_DERIVED: Hook<ConstructDerivedFn> = Hook::empty();

/// `[[Construct]]` of a derived class the evaluator built; `None` for every
/// other callee.
#[cfg(feature = "dyn-eval")]
pub(crate) fn construct_derived(func: f64, args: &[f64], new_target: f64) -> Option<f64> {
    CONSTRUCT_DERIVED
        .get()
        .and_then(|construct| construct(func, args, new_target))
}

/// Called where the evaluator allocates such a class, so the slot is filled
/// before the first one can be constructed.
#[cfg(feature = "dyn-eval")]
pub(crate) fn install_construct_derived() {
    CONSTRUCT_DERIVED.set(crate::dyn_eval::construct_derived);
}

static FUNCTION_TEXT: Hook<fn(usize) -> Option<String>> = Hook::empty();

/// The source of a function the evaluator made; `None` for every other.
pub(crate) fn function_text(closure: usize) -> Option<String> {
    FUNCTION_TEXT.get().and_then(|text| text(closure))
}

/// The `dyn-eval` install: the only writer of the two slots above that carry
/// source text to the evaluator.
#[cfg(feature = "dyn-eval")]
pub(crate) fn install() {
    crate::dyn_eval::install_function_owner_storage();
    fn register_roots() {
        crate::gc::gc_register_mutable_root_scanner_named_once(
            "crate::dyn_eval::scan_dyn_eval_roots_mut",
            crate::dyn_eval::scan_dyn_eval_roots_mut,
        );
    }
    crate::dyn_eval_hook_roots::install(register_roots);
    FUNCTION_TEXT.set(crate::dyn_eval::function_text);
    FUNCTION_FROM_STRINGS.set(crate::dyn_eval::dyn_function_from_strings);
    DATA_URL_IMPORT.set(crate::module_require::dynamic_import_javascript_data_url);
}

pub(crate) use crate::interp_proto_guard::{
    ADDS_ONLY, holder_in_mode, interp_write_is_indirect, interp_write_scope, interp_writes,
    resume_write_target, suspend_write_target, take_interp_callee,
};

#[cfg(feature = "dyn-eval")]
pub(crate) use crate::interp_proto_guard::{
    interp_words_clear, interp_words_restore, interp_words_take, with_interp_callee,
};
