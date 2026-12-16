//! Canvas: a view that records drawing calls and replays them in `drawRect:`. The view puts
//! its origin at the top left on every system, and its recording ends with it.

mod draw;
mod image;
mod text;

pub use image::load as load_image;

use super::{graphics, size, NativeView};
use objc2::rc::Retained;
use objc2::{define_class, msg_send, DefinedClass, MainThreadOnly};
use objc2_core_foundation::{CGRect, CGSize};
use objc2_foundation::MainThreadMarker;
use perry_ui::canvas::Recording;
use std::cell::RefCell;

pub struct Canvas {
    size: CGSize,
    recording: RefCell<Recording>,
}

define_class!(
    #[unsafe(super(NativeView))]
    #[name = "PerryCanvasView"]
    #[ivars = Canvas]
    pub struct PerryCanvasView;

    impl PerryCanvasView {
        #[cfg(target_os = "macos")]
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }

        #[unsafe(method(drawRect:))]
        fn draw_rect(&self, _dirty: CGRect) {
            let canvas = self.ivars();
            unsafe {
                let ctx = graphics::current_context();
                if !ctx.is_null() {
                    let bounds = self.bounds().size;
                    let mut recording = canvas.recording.borrow_mut();
                    let frame = recording.next_frame((bounds.width, bounds.height));
                    draw::draw(ctx, frame, canvas.size);
                }
            }
        }
    }
);

/// Create a Canvas of a fixed size.
pub fn create(width: f64, height: f64) -> i64 {
    let mtm = MainThreadMarker::new().expect("perry/ui must run on the main thread");
    let frame = super::frame(width, height);
    let this = PerryCanvasView::alloc(mtm).set_ivars(Canvas {
        size: frame.size,
        recording: RefCell::default(),
    });
    let view: Retained<PerryCanvasView> = unsafe { msg_send![super(this), initWithFrame: frame] };
    #[cfg(not(target_os = "macos"))]
    {
        view.setOpaque(false);
        // UIViewContentModeRedraw: a new size draws again instead of scaling the old pixels.
        let _: () = unsafe { msg_send![&*view, setContentMode: 3isize] };
    }
    view.setTranslatesAutoresizingMaskIntoConstraints(false);
    let handle = super::register_widget(view.into_super());
    size::set_width(handle, width);
    size::set_height(handle, height);
    handle
}

/// Run `change` on the recording behind `handle`, and draw again when it asks for it.
pub fn update(handle: i64, change: impl FnOnce(&mut Recording) -> bool) {
    let Some(view) = super::get_widget(handle) else {
        return;
    };
    let Some(canvas) = view.downcast_ref::<PerryCanvasView>() else {
        return;
    };
    if change(&mut canvas.ivars().recording.borrow_mut()) {
        graphics::redraw(canvas);
    }
}
