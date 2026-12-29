//! Recovers the root window after a system modal goes away (#5203).
//!
//! Mutating the root widget tree while a system-presented modal is on screen
//! (the StoreKit purchase sheet, ASWebAuthenticationSession, a share sheet or a
//! Perry alert) can crash on iOS 26, and replacing the root can leave the window
//! detached once the sheet dismisses. `state_set` defers forEach rebuilds
//! while a modal is up; the pump calls [`check`], which replays them and shows
//! the window again.

use objc2::msg_send;
use objc2::runtime::{AnyClass, AnyObject};

use crate::uikit::window::system_modal_presented;

thread_local! {
    static HEALTH_TICK: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
    static WAS_MODAL_PRESENTED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Issue #5203 — pump-driven recovery, throttled off the 8 ms cadence. When no
/// modal is on screen, replays root rebuilds deferred while one was up and
/// re-asserts the window if a dismissed modal left it detached. No-op in the
/// normal case (no modal, window key & visible).
pub(super) fn check() {
    // ~every 6th pump tick (~48 ms at 120 Hz): keep the scene-graph walk off
    // the hot path. Recovery within ~48 ms of a modal dismissing is
    // imperceptible.
    let due = HEALTH_TICK.with(|c| {
        let n = c.get().wrapping_add(1);
        c.set(n);
        n % 6 == 0
    });
    if !due {
        return;
    }

    let now = system_modal_presented();
    let was = WAS_MODAL_PRESENTED.with(|c| c.replace(now));
    if now {
        // A modal is up: leave deferred rebuilds queued and don't touch the
        // window — it belongs to the presentation for now.
        return;
    }

    // No modal on screen. Recover only when there is evidence of modal-related
    // work: a modal we observed going away (`was`), or a rebuild deferred while
    // one was up. The defer-and-dismiss race can slip a modal entirely between
    // throttled samples (state_set checks live, every tick), so a queued
    // deferral is the more reliable "a modal was just up" signal than `was`
    // alone. Without such evidence, leave the window alone — don't resurrect an
    // unrelated hidden window and break the no-modal behavior contract.
    if !was && !perry_ui::reactive::has_deferred_rebuilds() {
        return;
    }
    crate::state::ready();
    perry_ui::reactive::replay_deferred_rebuilds();
    // A dismissed modal can leave the window visible but no longer key (the
    // ASWebAuthenticationSession "white/frozen" case), not just hidden — so
    // recover both here, unconditionally, now that we know a modal was up.
    reassert_root_window();
    perry_ui::toast::resume();
}

/// Issue #5203 — re-make the app's window key & visible if a dismissed modal
/// left it detached (hidden, or visible-but-no-longer-key). Only called from
/// the recovery path (a modal was just up), and only while the app is
/// foreground-active so we don't fight background/inactive transitions.
///
/// Iterating every `APPS` entry is exact rather than approximate here: Perry's
/// generated Info.plist sets `UIApplicationSupportsMultipleScenes=false`
/// (`bundle_ios.rs`), so there is a single scene/window and this loop touches
/// exactly the window whose modal just dismissed.
fn reassert_root_window() {
    unsafe {
        let app_cls = match AnyClass::get(c"UIApplication") {
            Some(c) => c,
            None => return,
        };
        let app: *mut AnyObject = msg_send![app_cls, sharedApplication];
        if app.is_null() {
            return;
        }
        // UIApplicationStateActive == 0.
        let state: i64 = msg_send![app, applicationState];
        if state != 0 {
            return;
        }
        if let Some(win) = super::window() {
            let hidden: bool = msg_send![&*win, isHidden];
            let is_key: bool = msg_send![&*win, isKeyWindow];
            if hidden || !is_key {
                win.makeKeyAndVisible();
            }
        }
    }
}
