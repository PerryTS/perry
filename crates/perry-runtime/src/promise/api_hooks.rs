//! The `Promise` constructor's surface: combinators, capability records,
//! executors, resolving functions and `finally`. perry installs it unless the
//! program can hold no promise (`optimized_libs::features`). The microtask
//! loop, which timers and `queueMicrotask` share, is always linked.

use super::Promise;
use super::spec_combinators::{Capability, CombinatorKind};
use crate::closure::{ClosureHeader, JsThis};
use crate::feature_hooks::Hook;

type Resolving = (*mut ClosureHeader, *mut ClosureHeader);
type Reaction = extern "C" fn(*const ClosureHeader, JsThis, f64) -> f64;

pub(super) static RUN_COMBINATOR: Hook<fn(CombinatorKind, f64, f64) -> f64> = Hook::empty();
pub(super) static NEW_CAPABILITY: Hook<fn(f64) -> Capability> = Hook::empty();
pub(super) type ExecuteExecutorFn = fn(f64, f64, bool, bool) -> *mut Promise;
pub(super) static EXECUTE_EXECUTOR: Hook<ExecuteExecutorFn> = Hook::empty();
pub(super) static RESOLVING_FUNCTIONS: Hook<fn(*mut Promise) -> Resolving> = Hook::empty();
pub(super) static RESOLVE_ASSIMILATING: Hook<fn(*mut Promise, f64)> = Hook::empty();
pub(super) static FINALLY_FULFILL: Hook<Reaction> = Hook::empty();
pub(super) static FINALLY_REJECT: Hook<Reaction> = Hook::empty();

type InstallStatics = fn(&mut crate::object::global_this::ConstructorStatics);

static CONSTRUCT: Hook<fn(&[f64]) -> f64> = Hook::empty();
static STATICS: Hook<InstallStatics> = Hook::empty();
static PROTOTYPE: Hook<fn(*mut crate::object::ObjectHeader)> = Hook::empty();
type ArrayFromAsyncFn = fn(f64, f64, f64, f64) -> f64;
static ARRAY_FROM_ASYNC: Hook<ArrayFromAsyncFn> = Hook::empty();
pub(crate) type UnbornMethodFn = fn(f64, &str, &[f64]) -> Option<f64>;
/// `checked_dispatch::call_unborn_method`.
pub(crate) static UNBORN_METHOD: Hook<UnbornMethodFn> = Hook::empty();

/// `new P(executor)` where `P` holds the `Promise` constructor.
pub(crate) fn construct(args: &[f64]) -> f64 {
    CONSTRUCT.installed()(args)
}

/// Fills in `Promise`'s statics. Without the install nothing can read them.
pub(crate) fn install_statics(statics: &mut crate::object::global_this::ConstructorStatics) {
    if let Some(install) = STATICS.get() {
        install(statics);
    }
}

/// Fills in `Promise.prototype`. Without the install nothing can read it.
pub(crate) fn install_prototype(prototype: *mut crate::object::ObjectHeader) {
    if let Some(install) = PROTOTYPE.get() {
        install(prototype);
    }
}

pub(crate) fn array_from_async() -> fn(f64, f64, f64, f64) -> f64 {
    ARRAY_FROM_ASYNC.installed()
}

fn construct_installed(args: &[f64]) -> f64 {
    let executor = args
        .first()
        .copied()
        .unwrap_or_else(|| f64::from_bits(crate::value::TAG_UNDEFINED));
    let bits = executor.to_bits();
    let executor = if (bits & crate::value::TAG_MASK) == crate::value::POINTER_TAG {
        (bits & crate::value::POINTER_MASK) as *const ClosureHeader
    } else {
        // `js_promise_new_with_executor` throws the TypeError for a
        // non-callable executor.
        std::ptr::null()
    };
    let promise = super::js_promise_new_with_executor(executor);
    crate::value::js_nanbox_pointer(promise as i64)
}

pub(crate) fn install() {
    crate::perry_install_once!({
        RUN_COMBINATOR.set(super::spec_combinators::run_installed_combinator);
        NEW_CAPABILITY.set(super::spec_combinators::installed_promise_capability);
        EXECUTE_EXECUTOR.set(super::combinators::execute_installed_executor);
        RESOLVING_FUNCTIONS.set(super::combinators::make_installed_resolving_functions);
        RESOLVE_ASSIMILATING.set(super::assimilate::promise_resolve_installed);
        FINALLY_FULFILL.set(super::then::finally_fulfill_installed);
        FINALLY_REJECT.set(super::then::finally_reject_installed);
        CONSTRUCT.set(construct_installed);
        STATICS.set(crate::object::global_this::install_promise_statics);
        PROTOTYPE.set(crate::object::global_this::install_promise_prototype);
        ARRAY_FROM_ASYNC.set(super::async_step::array_from_async_full);
        UNBORN_METHOD.set(super::checked_dispatch::call_unborn_method);
        crate::object::global_this::install_async_generator_requests();
    });
}
