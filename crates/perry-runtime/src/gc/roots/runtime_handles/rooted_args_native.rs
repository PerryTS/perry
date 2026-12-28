//! The argument view of a native method body, on targets whose collector
//! scans the thread stack.
//!
//! Objects never move, so the argument buffer a call hands over stays right;
//! [`RootedArgs`] is that buffer, borrowed for the scope's lifetime. The
//! buffer itself must be memory the collector scans or that is rooted some
//! other way: a compiled caller's stack buffer, a local array, the cells of a
//! [`RootedSlice`]. A buffer on the Rust heap whose values have no other root
//! goes through `RuntimeHandleScope::root_nanbox_f64_slice` first.

use super::*;

pub(crate) struct RootedArgs<'scope> {
    first: *const u64,
    len: usize,
    _scope: PhantomData<&'scope RuntimeHandleScope>,
}

impl Clone for RootedArgs<'_> {
    #[inline(always)]
    fn clone(&self) -> Self {
        *self
    }
}

impl Copy for RootedArgs<'_> {}

impl RuntimeHandleScope {
    #[inline(always)]
    pub(crate) fn root_args<'scope>(&'scope self, values: &'scope [f64]) -> RootedArgs<'scope> {
        RootedArgs {
            first: values.as_ptr().cast(),
            len: values.len(),
            _scope: PhantomData,
        }
    }

    /// # Safety
    /// `args_ptr` is null or names `args_len` initialized values that stay
    /// allocated for the scope's lifetime.
    #[inline(always)]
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

    /// # Safety
    /// The cells are initialized.
    #[inline(always)]
    pub(crate) unsafe fn root_arg_cells<'scope>(
        &'scope self,
        cells: &'scope [std::cell::UnsafeCell<f64>],
    ) -> RootedArgs<'scope> {
        RootedArgs {
            first: cells.as_ptr().cast(),
            len: cells.len(),
            _scope: PhantomData,
        }
    }
}

impl<'scope> RootedArgs<'scope> {
    #[inline(always)]
    pub(crate) fn len(self) -> usize {
        self.len
    }

    #[inline(always)]
    pub(crate) fn is_empty(self) -> bool {
        self.len == 0
    }

    /// A handle holding argument `index`'s current value (a copy: a `set_*`
    /// on it does not reach the argument buffer).
    #[inline(always)]
    pub(crate) fn handle(self, index: usize) -> Option<RuntimeHandle<'scope>> {
        self.get(index).map(|value| RuntimeHandle {
            word: std::cell::Cell::new(value.to_bits()),
            _scope: PhantomData,
        })
    }

    #[inline(always)]
    pub(crate) fn get(self, index: usize) -> Option<f64> {
        // SAFETY: `first` names `len` initialized words for `'scope`.
        (index < self.len).then(|| f64::from_bits(unsafe { self.first.add(index).read() }))
    }

    #[inline(always)]
    pub(crate) fn first(self) -> Option<f64> {
        self.get(0)
    }

    #[inline(always)]
    pub(crate) fn at(self, index: usize) -> f64 {
        self.get(index)
            .unwrap_or(f64::from_bits(crate::value::TAG_UNDEFINED))
    }

    #[inline(always)]
    pub(crate) fn tail(self, index: usize) -> Self {
        let skip = index.min(self.len);
        Self {
            // SAFETY: skip <= len.
            first: unsafe { self.first.add(skip) },
            len: self.len - skip,
            ..self
        }
    }

    pub(crate) fn to_vec(self) -> Vec<f64> {
        (0..self.len).map(|index| self.at(index)).collect()
    }

    /// The arguments as handles, each rooted in its own stable cell.
    pub(crate) fn handles(self) -> RootedSlice<'scope> {
        RootedSlice::of_words((0..self.len).map(|index| self.at(index).to_bits()))
    }

    /// The view over handles that live in one slice (`RootedSlice`, a local
    /// array): reads see a later `set_*` on those handles.
    #[inline(always)]
    pub(crate) fn of(handles: &'scope [RuntimeHandle<'scope>]) -> Self {
        Self {
            first: handles.as_ptr().cast(),
            len: handles.len(),
            _scope: PhantomData,
        }
    }
}
