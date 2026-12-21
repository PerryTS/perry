//! What a program accepts in a drop and offers in a drag. A backend keys both by the number it
//! knows a widget by: its handle, or the address of its native view.

use std::cell::RefCell;
use std::collections::HashMap;

use crate::callback::Callback;
use crate::js;

/// What came in a drop.
#[derive(Default)]
pub struct Dropped {
    pub text: Option<String>,
    /// Absolute paths.
    pub files: Vec<String>,
    pub urls: Vec<String>,
}

impl Dropped {
    /// `{ text?, files?, urls? }`, without what was not dropped.
    pub fn to_js(&self) -> f64 {
        let text = || js::string(self.text.as_deref().unwrap_or_default());
        let files = || js::strings(&self.files);
        let urls = || js::strings(&self.urls);
        let mut fields: Vec<(&str, &dyn Fn() -> f64)> = Vec::new();
        if self.text.is_some() {
            fields.push(("text", &text));
        }
        if !self.files.is_empty() {
            fields.push(("files", &files));
        }
        if !self.urls.is_empty() {
            fields.push(("urls", &urls));
        }
        js::object(&fields)
    }
}

#[derive(Clone, Copy)]
pub enum Offer {
    Text,
    /// An absolute path.
    File,
    Url,
}

/// What goes out in a drag.
#[derive(Debug, Default, PartialEq)]
pub struct Dragged {
    pub text: Option<String>,
    pub file: Option<String>,
    pub url: Option<String>,
}

thread_local! {
    static DROPS: RefCell<HashMap<i64, Callback>> = RefCell::default();
    static OFFERS: RefCell<HashMap<i64, [Option<Callback>; 3]>> = RefCell::default();
}

/// Set the callback of the drops on a widget. `true` when it had none, so that the backend starts
/// to accept them.
pub fn accept(widget: i64, callback: f64) -> bool {
    let callback = Callback::new(callback);
    let previous = DROPS.with_borrow_mut(|drops| drops.insert(widget, callback));
    previous.is_none()
}

/// What gets the drops of a widget. A drop that arrives later can keep it.
pub fn accepted(widget: i64) -> Option<Callback> {
    DROPS.with_borrow(|drops| drops.get(&widget).cloned())
}

pub fn deliver(widget: i64, dropped: &Dropped) {
    if let Some(callback) = accepted(widget) {
        callback.call(|| dropped.to_js());
    }
}

/// Set the function that gives a part of what a drag of the widget carries. `true` when the
/// widget offered nothing, so that the backend starts to watch for drags.
pub fn offer(widget: i64, offer: Offer, provider: f64) -> bool {
    let provider = Callback::new(provider);
    OFFERS.with_borrow_mut(|offers| {
        let first = !offers.contains_key(&widget);
        offers.entry(widget).or_default()[offer as usize] = Some(provider);
        first
    })
}

/// Forget a widget that goes away, whose number the system can give to a new one.
pub fn release(widget: i64) {
    refuse(widget);
    let _ = OFFERS.try_with(|offers| offers.borrow_mut().remove(&widget));
}

/// Forget what gets the drops of a widget, so that the next `accept` starts again.
pub fn refuse(widget: i64) {
    // A view can go away with its thread, after this table.
    let _ = DROPS.try_with(|drops| drops.borrow_mut().remove(&widget));
}

pub fn is_source(widget: i64) -> bool {
    OFFERS.with_borrow(|offers| offers.contains_key(&widget))
}

/// Ask the program what a drag that begins now carries. `None` when that is nothing.
pub fn dragged(widget: i64) -> Option<Dragged> {
    let providers = OFFERS.with_borrow(|offers| offers.get(&widget).cloned())?;
    let [text, file, url] = providers.map(|provider| provider.and_then(|p| p.call_for_string()));
    let dragged = Dragged { text, file, url };
    (dragged != Dragged::default()).then_some(dragged)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_widget_starts_once_and_takes_the_last_callback() {
        assert!(accepted(1).is_none());
        assert!(accept(1, 0.0));
        assert!(!accept(1, 0.0));
        assert!(accepted(1).is_some());

        assert!(!is_source(1));
        assert!(offer(1, Offer::Text, 0.0));
        assert!(!offer(1, Offer::Url, 0.0));
        assert!(is_source(1));

        release(1);
        assert!(!is_source(1));
        assert!(accept(1, 0.0));
    }

    #[test]
    fn a_drag_without_a_payload_does_not_start() {
        assert_eq!(dragged(1), None);
        offer(1, Offer::File, 0.0);
        assert_eq!(dragged(1), None);
    }
}
