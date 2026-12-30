//! JPEG output.

use std::borrow::Cow;

use image::error::{EncodingError, ImageFormatHint};
use image::{DynamicImage, ImageError, ImageFormat, ImageResult};
use jpeg_encoder::{ChromaSubsamplingMethod, ColorType, Encoder, SamplingFactor};

/// What `.jpeg()` takes besides `quality`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct JpegOptions {
    /// One colour sample for four pixels (4:2:0).
    pub subsample: bool,
    pub progressive: bool,
    /// Code tables made for the image.
    pub optimise: bool,
}

impl Default for JpegOptions {
    fn default() -> Self {
        JpegOptions {
            subsample: true,
            progressive: false,
            optimise: true,
        }
    }
}

pub(crate) fn encode(
    image: &DynamicImage,
    quality: u8,
    options: JpegOptions,
) -> ImageResult<Vec<u8>> {
    let failed = |e: &dyn std::fmt::Display| {
        let format = ImageFormatHint::Exact(ImageFormat::Jpeg);
        ImageError::Encoding(EncodingError::new(format, e.to_string()))
    };
    let (Ok(width), Ok(height)) = (u16::try_from(image.width()), u16::try_from(image.height()))
    else {
        return Err(failed(&"a JPEG has at most 65535 pixels on a side"));
    };
    let mut bytes = Vec::new();
    let mut encoder = Encoder::new(&mut bytes, quality);
    encoder.set_sampling_factor(if options.subsample {
        SamplingFactor::R_4_2_0
    } else {
        SamplingFactor::R_4_4_4
    });
    encoder.set_chroma_subsampling_method(ChromaSubsamplingMethod::Average);
    encoder.set_progressive(options.progressive);
    encoder.set_optimized_huffman_tables(options.optimise);
    let (pixels, color) = opaque_pixels(image);
    encoder
        .encode(&pixels, width, height, color)
        .map_err(|e| failed(&e))?;
    Ok(bytes)
}

/// The pixels without an alpha channel: a transparent one lies on black.
fn opaque_pixels(image: &DynamicImage) -> (Cow<'_, [u8]>, ColorType) {
    /// `N` bytes for a pixel, of which the last is alpha.
    fn on_black<const N: usize>(pixels: &[u8]) -> Vec<u8> {
        let over = |light: u8, alpha: u8| (u16::from(light) * u16::from(alpha) / 255) as u8;
        let mut opaque = Vec::with_capacity(pixels.len() / N * (N - 1));
        for pixel in pixels.as_chunks::<N>().0 {
            opaque.extend(
                pixel[..N - 1]
                    .iter()
                    .map(|&light| over(light, pixel[N - 1])),
            );
        }
        opaque
    }
    match (image, image.color().has_color()) {
        (DynamicImage::ImageLuma8(gray), _) => (Cow::Borrowed(gray.as_raw()), ColorType::Luma),
        (DynamicImage::ImageRgb8(rgb), _) => (Cow::Borrowed(rgb.as_raw()), ColorType::Rgb),
        (_, false) => {
            let gray = on_black::<2>(image.to_luma_alpha8().as_raw());
            (Cow::Owned(gray), ColorType::Luma)
        }
        (DynamicImage::ImageRgba8(rgba), true) => {
            (Cow::Owned(on_black::<4>(rgba.as_raw())), ColorType::Rgb)
        }
        (_, true) => {
            let rgb = on_black::<4>(image.to_rgba8().as_raw());
            (Cow::Owned(rgb), ColorType::Rgb)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_transparent_pixel_lies_on_black() {
        let pixels = image::RgbaImage::from_pixel(8, 8, image::Rgba([200, 30, 30, 128]));
        let rgba = DynamicImage::ImageRgba8(pixels);
        for image in [rgba.clone(), DynamicImage::ImageRgba16(rgba.to_rgba16())] {
            assert_eq!(opaque_pixels(&image).0[..3], [100, 15, 15]);
        }
        let gray = rgba.grayscale();
        let light = gray.to_luma8().get_pixel(0, 0).0[0];
        assert_eq!(
            opaque_pixels(&gray).0[0],
            (u16::from(light) * 128 / 255) as u8
        );
        assert_eq!(opaque_pixels(&gray).0.len(), 64);
    }

    #[test]
    fn a_side_that_a_jpeg_cannot_hold_is_an_error() {
        let long = DynamicImage::new_luma8(65_536, 1);
        assert!(encode(&long, 80, JpegOptions::default()).is_err());
    }
}
