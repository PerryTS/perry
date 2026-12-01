//! App lifecycle — window creation, message pump, keyboard shortcuts (Win32)

use std::cell::RefCell;
use std::collections::HashMap;
#[cfg(target_os = "windows")]
use std::ffi::c_void;
#[cfg(target_os = "windows")]
use std::sync::atomic::{AtomicBool, Ordering};
#[cfg(target_os = "windows")]
use std::sync::Arc;

#[cfg(target_os = "windows")]
use windows::Win32::Foundation::*;
#[cfg(target_os = "windows")]
use windows::Win32::Graphics::Gdi::*;
#[cfg(target_os = "windows")]
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
#[cfg(target_os = "windows")]
use windows::Win32::UI::Controls::InitCommonControlsEx;
#[cfg(target_os = "windows")]
use windows::Win32::UI::Controls::ICC_BAR_CLASSES;
#[cfg(target_os = "windows")]
use windows::Win32::UI::Controls::ICC_STANDARD_CLASSES;
#[cfg(target_os = "windows")]
use windows::Win32::UI::Controls::INITCOMMONCONTROLSEX;
#[cfg(target_os = "windows")]
use windows::Win32::UI::WindowsAndMessaging::*;
// NOTE: SetProcessDpiAwarenessContext + GetDpiForSystem are deliberately NOT
// imported from `windows::Win32::UI::HiDpi` here. Hard-importing them produces
// link-time IAT entries that the OS resolves before main() runs. On Win7 those
// exports don't exist → the loader fails the process with "entry point not
// found in user32.dll" before any Rust code runs. For #303 we need the binary
// to start on Win7, so the Win10 DPI APIs are resolved lazily via
// LoadLibraryW + GetProcAddress in `crate::dpi_compat`. See
// `docs/src/platforms/windows-7.md`.

unsafe extern "C" {
    fn js_closure_call0(closure: *const u8, this: perry_ffi::JsThis) -> f64;
    fn js_nanbox_get_pointer(value: f64) -> i64;
    fn js_callback_timer_tick() -> i32;
    fn js_interval_timer_tick() -> i32;
    fn js_frame_pump_default() -> i32;
    fn js_notify_main_thread();
    fn js_wait_for_event();
    // perry-runtime's embedder GC stepper: spends up to `budget_us`
    // advancing an ACTIVE budgeted collection in bounded work units; a
    // cheap status probe when no cycle is active (out=null is allowed).
    fn js_gc_step_us(budget_us: u64, out: *mut u8) -> u32;
}

/// Timer ID fired when `PERRY_UI_TEST_MODE=1` — writes a screenshot (if configured)
/// and exits cleanly so doc-example programs can be verified in CI without a human.
const TEST_EXIT_TIMER_ID: usize = 9997;

/// Cross-thread runtime work and display-link ticks are posted to the UI
/// queue, then executed after wndproc unwinds. `WM_APP` avoids collisions with
/// control-private `WM_USER` messages.
#[cfg(target_os = "windows")]
const WM_PERRY_RUNTIME_WAKE: u32 = WM_APP + 1;
#[cfg(target_os = "windows")]
const WM_PERRY_FRAME: u32 = WM_APP + 2;

/// Keep media polling and incremental GC alive even when an application has
/// no JS timers. Runtime deadlines can select a shorter wait, and producer
/// notifications interrupt it immediately through `WM_PERRY_RUNTIME_WAKE`.
const MAINTENANCE_HEARTBEAT_MS: u32 = 50;

/// Bound the display-link thread even when DwmFlush reports success without
/// waiting for a composition boundary (for example in a remote session).
const FRAME_INTERVAL_MS: u64 = 16;

/// Cross-thread producers can notify once per promise resolution. Collapse a
/// burst to one queue message; the UI thread clears this before draining work,
/// so a notification racing the drain posts the next turn instead of getting
/// lost or flooding the Win32 queue.
#[cfg(target_os = "windows")]
static RUNTIME_WAKE_PENDING: AtomicBool = AtomicBool::new(false);

/// Global DPI scale factor (1.0 at 96 DPI, 1.5 at 144 DPI, 2.0 at 192 DPI).
static DPI_SCALE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Process DPI awareness must be selected before the first HWND is created.
/// Widget constructors run while `App({ body: ... })` arguments are evaluated,
/// so the hidden parking HWND can predate `app_create` (#5884).
#[cfg(target_os = "windows")]
static DPI_INIT: std::sync::Once = std::sync::Once::new();

/// Get the system DPI for the primary monitor.
///
/// Routes through `crate::dpi_compat::get_system_dpi_compat`, which uses
/// `GetDpiForSystem` (Win10 1607+) when available and falls back to
/// `GetDC + GetDeviceCaps` (Win2000+) on older systems including Win7. See
/// `dpi_compat.rs` for why this can't be a hard import (issue #303).
#[cfg(target_os = "windows")]
fn get_system_dpi() -> u32 {
    crate::dpi_compat::get_system_dpi_compat()
}

/// Store the DPI scale factor for use by font/widget sizing.
fn set_dpi_scale(scale: f64) {
    DPI_SCALE.store(scale.to_bits(), std::sync::atomic::Ordering::Relaxed);
}

fn dpi_scale_from_dpi(dpi: u32) -> f64 {
    dpi.max(96) as f64 / 96.0
}

/// Get the DPI scale factor, initializing process awareness on first use.
pub fn get_dpi_scale() -> f64 {
    #[cfg(target_os = "windows")]
    ensure_dpi_initialized();

    let bits = DPI_SCALE.load(std::sync::atomic::Ordering::Relaxed);
    if bits == 0 {
        1.0
    } else {
        f64::from_bits(bits)
    }
}

/// Convert a logical 96-DPI dimension to physical pixels using the active
/// process/monitor scale.
pub(crate) fn scale_logical_px(px: f64) -> i32 {
    scale_logical_px_by(px, get_dpi_scale())
}

fn scale_logical_px_by(px: f64, scale: f64) -> i32 {
    (px * scale.max(1.0)).round() as i32
}

/// Select process DPI awareness and cache the initial scale before any window
/// (including the hidden widget parking window) is created.
#[cfg(target_os = "windows")]
pub(crate) fn ensure_dpi_initialized() {
    DPI_INIT.call_once(|| {
        crate::dpi_compat::set_process_dpi_awareness_compat();
        set_dpi_scale(dpi_scale_from_dpi(get_system_dpi()));
    });
}

/// Extract a &str from a *const StringHeader pointer.
use perry_ffi::copy_string_from_raw as str_from_header;

/// Convert Perry's closest timer deadline into the bounded wait used by the
/// Win32 pump. Fractional milliseconds round up so an early wake never fires a
/// timer before its deadline; a negative/non-finite value means maintenance is
/// the only clock still running.
fn runtime_wait_timeout_ms(next_wake_ms: f64) -> u32 {
    if !next_wake_ms.is_finite() || next_wake_ms < 0.0 {
        return MAINTENANCE_HEARTBEAT_MS;
    }
    next_wake_ms
        .ceil()
        .clamp(0.0, MAINTENANCE_HEARTBEAT_MS as f64) as u32
}

fn maintenance_service_due(elapsed: std::time::Duration) -> bool {
    elapsed >= std::time::Duration::from_millis(MAINTENANCE_HEARTBEAT_MS as u64)
}

fn frame_loop_sleep_duration(
    vsync_succeeded: bool,
    elapsed: std::time::Duration,
) -> Option<std::time::Duration> {
    let interval = std::time::Duration::from_millis(FRAME_INTERVAL_MS);
    if !vsync_succeeded {
        // Preserve the bounded fallback used when desktop composition is not
        // available. DwmFlush failures normally return immediately.
        return Some(interval);
    }
    (elapsed < interval).then(|| interval - elapsed)
}

#[cfg(target_os = "windows")]
unsafe extern "C" fn post_runtime_wake(ctx: *mut c_void) {
    if ctx.is_null() || RUNTIME_WAKE_PENDING.swap(true, Ordering::AcqRel) {
        return;
    }
    // The context is the HWND value, not a pointer to host-owned memory, so it
    // remains safe to copy from any producer thread. If shutdown won the race,
    // PostMessageW simply fails against the destroyed window.
    if PostMessageW(Some(HWND(ctx)), WM_PERRY_RUNTIME_WAKE, WPARAM(0), LPARAM(0)).is_err() {
        RUNTIME_WAKE_PENDING.store(false, Ordering::Release);
    }
}

#[cfg(target_os = "windows")]
struct FrameDriver {
    stop: Arc<AtomicBool>,
    message_pending: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

#[cfg(target_os = "windows")]
impl FrameDriver {
    fn start(hwnd: HWND) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let message_pending = Arc::new(AtomicBool::new(false));
        let thread_stop = Arc::clone(&stop);
        let thread_pending = Arc::clone(&message_pending);
        // HWND's windows-rs wrapper is not Send; the integer handle is. The
        // driver only posts messages and never dereferences window state.
        let hwnd_value = hwnd.0 as isize;
        let thread = std::thread::Builder::new()
            .name("perry-dwm-frame".into())
            .spawn(move || {
                while !thread_stop.load(Ordering::Acquire) {
                    let iteration_started = std::time::Instant::now();
                    let vsync_succeeded = crate::dwm::wait_for_vsync();
                    if let Some(delay) =
                        frame_loop_sleep_duration(vsync_succeeded, iteration_started.elapsed())
                    {
                        std::thread::sleep(delay);
                    }
                    if thread_stop.load(Ordering::Acquire)
                        || perry_runtime::frame::js_frame_has_pending() == 0
                        || thread_pending.swap(true, Ordering::AcqRel)
                    {
                        continue;
                    }
                    let posted = unsafe {
                        PostMessageW(
                            Some(HWND(hwnd_value as *mut c_void)),
                            WM_PERRY_FRAME,
                            WPARAM(0),
                            LPARAM(0),
                        )
                    };
                    if posted.is_err() {
                        thread_pending.store(false, Ordering::Release);
                    }
                }
            })
            .ok();
        Self {
            stop,
            message_pending,
            thread,
        }
    }

    fn message_consumed(&self) {
        self.message_pending.store(false, Ordering::Release);
    }

    fn is_running(&self) -> bool {
        self.thread.is_some()
    }
}

#[cfg(target_os = "windows")]
impl Drop for FrameDriver {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

#[cfg(target_os = "windows")]
fn service_runtime_deadlines() {
    unsafe {
        js_callback_timer_tick();
        js_interval_timer_tick();
    }
    // Turn the network loop once, without blocking. fetch/socket I/O only
    // progresses when a loop turn collects its completions: the CLI event loop
    // turns it inside js_wait_for_event, this pump never did, so every
    // `await fetch()` in a perry/ui app hung (the request was never written).
    // With a notify pending, js_wait_for_event takes its fast path, which
    // drives the loop briefly and returns. The 50 ms maintenance heartbeat
    // bounds the latency while I/O is in flight.
    unsafe {
        js_notify_main_thread();
        js_wait_for_event();
    }
    perry_runtime::event_pump::perry_poll();
    // Turn this thread's turnloop: fetch / node:http progress only on a turn.
    perry_runtime::event_pump::js_loop_turn_nonblocking();
    // Preserve the previous 2 ms incremental-GC maintenance budget, but run it
    // at a deadline/wake boundary instead of after a fixed UI timer message.
    unsafe {
        js_gc_step_us(2_000, std::ptr::null_mut());
    }
}

#[cfg(target_os = "windows")]
fn service_runtime_deadlines_and_reset(last_service: &mut std::time::Instant) {
    service_runtime_deadlines();
    *last_service = std::time::Instant::now();
}

#[cfg(target_os = "windows")]
fn service_frame() {
    unsafe {
        js_frame_pump_default();
    }
    // An onFrame callback can resolve promises; drain them in the same turn.
    perry_runtime::event_pump::perry_poll();
}

#[cfg(target_os = "windows")]
unsafe fn dispatch_ui_message(msg: &MSG) {
    // WM_HOTKEY is posted to the thread message queue, not to a window.
    if msg.message == WM_HOTKEY {
        let hotkey_id = msg.wParam.0 as i32;
        GLOBAL_HOTKEY_CALLBACKS.with(|cbs| {
            if let Some(cb_ptr) = cbs.borrow().get(&hotkey_id) {
                unsafe {
                    js_closure_call0(*cb_ptr, perry_ffi::JsThis::UNDEFINED);
                }
            }
        });
        return;
    }
    if crate::widgets::map_view::pre_translate_message(msg) {
        return;
    }
    if (msg.message == WM_KEYDOWN || msg.message == WM_SYSKEYDOWN)
        && try_handle_shortcut(msg.wParam.0 as u16)
    {
        return;
    }
    // Issue #1864: continuous onKeyDown/onKeyUp dispatch. Runs after the
    // shortcut check so a menu hotkey still wins.
    if msg.message == WM_KEYDOWN || msg.message == WM_SYSKEYDOWN {
        crate::keyboard::dispatch_message(msg.wParam.0 as u16, msg.lParam.0 as isize, true);
    } else if msg.message == WM_KEYUP || msg.message == WM_SYSKEYUP {
        crate::keyboard::dispatch_message(msg.wParam.0 as u16, msg.lParam.0 as isize, false);
    }
    // Dialog-style keyboard navigation. IsDialogMessageW performs its own
    // translate+dispatch when it handles the message.
    if (WM_KEYFIRST..=WM_KEYLAST).contains(&msg.message) && wants_dialog_navigation(msg.hwnd) {
        let root = GetAncestor(msg.hwnd, GA_ROOT);
        if !root.0.is_null() && IsDialogMessageW(root, msg).as_bool() {
            return;
        }
    }
    let _ = TranslateMessage(msg);
    DispatchMessageW(msg);
}

pub(crate) struct AppEntry {
    #[cfg(target_os = "windows")]
    pub(crate) hwnd: HWND,
    #[cfg(not(target_os = "windows"))]
    pub(crate) hwnd: isize,
    root_widget: Option<i64>,
    min_size: Option<(f64, f64)>,
    max_size: Option<(f64, f64)>,
    /// Issue #1280 — initial window state requested by App({ windowState }).
    /// Applied at app_run time; None / "normal" => SW_SHOW.
    window_state: Option<WindowState>,
    frame_autosave_name: Option<String>,
    /// Activation policy ("regular" | "accessory" | "background"). For
    /// accessory/background apps the launch window is suppressed (the tray
    /// owns presentation), mirroring the macOS/GTK4 backends.
    activation_policy: Option<String>,
}

/// Issue #1280 — initial window state for the main app window.
#[derive(Copy, Clone)]
pub(crate) enum WindowState {
    Maximized,
    Fullscreen,
}

struct PendingShortcut {
    key: String,
    modifiers: f64,
    callback: f64,
}

struct ShortcutEntry {
    vk: u16,
    ctrl: bool,
    shift: bool,
    alt: bool,
    callback_ptr: *const u8,
}

struct TimerEntry {
    interval_ms: u32,
    callback_ptr: *const u8,
}

thread_local! {
    pub(crate) static APPS: RefCell<Vec<AppEntry>> = RefCell::new(Vec::new());
    /// Activation policy set (via `appSetActivationPolicy`) before `App()`
    /// builds the AppEntry. Handle-agnostic, mirroring the macOS backend, so
    /// the synthetic 0 app-handle from the 1-arg TS form still works.
    static PENDING_ACTIVATION_POLICY: RefCell<Option<String>> = const { RefCell::new(None) };
    static PENDING_SHORTCUTS: RefCell<Vec<PendingShortcut>> = RefCell::new(Vec::new());
    static SHORTCUTS: RefCell<Vec<ShortcutEntry>> = RefCell::new(Vec::new());
    static TIMERS: RefCell<Vec<TimerEntry>> = RefCell::new(Vec::new());
    static ON_ACTIVATE_CALLBACK: RefCell<Option<*const u8>> = RefCell::new(None);
    static ON_TERMINATE_CALLBACK: RefCell<Option<*const u8>> = RefCell::new(None);
    static GLOBAL_HOTKEY_CALLBACKS: RefCell<HashMap<i32, *const u8>> = RefCell::new(HashMap::new());
    static NEXT_HOTKEY_ID: std::cell::Cell<i32> = std::cell::Cell::new(1);
}

/// Should `msg`'s target get dialog-style keyboard navigation
/// (IsDialogMessageW: Tab / Shift-Tab / arrow-key focus movement)?
///
/// True when the message targets one of OUR widget HWNDs — walking up to
/// 4 ancestors so the inner EDIT of a composite control (COMBOBOX, etc.)
/// still qualifies — and that widget is not a WebView: WebView2's
/// Chromium children own their keyboard handling, and routing their keys
/// through the dialog manager would steal Tab from web content. Foreign
/// windows (owned dialogs, IME windows, thread messages with hwnd=0)
/// never qualify.
#[cfg(target_os = "windows")]
fn wants_dialog_navigation(hwnd: HWND) -> bool {
    let mut probe = hwnd;
    for _ in 0..4 {
        if probe.0.is_null() {
            return false;
        }
        // Our top-level windows qualify directly — before any control has
        // focus, keyboard messages target the window itself, and the first
        // Tab must still bootstrap focus into the first WS_TABSTOP child.
        let probe_val = probe.0 as isize;
        let is_app_window =
            APPS.with(|apps| apps.borrow().iter().any(|a| a.hwnd.0 as isize == probe_val));
        if is_app_window || crate::window::is_perry_window_hwnd(probe_val) {
            return true;
        }
        let handle = crate::widgets::find_handle_by_hwnd(probe);
        if handle != 0 {
            // WebViews register as WidgetKind::Image (host HWND reuse), so
            // ask the webview module directly.
            return !crate::widgets::webview::is_webview(handle);
        }
        probe = unsafe { GetParent(probe).unwrap_or_default() };
    }
    false
}

/// Get the HWND of the first (main) app window.
#[cfg(target_os = "windows")]
pub fn get_main_hwnd() -> Option<HWND> {
    APPS.with(|apps| {
        let apps = apps.borrow();
        apps.first().map(|a| a.hwnd)
    })
}

#[cfg(not(target_os = "windows"))]
pub fn get_main_hwnd() -> Option<isize> {
    None
}

#[cfg(target_os = "windows")]
fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Create an app window. Returns app handle (1-based).
pub fn app_create(title_ptr: *const u8, width: f64, height: f64) -> i64 {
    crate::gc::ensure_gc_scanner_registered();
    let title = unsafe { str_from_header(title_ptr) };
    let w = if width > 0.0 { width } else { 800.0 };
    let h = if height > 0.0 { height } else { 600.0 };

    #[cfg(target_os = "windows")]
    {
        unsafe {
            ensure_dpi_initialized();
            let w = scale_logical_px(w);
            let h = scale_logical_px(h);

            // Initialize common controls
            let icc = INITCOMMONCONTROLSEX {
                dwSize: std::mem::size_of::<INITCOMMONCONTROLSEX>() as u32,
                dwICC: ICC_STANDARD_CLASSES | ICC_BAR_CLASSES,
            };
            let _ = InitCommonControlsEx(&icc);

            let hinstance = GetModuleHandleW(None).unwrap();

            // Register window class
            let class_name = to_wide("PerryMainWindow");
            let wc = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                style: CS_HREDRAW | CS_VREDRAW,
                lpfnWndProc: Some(wnd_proc),
                hInstance: HINSTANCE::from(hinstance),
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                // Default window-color class brush (matches the secondary-window
                // class in window.rs). A null brush erases nothing, so any client
                // area not covered by a child renders black after a resize (#1542).
                // The WM_ERASEBKGND handler still returns early for explicit
                // .background() colors/gradients, so this only affects the
                // no-background case.
                hbrBackground: HBRUSH((COLOR_WINDOW.0 + 1) as *mut _),
                lpszClassName: windows::core::PCWSTR(class_name.as_ptr()),
                ..Default::default()
            };
            RegisterClassExW(&wc);

            let title_wide = to_wide(&title);
            let hwnd = CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                windows::core::PCWSTR(class_name.as_ptr()),
                windows::core::PCWSTR(title_wide.as_ptr()),
                WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                w,
                h,
                None,
                None,
                Some(HINSTANCE::from(hinstance)),
                None,
            )
            .unwrap();

            // Attach any pending menu bar now that the window exists
            crate::menu::attach_pending_menubar(hwnd);

            // Apply modern Win11 chrome by default (rounded corners +
            // theme-aware title bar) before the window is shown — issue #4681.
            // No-op / ignored on Windows 10 and earlier.
            crate::dwm::apply_default_window_chrome(hwnd);

            APPS.with(|apps| {
                let mut apps = apps.borrow_mut();
                apps.push(AppEntry {
                    hwnd,
                    root_widget: None,
                    min_size: None,
                    max_size: None,
                    window_state: None,
                    frame_autosave_name: None,
                    activation_policy: PENDING_ACTIVATION_POLICY.with(|p| p.borrow().clone()),
                });
                apps.len() as i64
            })
        }
    }

    #[cfg(not(target_os = "windows"))]
    {
        let _ = (title, w, h);
        APPS.with(|apps| {
            let mut apps = apps.borrow_mut();
            apps.push(AppEntry {
                hwnd: 0,
                root_widget: None,
                min_size: None,
                max_size: None,
                window_state: None,
                frame_autosave_name: None,
                activation_policy: PENDING_ACTIVATION_POLICY.with(|p| p.borrow().clone()),
            });
            apps.len() as i64
        })
    }
}

pub(crate) fn scan_windows_app_gc_roots(visitor: &mut perry_ffi::GcRootVisitor<'_>) {
    PENDING_SHORTCUTS.with(|shortcuts| {
        for shortcut in shortcuts.borrow_mut().iter_mut() {
            visitor.visit_nanbox_f64_slot(&mut shortcut.callback);
        }
    });
    SHORTCUTS.with(|shortcuts| {
        for shortcut in shortcuts.borrow_mut().iter_mut() {
            visitor.visit_raw_const_ptr_slot(&mut shortcut.callback_ptr);
        }
    });
    TIMERS.with(|timers| {
        for timer in timers.borrow_mut().iter_mut() {
            visitor.visit_raw_const_ptr_slot(&mut timer.callback_ptr);
        }
    });
    for slot in [&ON_ACTIVATE_CALLBACK, &ON_TERMINATE_CALLBACK] {
        slot.with(|slot| {
            if let Some(callback) = slot.borrow_mut().as_mut() {
                visitor.visit_raw_const_ptr_slot(callback);
            }
        });
    }
    GLOBAL_HOTKEY_CALLBACKS.with(|callbacks| {
        for callback in callbacks.borrow_mut().values_mut() {
            visitor.visit_raw_const_ptr_slot(callback);
        }
    });
}

/// Set the root widget of an app.
pub fn app_set_body(app_handle: i64, root_handle: i64) {
    #[cfg(target_os = "windows")]
    let hwnd = APPS.with(|apps| {
        let mut apps = apps.borrow_mut();
        let idx = (app_handle - 1) as usize;
        let app = apps.get_mut(idx)?;
        app.root_widget = Some(root_handle);
        Some(app.hwnd)
    });

    #[cfg(not(target_os = "windows"))]
    APPS.with(|apps| {
        let mut apps = apps.borrow_mut();
        let idx = (app_handle - 1) as usize;
        if idx < apps.len() {
            apps[idx].root_widget = Some(root_handle);
        }
    });

    #[cfg(target_os = "windows")]
    if let Some(hwnd) = hwnd {
        // Win32 APIs below can synchronously dispatch window messages. Keep
        // the APPS RefCell borrow above scoped to the state update so a
        // re-entrant WM_SIZE/WM_ERASEBKGND can call get_root_widget safely.
        if let Some(child_hwnd) = crate::widgets::get_hwnd(root_handle) {
            unsafe {
                let _ = SetParent(child_hwnd, Some(hwnd));
                let style = GetWindowLongW(child_hwnd, GWL_STYLE) as u32;
                SetWindowLongW(child_hwnd, GWL_STYLE, (style | WS_CHILD.0) as i32);
                // Trigger initial layout
                let mut rect = RECT::default();
                let _ = GetClientRect(hwnd, &mut rect);
                let _ = MoveWindow(child_hwnd, 0, 0, rect.right, rect.bottom, true);
                crate::layout::layout_widget(root_handle, rect.right, rect.bottom);
            }
        }
    }
}

/// Run the app event loop (blocks until window closes).
pub fn app_run(app_handle: i64) {
    // Phase 2 v3.3: register cross-platform showToast / setText handlers so
    // `perry_arkts_show_toast` and `perry_arkts_set_text` (defined in
    // perry-runtime/src/ui_text_registry.rs) forward to our Win32
    // borderless-popup toast presenter and SetWindowTextW text updater.
    register_cross_platform_text_handlers();

    // Install pending keyboard shortcuts
    PENDING_SHORTCUTS.with(|pending| {
        let shortcuts: Vec<PendingShortcut> = pending.borrow_mut().drain(..).collect();
        for s in shortcuts {
            install_shortcut(&s.key, s.modifiers, s.callback);
        }
    });

    #[cfg(target_os = "windows")]
    {
        // Native placement/show calls synchronously dispatch messages. Release
        // the app table borrow first so callbacks can read or mutate app state.
        let config = APPS.with(|apps| {
            let apps = apps.borrow();
            let entry = apps.get(app_handle.saturating_sub(1) as usize)?;
            Some((
                entry.hwnd,
                entry.window_state,
                entry.activation_policy.clone(),
                entry.frame_autosave_name.clone(),
            ))
        });
        if let Some((hwnd, mut state, activation_policy, frame_autosave_name)) = config {
            if let Some(store) = frame_autosave_name
                .as_deref()
                .and_then(crate::frame_persistence::FrameStore::new)
            {
                use crate::frame_persistence::WindowState as SavedState;
                let fallback = match state {
                    Some(WindowState::Maximized) => SavedState::Maximized,
                    Some(WindowState::Fullscreen) => SavedState::Fullscreen,
                    None => SavedState::Normal,
                };
                state = match crate::frame_persistence::install(hwnd, store, fallback) {
                    SavedState::Maximized => Some(WindowState::Maximized),
                    SavedState::Fullscreen => Some(WindowState::Fullscreen),
                    SavedState::Normal => None,
                };
            }
            // Accessory/background apps stay window-less at launch (the
            // tray owns presentation); open windows on demand instead.
            // Mirrors the macOS/GTK4 backends.
            let suppress_window = matches!(
                activation_policy.as_deref(),
                Some("accessory") | Some("background")
            );
            // Pre-App() `appSetActivationPolicy` couldn't apply the
            // taskbar style (the hwnd didn't exist yet); do it here.
            if suppress_window {
                unsafe {
                    let ex_style = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
                    let new_style = (ex_style & !WS_EX_APPWINDOW.0) | WS_EX_TOOLWINDOW.0;
                    SetWindowLongW(hwnd, GWL_EXSTYLE, new_style as i32);
                }
            }
            if !suppress_window {
                unsafe {
                    // Issue #1280 — apply requested initial window state.
                    // Fullscreen on Win32 = drop WS_OVERLAPPEDWINDOW frame and
                    // resize to the monitor's full rect (not just the work
                    // area, which excludes the taskbar). Maximized = standard
                    // SW_SHOWMAXIMIZED which respects the taskbar.
                    match state {
                        Some(WindowState::Fullscreen) => {
                            let style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
                            let new_style = style & !WS_OVERLAPPEDWINDOW.0;
                            SetWindowLongW(hwnd, GWL_STYLE, new_style as i32);
                            let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
                            let mut mi = MONITORINFO {
                                cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                                ..Default::default()
                            };
                            if GetMonitorInfoW(monitor, &mut mi).as_bool() {
                                let r = mi.rcMonitor;
                                let _ = SetWindowPos(
                                    hwnd,
                                    Some(HWND_TOP),
                                    r.left,
                                    r.top,
                                    r.right - r.left,
                                    r.bottom - r.top,
                                    SWP_NOOWNERZORDER | SWP_FRAMECHANGED,
                                );
                            }
                            let _ = ShowWindow(hwnd, SW_SHOW);
                        }
                        Some(WindowState::Maximized) => {
                            let _ = ShowWindow(hwnd, SW_SHOWMAXIMIZED);
                        }
                        None => {
                            let _ = ShowWindow(hwnd, SW_SHOW);
                        }
                    }
                    let _ = UpdateWindow(hwnd);
                }
            }
        }

        // PERRY_UI_TEST_MODE: schedule a one-shot exit timer so CI can verify
        // that the app launched without a human keeping it open.
        if perry_ui::test_mode::is_test_mode() {
            APPS.with(|apps| {
                let apps = apps.borrow();
                let idx = (app_handle - 1) as usize;
                if idx < apps.len() {
                    unsafe {
                        let _ = SetTimer(
                            Some(apps[idx].hwnd),
                            TEST_EXIT_TIMER_ID,
                            perry_ui::test_mode::exit_delay_ms(),
                            None,
                        );
                    }
                }
            });
        }

        // Register UI function pointers for geisterhand dispatch
        #[cfg(feature = "geisterhand")]
        {
            unsafe extern "C" {
                fn perry_geisterhand_register_state_set(f: extern "C" fn(i64, f64));
                fn perry_geisterhand_register_screenshot_capture(
                    f: extern "C" fn(*mut usize) -> *mut u8,
                );
                fn perry_geisterhand_register_textfield_set_string(f: extern "C" fn(i64, i64));
                fn perry_geisterhand_register_scroll_set(f: extern "C" fn(i64, f64, f64));
                fn perry_geisterhand_register_read_value(
                    f: extern "C" fn(i64, *mut usize) -> *mut u8,
                );
                fn perry_geisterhand_register_query_tree(f: extern "C" fn(*mut usize) -> *mut u8);
                fn perry_geisterhand_register_apply_style(
                    f: extern "C" fn(i64, u32, f64, f64, f64, f64),
                );
            }
            unsafe {
                perry_geisterhand_register_state_set(
                    crate::ffi::widget_tree_state::perry_ui_state_set,
                );
                perry_geisterhand_register_screenshot_capture(
                    crate::screenshot::perry_ui_screenshot_capture,
                );
                perry_geisterhand_register_textfield_set_string(
                    crate::ffi::textfield_scroll::perry_ui_textfield_set_string,
                );
                // Assertion-side hooks (query/read/scroll) — macOS has had
                // these since the geisterhand harness landed; without them
                // Windows UI state was write-only from a test's viewpoint.
                perry_geisterhand_register_scroll_set(
                    crate::widgets::scrollview::perry_ui_scroll_set_offset,
                );
                perry_geisterhand_register_read_value(crate::widgets::perry_ui_read_widget_value);
                perry_geisterhand_register_query_tree(crate::widgets::perry_ui_query_widget_tree);
                perry_geisterhand_register_apply_style(crate::geisterhand_style::apply_style);
            }
        }

        let main_hwnd = APPS.with(|apps| {
            let apps = apps.borrow();
            apps.get((app_handle - 1) as usize).map(|app| app.hwnd)
        });
        if let Some(main_hwnd) = main_hwnd {
            let frame_driver = FrameDriver::start(main_hwnd);
            RUNTIME_WAKE_PENDING.store(false, Ordering::Release);
            unsafe {
                perry_runtime::event_pump::perry_set_wake_callback(
                    Some(post_runtime_wake),
                    main_hwnd.0,
                );
            }

            // Deadline-aware message loop (#6617). The old blocking
            // GetMessageW + 50 ms WM_TIMER made every timer and async wake wait
            // for the heartbeat and drove onFrame at 20 fps. Perry's nearest
            // JS deadline now bounds MsgWaitForMultipleObjectsEx, producer
            // notifications post an immediate wake, and DwmFlush posts a
            // separate coalesced frame message.
            unsafe {
                let mut last_service = std::time::Instant::now();
                'message_loop: loop {
                    let timeout =
                        runtime_wait_timeout_ms(perry_runtime::event_pump::perry_next_wake_ms());
                    let wait = MsgWaitForMultipleObjectsEx(
                        None,
                        timeout,
                        QS_ALLINPUT,
                        MWMO_INPUTAVAILABLE,
                    );
                    if wait == WAIT_FAILED {
                        break;
                    }
                    if wait == WAIT_TIMEOUT || maintenance_service_due(last_service.elapsed()) {
                        service_runtime_deadlines_and_reset(&mut last_service);
                        // Thread creation can fail under extreme resource
                        // pressure. Retain the old maintenance-clock behavior
                        // as a degraded fallback instead of starving onFrame.
                        if !frame_driver.is_running()
                            && perry_runtime::frame::js_frame_has_pending() != 0
                        {
                            service_frame();
                        }
                    }

                    let mut msg = MSG::default();
                    while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                        if msg.message == WM_QUIT {
                            break 'message_loop;
                        }
                        if msg.message == WM_PERRY_RUNTIME_WAKE {
                            RUNTIME_WAKE_PENDING.store(false, Ordering::Release);
                            service_runtime_deadlines_and_reset(&mut last_service);
                            continue;
                        }
                        if msg.message == WM_PERRY_FRAME {
                            frame_driver.message_consumed();
                            service_frame();
                            if maintenance_service_due(last_service.elapsed()) {
                                service_runtime_deadlines_and_reset(&mut last_service);
                            }
                            continue;
                        }
                        dispatch_ui_message(&msg);
                        // UI callbacks can resolve promises without going
                        // through a timer; make those microtasks observable in
                        // the same message turn.
                        perry_runtime::event_pump::perry_poll();
                        // PeekMessageW may never observe an empty queue during
                        // drags, resizes, or key repeat. Check inside the drain
                        // as well as after the wait so timers and GC retain a
                        // maintenance floor under continuous input.
                        if maintenance_service_due(last_service.elapsed()) {
                            service_runtime_deadlines_and_reset(&mut last_service);
                        }
                    }

                    // perry/media (#351) — UI-thread state poll for active
                    // MediaPlayer instances. Internally throttled to ~10 Hz.
                    crate::media_playback::pump_tick();
                    #[cfg(feature = "geisterhand")]
                    {
                        unsafe extern "C" {
                            fn perry_geisterhand_pump();
                        }
                        perry_geisterhand_pump();
                    }
                }
            }

            // Clear the cross-thread callback before the HWND/frame-driver
            // lifetime ends. A racing notify sees either the null callback or
            // a still-valid integer HWND and PostMessageW fails harmlessly.
            unsafe {
                perry_runtime::event_pump::perry_set_wake_callback(None, std::ptr::null_mut());
            }
            RUNTIME_WAKE_PENDING.store(false, Ordering::Release);
            drop(frame_driver);
        }
    }

    #[cfg(not(target_os = "windows"))]
    {
        let _ = app_handle;
    }
}

fn install_shortcut(key: &str, modifiers: f64, callback: f64) {
    let mods = modifiers as u32;
    // Perry modifier flags: 1=Cmd(->Ctrl on Win), 2=Shift, 4=Option(->Alt), 8=Control(->Ctrl)
    let ctrl = (mods & 1) != 0 || (mods & 8) != 0;
    let shift = (mods & 2) != 0;
    let alt = (mods & 4) != 0;

    let vk = key_to_vk(key);
    let callback_ptr = unsafe { js_nanbox_get_pointer(callback) } as *const u8;

    SHORTCUTS.with(|s| {
        s.borrow_mut().push(ShortcutEntry {
            vk,
            ctrl,
            shift,
            alt,
            callback_ptr,
        });
    });
}

fn key_to_vk(key: &str) -> u16 {
    match key.to_lowercase().as_str() {
        "a" => 0x41,
        "b" => 0x42,
        "c" => 0x43,
        "d" => 0x44,
        "e" => 0x45,
        "f" => 0x46,
        "g" => 0x47,
        "h" => 0x48,
        "i" => 0x49,
        "j" => 0x4A,
        "k" => 0x4B,
        "l" => 0x4C,
        "m" => 0x4D,
        "n" => 0x4E,
        "o" => 0x4F,
        "p" => 0x50,
        "q" => 0x51,
        "r" => 0x52,
        "s" => 0x53,
        "t" => 0x54,
        "u" => 0x55,
        "v" => 0x56,
        "w" => 0x57,
        "x" => 0x58,
        "y" => 0x59,
        "z" => 0x5A,
        "0" => 0x30,
        "1" => 0x31,
        "2" => 0x32,
        "3" => 0x33,
        "4" => 0x34,
        "5" => 0x35,
        "6" => 0x36,
        "7" => 0x37,
        "8" => 0x38,
        "9" => 0x39,
        "return" | "enter" => 0x0D,
        "escape" | "esc" => 0x1B,
        "tab" => 0x09,
        "space" => 0x20,
        "delete" | "backspace" => 0x08,
        "up" => 0x26,
        "down" => 0x28,
        "left" => 0x25,
        "right" => 0x27,
        "f1" => 0x70,
        "f2" => 0x71,
        "f3" => 0x72,
        "f4" => 0x73,
        "f5" => 0x74,
        "f6" => 0x75,
        "f7" => 0x76,
        "f8" => 0x77,
        "f9" => 0x78,
        "f10" => 0x79,
        "f11" => 0x7A,
        "f12" => 0x7B,
        "home" => 0x24,
        "end" => 0x23,
        "pageup" => 0x21,
        "pagedown" => 0x22,
        _ => 0,
    }
}

fn try_handle_shortcut(vk: u16) -> bool {
    #[cfg(target_os = "windows")]
    {
        let ctrl_down = unsafe {
            windows::Win32::UI::Input::KeyboardAndMouse::GetKeyState(0x11 /* VK_CONTROL */)
        } < 0;
        let shift_down = unsafe {
            windows::Win32::UI::Input::KeyboardAndMouse::GetKeyState(0x10 /* VK_SHIFT */)
        } < 0;
        let alt_down = unsafe {
            windows::Win32::UI::Input::KeyboardAndMouse::GetKeyState(0x12 /* VK_MENU */)
        } < 0;

        // Call outside the borrow: a shortcut may register shortcuts.
        let hit = SHORTCUTS.with(|shortcuts| {
            shortcuts
                .borrow()
                .iter()
                .find(|s| s.vk == vk && s.ctrl == ctrl_down && s.shift == shift_down && s.alt == alt_down)
                .map(|s| s.callback_ptr)
        });
        match hit {
            Some(ptr) => {
                unsafe { js_closure_call0(ptr, perry_ffi::JsThis::UNDEFINED) };
                true
            }
            None => false,
        }
    }

    #[cfg(not(target_os = "windows"))]
    {
        let _ = vk;
        false
    }
}

/// Add a keyboard shortcut (buffered until app_run).
pub fn add_keyboard_shortcut(key_ptr: *const u8, modifiers: f64, callback: f64) {
    let key = unsafe { str_from_header(key_ptr) }.to_string();
    PENDING_SHORTCUTS.with(|pending| {
        pending.borrow_mut().push(PendingShortcut {
            key,
            modifiers,
            callback,
        });
    });
}

/// Set minimum window size.
pub fn set_min_size(app_handle: i64, w: f64, h: f64) {
    APPS.with(|apps| {
        let mut apps = apps.borrow_mut();
        let idx = (app_handle - 1) as usize;
        if idx < apps.len() {
            apps[idx].min_size = Some((w, h));
        }
    });
}

/// Set maximum window size.
pub fn set_max_size(app_handle: i64, w: f64, h: f64) {
    APPS.with(|apps| {
        let mut apps = apps.borrow_mut();
        let idx = (app_handle - 1) as usize;
        if idx < apps.len() {
            apps[idx].max_size = Some((w, h));
        }
    });
}

/// Record the stable name; restore after window setup and before presentation.
pub fn set_frame_autosave_name(app_handle: i64, value_ptr: *const u8) {
    let name = unsafe { str_from_header(value_ptr) };
    APPS.with(|apps| {
        if let Some(entry) = apps
            .borrow_mut()
            .get_mut(app_handle.saturating_sub(1) as usize)
        {
            entry.frame_autosave_name = (!name.is_empty()).then_some(name);
        }
    });
}

/// Issue #1280 — record the requested initial window state. The state is
/// applied in `app_run` (Win32 needs the window to exist + be ready before
/// `ShowWindow(SW_SHOWMAXIMIZED)` or the fullscreen frame swap takes effect).
/// `value_ptr` is a perry-runtime StringHeader pointer to one of
/// "normal" | "maximized" | "fullscreen". Anything else is silently ignored.
pub fn set_window_state(app_handle: i64, value_ptr: *const u8) {
    let state_str = unsafe { str_from_header(value_ptr) };
    let state = match state_str.as_str() {
        "maximized" => Some(WindowState::Maximized),
        "fullscreen" => Some(WindowState::Fullscreen),
        // "normal" or anything else => default behavior (SW_SHOW).
        _ => None,
    };
    APPS.with(|apps| {
        let mut apps = apps.borrow_mut();
        let idx = (app_handle - 1) as usize;
        if idx < apps.len() {
            apps[idx].window_state = state;
        }
    });
}

/// Resize the main app window dynamically.
pub fn app_set_size(app_handle: i64, width: f64, height: f64) {
    #[cfg(target_os = "windows")]
    {
        APPS.with(|apps| {
            let apps = apps.borrow();
            let idx = (app_handle - 1) as usize;
            if idx < apps.len() {
                let hwnd = apps[idx].hwnd;
                unsafe {
                    let _ = SetWindowPos(
                        hwnd,
                        None,
                        0,
                        0,
                        width as i32,
                        height as i32,
                        SWP_NOMOVE | SWP_NOZORDER,
                    );
                }
            }
        });
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (app_handle, width, height);
    }
}

/// Set frameless window mode (no titlebar).
/// `value` is a NaN-boxed boolean — TAG_TRUE = 0x7FFC_0000_0000_0004.
pub fn app_set_frameless(app_handle: i64, value: f64) {
    const TAG_TRUE: u64 = 0x7FFC_0000_0000_0004;
    if value.to_bits() != TAG_TRUE {
        return;
    }
    #[cfg(target_os = "windows")]
    {
        APPS.with(|apps| {
            let apps = apps.borrow();
            let idx = (app_handle - 1) as usize;
            if idx < apps.len() {
                let hwnd = apps[idx].hwnd;
                unsafe {
                    // Change from WS_OVERLAPPEDWINDOW to WS_POPUP for a borderless window
                    SetWindowLongW(
                        hwnd,
                        GWL_STYLE,
                        (WS_POPUP.0 | WS_CLIPCHILDREN.0 | WS_VISIBLE.0) as i32,
                    );
                    // Force redraw after style change
                    let _ = SetWindowPos(
                        hwnd,
                        None,
                        0,
                        0,
                        0,
                        0,
                        SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER,
                    );

                    // Request rounded corners on Windows 11+ via DWM.
                    crate::dwm::apply_rounded_corners(hwnd);
                }
            }
        });
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (app_handle, value);
    }
}

/// Set window level: "floating", "statusBar", "modal", or "normal".
pub fn app_set_level(app_handle: i64, value_ptr: *const u8) {
    let level_str = unsafe { str_from_header(value_ptr) };
    if level_str.is_empty() {
        return;
    }
    #[cfg(target_os = "windows")]
    {
        APPS.with(|apps| {
            let apps = apps.borrow();
            let idx = (app_handle - 1) as usize;
            if idx < apps.len() {
                let hwnd = apps[idx].hwnd;
                unsafe {
                    let insert_after = match level_str.as_str() {
                        "floating" | "statusBar" => HWND_TOPMOST,
                        "modal" => HWND_TOPMOST,
                        _ => HWND_NOTOPMOST,
                    };
                    let _ = SetWindowPos(
                        hwnd,
                        Some(insert_after),
                        0,
                        0,
                        0,
                        0,
                        SWP_NOMOVE | SWP_NOSIZE,
                    );
                }
            }
        });
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (app_handle, value_ptr);
    }
}

/// Set window transparency (transparent background).
/// `value` is a NaN-boxed boolean.
pub fn app_set_transparent(app_handle: i64, value: f64) {
    const TAG_TRUE: u64 = 0x7FFC_0000_0000_0004;
    if value.to_bits() != TAG_TRUE {
        return;
    }
    #[cfg(target_os = "windows")]
    {
        APPS.with(|apps| {
            let apps = apps.borrow();
            let idx = (app_handle - 1) as usize;
            if idx < apps.len() {
                let hwnd = apps[idx].hwnd;
                unsafe {
                    // Add WS_EX_LAYERED for per-pixel alpha
                    let ex_style = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
                    SetWindowLongW(hwnd, GWL_EXSTYLE, (ex_style | WS_EX_LAYERED.0) as i32);
                    // SetLayeredWindowAttributes for basic transparency
                    // 230 = ~90% opacity as a reasonable default
                    SetLayeredWindowAttributes(hwnd, COLORREF(0), 230, LWA_ALPHA);
                }
            }
        });
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (app_handle, value);
    }
}

/// Set vibrancy/backdrop material.
/// On Windows 11+: uses DwmSetWindowAttribute with DWMWA_SYSTEMBACKDROP_TYPE.
pub fn app_set_vibrancy(app_handle: i64, value_ptr: *const u8) {
    let material_str = unsafe { str_from_header(value_ptr) };
    if material_str.is_empty() {
        return;
    }
    #[cfg(target_os = "windows")]
    {
        APPS.with(|apps| {
            let apps = apps.borrow();
            let idx = (app_handle - 1) as usize;
            if idx < apps.len() {
                let hwnd = apps[idx].hwnd;
                unsafe {
                    // DWMWA_SYSTEMBACKDROP_TYPE = 38 (Windows 11 22H2+)
                    // Values: 0=Auto, 1=None, 2=Mica, 3=Acrylic, 4=MicaAlt
                    let backdrop_type: i32 = match material_str.as_str() {
                        "sidebar" | "underWindowBackground" | "behindWindow" => 2, // Mica
                        "menu" | "popover" | "tooltip" | "hudWindow" => 3,         // Acrylic
                        "titlebar" | "headerView" => 4,                            // Mica Alt
                        _ => 3, // Acrylic default
                    };

                    crate::dwm::set_backdrop(hwnd, backdrop_type);

                    // Also enable dark mode title bar for better blending
                    crate::dwm::set_attr_i32(hwnd, 20 /* DWMWA_USE_IMMERSIVE_DARK_MODE */, 1);

                    // Extend client area into frame for borderless mica/acrylic
                    // #[link] so the cargo-test harness link resolves too
                    // (the final app link adds dwmapi.lib itself).
                    #[link(name = "dwmapi")]
                    unsafe extern "system" {
                        fn DwmExtendFrameIntoClientArea(
                            hwnd: isize,
                            margins: *const [i32; 4],
                        ) -> i32;
                    }
                    let margins: [i32; 4] = [-1, -1, -1, -1]; // MARGINS { -1, -1, -1, -1 }
                    let _ = DwmExtendFrameIntoClientArea(hwnd.0 as isize, &margins);
                }
            }
        });
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (app_handle, value_ptr);
    }
}

/// Set activation policy: "regular", "accessory", or "background".
/// On Windows: "accessory" uses WS_EX_TOOLWINDOW (no taskbar entry).
pub fn app_set_activation_policy(app_handle: i64, value_ptr: *const u8) {
    let policy_str = unsafe { str_from_header(value_ptr) };
    if policy_str.is_empty() {
        return;
    }
    // Stash handle-agnostically (mirrors macOS): `App()` reads this when it
    // builds the AppEntry, and `app_run` applies the taskbar style + window
    // suppression. This is the path our 1-arg TS form (synthetic 0 handle,
    // called before App()) takes. The block below additionally handles a
    // post-create call where the hwnd already exists.
    PENDING_ACTIVATION_POLICY.with(|p| *p.borrow_mut() = Some(policy_str.to_string()));
    #[cfg(target_os = "windows")]
    {
        if policy_str == "accessory" || policy_str == "background" {
            APPS.with(|apps| {
                let apps = apps.borrow();
                let idx = (app_handle - 1) as usize;
                if idx < apps.len() {
                    let hwnd = apps[idx].hwnd;
                    unsafe {
                        let ex_style = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
                        // Remove WS_EX_APPWINDOW, add WS_EX_TOOLWINDOW to hide from taskbar
                        let new_style = (ex_style & !WS_EX_APPWINDOW.0) | WS_EX_TOOLWINDOW.0;
                        SetWindowLongW(hwnd, GWL_EXSTYLE, new_style as i32);
                    }
                }
            });
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (app_handle, value_ptr);
    }
}

/// Set a repeating timer.
pub fn set_timer(interval_ms: f64, callback: f64) {
    let callback_ptr = unsafe { js_nanbox_get_pointer(callback) } as *const u8;
    let ms = interval_ms as u32;

    TIMERS.with(|t| {
        let mut timers = t.borrow_mut();
        let timer_id = timers.len() + 1;
        timers.push(TimerEntry {
            interval_ms: ms,
            callback_ptr,
        });

        #[cfg(target_os = "windows")]
        {
            APPS.with(|apps| {
                let apps = apps.borrow();
                if let Some(app) = apps.first() {
                    unsafe {
                        let _ = SetTimer(Some(app.hwnd), timer_id, ms, None);
                    }
                }
            });
        }

        let _ = timer_id;
    });
}

/// Register callback for app activation (WM_ACTIVATEAPP).
pub fn on_activate(callback: f64) {
    let callback_ptr = unsafe { js_nanbox_get_pointer(callback) } as *const u8;
    ON_ACTIVATE_CALLBACK.with(|c| {
        *c.borrow_mut() = Some(callback_ptr);
    });
}

/// Register callback for app termination (WM_CLOSE/WM_DESTROY).
pub fn on_terminate(callback: f64) {
    let callback_ptr = unsafe { js_nanbox_get_pointer(callback) } as *const u8;
    ON_TERMINATE_CALLBACK.with(|c| {
        *c.borrow_mut() = Some(callback_ptr);
    });
}

/// Handle WM_TIMER — dispatch to registered timer callbacks.
#[cfg(target_os = "windows")]
pub fn handle_timer(hwnd: HWND, timer_id: usize) {
    if timer_id == 0 {
        return;
    }

    // PERRY_UI_TEST_MODE exit: capture screenshot (if configured), then exit.
    if timer_id == TEST_EXIT_TIMER_ID {
        unsafe {
            let _ = KillTimer(Some(hwnd), TEST_EXIT_TIMER_ID);
        }
        if let Some(path) = perry_ui::test_mode::screenshot_path() {
            let mut len: usize = 0;
            let ptr = crate::screenshot::perry_ui_screenshot_capture(&mut len as *mut usize);
            if !ptr.is_null() && len > 0 {
                perry_ui::test_mode::write_screenshot_bytes(&path, ptr, len);
                unsafe {
                    libc::free(ptr as *mut libc::c_void);
                }
            }
        }
        use std::io::Write;
        let _ = std::io::stdout().flush();
        let _ = std::io::stderr().flush();
        std::process::exit(0);
    }

    // Recurring timers (setInterval via Win32 SetTimer / perry_ui_app_set_timer)
    // Call outside the borrow: the callback may add a timer.
    let ptr = TIMERS.with(|t| {
        let timers = t.borrow();
        let idx = timer_id - 1;
        (idx < timers.len()).then(|| timers[idx].callback_ptr)
    });
    if let Some(ptr) = ptr {
        unsafe { js_closure_call0(ptr, perry_ffi::JsThis::UNDEFINED) };
    }
}

/// Handle WM_ACTIVATEAPP — call on_activate callback.
#[cfg(target_os = "windows")]
pub fn handle_activate(activating: bool) {
    if activating {
        let ptr = ON_ACTIVATE_CALLBACK.with(|c| *c.borrow());
        if let Some(ptr) = ptr {
            unsafe { js_closure_call0(ptr, perry_ffi::JsThis::UNDEFINED) };
        }
    }
}

/// Handle WM_DESTROY — call on_terminate callback before quit.
#[cfg(target_os = "windows")]
pub fn handle_terminate() {
    ON_TERMINATE_CALLBACK.with(|c| {
        if let Some(ptr) = *c.borrow() {
            unsafe { js_closure_call0(ptr, perry_ffi::JsThis::UNDEFINED) };
        }
    });
}

/// Get app min/max sizes for WM_GETMINMAXINFO.
pub fn get_size_constraints(app_handle: i64) -> (Option<(f64, f64)>, Option<(f64, f64)>) {
    APPS.with(|apps| {
        let apps = apps.borrow();
        let idx = (app_handle - 1) as usize;
        if idx < apps.len() {
            (apps[idx].min_size, apps[idx].max_size)
        } else {
            (None, None)
        }
    })
}

/// Get root widget handle for an app.
pub fn get_root_widget(app_handle: i64) -> Option<i64> {
    APPS.with(|apps| {
        let apps = apps.borrow();
        let idx = (app_handle - 1) as usize;
        if idx < apps.len() {
            apps[idx].root_widget
        } else {
            None
        }
    })
}

/// Custom message ID for deferred layout requests.
#[cfg(target_os = "windows")]
const WM_PERRY_LAYOUT: u32 = WM_USER + 100;

/// Set while a WM_PERRY_LAYOUT message is in flight, so a burst of
/// mutations (tree rebuild, several setText calls in one timer tick)
/// coalesces into a single layout pass instead of N.
#[cfg(target_os = "windows")]
thread_local! {
    static LAYOUT_PENDING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Request a deferred layout pass on the main window's root widget.
/// Uses PostMessage so multiple rapid calls (e.g., during tree rebuild)
/// are coalesced into a single layout pass in the message loop.
pub fn request_layout() {
    #[cfg(target_os = "windows")]
    {
        APPS.with(|apps| {
            let apps = apps.borrow();
            if let Some(app) = apps.first() {
                if app.root_widget.is_some() {
                    if LAYOUT_PENDING.with(|p| p.replace(true)) {
                        return; // one already queued
                    }
                    unsafe {
                        if PostMessageW(Some(app.hwnd), WM_PERRY_LAYOUT, WPARAM(0), LPARAM(0))
                            .is_err()
                        {
                            // Queue full / window gone — don't wedge the flag.
                            LAYOUT_PENDING.with(|p| p.set(false));
                        }
                    }
                }
            }
        });
    }
}

/// Perform an immediate layout pass on the main window's root widget.
fn do_layout() {
    #[cfg(target_os = "windows")]
    {
        APPS.with(|apps| {
            let apps = apps.borrow();
            if let Some(app) = apps.first() {
                if let Some(root) = app.root_widget {
                    unsafe {
                        let mut rect = RECT::default();
                        let _ = GetClientRect(app.hwnd, &mut rect);
                        if rect.right > 0 && rect.bottom > 0 {
                            if let Some(child_hwnd) = crate::widgets::get_hwnd(root) {
                                let _ = MoveWindow(child_hwnd, 0, 0, rect.right, rect.bottom, true);
                                crate::layout::layout_widget(root, rect.right, rect.bottom);
                            }
                            let _ = InvalidateRect(Some(app.hwnd), None, true);
                        }
                    }
                }
            }
        });
    }
}

// =============================================================================
// WndProc — Win32 message handler
// =============================================================================

#[cfg(target_os = "windows")]
unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_SIZE => {
            let width = (lparam.0 & 0xFFFF) as i32;
            let height = ((lparam.0 >> 16) & 0xFFFF) as i32;
            // Resize root widget to fill window
            if let Some(root) = get_root_widget(1) {
                if let Some(child_hwnd) = crate::widgets::get_hwnd(root) {
                    let _ = MoveWindow(child_hwnd, 0, 0, width, height, true);
                    crate::layout::layout_widget(root, width, height);
                    // Set a one-shot timer to force repaint
                    let _ = SetTimer(Some(hwnd), 9999, 500, None);
                }
            }
            LRESULT(0)
        }
        // WM_DPICHANGED (0x02E0) — fired when the window moves to a monitor with
        // a different DPI (per-monitor-v2; #4681 DPI task). lparam is a
        // `*const RECT` with the suggested new window position+size Windows has
        // already scaled for the target monitor. Honoring it (instead of
        // letting DefWindowProc bitmap-stretch) keeps text and controls crisp
        // when the window is dragged across monitors with mixed scaling.
        x if x == 0x02E0 => {
            if lparam.0 != 0 {
                let suggested = &*(lparam.0 as *const RECT);
                let _ = SetWindowPos(
                    hwnd,
                    None,
                    suggested.left,
                    suggested.top,
                    suggested.right - suggested.left,
                    suggested.bottom - suggested.top,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
            }
            // Relayout the root to the new client size (mirrors WM_SIZE) so
            // child widgets pick up the new DPI-scaled metrics.
            let mut client = RECT::default();
            let _ = GetClientRect(hwnd, &mut client);
            if let Some(root) = get_root_widget(1) {
                if let Some(child_hwnd) = crate::widgets::get_hwnd(root) {
                    let _ = MoveWindow(child_hwnd, 0, 0, client.right, client.bottom, true);
                    crate::layout::layout_widget(root, client.right, client.bottom);
                }
            }
            LRESULT(0)
        }
        WM_SETTINGCHANGE | WM_THEMECHANGED => {
            crate::theme::refresh_window_tree(hwnd);
            crate::dwm::apply_titlebar_theme(hwnd);
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_PAINT => {
            // Main window has no content to paint — just validate the region
            let mut ps = PAINTSTRUCT::default();
            let _ = BeginPaint(hwnd, &mut ps);
            EndPaint(hwnd, &ps);
            LRESULT(0)
        }
        WM_GETMINMAXINFO => {
            let info = &mut *(lparam.0 as *mut MINMAXINFO);
            let (min, max) = get_size_constraints(1);
            if let Some((w, h)) = min {
                info.ptMinTrackSize = POINT { x: w as i32, y: h as i32 };
            }
            if let Some((w, h)) = max {
                info.ptMaxTrackSize = POINT { x: w as i32, y: h as i32 };
            }
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            // Forward mouse wheel to the window under the cursor (not just the focused window).
            // This ensures embedded views (like hone-editor) and ScrollViews receive scroll events.
            let cursor_pos = POINT {
                x: (lparam.0 & 0xFFFF) as i16 as i32,
                y: ((lparam.0 >> 16) & 0xFFFF) as i16 as i32,
            };
            let target = WindowFromPoint(cursor_pos);
            if !target.is_invalid() && target != hwnd {
                return SendMessageW(target, msg, Some(wparam), Some(lparam));
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_COMMAND => {
            let control_id = (wparam.0 & 0xFFFF) as u16;
            let notify_code = ((wparam.0 >> 16) & 0xFFFF) as u16;
            if notify_code == 0 && lparam.0 == 0 {
                // Menu bar command — lparam==0 distinguishes from control notifications
                crate::menu::dispatch_menu_item(control_id);
            } else {
                crate::widgets::handle_command(control_id, notify_code, lparam);
            }
            LRESULT(0)
        }
        // WM_NOTIFY (0x004E) — control notifications that don't fit
        // WM_COMMAND. lparam is `*mut NMHDR { hwndFrom, idFrom, code }`.
        // Calendar's `MCN_SELCHANGE` (-749 / 0xFFFFFD13) and TreeView's
        // `TVN_SELCHANGED` (-402 / 0xFFFFFE6E) are routed here.
        x if x == 0x004E => {
            crate::widgets::handle_notify(lparam);
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        x if x == WM_HSCROLL || x == WM_VSCROLL => {
            crate::widgets::handle_scroll(wparam, lparam);
            LRESULT(0)
        }
        WM_CTLCOLORSTATIC => {
            let hdc = HDC(wparam.0 as *mut _);
            let child_hwnd = HWND(lparam.0 as *mut _);
            if let Some(result) = crate::widgets::text::handle_ctlcolor(hdc, child_hwnd) {
                return result;
            }
            if let Some(result) = crate::theme::handle_control_color(hdc, false) {
                return result;
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        x if x == 0x0133 /* WM_CTLCOLOREDIT */ => {
            let hdc = HDC(wparam.0 as *mut _);
            let child_hwnd = HWND(lparam.0 as *mut _);
            if let Some(brush) = crate::widgets::textfield::handle_ctlcoloredit(hdc, child_hwnd) {
                return LRESULT(brush);
            }
            if let Some(result) = crate::theme::handle_control_color(hdc, true) {
                return result;
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_CTLCOLORBTN => {
            // Make buttons use the nearest ancestor's background color
            let hdc = HDC(wparam.0 as *mut _);
            let mut walk = HWND(lparam.0 as *mut _);
            for _ in 0..10 {
                if let Ok(parent_hwnd) = GetParent(walk) {
                    if parent_hwnd.0.is_null() { break; }
                    let parent_handle = crate::widgets::find_handle_by_hwnd(parent_hwnd);
                    if parent_handle > 0 {
                        if let (Some(color), Some(brush)) = (
                            crate::widgets::get_bg_color(parent_handle),
                            crate::widgets::get_bg_brush(parent_handle),
                        ) {
                            SetBkColor(hdc, COLORREF(color));
                            SetBkMode(hdc, TRANSPARENT);
                            return LRESULT(brush.0 as isize);
                        }
                    }
                    walk = parent_hwnd;
                } else {
                    break;
                }
            }
            if let Some(result) = crate::theme::handle_control_color(hdc, true) {
                return result;
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_DRAWITEM => {
            if crate::widgets::button::handle_draw_item(lparam) {
                return LRESULT(1); // TRUE = handled
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_CONTEXTMENU => {
            let child_hwnd = HWND(wparam.0 as *mut _);
            let x = (lparam.0 & 0xFFFF) as i16 as i32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            crate::menu::handle_context_menu(hwnd, child_hwnd, x, y);
            LRESULT(0)
        }
        WM_TIMER => {
            let timer_id = wparam.0;
            if timer_id == 9999 {
                let _ = KillTimer(Some(hwnd), 9999);
                if let Some(root) = get_root_widget(1) {
                    crate::layout::force_paint_backgrounds(root);
                }
            } else {
                crate::app::handle_timer(hwnd, timer_id);
            }
            LRESULT(0)
        }
        WM_ACTIVATEAPP => {
            let activating = wparam.0 != 0;
            crate::app::handle_activate(activating);
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_ERASEBKGND => {
            // Paint the root widget's background if set
            if let Some(root) = get_root_widget(1) {
                if let Some(brush) = crate::widgets::get_bg_brush(root) {
                    let hdc = HDC(wparam.0 as *mut _);
                    let mut rect = RECT::default();
                    let _ = GetClientRect(hwnd, &mut rect);
                    FillRect(hdc, &rect, brush);
                    return LRESULT(1);
                }
            }
            crate::theme::erase_background(hwnd, HDC(wparam.0 as *mut _))
        }
        WM_DESTROY => {
            crate::app::handle_terminate();
            PostQuitMessage(0);
            LRESULT(0)
        }
        x if x == WM_PERRY_LAYOUT => {
            // Clear BEFORE laying out so a mutation made from inside a
            // layout-triggered callback can queue the next pass.
            LAYOUT_PENDING.with(|p| p.set(false));
            do_layout();
            LRESULT(0)
        }
        x if x == crate::tray::WM_PERRY_TRAY => {
            // Tray icon callback (issue #490). lparam carries the actual mouse
            // event (WM_LBUTTONUP / WM_RBUTTONUP); wparam's low word is the
            // tray's `uID`. The tray module handles dispatch + popup menu.
            crate::tray::handle_callback_message(wparam.0, lparam.0);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

#[cfg(test)]
mod dpi_tests {
    use super::{
        dpi_scale_from_dpi, frame_loop_sleep_duration, maintenance_service_due,
        runtime_wait_timeout_ms, scale_logical_px_by,
    };
    use std::time::Duration;

    #[test]
    fn converts_logical_window_sizes_at_common_scales() {
        assert_eq!(dpi_scale_from_dpi(96), 1.0);
        assert_eq!(dpi_scale_from_dpi(144), 1.5);
        assert_eq!(dpi_scale_from_dpi(192), 2.0);
        assert_eq!(scale_logical_px_by(800.0, 1.5), 1200);
        assert_eq!(scale_logical_px_by(600.0, 1.5), 900);
        assert_eq!(scale_logical_px_by(100.9, 1.5), 151);
    }

    #[test]
    fn invalid_or_sub_96_dpi_values_do_not_shrink_ui() {
        assert_eq!(dpi_scale_from_dpi(0), 1.0);
        assert_eq!(dpi_scale_from_dpi(72), 1.0);
        assert_eq!(scale_logical_px_by(100.0, 0.0), 100);
    }

    #[test]
    fn message_pump_wait_tracks_runtime_deadlines_and_keeps_maintenance_cap() {
        assert_eq!(runtime_wait_timeout_ms(-1.0), 50);
        assert_eq!(runtime_wait_timeout_ms(f64::NAN), 50);
        assert_eq!(runtime_wait_timeout_ms(0.0), 0);
        assert_eq!(runtime_wait_timeout_ms(0.1), 1);
        assert_eq!(runtime_wait_timeout_ms(16.1), 17);
        assert_eq!(runtime_wait_timeout_ms(500.0), 50);
    }

    #[test]
    fn continuous_input_cannot_starve_the_maintenance_heartbeat() {
        assert!(!maintenance_service_due(Duration::from_millis(49)));
        assert!(maintenance_service_due(Duration::from_millis(50)));
        assert!(maintenance_service_due(Duration::from_millis(500)));
    }

    #[test]
    fn frame_loop_keeps_a_floor_when_dwm_flush_returns_quickly() {
        assert_eq!(
            frame_loop_sleep_duration(true, Duration::from_millis(1)),
            Some(Duration::from_millis(15))
        );
        assert_eq!(
            frame_loop_sleep_duration(true, Duration::from_millis(16)),
            None
        );
        assert_eq!(
            frame_loop_sleep_duration(false, Duration::from_millis(1)),
            Some(Duration::from_millis(16))
        );
    }
}

/// Register a system-wide global hotkey. Uses Win32 `RegisterHotKey` API.
/// `key_ptr` is a StringHeader pointer to the key (e.g., "s").
/// `modifiers` is a bitfield: 1=Cmd(->Ctrl), 2=Shift, 4=Option(->Alt), 8=Control(->Ctrl).
/// `callback` is a NaN-boxed closure pointer.
pub fn register_global_hotkey(key_ptr: *const u8, modifiers: f64, callback: f64) {
    let key_str = unsafe { str_from_header(key_ptr) };
    if key_str.is_empty() {
        return;
    }

    let mod_bits = modifiers as u32;
    // Perry: 1=Cmd(->Ctrl on Win), 2=Shift, 4=Option(->Alt), 8=Control(->Ctrl)
    let mut win_mods: u32 = 0;
    if mod_bits & 1 != 0 || mod_bits & 8 != 0 {
        win_mods |= 0x0002;
    } // MOD_CONTROL
    if mod_bits & 2 != 0 {
        win_mods |= 0x0004;
    } // MOD_SHIFT
    if mod_bits & 4 != 0 {
        win_mods |= 0x0001;
    } // MOD_ALT
    win_mods |= 0x4000; // MOD_NOREPEAT

    let vk = key_to_vk(&key_str);
    let callback_ptr = unsafe { js_nanbox_get_pointer(callback) } as *const u8;

    let id = NEXT_HOTKEY_ID.with(|c| {
        let id = c.get();
        c.set(id + 1);
        id
    });

    GLOBAL_HOTKEY_CALLBACKS.with(|cbs| {
        cbs.borrow_mut().insert(id, callback_ptr);
    });

    #[cfg(target_os = "windows")]
    {
        unsafe {
            unsafe extern "system" {
                fn RegisterHotKey(hwnd: isize, id: i32, modifiers: u32, vk: u32) -> i32;
            }
            RegisterHotKey(0, id, win_mods, vk as u32);
        }
    }
}

/// Get the icon for an application at the given path.
/// Returns 0 (stub) — full implementation requires GDI bitmap conversion.
pub fn get_app_icon(_path_ptr: *const u8) -> i64 {
    // TODO: Full implementation with SHGetFileInfo + HICON -> bitmap conversion
    0
}

// ============================================================================
// Phase 2 v3.3: cross-platform showToast / setText wiring.
// ============================================================================

unsafe extern "C" {
    /// Defined in `perry-runtime/src/ui_text_registry.rs`. Stores the passed
    /// handler in an AtomicPtr consulted by `perry_arkts_show_toast` on each
    /// call. No-op when `ohos-napi` feature is active.
    fn js_register_show_toast_handler(f: extern "C" fn(msg_ptr: *const u8, msg_len: usize));
    fn js_register_set_text_handler(
        f: extern "C" fn(id_ptr: *const u8, id_len: usize, val_ptr: *const u8, val_len: usize),
    );
    fn js_register_text_id_handler(
        f: extern "C" fn(widget_handle: i64, id_ptr: *const u8, id_len: usize),
    );
    /// Issue #535 Layer 2 — `js_state_set` calls this for every NavStack
    /// route bound to the changed state's synth id. Defined in
    /// `perry-runtime/src/ui_text_registry.rs`'s `NAVSTACK_REGISTRY` block.
    fn js_register_widget_hidden_handler(f: extern "C" fn(widget_handle: i64, hidden: i32));
    /// ForEach re-render handler (#610 / state binding Layer 2). Defined
    /// in `perry-runtime/src/ui_text_registry.rs::FOREACH_REGISTRY`.
    fn js_register_foreach_render_handler(
        f: extern "C" fn(container_handle: i64, render_closure: f64, count: f64),
    );
}

extern "C" fn navstack_set_widget_hidden(widget_handle: i64, hidden: i32) {
    crate::widgets::set_hidden(widget_handle, hidden != 0);
}

fn register_cross_platform_text_handlers() {
    unsafe {
        js_register_show_toast_handler(crate::widgets::toast::show_toast_handler);
        js_register_set_text_handler(crate::widgets::text_registry::set_text_handler);
        js_register_text_id_handler(crate::widgets::text_registry::register_text_id_handler);
        js_register_widget_hidden_handler(navstack_set_widget_hidden);
        js_register_foreach_render_handler(crate::widgets::foreach_registry::render_handler);
    }
}
