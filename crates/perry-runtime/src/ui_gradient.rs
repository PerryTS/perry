//! `gradient: { angle }` follows CSS `linear-gradient(<angle>deg, ...)`: 0 runs
//! bottom to top, 90 left to right, 180 top to bottom, 270 right to left. The
//! web draws the exact angle; every other backend draws the two axes of
//! `widgetSetBackgroundGradient`, and this module is the one place that
//! reduces an angle to one of them.

/// The angle CSS is given. A non-finite angle is the CSS default, `to bottom`.
pub fn css_angle(angle: f64) -> f64 {
    if angle.is_finite() {
        angle
    } else {
        180.0
    }
}

/// The nearest of the four axes as `horizontal + 2 * reversed`, which codegen
/// turns into a `widgetSetBackgroundGradient` direction (`horizontal`) and a
/// swap of the two stops (`reversed`):
///
/// | angle | axis             | code |
/// |-------|------------------|------|
/// | 180   | top to bottom    | 0    |
/// | 90    | left to right    | 1    |
/// | 0     | bottom to top    | 2    |
/// | 270   | right to left    | 3    |
///
/// An angle between two axes takes the nearer; a diagonal (45, 135, 225, 315,
/// plus any multiple of 360) is a tie and takes the next axis clockwise
/// (45 -> 90, 135 -> 180, 225 -> 270, 315 -> 0).
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_gradient_axis(angle: f64) -> f64 {
    let turn = css_angle(angle).rem_euclid(360.0);
    match ((turn + 45.0) / 90.0).floor() as u32 % 4 {
        0 => 2.0,
        1 => 1.0,
        2 => 0.0,
        _ => 3.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_four_axes_and_what_lies_between_them() {
        for (angle, code) in [
            (180.0, 0.0),
            (90.0, 1.0),
            (0.0, 2.0),
            (270.0, 3.0),
            (100.0, 1.0),
            (134.9, 1.0),
            (135.1, 0.0),
            (44.9, 2.0),
            (225.1, 3.0),
            (314.9, 3.0),
            (359.9, 2.0),
        ] {
            assert_eq!(perry_ui_gradient_axis(angle), code, "{angle}");
        }
    }

    #[test]
    fn a_diagonal_takes_the_next_axis_clockwise() {
        for (angle, code) in [(45.0, 1.0), (135.0, 0.0), (225.0, 3.0), (315.0, 2.0)] {
            assert_eq!(perry_ui_gradient_axis(angle), code, "{angle}");
        }
    }

    #[test]
    fn a_negative_angle_or_one_past_a_turn_wraps() {
        for (angle, code) in [
            (-90.0, 3.0),
            (-180.0, 0.0),
            (-45.0, 2.0),
            (-0.0, 2.0),
            (360.0, 2.0),
            (450.0, 1.0),
            (540.0, 0.0),
            (-270.0, 1.0),
        ] {
            assert_eq!(perry_ui_gradient_axis(angle), code, "{angle}");
        }
    }

    #[test]
    fn a_non_finite_angle_is_the_css_default() {
        for angle in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert_eq!(css_angle(angle), 180.0);
            assert_eq!(perry_ui_gradient_axis(angle), 0.0);
        }
    }
}
