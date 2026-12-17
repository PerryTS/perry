//! The notifications only iOS has, next to the ones the Apple systems share.

mod background_push;
mod geofence;

pub use background_push::{dispatch_remote_payload_with_completion, on_background_receive};
pub use geofence::schedule_location;
pub use perry_ui_apple::system::notifications::*;
