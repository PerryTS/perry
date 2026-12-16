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

/// The handle of an image, its width and its height.
pub type Loaded = (i64, f64, f64);

/// Every image loaded, each once. A handle is a position here plus one.
pub struct Images<I>(Vec<Image<I>>);

impl<I> Images<I> {
    #[allow(clippy::new_without_default)]
    pub const fn new() -> Self {
        Self(Vec::new())
    }

    /// The image at `path`, if it is loaded already.
    pub fn find(&self, path: &str) -> Option<Loaded> {
        let index = self.0.iter().position(|image| image.path == path)?;
        let image = &self.0[index];
        Some((index as i64 + 1, image.width, image.height))
    }

    /// Keep what `decode` made of `path`: the backend's own image, its width and its height.
    /// Another thread may have added the same path since `find`, and then its image stays.
    pub fn add(&mut self, path: String, (native, width, height): (I, f64, f64)) -> Loaded {
        self.find(&path).unwrap_or_else(|| {
            self.0.push(Image {
                path,
                native,
                width,
                height,
            });
            (self.0.len() as i64, width, height)
        })
    }

    /// `find` or else `add`, for images of one thread.
    pub fn load(
        &mut self,
        path: String,
        decode: impl FnOnce(&str) -> Option<(I, f64, f64)>,
    ) -> Option<Loaded> {
        match self.find(&path) {
            Some(loaded) => Some(loaded),
            None => decode(&path).map(|decoded| self.add(path, decoded)),
        }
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

    /// Where the whole image goes for its `source` part to cover `target`.
    pub fn whole(&self, source: Area, target: Area) -> Area {
        let (x, y) = (target.w / source.w, target.h / source.h);
        Area {
            x: target.x - source.x * x,
            y: target.y - source.y * y,
            w: self.width * x,
            h: self.height * y,
        }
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
pub fn promise(path: &str, loaded: Option<Loaded>) -> i64 {
    match loaded {
        Some((handle, width, height)) => {
            perry_ffi::runtime_layouts::image_result(handle, width, height)
        }
        None => unsafe {
            let message = js_string(&format!("Failed to load image: {path}"));
            js_promise_rejected(js_nanbox_string(message as i64)) as i64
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
        assert_eq!(first, Some((1, 10.0, 20.0)));
        assert_eq!(images.load("b".into(), |_| None), None);
        assert_eq!(images.load("a".into(), |_| panic!("decoded twice")), first);
        assert_eq!(images.add("a".into(), ('b', 1.0, 1.0)), first.unwrap());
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
        assert_eq!(
            image.whole(area(0.5, 0.25, 0.5, 0.5), area(1.0, 2.0, 10.0, 20.0)),
            area(-9.0, -8.0, 200.0, 800.0)
        );
    }
}
