//! A toast is a borderless panel over the top of the window, or of the screen without one.

use crate::srgb;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{class, msg_send, MainThreadMarker};
use objc2_app_kit::{NSApplication, NSColor, NSTextField, NSView};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::NSString;
use perry_ui::toast::{self, FADE};
use perry_ui_apple::queue::later_on_main;
use perry_ui_apple::widgets::text::ALIGN_CENTER;
use perry_ui_apple::widgets::toast::{center, run};

const SIZE: CGSize = CGSize::new(320.0, 56.0);
const TOP_MARGIN: f64 = 64.0;

/// The toasts of a program that still starts come before its windows open, so they wait for the
/// run loop.
pub fn show(message: String) {
    later_on_main(move || toast::show(message, present));
}

/// What the toast goes over. There is no key window while another application is active.
fn anchor(mtm: MainThreadMarker) -> Option<CGRect> {
    let app = NSApplication::sharedApplication(mtm);
    let visible = || {
        let windows = app.windows();
        windows
            .iter()
            .find(|window| window.isVisible() && window.canBecomeKeyWindow())
    };
    if let Some(window) = app
        .keyWindow()
        .or_else(|| app.mainWindow())
        .or_else(visible)
    {
        return Some(window.frame());
    }
    let screen: Option<Retained<AnyObject>> = unsafe { msg_send![class!(NSScreen), mainScreen] };
    screen.map(|screen| unsafe { msg_send![&*screen, visibleFrame] })
}

fn present(message: &str) -> bool {
    let Some(mtm) = MainThreadMarker::new() else {
        return false;
    };
    let Some(over) = anchor(mtm) else {
        return false;
    };
    let origin = CGPoint::new(
        over.origin.x + (over.size.width - SIZE.width) / 2.0,
        over.origin.y + over.size.height - TOP_MARGIN - SIZE.height,
    );
    let panel: Retained<AnyObject> = unsafe {
        // NSWindowStyleMaskBorderless = 0, NSBackingStoreBuffered = 2
        let panel: Retained<AnyObject> = msg_send![
            msg_send![class!(NSPanel), alloc],
            initWithContentRect: CGRect::new(origin, SIZE),
            styleMask: 0u64,
            backing: 2u64,
            defer: false
        ];
        let _: () = msg_send![&*panel, setReleasedWhenClosed: false];
        let _: () = msg_send![&*panel, setLevel: 3isize]; // NSFloatingWindowLevel
        let _: () = msg_send![&*panel, setOpaque: false];
        let _: () = msg_send![&*panel, setBackgroundColor: &*NSColor::clearColor()];
        let _: () = msg_send![&*panel, setHasShadow: true];
        let _: () = msg_send![&*panel, setIgnoresMouseEvents: true];
        let _: () = msg_send![&*panel, setHidesOnDeactivate: false];
        let _: () = msg_send![&*panel, setAlphaValue: 0.0f64];

        let body: Retained<NSView> = msg_send![&*panel, contentView];
        body.setWantsLayer(true);
        let layer: Retained<AnyObject> = msg_send![&*body, layer];
        let _: () = msg_send![&*layer, setCornerRadius: 12.0f64];
        let _: () = msg_send![&*layer, setMasksToBounds: true];
        let background = srgb::CgColor::new([0.0, 0.0, 0.0, 0.78]);
        let _: () = msg_send![&*layer, setBackgroundColor: background.as_ptr()];

        let label = NSTextField::labelWithString(&NSString::from_str(message), mtm);
        let _: () = msg_send![&*label, setTextColor: &*NSColor::whiteColor()];
        let _: () = msg_send![&*label, setAlignment: ALIGN_CENTER];
        let font: Retained<AnyObject> = msg_send![class!(NSFont), systemFontOfSize: 14.0f64];
        let _: () = msg_send![&*label, setFont: &*font];
        let _: () = msg_send![&*label, setMaximumNumberOfLines: 2isize];
        let _: () = msg_send![&*label, setUsesSingleLineMode: false];
        let cell: Retained<AnyObject> = msg_send![&*label, cell];
        let _: () = msg_send![&*cell, setLineBreakMode: 0usize]; // NSLineBreakByWordWrapping
        let _: () = msg_send![&*cell, setTruncatesLastVisibleLine: true];
        body.addSubview(&label);
        center(&label, &body);

        let _: () = msg_send![&*panel, orderFront: std::ptr::null::<AnyObject>()];
        panel
    };

    let fading = panel.clone();
    let fade = move |alpha: f64| unsafe {
        let context = class!(NSAnimationContext);
        let _: () = msg_send![context, beginGrouping];
        let current: Retained<AnyObject> = msg_send![context, currentContext];
        let _: () = msg_send![&*current, setDuration: FADE.as_secs_f64()];
        let animator: Retained<AnyObject> = msg_send![&*fading, animator];
        let _: () = msg_send![&*animator, setAlphaValue: alpha];
        let _: () = msg_send![context, endGrouping];
    };
    run(fade, move || {
        let _: () = unsafe { msg_send![&*panel, close] };
    });
    true
}
