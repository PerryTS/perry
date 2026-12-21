//! Date field with a stepper, the compact form of the calendar.

use objc2::rc::{Allocated, Retained};
use objc2::runtime::AnyClass;
use objc2::{define_class, msg_send, ClassType};
use objc2_app_kit::{
    NSDatePicker, NSDatePickerCell, NSDatePickerElementFlags, NSDatePickerStyle, NSView,
};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::NSEdgeInsets;
use perry_ui_apple::widgets::date;

pub use date::{get_selected_date, set_date};

define_class!(
    #[unsafe(super(NSDatePicker))]
    #[name = "PerryDatePicker"]
    pub struct PerryDatePicker;

    impl PerryDatePicker {
        // The frame is the box that Perry sizes and decorates. With AppKit's
        // insets (3pt right and 4pt top at the regular control size), a
        // picker pinned to a width would overhang it, and so would its layer
        // border and background.
        #[unsafe(method(alignmentRectInsets))]
        fn alignment_rect_insets(&self) -> NSEdgeInsets {
            NSEdgeInsets { top: 0.0, left: 0.0, bottom: 0.0, right: 0.0 }
        }

        // AppKit subtracts the view's own insets from the cell's size. The
        // field and stepper fill only a stock picker's alignment rect, so the
        // picker hugs that.
        #[unsafe(method(intrinsicContentSize))]
        fn intrinsic_content_size(&self) -> CGSize {
            let size: CGSize = unsafe { msg_send![super(self), intrinsicContentSize] };
            let m = self.stock_alignment_rect_insets();
            CGSize::new(size.width - m.left - m.right, size.height - m.top - m.bottom)
        }

        #[unsafe(method(cellClass))]
        fn cell_class() -> &'static AnyClass {
            PerryDatePickerCell::class()
        }
    }
);

impl PerryDatePicker {
    /// The alignment rect insets that AppKit gives a stock picker.
    fn stock_alignment_rect_insets(&self) -> NSEdgeInsets {
        unsafe { msg_send![super(self), alignmentRectInsets] }
    }
}

define_class!(
    #[unsafe(super(NSDatePickerCell))]
    #[name = "PerryDatePickerCell"]
    pub struct PerryDatePickerCell;

    impl PerryDatePickerCell {
        // The field and stepper draw where a stock picker aligned to the same
        // rect draws them. Clicks follow, because the cell hit-tests against
        // the layout from its last draw, not the rect it tracks in.
        #[unsafe(method(drawWithFrame:inView:))]
        fn draw_with_frame(&self, frame: CGRect, view: &NSView) {
            let frame = cover_margins(frame, view);
            unsafe { msg_send![super(self), drawWithFrame: frame, inView: view] }
        }

        // The focus ring lays out from the frame it is given, not from the
        // last draw. With the picker's own frame, it would stop short of the
        // field by the right inset.
        #[unsafe(method(drawFocusRingMaskWithFrame:inView:))]
        fn draw_focus_ring_mask_with_frame(&self, frame: CGRect, view: &NSView) {
            let frame = cover_margins(frame, view);
            unsafe { msg_send![super(self), drawFocusRingMaskWithFrame: frame, inView: view] }
        }

        #[unsafe(method(focusRingMaskBoundsForFrame:inView:))]
        fn focus_ring_mask_bounds_for_frame(&self, frame: CGRect, view: &NSView) -> CGRect {
            let frame = cover_margins(frame, view);
            unsafe { msg_send![super(self), focusRingMaskBoundsForFrame: frame, inView: view] }
        }
    }
);

/// `frame` grown by the alignment rect insets that AppKit gives a stock
/// picker. The margins are blank, so the cell draws nothing outside `frame`.
fn cover_margins(frame: CGRect, view: &NSView) -> CGRect {
    let Some(picker) = view.downcast_ref::<PerryDatePicker>() else {
        return frame;
    };
    let m = picker.stock_alignment_rect_insets();
    let origin_side = if view.isFlipped() { m.top } else { m.bottom };
    CGRect::new(
        CGPoint::new(frame.origin.x - m.left, frame.origin.y - origin_side),
        CGSize::new(
            frame.size.width + m.left + m.right,
            frame.size.height + m.top + m.bottom,
        ),
    )
}

pub fn create(year: i64, month: i64, on_change: f64) -> i64 {
    unsafe {
        let picker: Allocated<PerryDatePicker> = msg_send![PerryDatePicker::class(), alloc];
        let frame = CGRect::new(CGPoint::new(0.0, 0.0), CGSize::new(140.0, 24.0));
        let picker: Retained<PerryDatePicker> = msg_send![picker, initWithFrame: frame];
        let _: () = msg_send![&*picker, setDatePickerStyle: NSDatePickerStyle::TextFieldAndStepper];
        let _: () =
            msg_send![&*picker, setDatePickerElements: NSDatePickerElementFlags::YearMonthDay];
        date::adopt(
            Retained::cast_unchecked::<NSView>(picker),
            year,
            month,
            on_change,
        )
    }
}
