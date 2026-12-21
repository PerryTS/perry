//! The callback for a tap on a delivered notification (#97).

use std::cell::RefCell;

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{define_class, msg_send, AnyThread};
use objc2_foundation::{NSObject, NSString};
use perry_ui::callback::Callback;
use perry_ui::js;

use super::center;

thread_local! {
    static ON_TAP_CALLBACK: RefCell<Option<Callback>> = const { RefCell::new(None) };
    /// The notification center does not retain its delegate.
    static TAP_DELEGATE: RefCell<Option<Retained<PerryNotificationDelegate>>> =
        const { RefCell::new(None) };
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

    js::pump();
    let Some(callback) = ON_TAP_CALLBACK.with_borrow(|callback| callback.clone()) else {
        return;
    };
    let id = id.map(|id| id.to_string());
    callback.call_with(|| {
        js::pair(
            || js::optional_string(id.as_deref()),
            || js::optional_string(action.as_deref()),
        )
    });
}

/// Register the JS closure that fires on notification tap (#97). Lazily
/// creates a `PerryNotificationDelegate` instance, retains it, and assigns
/// it as the `UNUserNotificationCenter.delegate`.
pub fn set_on_tap(callback: f64) {
    ON_TAP_CALLBACK.with(|c| *c.borrow_mut() = Some(Callback::new(callback)));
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
