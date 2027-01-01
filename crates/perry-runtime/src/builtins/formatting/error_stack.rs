//! Node's `formatError` for an Error whose `stack` the program wrote, defined
//! or deleted: that text is what prints.

use super::settings::{InspectSettings, InspectSettingsGuard, inspect_settings, user_options};
use super::{format_jsvalue_for_json, jsvalue_string_content};
use crate::gc::{RuntimeHandle, RuntimeHandleScope};
use crate::value::JSValue;

/// What prints before the properties of such an Error.
pub(super) struct WrittenStack {
    pub(super) text: String,
    /// `message` and `name` print as properties too: the text does not hold them.
    pub(super) shows_message: bool,
    pub(super) shows_name: bool,
    /// Only the tag of the Error could be read: Node lists no more than the
    /// properties of any object.
    pub(super) is_tag_only: bool,
}

impl WrittenStack {
    pub(super) fn hides(&self, key: &str) -> bool {
        match key {
            "stack" => !self.is_tag_only,
            "message" => !self.shows_message,
            "name" => !self.shows_name,
            _ => false,
        }
    }
}

/// Whether Node lists the `errors` of `error` also when they are not enumerable:
/// they are an Array. Their getter runs, so ask before any property is read.
pub(super) fn lists_errors(error: &RuntimeHandle<'_>) -> bool {
    let is_array = |errors| {
        // A revoked Proxy throws.
        let is_array = crate::exception::catch_js_throw(|| crate::array::js_array_is_array(errors));
        is_array.is_ok_and(|is_array| crate::value::js_is_truthy(is_array) != 0)
    };
    read(error, "errors").is_some_and(is_array)
}

/// `error[key]`, `None` when its getter throws.
fn read(error: &RuntimeHandle<'_>, key: &str) -> Option<f64> {
    crate::exception::catch_js_throw(|| {
        let _own_settings = InspectSettingsGuard::for_program_code();
        let scope = RuntimeHandleScope::new();
        let key = scope.root_nanbox_f64(crate::value::boxed_text::create_string_f64(key));
        // SAFETY: both are rooted.
        unsafe {
            crate::object::js_object_get_property_key(error.get_nanbox_f64(), key.get_nanbox_f64())
        }
    })
    .ok()
}

/// `String(value)`, `None` when it throws.
fn to_text(value: f64) -> Option<String> {
    // SAFETY: reads the header of a live value.
    if unsafe { crate::symbol::js_is_symbol(value) } != 0 {
        return None;
    }
    let text = crate::exception::catch_js_throw(|| {
        let _own_settings = InspectSettingsGuard::for_program_code();
        crate::value::js_nanbox_string(crate::builtins::js_string_coerce(value) as i64)
    });
    text.ok().and_then(jsvalue_string_content)
}

/// `Error.prototype.toString`, `None` when it throws.
fn error_to_text(error: &RuntimeHandle<'_>) -> Option<String> {
    let text_or = |key, absent: &str| match read(error, key)? {
        value if JSValue::from_bits(value.to_bits()).is_undefined() => Some(absent.to_string()),
        value => to_text(value),
    };
    // The getter of `name` can change `message`.
    let name = text_or("name", "Error")?;
    let message = text_or("message", "")?;
    Some(match (name.as_str(), message.as_str()) {
        (_, "") => name,
        ("", _) => message,
        _ => format!("{name}: {message}"),
    })
}

/// The `Symbol.toStringTag` of `error` when no listed property shows it.
pub(super) fn shown_tag(error: &RuntimeHandle<'_>) -> Option<String> {
    let symbol = crate::symbol::well_known_symbol_if_cached("toStringTag");
    if symbol.is_null() {
        return None;
    }
    let symbol = crate::value::js_nanbox_pointer(symbol as i64);
    let tag = crate::exception::catch_js_throw(|| {
        let _own_settings = InspectSettingsGuard::for_program_code();
        // SAFETY: `error` is rooted, a well-known symbol does not move.
        unsafe { crate::symbol::js_object_get_symbol_property(error.get_nanbox_f64(), symbol) }
    });
    let tag = tag.ok().filter(|tag| crate::validators::is_string(*tag));
    let tag = tag.and_then(jsvalue_string_content)?;
    // SAFETY: as above.
    let is_listed =
        unsafe { crate::object::own_property_is_enumerable(error.get_nanbox_f64(), symbol) };
    (!tag.is_empty() && !is_listed).then_some(tag)
}

/// The `stack` of `error` where it is no string: Node formats it with no
/// nesting count, which never fits a container on one line and has no depth
/// limit, but below the containers that are open. `None` when an inspect hook
/// throws.
fn nested_value(stack: f64, depth: usize) -> Option<String> {
    let outer = inspect_settings();
    let settings = InspectSettings {
        // `compact: true` counts no nesting.
        compact: outer.is_compact_true,
        // Past the hard limit of the formatters.
        depth: 100,
        ..inspect_settings()
    };
    let _settings = InspectSettingsGuard::with_options(settings, user_options());
    let open = super::circular::open_count();
    let shown = crate::exception::catch_js_throw(|| format_jsvalue_for_json(stack, depth + 2));
    let Ok(shown) = shown else {
        super::circular::abandon_above(open);
        return None;
    };
    // The lines carry the indentation of `error`, and the containers around
    // it add theirs again: Node prints both.
    let indentation = super::array_layout::indentation_for_depth(depth + 2);
    Some(shown.replace('\n', &format!("\n{}", " ".repeat(indentation))))
}

/// `class_name` is the name of the Error's class. The caller asks only once
/// the `stack` is not the one its construction captured.
pub(super) fn written_stack(
    error: &RuntimeHandle<'_>,
    class_name: &str,
    depth: usize,
) -> WrittenStack {
    let scope = RuntimeHandleScope::new();
    let undefined = f64::from_bits(crate::value::TAG_UNDEFINED);
    let root = |key| {
        let value = read(error, key);
        (
            scope.root_nanbox_f64(value.unwrap_or(undefined)),
            value.is_none(),
        )
    };
    let (stack, _) = root("stack");
    let text = if crate::value::js_is_truthy(stack.get_nanbox_f64()) == 0 {
        error_to_text(error)
    } else if let Some(text) = jsvalue_string_content(stack.get_nanbox_f64()) {
        Some(text)
    } else {
        nested_value(stack.get_nanbox_f64(), depth).and_then(|shown| {
            error_to_text(error).map(|headline| format!("{headline}\n    {shown}"))
        })
    };
    let Some(stack) = text else {
        return WrittenStack {
            text: "[object Error]".to_string(),
            shows_message: true,
            shows_name: true,
            is_tag_only: true,
        };
    };
    let (message, message_throws) = root("message");
    let (name, name_throws) = root("name");
    let message = jsvalue_string_content(message.get_nanbox_f64());
    let name_text = jsvalue_string_content(name.get_nanbox_f64());
    let missing = |text: &Option<String>| text.as_ref().is_some_and(|text| !stack.contains(text));
    let shows_message = message_throws || missing(&message);
    let shows_name = name_throws || missing(&name_text);

    let tag = shown_tag(error);
    let prefix = match &tag {
        Some(tag) if tag != class_name => format!("{class_name} [{tag}]"),
        _ => class_name.to_string(),
    };
    let name_value = JSValue::from_bits(name.get_nanbox_u64());
    let stack = match name_text {
        Some(name) => improve(stack, &prefix, &name),
        None if name_value.is_undefined() || name_value.is_null() => {
            improve(stack, &prefix, "Error")
        }
        // A name that is no string gets the prefix where the text holds it.
        None => match to_text(name.get_nanbox_f64()) {
            Some(name) => stack.replacen(&name, &format!("{name} [{prefix}]"), 1),
            None => stack,
        },
    };
    let after_message = message
        .filter(|message| !message.is_empty())
        .and_then(|message| Some((stack.find(&message)?, message.len())))
        .map_or(0, |(at, len)| if at == 0 { 0 } else { at + len });
    WrittenStack {
        text: if stack[after_message..].contains("\n    at") {
            stack
        } else {
            format!("[{stack}]")
        },
        shows_message,
        shows_name,
        is_tag_only: false,
    }
}

/// Node's `improveStack`: a stack that starts with the name of a builtin class
/// gets `prefix`, the name of the Error's own.
fn improve(stack: String, prefix: &str, name: &str) -> String {
    let Some(rest) = stack.strip_prefix(name) else {
        return stack;
    };
    let is_regular = name.ends_with("Error") && (rest.is_empty() || rest.starts_with([':', '\n']));
    if !is_regular || name == prefix {
        stack
    } else if prefix.contains(name) {
        format!("{prefix}{rest}")
    } else {
        format!("{prefix} [{name}]{rest}")
    }
}

#[cfg(test)]
mod tests {
    use super::improve;

    #[test]
    fn a_stack_takes_the_name_of_the_constructor() {
        let improved = |constructor, name| improve("Error: m\n    at f".into(), constructor, name);
        assert_eq!(improved("Error", "Error"), "Error: m\n    at f");
        assert_eq!(improved("MyError", "Error"), "MyError: m\n    at f");
        assert_eq!(improved("My", "Error"), "My [Error]: m\n    at f");
        assert_eq!(improved("My", "My"), "Error: m\n    at f");
        assert_eq!(improve("Errors".into(), "My", "Error"), "Errors");
    }
}
