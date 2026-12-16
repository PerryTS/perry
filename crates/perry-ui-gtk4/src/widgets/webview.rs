//! WebView on WebKitGTK 6.0, mirroring the WKWebView backends: `decide-policy::navigation-action`
//! is the synchronous intercept for `onShouldNavigate` (a `false` return ignores the navigation),
//! `load-changed` fires `onLoaded` on `Finished`, and `load-failed` fires `onError`.

use gtk4::prelude::*;
use perry_ui::{callback::Callback, js};
use std::cell::RefCell;
use std::collections::HashMap;
use webkit6::prelude::*;

struct WebViewState {
    webview: webkit6::WebView,
    on_should_navigate: Option<Callback>,
    on_loaded: Option<Callback>,
    on_error: Option<Callback>,
    allowed_domains: Vec<String>,
}

thread_local! {
    static WEBVIEW_STATES: RefCell<HashMap<i64, WebViewState>> = RefCell::new(HashMap::new());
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

    WEBVIEW_STATES.with(|s| {
        s.borrow_mut().insert(
            handle,
            WebViewState {
                webview: webview.clone(),
                on_should_navigate: None,
                on_loaded: None,
                on_error: None,
                allowed_domains: Vec::new(),
            },
        );
    });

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

        let (on_should, allowed) = WEBVIEW_STATES.with(|s| {
            s.borrow()
                .get(&handle)
                .map(|st| (st.on_should_navigate.clone(), st.allowed_domains.clone()))
                .unwrap_or_default()
        });

        if !perry_ui::webview_navigation::navigation_allowed(&url, &allowed) {
            decision.ignore();
            return true;
        }

        let answer = on_should.and_then(|callback| callback.call_with(|| [js::string(&url)]));
        if !js::accepts(answer) {
            decision.ignore();
            return true;
        }
        false // let WebKit proceed
    });

    webview.connect_load_changed(move |wv, event| {
        if event != webkit6::LoadEvent::Finished {
            return;
        }
        let on_loaded = WEBVIEW_STATES.with_borrow(|states| states.get(&handle)?.on_loaded.clone());
        if let Some(on_loaded) = on_loaded {
            let url = wv.uri().map(|u| u.to_string()).unwrap_or_default();
            on_loaded.call(|| js::string(&url));
        }
    });

    // Returning `false` keeps WebKit's default error page.
    webview.connect_load_failed(move |_wv, _event, _failing_uri, error| {
        let on_error = WEBVIEW_STATES.with_borrow(|states| states.get(&handle)?.on_error.clone());
        if let Some(on_error) = on_error {
            on_error.call_with(|| [0.0, js::string(error.message())]);
        }
        false
    });
}

pub fn load_url(handle: i64, url_ptr: *const u8) {
    let url = unsafe { str_from_header(url_ptr) };
    if url.is_empty() {
        return;
    }
    WEBVIEW_STATES.with(|s| {
        if let Some(st) = s.borrow().get(&handle) {
            st.webview.load_uri(&url);
        }
    });
}

pub fn reload(handle: i64) {
    WEBVIEW_STATES.with(|s| {
        if let Some(st) = s.borrow().get(&handle) {
            st.webview.reload();
        }
    });
}

pub fn go_back(handle: i64) {
    WEBVIEW_STATES.with(|s| {
        if let Some(st) = s.borrow().get(&handle) {
            st.webview.go_back();
        }
    });
}

pub fn go_forward(handle: i64) {
    WEBVIEW_STATES.with(|s| {
        if let Some(st) = s.borrow().get(&handle) {
            st.webview.go_forward();
        }
    });
}

pub fn can_go_back(handle: i64) -> i64 {
    WEBVIEW_STATES.with(|s| {
        if let Some(st) = s.borrow().get(&handle) {
            return if st.webview.can_go_back() { 1 } else { 0 };
        }
        0
    })
}

/// Async JS evaluate via WebKit's `evaluate_javascript`. The result is
/// stringified via `JSCValue::to_string`; if the script throws or
/// returns null/undefined, the empty string is delivered.
pub fn evaluate_js(handle: i64, js_ptr: *const u8, callback: f64) {
    let script = unsafe { str_from_header(js_ptr) };
    let callback = Callback::new(callback);
    let webview = WEBVIEW_STATES.with(|s| s.borrow().get(&handle).map(|st| st.webview.clone()));
    let webview = match webview {
        Some(w) => w,
        None => return,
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
    WEBVIEW_STATES.with(|s| {
        if let Some(st) = s.borrow().get(&handle) {
            if let Some(session) = st.webview.network_session() {
                let cookie_mgr = session.cookie_manager();
                if let Some(mgr) = cookie_mgr {
                    mgr.set_accept_policy(webkit6::CookieAcceptPolicy::Never);
                }
            }
        }
    });
}

pub fn set_user_agent(handle: i64, ua_ptr: *const u8) {
    let ua = unsafe { str_from_header(ua_ptr) }.to_string();
    WEBVIEW_STATES.with(|s| {
        if let Some(st) = s.borrow().get(&handle) {
            if let Some(settings) = webkit6::prelude::WebViewExt::settings(&st.webview) {
                settings.set_user_agent(Some(&ua));
            }
        }
    });
}

/// Replace the hosts the page may visit with a JS array of strings.
pub fn set_allowed_domains(handle: i64, domains: i64) {
    let domains = js::read_strings(domains);
    WEBVIEW_STATES.with(|states| {
        if let Some(state) = states.borrow_mut().get_mut(&handle) {
            state.allowed_domains = domains;
        }
    });
}

pub fn set_ephemeral(_handle: i64, _ephemeral: i64) {
    // The NetworkSession is fixed at construction (same limitation as the Windows backend).
}

pub fn set_on_should_navigate(handle: i64, closure: f64) {
    WEBVIEW_STATES.with(|s| {
        if let Some(st) = s.borrow_mut().get_mut(&handle) {
            st.on_should_navigate = Some(Callback::new(closure));
        }
    });
}

pub fn set_on_loaded(handle: i64, closure: f64) {
    WEBVIEW_STATES.with(|s| {
        if let Some(st) = s.borrow_mut().get_mut(&handle) {
            st.on_loaded = Some(Callback::new(closure));
        }
    });
}

pub fn set_on_error(handle: i64, closure: f64) {
    WEBVIEW_STATES.with(|s| {
        if let Some(st) = s.borrow_mut().get_mut(&handle) {
            st.on_error = Some(Callback::new(closure));
        }
    });
}
