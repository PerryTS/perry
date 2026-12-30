//! `.metadata()`: facts of the input, whatever the pipeline does to it.

use image::{DynamicImage, ImageFormat};
use perry_ffi::{
    Handle, JsPromise, JsValue, ObjectHeader, Promise, TransientRootScope, alloc_string,
    get_handle, pool, runtime_layouts::RECORD_F31_0,
};

use crate::exports::{abi, numbers, set, text};
use crate::{SharpHandle, cmyk, fmt_name, read_exif_orientation};

#[derive(Clone, Copy, Debug)]
pub struct InputFacts {
    /// `None` for an image that the program described with `create`.
    format: Option<ImageFormat>,
    /// The size of an encoded input that came as bytes and not as a file.
    size: Option<usize>,
    width: u32,
    height: u32,
    channels: u8,
    has_alpha: bool,
    space: &'static str,
    depth: &'static str,
    /// The EXIF orientation, when the image states one.
    orientation: Option<u8>,
    pages: Option<u32>,
}

impl InputFacts {
    pub(crate) fn of(image: &DynamicImage, encoded: Option<(ImageFormat, &[u8])>) -> Self {
        let color = image.color();
        let inks = encoded.is_some_and(|(format, bytes)| {
            format == ImageFormat::Jpeg && cmyk::has_four_inks(bytes)
        });
        InputFacts {
            format: encoded.map(|(format, _)| format),
            size: None,
            width: image.width(),
            height: image.height(),
            channels: if inks { 4 } else { color.channel_count() },
            has_alpha: color.has_alpha(),
            space: match color.has_color() {
                _ if inks => "cmyk",
                true => "srgb",
                false => "b-w",
            },
            depth: match color.bytes_per_pixel() / color.channel_count() {
                1 => "uchar",
                2 => "ushort",
                _ => "float",
            },
            orientation: encoded.and_then(|(_, bytes)| read_exif_orientation(bytes)),
            pages: encoded.and_then(|(format, bytes)| match format {
                ImageFormat::Gif => Some(gif_pages(bytes)),
                ImageFormat::WebP => webp_pages(bytes),
                _ => None,
            }),
        }
    }

    pub(crate) fn with_size(self, size: usize) -> Self {
        InputFacts {
            size: Some(size),
            ..self
        }
    }

    fn to_js(self) -> f64 {
        let scope = TransientRootScope::enter();
        let record = RECORD_F31_0.rooted_record(&scope);
        unsafe {
            let format = self.format.map_or("raw", fmt_name);
            record.set(0, JsValue::from_string_ptr(alloc_string(format).as_raw()));
            record.set(1, JsValue::from_number(self.width as f64));
            record.set(2, JsValue::from_number(self.height as f64));
            record.set(3, JsValue::from_number(self.channels as f64));
            record.set(
                4,
                JsValue::from_string_ptr(alloc_string(self.space).as_raw()),
            );
            record.set(5, JsValue::from_bool(self.has_alpha));
        }
        let facts = scope.root_nanbox(abi(JsValue::from_object_ptr(
            record.get() as *mut ObjectHeader
        )));
        if let Some(format) = self.format {
            set(&facts, "mediaType", text(format.to_mime_type()));
        }
        if let Some(size) = self.size {
            set(&facts, "size", size as f64);
        }
        set(&facts, "depth", text(self.depth));
        if let Some(pages) = self.pages {
            set(&facts, "pages", pages as f64);
        }
        if let Some(orientation) = self.orientation {
            set(&facts, "orientation", orientation as f64);
        }
        // Orientations 5 to 8 turn the image by a quarter.
        let (width, height) = match self.orientation {
            Some(5..=8) => (self.height, self.width),
            _ => (self.width, self.height),
        };
        let upright = [("width", width as f64), ("height", height as f64)];
        set(&facts, "autoOrient", numbers(&upright));
        facts.get()
    }
}

/// The images of a GIF. A file that ends early counts those it has.
fn gif_pages(bytes: &[u8]) -> u32 {
    count_gif_images(bytes).max(1)
}

fn count_gif_images(bytes: &[u8]) -> u32 {
    /// Bytes of the colour table that a packed field announces.
    fn table(packed: u8) -> usize {
        if packed & 0x80 == 0 {
            0
        } else {
            3 << ((packed & 7) + 1)
        }
    }
    /// The offset after a chain of data blocks.
    fn after_blocks(bytes: &[u8], mut at: usize) -> usize {
        while let Some(&len) = bytes.get(at) {
            at += 1 + len as usize;
            if len == 0 {
                break;
            }
        }
        at
    }
    let mut pages = 0;
    let Some(&packed) = bytes.get(10) else {
        return pages;
    };
    let mut at = 13 + table(packed);
    loop {
        match bytes.get(at) {
            Some(0x21) => at = after_blocks(bytes, at + 2),
            Some(0x2C) => {
                pages += 1;
                let Some(&packed) = bytes.get(at + 9) else {
                    return pages;
                };
                at = after_blocks(bytes, at + 11 + table(packed));
            }
            _ => return pages,
        }
    }
}

/// The chunks of a WebP. A length may be false: the payload is what is there.
fn webp_chunks(bytes: &[u8]) -> impl Iterator<Item = (&[u8], &[u8])> {
    let is_webp = bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP");
    let mut rest = if is_webp { &bytes[12..] } else { &[] };
    std::iter::from_fn(move || {
        let (header, after) = rest.split_at_checked(8)?;
        let len = u32::from_le_bytes([header[4], header[5], header[6], header[7]]) as usize;
        let payload = &after[..len.min(after.len())];
        rest = after.get(len.saturating_add(len & 1)..).unwrap_or(&[]);
        Some((&header[..4], payload))
    })
}

/// The frames of an animated WebP; `None` for a still one.
fn webp_pages(bytes: &[u8]) -> Option<u32> {
    let frames = webp_chunks(bytes).filter(|(id, _)| *id == b"ANMF").count();
    (frames > 0).then_some(frames as u32)
}

/// The EXIF data of a WebP. The npm package writes it after the prefix that
/// JPEG puts before it, which the EXIF reader takes for a broken header.
pub(crate) fn webp_exif(bytes: &[u8]) -> Option<&[u8]> {
    let (_, exif) = webp_chunks(bytes).find(|(id, _)| *id == b"EXIF")?;
    Some(exif.strip_prefix(b"Exif\0\0").unwrap_or(exif))
}

#[unsafe(no_mangle)]
pub extern "C" fn js_sharp_metadata(handle: Handle) -> *mut Promise {
    let promise = JsPromise::new();
    let raw = promise.as_raw();
    pool::run(move || match get_handle::<SharpHandle>(handle) {
        Some(sharp) => {
            let facts = sharp.input;
            promise.resolve_with(move || JsValue::from_bits(facts.to_js().to_bits()));
        }
        None => promise.reject_string("Invalid sharp handle"),
    });
    raw
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two images, each with an extension before it; the second has a colour
    /// table of its own.
    const GIF: &[u8] = &[
        b'G', b'I', b'F', b'8', b'9', b'a', 1, 0, 1, 0, 0x80, 0, 0, // header, 2 colours
        0, 0, 0, 255, 255, 255, // global table
        0x21, 0xF9, 4, 0, 10, 0, 0, 0, // graphic control
        0x2C, 0, 0, 0, 0, 1, 0, 1, 0, 0, 2, 2, 0x44, 1, 0, // image
        0x21, 0xF9, 4, 0, 10, 0, 0, 0, // graphic control
        0x2C, 0, 0, 0, 0, 1, 0, 1, 0, 0x80, 1, 2, 3, 4, 5, 6, 2, 2, 0x44, 1, 0, // image
        0x3B,
    ];

    #[test]
    fn gif_images_are_counted_without_decoding() {
        assert_eq!(gif_pages(GIF), 2);
        for end in 0..GIF.len() {
            assert!((1..=2).contains(&gif_pages(&GIF[..end])), "cut at {end}");
        }
    }

    #[test]
    fn a_webp_chunk_may_claim_any_length() {
        let mut webp = b"RIFF\0\0\0\0WEBP".to_vec();
        assert_eq!(webp_pages(&webp), None);
        webp.extend(b"ANMF\x01\0\0\0x\0ANMF\0\0\0\0");
        assert_eq!(webp_pages(&webp), Some(2));
        webp.extend(b"ANMF\xff\xff\xff\xff");
        assert_eq!(webp_pages(&webp), Some(3));
    }

    #[test]
    fn webp_exif_is_read_with_and_without_the_jpeg_prefix() {
        let tiff = b"II*\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0\x06\0\0\0\0\0\0\0";
        for prefix in [&b"Exif\0\0"[..], b""] {
            let exif = [prefix, tiff].concat();
            let mut webp = b"RIFF\0\0\0\0WEBPEXIF".to_vec();
            webp.extend((exif.len() as u32).to_le_bytes());
            webp.extend(exif);
            assert_eq!(read_exif_orientation(&webp), Some(6));
            for end in 0..webp.len() {
                read_exif_orientation(&webp[..end]);
            }
        }
    }
}
