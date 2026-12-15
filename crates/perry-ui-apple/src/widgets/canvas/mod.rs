//! Canvas: a view that records drawing calls and replays them in `drawRect:`. The view puts
//! its origin at the top left on every system, and its recording ends with it.

mod command;
mod draw;
mod image;
mod text;

pub(super) use command::{Area, DrawCommand};
pub use image::load as load_image;

use super::graphics;
use super::NativeView;
use command::Recording;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{define_class, msg_send, DefinedClass, MainThreadOnly};
use objc2_core_foundation::{CGRect, CGSize};
use objc2_foundation::MainThreadMarker;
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
                    draw::draw(ctx, canvas.recording.borrow_mut().next_frame(), canvas.size);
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
    view.setOpaque(false);
    view.setTranslatesAutoresizingMaskIntoConstraints(false);
    unsafe {
        let anchors: [Retained<AnyObject>; 2] = [
            msg_send![&*view, widthAnchor],
            msg_send![&*view, heightAnchor],
        ];
        for (anchor, length) in anchors.iter().zip([width, height]) {
            let constraint: Retained<AnyObject> =
                msg_send![&**anchor, constraintEqualToConstant: length];
            let _: () = msg_send![&*constraint, setActive: true];
        }
    }
    super::register_widget(view.into_super())
}

/// Run `change` on the recording behind `handle`, and draw again when it asks for it.
fn update(handle: i64, change: impl FnOnce(&mut Recording) -> bool) {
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

pub(super) fn record(handle: i64, command: DrawCommand) {
    update(handle, |recording| {
        let renders = command.renders();
        recording.push(command);
        renders
    });
}

/// Forget everything drawn and keep colours, width, font and path.
pub fn clear(handle: i64) {
    update(handle, |recording| {
        recording.clear();
        true
    });
}

/// An invalid font spec keeps the previous font, as HTML canvas does.
pub fn set_font(handle: i64, spec: *const u8) {
    let spec = unsafe { perry_ffi::copy_string_from_raw(spec) };
    if let Some(font) = perry_ui::canvas_font::parse_canvas_font(&spec) {
        record(handle, DrawCommand::SetFont(font));
    }
}

pub fn fill_text(handle: i64, text: *const u8, x: f64, y: f64) {
    if x.is_finite() && y.is_finite() {
        let text = unsafe { perry_ffi::copy_string_from_raw(text) };
        record(handle, DrawCommand::FillText { text, x, y });
    }
}

pub(super) fn draw_image(handle: i64, image: i64, source: Area, target: Area) {
    let image = image::handle_from_arg(image);
    record(
        handle,
        DrawCommand::DrawImage {
            image,
            source,
            target,
        },
    );
}
