//! Line, bar and pie charts drawn with CoreGraphics in `drawRect:`. The view puts
//! its origin at the top left on every system.

#[cfg(target_os = "macos")]
use objc2::encode::{Encoding, RefEncode};
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{class, define_class, msg_send, DefinedClass, MainThreadOnly};
use objc2_core_foundation::{CGFloat, CGPoint, CGRect, CGSize};
use objc2_foundation::{MainThreadMarker, NSString};
use std::cell::RefCell;
use std::ffi::c_void;

use super::{get_widget, NativeView};

#[derive(Copy, Clone)]
enum ChartKind {
    Line,
    Bar,
    Pie,
}

pub struct Chart {
    kind: ChartKind,
    title: RefCell<String>,
    values: RefCell<Vec<f64>>,
}

define_class!(
    #[unsafe(super(NativeView))]
    #[name = "PerryChartView"]
    #[ivars = Chart]
    pub struct PerryChartView;

    impl PerryChartView {
        #[cfg(target_os = "macos")]
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }

        #[unsafe(method(drawRect:))]
        fn draw_rect(&self, _dirty: CGRect) {
            unsafe { draw_chart(self.ivars(), msg_send![self, bounds]) }
        }
    }
);

unsafe extern "C" {
    #[cfg(not(target_os = "macos"))]
    fn UIGraphicsGetCurrentContext() -> *mut c_void;
    fn CGContextSetLineWidth(c: *mut c_void, width: CGFloat);
    fn CGContextFillRect(c: *mut c_void, rect: CGRect);
    fn CGContextBeginPath(c: *mut c_void);
    fn CGContextMoveToPoint(c: *mut c_void, x: CGFloat, y: CGFloat);
    fn CGContextAddLineToPoint(c: *mut c_void, x: CGFloat, y: CGFloat);
    fn CGContextStrokePath(c: *mut c_void);
    fn CGContextFillPath(c: *mut c_void);
    fn CGContextAddArc(
        c: *mut c_void,
        x: CGFloat,
        y: CGFloat,
        radius: CGFloat,
        start: CGFloat,
        end: CGFloat,
        clockwise: i32,
    );
    fn CGContextClosePath(c: *mut c_void);
}

#[cfg(not(target_os = "macos"))]
unsafe fn current_context() -> *mut c_void {
    UIGraphicsGetCurrentContext()
}

/// CoreGraphics' opaque context, typed so that AppKit's `-CGContext` passes a
/// debug build's message check.
#[cfg(target_os = "macos")]
#[repr(C)]
struct CGContext {
    _private: [u8; 0],
}

#[cfg(target_os = "macos")]
unsafe impl RefEncode for CGContext {
    const ENCODING_REF: Encoding = Encoding::Pointer(&Encoding::Struct("CGContext", &[]));
}

#[cfg(target_os = "macos")]
unsafe fn current_context() -> *mut c_void {
    let current: *mut AnyObject = msg_send![class!(NSGraphicsContext), currentContext];
    if current.is_null() {
        return std::ptr::null_mut();
    }
    let context: *mut CGContext = msg_send![current, CGContext];
    context.cast()
}

type Rgb = (CGFloat, CGFloat, CGFloat);

/// An opaque sRGB `NSColor` or `UIColor`.
unsafe fn color((r, g, b): Rgb) -> Retained<AnyObject> {
    #[cfg(target_os = "macos")]
    return msg_send![class!(NSColor), colorWithSRGBRed: r, green: g, blue: b, alpha: 1.0f64];
    #[cfg(not(target_os = "macos"))]
    return msg_send![class!(UIColor), colorWithRed: r, green: g, blue: b, alpha: 1.0f64];
}

unsafe fn set_fill(rgb: Rgb) {
    let _: () = msg_send![&*color(rgb), setFill];
}

unsafe fn set_stroke(rgb: Rgb) {
    let _: () = msg_send![&*color(rgb), setStroke];
}

const PADDING: CGFloat = 24.0;
const WHITE: Rgb = (1.0, 1.0, 1.0);
const AXIS: Rgb = (0.7, 0.7, 0.7);
const TITLE: Rgb = (0.1, 0.1, 0.1);
const PALETTE: [Rgb; 8] = [
    (0.20, 0.55, 0.92),
    (0.94, 0.38, 0.40),
    (0.32, 0.78, 0.42),
    (0.95, 0.69, 0.20),
    (0.62, 0.42, 0.86),
    (0.18, 0.74, 0.78),
    (0.86, 0.40, 0.62),
    (0.55, 0.55, 0.55),
];

unsafe fn draw_chart(chart: &Chart, bounds: CGRect) {
    let ctx = current_context();
    if ctx.is_null() {
        return;
    }
    set_fill(WHITE);
    CGContextFillRect(ctx, bounds);

    let title = chart.title.borrow();
    let title_band = if title.is_empty() { 0.0 } else { 22.0 };
    if !title.is_empty() {
        let band = CGRect::new(
            CGPoint::new(bounds.origin.x, 4.0),
            CGSize::new(bounds.size.width, 18.0),
        );
        draw_title(&title, band);
    }

    let values = chart.values.borrow();
    if values.is_empty() {
        return;
    }
    let plot = CGRect::new(
        CGPoint::new(PADDING, PADDING + title_band),
        CGSize::new(
            (bounds.size.width - 2.0 * PADDING).max(1.0),
            (bounds.size.height - 2.0 * PADDING - title_band).max(1.0),
        ),
    );
    match chart.kind {
        ChartKind::Line => draw_line(ctx, plot, &values),
        ChartKind::Bar => draw_bars(ctx, plot, &values),
        ChartKind::Pie => draw_pie(ctx, plot, &values),
    }
}

unsafe fn draw_line(ctx: *mut c_void, plot: CGRect, values: &[f64]) {
    let max = values.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let min = values.iter().copied().fold(f64::INFINITY, f64::min);
    let range = if (max - min).abs() < 1e-9 {
        1.0
    } else {
        max - min
    };
    let dx = if values.len() > 1 {
        plot.size.width / (values.len() as f64 - 1.0)
    } else {
        0.0
    };
    let bottom = plot.origin.y + plot.size.height;

    set_stroke(AXIS);
    CGContextSetLineWidth(ctx, 1.0);
    CGContextBeginPath(ctx);
    CGContextMoveToPoint(ctx, plot.origin.x, bottom);
    CGContextAddLineToPoint(ctx, plot.origin.x + plot.size.width, bottom);
    CGContextStrokePath(ctx);

    set_stroke(PALETTE[0]);
    CGContextSetLineWidth(ctx, 2.0);
    CGContextBeginPath(ctx);
    for (i, value) in values.iter().enumerate() {
        let x = plot.origin.x + i as f64 * dx;
        let y = bottom - (value - min) / range * plot.size.height;
        if i == 0 {
            CGContextMoveToPoint(ctx, x, y);
        } else {
            CGContextAddLineToPoint(ctx, x, y);
        }
    }
    CGContextStrokePath(ctx);
}

unsafe fn draw_bars(ctx: *mut c_void, plot: CGRect, values: &[f64]) {
    let max = values.iter().copied().fold(0.0, f64::max);
    if max <= 0.0 {
        return;
    }
    let slot = plot.size.width / values.len() as f64;
    let (bar, gap) = (slot * 0.7, slot * 0.3);
    for (i, value) in values.iter().enumerate() {
        let height = value / max * plot.size.height;
        let origin = CGPoint::new(
            plot.origin.x + i as f64 * slot + gap / 2.0,
            plot.origin.y + plot.size.height - height,
        );
        set_fill(PALETTE[i % PALETTE.len()]);
        CGContextFillRect(ctx, CGRect::new(origin, CGSize::new(bar, height)));
    }
}

/// Slices run clockwise from 12 o'clock.
unsafe fn draw_pie(ctx: *mut c_void, plot: CGRect, values: &[f64]) {
    let total: f64 = values.iter().sum();
    if total <= 0.0 {
        return;
    }
    let cx = plot.origin.x + plot.size.width / 2.0;
    let cy = plot.origin.y + plot.size.height / 2.0;
    let radius = (plot.size.width.min(plot.size.height) / 2.0 - 4.0).max(0.0);

    let mut start = -std::f64::consts::FRAC_PI_2;
    for (i, value) in values.iter().enumerate() {
        let end = start + value / total * std::f64::consts::TAU;
        set_fill(PALETTE[i % PALETTE.len()]);
        CGContextBeginPath(ctx);
        CGContextMoveToPoint(ctx, cx, cy);
        // The flipped axis turns CoreGraphics' counterclockwise into clockwise.
        CGContextAddArc(ctx, cx, cy, radius, start, end, 0);
        CGContextClosePath(ctx);
        CGContextFillPath(ctx);
        start = end;
    }
}

unsafe fn draw_title(title: &str, rect: CGRect) {
    #[cfg(target_os = "macos")]
    let font_class = class!(NSFont);
    #[cfg(not(target_os = "macos"))]
    let font_class = class!(UIFont);
    let font: Retained<AnyObject> = msg_send![font_class, systemFontOfSize: 14.0f64];

    // NSTextAlignmentCenter is 2 only in the Intel macOS ABI.
    let center: isize = if cfg!(all(target_os = "macos", target_arch = "x86_64")) {
        2
    } else {
        1
    };
    let paragraph: Retained<AnyObject> = msg_send![class!(NSMutableParagraphStyle), new];
    let _: () = msg_send![&*paragraph, setAlignment: center];

    let attributes: Retained<AnyObject> = msg_send![class!(NSMutableDictionary), new];
    for (key, value) in [
        ("NSFont", font),
        ("NSParagraphStyle", paragraph),
        ("NSColor", color(TITLE)),
    ] {
        let _: () = msg_send![&*attributes, setObject: &*value, forKey: &*NSString::from_str(key)];
    }
    let _: () = msg_send![
        &*NSString::from_str(title),
        drawInRect: rect,
        withAttributes: &*attributes
    ];
}

pub fn create(kind: i64, width: f64, height: f64) -> i64 {
    let mtm = MainThreadMarker::new().expect("perry/ui must run on the main thread");
    let this = PerryChartView::alloc(mtm).set_ivars(Chart {
        kind: match kind {
            1 => ChartKind::Bar,
            2 => ChartKind::Pie,
            _ => ChartKind::Line,
        },
        title: RefCell::default(),
        values: RefCell::default(),
    });
    let frame = super::frame(width.max(40.0), height.max(40.0));
    let view: Retained<PerryChartView> = unsafe { msg_send![super(this), initWithFrame: frame] };
    super::register_widget(view.into_super())
}

/// Change the chart behind `handle` and draw it again.
fn update(handle: i64, change: impl FnOnce(&Chart)) {
    let Some(view) = get_widget(handle) else {
        return;
    };
    let Some(view) = view.downcast_ref::<PerryChartView>() else {
        return;
    };
    change(view.ivars());
    #[cfg(target_os = "macos")]
    view.setNeedsDisplay(true);
    #[cfg(not(target_os = "macos"))]
    view.setNeedsDisplay();
}

// shortcut: the label is not drawn, add it to `Chart` with axis labels.
pub fn add_data_point(handle: i64, _label_ptr: *const u8, value: f64) {
    update(handle, |chart| chart.values.borrow_mut().push(value));
}

pub fn clear_data(handle: i64) {
    update(handle, |chart| chart.values.borrow_mut().clear());
}

pub fn set_title(handle: i64, title_ptr: *const u8) {
    let title = unsafe { perry_ffi::copy_string_from_raw(title_ptr) };
    update(handle, |chart| *chart.title.borrow_mut() = title);
}

pub fn reload(handle: i64) {
    update(handle, |_| {});
}
