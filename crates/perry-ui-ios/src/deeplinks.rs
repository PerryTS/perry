//! The surfaces that deliver deep links on iOS (issue #583). The handler and the
//! launch URL live in `perry_ui_apple::system::deep_links`.
//!
//!   1. Custom URL schemes (`myapp://…`): `scene(_:openURLContexts:)` on the
//!      scene delegate, or `application(_:open:options:)` without scenes.
//!   2. Universal Links (`https://yourdomain.com/path?…`): an `NSUserActivity`,
//!      through the scene or the application delegate.
//!   3. The URL that launches the app: in the options of the scene connection.

use objc2::msg_send;
use objc2::runtime::AnyObject;
use perry_ui_apple::system::deep_links::{Source, dispatch_nsurl};

/// Dispatch the URL of each `UIOpenURLContext` in an `NSSet`.
unsafe fn dispatch_url_contexts(contexts: *const AnyObject, source: Source) {
    for_each(contexts, |context| {
        dispatch_nsurl(msg_send![context, URL], source)
    });
}

unsafe fn for_each(set: *const AnyObject, f: impl Fn(*const AnyObject)) {
    if set.is_null() {
        return;
    }
    let array: *const AnyObject = msg_send![set, allObjects];
    if array.is_null() {
        return;
    }
    let count: usize = msg_send![array, count];
    for i in 0..count {
        f(msg_send![array, objectAtIndex: i]);
    }
}

/// `scene(_:openURLContexts:)`.
///
/// # Safety
/// `contexts` is null or a live `NSSet` of `UIOpenURLContext`, and the caller is on the
/// main thread.
pub unsafe fn dispatch_scene_open_url_contexts(contexts: *const AnyObject) {
    dispatch_url_contexts(contexts, Source::Foreground);
}

/// The URLs and the Universal Link that launched the app.
///
/// # Safety
/// `options` is null or a live `UISceneConnectionOptions`, and the caller is on the main
/// thread.
pub unsafe fn dispatch_scene_connection_options(options: *const AnyObject) {
    if options.is_null() {
        return;
    }
    dispatch_url_contexts(msg_send![options, URLContexts], Source::ColdStart);
    for_each(msg_send![options, userActivities], |activity| {
        dispatch_nsurl(msg_send![activity, webpageURL], Source::ColdStart)
    });
}

/// A Universal Link while the app runs.
///
/// # Safety
/// `activity` is null or a live `NSUserActivity`, and the caller is on the main thread.
pub unsafe fn dispatch_continue_user_activity(activity: *const AnyObject) {
    if !activity.is_null() {
        dispatch_nsurl(msg_send![activity, webpageURL], Source::Foreground);
    }
}

/// `application(_:open:options:)`.
///
/// # Safety
/// `url` is null or a live `NSURL`, and the caller is on the main thread.
pub unsafe fn dispatch_app_open_url(url: *const AnyObject) {
    dispatch_nsurl(url, Source::Foreground);
}
