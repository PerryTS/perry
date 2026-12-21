//! Map: `MKMapView` from MapKit, reached by class name so that this crate does
//! not link the framework. The program does.

use objc2::encode::{Encode, Encoding};
use objc2::msg_send;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject};
use objc2_foundation::NSString;

use super::NativeView;

#[repr(C)]
#[derive(Copy, Clone)]
struct CLLocationCoordinate2D {
    latitude: f64,
    longitude: f64,
}
unsafe impl Encode for CLLocationCoordinate2D {
    const ENCODING: Encoding = Encoding::Struct(
        "CLLocationCoordinate2D",
        &[Encoding::Double, Encoding::Double],
    );
}

#[repr(C)]
#[derive(Copy, Clone)]
struct MKCoordinateSpan {
    latitude_delta: f64,
    longitude_delta: f64,
}
unsafe impl Encode for MKCoordinateSpan {
    const ENCODING: Encoding =
        Encoding::Struct("MKCoordinateSpan", &[Encoding::Double, Encoding::Double]);
}

#[repr(C)]
#[derive(Copy, Clone)]
struct MKCoordinateRegion {
    center: CLLocationCoordinate2D,
    span: MKCoordinateSpan,
}
unsafe impl Encode for MKCoordinateRegion {
    const ENCODING: Encoding = Encoding::Struct(
        "MKCoordinateRegion",
        &[CLLocationCoordinate2D::ENCODING, MKCoordinateSpan::ENCODING],
    );
}

/// Returns 0 if MapKit is not loaded.
pub fn create(width: f64, height: f64) -> i64 {
    unsafe {
        let Some(cls) = AnyClass::get(c"MKMapView") else {
            return 0;
        };
        let alloc: *mut AnyObject = msg_send![cls, alloc];
        let frame = super::frame(width.max(40.0), height.max(40.0));
        let raw: *mut AnyObject = msg_send![alloc, initWithFrame: frame];
        let map: Retained<AnyObject> = match Retained::from_raw(raw) {
            Some(r) => r,
            None => return 0,
        };
        #[cfg(target_os = "macos")]
        let _: () = msg_send![&*map, setShowsZoomControls: true];
        let _: () = msg_send![&*map, setShowsCompass: true];
        #[cfg(not(target_os = "macos"))]
        let _: () = msg_send![&*map, setShowsScale: true];
        super::register_widget(Retained::cast_unchecked::<NativeView>(map))
    }
}

pub fn set_region(handle: i64, lat: f64, lon: f64, lat_span: f64, lon_span: f64) {
    let Some(view) = super::get_widget(handle) else {
        return;
    };
    let region = MKCoordinateRegion {
        center: CLLocationCoordinate2D {
            latitude: lat,
            longitude: lon,
        },
        span: MKCoordinateSpan {
            latitude_delta: lat_span.max(0.001),
            longitude_delta: lon_span.max(0.001),
        },
    };
    unsafe {
        let _: () = msg_send![&*view, setRegion: region, animated: true];
    }
}

pub fn add_pin(handle: i64, lat: f64, lon: f64, title_ptr: *const u8) {
    let Some(view) = super::get_widget(handle) else {
        return;
    };
    // SAFETY: the FFI contract supplies a runtime string or null.
    let title = unsafe { perry_ffi::copy_string_from_raw(title_ptr) };
    unsafe {
        let Some(cls) = AnyClass::get(c"MKPointAnnotation") else {
            return;
        };
        let alloc: *mut AnyObject = msg_send![cls, alloc];
        let pin: *mut AnyObject = msg_send![alloc, init];
        let coord = CLLocationCoordinate2D {
            latitude: lat,
            longitude: lon,
        };
        let _: () = msg_send![pin, setCoordinate: coord];
        if !title.is_empty() {
            let ns = NSString::from_str(&title);
            let _: () = msg_send![pin, setTitle: &*ns];
        }
        let _: () = msg_send![&*view, addAnnotation: pin];
    }
}

pub fn clear_pins(handle: i64) {
    let Some(view) = super::get_widget(handle) else {
        return;
    };
    unsafe {
        let annotations: *mut AnyObject = msg_send![&*view, annotations];
        if annotations.is_null() {
            return;
        }
        let _: () = msg_send![&*view, removeAnnotations: annotations];
    }
}

/// 0 is standard, 1 satellite and 2 hybrid, in the order of `MKMapType`.
pub fn set_map_type(handle: i64, style: i64) {
    let Some(view) = super::get_widget(handle) else {
        return;
    };
    let map_type = match style {
        1 => 1u64,
        2 => 2u64,
        _ => 0u64,
    };
    unsafe {
        let _: () = msg_send![&*view, setMapType: map_type];
    }
}
