//! The `colors` option of `util.inspect`: each leaf of the output goes through
//! `inspect.styles`, and the layout measures the text without its codes.

use super::inspect_settings;
use crate::object_value_doors::object_door;
use std::borrow::Cow;

/// `text` as the inspection in progress prints a value of the kind `flavour`
/// (a key of `inspect.styles`). A style of the program may run its code and
/// collect, so the caller holds no raw heap address over this.
pub(super) fn styled(text: impl Into<String>, flavour: &str) -> String {
    let text = text.into();
    if !inspect_settings().colors {
        return text;
    }
    // Only an options object asks for colours, so a program without objects has none.
    match object_door!(STYLIZE_TEXT, super::hook_arguments::stylize_text) {
        Some(stylize) => stylize(&text, flavour),
        None => text,
    }
}

/// `[name]` as Node prints what it does not expand.
pub(super) fn special(text: impl Into<String>) -> String {
    styled(text, "special")
}

/// `text` as its length counts for the layout.
pub(super) fn uncoloured(text: &str) -> Cow<'_, str> {
    if !text.contains('\x1b') || !inspect_settings().colors {
        return Cow::Borrowed(text);
    }
    // Node's `removeColors`: `ESC [`, one or two digits, `m`.
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('\x1b') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let bytes = rest.as_bytes();
        let digits = bytes
            .iter()
            .skip(2)
            .take(2)
            .take_while(|b| b.is_ascii_digit())
            .count();
        let end = 2 + digits;
        if bytes.get(1) == Some(&b'[') && digits > 0 && bytes.get(end) == Some(&b'm') {
            rest = &rest[end + 1..];
        } else {
            out.push('\x1b');
            rest = &rest[1..];
        }
    }
    out.push_str(rest);
    Cow::Owned(out)
}

#[cfg(test)]
mod tests {
    use super::super::{InspectSettings, InspectSettingsGuard};
    use super::*;

    #[test]
    fn codes_do_not_count_for_the_layout() {
        let coloured = "[ \x1b[33m1\x1b[39m, \x1b[1mnull\x1b[22m ]";
        assert_eq!(uncoloured(coloured), coloured);
        let _colors = InspectSettingsGuard::new(InspectSettings {
            colors: true,
            ..InspectSettings::DEFAULT
        });
        assert_eq!(uncoloured(coloured), "[ 1, null ]");
        for other in ["\x1b", "\x1b[m", "\x1b[333m", "a\x1b[3", "é\x1bé"] {
            assert_eq!(uncoloured(other), other);
        }
    }

    #[test]
    fn a_coloured_value_keeps_its_layout() {
        let print = |value: f64| super::super::format_jsvalue(value, 0);
        let array = crate::array::js_array_alloc(8);
        let array = (0..8).fold(array, |array, n| {
            crate::array::js_array_push_f64(array, f64::from(n))
        });
        let scope = crate::gc::RuntimeHandleScope::new();
        let array = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(array as i64));
        let plain = print(array.get_nanbox_f64());
        assert!(plain.contains('\n') && !plain.contains('\x1b'), "{plain}");
        let _colors = InspectSettingsGuard::new(InspectSettings {
            colors: true,
            ..InspectSettings::DEFAULT
        });
        assert_eq!(print(1.0), "\x1b[33m1\x1b[39m");
        let coloured = print(array.get_nanbox_f64());
        assert_eq!(coloured.matches("\x1b[33m").count(), 8, "{coloured}");
        assert_eq!(uncoloured(&coloured), plain);
    }
}
