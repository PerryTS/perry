//! The callback for a tap on a delivered notification (#97).

use std::cell::RefCell;

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{define_class, msg_send, AnyThread};
use objc2_foundation::{NSObject, NSString};
use perry_ffi::TransientRootScope;

use super::center;
use crate::ffi::{js_nanbox_get_pointer, js_promise_run_microtasks, js_run_stdlib_pump, js_string};

unsafe extern "C" {
    fn js_closure_call2(closure: *const u8, this: perry_ffi::JsThis, arg0: f64, arg1: f64) -> f64;
}

const TAG_UNDEFINED: u64 = 0x7FFC_0000_0000_0001;

thread_local! {
    static ON_TAP_CALLBACK: RefCell<Option<f64>> = const { RefCell::new(None) };
    /// The notification center does not retain its delegate.
    static TAP_DELEGATE: RefCell<Option<Retained<PerryNotificationDelegate>>> =
        const { RefCell::new(None) };
}

pub(super) fn scan_gc_roots(visitor: &mut perry_ffi::GcRootVisitor<'_>) {
    ON_TAP_CALLBACK.with(|slot| {
        if let Some(callback) = slot.borrow_mut().as_mut() {
            visitor.visit_nanbox_f64_slot(callback);
        }
    });
}

pub struct PerryNotificationDelegateIvars;

define_class!(
    #[unsafe(super(NSObject))]
    #[name = "PerryNotificationDelegate"]
    #[ivars = PerryNotificationDelegateIvars]
    pub struct PerryNotificationDelegate;

    impl PerryNotificationDelegate {
        /// `userNotificationCenter:didReceiveNotificationResponse:withCompletionHandler:`
        /// — fires when the user taps a delivered notification (#97).
        #[unsafe(method(userNotificationCenter:didReceiveNotificationResponse:withCompletionHandler:))]
        fn did_receive_response(
            &self,
            _center: &AnyObject,
            response: &AnyObject,
            completion: *mut AnyObject,
        ) {
            unsafe {
                dispatch_tap(response);
                if !completion.is_null() {
                    let block: *const block2::Block<dyn Fn()> = completion as *const _;
                    (*block).call(());
                }
            }
        }
    }
);

impl PerryNotificationDelegate {
    fn new() -> Retained<Self> {
        let this = Self::alloc().set_ivars(PerryNotificationDelegateIvars);
        unsafe { msg_send![super(this), init] }
    }
}

/// Call the callback with the notification's id and the id of the action button,
/// or `undefined` when the user tapped the banner or dismissed it.
unsafe fn dispatch_tap(response: &AnyObject) {
    let notification: *const AnyObject = msg_send![response, notification];
    if notification.is_null() {
        return;
    }
    let request: *const AnyObject = msg_send![notification, request];
    if request.is_null() {
        return;
    }
    let id: Option<Retained<NSString>> = msg_send![request, identifier];
    let action: Option<Retained<NSString>> = msg_send![response, actionIdentifier];
    let action = action.map(|a| a.to_string()).filter(|a| {
        a != "com.apple.UNNotificationDefaultActionIdentifier"
            && a != "com.apple.UNNotificationDismissActionIdentifier"
    });

    js_run_stdlib_pump();
    js_promise_run_microtasks();

    let Some(callback) = ON_TAP_CALLBACK.with(|c| *c.borrow()) else {
        return;
    };
    let undefined = f64::from_bits(TAG_UNDEFINED);
    let scope = TransientRootScope::enter();
    let id = scope.root_nanbox(id.map_or(undefined, |id| js_string(&id.to_string())));
    let callback = scope.root_nanbox(callback);
    let action = action.map_or(undefined, |a| js_string(&a));
    let ptr = js_nanbox_get_pointer(callback.get()) as *const u8;
    if !ptr.is_null() {
        js_closure_call2(ptr, perry_ffi::JsThis::UNDEFINED, id.get(), action);
    }
}

/// Register the JS closure that fires on notification tap (#97). Lazily
/// creates a `PerryNotificationDelegate` instance, retains it, and assigns
/// it as the `UNUserNotificationCenter.delegate`.
pub fn set_on_tap(callback: f64) {
    ON_TAP_CALLBACK.with(|c| *c.borrow_mut() = Some(callback));
    unsafe {
        TAP_DELEGATE.with(|d| {
            let mut d = d.borrow_mut();
            if d.is_none() {
                *d = Some(PerryNotificationDelegate::new());
            }
            let Some(delegate) = d.as_ref() else {
                return;
            };
            let Some(center) = center() else {
                return;
            };
            let delegate_ref: *const AnyObject = &**delegate as *const _ as *const AnyObject;
            let _: () = msg_send![&*center, setDelegate: delegate_ref];
        });
    }
}
