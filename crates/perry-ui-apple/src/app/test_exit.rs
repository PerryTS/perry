//! `PERRY_UI_TEST_MODE`: take a screenshot and exit, so a run on a simulator
//! ends without a person.

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Sel};
use objc2::{define_class, msg_send, AnyThread};
use objc2_foundation::NSObject;

/// If `PERRY_UI_TEST_MODE=1`, schedule an NSTimer that writes a screenshot
/// (when `PERRY_UI_SCREENSHOT_PATH` is set) and exits cleanly. Mirrors the
/// hook perry-ui-macos installs; lets iOS doc-example programs be
/// verified under `xcrun simctl` in CI without a human.
pub(super) unsafe fn install_timer() {
    if !perry_ui::test_mode::is_test_mode() {
        return;
    }
    let delay_secs = perry_ui::test_mode::exit_delay_ms() as f64 / 1000.0;
    let target = PerryTestExitTarget::new();
    let sel = Sel::register(c"testExit:");
    let _: Retained<AnyObject> = msg_send![
        objc2::class!(NSTimer),
        scheduledTimerWithTimeInterval: delay_secs,
        target: &*target,
        selector: sel,
        userInfo: std::ptr::null::<AnyObject>(),
        repeats: false
    ];
    std::mem::forget(target);
}

pub struct PerryTestExitTargetIvars;

define_class!(
    #[unsafe(super(NSObject))]
    #[name = "PerryTestExitTarget"]
    #[ivars = PerryTestExitTargetIvars]
    pub struct PerryTestExitTarget;

    impl PerryTestExitTarget {
        #[unsafe(method(testExit:))]
        fn test_exit(&self, _sender: &AnyObject) {
            if let Some(path) = perry_ui::test_mode::screenshot_path() {
                let mut len: usize = 0;
                let ptr = crate::uikit::screenshot::perry_ui_screenshot_capture(&mut len as *mut usize);
                if !ptr.is_null() && len > 0 {
                    perry_ui::test_mode::write_screenshot_bytes(&path, ptr, len);
                    unsafe { libc::free(ptr as *mut libc::c_void); }
                }
            }
            use std::io::Write;
            let _ = std::io::stdout().flush();
            let _ = std::io::stderr().flush();
            std::process::exit(0);
        }
    }
);

impl PerryTestExitTarget {
    fn new() -> Retained<Self> {
        let this = Self::alloc().set_ivars(PerryTestExitTargetIvars);
        unsafe { msg_send![super(this), init] }
    }
}
