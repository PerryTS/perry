//! Notifications that fire on entering a region (#96). Only iOS has the trigger.

use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject};
use objc2::{msg_send, Encode, Encoding, RefEncode};
use objc2_foundation::NSString;
use perry_ffi::copy_string_from_raw as str_from_header;
use perry_ui_apple::system::notifications::{build_content, request_authorization, submit_request};

/// Schedule a notification firing on geofence entry (#96, location trigger).
/// Uses `CLCircularRegion` (CoreLocation) wrapped in
/// `UNLocationNotificationTrigger`. CoreLocation must be linked
/// (`-framework CoreLocation` in compile.rs's iOS link line) and the app
/// must request `NSLocationWhenInUseUsageDescription` in Info.plist.
pub fn schedule_location(
    id_ptr: *const u8,
    title_ptr: *const u8,
    body_ptr: *const u8,
    lat: f64,
    lon: f64,
    radius: f64,
) {
    request_authorization();
    let id = unsafe { str_from_header(id_ptr) };
    let title = unsafe { str_from_header(title_ptr) };
    let body = unsafe { str_from_header(body_ptr) };

    unsafe {
        let Some(content) = build_content(&title, &body) else {
            return;
        };
        let Some(region_cls) = AnyClass::get(c"CLCircularRegion") else {
            eprintln!(
                "[perry] schedule_location: CoreLocation not loaded — region trigger skipped"
            );
            return;
        };
        // CLLocationCoordinate2D is two consecutive f64s — pass via the
        // `initWithCenter:radius:identifier:` selector that takes the struct
        // by value. `CLCircularRegion *` is allocated then init'd.
        let region_alloc: *mut AnyObject = msg_send![region_cls, alloc];
        let coord = CLLocationCoordinate2D {
            latitude: lat,
            longitude: lon,
        };
        let ident_ns = NSString::from_str(&id);
        let region_raw: *mut AnyObject = msg_send![
            region_alloc,
            initWithCenter: coord,
            radius: radius,
            identifier: &*ident_ns
        ];
        if region_raw.is_null() {
            return;
        }
        // notifyOnEntry / notifyOnExit default to true on iOS 14+, but be explicit.
        let _: () = msg_send![region_raw, setNotifyOnEntry: true];
        let _: () = msg_send![region_raw, setNotifyOnExit: false];

        let Some(trigger_cls) = AnyClass::get(c"UNLocationNotificationTrigger") else {
            return;
        };
        let trigger: Retained<AnyObject> = msg_send![
            trigger_cls,
            triggerWithRegion: region_raw,
            repeats: false
        ];
        submit_request(&id, &*content, &*trigger);
    }
}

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

unsafe impl RefEncode for CLLocationCoordinate2D {
    const ENCODING_REF: Encoding = Encoding::Pointer(&Self::ENCODING);
}
