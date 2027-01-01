//! The receivers whose elements are being joined on this thread.
//!
//! `join`, `toString` and `toLocaleString` of an array that is already being
//! joined give an empty string, so an array that contains itself has a string
//! (`a[1] = a; String(a)` is `"1,"`). A receiver is entered before the first
//! element whose conversion can run program code, by the frame that joins it:
//! no other element can reach the receiver again.
//!
//! An entry carries its owner's frame mark, so a caught throw out of an
//! element's conversion drops it ([`crate::exception::marks`]). The collector
//! visits the entries with the other dispatch bindings.
static JOIN_RECEIVERS: crate::exception::marks::CatchStackKey<u64> =
    crate::exception::marks::CatchStackKey::new(|stacks| &stacks.join_receivers);

/// `value` is being joined. The entry of an array that has grown since may
/// name its old head.
#[inline(never)]
pub(super) fn contains(value: f64) -> bool {
    let bits = value.to_bits();
    JOIN_RECEIVERS.with(|receivers| {
        let receivers = receivers.borrow();
        !receivers.is_empty()
            && receivers
                .iter()
                .rev()
                .any(|&entry| entry == bits || super::arrays_share_identity(entry, bits))
    })
}

/// Arrays nested deeper throw the `RangeError` of a full stack. Each level
/// searches the whole list, and the stack alone stops at 65 000 levels where it
/// has 64 MB, after seconds. Node stops before 5 000.
const MAX_DEPTH: usize = 16 * 1024;

/// A receiver entered by the frame that joins it.
pub(super) struct Joining(usize);

impl Joining {
    /// Enter `value`. An array nested in arrays recurses through runtime
    /// frames alone, so the stack is checked here.
    ///
    /// `#[inline(always)]`: the frame mark is the owner's.
    #[inline(always)]
    pub(super) fn enter(value: f64) -> Self {
        Self::check_depth();
        Self::push(crate::exception::frame_mark(), value)
    }

    #[inline(never)]
    fn check_depth() {
        if JOIN_RECEIVERS.with(|receivers| receivers.borrow().len()) >= MAX_DEPTH {
            crate::stack_guard::js_stack_overflow();
        }
    }

    #[inline(never)]
    fn push(mark: usize, value: f64) -> Self {
        crate::stack_guard::check_native_stack();
        JOIN_RECEIVERS.with(|receivers| {
            let mut receivers = receivers.borrow_mut();
            let depth = receivers.len();
            receivers.push(mark, value.to_bits());
            Self(depth)
        })
    }
}

impl Drop for Joining {
    #[inline(never)]
    fn drop(&mut self) {
        JOIN_RECEIVERS.with(|receivers| receivers.borrow_mut().truncate(self.0));
    }
}

pub(crate) fn scan_join_receivers_mut(visitor: &mut crate::gc::RuntimeRootVisitor<'_>) {
    JOIN_RECEIVERS.with(|receivers| {
        for bits in receivers.borrow_mut().iter_mut() {
            visitor.visit_nanbox_u64_slot(bits);
        }
    });
}

/// Landing pad at stack pointer `sp`: drop the joins the throw abandoned.
#[inline(never)]
pub(crate) fn join_receivers_unwind_to(sp: usize) {
    JOIN_RECEIVERS.with(|receivers| {
        receivers.borrow_mut().unwind_to(sp);
    });
}

#[cfg(any(target_os = "wasi", all(test, not(windows))))]
pub(crate) fn join_receivers_restore_depth(depth: usize) {
    JOIN_RECEIVERS.with(|receivers| receivers.borrow_mut().restore_depth(depth));
}

pub(crate) fn join_receivers_check_marks(sp: usize) {
    JOIN_RECEIVERS.with(|receivers| {
        crate::exception::marks::check_marks(receivers.borrow().marks(), sp, "join_receivers")
    });
}

#[cfg(test)]
pub(crate) fn join_receivers_depth() -> usize {
    JOIN_RECEIVERS.with(|receivers| receivers.borrow().len())
}

#[cfg(test)]
pub(crate) fn test_push_catch_join_receiver(mark: usize) {
    JOIN_RECEIVERS.with(|receivers| {
        receivers
            .borrow_mut()
            .push(mark, crate::value::TAG_UNDEFINED)
    });
}
