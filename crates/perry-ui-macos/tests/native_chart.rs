// A chart puts its origin at the top left, as on UIKit: bars stand on the bottom of the
// plot and a pie starts at 12 o'clock. AppKit requires the main thread, so this is a
// harness = false binary.

#[cfg(target_os = "macos")]
fn main() {
    use objc2::rc::Retained;
    use objc2::runtime::AnyObject;
    use objc2::{class, msg_send};
    use objc2_foundation::MainThreadMarker;
    use perry_runtime as _; // links the runtime symbols
    use perry_ui_macos::widgets;

    if std::env::args().any(|arg| arg == "--list") {
        println!("native_chart: test");
        return;
    }
    let _mtm = MainThreadMarker::new().expect("native chart test runs on the main thread");

    const SIZE: f64 = 200.0;
    /// Whether the pixel at a fraction of the width and the height, from the top left, is
    /// the colour of the first value (blue), the second (red), or the background.
    fn pixels(kind: i64, values: &[f64], points: &[(f64, f64)]) -> Vec<&'static str> {
        let handle = perry_ui_apple::widgets::perry_ui_chart_create(kind, SIZE, SIZE);
        for value in values {
            perry_ui_apple::widgets::perry_ui_chart_add_data_point(handle, 0, *value);
        }
        let view = widgets::get_widget(handle).expect("Chart widget is registered");
        let bounds = view.bounds();
        unsafe {
            let bitmap: Retained<AnyObject> =
                msg_send![&*view, bitmapImageRepForCachingDisplayInRect: bounds];
            let _: () = msg_send![&*view, cacheDisplayInRect: bounds, toBitmapImageRep: &*bitmap];
            let wide: isize = msg_send![&*bitmap, pixelsWide];
            let high: isize = msg_send![&*bitmap, pixelsHigh];
            points
                .iter()
                .map(|(x, y)| {
                    let color: Retained<AnyObject> = msg_send![
                        &*bitmap,
                        colorAtX: (x * wide as f64) as isize,
                        y: (y * high as f64) as isize
                    ];
                    let space: Retained<AnyObject> =
                        msg_send![class!(NSColorSpace), sRGBColorSpace];
                    let color: Retained<AnyObject> =
                        msg_send![&*color, colorUsingColorSpace: &*space];
                    let red: f64 = msg_send![&*color, redComponent];
                    let blue: f64 = msg_send![&*color, blueComponent];
                    if red > 0.9 && blue > 0.9 {
                        "background"
                    } else if blue > red {
                        "first"
                    } else {
                        "second"
                    }
                })
                .collect()
        }
    }

    assert_eq!(
        pixels(1, &[1.0, 4.0], &[(0.3, 0.8), (0.3, 0.25), (0.7, 0.25)]),
        ["first", "background", "second"],
        "a short bar leaves the top of the plot empty"
    );
    assert_eq!(
        pixels(
            2,
            &[1.0, 3.0],
            &[(0.6, 0.4), (0.6, 0.6), (0.4, 0.6), (0.4, 0.4)]
        ),
        ["first", "second", "second", "second"],
        "the first quarter runs from 12 to 3 o'clock"
    );
}

#[cfg(not(target_os = "macos"))]
fn main() {}
