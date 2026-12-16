//! What every dialog does with the values of the program.

use crate::{callback::Callback, js};

/// The labels of a dialog's buttons from an array of strings, or "OK" alone.
pub fn button_labels(buttons: f64) -> Vec<String> {
    let labels = js::read_strings(js::pointer(buttons));
    if labels.is_empty() {
        vec!["OK".to_string()]
    } else {
        labels
    }
}

/// The name a save dialog suggests. An extension alone is no name.
pub fn suggested_name(name: String, extension: &str) -> String {
    let mut name = if name.is_empty() || extension.is_empty() {
        name
    } else {
        format!("{name}.{extension}")
    };
    // GTK aborts on a NUL, and no file system allows one.
    name.retain(|character| character != '\0');
    name
}

/// Give a callback the path the user chose, or an empty string when there is none.
pub fn answer_path(callback: &Callback, path: Option<&str>) {
    callback.call(|| js::string(path.unwrap_or_default()));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dialog_without_labels_has_an_ok_button() {
        assert_eq!(button_labels(0.0), ["OK"]);
        let labels = ["Keep".to_string(), "Delete".to_string()];
        assert_eq!(button_labels(js::strings(&labels)), labels);
        assert_eq!(button_labels(js::strings(&[])), ["OK"]);
    }

    #[test]
    fn the_extension_completes_a_name() {
        let suggested = |name: &str, extension| suggested_name(name.to_string(), extension);
        assert_eq!(suggested("untitled", "txt"), "untitled.txt");
        assert_eq!(suggested("untitled", ""), "untitled");
        assert_eq!(suggested("", "txt"), "");
        assert_eq!(suggested("a\0b", "t\0xt"), "ab.txt");
    }
}
