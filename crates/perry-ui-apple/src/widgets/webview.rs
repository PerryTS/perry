//! `WKWebView`, reached by class name so that this crate does not link WebKit. The
//! program does.

use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject};
use objc2::{class, define_class, msg_send, AnyThread, DefinedClass};
use objc2_foundation::{NSObject, NSString};
use perry_ffi::copy_string_from_raw;
use perry_ui::{js, webview};

use super::{get_widget, NativeView};
use crate::callbacks::HeldCallback;
use crate::crash_log::catch_callback_panic;

/// The text of a nullable `NSString`.
unsafe fn text(string: *const NSString) -> String {
    string.as_ref().map(NSString::to_string).unwrap_or_default()
}

/// The URL of a navigation action's request, or of a web view.
unsafe fn url_of(owner: *const AnyObject) -> String {
    if owner.is_null() {
        return String::new();
    }
    let url: *const AnyObject = msg_send![owner, URL];
    if url.is_null() {
        return String::new();
    }
    text(msg_send![url, absoluteString])
}

pub struct PerryWebViewDelegateIvars {
    widget: i64,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[name = "PerryWebViewDelegate"]
    #[ivars = PerryWebViewDelegateIvars]
    pub struct PerryWebViewDelegate;

    // A panic must not cross into WebKit: it would abort the process.
    impl PerryWebViewDelegate {
        /// WebKit requires exactly one call of `decision_handler`.
        #[unsafe(method(webView:decidePolicyForNavigationAction:decisionHandler:))]
        fn decide_policy(
            &self,
            _webview: *mut AnyObject,
            action: *mut AnyObject,
            decision_handler: *const block2::Block<dyn Fn(isize)>,
        ) {
            const POLICY_CANCEL: isize = 0;
            const POLICY_ALLOW: isize = 1;

            let policy = std::cell::Cell::new(POLICY_ALLOW);
            catch_callback_panic(
                "webview onShouldNavigate",
                std::panic::AssertUnwindSafe(|| {
                    let url = unsafe {
                        let request: *const AnyObject = msg_send![action, request];
                        url_of(request)
                    };
                    // The rules of a page go away with its widget, but something else may
                    // still hold the view.
                    let widget = self.ivars().widget;
                    if get_widget(widget).is_none() || !webview::allows(widget, &url) {
                        policy.set(POLICY_CANCEL);
                    }
                }),
            );
            if let Some(handler) = unsafe { decision_handler.as_ref() } {
                handler.call((policy.get(),));
            }
        }

        #[unsafe(method(webView:didFinishNavigation:))]
        fn did_finish(&self, view: *mut AnyObject, _navigation: *mut AnyObject) {
            catch_callback_panic(
                "webview onLoaded",
                std::panic::AssertUnwindSafe(|| {
                    webview::loaded(self.ivars().widget, &unsafe { url_of(view) });
                }),
            );
        }

        /// The load failed after the page began to arrive.
        #[unsafe(method(webView:didFailNavigation:withError:))]
        fn did_fail(
            &self,
            _webview: *mut AnyObject,
            _navigation: *mut AnyObject,
            error: *mut AnyObject,
        ) {
            self.dispatch_error(error);
        }

        /// The load failed before any content, as with a DNS or TLS error.
        #[unsafe(method(webView:didFailProvisionalNavigation:withError:))]
        fn did_fail_provisional(
            &self,
            _webview: *mut AnyObject,
            _navigation: *mut AnyObject,
            error: *mut AnyObject,
        ) {
            self.dispatch_error(error);
        }
    }
);

impl PerryWebViewDelegate {
    fn new(widget: i64) -> Retained<Self> {
        let this = Self::alloc().set_ivars(PerryWebViewDelegateIvars { widget });
        unsafe { msg_send![super(this), init] }
    }

    fn dispatch_error(&self, error: *mut AnyObject) {
        catch_callback_panic(
            "webview onError",
            std::panic::AssertUnwindSafe(|| unsafe {
                let (code, message) = if error.is_null() {
                    (0, String::new())
                } else {
                    let code: isize = msg_send![error, code];
                    (code, text(msg_send![error, localizedDescription]))
                };
                webview::failed(self.ivars().widget, code as f64, &message);
            }),
        );
    }
}

/// Create a web view and start loading `url`. `ephemeral` is applied here because
/// a web view copies its configuration: the first load needs the right data store.
pub fn create(url_ptr: *const u8, width: f64, height: f64, ephemeral: f64) -> i64 {
    let url = unsafe { copy_string_from_raw(url_ptr) };
    let frame = super::frame(
        if width > 0.0 { width } else { 600.0 },
        if height > 0.0 { height } else { 400.0 },
    );
    unsafe {
        let configuration: Retained<AnyObject> =
            msg_send![webkit_class(c"WKWebViewConfiguration"), new];
        let _: () = msg_send![&*configuration, setWebsiteDataStore: &*data_store(ephemeral > 0.5)];

        let allocated: *mut AnyObject = msg_send![webkit_class(c"WKWebView"), alloc];
        let view: *mut NativeView =
            msg_send![allocated, initWithFrame: frame, configuration: &*configuration];
        let view = Retained::from_raw(view).expect("WKWebView initializes");

        let widget = super::register_widget(view.clone());
        let delegate = PerryWebViewDelegate::new(widget);
        let _: () = msg_send![&*view, setNavigationDelegate: &*delegate];
        super::keep_alive(&view, &delegate);

        load(&view, &url);
        widget
    }
}

fn webkit_class(name: &std::ffi::CStr) -> &'static AnyClass {
    AnyClass::get(name).expect("the program links WebKit")
}

unsafe fn data_store(ephemeral: bool) -> Retained<AnyObject> {
    let stores = webkit_class(c"WKWebsiteDataStore");
    if ephemeral {
        msg_send![stores, nonPersistentDataStore]
    } else {
        msg_send![stores, defaultDataStore]
    }
}

unsafe fn load(view: &NativeView, url: &str) {
    if url.is_empty() {
        return;
    }
    let url: *mut AnyObject = msg_send![class!(NSURL), URLWithString: &*NSString::from_str(url)];
    if url.is_null() {
        return;
    }
    let request: *mut AnyObject = msg_send![class!(NSURLRequest), requestWithURL: url];
    let _: *mut AnyObject = msg_send![view, loadRequest: request];
}

pub fn load_url(handle: i64, url_ptr: *const u8) {
    let url = unsafe { copy_string_from_raw(url_ptr) };
    if let Some(view) = get_widget(handle) {
        unsafe { load(&view, &url) };
    }
}

pub fn reload(handle: i64) {
    if let Some(view) = get_widget(handle) {
        let _: *mut AnyObject = unsafe { msg_send![&*view, reload] };
    }
}

pub fn go_back(handle: i64) {
    if let Some(view) = get_widget(handle) {
        let _: *mut AnyObject = unsafe { msg_send![&*view, goBack] };
    }
}

pub fn go_forward(handle: i64) {
    if let Some(view) = get_widget(handle) {
        let _: *mut AnyObject = unsafe { msg_send![&*view, goForward] };
    }
}

pub fn can_go_back(handle: i64) -> i64 {
    get_widget(handle).map_or(0, |view| {
        let can: bool = unsafe { msg_send![&*view, canGoBack] };
        can as i64
    })
}

/// Run `js` in the page, then call `callback` with the result as text. An error
/// and a null result are both the empty string.
pub fn evaluate_js(handle: i64, js_ptr: *const u8, callback: f64) {
    let js = unsafe { copy_string_from_raw(js_ptr) };
    let Some(view) = get_widget(handle) else {
        return;
    };
    let callback = HeldCallback::new(callback);
    let done = block2::RcBlock::new(move |result: *mut AnyObject, _error: *mut AnyObject| {
        // `description` gives every result type a text form.
        let result = if result.is_null() {
            String::new()
        } else {
            unsafe { text(msg_send![result, description]) }
        };
        callback.call("webview evaluateJs", Some(js::string(&result)));
    });
    unsafe {
        let _: () = msg_send![
            &*view,
            evaluateJavaScript: &*NSString::from_str(&js),
            completionHandler: &*done
        ];
    }
}

pub fn clear_cookies(handle: i64) {
    let Some(view) = get_widget(handle) else {
        return;
    };
    unsafe {
        let configuration: Retained<AnyObject> = msg_send![&*view, configuration];
        let store: Retained<AnyObject> = msg_send![&*configuration, websiteDataStore];
        let types: Retained<AnyObject> =
            msg_send![webkit_class(c"WKWebsiteDataStore"), allWebsiteDataTypes];
        let epoch: Retained<AnyObject> =
            msg_send![class!(NSDate), dateWithTimeIntervalSince1970: 0.0f64];
        let done = block2::RcBlock::new(|| {});
        let _: () = msg_send![
            &*store,
            removeDataOfTypes: &*types,
            modifiedSince: &*epoch,
            completionHandler: &*done
        ];
    }
}

pub fn set_user_agent(handle: i64, user_agent_ptr: *const u8) {
    let user_agent = unsafe { copy_string_from_raw(user_agent_ptr) };
    if let Some(view) = get_widget(handle) {
        let user_agent = NSString::from_str(&user_agent);
        let _: () = unsafe { msg_send![&*view, setCustomUserAgent: &*user_agent] };
    }
}

/// Change the data store of the configuration. See [`create`]: pages the view has
/// already loaded keep theirs.
pub fn set_ephemeral(handle: i64, ephemeral: i64) {
    if let Some(view) = get_widget(handle) {
        unsafe {
            let configuration: Retained<AnyObject> = msg_send![&*view, configuration];
            let _: () =
                msg_send![&*configuration, setWebsiteDataStore: &*data_store(ephemeral != 0)];
        }
    }
}
