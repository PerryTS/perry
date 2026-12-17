//! The 2D canvas. A backend's canvas module keeps a `crate::canvas::Recording` per canvas,
//! paints it, and provides `create`, `load_image` and `update`, which runs a change on the
//! recording behind a handle and draws the canvas again when the change answers so.

#[macro_export]
macro_rules! export_canvas {
    ($($canvas:ident)::+) => {
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_canvas_create(width: f64, height: f64) -> i64 {
            $($canvas)::+::create(width, height)
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_canvas_clear(h: i64) {
            $($canvas)::+::update(h, |canvas| canvas.clear());
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_canvas_begin_path(h: i64) {
            $($canvas)::+::update(h, |canvas| {
                canvas.record($crate::canvas::DrawCommand::BeginPath)
            });
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_canvas_move_to(h: i64, x: f64, y: f64) {
            $($canvas)::+::update(h, |canvas| {
                canvas.record($crate::canvas::DrawCommand::MoveTo(x, y))
            });
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_canvas_line_to(h: i64, x: f64, y: f64) {
            $($canvas)::+::update(h, |canvas| {
                canvas.record($crate::canvas::DrawCommand::LineTo(x, y))
            });
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_canvas_arc(
            h: i64,
            x: f64,
            y: f64,
            r: f64,
            start: f64,
            end: f64,
        ) {
            $($canvas)::+::update(h, |canvas| canvas.arc(x, y, r, start, end));
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_canvas_close_path(h: i64) {
            $($canvas)::+::update(h, |canvas| {
                canvas.record($crate::canvas::DrawCommand::ClosePath)
            });
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_canvas_stroke(
            h: i64,
            r: f64,
            g: f64,
            b: f64,
            a: f64,
            line_width: f64,
        ) {
            $($canvas)::+::update(h, |canvas| {
                canvas.record($crate::canvas::DrawCommand::Stroke {
                    color: [r, g, b, a],
                    line_width,
                })
            });
        }

        /// `direction` is 0 for top to bottom and 1 for left to right.
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_canvas_fill_gradient(
            h: i64,
            r1: f64,
            g1: f64,
            b1: f64,
            a1: f64,
            r2: f64,
            g2: f64,
            b2: f64,
            a2: f64,
            direction: f64,
        ) {
            $($canvas)::+::update(h, |canvas| {
                canvas.record($crate::canvas::DrawCommand::FillGradient {
                    from: [r1, g1, b1, a1],
                    to: [r2, g2, b2, a2],
                    horizontal: direction >= 0.5,
                })
            });
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_canvas_set_fill_color(h: i64, r: f64, g: f64, b: f64, a: f64) {
            $($canvas)::+::update(h, |canvas| {
                canvas.record($crate::canvas::DrawCommand::SetFillColor([r, g, b, a]))
            });
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_canvas_set_stroke_color(h: i64, r: f64, g: f64, b: f64, a: f64) {
            $($canvas)::+::update(h, |canvas| {
                canvas.record($crate::canvas::DrawCommand::SetStrokeColor([r, g, b, a]))
            });
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_canvas_set_line_width(h: i64, width: f64) {
            $($canvas)::+::update(h, |canvas| canvas.set_line_width(width));
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_canvas_fill(h: i64) {
            $($canvas)::+::update(h, |canvas| canvas.record($crate::canvas::DrawCommand::FillPath));
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_canvas_stroke_path(h: i64) {
            $($canvas)::+::update(h, |canvas| {
                canvas.record($crate::canvas::DrawCommand::StrokePath)
            });
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_canvas_fill_rect(handle: i64, x: f64, y: f64, w: f64, h: f64) {
            let area = $crate::canvas::Area { x, y, w, h };
            $($canvas)::+::update(handle, |canvas| {
                canvas.rect(area, $crate::canvas::DrawCommand::FillRect)
            });
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_canvas_stroke_rect(handle: i64, x: f64, y: f64, w: f64, h: f64) {
            let area = $crate::canvas::Area { x, y, w, h };
            $($canvas)::+::update(handle, |canvas| {
                canvas.rect(area, $crate::canvas::DrawCommand::StrokeRect)
            });
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_canvas_clear_rect(handle: i64, x: f64, y: f64, w: f64, h: f64) {
            let area = $crate::canvas::Area { x, y, w, h };
            $($canvas)::+::update(handle, |canvas| {
                canvas.rect(area, $crate::canvas::DrawCommand::ClearRect)
            });
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_canvas_set_font(h: i64, spec: i64) {
            let spec = $crate::canvas::text(spec);
            $($canvas)::+::update(h, |canvas| canvas.set_font(&spec));
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_canvas_fill_text(h: i64, text: i64, x: f64, y: f64) {
            let text = $crate::canvas::text(text);
            $($canvas)::+::update(h, |canvas| canvas.fill_text(text, x, y));
        }

        /// Load an image for `drawImage`. Returns a promise.
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_load_image(path: i64) -> i64 {
            $($canvas)::+::load_image($crate::canvas::text(path))
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_canvas_draw_image(
            h: i64,
            image: i64,
            sx: f64,
            sy: f64,
            sw: f64,
            sh: f64,
            dx: f64,
            dy: f64,
            dw: f64,
            dh: f64,
        ) {
            let area = |x, y, w, h| $crate::canvas::Area { x, y, w, h };
            let command = $crate::canvas::DrawCommand::DrawImage {
                image: $crate::canvas::images::handle_from_arg(image),
                source: area(sx, sy, sw, sh),
                target: area(dx, dy, dw, dh),
            };
            $($canvas)::+::update(h, |canvas| canvas.record(command));
        }
    };
}
