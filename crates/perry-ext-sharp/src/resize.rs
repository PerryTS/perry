//! `.resize(width, height, options)`: the options, the output size and the
//! part of the image it shows, as the npm package computes them.

use fast_image_resize::images::Image;
use fast_image_resize::{Filter, FilterType, PixelType, ResizeAlg, ResizeOptions, Resizer};
use image::{DynamicImage, GenericImageView, Rgba, RgbaImage};
use perry_ffi::{Handle, JsValue, TransientRootScope, get_handle, object_field_by_name};

use crate::exports::{Failure, GRAVITY, POSITION, STRATEGY, abi, integer, invalid_parameter};
use crate::{SharpHandle, publish};

/// The package's default for the pixels of an input. Perry holds the whole
/// result in memory, so it applies to a result as well.
const MAX_PIXELS: u64 = 0x3FFF * 0x3FFF;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Fit {
    Contain,
    Cover,
    Fill,
    Inside,
    Outside,
}

#[derive(Clone, Copy, Debug)]
struct Resize {
    width: Option<u32>,
    height: Option<u32>,
    fit: Fit,
    /// A gravity, 0 (centre) to 8 (northwest).
    position: u32,
    background: Rgba<u8>,
    algorithm: ResizeAlg,
    without_enlargement: bool,
    without_reduction: bool,
}

impl Default for Resize {
    fn default() -> Self {
        Resize {
            width: None,
            height: None,
            fit: Fit::Cover,
            position: 0,
            background: Rgba([0, 0, 0, 255]),
            algorithm: ResizeAlg::Convolution(FilterType::Lanczos3),
            without_enlargement: false,
            without_reduction: false,
        }
    }
}

/// # Safety
/// The three arguments are JS values; an absent one is `undefined`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_sharp_resize(
    handle: Handle,
    width: f64,
    height: f64,
    options: f64,
) -> Handle {
    let resize = match read_arguments(width, height, options) {
        Ok(resize) => resize,
        Err(failure) => failure.throw(),
    };
    let Some(sharp) = get_handle::<SharpHandle>(handle) else {
        return -1;
    };
    match resize.apply(&sharp.image) {
        Ok(image) => publish(sharp.with_image(image)),
        Err(failure) => failure.throw(),
    }
}

fn js(value: f64) -> JsValue {
    JsValue::from_bits(value.to_bits())
}

fn defined(value: JsValue) -> bool {
    !value.is_undefined() && !value.is_null()
}

fn read_arguments(width: f64, height: f64, options: f64) -> Result<Resize, Failure> {
    let scope = TransientRootScope::enter();
    let [first, height, third] = [width, height, options].map(|v| scope.root_nanbox(v));
    let mut resize = Resize::default();
    let mut options = third;
    if js(first.get()).is_pointer() && !defined(js(third.get())) {
        options = first;
    } else {
        resize.width = dimension("width", js(first.get()))?;
    }
    resize.height = dimension("height", js(height.get()))?;
    if !js(options.get()).is_pointer() {
        return Ok(resize);
    }
    let read = |name: &str| object_field_by_name(js(options.get()), name);
    resize.width = dimension("width", read("width"))?.or(resize.width);
    resize.height = dimension("height", read("height"))?.or(resize.height);
    let fit = read("fit");
    if defined(fit) {
        resize.fit = match fit.to_owned_string().as_deref() {
            Some("contain") => Fit::Contain,
            Some("cover") => Fit::Cover,
            Some("fill") => Fit::Fill,
            Some("inside") => Fit::Inside,
            Some("outside") => Fit::Outside,
            _ => return Err(invalid_parameter("fit", "valid fit", fit)),
        };
    }
    let position = read("position");
    if defined(position) {
        resize.position = gravity(position)?;
    }
    let background = read("background");
    if defined(background) {
        resize.background = colour(background)?;
    }
    let kernel = read("kernel");
    if defined(kernel) {
        resize.algorithm = algorithm(kernel)?;
    }
    resize.without_enlargement = boolean("withoutEnlargement", read("withoutEnlargement"))?;
    resize.without_reduction = boolean("withoutReduction", read("withoutReduction"))?;
    // A hint for the decoder of the package; Perry always decodes in full.
    boolean("fastShrinkOnLoad", read("fastShrinkOnLoad"))?;
    Ok(resize)
}

fn dimension(name: &str, value: JsValue) -> Result<Option<u32>, Failure> {
    if !defined(value) {
        return Ok(None);
    }
    match integer(value).filter(|n| *n > 0.0) {
        Some(n) => Ok(Some(n as u32)),
        None => Err(invalid_parameter(name, "positive integer", value)),
    }
}

fn boolean(name: &str, value: JsValue) -> Result<bool, Failure> {
    if !defined(value) {
        return Ok(false);
    }
    if value.is_bool() {
        return Ok(value.to_bool());
    }
    Err(invalid_parameter(name, "boolean", value))
}

fn gravity(value: JsValue) -> Result<u32, Failure> {
    let named = value.to_owned_string().and_then(|name| {
        let mut entries = STRATEGY.iter().chain(POSITION).chain(GRAVITY);
        entries.find(|(entry, _)| *entry == name).map(|(_, n)| *n)
    });
    match named.or_else(|| integer(value)) {
        Some(n) if (0.0..=8.0).contains(&n) => Ok(n as u32),
        Some(16.0 | 17.0) => Err(Failure(
            "Perry does not support the crop strategies `entropy` and `attention` of sharp".into(),
        )),
        _ => {
            let expected = "valid position/gravity/strategy";
            Err(invalid_parameter("position", expected, value))
        }
    }
}

fn algorithm(value: JsValue) -> Result<ResizeAlg, Failure> {
    let custom = |name, kernel, support| {
        FilterType::Custom(Filter::new(name, kernel, support).expect("a finite support"))
    };
    Ok(ResizeAlg::Convolution(
        match value.to_owned_string().as_deref() {
            Some("nearest") => return Ok(ResizeAlg::Nearest),
            Some("linear") => FilterType::Bilinear,
            Some("cubic") => FilterType::CatmullRom,
            Some("mitchell") => FilterType::Mitchell,
            Some("lanczos2") => custom("lanczos2", lanczos2, 2.0),
            Some("lanczos3") => FilterType::Lanczos3,
            Some("mks2013") => custom("mks2013", mks2013, 2.5),
            Some("mks2021") => custom("mks2021", mks2021, 4.5),
            _ => return Err(invalid_parameter("kernel", "valid kernel name", value)),
        },
    ))
}

fn lanczos2(x: f64) -> f64 {
    let sinc = |x: f64| {
        if x == 0.0 {
            1.0
        } else {
            (x * std::f64::consts::PI).sin() / (x * std::f64::consts::PI)
        }
    };
    if x.abs() < 2.0 {
        sinc(x) * sinc(x / 2.0)
    } else {
        0.0
    }
}

/// Magic Kernel Sharp (Costella), as in libvips.
fn mks2013(x: f64) -> f64 {
    let x = x.abs();
    if x >= 2.5 {
        0.0
    } else if x >= 1.5 {
        (x - 2.5) * (x - 2.5) / -8.0
    } else if x >= 0.5 {
        (4.0 * x * x - 11.0 * x + 7.0) / 4.0
    } else {
        17.0 / 16.0 - 7.0 * x * x / 4.0
    }
}

/// Magic Kernel Sharp+ (Costella), as in libvips.
fn mks2021(x: f64) -> f64 {
    let x = x.abs();
    if x >= 4.5 {
        0.0
    } else if x >= 3.5 {
        (4.0 * x * x - 36.0 * x + 81.0) / -1152.0
    } else if x >= 2.5 {
        (4.0 * x * x - 27.0 * x + 45.0) / 144.0
    } else if x >= 1.5 {
        (24.0 * x * x - 113.0 * x + 130.0) / -144.0
    } else if x >= 0.5 {
        (140.0 * x * x - 379.0 * x + 239.0) / 144.0
    } else {
        577.0 / 576.0 - 239.0 * x * x / 144.0
    }
}

/// `{ r, g, b, alpha }`, or a CSS colour in hexadecimal or by a basic name.
fn colour(value: JsValue) -> Result<Rgba<u8>, Failure> {
    if let Some(text) = value.to_owned_string() {
        return css_colour(&text)
            .ok_or_else(|| Failure(format!("Unable to parse color from string: {text}")));
    }
    if !value.is_pointer() {
        return Err(invalid_parameter("background", "object or string", value));
    }
    let scope = TransientRootScope::enter();
    let value = scope.root_nanbox(abi(value));
    let channel = |name: &str| object_field_by_name(js(value.get()), name);
    let mut rgba = [0, 0, 0, 255];
    for (slot, (field, name)) in [("r", "red"), ("g", "green"), ("b", "blue")]
        .into_iter()
        .enumerate()
    {
        let given = channel(field);
        if !given.is_number() || given.to_number().is_nan() {
            let name = format!("background.{name}");
            return Err(invalid_parameter(&name, "number", given));
        }
        rgba[slot] = given.to_number().clamp(0.0, 255.0).round() as u8;
    }
    let alpha = channel("alpha");
    if defined(alpha) {
        if !alpha.is_number() || alpha.to_number().is_nan() {
            return Err(invalid_parameter("background.alpha", "number", alpha));
        }
        rgba[3] = (alpha.to_number().clamp(0.0, 1.0) * 255.0).round() as u8;
    }
    Ok(Rgba(rgba))
}

fn css_colour(text: &str) -> Option<Rgba<u8>> {
    let text = text.trim().to_ascii_lowercase();
    if let Some(hex) = text.strip_prefix('#') {
        let digits: Vec<u8> = hex
            .chars()
            .map(|c| c.to_digit(16).map(|d| d as u8))
            .collect::<Option<_>>()?;
        let mut rgba = [255; 4];
        match digits.len() {
            3 | 4 => {
                for (slot, digit) in rgba.iter_mut().zip(&digits) {
                    *slot = digit * 17;
                }
            }
            6 | 8 => {
                for (slot, pair) in rgba.iter_mut().zip(digits.chunks(2)) {
                    *slot = pair[0] * 16 + pair[1];
                }
            }
            _ => return None,
        }
        return Some(Rgba(rgba));
    }
    let [r, g, b] = match text.as_str() {
        "transparent" => return Some(Rgba([0, 0, 0, 0])),
        "black" => [0, 0, 0],
        "silver" => [192, 192, 192],
        "gray" | "grey" => [128, 128, 128],
        "white" => [255, 255, 255],
        "maroon" => [128, 0, 0],
        "red" => [255, 0, 0],
        "purple" => [128, 0, 128],
        "fuchsia" | "magenta" => [255, 0, 255],
        "green" => [0, 128, 0],
        "lime" => [0, 255, 0],
        "olive" => [128, 128, 0],
        "yellow" => [255, 255, 0],
        "navy" => [0, 0, 128],
        "blue" => [0, 0, 255],
        "teal" => [0, 128, 128],
        "aqua" | "cyan" => [0, 255, 255],
        _ => return None,
    };
    Some(Rgba([r, g, b, 255]))
}

/// Where a box of `inner` lies in one of `outer` for a gravity, per axis:
/// 0 = start, 1 = centre, 2 = end.
fn alignment(gravity: u32) -> (u32, u32) {
    match gravity {
        1 => (1, 0),
        2 => (2, 1),
        3 => (1, 2),
        4 => (0, 1),
        5 => (2, 0),
        6 => (2, 2),
        7 => (0, 2),
        8 => (0, 0),
        _ => (1, 1),
    }
}

impl Resize {
    /// The factors that divide the width and the height (`ResolveShrink`).
    fn shrink(&self, width: f64, height: f64) -> (f64, f64) {
        let across = self.width.map(|w| width / w as f64);
        let down = self.height.map(|h| height / h as f64);
        let (mut across, mut down) = match (across, down, self.fit) {
            (Some(a), Some(d), Fit::Fill) => (a, d),
            (Some(a), Some(d), Fit::Cover | Fit::Outside) => (a.min(d), a.min(d)),
            (Some(a), Some(d), Fit::Contain | Fit::Inside) => (a.max(d), a.max(d)),
            (Some(a), None, Fit::Fill) => (a, 1.0),
            (None, Some(d), Fit::Fill) => (1.0, d),
            (Some(one), None, _) | (None, Some(one), _) => (one, one),
            (None, None, _) => (1.0, 1.0),
        };
        if self.without_reduction {
            (across, down) = (across.min(1.0), down.min(1.0));
        } else if self.without_enlargement {
            (across, down) = (across.max(1.0), down.max(1.0));
        }
        (across.min(width), down.min(height))
    }

    fn apply(&self, image: &DynamicImage) -> Result<DynamicImage, Failure> {
        let (width, height) = image.dimensions();
        if width == 0 || height == 0 {
            return Ok(image.clone());
        }
        let (across, down) = self.shrink(width as f64, height as f64);
        // libvips takes the reciprocal, which decides on which side a tie falls.
        let scaled = |size: u32, factor: f64| {
            let scale = 1.0 / factor;
            (size as f64 * scale + 0.5).floor().max(1.0)
        };
        let (full_w, full_h) = (scaled(width, across), scaled(height, down));
        let target = |given: Option<u32>, full: f64| given.map_or(full, f64::from);
        let (box_w, box_h) = (target(self.width, full_w), target(self.height, full_h));
        let (across_at, down_at) = alignment(self.position);

        // What `cover` cuts off is never computed: the resizer reads only the
        // part of the source that the result shows.
        let (mut out_w, mut out_h) = (full_w, full_h);
        let mut source = [0.0, 0.0, width as f64, height as f64];
        if self.fit == Fit::Cover {
            out_w = full_w.min(box_w);
            out_h = full_h.min(box_h);
            let offset = |full: f64, out: f64, at: u32| match at {
                0 => 0.0,
                1 => ((full - out + 1.0) / 2.0).floor(),
                _ => full - out,
            };
            let (scale_x, scale_y) = (width as f64 / full_w, height as f64 / full_h);
            source = [
                offset(full_w, out_w, across_at) * scale_x,
                offset(full_h, out_h, down_at) * scale_y,
                out_w * scale_x,
                out_h * scale_y,
            ];
        }
        let contain = self.fit == Fit::Contain && (full_w != box_w || full_h != box_h);
        let (canvas_w, canvas_h) = if contain {
            (full_w.max(box_w), full_h.max(box_h))
        } else {
            (out_w, out_h)
        };
        if canvas_w * canvas_h > MAX_PIXELS as f64 {
            return Err(Failure("Processed image is too large".into()));
        }

        let resized = scale(image, out_w as u32, out_h as u32, source, self.algorithm);
        if !contain {
            return Ok(resized);
        }
        let place = |canvas: f64, size: f64, at: u32| match at {
            0 => 0,
            1 => ((canvas - size) / 2.0).floor() as i64,
            _ => (canvas - size) as i64,
        };
        let mut canvas = RgbaImage::from_pixel(canvas_w as u32, canvas_h as u32, self.background);
        let left = place(canvas_w, full_w, across_at);
        let top = place(canvas_h, full_h, down_at);
        image::imageops::replace(&mut canvas, &resized.to_rgba8(), left, top);
        let canvas = DynamicImage::ImageRgba8(canvas);
        if resized.color().has_alpha() || self.background.0[3] < 255 {
            Ok(canvas)
        } else {
            Ok(DynamicImage::ImageRgb8(canvas.into_rgb8()))
        }
    }
}

/// Resize the box `[left, top, width, height]` of `image`, keeping the pixel
/// layout of 8-bit images; others become RGBA.
fn scale(
    image: &DynamicImage,
    width: u32,
    height: u32,
    source: [f64; 4],
    algorithm: ResizeAlg,
) -> DynamicImage {
    let (from_w, from_h) = image.dimensions();
    if (width, height) == (from_w, from_h) && source == [0.0, 0.0, from_w as f64, from_h as f64] {
        return image.clone();
    }
    let (pixel_type, bytes) = match image {
        DynamicImage::ImageLuma8(b) => (PixelType::U8, b.as_raw().clone()),
        DynamicImage::ImageLumaA8(b) => (PixelType::U8x2, b.as_raw().clone()),
        DynamicImage::ImageRgb8(b) => (PixelType::U8x3, b.as_raw().clone()),
        DynamicImage::ImageRgba8(b) => (PixelType::U8x4, b.as_raw().clone()),
        other => (PixelType::U8x4, other.to_rgba8().into_raw()),
    };
    let resized = (|| {
        let from = Image::from_vec_u8(from_w, from_h, bytes, pixel_type).ok()?;
        let mut to = Image::new(width, height, pixel_type);
        let [left, top, part_w, part_h] = source;
        // Rounding must not put the box past the edge.
        let part_w = part_w.min(from_w as f64 - left);
        let part_h = part_h.min(from_h as f64 - top);
        let options = ResizeOptions::new()
            .resize_alg(algorithm)
            .crop(left, top, part_w, part_h);
        Resizer::new().resize(&from, &mut to, &options).ok()?;
        let raw = to.into_vec();
        Some(match pixel_type {
            PixelType::U8 => image::GrayImage::from_raw(width, height, raw)?.into(),
            PixelType::U8x2 => image::GrayAlphaImage::from_raw(width, height, raw)?.into(),
            PixelType::U8x3 => image::RgbImage::from_raw(width, height, raw)?.into(),
            _ => RgbaImage::from_raw(width, height, raw)?.into(),
        })
    })();
    resized.unwrap_or_else(|| {
        let [left, top, part_w, part_h] = source.map(|v| v.round() as u32);
        image
            .crop_imm(left, top, part_w.max(1), part_h.max(1))
            .resize_exact(width, height, image::imageops::FilterType::Lanczos3)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn size(resize: Resize, width: u32, height: u32) -> (u32, u32) {
        let image = DynamicImage::ImageRgb8(image::RgbImage::new(width, height));
        resize.apply(&image).unwrap().dimensions()
    }

    #[test]
    fn a_large_factor_is_refused_before_it_is_computed() {
        let resize = Resize {
            width: Some(100_000),
            height: Some(100_000),
            ..Default::default()
        };
        let image = DynamicImage::ImageRgb8(image::RgbImage::new(4, 4));
        let message = Failure("Processed image is too large".into());
        assert_eq!(resize.apply(&image).unwrap_err(), message);
    }

    #[test]
    fn cover_does_not_compute_what_it_cuts_off() {
        // The whole image at this scale would have 1.5 billion pixels.
        let resize = Resize {
            width: Some(10),
            height: Some(10_000),
            ..Default::default()
        };
        assert_eq!(size(resize, 3000, 200), (10, 10_000));
    }

    #[test]
    fn an_axis_never_gets_smaller_than_one_pixel() {
        let resize = Resize {
            width: Some(10),
            ..Default::default()
        };
        assert_eq!(size(resize, 3000, 2), (10, 1));
    }

    #[test]
    fn a_tie_falls_as_in_the_package() {
        for (width, expected) in [(13, 6), (21, 11), (49, 24), (53, 27)] {
            let resize = Resize {
                width: Some(width),
                ..Default::default()
            };
            assert_eq!(size(resize, 40, 20), (width, expected));
        }
    }

    #[test]
    fn the_kernels_have_no_steps() {
        for (kernel, edges) in [
            (mks2013 as fn(f64) -> f64, &[0.5, 1.5, 2.5][..]),
            (mks2021, &[0.5, 1.5, 2.5, 3.5, 4.5]),
            (lanczos2, &[2.0]),
        ] {
            for edge in edges {
                let step = kernel(edge - 1e-9) - kernel(*edge);
                assert!(step.abs() < 1e-7, "{edge}: {step}");
            }
        }
    }

    /// Three columns: red, green, blue.
    fn stripes() -> DynamicImage {
        let column = |x: u32, _| image::Rgb(std::array::from_fn(|c| 255 * u8::from(x == c as u32)));
        DynamicImage::ImageRgb8(image::RgbImage::from_fn(3, 1, column))
    }

    #[test]
    fn cover_shows_the_part_that_the_position_names() {
        for (position, colour) in [(4, 0), (0, 1), (2, 2), (8, 0), (6, 2)] {
            let resize = Resize {
                width: Some(1),
                height: Some(1),
                position,
                ..Default::default()
            };
            let shown = resize.apply(&stripes()).unwrap().to_rgb8();
            assert_eq!(shown.as_raw()[colour], 255, "position {position}");
        }
    }

    #[test]
    fn contain_puts_the_image_where_the_position_names_it() {
        let background = Rgba([9, 9, 9, 255]);
        for (position, row) in [(1, 0), (0, 1), (3, 2)] {
            let resize = Resize {
                width: Some(3),
                height: Some(3),
                fit: Fit::Contain,
                position,
                background,
                ..Default::default()
            };
            let canvas = resize.apply(&stripes()).unwrap();
            assert_eq!(canvas.color(), image::ColorType::Rgb8);
            for y in 0..3 {
                let expected = if y == row {
                    [255, 0, 0, 255]
                } else {
                    background.0
                };
                assert_eq!(canvas.get_pixel(0, y).0, expected, "position {position}");
            }
        }
    }
}
