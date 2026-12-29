//! The surfaces that deliver deep links on macOS (issue #583). The handler and
//! the launch URL live in `perry_ui_apple::system::deep_links`.
//!
//!   1. `application:openURLs:` on the application delegate, for custom schemes
//!      and Universal Links.
//!   2. The `kAEGetURL` Apple Event, which some launchers (AppleScript's
//!      `open location`, older Spotlight paths) send instead.

use std::cell::Cell;

use objc2::msg_send;
use objc2::runtime::AnyObject;
use objc2_foundation::NSString;
use perry_ui_apple::system::deep_links::{Source, dispatch, dispatch_nsurl};

thread_local! {
    /// AppKit delivers the launch URL before `applicationDidFinishLaunching:`,
    /// so a URL that arrives earlier is the one that launched the app.
    static APP_LAUNCHED: Cell<bool> = const { Cell::new(false) };
}

/// Called from `applicationDidFinishLaunching:`.
pub fn mark_launched() {
    APP_LAUNCHED.set(true);
}

fn current_source() -> Source {
    if APP_LAUNCHED.get() {
        Source::Foreground
    } else {
        Source::ColdStart
    }
}

/// `application:openURLs:`, an `NSArray<NSURL *>`.
///
/// # Safety
/// `urls` is null or a live `NSArray` of `NSURL`, and the caller is on the main thread.
pub unsafe fn dispatch_open_urls(urls: *const AnyObject) {
    if urls.is_null() {
        return;
    }
    let count: usize = msg_send![urls, count];
    for i in 0..count {
        dispatch_nsurl(msg_send![urls, objectAtIndex: i], current_source());
    }
}

/// The `kAEGetURL` Apple Event, whose direct parameter is the URL string.
///
/// # Safety
/// `event` is null or a live `NSAppleEventDescriptor`, and the caller is on the main thread.
pub unsafe fn dispatch_apple_event_url(event: *const AnyObject) {
    if event.is_null() {
        return;
    }
    let key_direct_object = u32::from_be_bytes(*b"----");
    let descriptor: *const AnyObject =
        msg_send![event, paramDescriptorForKeyword: key_direct_object];
    if descriptor.is_null() {
        return;
    }
    let url: *const NSString = msg_send![descriptor, stringValue];
    if let Some(url) = url
        .as_ref()
        .map(|u| u.to_string())
        .filter(|u| !u.is_empty())
    {
        dispatch(&url, current_source());
    }
}

/// Install the `kAEGetURL` handler on the shared NSAppleEventManager.
/// Called once from `app_run` after the AppDelegate is in place. The
/// `selector` we register fires `apple_event_get_url:withReplyEvent:`
/// on the AppDelegate, which forwards to `dispatch_apple_event_url`.
///
/// # Safety
/// `delegate` is an object that answers `apple_event_get_url:withReplyEvent:` and is never
/// released, because the event manager does not retain it.
pub unsafe fn install_apple_event_handler(delegate: *const AnyObject) {
    use objc2::runtime::AnyClass;
    let mgr_cls = AnyClass::get(c"NSAppleEventManager").unwrap();
    let mgr: *const AnyObject = msg_send![mgr_cls, sharedAppleEventManager];
    if mgr.is_null() {
        return;
    }
    // setEventHandler:andSelector:forEventClass:andEventID:
    // event class = kInternetEventClass = 'GURL' = 0x4755524C
    // event id = kAEGetURL = 'GURL'
    let internet_event_class: u32 = u32::from_be_bytes(*b"GURL");
    let ae_get_url: u32 = u32::from_be_bytes(*b"GURL");
    let sel = objc2::sel!(apple_event_get_url:withReplyEvent:);
    let _: () = msg_send![
        mgr,
        setEventHandler: delegate,
        andSelector: sel,
        forEventClass: internet_event_class,
        andEventID: ae_get_url,
    ];
}
