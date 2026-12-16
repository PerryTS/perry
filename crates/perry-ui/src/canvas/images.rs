//! The images `loadImage` decodes for `drawImage`.

use super::Area;
use std::ffi::c_void;

unsafe extern "C" {
    fn js_object_get_field_by_name_f64(obj: *mut c_void, key: *const c_void) -> f64;
    fn js_string_from_bytes(data: *const u8, len: u32) -> *mut c_void;
    fn js_nanbox_string(ptr: i64) -> f64;
    fn js_promise_rejected(reason: f64) -> *mut c_void;
}

pub struct Image<I> {
    path: String,
    pub native: I,
    width: f64,
    height: f64,
}

/// Every image loaded, each once. A handle is a position here plus one.
pub struct Images<I>(Vec<Image<I>>);

impl<I> Images<I> {
    #[allow(clippy::new_without_default)]
    pub const fn new() -> Self {
        Self(Vec::new())
    }

    /// The image at `path`, which `decode` turns into the backend's own with its width and
    /// height. The answer is what `promise` takes.
    pub fn load(
        &mut self,
        path: String,
        decode: impl FnOnce(&str) -> Option<(I, f64, f64)>,
    ) -> Result<(i64, f64, f64), String> {
        let index = match self.0.iter().position(|image| image.path == path) {
            Some(index) => index,
            None => {
                let Some((native, width, height)) = decode(&path) else {
                    return Err(format!("Failed to load image: {path}"));
                };
                self.0.push(Image {
                    path,
                    native,
                    width,
                    height,
                });
                self.0.len() - 1
            }
        };
        let image = &self.0[index];
        Ok((index as i64 + 1, image.width, image.height))
    }

    pub fn get(&self, handle: i64) -> Option<&Image<I>> {
        self.0.get(usize::try_from(handle).ok()?.checked_sub(1)?)
    }
}

impl<I> Image<I> {
    /// The part of the image to draw and where. A width or height that is not positive means
    /// the image's own for the source, and the source's for the target. A source that reaches
    /// outside the image is cut to it and the target in proportion, as on HTML canvas.
    pub fn placement(&self, source: Area, target: Area) -> Option<(Area, Area)> {
        let or = |size: f64, own: f64| if size > 0.0 { size } else { own };
        let (w, h) = (or(source.w, self.width), or(source.h, self.height));
        let (x, w, dx, dw) = cut(source.x, w, self.width, target.x, or(target.w, w))?;
        let (y, h, dy, dh) = cut(source.y, h, self.height, target.y, or(target.h, h))?;
        let area = |x, y, w, h| Area { x, y, w, h };
        Some((area(x, y, w, h), area(dx, dy, dw, dh)))
    }
}

/// One axis of `placement`.
fn cut(start: f64, length: f64, own: f64, to: f64, to_length: f64) -> Option<(f64, f64, f64, f64)> {
    let scale = to_length / length;
    let from = start.max(0.0);
    let kept = (start + length).min(own) - from;
    (kept > 0.0 && scale > 0.0).then(|| (from, kept, to + (from - start) * scale, kept * scale))
}

/// A promise of `{ width, height }` with the handle `drawImage` takes, or of the error.
pub fn promise(loaded: Result<(i64, f64, f64), String>) -> i64 {
    match loaded {
        Ok((handle, width, height)) => {
            perry_ffi::runtime_layouts::image_result(handle, width, height)
        }
        Err(message) => unsafe {
            js_promise_rejected(js_nanbox_string(js_string(&message) as i64)) as i64
        },
    }
}

unsafe fn js_string(text: &str) -> *mut c_void {
    js_string_from_bytes(text.as_ptr(), text.len() as u32)
}

/// The handle behind the object `promise` resolved to, or `image` itself when it is a handle.
pub fn handle_from_arg(image: i64) -> i64 {
    if image <= 0 {
        return image;
    }
    // Allocating the key can move the object.
    let roots = perry_ffi::TransientRootScope::enter();
    let object = roots.root_addr(image);
    let value = unsafe {
        let key = js_string("__perryImageHandle");
        js_object_get_field_by_name_f64(object.get() as *mut c_void, key)
    };
    if value.is_finite() && value > 0.0 {
        value as i64
    } else {
        image
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AUTO: Area = Area {
        x: 0.0,
        y: 0.0,
        w: -1.0,
        h: -1.0,
    };

    fn area(x: f64, y: f64, w: f64, h: f64) -> Area {
        Area { x, y, w, h }
    }

    #[test]
    fn an_image_loads_once_and_keeps_its_handle() {
        let mut images = Images::new();
        let first = images.load("a".into(), |_| Some(('a', 10.0, 20.0)));
        assert_eq!(first, Ok((1, 10.0, 20.0)));
        assert_eq!(
            images.load("b".into(), |_| None),
            Err("Failed to load image: b".into())
        );
        assert_eq!(images.load("a".into(), |_| panic!("decoded twice")), first);
        assert_eq!(images.get(1).unwrap().native, 'a');
        assert!([0, -1, 2].iter().all(|&h| images.get(h).is_none()));
    }

    #[test]
    fn a_placement_defaults_to_the_image_and_stays_inside_it() {
        let mut images = Images::new();
        images.load("a".into(), |_| Some(((), 10.0, 20.0))).unwrap();
        let image = images.get(1).unwrap();
        let whole = area(0.0, 0.0, 10.0, 20.0);
        assert_eq!(image.placement(AUTO, AUTO), Some((whole, whole)));
        assert_eq!(
            image.placement(area(5.0, -10.0, 10.0, 20.0), area(0.0, 0.0, 20.0, 40.0)),
            Some((area(5.0, 0.0, 5.0, 10.0), area(0.0, 20.0, 10.0, 20.0)))
        );
        assert_eq!(image.placement(area(10.0, 0.0, 5.0, 5.0), AUTO), None);
    }
}
