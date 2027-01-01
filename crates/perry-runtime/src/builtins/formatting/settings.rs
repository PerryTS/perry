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
    pub(crate) max_array_length: Option<f64>,
    /// `None`: no `maxStringLength` was asked for. Read it with
    /// [`max_string_length`].
    pub(crate) max_string_length: Option<f64>,
    /// `None`: no `breakLength` was asked for. Read it with [`break_length`].
    pub(crate) break_length: Option<f64>,
    pub(crate) colors: bool,
}

impl InspectSettings {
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
        max_string_length: None,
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

/// How many items of an Array, a typed array, a Map or a Set are shown: a
/// number as the program wrote it, NaN too.
pub(super) fn max_array_length() -> f64 {
    inspect_settings().max_array_length.unwrap_or(100.0)
}

/// How many UTF-16 units of a string are shown, as [`max_array_length`].
pub(super) fn max_string_length() -> f64 {
    inspect_settings().max_string_length.unwrap_or(10_000.0)
}

/// How many of `len` items are shown, and how many are left. As in Node, a
/// limit with a fraction shows one item more and keeps the fraction in the
/// rest, and NaN ends no walk.
pub(super) fn shown_items(len: usize) -> (usize, f64) {
    let limit = max_array_length();
    if limit.is_nan() {
        return (len, 0.0);
    }
    let limit = limit.clamp(0.0, len as f64);
    (limit.ceil() as usize, len as f64 - limit)
}

/// The width a container or a string may take on one line, as the program wrote
/// it. No width is above NaN, which also gives an Array no columns.
pub(super) fn break_length() -> f64 {
    let length = inspect_settings().break_length;
    length.unwrap_or(super::array_layout::BREAK_LENGTH)
}

pub(super) fn is_too_wide(width: usize) -> bool {
    width as f64 > break_length()
}

/// Puts the lengths of `inspect.defaultOptions` in force for one top-level
/// value, where no option gives them. As Node, which reads them once for each
/// value: a hook that changes them does not change the rest of that value.
/// `None` when there is nothing to put, as while no program has read them.
pub(crate) fn begin_default_lengths() -> Option<InspectSettingsGuard> {
    let defaults = crate::object::util_inspect_default_options_if_made()?;
    let settings = inspect_settings();
    if settings.max_array_length.is_some()
        && settings.max_string_length.is_some()
        && settings.break_length.is_some()
    {
        return None;
    }
    let max_array_length = settings.max_array_length;
    let max_string_length = settings.max_string_length;
    let break_length = settings.break_length;
    let settings = InspectSettings {
        max_array_length: max_array_length.or_else(|| max_array_length_option(defaults)),
        max_string_length: max_string_length.or_else(|| max_string_length_option(defaults)),
        break_length: break_length.or_else(|| break_length_option(defaults)),
        ..settings
    };
    Some(InspectSettingsGuard::with_options(settings, user_options()))
}

/// Puts the lengths in force as if they were asked for: a value inspected
/// below does not read the defaults again.
pub(super) fn keep_lengths() -> InspectSettingsGuard {
    let settings = InspectSettings {
        max_array_length: Some(max_array_length()),
        max_string_length: Some(max_string_length()),
        break_length: Some(break_length()),
        ..inspect_settings()
    };
    InspectSettingsGuard::with_options(settings, user_options())
}

/// The `maxArrayLength` of `options`, infinite for null. An accessor does not
/// run and gives none: [`super::settled_options`] has none left.
pub(crate) fn max_array_length_option(options: f64) -> Option<f64> {
    numeric_option(options, "maxArrayLength", 5)
}

/// The `maxStringLength` of `options`, as [`max_array_length_option`].
pub(crate) fn max_string_length_option(options: f64) -> Option<f64> {
    numeric_option(options, "maxStringLength", 6)
}

/// The `breakLength` of `options`, as [`max_array_length_option`].
pub(crate) fn break_length_option(options: f64) -> Option<f64> {
    numeric_option(options, "breakLength", 7)
}

/// `near`: the entry that holds the option in `inspect.defaultOptions`, which
/// every value printed after `util.inspect` was read looks at.
fn numeric_option(options: f64, name: &str, near: usize) -> Option<f64> {
    // SAFETY: the reader checks the kind of `options`.
    let mut raw = unsafe { crate::builtins::console::decode_option_near(options, name, near) }?;
    if crate::value::JSValue::from_bits(raw.to_bits()).is_number() {
        return Some(crate::value::JSValue::from_bits(raw.to_bits()).as_number());
    }
    let owner = crate::value::js_nanbox_get_pointer(options) as usize;
    if crate::object::get_accessor_descriptor(owner, name).is_some() {
        return None;
    }
    if let Some((_, payload)) = super::boxed_primitives::boxed_primitive_payload(raw) {
        raw = payload;
    }
    let value = crate::value::JSValue::from_bits(raw.to_bits());
    if value.is_null() && name != "breakLength" {
        return Some(f64::INFINITY);
    }
    // Node compares and computes with what the program wrote.
    if value.is_number() {
        Some(value.as_number())
    } else if value.is_undefined() || value.is_null() || value.is_bool() || value.is_any_string() {
        Some(crate::builtins::numbers::number_of_primitive(raw))
    } else {
        None
    }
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
