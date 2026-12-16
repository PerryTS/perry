//! A toast is a rounded view near the top of the key window.

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{class, msg_send, MainThreadMarker, MainThreadOnly};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::NSString;
use objc2_ui_kit::{UIColor, UIFont, UILabel, UIView};
use perry_ui::toast::{self, FADE};

use crate::queue::on_main;
use crate::widgets::toast::{center, run};

const SIZE: CGSize = CGSize::new(300.0, 52.0);
const TOP_MARGIN: f64 = 60.0;

pub fn show(message: String) {
    on_main(move || toast::show(message, present));
}

fn present(message: &str) -> bool {
    let (Some(mtm), Some(window)) = (MainThreadMarker::new(), super::window::key_window()) else {
        return false;
    };
    let x = (window.bounds().size.width - SIZE.width) / 2.0;
    let frame = CGRect::new(CGPoint::new(x, TOP_MARGIN), SIZE);
    let view = UIView::initWithFrame(UIView::alloc(mtm), frame);
    unsafe {
        let layer: Retained<AnyObject> = msg_send![&*view, layer];
        let _: () = msg_send![&*layer, setCornerRadius: 12.0f64];
        let _: () = msg_send![&*layer, setMasksToBounds: true];
        let background: Retained<UIColor> =
            msg_send![class!(UIColor), colorWithWhite: 0.0f64, alpha: 0.78f64];
        let _: () = msg_send![&*view, setBackgroundColor: &*background];
        let _: () = msg_send![&*view, setAlpha: 0.0f64];
        let _: () = msg_send![&*view, setUserInteractionEnabled: false];

        let label: Retained<UILabel> = msg_send![class!(UILabel), new];
        let _: () = msg_send![&*label, setText: &*NSString::from_str(message)];
        let white: Retained<UIColor> = msg_send![class!(UIColor), whiteColor];
        let _: () = msg_send![&*label, setTextColor: &*white];
        let _: () = msg_send![&*label, setTextAlignment: 1isize]; // NSTextAlignmentCenter
        let _: () = msg_send![&*label, setNumberOfLines: 2isize];
        let font: Retained<UIFont> = msg_send![class!(UIFont), systemFontOfSize: 14.0f64];
        let _: () = msg_send![&*label, setFont: &*font];
        view.addSubview(&label);
        center(&label, &view);
    }
    window.addSubview(&view);

    let fading = view.clone();
    let fade = move |alpha: f64| {
        let view = fading.clone();
        let animation = block2::RcBlock::new(move || {
            let _: () = unsafe { msg_send![&*view, setAlpha: alpha] };
        });
        let _: () = unsafe {
            msg_send![
                class!(UIView),
                animateWithDuration: FADE.as_secs_f64(),
                animations: &*animation
            ]
        };
    };
    run(fade, move || view.removeFromSuperview());
    true
}
