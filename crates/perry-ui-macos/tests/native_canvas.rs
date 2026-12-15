// What a Canvas paints, read back from a bitmap. AppKit requires the main thread, so this
// is a harness = false binary.

#[cfg(target_os = "macos")]
fn main() {
    use objc2::msg_send;
    use objc2::rc::Retained;
    use objc2::runtime::AnyObject;
    use objc2_foundation::MainThreadMarker;
    use perry_runtime as _; // links the runtime symbols
    use perry_ui_apple::widgets::*;
    use perry_ui_macos::widgets::get_widget;
    use std::f64::consts::{FRAC_PI_2, PI, TAU};

    if std::env::args().any(|arg| arg == "--list") {
        println!("native_canvas: test");
        return;
    }
    let _mtm = MainThreadMarker::new().expect("native canvas test runs on the main thread");

    unsafe extern "C" {
        fn js_string_from_bytes(data: *const u8, len: u32) -> *mut std::ffi::c_void;
        fn js_runtime_install_compiled();
    }
    // `loadImage` resolves a promise, which a program's generated code installs.
    unsafe { js_runtime_install_compiled() };
    let js = |text: &str| unsafe { js_string_from_bytes(text.as_ptr(), text.len() as u32) as i64 };

    const SIZE: f64 = 100.0;
    let canvas = || perry_ui_canvas_create(SIZE, SIZE);
    /// The dominant channel at each point, or "clear" where nothing is painted.
    fn paint(handle: i64, points: &[(f64, f64)]) -> Vec<&'static str> {
        let view = get_widget(handle).expect("Canvas widget is registered");
        let bounds = view.bounds();
        unsafe {
            let bitmap: Retained<AnyObject> =
                msg_send![&*view, bitmapImageRepForCachingDisplayInRect: bounds];
            let _: () = msg_send![&*view, cacheDisplayInRect: bounds, toBitmapImageRep: &*bitmap];
            let wide: isize = msg_send![&*bitmap, pixelsWide];
            points
                .iter()
                .map(|(x, y)| {
                    let scale = wide as f64 / SIZE;
                    let color: Retained<AnyObject> = msg_send![
                        &*bitmap,
                        colorAtX: (x * scale) as isize,
                        y: (y * scale) as isize
                    ];
                    let alpha: f64 = msg_send![&*color, alphaComponent];
                    let red: f64 = msg_send![&*color, redComponent];
                    let green: f64 = msg_send![&*color, greenComponent];
                    let blue: f64 = msg_send![&*color, blueComponent];
                    if alpha < 0.5 {
                        "clear"
                    } else if red > green && red > blue {
                        "red"
                    } else if blue > green {
                        "blue"
                    } else {
                        "other"
                    }
                })
                .collect()
        }
    }

    let c = canvas();
    perry_ui_canvas_set_fill_color(c, 1.0, 0.0, 0.0, 1.0);
    perry_ui_canvas_fill_rect(c, 0.0, 0.0, 50.0, 20.0);
    perry_ui_canvas_clear_rect(c, 0.0, 0.0, 10.0, 20.0);
    perry_ui_canvas_clear_rect(c, f64::NAN, 0.0, f64::INFINITY, 20.0);
    perry_ui_canvas_fill_rect(c, 0.0, 50.0, f64::INFINITY, 10.0);
    perry_ui_canvas_fill_rect(c, 90.0, 90.0, -10.0, -10.0);
    assert_eq!(
        paint(
            c,
            &[
                (5.0, 10.0),
                (30.0, 10.0),
                (30.0, 90.0),
                (30.0, 55.0),
                (85.0, 85.0)
            ]
        ),
        ["clear", "red", "clear", "clear", "red"],
        "y runs down, clearRect clears only its area, and a non-finite rect draws nothing"
    );

    perry_ui_canvas_fill_rect(c, 0.0, 80.0, 50.0, 20.0);
    assert_eq!(
        paint(c, &[(30.0, 90.0), (30.0, 10.0)]),
        ["red", "clear"],
        "the next frame keeps the fill colour and starts empty"
    );

    let c = canvas();
    perry_ui_canvas_set_fill_color(c, 0.0, 0.0, 1.0, 1.0);
    perry_ui_canvas_move_to(c, 50.0, 50.0);
    perry_ui_canvas_arc(c, 50.0, 50.0, 40.0, 0.0, FRAC_PI_2);
    perry_ui_canvas_arc(c, 50.0, 50.0, f64::NAN, 0.0, PI);
    perry_ui_canvas_fill(c);
    let quarters = [(65.0, 65.0), (35.0, 65.0), (35.0, 35.0), (65.0, 35.0)];
    assert_eq!(
        paint(c, &quarters),
        ["blue", "clear", "clear", "clear"],
        "an arc from 0 runs clockwise, so a quarter turn is the bottom right"
    );

    let c = canvas();
    perry_ui_canvas_arc(c, 50.0, 50.0, 40.0, 0.0, TAU);
    for width in [10.0, 0.0, f64::NAN, -1.0, f64::INFINITY] {
        perry_ui_canvas_set_line_width(c, width);
    }
    perry_ui_canvas_set_stroke_color(c, 1.0, 0.0, 0.0, 1.0);
    perry_ui_canvas_stroke_path(c);
    assert_eq!(
        paint(c, &[(50.0, 13.0), (50.0, 18.0), (50.0, 50.0)]),
        ["red", "clear", "clear"],
        "an invalid line width keeps the previous one"
    );

    let c = canvas();
    perry_ui_canvas_move_to(c, 0.0, 40.0);
    perry_ui_canvas_line_to(c, 100.0, 40.0);
    perry_ui_canvas_fill_gradient(c, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 1.0, 0.0);
    assert_eq!(
        paint(c, &[(50.0, 20.0), (50.0, 43.0), (50.0, 95.0)]),
        ["clear", "red", "blue"],
        "a gradient fills from the line to the bottom edge, first colour on top"
    );

    let c = canvas();
    perry_ui_canvas_set_fill_color(c, 1.0, 0.0, 0.0, 1.0);
    perry_ui_canvas_set_font(c, js("bold 80px Menlo"));
    perry_ui_canvas_set_font(c, js("Menlo"));
    perry_ui_canvas_fill_text(c, js("I"), 0.0, 70.0);
    let column = |from: i32, to: i32| (from..to).map(|y| (24.0, y as f64)).collect::<Vec<_>>();
    assert!(
        paint(c, &column(20, 65)).iter().all(|ink| *ink == "red"),
        "an I stands upright on its baseline"
    );
    assert!(paint(c, &column(73, 100)).iter().all(|ink| *ink == "clear"));

    // A 24-bit BMP of one red pixel over a blue one; its rows run bottom up.
    let mut bmp = vec![0u8; 62];
    bmp[0..2].copy_from_slice(b"BM");
    for (at, value) in [(2, 62), (10, 54), (14, 40), (18, 1), (22, 2), (34, 8)] {
        bmp[at..at + 4].copy_from_slice(&u32::to_le_bytes(value));
    }
    (bmp[26], bmp[28]) = (1, 24);
    (bmp[54], bmp[60]) = (255, 255);
    let file = std::env::temp_dir().join(format!("perry-canvas-{}.bmp", std::process::id()));
    std::fs::write(&file, bmp).unwrap();
    perry_ui_load_image(js(file.to_str().unwrap()));
    std::fs::remove_file(&file).unwrap();
    const FIRST_IMAGE: i64 = 1;
    let c = canvas();
    perry_ui_canvas_draw_image(c, FIRST_IMAGE, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 40.0, 80.0);
    perry_ui_canvas_draw_image(c, FIRST_IMAGE, 0.0, 1.0, 1.0, 1.0, 60.0, 0.0, 40.0, 40.0);
    assert_eq!(
        paint(c, &[(20.0, 5.0), (20.0, 75.0), (80.0, 20.0), (80.0, 60.0)]),
        ["red", "blue", "blue", "clear"],
        "an image draws upright, and its source rect counts from its top"
    );
}

#[cfg(not(target_os = "macos"))]
fn main() {}
