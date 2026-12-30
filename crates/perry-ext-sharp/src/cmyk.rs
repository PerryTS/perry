//! JPEG files in the colours of a printer (CMYK, also stored as YCCK).
//!
//! The `image` crate multiplies the inks and ignores the colour profile, which
//! gives other colours than a colour-managed program. Here the embedded
//! profile decides; without one, a polynomial that stands for a usual press.

use image::{DynamicImage, Limits, RgbImage};
use moxcms::{ColorProfile, DataColorSpace, Layout, RenderingIntent, TransformOptions};
use zune_jpeg::JpegDecoder;
use zune_jpeg::zune_core::{bytestream::ZCursor, colorspace::ColorSpace, options::DecoderOptions};

/// The segments of a JPEG before its first scan: marker and payload.
fn segments(bytes: &[u8]) -> impl Iterator<Item = (u8, &[u8])> {
    let mut rest = bytes.strip_prefix(&[0xFF, 0xD8]).unwrap_or(&[]);
    std::iter::from_fn(move || {
        while let [0xFF, 0xFF, ..] = rest {
            rest = &rest[1..];
        }
        let [0xFF, marker, high, low, ..] = *rest else {
            return None;
        };
        let end = 2 + usize::from(u16::from_be_bytes([high, low]));
        let payload = rest.get(4..end)?;
        rest = &rest[end..];
        (marker != 0xDA).then_some((marker, payload))
    })
}

/// Whether the frame of a JPEG has four components, the inks.
pub(crate) fn has_four_inks(bytes: &[u8]) -> bool {
    segments(bytes)
        .find(|(marker, _)| matches!(marker, 0xC0..=0xCF) && !matches!(marker, 0xC4 | 0xC8 | 0xCC))
        .is_some_and(|(_, frame)| frame.get(5) == Some(&4))
}

/// Decodes a JPEG with four inks to sRGB.
pub(crate) fn decode(bytes: &[u8]) -> Option<DynamicImage> {
    let options = DecoderOptions::default()
        .set_strict_mode(false)
        .set_max_width(usize::MAX)
        .set_max_height(usize::MAX);
    let mut decoder = JpegDecoder::new_with_options(ZCursor::new(bytes), options);
    decoder.decode_headers().ok()?;
    let stored = decoder.input_colorspace()?;
    if !matches!(stored, ColorSpace::CMYK | ColorSpace::YCCK) {
        return None;
    }
    let (width, height) = decoder.dimensions()?;
    // The size that `image` allows for every other file.
    let size = (width as u64) * (height as u64) * 4;
    Limits::default().reserve(size).ok()?;
    decoder.set_options(options.jpeg_set_out_colorspace(stored));
    let mut pixels = decoder.decode().ok()?;

    // Such files hold 255 minus the inks, also without the marker of Adobe's
    // programs: the package reads them so.
    for pixel in pixels.as_chunks_mut::<4>().0 {
        *pixel = match *pixel {
            [y, cb, cr, k] if stored == ColorSpace::YCCK => ycck_to_inks(y, cb, cr, 255 - k),
            stored => stored.map(|light| 255 - light),
        };
    }
    let profile = decoder.icc_profile();
    if !profile.is_some_and(|profile| convert_by_profile(&mut pixels, &profile)) {
        convert_by_polynomial(&mut pixels);
    }
    pixels.truncate(pixels.len() / 4 * 3);
    pixels.shrink_to_fit();
    let (width, height) = (u32::try_from(width).ok()?, u32::try_from(height).ok()?);
    RgbImage::from_raw(width, height, pixels).map(DynamicImage::ImageRgb8)
}

/// The first three inks of YCCK are stored as luma and chroma.
fn ycck_to_inks(y: u8, cb: u8, cr: u8, k: u8) -> [u8; 4] {
    let (y, cb, cr) = (f32::from(y), f32::from(cb) - 128.0, f32::from(cr) - 128.0);
    let [c, m, y] = [
        y + 1.402 * cr,
        y - 0.344_136 * cb - 0.714_136 * cr,
        y + 1.772 * cb,
    ]
    .map(|ink| ink.round() as u8);
    [c, m, y, k]
}

/// Writes sRGB over the inks, three bytes for four from the start. `false`:
/// the profile is not one for four inks, and nothing changed.
fn convert_by_profile(pixels: &mut [u8], profile: &[u8]) -> bool {
    const ROW: usize = 1024;
    let options = TransformOptions {
        rendering_intent: RenderingIntent::Perceptual,
        ..Default::default()
    };
    let transform = ColorProfile::new_from_slice(profile)
        .ok()
        .filter(|profile| profile.color_space == DataColorSpace::Cmyk)
        .and_then(|profile| {
            let srgb = ColorProfile::new_srgb();
            profile
                .create_transform_8bit(Layout::Rgba, &srgb, Layout::Rgb, options)
                .ok()
        });
    let Some(transform) = transform else {
        return false;
    };
    // The package compensates the black point only before version 4.
    let mut black = [0; 3];
    let version = profile.get(8).copied().unwrap_or(0);
    if version < 4 && transform.transform(&[255; 4], &mut black).is_err() {
        return false;
    }
    let scales = black.map(deepen);
    let mut rgb = [0; ROW * 3];
    for start in (0..pixels.len() / 4).step_by(ROW) {
        let end = (start + ROW).min(pixels.len() / 4);
        let rgb = &mut rgb[..(end - start) * 3];
        if transform
            .transform(&pixels[start * 4..end * 4], rgb)
            .is_err()
        {
            // The lengths fit, so this fails on the first row or never.
            return false;
        }
        for pixel in rgb.as_chunks_mut::<3>().0 {
            for (light, scale) in pixel.iter_mut().zip(&scales) {
                *light = scale[usize::from(*light)];
            }
        }
        pixels[start * 3..end * 3].copy_from_slice(rgb);
    }
    true
}

/// Black point compensation for one channel: all inks together are not quite
/// black on paper, and `black`, their light, becomes 0.
fn deepen(black: u8) -> [u8; 256] {
    let linear = |light: u8| {
        let light = f32::from(light) / 255.0;
        if light <= 0.040_45 {
            light / 12.92
        } else {
            ((light + 0.055) / 1.055).powf(2.4)
        }
    };
    // Lighter than half of the scale is no black.
    let black = linear(black.min(119));
    std::array::from_fn(|light| {
        let light = ((linear(light as u8) - black) / (1.0 - black)).max(0.0);
        let light = if light <= 0.003_130_8 {
            light * 12.92
        } else {
            1.055 * light.powf(1.0 / 2.4) - 0.055
        };
        (light * 255.0).round() as u8
    })
}

/// As `convert_by_profile`, for a file without a profile.
fn convert_by_polynomial(pixels: &mut [u8]) {
    let count = pixels.len() / 4;
    for start in (0..count).step_by(LANES) {
        let mut inks = [[0; 4]; LANES];
        let given = &pixels[start * 4..count.min(start + LANES) * 4];
        for (inks, given) in inks.iter_mut().zip(given.as_chunks().0) {
            *inks = *given;
        }
        let end = start + given.len() / 4;
        let rgb = press(&inks);
        pixels[start * 3..end * 3].copy_from_slice(&rgb.as_flattened()[..(end - start) * 3]);
    }
}

/// How many pixels `press` takes at once: enough to fill vector registers.
const LANES: usize = 8;

/// The sRGB colours of four inks (0 to 255) on a usual press.
fn press(inks: &[[u8; 4]; LANES]) -> [[u8; 3]; LANES] {
    type Lights = [[f32; LANES]; 3];
    let [c, m, y, k] =
        std::array::from_fn(|ink| inks.map(|pixel| f32::from(pixel[ink]) * (1.0 / 255.0)));
    let step = |sum: &mut Lights, ink: &[f32; LANES], more: &Lights| {
        for (sum, more) in sum.iter_mut().zip(more) {
            for i in 0..LANES {
                sum[i] = sum[i] * ink[i] + more[i];
            }
        }
    };
    // Horner's rule from the last factor of the table to the first.
    let mut factors = PRESS.iter().rev();
    let mut by_c = Lights::default();
    for a in (0..=4).rev() {
        let mut by_m = Lights::default();
        for b in (0..=4 - a).rev() {
            let mut by_y = Lights::default();
            for d in (0..=4 - a - b).rev() {
                let mut by_k = Lights::default();
                for factor in factors.by_ref().take(5 - a - b - d) {
                    step(&mut by_k, &k, &factor.map(|factor| [factor; LANES]));
                }
                step(&mut by_y, &y, &by_k);
            }
            step(&mut by_m, &m, &by_y);
        }
        step(&mut by_c, &c, &by_m);
    }
    std::array::from_fn(|i| by_c.map(|light| (light[i] + 0.5) as u8))
}

/// Factors of red, green and blue for the products c^a m^b y^d k^e, `e` the
/// fastest. Fitted to how sharp 0.35.3 shows files without a profile: 1.7 of
/// 255 away on average over all mixtures of inks. Paper stays white.
#[rustfmt::skip]
const PRESS: [[f32; 3]; 70] = [
    [255.0, 255.0, 255.0], [-276.66, -284.03, -282.1],
    [102.36, 153.47, 194.7], [37.29, -50.67, -149.54],
    [-101.66, -66.11, -14.93], [5.4, -24.79, -257.04],
    [-14.38, 34.6, 432.72], [4.13, -23.74, -392.36],
    [-3.9, 12.55, 193.42], [2.77, 7.91, 88.51],
    [1.53, -11.64, -209.7], [3.74, 2.28, 146.43],
    [4.65, 0.4, -79.23], [2.49, 1.85, 99.34],
    [-6.49, -0.89, -31.1], [-14.98, -267.72, -159.1],
    [14.66, 522.02, 229.72], [-0.11, -451.38, -148.79],
    [-9.55, 185.75, 67.81], [-8.17, 42.23, 255.49],
    [16.33, -34.24, -293.13], [2.39, 7.32, 70.99],
    [-18.52, -12.31, -105.09], [-4.66, 17.74, 21.43],
    [11.91, -1.06, 63.24], [-19.43, 62.2, 30.84],
    [39.28, -340.39, -49.53], [-6.26, 192.45, 30.35],
    [-2.81, -42.43, -87.74], [0.48, -10.13, 62.46],
    [8.07, -5.62, 29.33], [17.98, 84.88, -3.24],
    [-9.51, 125.03, -9.06], [8.83, 43.53, 2.61],
    [-2.74, -131.54, 3.87], [-332.38, -138.35, -37.59],
    [627.89, 216.55, 40.42], [-505.88, -132.22, -7.92],
    [186.91, 50.06, 11.54], [40.13, 20.25, 83.24],
    [-26.81, -12.95, -69.98], [-2.92, 7.2, 8.51],
    [-10.58, -10.14, -18.31], [-9.45, -5.48, -73.15],
    [-1.25, 3.41, 60.86], [181.84, 255.04, 38.8],
    [-207.43, -285.64, -36.96], [28.74, 85.34, 6.39],
    [-64.2, -26.87, -89.05], [8.71, 10.34, 83.58],
    [-2.95, 11.55, -17.47], [-166.02, -153.08, -21.12],
    [-18.28, 29.69, 0.3], [-29.3, 2.24, 28.76],
    [-26.16, 81.43, 7.98], [144.99, 32.54, 21.4],
    [-312.05, -73.01, -16.11], [254.78, 32.44, -11.98],
    [39.46, -15.48, -27.17], [28.41, 5.46, 42.3],
    [15.75, 1.83, 1.11], [267.63, -113.09, -3.65],
    [90.67, 89.15, 0.86], [94.06, 8.68, 12.38],
    [245.95, 23.44, -1.3], [-449.74, 14.23, -16.47],
    [29.82, -6.95, 9.81], [-86.63, 5.53, -4.49],
    [-434.67, 12.99, 0.27], [364.92, -8.21, 5.8],
];

#[cfg(test)]
mod tests {
    use super::*;

    /// 16 x 8 pixels: paper, then the inks of `right`.
    fn file(right: [u8; 4], color: jpeg_encoder::ColorType) -> Vec<u8> {
        let row = [[[0; 4]; 8], [right; 8]].concat();
        let mut bytes = Vec::new();
        jpeg_encoder::Encoder::new(&mut bytes, 100)
            .encode(&row.repeat(8).concat(), 16, 8, color)
            .unwrap();
        bytes
    }

    #[test]
    fn the_frame_tells_four_inks() {
        let inks = file([255, 0, 0, 0], jpeg_encoder::ColorType::Cmyk);
        assert!(has_four_inks(&inks));
        // A header that ends anywhere is no error of the parser.
        for end in 0..inks.len() {
            has_four_inks(&inks[..end]);
        }
        let mut rgb = Vec::new();
        jpeg_encoder::Encoder::new(&mut rgb, 80)
            .encode(&[9; 192], 8, 8, jpeg_encoder::ColorType::Rgb)
            .unwrap();
        assert!(!has_four_inks(&rgb));
        assert!(decode(&rgb).is_none());
    }

    #[test]
    fn the_size_has_the_limit_of_other_images() {
        let mut inks = file([0; 4], jpeg_encoder::ColorType::Cmyk);
        assert!(decode(&inks).is_some());
        let frame = inks.windows(2).position(|at| at == [0xFF, 0xC0]).unwrap();
        inks[frame + 5..frame + 9].fill(0xFF);
        assert!(decode(&inks).is_none());
    }

    #[test]
    fn inks_get_the_colours_of_a_press() {
        // Black alone, and cyan with magenta: far from 255 minus the ink.
        for (right, want) in [
            ([0, 0, 0, 255], [20, 5, 0]),
            ([255, 255, 0, 0], [32, 6, 117]),
        ] {
            for color in [
                jpeg_encoder::ColorType::Cmyk,
                jpeg_encoder::ColorType::CmykAsYcck,
            ] {
                let image = decode(&file(right, color)).unwrap().to_rgb8();
                assert_eq!(image.get_pixel(2, 4).0, [255; 3]);
                let seen = image.get_pixel(13, 4).0;
                let near = seen
                    .iter()
                    .zip(want)
                    .all(|(a, b): (&u8, u8)| a.abs_diff(b) < 25);
                assert!(near, "{right:?} as {color:?}: {seen:?} for {want:?}");
            }
        }
    }

    #[test]
    fn the_black_of_a_press_becomes_black() {
        let scale = deepen(40);
        assert_eq!((scale[0], scale[40], scale[255]), (0, 0, 255));
        assert!(scale.is_sorted());
        assert!(scale[60] > 40 && scale[60] < 60);
        // No black: nothing to compensate.
        let same = deepen(0);
        assert!((0..=255).all(|light| same[usize::from(light)] == light));
    }

    #[test]
    fn a_profile_that_is_not_for_four_inks_changes_nothing() {
        let srgb = ColorProfile::new_srgb().encode().unwrap();
        let mut pixels = [1, 2, 3, 4];
        assert!(!convert_by_profile(&mut pixels, &srgb));
        assert!(!convert_by_profile(&mut pixels, b"no profile"));
        assert_eq!(pixels, [1, 2, 3, 4]);
    }
}
