//! The iOS application and scene delegates. They add push notifications, deep
//! links and scene geometry to the shared app in `perry_ui_apple::app`.

use std::ffi::c_void;

use objc2::runtime::{AnyClass, AnyObject};
use objc2::{define_class, msg_send, ClassType};
use objc2_ui_kit::UIResponder;

use perry_ui_apple::app;
pub use perry_ui_apple::app::{app_set_body, set_timer};

unsafe extern "C" {
    /// Level 2 and above collects everything and lowers the GC trigger.
    fn js_gc_memory_pressure(level: u32) -> u32;
}

pub struct PerryAppDelegateIvars {}

define_class!(
    // UIKit builds the main menu only with responders.
    #[unsafe(super(UIResponder))]
    #[name = "PerryAppDelegate"]
    #[ivars = PerryAppDelegateIvars]
    pub struct PerryAppDelegate;

    impl PerryAppDelegate {
        #[unsafe(method(buildMenuWithBuilder:))]
        fn build_menu(&self, builder: &AnyObject) {
            unsafe {
                let _: () = msg_send![super(self), buildMenuWithBuilder: builder];
                perry_ui_apple::input::menu::build_menubar_for_builder(
                    builder as *const _ as *mut AnyObject,
                );
            }
        }

        #[unsafe(method(application:didFinishLaunchingWithOptions:))]
        fn did_finish_launching(&self, _application: &AnyObject, _options: *const AnyObject) -> bool {
            // Window creation is handled by PerrySceneDelegate.
            // Notification permission is requested on first use (see
            // notifications::request_authorization), not at launch.
            // Drain pending BGTaskScheduler registrations from `registerTask`
            // calls during module init (#538). BGTaskScheduler enforces a
            // "register all handlers during launch" contract — if we miss
            // this window, late-registered identifiers won't be reachable
            // for the OS's first wake-up.
            crate::background::flush_pending_registrations();
            true
        }

        /// UIKit memory-warning delivery (#6184). This is the last notice
        /// before jetsam terminates the app, so treat it as critical: force a
        /// full collect and clamp the GC trigger. Runs on the main thread,
        /// which owns the JS arena, so calling into the runtime here is safe.
        #[unsafe(method(applicationDidReceiveMemoryWarning:))]
        fn application_did_receive_memory_warning(&self, _application: &AnyObject) {
            unsafe {
                js_gc_memory_pressure(2);
            }
        }

        /// APNs handed us a device token (#95). Hex-format it and call the
        /// closure passed to `notificationRegisterRemote`.
        #[unsafe(method(application:didRegisterForRemoteNotificationsWithDeviceToken:))]
        fn did_register_for_remote_notifications(
            &self,
            _app: &AnyObject,
            device_token: &AnyObject,
        ) {
            unsafe {
                crate::notifications::dispatch_device_token(
                    device_token as *const _ as *mut AnyObject,
                );
            }
        }

        /// APNs rejected the registration. Logged to stderr.
        #[unsafe(method(application:didFailToRegisterForRemoteNotificationsWithError:))]
        fn did_fail_to_register_for_remote_notifications(
            &self,
            _app: &AnyObject,
            error: &AnyObject,
        ) {
            unsafe {
                crate::notifications::dispatch_registration_failure(
                    error as *const _ as *mut AnyObject,
                );
            }
        }

        /// Foreground remote-notification payload.
        #[unsafe(method(application:didReceiveRemoteNotification:))]
        fn did_receive_remote_notification(
            &self,
            _app: &AnyObject,
            user_info: &AnyObject,
        ) {
            unsafe {
                crate::notifications::dispatch_remote_payload(
                    user_info as *const _ as *mut AnyObject,
                );
            }
        }

        /// Background remote-notification payload (#98). UIKit always passes
        /// a non-null completion handler block; we forward it to the
        /// notifications module so the user's returned Promise can gate the
        /// `UIBackgroundFetchResult` signal.
        #[unsafe(method(application:didReceiveRemoteNotification:fetchCompletionHandler:))]
        fn did_receive_remote_notification_with_completion(
            &self,
            _app: &AnyObject,
            user_info: &AnyObject,
            completion: *mut AnyObject,
        ) {
            unsafe {
                crate::notifications::dispatch_remote_payload_with_completion(
                    user_info as *const _ as *mut AnyObject,
                    completion,
                );
            }
        }

        /// Custom URL scheme delivery (issue #583). Fires when the app is
        /// already running and the OS hands us a `myapp://…` URL.
        ///
        /// On scene-based apps the equivalent path is
        /// `scene(_:openURLContexts:)`; UIKit calls one or the other,
        /// never both, so wiring both surfaces is safe.
        #[unsafe(method(application:openURL:options:))]
        fn application_open_url(
            &self,
            _app: &AnyObject,
            url: &AnyObject,
            _options: &AnyObject,
        ) -> bool {
            unsafe {
                crate::deeplinks::dispatch_app_open_url(url as *const AnyObject);
            }
            true
        }

        /// Universal Link delivery (issue #583). The `userActivity` is an
        /// `NSUserActivity` whose `webpageURL` is the
        /// `https://yourdomain.com/path?…` link.
        #[unsafe(method(application:continueUserActivity:restorationHandler:))]
        fn application_continue_user_activity(
            &self,
            _app: &AnyObject,
            user_activity: &AnyObject,
            _restoration_handler: *const AnyObject,
        ) -> bool {
            unsafe {
                crate::deeplinks::dispatch_continue_user_activity(
                    user_activity as *const AnyObject,
                );
            }
            true
        }
    }
);

/// `scene:willConnectToSession:options:`.
unsafe extern "C" fn scene_will_connect(
    _this: *mut AnyObject,
    _sel: *const c_void,
    scene: *mut AnyObject,
    _session: *mut AnyObject,
    options: *mut AnyObject,
) {
    // A cold-start URL arrives here, before the program can register a handler;
    // the deeplinks module keeps it until one does (#583).
    crate::deeplinks::dispatch_scene_connection_options(options as *const AnyObject);
    app::connect_scene(scene);
    // The geometry is only known once the window is visible (#5536).
    crate::adaptive_layout::notify_if_changed();
}

/// SceneDelegate `scene(_:openURLContexts:)` — custom-scheme delivery
/// while the app is running (issue #583).
unsafe extern "C" fn scene_open_url_contexts(
    _this: *mut AnyObject,
    _sel: *const std::ffi::c_void,
    _scene: *mut AnyObject,
    contexts: *mut AnyObject,
) {
    crate::deeplinks::dispatch_scene_open_url_contexts(contexts as *const AnyObject);
}

/// SceneDelegate `scene(_:continueUserActivity:)` — Universal Link
/// delivery while the app is running (issue #583).
unsafe extern "C" fn scene_continue_user_activity(
    _this: *mut AnyObject,
    _sel: *const std::ffi::c_void,
    _scene: *mut AnyObject,
    activity: *mut AnyObject,
) {
    crate::deeplinks::dispatch_continue_user_activity(activity as *const AnyObject);
}

/// iOS 27 scene-geometry callback. UIKit passes the previous geometry; the
/// public Perry snapshot always reads the scene's current effective geometry.
unsafe extern "C" fn scene_did_update_effective_geometry(
    _this: *mut AnyObject,
    _sel: *const std::ffi::c_void,
    _scene: *mut AnyObject,
    _previous_geometry: *mut AnyObject,
) {
    crate::adaptive_layout::notify_if_changed();
}

/// UIViewController layout hook used by `perry/ios.onLayoutChange`. Calling
/// super preserves UIKit's own controller layout before we snapshot bounds,
/// traits, and safe-area insets.
unsafe extern "C" fn vc_view_did_layout_subviews(
    this: *mut AnyObject,
    _sel: *const std::ffi::c_void,
) {
    if let Some(superclass) = AnyClass::get(c"UIViewController") {
        let _: () = msg_send![super(this, superclass), viewDidLayoutSubviews];
    }
    crate::adaptive_layout::notify_if_changed();
}

fn register_delegates() {
    let _ = PerryAppDelegate::class();
    app::register_scene_delegate(scene_will_connect);
    app::register_view_controller();
    unsafe {
        app::add_method(
            c"PerrySceneDelegate",
            c"scene:openURLContexts:",
            scene_open_url_contexts as *const c_void,
            c"v@:@@",
        );
        app::add_method(
            c"PerrySceneDelegate",
            c"scene:continueUserActivity:",
            scene_continue_user_activity as *const c_void,
            c"v@:@@",
        );
        // iOS 27 sends it for every geometry change, continuous resizing
        // included. Older releases never call it.
        app::add_method(
            c"PerrySceneDelegate",
            c"windowScene:didUpdateEffectiveGeometry:",
            scene_did_update_effective_geometry as *const c_void,
            c"v@:@@",
        );
        app::add_method(
            c"PerryViewController",
            c"viewDidLayoutSubviews",
            vc_view_did_layout_subviews as *const c_void,
            c"v@:",
        );
    }
}

/// Run the app. `UIApplicationMain` never returns.
pub fn app_run(_app_handle: i64) {
    crate::crash_log::install_crash_hooks();
    app::runtime_hooks::register();
    register_delegates();
    app::run_application("PerryAppDelegate");
}

pub fn app_create(title_ptr: *const u8, width: f64, height: f64) -> i64 {
    crate::gc::ensure_registered();
    app::app_create(title_ptr, width, height)
}
