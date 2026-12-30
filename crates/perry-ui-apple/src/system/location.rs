//! Where the device is, on `CLLocationManager`: `getLocation` and the `geolocation*` functions
//! of `perry/system`. Each request has a manager of its own until it is answered.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;

use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, NSObject};
use objc2::{AnyThread, DefinedClass, Encode, Encoding, define_class, msg_send};
use objc2_foundation::NSString;
use perry_ui::callback::Callback;
use perry_ui::js;

/// Latitude, longitude, accuracy in meters and time in milliseconds.
type Position = [f64; 4];

type OnPosition = Box<dyn FnOnce(Result<Position, &str>)>;

enum Request {
    Position(OnPosition),
    Updates(Callback),
    Permission(Callback),
}

/// The manager does not retain its delegate.
struct Session {
    request: Request,
    manager: Retained<AnyObject>,
    _delegate: Retained<LocationDelegate>,
}

thread_local! {
    static SESSIONS: RefCell<HashMap<i64, Session>> = RefCell::default();
    static LAST_SESSION: Cell<i64> = const { Cell::new(0) };
}

// CLAuthorizationStatus
const NOT_DETERMINED: i32 = 0;
const RESTRICTED: i32 = 1;
const AUTHORIZED_ALWAYS: i32 = 3;
const AUTHORIZED_WHEN_IN_USE: i32 = 4;

fn is_granted(status: i32) -> bool {
    matches!(status, AUTHORIZED_ALWAYS | AUTHORIZED_WHEN_IN_USE)
}

fn status_name(status: i32) -> &'static str {
    match status {
        _ if is_granted(status) => "granted",
        RESTRICTED => "restricted",
        _ => "denied",
    }
}

#[repr(C)]
#[derive(Copy, Clone)]
struct Coordinate {
    latitude: f64,
    longitude: f64,
}

unsafe impl Encode for Coordinate {
    const ENCODING: Encoding = Encoding::Struct(
        "CLLocationCoordinate2D",
        &[Encoding::Double, Encoding::Double],
    );
}

define_class!(
    #[unsafe(super(NSObject))]
    #[name = "PerryLocationDelegate"]
    #[ivars = i64]
    struct LocationDelegate;

    impl LocationDelegate {
        #[unsafe(method(locationManager:didUpdateLocations:))]
        fn did_update(&self, _manager: &AnyObject, locations: &AnyObject) {
            let position = unsafe { last_position(locations) };
            let updates = SESSIONS.with_borrow(|sessions| match &sessions.get(self.ivars())?.request {
                Request::Updates(callback) => Some(callback.clone()),
                _ => None,
            });
            match (updates, position) {
                (Some(callback), Some(position)) => {
                    js::pump();
                    callback.call_with(|| position);
                }
                (Some(_), None) => {}
                (None, position) => answer(*self.ivars(), position.ok_or("no-location")),
            }
        }

        #[unsafe(method(locationManager:didFailWithError:))]
        fn did_fail(&self, _manager: &AnyObject, error: &AnyObject) {
            let description: Option<Retained<NSString>> =
                unsafe { msg_send![error, localizedDescription] };
            let description = description.map(|text| text.to_string());
            answer(
                *self.ivars(),
                Err(description.as_deref().unwrap_or("location-error")),
            );
        }

        /// The system also calls this when the manager is created, while the user has not
        /// decided yet.
        #[unsafe(method(locationManagerDidChangeAuthorization:))]
        fn did_change_authorization(&self, manager: &AnyObject) {
            let status = status(manager);
            if status == NOT_DETERMINED {
                return;
            }
            let id = *self.ivars();
            if let Some(callback) = take(id, |request| match request {
                Request::Permission(callback) => Ok(callback),
                other => Err(other),
            }) {
                js::pump();
                callback.call(|| js::string(status_name(status)));
            } else if !is_granted(status) {
                answer(id, Err("permission-denied"));
            } else if waits_for_position(id) {
                let _: () = unsafe { msg_send![manager, requestLocation] };
            }
        }
    }
);

fn status(manager: &AnyObject) -> i32 {
    unsafe { msg_send![manager, authorizationStatus] }
}

unsafe fn last_position(locations: &AnyObject) -> Option<Position> {
    let location: Option<Retained<AnyObject>> = msg_send![locations, lastObject];
    let location = location?;
    let coordinate: Coordinate = msg_send![&*location, coordinate];
    let accuracy: f64 = msg_send![&*location, horizontalAccuracy];
    let time: Option<Retained<AnyObject>> = msg_send![&*location, timestamp];
    let seconds: f64 = time.map_or(0.0, |time| msg_send![&*time, timeIntervalSince1970]);
    Some([
        coordinate.latitude,
        coordinate.longitude,
        accuracy,
        seconds * 1000.0,
    ])
}

/// End session `id` if `pick` wants its request, and leave it as it is otherwise.
fn take<T>(id: i64, pick: impl FnOnce(Request) -> Result<T, Request>) -> Option<T> {
    SESSIONS.with_borrow_mut(|sessions| {
        let session = sessions.remove(&id)?;
        match pick(session.request) {
            Ok(picked) => Some(picked),
            Err(request) => {
                sessions.insert(id, Session { request, ..session });
                None
            }
        }
    })
}

fn waits_for_position(id: i64) -> bool {
    SESSIONS.with_borrow(|sessions| {
        matches!(
            sessions.get(&id),
            Some(Session {
                request: Request::Position(_),
                ..
            })
        )
    })
}

/// Answer the request for one position of session `id`, when it still waits.
fn answer(id: i64, position: Result<Position, &str>) {
    let waiting = take(id, |request| match request {
        Request::Position(answer) => Ok(answer),
        other => Err(other),
    });
    if let Some(answer) = waiting {
        js::pump();
        answer(position);
    }
}

fn begin(request: Request) -> (i64, Retained<AnyObject>) {
    let id = LAST_SESSION.get() + 1;
    LAST_SESSION.set(id);
    let class = AnyClass::get(c"CLLocationManager")
        .expect("CLLocationManager not found: link CoreLocation.framework");
    let manager: Retained<AnyObject> = unsafe { msg_send![class, new] };
    let delegate = LocationDelegate::alloc().set_ivars(id);
    let delegate: Retained<LocationDelegate> = unsafe { msg_send![super(delegate), init] };
    let _: () = unsafe { msg_send![&*manager, setDelegate: &*delegate] };
    let session = Session {
        request,
        manager: manager.clone(),
        _delegate: delegate,
    };
    SESSIONS.with_borrow_mut(|sessions| sessions.insert(id, session));
    (id, manager)
}

/// Get one position, and first the permission when the user has not decided yet.
fn request_position(give: impl FnOnce(Result<Position, &str>) + 'static) {
    let (id, manager) = begin(Request::Position(Box::new(give)));
    match status(&manager) {
        NOT_DETERMINED => {
            let _: () = unsafe { msg_send![&*manager, requestWhenInUseAuthorization] };
        }
        status if is_granted(status) => {
            let _: () = unsafe { msg_send![&*manager, requestLocation] };
        }
        _ => answer(id, Err("permission-denied")),
    }
}

/// `callback` gets the latitude and the longitude, both `NaN` when there is no position.
pub fn request_location(callback: f64) {
    let callback = Callback::new(callback);
    request_position(move |position| {
        let [latitude, longitude, ..] = position.unwrap_or([f64::NAN; 4]);
        callback.call_with(|| [latitude, longitude]);
    });
}

pub fn get_current(on_success: f64, on_error: f64) {
    let (on_success, on_error) = (Callback::new(on_success), Callback::new(on_error));
    request_position(move |position| match position {
        Ok(position) => {
            on_success.call_with(|| position);
        }
        Err(message) => on_error.call(|| js::string(message)),
    });
}

pub fn watch(callback: f64) -> f64 {
    let (id, manager) = begin(Request::Updates(Callback::new(callback)));
    let _: () = unsafe { msg_send![&*manager, startUpdatingLocation] };
    id as f64
}

pub fn stop_watch(id: f64) {
    let id = id as i64;
    let watched = SESSIONS.with_borrow_mut(|sessions| {
        matches!(sessions.get(&id)?.request, Request::Updates(_)).then(|| sessions.remove(&id))?
    });
    if let Some(session) = watched {
        let _: () = unsafe { msg_send![&*session.manager, stopUpdatingLocation] };
    }
}

pub fn request_permission(callback: f64) {
    let callback = Callback::new(callback);
    let (id, manager) = begin(Request::Permission(callback.clone()));
    let status = status(&manager);
    if status == NOT_DETERMINED {
        let _: () = unsafe { msg_send![&*manager, requestWhenInUseAuthorization] };
    } else {
        SESSIONS.with_borrow_mut(|sessions| sessions.remove(&id));
        js::pump();
        callback.call(|| js::string(status_name(status)));
    }
}
