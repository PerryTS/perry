//! The `Promise` constructor's surface: combinators, capability records,
//! executors, resolving functions and `finally`. perry installs it unless the
//! program can hold no promise (`optimized_libs::features`). The microtask
//! loop, which timers and `queueMicrotask` share, is always linked.

use super::spec_combinators::{Capability, CombinatorKind};
use super::Promise;
use crate::closure::{ClosureHeader, JsThis};
use crate::feature_hooks::Hook;

type Resolving = (*mut ClosureHeader, *mut ClosureHeader);
type Reaction = extern "C" fn(*const ClosureHeader, JsThis, f64) -> f64;

pub(super) static RUN_COMBINATOR: Hook<fn(CombinatorKind, f64, f64) -> f64> = Hook::empty();
pub(super) static NEW_CAPABILITY: Hook<fn(f64) -> Capability> = Hook::empty();
pub(super) static EXECUTE_EXECUTOR: Hook<fn(f64, f64, bool, bool) -> *mut Promise> = Hook::empty();
pub(super) static RESOLVING_FUNCTIONS: Hook<fn(*mut Promise) -> Resolving> = Hook::empty();
pub(super) static RESOLVE_ASSIMILATING: Hook<fn(*mut Promise, f64)> = Hook::empty();
pub(super) static FINALLY_FULFILL: Hook<Reaction> = Hook::empty();
pub(super) static FINALLY_REJECT: Hook<Reaction> = Hook::empty();

pub(crate) fn install() {
    crate::perry_install_once!({
        RUN_COMBINATOR.set(super::spec_combinators::run_installed_combinator);
        NEW_CAPABILITY.set(super::spec_combinators::installed_promise_capability);
        EXECUTE_EXECUTOR.set(super::combinators::execute_installed_executor);
        RESOLVING_FUNCTIONS.set(super::combinators::make_installed_resolving_functions);
        RESOLVE_ASSIMILATING.set(super::assimilate::promise_resolve_installed);
        FINALLY_FULFILL.set(super::then::finally_fulfill_installed);
        FINALLY_REJECT.set(super::then::finally_reject_installed);
        crate::object::global_this::install_async_generator_requests();
    });
}
