//! A rich tooltip is a borderless panel under the widget: the tooltips of AppKit only take text.

use crate::srgb::CgColor;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{class, define_class, msg_send, sel, AnyThread, DefinedClass};
use objc2_app_kit::NSView;
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::NSObject;
use perry_ui::tooltip::{self, Rect, Tooltip};
use perry_ui_apple::widgets::keep_alive;
use std::cell::{Cell, RefCell};

use crate::widgets::get_widget;

const PADDING: f64 = 8.0;

/// A panel on the screen, until it drops.
struct Panel(Retained<AnyObject>);

impl Drop for Panel {
    fn drop(&mut self) {
        let _: () = unsafe { msg_send![&*self.0, close] };
    }
}

struct Hover {
    widget: i64,
    /// The tooltip whose delay runs.
    waiting: Cell<Option<Tooltip>>,
    panel: RefCell<Option<Panel>>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[name = "PerryRichTooltip"]
    #[ivars = Hover]
    struct RichTooltip;

    impl RichTooltip {
        #[unsafe(method(mouseEntered:))]
        fn mouse_entered(&self, _event: &AnyObject) {
            self.hide();
            self.wait();
        }

        #[unsafe(method(mouseExited:))]
        fn mouse_exited(&self, _event: &AnyObject) {
            self.hide();
        }

        #[unsafe(method(show))]
        fn show(&self) {
            let hover = self.ivars();
            if tooltip::get(hover.widget) == hover.waiting.get() {
                *hover.panel.borrow_mut() = present(hover.widget);
            } else {
                // Another tooltip took its place, and waits for its own delay.
                self.wait();
            }
        }
    }
);

impl RichTooltip {
    fn new(widget: i64) -> Retained<Self> {
        let this = Self::alloc().set_ivars(Hover {
            widget,
            waiting: Cell::new(None),
            panel: RefCell::new(None),
        });
        unsafe { msg_send![super(this), init] }
    }

    fn wait(&self) {
        let tip = tooltip::get(self.ivars().widget);
        self.ivars().waiting.set(tip);
        if let Some(tip) = tip {
            let _: () = unsafe {
                msg_send![
                    self,
                    performSelector: sel!(show),
                    withObject: std::ptr::null::<AnyObject>(),
                    afterDelay: tip.delay.as_secs_f64()
                ]
            };
        }
    }

    /// End the wait, or take the panel away.
    fn hide(&self) {
        let _: () =
            unsafe { msg_send![class!(NSObject), cancelPreviousPerformRequestsWithTarget: self] };
        self.ivars().panel.take();
    }
}

pub fn watch(widget: i64, first: bool) {
    let Some(view) = get_widget(widget).filter(|_| first) else {
        return;
    };
    let hover = RichTooltip::new(widget);
    // NSTrackingMouseEnteredAndExited | NSTrackingActiveAlways | NSTrackingInVisibleRect, whose
    // area follows the size of the view.
    let options: u64 = 0x01 | 0x80 | 0x200;
    unsafe {
        let area: Retained<AnyObject> = msg_send![
            msg_send![class!(NSTrackingArea), alloc],
            initWithRect: view.bounds(),
            options: options,
            owner: &*hover,
            userInfo: std::ptr::null::<AnyObject>()
        ];
        let _: () = msg_send![&*view, addTrackingArea: &*area];
    }
    keep_alive(&view, &hover);
}

/// A rectangle of the screen, whose `y` grows upwards in AppKit.
fn rect(frame: CGRect) -> Rect {
    Rect {
        x: frame.origin.x,
        y: -(frame.origin.y + frame.size.height),
        width: frame.size.width,
        height: frame.size.height,
    }
}

fn present(widget: i64) -> Option<Panel> {
    let view = get_widget(widget)?;
    let content = get_widget(tooltip::get(widget)?.content)?;
    let window = view.window()?;
    let fitting: CGSize = content.fittingSize();
    let or = |size: f64, default| if size > 0.0 { size } else { default };
    let size = CGSize::new(or(fitting.width, 240.0), or(fitting.height, 80.0));
    let (width, height) = (size.width + 2.0 * PADDING, size.height + 2.0 * PADDING);
    let host = window.convertRectToScreen(view.convertRect_toView(view.bounds(), None));
    unsafe {
        let screen: Retained<AnyObject> = msg_send![&*window, screen];
        let visible: CGRect = msg_send![&*screen, visibleFrame];
        let (x, y) = tooltip::place(rect(host), width, height, rect(visible));
        let frame = CGRect::new(CGPoint::new(x, -(y + height)), CGSize::new(width, height));

        // NSWindowStyleMaskBorderless = 0, NSBackingStoreBuffered = 2
        let panel: Retained<AnyObject> = msg_send![
            msg_send![class!(NSPanel), alloc],
            initWithContentRect: frame,
            styleMask: 0u64,
            backing: 2u64,
            defer: false
        ];
        let _: () = msg_send![&*panel, setReleasedWhenClosed: false];
        let _: () = msg_send![&*panel, setLevel: 3isize]; // NSFloatingWindowLevel
        let _: () = msg_send![&*panel, setOpaque: false];
        let clear: Retained<AnyObject> = msg_send![class!(NSColor), clearColor];
        let _: () = msg_send![&*panel, setBackgroundColor: &*clear];
        let _: () = msg_send![&*panel, setHasShadow: true];
        let _: () = msg_send![&*panel, setHidesOnDeactivate: false];

        let body: Retained<NSView> = msg_send![&*panel, contentView];
        body.setWantsLayer(true);
        let layer: Retained<AnyObject> = msg_send![&*body, layer];
        let _: () = msg_send![&*layer, setCornerRadius: 8.0f64];
        let _: () = msg_send![&*layer, setMasksToBounds: true];
        let background = CgColor::new([0.10, 0.10, 0.10, 0.92]);
        let _: () = msg_send![&*layer, setBackgroundColor: background.as_ptr()];

        content.setFrame(CGRect::new(CGPoint::new(PADDING, PADDING), size));
        body.addSubview(&content);
        let _: () = msg_send![&*panel, orderFront: std::ptr::null::<AnyObject>()];
        Some(Panel(panel))
    }
}
