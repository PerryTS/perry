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
    use perry_ui_apple::widgets::{
        perry_ui_chart_add_data_point, perry_ui_chart_clear_data, perry_ui_chart_create,
        perry_ui_chart_set_title,
    };
    use perry_ui_macos::widgets;

    if std::env::args().any(|arg| arg == "--list") {
        println!("native_chart: test");
        return;
    }
    let _mtm = MainThreadMarker::new().expect("native chart test runs on the main thread");

    const SIZE: f64 = 200.0;
    fn pixels(kind: i64, values: &[f64], points: &[(f64, f64)]) -> Vec<&'static str> {
        let handle = perry_ui_chart_create(kind, SIZE, SIZE);
        for value in values {
            perry_ui_chart_add_data_point(handle, 0, *value);
        }
        paint(handle, points)
    }
    /// Whether the pixel at a fraction of the width and the height, from the top left, is
    /// the colour of the first value (blue), the second (red), or the background.
    fn paint(handle: i64, points: &[(f64, f64)]) -> Vec<&'static str> {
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

    // The plot starts 24 points from each edge, and 22 lower under a title.
    let line = perry_ui_chart_create(0, SIZE, SIZE);
    for value in [5.0, 7.0, 5.0] {
        perry_ui_chart_add_data_point(line, 0, value);
    }
    let peak = [(0.5, 25.0 / SIZE), (0.5, 47.0 / SIZE)];
    assert_eq!(paint(line, &peak), ["first", "background"]);
    let title = perry_ffi::alloc_string("\u{2588}").as_raw() as i64;
    perry_ui_chart_set_title(line, title);
    assert_eq!(paint(line, &peak), ["background", "first"]);
    let dark = |x: f64| paint(line, &[(x, 12.0 / SIZE)])[0] != "background";
    assert!(
        dark(0.5) && !dark(0.4) && !dark(0.6),
        "the title is centered"
    );
    let long = perry_ffi::alloc_string(&"\u{2588}".repeat(99)).as_raw() as i64;
    perry_ui_chart_set_title(line, long);
    assert!(dark(0.02) && dark(0.98), "a long title keeps its start");
    perry_ui_chart_clear_data(line);
    assert_eq!(paint(line, &peak), ["background", "background"]);

    let stack = widgets::vstack::create(0.0);
    widgets::add_child(stack, perry_ui_chart_create(0, 240.0, 160.0));
    let size = widgets::get_widget(stack).unwrap().fittingSize();
    assert_eq!(
        (size.width, size.height),
        (240.0, 160.0),
        "its place in a stack"
    );
    println!("PASS native chart");
}

#[cfg(not(target_os = "macos"))]
fn main() {}
