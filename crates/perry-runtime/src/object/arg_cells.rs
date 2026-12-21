//! The method tower's own copy of a call's arguments, in cells the collector
//! rewrites (`RuntimeHandleScope::root_arg_cells`).

use std::cell::UnsafeCell;

pub(crate) struct ArgCells(Vec<UnsafeCell<f64>>);

impl ArgCells {
    /// # Safety
    /// `args_ptr` names `args_len` values, or is null.
    pub(crate) unsafe fn copy(args_ptr: *const f64, args_len: usize) -> Self {
        if args_ptr.is_null() || args_len == 0 {
            return Self(Vec::new());
        }
        let values = unsafe { std::slice::from_raw_parts(args_ptr, args_len) };
        Self(values.iter().map(|&value| UnsafeCell::new(value)).collect())
    }

    pub(crate) fn cells(&self) -> &[UnsafeCell<f64>] {
        &self.0
    }

    pub(crate) fn len(&self) -> usize {
        self.0.len()
    }

    /// The buffer for a callee with the raw `(args_ptr, args_len)` signature;
    /// null for a call without arguments.
    pub(crate) fn as_ptr(&self) -> *const f64 {
        match self.0.first() {
            Some(cell) => cell.get(),
            None => std::ptr::null(),
        }
    }
}
