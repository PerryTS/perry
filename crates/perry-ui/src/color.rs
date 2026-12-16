//! The colours `perry/ui` gives, and the forms the platforms ask for them in.

/// sRGB red, green, blue and alpha, each from 0 to 1.
pub type Color = [f64; 4];

/// The nearest 8-bit parts. A colour the program wrote in hexadecimal comes back as it was, and
/// a part outside of 0 to 1 takes the nearest end.
pub fn bytes(color: Color) -> [u8; 4] {
    color.map(|part| (part.clamp(0.0, 1.0) * 255.0).round() as u8)
}

/// An Android colour: `0xAARRGGBB`.
pub fn argb(color: Color) -> u32 {
    let [r, g, b, a] = bytes(color);
    u32::from_be_bytes([a, r, g, b])
}

/// A Win32 `COLORREF`: `0x00BBGGRR`. It has no alpha.
pub fn colorref(color: Color) -> u32 {
    let [r, g, b, _] = bytes(color);
    u32::from_le_bytes([r, g, b, 0])
}

/// The opaque colour of a Win32 `COLORREF`.
pub fn from_colorref(color: u32) -> Color {
    let [r, g, b, _] = color.to_le_bytes();
    [r, g, b, u8::MAX].map(|part| f64::from(part) / 255.0)
}

/// What shows when `color` is drawn on the opaque `under`.
pub fn over(color: Color, under: Color) -> Color {
    let [r, g, b, alpha] = color.map(|part| part.clamp(0.0, 1.0));
    let mix = |part, under| part * alpha + under * (1.0 - alpha);
    [mix(r, under[0]), mix(g, under[1]), mix(b, under[2]), 1.0]
}

/// A CSS colour.
pub fn css(color: Color) -> String {
    let [r, g, b, _] = bytes(color);
    format!("rgba({r},{g},{b},{})", color[3].clamp(0.0, 1.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_byte_survives_the_trip_through_a_float() {
        for byte in 0..=u8::MAX {
            assert_eq!(bytes([f64::from(byte) / 255.0; 4]), [byte; 4]);
        }
        assert_eq!(bytes([-1.0, 1.2, f64::NAN, 0.5]), [0, 255, 0, 128]);
    }

    #[test]
    fn each_platform_gets_its_order() {
        let color = [0x11, 0x22, 0x33, 0x44].map(|part: u8| f64::from(part) / 255.0);
        assert_eq!(argb(color), 0x4411_2233);
        assert_eq!(colorref(color), 0x0033_2211);
        assert_eq!(bytes(from_colorref(0x0033_2211)), [0x11, 0x22, 0x33, 0xFF]);
        assert_eq!(css([1.0, 0.5, 0.0, 0.25]), "rgba(255,128,0,0.25)");
    }

    #[test]
    fn a_part_past_its_end_does_not_reach_the_next_one() {
        assert_eq!(argb([0.0, 2.0, 0.0, 1.0]), 0xFF00_FF00);
        assert_eq!(colorref([2.0, 0.0, 0.0, 1.0]), 0x0000_00FF);
    }

    #[test]
    fn a_translucent_colour_mixes_with_what_is_under_it() {
        let white = [1.0; 4];
        assert_eq!(over([1.0, 0.0, 0.0, 0.5], white), [1.0, 0.5, 0.5, 1.0]);
        assert_eq!(over([1.0, 0.0, 0.0, 1.0], white), [1.0, 0.0, 0.0, 1.0]);
        let black = [0.0, 0.0, 0.0, 1.0];
        assert_eq!(over([2.0, -1.0, 0.0, 0.5], black), [0.5, 0.0, 0.0, 1.0]);
    }
}
