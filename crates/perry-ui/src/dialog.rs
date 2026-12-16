/// The labels of a dialog's buttons from a JS array, or "OK" alone.
pub fn button_labels(array: i64) -> Vec<String> {
    let labels = crate::js::read_strings(array);
    if labels.is_empty() {
        vec!["OK".to_string()]
    } else {
        labels
    }
}
