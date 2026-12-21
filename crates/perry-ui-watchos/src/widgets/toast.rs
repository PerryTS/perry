//! The SwiftUI host shows the first toast of this queue and dismisses it. It polls the sequence
//! counter to see a change. The program can show a toast from any thread.

use perry_ui::toast;
use std::collections::VecDeque;
use std::ffi::CString;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

struct ToastEntry {
    text: CString,
    duration_ms: u32,
}

static TOAST_QUEUE: Mutex<VecDeque<ToastEntry>> = Mutex::new(VecDeque::new());
/// Bumped when another toast is the first, so SwiftUI re-renders.
static TOAST_SEQ: AtomicU64 = AtomicU64::new(0);

pub fn show(message: String) {
    let Ok(text) = CString::new(message) else {
        return;
    };
    let Ok(mut toasts) = TOAST_QUEUE.lock() else {
        return;
    };
    toasts.push_back(ToastEntry {
        text,
        duration_ms: toast::DURATION.as_millis() as u32,
    });
    // SwiftUI starts the time of the toast it shows again on every change.
    if toasts.len() == 1 {
        TOAST_SEQ.fetch_add(1, Ordering::SeqCst);
    }
}

/// Returns the active toast text as a stable pointer, or null if none.
/// The pointer is valid until the next `perry_watchos_toast_dismiss`
/// or process exit; the Swift caller must copy if it needs to outlive
/// either.
#[unsafe(no_mangle)]
pub extern "C" fn perry_watchos_toast_active_text() -> *const std::ffi::c_char {
    if let Ok(q) = TOAST_QUEUE.lock() {
        if let Some(front) = q.front() {
            return front.text.as_ptr();
        }
    }
    std::ptr::null()
}

/// Duration in ms of the front toast (0 if none).
#[unsafe(no_mangle)]
pub extern "C" fn perry_watchos_toast_active_duration_ms() -> u32 {
    if let Ok(q) = TOAST_QUEUE.lock() {
        if let Some(front) = q.front() {
            return front.duration_ms;
        }
    }
    0
}

/// Sequence counter that bumps on every state change. Swift uses this
/// (alongside the active text pointer) to drive re-renders.
#[unsafe(no_mangle)]
pub extern "C" fn perry_watchos_toast_seq() -> u64 {
    TOAST_SEQ.load(Ordering::SeqCst)
}

/// Pop the front toast (called by SwiftUI when the display interval
/// elapses).
#[unsafe(no_mangle)]
pub extern "C" fn perry_watchos_toast_dismiss() {
    if let Ok(mut q) = TOAST_QUEUE.lock() {
        q.pop_front();
    }
    TOAST_SEQ.fetch_add(1, Ordering::SeqCst);
}
