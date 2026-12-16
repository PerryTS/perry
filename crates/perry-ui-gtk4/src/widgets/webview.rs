//! WebView on WebKitGTK 6.0, mirroring the WKWebView backends: `decide-policy::navigation-action`
//! is the synchronous intercept for `onShouldNavigate` (a `false` return ignores the navigation),
//! `load-changed` fires `onLoaded` on `Finished`, and `load-failed` fires `onError`.

use gtk4::prelude::*;
use perry_ui::{callback::Callback, js, webview};
use std::cell::RefCell;
use std::collections::HashMap;
use webkit6::prelude::*;

thread_local! {
    static WEBVIEWS: RefCell<HashMap<i64, webkit6::WebView>> = RefCell::new(HashMap::new());
}

use perry_ffi::copy_string_from_raw as str_from_header;

pub fn create(url_ptr: *const u8, width: f64, height: f64, ephemeral_hint: f64) -> i64 {
    crate::app::ensure_gtk_init();
    let url = unsafe { str_from_header(url_ptr) }.to_string();

    // The NetworkSession cannot be replaced once the WebView exists, so it is chosen here.
    let session = if ephemeral_hint > 0.5 {
        webkit6::NetworkSession::new_ephemeral()
    } else {
        // Persistent under XDG data/cache dirs so cookies survive restarts.
        let mut data = dirs::data_dir().unwrap_or_else(std::env::temp_dir);
        data.push("perry-webview");
        let mut cache = dirs::cache_dir().unwrap_or_else(std::env::temp_dir);
        cache.push("perry-webview");
        let _ = std::fs::create_dir_all(&data);
        let _ = std::fs::create_dir_all(&cache);
        webkit6::NetworkSession::new(
            Some(data.to_string_lossy().as_ref()),
            Some(cache.to_string_lossy().as_ref()),
        )
    };
    let webview = webkit6::WebView::builder()
        .network_session(&session)
        .build();

    if width > 0.0 && height > 0.0 {
        webview.set_size_request(width as i32, height as i32);
    } else {
        webview.set_hexpand(true);
        webview.set_vexpand(true);
    }

    if !url.is_empty() {
        webview.load_uri(&url);
    }

    let widget: gtk4::Widget = webview.clone().upcast();
    let handle = super::register_widget(widget);

    WEBVIEWS.with_borrow_mut(|views| views.insert(handle, webview.clone()));
    install_signal_handlers(handle, &webview);

    handle
}

fn install_signal_handlers(handle: i64, webview: &webkit6::WebView) {
    webview.connect_decide_policy(move |_wv, decision, decision_type| {
        if decision_type != webkit6::PolicyDecisionType::NavigationAction {
            return false; // let WebKit handle it
        }
        let action_decision: &webkit6::NavigationPolicyDecision = match decision.downcast_ref() {
            Some(d) => d,
            None => return false,
        };
        let action = match action_decision.navigation_action() {
            Some(a) => a,
            None => return false,
        };
        let request = match action.request() {
            Some(r) => r,
            None => return false,
        };
        let url = request.uri().map(|u| u.to_string()).unwrap_or_default();

        if !webview::allows(handle, &url) {
            decision.ignore();
            return true;
        }
        false // let WebKit proceed
    });

    webview.connect_load_changed(move |wv, event| {
        if event != webkit6::LoadEvent::Finished {
            return;
        }
        let url = wv.uri().map(|u| u.to_string()).unwrap_or_default();
        webview::loaded(handle, &url);
    });

    // Returning `false` keeps WebKit's default error page.
    webview.connect_load_failed(move |_wv, _event, _failing_uri, error| {
        webview::failed(handle, 0.0, error.message());
        false
    });
}

fn view(handle: i64) -> Option<webkit6::WebView> {
    WEBVIEWS.with_borrow(|views| views.get(&handle).cloned())
}

pub fn load_url(handle: i64, url_ptr: *const u8) {
    let url = unsafe { str_from_header(url_ptr) };
    if url.is_empty() {
        return;
    }
    if let Some(webview) = view(handle) {
        webview.load_uri(&url);
    }
}

pub fn reload(handle: i64) {
    if let Some(webview) = view(handle) {
        webview.reload();
    }
}

pub fn go_back(handle: i64) {
    if let Some(webview) = view(handle) {
        webview.go_back();
    }
}

pub fn go_forward(handle: i64) {
    if let Some(webview) = view(handle) {
        webview.go_forward();
    }
}

pub fn can_go_back(handle: i64) -> i64 {
    view(handle).is_some_and(|webview| webview.can_go_back()) as i64
}

/// Async JS evaluate via WebKit's `evaluate_javascript`. The result is
/// stringified via `JSCValue::to_string`; if the script throws or
/// returns null/undefined, the empty string is delivered.
pub fn evaluate_js(handle: i64, js_ptr: *const u8, callback: f64) {
    let script = unsafe { str_from_header(js_ptr) };
    let callback = Callback::new(callback);
    let Some(webview) = view(handle) else {
        return;
    };

    let cancellable: Option<&gtk4::gio::Cancellable> = None;
    webview.evaluate_javascript(&script, None, None, cancellable, move |result| {
        let s = match result {
            Ok(value) => value.to_string(),
            Err(_) => String::new(),
        };
        callback.call(|| js::string(&s));
    });
}

pub fn clear_cookies(handle: i64) {
    let session = view(handle).and_then(|webview| webview.network_session());
    if let Some(data) = session.and_then(|session| session.website_data_manager()) {
        let since_the_beginning = gtk4::glib::TimeSpan(0);
        let cancellable: Option<&gtk4::gio::Cancellable> = None;
        data.clear(
            webkit6::WebsiteDataTypes::ALL,
            since_the_beginning,
            cancellable,
            |_| {},
        );
    }
}

pub fn set_user_agent(handle: i64, ua_ptr: *const u8) {
    let ua = unsafe { str_from_header(ua_ptr) }.to_string();
    let settings = view(handle).and_then(|view| webkit6::prelude::WebViewExt::settings(&view));
    if let Some(settings) = settings {
        settings.set_user_agent(Some(&ua));
    }
}

pub fn set_ephemeral(_handle: i64, _ephemeral: i64) {
    // The NetworkSession is fixed at construction (same limitation as the Windows backend).
}
