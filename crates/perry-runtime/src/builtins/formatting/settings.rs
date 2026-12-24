//! The `util.inspect` options of the inspection in progress.

use super::frame_stack::{Frame, FrameStack};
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
    pub(crate) colors: bool,
}

impl InspectSettings {
    /// A `break_length` that keeps any container on one line, however many
    /// entries it has.
    pub(crate) const ONE_LINE: usize = usize::MAX;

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
        colors: false,
    };
}

crate::perry_thread_local! {
    /// The overrides in force.
    static OVERRIDES: RefCell<FrameStack<InspectSettings>> =
        const { RefCell::new(FrameStack::new()) };
}

pub(crate) fn inspect_settings() -> InspectSettings {
    OVERRIDES.with(|overrides| {
        let overrides = overrides.borrow();
        overrides
            .last()
            .copied()
            .unwrap_or(InspectSettings::DEFAULT)
    })
}

/// The options object of the inspection in progress, or undefined.
pub(super) fn user_options() -> f64 {
    OVERRIDES.with(|overrides| overrides.borrow().last_root())
}

/// Puts `settings` in force until it drops, or until a throw leaves its frame.
pub(crate) struct InspectSettingsGuard(Frame);

impl InspectSettingsGuard {
    pub(crate) fn new(settings: InspectSettings) -> Self {
        Self::with_options(settings, f64::from_bits(crate::value::TAG_UNDEFINED))
    }

    /// `options`: the program's own options object, which an inspect hook gets
    /// a copy of.
    pub(crate) fn with_options(settings: InspectSettings, options: f64) -> Self {
        Self(OVERRIDES.with(|overrides| overrides.borrow_mut().begin(settings, options)))
    }

    /// For program code the formatter calls: what it prints itself does not
    /// follow the inspection in progress.
    pub(crate) fn for_program_code() -> Self {
        Self::new(InspectSettings::DEFAULT)
    }
}

impl Drop for InspectSettingsGuard {
    fn drop(&mut self) {
        OVERRIDES.with(|overrides| overrides.borrow_mut().end(&self.0));
    }
}

/// Landing pad: end the overrides a throw abandoned, whose `drop` never runs.
pub(crate) fn retire_inspect_settings(height: usize) {
    OVERRIDES.with(|overrides| overrides.borrow_mut().retire(height));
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
