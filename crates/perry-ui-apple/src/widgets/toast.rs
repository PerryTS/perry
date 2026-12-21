//! The part of a toast that AppKit and UIKit share: its times and its layout.

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{class, msg_send};
use perry_ui::toast::{self, DURATION, FADE};
use std::time::Duration;

const PADDING: f64 = 12.0;

/// Show a toast that starts transparent: `fade` animates its opacity during [`FADE`], and
/// `remove` takes it away.
pub fn run(fade: impl Fn(f64) + 'static, remove: impl FnOnce() + 'static) {
    fade(1.0);
    after(DURATION - FADE, move || {
        fade(0.0);
        after(FADE, move || {
            remove();
            toast::finished();
        });
    });
}

fn after(delay: Duration, run: impl FnOnce() + 'static) {
    let run = std::cell::Cell::new(Some(run));
    let block = block2::RcBlock::new(move |_timer: *mut AnyObject| {
        if let Some(run) = run.take() {
            run();
        }
    });
    let _: Retained<AnyObject> = unsafe {
        msg_send![
            class!(NSTimer),
            scheduledTimerWithTimeInterval: delay.as_secs_f64(),
            repeats: false,
            block: &*block
        ]
    };
}

/// Center `label` inside `toast`, with room at both sides.
///
/// # Safety
/// Both are views, and `label` is inside `toast`.
pub unsafe fn center(label: &AnyObject, toast: &AnyObject) {
    unsafe {
        let _: () = msg_send![label, setTranslatesAutoresizingMaskIntoConstraints: false];
        let x: Retained<AnyObject> = msg_send![label, centerXAnchor];
        let y: Retained<AnyObject> = msg_send![label, centerYAnchor];
        let width: Retained<AnyObject> = msg_send![label, widthAnchor];
        let toast_x: Retained<AnyObject> = msg_send![toast, centerXAnchor];
        let toast_y: Retained<AnyObject> = msg_send![toast, centerYAnchor];
        let toast_width: Retained<AnyObject> = msg_send![toast, widthAnchor];
        let constraints: [Retained<AnyObject>; 3] = [
            msg_send![&*x, constraintEqualToAnchor: &*toast_x],
            msg_send![&*y, constraintEqualToAnchor: &*toast_y],
            msg_send![
                &*width,
                constraintLessThanOrEqualToAnchor: &*toast_width,
                constant: -2.0 * PADDING
            ],
        ];
        for constraint in constraints {
            let _: () = msg_send![&*constraint, setActive: true];
        }
    }
}
