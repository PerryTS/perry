//! Callbacks a backend keeps past the call that gave them.

use crate::js;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

thread_local! {
    static HELD: RefCell<(u64, HashMap<u64, f64>)> = RefCell::default();
}

pub(crate) fn scan_gc_roots(visitor: &mut perry_ffi::GcRootVisitor<'_>) {
    HELD.with_borrow_mut(|(_, held)| {
        for callback in held.values_mut() {
            visitor.visit_nanbox_f64_slot(callback);
        }
    });
}

/// A callback that stays alive, and follows its closure when the GC moves it, until its last
/// clone drops. A widget or an event handler owns one instead of the bits of the closure.
#[derive(Clone)]
pub struct Callback(Rc<Slot>);

struct Slot(u64);

impl Callback {
    pub fn new(callback: f64) -> Self {
        crate::ensure_gc_scanner_registered();
        HELD.with_borrow_mut(|(last, held)| {
            *last += 1;
            held.insert(*last, callback);
            Self(Rc::new(Slot(*last)))
        })
    }

    fn value(&self) -> f64 {
        HELD.with_borrow(|(_, held)| held.get(&self.0 .0).copied())
            .unwrap_or_default()
    }

    /// Call it with the value `argument` builds, when the program gave a callback.
    pub fn call(&self, argument: impl FnOnce() -> f64) {
        js::call(self.value(), argument);
    }

    /// Call it with the values `arguments` builds, as `js::call_with` does.
    pub fn call_with<const N: usize>(&self, arguments: impl FnOnce() -> [f64; N]) -> Option<f64> {
        js::call_with(self.value(), arguments)
    }

    /// What it returns, as `js::call_for_string` says.
    pub fn call_for_string(&self) -> Option<String> {
        js::call_for_string(self.value())
    }

    /// Call it without arguments, when the program gave a callback.
    pub fn run(&self) {
        js::run(self.value());
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        let _ = HELD.try_with(|held| held.borrow_mut().1.remove(&self.0));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_callback_is_held_until_its_value_drops() {
        let held = || HELD.with_borrow(|(_, held)| held.values().copied().collect::<Vec<_>>());
        let first = Callback::new(1.0);
        let second = Callback::new(2.0);
        drop(first.clone());
        assert_eq!(held().len(), 2);
        drop(first);
        assert_eq!(held(), [2.0]);
        drop(second);
        assert!(held().is_empty());
    }
}
