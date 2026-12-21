//! What every view has: its opacity, its place and whether it takes input.

use super::{get_widget, NativeView};
use objc2::{msg_send, sel};
use objc2_core_foundation::CGRect;
use perry_ui::geisterhand::Frame;

pub fn set_opacity(handle: i64, alpha: f64) {
    if let Some(view) = get_widget(handle) {
        #[cfg(target_os = "macos")]
        let _: () = unsafe { msg_send![&*view, setAlphaValue: alpha] };
        #[cfg(not(target_os = "macos"))]
        let _: () = unsafe { msg_send![&*view, setAlpha: alpha] };
    }
}

/// `control` is the one inside, for a widget that wraps it. A text view has no enabled state, so
/// it stops being editable. A container has neither and stays as it is.
pub fn set_enabled(control: &NativeView, enabled: bool) {
    unsafe {
        if msg_send![control, respondsToSelector: sel!(setEnabled:)] {
            let _: () = msg_send![control, setEnabled: enabled];
        } else if msg_send![control, respondsToSelector: sel!(setEditable:)] {
            let _: () = msg_send![control, setEditable: enabled];
        }
    }
}

/// How much the widget resists growing past its content, on both axes: 1 to 1000.
pub fn set_hugging_priority(handle: i64, priority: f64) {
    let Some(view) = get_widget(handle) else {
        return;
    };
    let priority = priority as f32;
    // 0 is horizontal and 1 is vertical.
    for axis in [0isize, 1] {
        #[cfg(target_os = "macos")]
        let _: () =
            unsafe { msg_send![&*view, setContentHuggingPriority: priority, forOrientation: axis] };
        #[cfg(not(target_os = "macos"))]
        let _: () =
            unsafe { msg_send![&*view, setContentHuggingPriority: priority, forAxis: axis] };
    }
}

/// What Geisterhand reports about the place of a widget.
pub fn geisterhand_frame(handle: i64, view: &NativeView) -> Frame {
    let frame: CGRect = unsafe { msg_send![view, frame] };
    Frame {
        handle,
        visible: !view.isHidden(),
        x: frame.origin.x,
        y: frame.origin.y,
        width: frame.size.width,
        height: frame.size.height,
    }
}
