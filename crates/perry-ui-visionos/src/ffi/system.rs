//! `perry/system`.

/// No haptics.
#[unsafe(no_mangle)]
pub extern "C" fn perry_system_haptic_play(_type_ptr: i64) {}

perry_ui::export_device_idiom!("vision");
perry_ui::export_unsupported_share!(c"the share sheet is not implemented on visionOS");
