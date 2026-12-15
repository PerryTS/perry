//! `WKWebView`, reached by class name so that this crate does not link WebKit. The
//! program does.

use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject};
use objc2::{class, define_class, msg_send, AnyThread, DefinedClass};
use objc2_foundation::{NSObject, NSString};
use perry_ffi::{copy_string_from_raw, JsThis, TransientRootScope};
use std::cell::RefCell;
use std::collections::HashMap;

use super::{get_widget, NativeView};
use crate::crash_log::catch_callback_panic;
use crate::ffi::{js_nanbox_get_pointer, js_string};

unsafe extern "C" {
    fn js_closure_call1(closure: *const u8, this: JsThis, arg: f64) -> f64;
    fn js_closure_call2(closure: *const u8, this: JsThis, arg1: f64, arg2: f64) -> f64;
    fn js_is_truthy(value: f64) -> i32;
}

const TAG_UNDEFINED: u64 = 0x7FFC_0000_0000_0001;

/// 0.0 stands for a callback that is not set.
#[derive(Default)]
struct WebViewState {
    on_should_navigate: f64,
    on_loaded: f64,
    on_error: f64,
    /// Empty allows every host.
    allowed_domains: Vec<String>,
}

thread_local! {
    /// Keyed by the address of the web view, whose delegate removes the entry.
    static WEBVIEW_STATES: RefCell<HashMap<usize, WebViewState>> = RefCell::new(HashMap::new());
    /// Callbacks of the `evaluateJs` calls WebKit has not answered, by call number.
    static PENDING_EVALUATIONS: RefCell<(u64, HashMap<u64, f64>)> = RefCell::default();
}

pub(super) fn scan_gc_roots(visitor: &mut perry_ffi::GcRootVisitor<'_>) {
    WEBVIEW_STATES.with(|states| {
        for state in states.borrow_mut().values_mut() {
            visitor.visit_nanbox_f64_slot(&mut state.on_should_navigate);
            visitor.visit_nanbox_f64_slot(&mut state.on_loaded);
            visitor.visit_nanbox_f64_slot(&mut state.on_error);
        }
    });
    PENDING_EVALUATIONS.with(|pending| {
        for callback in pending.borrow_mut().1.values_mut() {
            visitor.visit_nanbox_f64_slot(callback);
        }
    });
}

/// Call `callback` with one string. `None` when there is nothing to call.
fn call_with_string(callback: f64, text: &str) -> Option<f64> {
    if callback == 0.0 {
        return None;
    }
    let scope = TransientRootScope::enter();
    let callback = scope.root_nanbox(callback);
    let text = js_string(text);
    unsafe {
        let closure = js_nanbox_get_pointer(callback.get()) as *const u8;
        (!closure.is_null()).then(|| js_closure_call1(closure, JsThis::UNDEFINED, text))
    }
}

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

/// Whether the page may go to `url`: the allowlist decides first, then the
/// callback, where returning `undefined` allows.
fn navigation_allowed(webview: usize, url: &str) -> bool {
    let (callback, domains) = WEBVIEW_STATES.with(|states| {
        states
            .borrow()
            .get(&webview)
            .map(|state| (state.on_should_navigate, state.allowed_domains.clone()))
            .unwrap_or_default()
    });
    if !perry_ui::webview_navigation::navigation_allowed(url, &domains) {
        return false;
    }
    call_with_string(callback, url).is_none_or(|answer| {
        answer.to_bits() == TAG_UNDEFINED || unsafe { js_is_truthy(answer) != 0 }
    })
}

pub struct PerryWebViewDelegateIvars {
    webview: usize,
}

/// The web view owns its delegate, so this runs when the web view goes away.
impl Drop for PerryWebViewDelegateIvars {
    fn drop(&mut self) {
        let _ = WEBVIEW_STATES.try_with(|states| states.borrow_mut().remove(&self.webview));
    }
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
                    if !navigation_allowed(self.ivars().webview, &url) {
                        policy.set(POLICY_CANCEL);
                    }
                }),
            );
            if let Some(handler) = unsafe { decision_handler.as_ref() } {
                handler.call((policy.get(),));
            }
        }

        #[unsafe(method(webView:didFinishNavigation:))]
        fn did_finish(&self, webview: *mut AnyObject, _navigation: *mut AnyObject) {
            let on_loaded = self.callback(|state| state.on_loaded);
            catch_callback_panic(
                "webview onLoaded",
                std::panic::AssertUnwindSafe(|| {
                    call_with_string(on_loaded, &unsafe { url_of(webview) });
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
    fn new(webview: usize) -> Retained<Self> {
        let this = Self::alloc().set_ivars(PerryWebViewDelegateIvars { webview });
        unsafe { msg_send![super(this), init] }
    }

    fn callback(&self, which: impl Fn(&WebViewState) -> f64) -> f64 {
        WEBVIEW_STATES.with(|states| {
            states
                .borrow()
                .get(&self.ivars().webview)
                .map_or(0.0, which)
        })
    }

    fn dispatch_error(&self, error: *mut AnyObject) {
        let on_error = self.callback(|state| state.on_error);
        if on_error == 0.0 {
            return;
        }
        catch_callback_panic(
            "webview onError",
            std::panic::AssertUnwindSafe(|| unsafe {
                let (code, message) = if error.is_null() {
                    (0, String::new())
                } else {
                    let code: isize = msg_send![error, code];
                    (code, text(msg_send![error, localizedDescription]))
                };
                let scope = TransientRootScope::enter();
                let on_error = scope.root_nanbox(on_error);
                let message = js_string(&message);
                let closure = js_nanbox_get_pointer(on_error.get()) as *const u8;
                if !closure.is_null() {
                    js_closure_call2(closure, JsThis::UNDEFINED, code as f64, message);
                }
            }),
        );
    }
}

static DELEGATE_KEY: u8 = 0;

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

        let key = key(&view);
        WEBVIEW_STATES.with(|states| states.borrow_mut().insert(key, WebViewState::default()));
        let delegate = PerryWebViewDelegate::new(key);
        let _: () = msg_send![&*view, setNavigationDelegate: &*delegate];
        // `navigationDelegate` is weak: the association keeps the delegate alive.
        objc2::ffi::objc_setAssociatedObject(
            Retained::as_ptr(&view) as *mut AnyObject,
            &DELEGATE_KEY as *const u8 as *const std::ffi::c_void,
            Retained::as_ptr(&delegate) as *mut AnyObject,
            objc2::ffi::OBJC_ASSOCIATION_RETAIN_NONATOMIC,
        );

        load(&view, &url);
        super::register_widget(view)
    }
}

fn webkit_class(name: &std::ffi::CStr) -> &'static AnyClass {
    AnyClass::get(name).expect("the program links WebKit")
}

fn key(view: &Retained<NativeView>) -> usize {
    Retained::as_ptr(view) as usize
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
    let call = PENDING_EVALUATIONS.with(|pending| {
        let (next, callbacks) = &mut *pending.borrow_mut();
        *next += 1;
        callbacks.insert(*next, callback);
        *next
    });
    let done = block2::RcBlock::new(move |result: *mut AnyObject, _error: *mut AnyObject| {
        let callback = PENDING_EVALUATIONS.with(|pending| pending.borrow_mut().1.remove(&call));
        catch_callback_panic(
            "webview evaluateJs callback",
            std::panic::AssertUnwindSafe(|| {
                // `description` gives every result type a text form.
                let result = if result.is_null() {
                    String::new()
                } else {
                    unsafe { text(msg_send![result, description]) }
                };
                call_with_string(callback.unwrap_or_default(), &result);
            }),
        );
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

/// Replace the hosts the page may visit with a JS array of strings.
pub fn set_allowed_domains(handle: i64, domains: i64) {
    unsafe extern "C" {
        fn js_array_get_length(arr: i64) -> i64;
        fn js_array_get_element_f64(arr: i64, index: i64) -> f64;
        fn js_get_string_pointer_unified(value: f64) -> i64;
    }
    let domains = unsafe {
        (0..js_array_get_length(domains))
            .map(|i| js_get_string_pointer_unified(js_array_get_element_f64(domains, i)))
            .filter(|domain| *domain != 0)
            .map(|domain| copy_string_from_raw(domain as *const u8))
            .collect()
    };
    update(handle, |state| state.allowed_domains = domains);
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

fn update(handle: i64, change: impl FnOnce(&mut WebViewState)) {
    let Some(view) = get_widget(handle) else {
        return;
    };
    WEBVIEW_STATES.with(|states| {
        if let Some(state) = states.borrow_mut().get_mut(&key(&view)) {
            change(state);
        }
    });
}

pub fn set_on_should_navigate(handle: i64, closure: f64) {
    update(handle, |state| state.on_should_navigate = closure);
}

pub fn set_on_loaded(handle: i64, closure: f64) {
    update(handle, |state| state.on_loaded = closure);
}

pub fn set_on_error(handle: i64, closure: f64) {
    update(handle, |state| state.on_error = closure);
}
