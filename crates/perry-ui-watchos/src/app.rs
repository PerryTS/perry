//! App lifecycle for watchOS.
//!
//! Since watchOS uses SwiftUI's @main App, the actual app lifecycle is managed
//! by the fixed PerryWatchApp.swift. This module stores config and provides
//! the entry point that Swift calls to run the compiled TypeScript init code.

use std::cell::RefCell;

use crate::tree::{self};

thread_local! {
    static PENDING_BODY: RefCell<Option<i64>> = const { RefCell::new(None) };
}

pub fn app_create(_title_ptr: *const u8, _width: f64, _height: f64) -> i64 {
    // On watchOS, the app is created by the SwiftUI @main struct.
    // We just return a handle to satisfy the API contract.
    //
    // Ask for notification authorization once here (mirrors iOS, which prompts
    // from `PerryAppDelegate.didFinishLaunching`). This runs during
    // `perry_main_init` on the Swift main thread, before the WatchKit run loop
    // starts, so the permission dialog fires at launch rather than on the first
    // `notificationSend`. Keeping it Rust-side avoids editing the fixed
    // PerryWatchApp.swift template.
    perry_ui_apple::system::notifications::request_authorization();
    1
}

pub fn app_set_body(_app_handle: i64, root_handle: i64) {
    tree::set_root(root_handle);
    PENDING_BODY.with(|b| {
        *b.borrow_mut() = Some(root_handle);
    });
}

pub fn app_run(_app_handle: i64) {
    // On watchOS, the SwiftUI run loop is managed by PerryWatchApp.swift.
    // The compiled TypeScript calls perry_ui_app_run() at the end of init,
    // but on watchOS this is a no-op — the Swift @main struct drives the loop.
    //
    // perry_main_init() is called from Swift before the app body is rendered,
    // so by the time SwiftUI queries the tree, it's fully built. Flag the
    // event loop as host-driven so the generated entry's drain loop exits
    // instead of parking on live timers — otherwise perry_main_init never
    // returns and SwiftUI never renders (the shell drives timer ticks).
    unsafe { js_set_event_loop_host_driven(1) };
    crate::state::install_runtime_hooks(crate::widgets::toast::show);
    if let Some(delay) = perry_ui::test_mode::exit_delay() {
        // A thread, because the Swift shell does not run its run loop yet. There is no screenshot.
        std::thread::spawn(move || {
            std::thread::sleep(delay);
            perry_ui::test_mode::exit();
        });
    }
}

unsafe extern "C" {
    /// Defined in `perry-runtime/src/event_pump.rs`. Tells the generated
    /// entry's event-drain loop that the Swift shell owns the run loop.
    fn js_set_event_loop_host_driven(v: i32);
}

/// A turn of the program, from the timer of the Swift shell.
#[unsafe(no_mangle)]
pub extern "C" fn perry_watchos_pump() {
    perry_ui::pump::turn(perry_ui::pump::frames);
}
