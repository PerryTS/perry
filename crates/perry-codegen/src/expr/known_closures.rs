//! Which closure a binding holds, as far as one body knows it: from the
//! binding's `Let` in this body, or, in a closure body, from the module's
//! immutable closure bindings. The module's rows are looked up when a call
//! asks for one: a closure can see every binding of its enclosing scopes and
//! calls a few of them.

use super::FnCtx;

impl FnCtx<'_> {
    /// The FuncId and the declared parameter count of the closure `id` holds.
    /// A row of the module's map can still need the identity guard
    /// ([`FnCtx::is_guard_free_closure`]).
    pub(crate) fn known_closure(&self, id: u32) -> Option<(u32, usize)> {
        if let (Some(func_id), Some(params)) = (
            self.local_closure_func_ids.get(&id),
            self.local_closure_param_counts.get(&id),
        ) {
            return Some((*func_id, *params));
        }
        let (func_id, params, _) = self.immutable_closure_bindings?.get(&id)?;
        (self.closure_captures.contains_key(&id) || self.module_globals.contains_key(&id))
            .then_some((*func_id, *params))
    }

    /// The closure identity of `id` holds with `FuncRef` strength (#7170 R1's
    /// single-binding fact: one `Let`, never written anywhere, never rebound),
    /// so a call through it needs NO runtime identity guard.
    ///
    /// For CAPTURED bindings only. A capture of a single-binding closure is
    /// boxed by construction when it can be read before its `Let` runs, and the
    /// boxed read throws the TDZ error before the dispatch arm is reached. A
    /// MODULE GLOBAL has no such protection: code running during module init
    /// can call through the binding while the cell still holds the TDZ
    /// sentinel, so globals keep the inline identity probe (whose magic check
    /// fails on the sentinel and falls back to the full dispatcher's correct
    /// error path).
    pub(crate) fn is_guard_free_closure(&self, id: u32) -> bool {
        self.immutable_closure_bindings
            .and_then(|bindings| bindings.get(&id))
            .is_some_and(|(_, _, single_binding)| *single_binding)
            && self.closure_captures.contains_key(&id)
    }
}
