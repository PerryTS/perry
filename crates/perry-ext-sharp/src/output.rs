//! The output calls: `.jpeg()`, `.webp()`, `.avif()`, `.toFile()` and
//! `.toBuffer()`.

use std::io::Cursor;

use image::{DynamicImage, ImageDecoder, ImageFormat};
use perry_ffi::{
    Handle, JsPromise, JsValue, ObjectHeader, Promise, StringHeader, TransientRootScope,
    alloc_buffer, alloc_string, get_handle, object_field_by_name, pool,
    runtime_layouts::RECORD_F30_0,
};

use crate::exports::{Failure, abi, integer, invalid_parameter, object, set};
use crate::{JpegOptions, SharpHandle, encode_to_vec, fmt_name, publish, read_str};

fn js(value: f64) -> JsValue {
    JsValue::from_bits(value.to_bits())
}

fn read_quality(options: f64, default: u8) -> Result<u8, Failure> {
    let quality = object_field_by_name(js(options), "quality");
    if quality.is_undefined() || quality.is_null() {
        return Ok(default);
    }
    match integer(quality) {
        Some(n) if (1.0..=100.0).contains(&n) => Ok(n as u8),
        _ => Err(invalid_parameter(
            "quality",
            "integer between 1 and 100",
            quality,
        )),
    }
}

fn read_flag(options: f64, field: &str, name: &str) -> Result<Option<bool>, Failure> {
    let flag = object_field_by_name(js(options), field);
    if flag.is_undefined() || flag.is_null() {
        return Ok(None);
    }
    if flag.is_bool() {
        return Ok(Some(flag.to_bool()));
    }
    Err(invalid_parameter(name, "boolean", flag))
}

/// The options that the package reads and the encoder has. What the program
/// does not name stays as an earlier call set it.
fn read_jpeg_options(options: f64, before: JpegOptions) -> Result<JpegOptions, Failure> {
    let scope = TransientRootScope::enter();
    let options = scope.root_nanbox(options);
    let mut read = before;
    if let Some(progressive) = read_flag(options.get(), "progressive", "jpegProgressive")? {
        read.progressive = progressive;
    }
    let sampling = object_field_by_name(js(options.get()), "chromaSubsampling");
    if !sampling.is_undefined() && !sampling.is_null() {
        read.subsample = match sampling.to_owned_string().as_deref() {
            Some("4:2:0") => true,
            Some("4:4:4") => false,
            _ => {
                let expected = "one of: 4:2:0, 4:4:4";
                return Err(invalid_parameter("chromaSubsampling", expected, sampling));
            }
        };
    }
    let american = object_field_by_name(js(options.get()), "optimizeCoding");
    if american.is_bool() {
        read.optimise = american.to_bool();
    } else if let Some(optimise) = read_flag(options.get(), "optimiseCoding", "jpegOptimiseCoding")?
    {
        read.optimise = optimise;
    }
    Ok(read)
}

fn select(handle: Handle, format: ImageFormat, options: f64, default: u8) -> Handle {
    let quality = match read_quality(options, default) {
        Ok(quality) => quality,
        Err(failure) => failure.throw(),
    };
    let Some(sharp) = get_handle::<SharpHandle>(handle) else {
        return -1;
    };
    publish(SharpHandle {
        format,
        quality,
        ..sharp.with_image(sharp.image.clone())
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn js_sharp_jpeg(handle: Handle, options: f64) -> Handle {
    let scope = TransientRootScope::enter();
    let rooted = scope.root_nanbox(options);
    let quality = read_quality(rooted.get(), 80);
    let before = get_handle::<SharpHandle>(handle).map(|sharp| sharp.jpeg);
    let read = quality.and_then(|quality| {
        let jpeg = read_jpeg_options(rooted.get(), before.unwrap_or_default())?;
        Ok((quality, jpeg))
    });
    // A throw runs no destructors.
    drop(scope);
    let (quality, jpeg) = match read {
        Ok(read) => read,
        Err(failure) => failure.throw(),
    };
    let Some(sharp) = get_handle::<SharpHandle>(handle) else {
        return -1;
    };
    publish(SharpHandle {
        format: ImageFormat::Jpeg,
        quality,
        jpeg,
        ..sharp.with_image(sharp.image.clone())
    })
}

/// The encoder of the `image` crate writes lossless WebP only: `quality` is
/// checked and has no effect on the pixels.
#[unsafe(no_mangle)]
pub extern "C" fn js_sharp_webp(handle: Handle, options: f64) -> Handle {
    select(handle, ImageFormat::WebP, options, 80)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_sharp_avif(handle: Handle, options: f64) -> Handle {
    select(handle, ImageFormat::Avif, options, 50)
}

/// The channels of an encoded image and whether one is alpha, from its header:
/// an encoder may drop the alpha channel or store gray as colour.
fn encoded_channels(image: &DynamicImage, bytes: &[u8]) -> (u8, bool) {
    let decoder = image::ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .ok()
        .and_then(|reader| reader.into_decoder().ok());
    if let Some(decoder) = decoder {
        let color = decoder.color_type();
        return (color.channel_count(), color.has_alpha());
    }
    // AVIF, which Perry cannot read. Its encoder stores colour, and alpha only
    // where a pixel is not opaque.
    let has_alpha = image.color().has_alpha() && image.to_rgba8().pixels().any(|p| p.0[3] < 255);
    (3 + u8::from(has_alpha), has_alpha)
}

/// The `info` of an encoded image.
struct Info {
    format: &'static str,
    width: u32,
    height: u32,
    channels: u8,
    has_alpha: bool,
    size: usize,
}

impl Info {
    fn of(image: &DynamicImage, format: ImageFormat, bytes: &[u8]) -> Self {
        let (channels, has_alpha) = encoded_channels(image, bytes);
        Info {
            format: match format {
                ImageFormat::Avif => "heif",
                other => fmt_name(other),
            },
            width: image.width(),
            height: image.height(),
            channels,
            has_alpha,
            size: bytes.len(),
        }
    }

    fn to_js(&self) -> f64 {
        let scope = TransientRootScope::enter();
        let record = RECORD_F30_0.rooted_record(&scope);
        unsafe {
            let format = alloc_string(self.format).as_raw();
            record.set(0, JsValue::from_string_ptr(format));
            record.set(1, JsValue::from_number(self.width as f64));
            record.set(2, JsValue::from_number(self.height as f64));
            record.set(3, JsValue::from_number(self.channels as f64));
            record.set(4, JsValue::from_number(self.size as f64));
        }
        let info = scope.root_nanbox(abi(JsValue::from_object_ptr(
            record.get() as *mut ObjectHeader
        )));
        set(&info, "hasAlpha", abi(JsValue::from_bool(self.has_alpha)));
        info.get()
    }
}

/// # Safety
/// `path` is null or a live string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_sharp_to_file(
    handle: Handle,
    path: *const StringHeader,
) -> *mut Promise {
    let promise = JsPromise::new();
    let raw = promise.as_raw();
    let Some(path) = (unsafe { read_str(path) }) else {
        promise.reject_string("Invalid path");
        return raw;
    };
    pool::run(move || {
        let Some(sharp) = get_handle::<SharpHandle>(handle) else {
            return promise.reject_string("Invalid sharp handle");
        };
        // The extension decides the format, else the pipeline.
        let format = ImageFormat::from_path(&path).unwrap_or(sharp.format);
        let written =
            encode_to_vec(&sharp.image, format, sharp.quality, sharp.jpeg).and_then(|bytes| {
                std::fs::write(&path, &bytes)?;
                Ok(Info::of(&sharp.image, format, &bytes))
            });
        match written {
            Ok(info) => promise.resolve_with(move || js(info.to_js())),
            Err(e) => promise.reject_string(&format!("Failed to save image: {e}")),
        }
    });
    raw
}

fn read_resolve_with_object(options: f64) -> Result<bool, Failure> {
    let value = object_field_by_name(js(options), "resolveWithObject");
    if value.is_undefined() || value.is_null() {
        return Ok(false);
    }
    if value.is_bool() {
        return Ok(value.to_bool());
    }
    Err(invalid_parameter("resolveWithObject", "boolean", value))
}

#[unsafe(no_mangle)]
pub extern "C" fn js_sharp_to_buffer(handle: Handle, options: f64) -> *mut Promise {
    let with_info = match read_resolve_with_object(options) {
        Ok(with_info) => with_info,
        Err(failure) => failure.throw(),
    };
    let promise = JsPromise::new();
    let raw = promise.as_raw();
    pool::run(move || {
        let Some(sharp) = get_handle::<SharpHandle>(handle) else {
            return promise.reject_string("Invalid sharp handle");
        };
        match encode_to_vec(&sharp.image, sharp.format, sharp.quality, sharp.jpeg) {
            Ok(bytes) => {
                let info = Info::of(&sharp.image, sharp.format, &bytes);
                // The heap belongs to the main thread: the Buffer is made there.
                promise.resolve_with(move || {
                    let data = JsValue::from_object_ptr(alloc_buffer(&bytes));
                    if !with_info {
                        return data;
                    }
                    let scope = TransientRootScope::enter();
                    let data = scope.root_nanbox(abi(data));
                    js(object(|o| {
                        set(o, "data", data.get());
                        set(o, "info", info.to_js());
                    }))
                });
            }
            Err(e) => promise.reject_string(&format!("Failed to encode image: {e}")),
        }
    });
    raw
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn info_counts_the_channels_that_the_file_holds() {
        let pixels = |alpha| image::RgbaImage::from_pixel(6, 4, image::Rgba([200, 100, 50, alpha]));
        for alpha in [128, 255] {
            let rgba = DynamicImage::ImageRgba8(pixels(alpha));
            let rgb = DynamicImage::ImageRgb8(rgba.to_rgb8());
            for image in [rgba.grayscale(), rgb.grayscale(), rgba, rgb] {
                for format in [ImageFormat::Jpeg, ImageFormat::Png, ImageFormat::WebP] {
                    let bytes = encode_to_vec(&image, format, 80, JpegOptions::default()).unwrap();
                    let file = image::load_from_memory(&bytes).unwrap().color();
                    let info = Info::of(&image, format, &bytes);
                    let case = format!("{:?} as {format:?}", image.color());
                    assert_eq!(info.channels, file.channel_count(), "{case}");
                    assert_eq!(info.has_alpha, file.has_alpha(), "{case}");
                }
                // The alpha of an AVIF is an auxiliary image.
                let bytes =
                    encode_to_vec(&image, ImageFormat::Avif, 80, JpegOptions::default()).unwrap();
                let auxiliary = bytes.windows(4).any(|w| w == b"auxC");
                let info = Info::of(&image, ImageFormat::Avif, &bytes);
                assert_eq!(info.has_alpha, auxiliary, "{:?} as AVIF", image.color());
                assert_eq!(info.channels, 3 + u8::from(auxiliary));
            }
        }
    }
}
