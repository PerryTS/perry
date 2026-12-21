/// Opaque handle to a UI widget (used as i64 in FFI)
pub type WidgetHandle = i64;

/// Drop the callbacks of a widget that goes away. Its native view can outlive it and still get
/// an event.
pub fn release(widget: WidgetHandle) {
    crate::gallery::release(widget);
    crate::navigation::release(widget);
    crate::pointer::release(widget);
    crate::resize::release(widget);
    crate::scroll_view::release(widget);
    crate::tooltip::release(widget);
    crate::webview::release(widget);
}

/// Widget type discriminant
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WidgetKind {
    Text = 0,
    Button = 1,
    VStack = 2,
    HStack = 3,
    Spacer = 4,
}
