//! A rich tooltip shows over a long press, because a finger does not hover, until it ends.

use crate::callbacks::action::on_gesture;
use crate::uikit::get_widget;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject};
use objc2::{class, msg_send, MainThreadMarker, MainThreadOnly};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::NSString;
use objc2_ui_kit::{UIGestureRecognizer, UIView};
use perry_ui::tooltip::{self, Rect};
use std::cell::RefCell;

const PADDING: f64 = 8.0;
/// Finds the recognizer again.
const NAME: &str = "perry.richTooltip";

/// A view on the screen, until it drops.
struct Card(Retained<UIView>);

impl Drop for Card {
    fn drop(&mut self) {
        self.0.removeFromSuperview();
    }
}

pub fn watch(widget: i64, first: bool) {
    let (Some(view), Some(tip)) = (get_widget(widget), tooltip::get(widget)) else {
        return;
    };
    let name = NSString::from_str(NAME);
    let recognizer = if first {
        let recognizer: Retained<UIGestureRecognizer> =
            unsafe { msg_send![class!(UILongPressGestureRecognizer), new] };
        recognizer.setName(Some(&name));
        let card = RefCell::new(None);
        unsafe {
            on_gesture(&recognizer, move |recognizer| {
                // UIGestureRecognizerState: 1 began, 2 changed.
                let state: i64 = msg_send![recognizer, state];
                match state {
                    1 => *card.borrow_mut() = present(widget),
                    2 => {}
                    _ => *card.borrow_mut() = None,
                }
            });
        }
        view.addGestureRecognizer(&recognizer);
        Some(recognizer)
    } else {
        let recognizers = view.gestureRecognizers();
        recognizers.and_then(|all| {
            all.iter()
                .find(|recognizer| recognizer.name().is_some_and(|n| *n == *name))
        })
    };
    if let Some(recognizer) = recognizer {
        let delay = tip.delay.as_secs_f64();
        let _: () = unsafe { msg_send![&*recognizer, setMinimumPressDuration: delay] };
    }
}

fn rect(frame: CGRect) -> Rect {
    Rect {
        x: frame.origin.x,
        y: frame.origin.y,
        width: frame.size.width,
        height: frame.size.height,
    }
}

fn present(widget: i64) -> Option<Card> {
    let view = get_widget(widget)?;
    let content = get_widget(tooltip::get(widget)?.content)?;
    let window = view.window()?;
    let fitting: CGSize =
        unsafe { msg_send![&*content, systemLayoutSizeFittingSize: CGSize::new(1.0, 1.0)] };
    let or = |size: f64, default| if size > 1.0 { size } else { default };
    let size = CGSize::new(or(fitting.width, 240.0), or(fitting.height, 80.0));
    let (width, height) = (size.width + 2.0 * PADDING, size.height + 2.0 * PADDING);
    let host = view.convertRect_toView(view.bounds(), None);
    let (x, y) = tooltip::place(rect(host), width, height, rect(window.bounds()));

    let mtm = MainThreadMarker::new()?;
    let frame = CGRect::new(CGPoint::new(x, y), CGSize::new(width, height));
    let card = UIView::initWithFrame(UIView::alloc(mtm), frame);
    unsafe {
        let color = AnyClass::get(c"UIColor")?;
        let background: Retained<AnyObject> =
            msg_send![color, colorWithRed: 0.10f64, green: 0.10f64, blue: 0.10f64, alpha: 0.92f64];
        let _: () = msg_send![&*card, setBackgroundColor: &*background];
        let layer: Retained<AnyObject> = msg_send![&*card, layer];
        let _: () = msg_send![&*layer, setCornerRadius: 8.0f64];
        // The color of a shadow is black by default.
        let _: () = msg_send![&*layer, setShadowOpacity: 0.3f32];
        let _: () = msg_send![&*layer, setShadowRadius: 6.0f64];
        let _: () = msg_send![&*layer, setShadowOffset: CGSize::new(0.0, 2.0)];
    }
    content.setTranslatesAutoresizingMaskIntoConstraints(true);
    content.setFrame(CGRect::new(CGPoint::new(PADDING, PADDING), size));
    card.addSubview(&content);
    window.addSubview(&card);
    Some(Card(card))
}
