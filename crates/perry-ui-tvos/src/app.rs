//! The tvOS application and scene delegates, around the shared app in
//! `perry_ui_apple::app`.

use std::ffi::c_void;

use objc2::runtime::AnyObject;
use objc2::{define_class, ClassType};
use objc2_foundation::NSObject;

use perry_ui_apple::app;
pub use perry_ui_apple::app::{app_create, app_set_body, set_timer};

unsafe extern "C" {
    /// Level 2 and above collects everything and lowers the GC trigger.
    fn js_gc_memory_pressure(level: u32) -> u32;
}

pub struct PerryAppDelegateIvars {}

define_class!(
    #[unsafe(super(NSObject))]
    #[name = "PerryAppDelegate"]
    #[ivars = PerryAppDelegateIvars]
    pub struct PerryAppDelegate;

    impl PerryAppDelegate {
        #[unsafe(method(application:didFinishLaunchingWithOptions:))]
        fn did_finish_launching(&self, _application: &AnyObject, _options: *const AnyObject) -> bool {
            // Window creation is handled by PerrySceneDelegate.
            // Drain pending BGTaskScheduler registrations from `registerTask`
            // calls during module init (#538).
            crate::background::flush_pending_registrations();
            true
        }

        /// UIKit memory-warning delivery (#6184). On tvOS a memory warning is
        /// the last notice before the app is terminated, so treat it as
        /// critical: force a full collect and clamp the GC trigger. Runs on
        /// the main thread, which owns the JS arena.
        #[unsafe(method(applicationDidReceiveMemoryWarning:))]
        fn application_did_receive_memory_warning(&self, _application: &AnyObject) {
            unsafe {
                js_gc_memory_pressure(2);
            }
        }
    }
);

/// `scene:willConnectToSession:options:`.
unsafe extern "C" fn scene_will_connect(
    _this: *mut AnyObject,
    _sel: *const c_void,
    scene: *mut AnyObject,
    _session: *mut AnyObject,
    _options: *mut AnyObject,
) {
    app::connect_scene(scene);
}

/// Run the app. `UIApplicationMain` never returns.
pub fn app_run(_app_handle: i64) {
    crate::crash_log::install_crash_hooks();
    app::runtime_hooks::register();
    let _ = PerryAppDelegate::class();
    app::register_scene_delegate(scene_will_connect);
    app::register_view_controller();
    app::run_application("PerryAppDelegate");
}
