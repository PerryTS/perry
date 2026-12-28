//! The argument view of a native method body.
//!
//! A compiled call hands its arguments over in a plain stack buffer that the
//! collector neither scans nor rewrites. A body that converts argument 0
//! (`ToIntegerOrInfinity` runs a `valueOf`) and then reads argument 1 out of
//! that buffer, or out of any copy of it, reads where the argument was before
//! the collection the conversion ran. [`RootedArgs`] is the argument list
//! without that buffer: every read goes to the handle the collector rewrites,
//! at the moment of the read.

use super::*;

/// The arguments of one native call, rooted in consecutive handles of a
/// [`RuntimeHandleScope`]. `Copy`: passing it on shares the same roots.
#[derive(Clone, Copy)]
pub(crate) struct RootedArgs<'scope> {
    first: usize,
    len: usize,
    stack: StackRef,
    _scope: PhantomData<&'scope RuntimeHandleScope>,
}

impl RuntimeHandleScope {
    /// Root a call's arguments. Call it at the entry, before anything that
    /// can collect: `values` is read here and never again.
    #[inline]
    pub(crate) fn root_args<'scope>(&'scope self, values: &[f64]) -> RootedArgs<'scope> {
        let first = self.stack.len();
        #[cfg(test)]
        sabotage::record(first, values);
        for &value in values {
            self.root_nanbox_f64(value);
        }
        RootedArgs {
            first,
            len: values.len(),
            stack: self.stack,
            _scope: PhantomData,
        }
    }

    /// [`Self::root_args`] on the buffer a call hands over.
    ///
    /// # Safety
    /// `args_ptr` names `args_len` values, or is null.
    #[inline]
    pub(crate) unsafe fn root_args_raw(
        &self,
        args_ptr: *const f64,
        args_len: usize,
    ) -> RootedArgs<'_> {
        if args_ptr.is_null() || args_len == 0 {
            return self.root_args(&[]);
        }
        self.root_args(unsafe { std::slice::from_raw_parts(args_ptr, args_len) })
    }

    /// Root `cells` themselves: the collector rewrites them in place, so a
    /// callee that takes the buffer's address also reads current values.
    ///
    /// # Safety
    /// As [`Self::root_nanbox_cell`], for every cell.
    pub(crate) unsafe fn root_arg_cells(
        &self,
        cells: &[std::cell::UnsafeCell<f64>],
    ) -> RootedArgs<'_> {
        let first = self.stack.len();
        for cell in cells {
            unsafe { self.root_nanbox_cell(cell) };
        }
        RootedArgs {
            first,
            len: cells.len(),
            stack: self.stack,
            _scope: PhantomData,
        }
    }
}

impl<'scope> RootedArgs<'scope> {
    #[inline]
    pub(crate) fn len(self) -> usize {
        self.len
    }

    #[inline]
    pub(crate) fn is_empty(self) -> bool {
        self.len == 0
    }

    /// The root of argument `index`, if the call passed one.
    #[inline]
    pub(crate) fn handle(self, index: usize) -> Option<RuntimeHandle<'scope>> {
        (index < self.len).then(|| RuntimeHandle {
            index: self.first + index,
            stack: self.stack,
            _scope: PhantomData,
        })
    }

    /// Argument `index` as it is now. Convert it at once: after anything that
    /// can collect, ask again.
    #[inline]
    pub(crate) fn get(self, index: usize) -> Option<f64> {
        #[cfg(test)]
        if let Some(raw) = sabotage::raw(self.first + index).filter(|_| index < self.len) {
            return Some(raw);
        }
        self.handle(index).map(|handle| handle.get_nanbox_f64())
    }

    #[inline]
    pub(crate) fn first(self) -> Option<f64> {
        self.get(0)
    }

    /// Argument `index` as it is now; a missing argument is `undefined`.
    #[inline]
    pub(crate) fn at(self, index: usize) -> f64 {
        self.get(index)
            .unwrap_or(f64::from_bits(crate::value::TAG_UNDEFINED))
    }

    /// The arguments from `index` on, over the same roots.
    #[inline]
    pub(crate) fn tail(self, index: usize) -> Self {
        let skip = index.min(self.len);
        Self {
            first: self.first + skip,
            len: self.len - skip,
            ..self
        }
    }

    /// The current values, for a callee that roots or stores its arguments
    /// before it can collect (a call, a raw array store).
    pub(crate) fn to_vec(self) -> Vec<f64> {
        (0..self.len).map(|index| self.at(index)).collect()
    }

    /// One handle per argument, for the helpers that take them as a slice.
    pub(crate) fn handles(self) -> Vec<RuntimeHandle<'scope>> {
        (0..self.len)
            .filter_map(|index| self.handle(index))
            .collect()
    }

    /// The view over `handles`, which [`Self::handles`] or
    /// `root_nanbox_f64_slice` made: one per argument, consecutive.
    #[inline]
    pub(crate) fn of(handles: &[RuntimeHandle<'scope>]) -> Self {
        let Some(first) = handles.first() else {
            return Self {
                first: 0,
                len: 0,
                stack: runtime_handle_stack(),
                _scope: PhantomData,
            };
        };
        debug_assert!(
            handles
                .iter()
                .enumerate()
                .all(|(i, h)| h.index == first.index + i)
        );
        Self {
            first: first.index,
            len: handles.len(),
            stack: first.stack,
            _scope: PhantomData,
        }
    }
}

/// The sabotage arm of the tests: while it is on, a view answers the values it
/// was rooted with, which is what a raw argument slice holds.
#[cfg(test)]
pub(crate) mod sabotage {
    use std::cell::RefCell;
    use std::collections::HashMap;

    thread_local! {
        static RAW: RefCell<Option<HashMap<usize, f64>>> = const { RefCell::new(None) };
    }

    pub(crate) struct RawArgsSabotage;

    impl RawArgsSabotage {
        pub(crate) fn on() -> Self {
            RAW.with(|raw| *raw.borrow_mut() = Some(HashMap::new()));
            Self
        }
    }

    impl Drop for RawArgsSabotage {
        fn drop(&mut self) {
            RAW.with(|raw| *raw.borrow_mut() = None);
        }
    }

    pub(super) fn record(first: usize, values: &[f64]) {
        RAW.with(|raw| {
            if let Some(raw) = raw.borrow_mut().as_mut() {
                raw.extend(values.iter().enumerate().map(|(i, v)| (first + i, *v)));
            }
        });
    }

    pub(super) fn raw(index: usize) -> Option<f64> {
        RAW.with(|raw| {
            raw.borrow()
                .as_ref()
                .and_then(|raw| raw.get(&index).copied())
        })
    }
}
