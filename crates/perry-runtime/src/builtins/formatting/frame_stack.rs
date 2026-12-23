//! Per-frame state that a JS throw must also end: it runs no `drop`.

use crate::gc::RuntimeHandleScope;

/// Each entry with the handle stack's height when it began.
pub(super) struct FrameStack<T>(Vec<(usize, T)>);

/// What the frame of an entry keeps until it leaves the entry.
pub(super) struct Frame {
    pub(super) index: usize,
    _root: RuntimeHandleScope,
}

impl<T> FrameStack<T> {
    pub(super) const fn new() -> Self {
        Self(Vec::new())
    }

    /// Opens `entry`. The handle that roots `root` keeps the height of any
    /// later handler scope above the entry's own.
    pub(super) fn begin(&mut self, entry: T, root: f64) -> Frame {
        let index = self.0.len();
        self.0.push((crate::gc::runtime_handle_stack_len(), entry));
        let scope = RuntimeHandleScope::new();
        scope.root_nanbox_f64(root);
        Frame {
            index,
            _root: scope,
        }
    }

    /// Opens an entry no frame owns: the next landing pad retires it.
    pub(super) fn begin_unowned(&mut self, entry: T) {
        self.0.push((usize::MAX, entry));
    }

    /// Ends the entry of `frame` and those above it.
    pub(super) fn end(&mut self, frame: &Frame) {
        self.0.truncate(frame.index);
    }

    /// Landing pad: end the entries a throw abandoned. The pad cuts the handle
    /// stack to `height`; an entry still in progress holds the handle `begin`
    /// pushed, so it began below that.
    pub(super) fn retire(&mut self, height: usize) {
        while self.0.last().is_some_and(|&(at, _)| at >= height) {
            self.0.pop();
        }
    }

    pub(super) fn last(&self) -> Option<&T> {
        self.0.last().map(|(_, entry)| entry)
    }

    /// The value the last entry's frame roots; undefined without an owned one.
    pub(super) fn last_root(&self) -> f64 {
        let at = self.0.last().map_or(usize::MAX, |&(at, _)| at);
        crate::gc::runtime_handle_nanbox(at)
            .unwrap_or_else(|| f64::from_bits(crate::value::TAG_UNDEFINED))
    }

    pub(super) fn last_mut(&mut self) -> Option<&mut T> {
        self.0.last_mut().map(|(_, entry)| entry)
    }

    pub(super) fn iter_mut(&mut self) -> impl Iterator<Item = &mut T> {
        self.0.iter_mut().map(|(_, entry)| entry)
    }

    #[cfg(test)]
    pub(super) fn iter(&self) -> impl Iterator<Item = &T> {
        self.0.iter().map(|(_, entry)| entry)
    }
}
