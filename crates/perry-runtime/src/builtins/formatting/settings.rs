//! The `util.inspect` options of the inspection in progress.

use crate::gc::RuntimeHandleScope;
use std::cell::RefCell;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct InspectSettings {
    /// The depth past which a container shows as `[Object]` / `[Array]`.
    pub(crate) depth: usize,
    pub(crate) show_hidden: bool,
    pub(crate) show_proxy: bool,
    /// Whether an object's `[util.inspect.custom]` method formats it.
    pub(crate) custom_inspect: bool,
    pub(crate) getters: bool,
    pub(crate) sorted: bool,
    pub(crate) compact: bool,
    /// `None`: no `maxArrayLength` was asked for.
    pub(crate) max_array_length: Option<usize>,
    pub(crate) break_length: usize,
    pub(crate) deep_equal_skip_prototype: bool,
}

impl InspectSettings {
    pub(crate) const DEFAULT: Self = Self {
        depth: 2,
        show_hidden: false,
        show_proxy: false,
        custom_inspect: true,
        getters: false,
        sorted: false,
        compact: true,
        max_array_length: None,
        break_length: super::array_layout::BREAK_LENGTH,
        deep_equal_skip_prototype: false,
    };
}

crate::perry_thread_local! {
    /// Each override in force and the handle stack's height when it began.
    static OVERRIDES: RefCell<Vec<(usize, InspectSettings)>> = const { RefCell::new(Vec::new()) };
}

pub(crate) fn inspect_settings() -> InspectSettings {
    OVERRIDES.with(|overrides| {
        let overrides = overrides.borrow();
        overrides
            .last()
            .map_or(InspectSettings::DEFAULT, |&(_, settings)| settings)
    })
}

/// Puts `settings` in force until it drops, or until a throw leaves its frame.
pub(crate) struct InspectSettingsGuard {
    index: usize,
    _root: RuntimeHandleScope,
}

impl InspectSettingsGuard {
    pub(crate) fn new(settings: InspectSettings) -> Self {
        let handles = crate::gc::runtime_handle_stack_len();
        let index = OVERRIDES.with(|overrides| {
            let mut overrides = overrides.borrow_mut();
            overrides.push((handles, settings));
            overrides.len() - 1
        });
        // Keeps the height of any later handler scope above `handles`.
        let root = RuntimeHandleScope::new();
        root.root_nanbox_f64(f64::from_bits(crate::value::TAG_UNDEFINED));
        Self { index, _root: root }
    }
}

impl Drop for InspectSettingsGuard {
    fn drop(&mut self) {
        OVERRIDES.with(|overrides| overrides.borrow_mut().truncate(self.index));
    }
}

/// Landing pad: end the overrides a throw abandoned, whose `drop` never runs.
/// `height` tells them apart as in [`super::retire_inspect_runs`].
pub(crate) fn retire_inspect_settings(height: usize) {
    OVERRIDES.with(|overrides| {
        let mut overrides = overrides.borrow_mut();
        while overrides.last().is_some_and(|&(at, _)| at >= height) {
            overrides.pop();
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A caught throw ends the overrides it left, and only those.
    #[test]
    fn a_landing_pad_restores_the_settings_the_throw_abandoned() {
        let with_depth = |depth| InspectSettings {
            depth,
            ..inspect_settings()
        };
        let abandon = |settings| std::mem::ManuallyDrop::new(InspectSettingsGuard::new(settings));

        let outside = crate::gc::runtime_handle_stack_len();
        let outer = InspectSettingsGuard::new(with_depth(1));

        // The hook of `outer` catches what a nested inspection throws.
        let in_hook = crate::gc::runtime_handle_stack_len();
        abandon(with_depth(5));
        abandon(InspectSettings {
            show_hidden: true,
            ..inspect_settings()
        });
        assert_eq!(inspect_settings().depth, 5);
        crate::gc::runtime_handle_stack_restore_to(in_hook);
        assert_eq!(inspect_settings(), with_depth(1));

        drop(outer);
        assert_eq!(inspect_settings(), InspectSettings::DEFAULT);

        abandon(with_depth(0));
        crate::gc::runtime_handle_stack_restore_to(outside);
        assert_eq!(inspect_settings(), InspectSettings::DEFAULT);
    }
}
