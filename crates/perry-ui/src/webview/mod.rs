//! What a program sets on a `WebView`: the hosts that it may visit, and its callbacks.

mod allowlist;

use crate::callback::Callback;
use crate::js;
use std::cell::RefCell;
use std::collections::HashMap;

#[derive(Default)]
struct Page {
    /// Empty allows every host.
    allowed_domains: Vec<String>,
    on_should_navigate: Option<Callback>,
    on_loaded: Option<Callback>,
    on_error: Option<Callback>,
}

thread_local! {
    static PAGES: RefCell<HashMap<i64, Page>> = RefCell::default();
}

/// Replace the hosts with a JS array of strings.
pub fn set_allowed_domains(widget: i64, domains: i64) {
    let domains = js::read_strings(domains);
    update(widget, |page| page.allowed_domains = domains);
}

pub fn set_on_should_navigate(widget: i64, callback: f64) {
    let callback = Callback::new(callback);
    update(widget, |page| page.on_should_navigate = Some(callback));
}

pub fn set_on_loaded(widget: i64, callback: f64) {
    let callback = Callback::new(callback);
    update(widget, |page| page.on_loaded = Some(callback));
}

pub fn set_on_error(widget: i64, callback: f64) {
    let callback = Callback::new(callback);
    update(widget, |page| page.on_error = Some(callback));
}

fn update(widget: i64, change: impl FnOnce(&mut Page)) {
    PAGES.with_borrow_mut(|pages| change(pages.entry(widget).or_default()));
}

/// Whether the web view may go to `url`. The program is only asked about an allowed host.
pub fn allows(widget: i64, url: &str) -> bool {
    let (allowed, callback) = PAGES.with_borrow(|pages| {
        let Some(page) = pages.get(&widget) else {
            return (true, None);
        };
        let allowed = allowlist::navigation_allowed(url, &page.allowed_domains);
        (allowed, page.on_should_navigate.clone())
    });
    allowed && js::accepts(callback.and_then(|callback| callback.call_with(|| [js::string(url)])))
}

/// The web view shows `url`.
pub fn loaded(widget: i64, url: &str) {
    if let Some(callback) = callback(widget, |page| &page.on_loaded) {
        callback.call(|| js::string(url));
    }
}

/// The web view could not show a page. The platform gives the code and the message.
pub fn failed(widget: i64, code: f64, message: &str) {
    if let Some(callback) = callback(widget, |page| &page.on_error) {
        callback.call_with(|| [code, js::string(message)]);
    }
}

fn callback(widget: i64, which: impl Fn(&Page) -> &Option<Callback>) -> Option<Callback> {
    PAGES.with_borrow(|pages| which(pages.get(&widget)?).clone())
}

pub(crate) fn release(widget: i64) {
    PAGES.with_borrow_mut(|pages| pages.remove(&widget));
}
