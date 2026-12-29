//! The `util.inspect` options of the inspection in progress.

use super::frame_stack::{Frame, FrameStack};
use std::cell::RefCell;

/// The `getters` option: the getters that an inspection runs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Getters {
    None,
    All,
    /// `'get'`: those of a property without a setter.
    WithoutSetter,
    /// `'set'`: those of a property with a setter too.
    WithSetter,
}

impl Getters {
    /// Node compares with `true`, `'get'` and `'set'`: any other value, a
    /// truthy one too, runs none.
    pub(crate) fn from_option(value: f64) -> Self {
        let value_js = crate::value::JSValue::from_bits(value.to_bits());
        if value_js.is_bool() && value_js.as_bool() {
            return Self::All;
        }
        if !value_js.is_any_string() {
            return Self::None;
        }
        match crate::value::boxed_text::get_string_content(value).as_str() {
            "get" => Self::WithoutSetter,
            "set" => Self::WithSetter,
            _ => Self::None,
        }
    }

    /// The option value that names this mode.
    pub(super) fn to_option(self) -> f64 {
        let name = match self {
            Self::None => return super::hook_arguments::boolean(false),
            Self::All => return super::hook_arguments::boolean(true),
            Self::WithoutSetter => "get",
            Self::WithSetter => "set",
        };
        let name = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
        crate::value::js_nanbox_string(name as i64)
    }

    pub(super) fn runs(self, has_setter: bool) -> bool {
        match self {
            Self::None => false,
            Self::All => true,
            Self::WithoutSetter => !has_setter,
            Self::WithSetter => has_setter,
        }
    }
}

/// The `sorted` option: the order of an object's entries.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Sorted {
    No,
    /// That of the entries' text, as `Array.prototype.sort` compares it.
    ByText,
    /// That of the program's comparison function, which the options hold.
    ByFunction,
}

impl Sorted {
    pub(crate) fn from_option(value: f64) -> Self {
        if crate::value::js_is_truthy(value) == 0 {
            Self::No
        } else if value.to_bits() == crate::value::TAG_TRUE {
            Self::ByText
        } else {
            Self::ByFunction
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct InspectSettings {
    /// The depth past which a container shows as `[Object]` / `[Array]`:
    /// [`past_depth`]. Below 0 that is the value inspected itself.
    pub(crate) depth: isize,
    pub(crate) show_hidden: bool,
    pub(crate) show_proxy: bool,
    /// Whether an object's `[util.inspect.custom]` method formats it.
    pub(crate) custom_inspect: bool,
    pub(crate) getters: Getters,
    pub(crate) sorted: Sorted,
    pub(crate) compact: bool,
    /// `compact: true`, not the default of 3: the width of a line is that of
    /// the entries alone.
    pub(crate) is_compact_true: bool,
    /// `None`: no `maxArrayLength` was asked for. Read it with
    /// [`max_array_length`].
    pub(crate) max_array_length: Option<usize>,
    /// `None`: no `breakLength` was asked for. Read it with [`break_length`].
    pub(crate) break_length: Option<usize>,
    pub(crate) colors: bool,
}

impl InspectSettings {
    /// A `break_length` that keeps any container on one line, however many
    /// entries it has.
    pub(crate) const ONE_LINE: usize = usize::MAX;
    /// A length of NaN, or an explicit undefined: no text or count exceeds it.
    /// It also gives an Array no columns, and as `maxArrayLength` none of its
    /// elements.
    pub(crate) const NOT_A_NUMBER: usize = usize::MAX - 1;

    /// The option value of a length.
    pub(super) fn length_value(length: usize) -> f64 {
        match length {
            usize::MAX => f64::INFINITY,
            Self::NOT_A_NUMBER => f64::NAN,
            length => length as f64,
        }
    }

    pub(crate) const DEFAULT: Self = Self {
        depth: 2,
        show_hidden: false,
        show_proxy: false,
        custom_inspect: true,
        getters: Getters::None,
        sorted: Sorted::No,
        compact: true,
        is_compact_true: false,
        max_array_length: None,
        break_length: None,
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

/// Whether a container inside `depth` others is only named.
pub(super) fn past_depth(depth: usize) -> bool {
    depth as isize > inspect_settings().depth
}

/// How many items of an Array, a typed array, a Map or a Set are shown.
pub(super) fn max_array_length() -> usize {
    inspect_settings().max_array_length.unwrap_or(100)
}

/// The width a container or a string may take on one line.
pub(super) fn break_length() -> usize {
    let length = inspect_settings().break_length;
    length.unwrap_or(super::array_layout::BREAK_LENGTH)
}

/// Puts the lengths of `inspect.defaultOptions` in force for one top-level
/// value, where no option gives them. As Node, which reads them once for each
/// value: a hook that changes them does not change the rest of that value.
/// `None` when there is nothing to put, as while no program has read them.
pub(super) fn begin_default_lengths() -> Option<InspectSettingsGuard> {
    let defaults = crate::object::util_inspect_default_options_if_made()?;
    let settings = inspect_settings();
    if settings.max_array_length.is_some() && settings.break_length.is_some() {
        return None;
    }
    let max_array_length = settings.max_array_length;
    let break_length = settings.break_length;
    let settings = InspectSettings {
        max_array_length: max_array_length.or_else(|| length_option(defaults, "maxArrayLength")),
        break_length: break_length.or_else(|| length_option(defaults, "breakLength")),
        ..settings
    };
    Some(InspectSettingsGuard::with_options(settings, user_options()))
}

/// The `maxArrayLength` or `breakLength` of `options`: `usize::MAX` when there
/// is no limit, which `maxArrayLength` can also say with null.
pub(crate) fn length_option(options: f64, name: &str) -> Option<usize> {
    // The entry that holds it in `inspect.defaultOptions`, which every value
    // printed after `util.inspect` was read looks at.
    let near = if name == "breakLength" { 7 } else { 5 };
    // SAFETY: the reader checks the kind of `options`.
    let value = unsafe { crate::builtins::console::decode_option_near(options, name, near) }?;
    let value = crate::value::JSValue::from_bits(value.to_bits());
    if value.is_null() && name == "maxArrayLength" {
        return Some(usize::MAX);
    }
    if value.is_undefined() {
        return Some(InspectSettings::NOT_A_NUMBER);
    }
    // Node compares and computes with what the program wrote.
    let length = if value.is_number() {
        value.as_number()
    } else if value.is_any_string() || value.is_bool() || value.is_null() {
        crate::builtins::numbers::number_of_primitive(f64::from_bits(value.bits()))
    } else {
        return None;
    };
    if length.is_nan() {
        return Some(InspectSettings::NOT_A_NUMBER);
    }
    // The cast saturates: a negative length is 0, Infinity is `usize::MAX`.
    Some(length as usize)
}

/// Whether the first of `options` that has a `compact` says `true`.
pub(crate) fn is_compact_true(options: &[f64]) -> bool {
    let compact = options.iter().find_map(|options| {
        // SAFETY: the reader checks the kind of `options`.
        unsafe { crate::builtins::console::decode_dir_option(*options, "compact") }
    });
    compact.is_some_and(|compact| compact.to_bits() == crate::value::TAG_TRUE)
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
