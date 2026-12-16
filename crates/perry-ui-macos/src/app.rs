mod main_window;

pub use main_window::*;

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Sel};
use objc2::{define_class, msg_send, AnyThread, MainThreadOnly};
use objc2_app_kit::{
    NSApplication, NSBackingStoreType, NSEventModifierFlags, NSImage, NSMenu, NSMenuItem, NSWindow,
    NSWindowStyleMask,
};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::{MainThreadMarker, NSObject, NSString};

use std::cell::RefCell;

use crate::widgets;
use perry_ui::frame::WindowState;
use perry_ui::main_window::ActivationPolicy;
use perry_ui::slots::Slots;
pub use perry_ui_apple::callbacks::action::set_timer;
use perry_ui_apple::callbacks::{action::on_action, HeldCallback};

thread_local! {
    pub(crate) static APPS: RefCell<Slots<AppEntry>> = const { RefCell::new(Slots::new()) };
    /// Buffered keyboard shortcuts registered before the menu bar exists.
    static PENDING_SHORTCUTS: RefCell<Vec<PendingShortcut>> = const { RefCell::new(Vec::new()) };
}

struct PendingShortcut {
    key: String,
    modifiers: f64,
    callback: HeldCallback,
}

thread_local! {
    static ON_TERMINATE_CALLBACK: RefCell<Option<HeldCallback>> = const { RefCell::new(None) };
    static ON_ACTIVATE_CALLBACK: RefCell<Option<HeldCallback>> = const { RefCell::new(None) };
    static PENDING_ICON_PATH: RefCell<Option<String>> = const { RefCell::new(None) };
    /// Files requested to be opened via macOS Open With / double-click.
    static PENDING_OPEN_FILES: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    /// Opt in to AppKit termination after the final application window closes.
    static QUIT_ON_LAST_WINDOW_CLOSE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

pub(crate) struct AppEntry {
    pub(crate) window: Retained<NSWindow>,
    /// For `app_run`: `zoom:` and `toggleFullScreen:` need a window that is at the front.
    window_state: WindowState,
    frame_autosave_name: Option<String>,
    rounded: bool,
}

pub(crate) fn app_window(app_handle: i64) -> Option<Retained<NSWindow>> {
    APPS.with_borrow(|apps| apps.get(app_handle).map(|app| app.window.clone()))
}

/// The first app window.
pub(crate) fn main_window() -> Option<Retained<NSWindow>> {
    APPS.with_borrow(|apps| apps.iter().next().map(|(_, app)| app.window.clone()))
}

/// Extract a &str from a *const StringHeader pointer.
use perry_ffi::copy_string_from_raw as str_from_header;

/// Create an app with title, width, height.
pub fn app_create(title_ptr: *const u8, width: f64, height: f64) -> i64 {
    perry_ui::ensure_gc_scanner_registered();
    perry_ui_apple::ensure_gc_scanner_registered();
    let title = if title_ptr.is_null() {
        "Perry App".to_owned()
    } else {
        unsafe { str_from_header(title_ptr) }
    };

    let w = if width > 0.0 { width } else { 400.0 };
    let h = if height > 0.0 { height } else { 300.0 };

    let mtm = MainThreadMarker::new().expect("perry/ui must run on the main thread");

    unsafe {
        let style = NSWindowStyleMask::Titled
            | NSWindowStyleMask::Closable
            | NSWindowStyleMask::Miniaturizable
            | NSWindowStyleMask::Resizable;

        let frame = CGRect::new(CGPoint::new(200.0, 200.0), CGSize::new(w, h));

        let window: Retained<PerryMainWindow> = msg_send![
            PerryMainWindow::alloc(mtm),
            initWithContentRect: frame,
            styleMask: style,
            backing: NSBackingStoreType::Buffered,
            defer: false
        ];
        let window = window.into_super();

        let ns_title = NSString::from_str(&title);
        window.setTitle(&ns_title);

        // Keep the window's appearance unset so it inherits NSApp's effective
        // appearance. AppKit follows the system by default and honors an
        // app-bundle `NSRequiresAquaSystemAppearance` override (#11092).

        APPS.with_borrow_mut(|apps| {
            apps.insert(AppEntry {
                window,
                window_state: WindowState::Normal,
                frame_autosave_name: None,
                rounded: false,
            })
        })
    }
}

/// Create a standard macOS menu bar with Quit (Cmd+Q) support,
/// OR install the user-provided menu bar from menuBarAttach().
fn setup_menu_bar(app: &NSApplication, mtm: MainThreadMarker) {
    // Check if the user already attached a custom menu bar via menuBarAttach()
    let user_bar = crate::menu::PENDING_USER_MENUBAR.with(|p| p.borrow_mut().take());

    let has_user_bar = user_bar.is_some();

    unsafe {
        let menu_bar = if let Some(bar) = user_bar {
            // User provided a menu bar — prepend the app menu (with Quit) as the first item
            let app_menu_item = NSMenuItem::new(mtm);
            let app_menu = NSMenu::new(mtm);

            let quit_title = NSString::from_str("Quit");
            let quit_key = NSString::from_str("q");
            let quit_item = NSMenuItem::initWithTitle_action_keyEquivalent(
                NSMenuItem::alloc(mtm),
                &quit_title,
                Some(Sel::register(c"terminate:")),
                &quit_key,
            );
            quit_item.setKeyEquivalentModifierMask(NSEventModifierFlags::Command);
            app_menu.addItem(&quit_item);
            app_menu_item.setSubmenu(Some(&app_menu));

            // Insert app menu at position 0 (before user menus)
            bar.insertItem_atIndex(&app_menu_item, 0);
            bar
        } else {
            // No user menu bar — create default with just Quit
            let menu_bar = NSMenu::new(mtm);

            let app_menu_item = NSMenuItem::new(mtm);
            let app_menu = NSMenu::new(mtm);

            let quit_title = NSString::from_str("Quit");
            let quit_key = NSString::from_str("q");
            let quit_item = NSMenuItem::initWithTitle_action_keyEquivalent(
                NSMenuItem::alloc(mtm),
                &quit_title,
                Some(Sel::register(c"terminate:")),
                &quit_key,
            );
            quit_item.setKeyEquivalentModifierMask(NSEventModifierFlags::Command);
            app_menu.addItem(&quit_item);

            app_menu_item.setSubmenu(Some(&app_menu));
            menu_bar.addItem(&app_menu_item);
            menu_bar
        };

        // Only add the default Edit menu when the user hasn't provided a custom menu bar.
        // User-provided menus should include their own Edit menu with responder-chain actions.
        if !has_user_bar {
            let edit_menu_item = NSMenuItem::new(mtm);
            let edit_menu = NSMenu::initWithTitle(NSMenu::alloc(mtm), &NSString::from_str("Edit"));

            let undo_item = NSMenuItem::initWithTitle_action_keyEquivalent(
                NSMenuItem::alloc(mtm),
                &NSString::from_str("Undo"),
                Some(Sel::register(c"undo:")),
                &NSString::from_str("z"),
            );
            undo_item.setKeyEquivalentModifierMask(NSEventModifierFlags::Command);
            edit_menu.addItem(&undo_item);

            let redo_item = NSMenuItem::initWithTitle_action_keyEquivalent(
                NSMenuItem::alloc(mtm),
                &NSString::from_str("Redo"),
                Some(Sel::register(c"redo:")),
                &NSString::from_str("z"),
            );
            redo_item.setKeyEquivalentModifierMask(
                NSEventModifierFlags::Command | NSEventModifierFlags::Shift,
            );
            edit_menu.addItem(&redo_item);

            edit_menu.addItem(&NSMenuItem::separatorItem(mtm));

            let cut_item = NSMenuItem::initWithTitle_action_keyEquivalent(
                NSMenuItem::alloc(mtm),
                &NSString::from_str("Cut"),
                Some(Sel::register(c"cut:")),
                &NSString::from_str("x"),
            );
            cut_item.setKeyEquivalentModifierMask(NSEventModifierFlags::Command);
            edit_menu.addItem(&cut_item);

            let copy_item = NSMenuItem::initWithTitle_action_keyEquivalent(
                NSMenuItem::alloc(mtm),
                &NSString::from_str("Copy"),
                Some(Sel::register(c"copy:")),
                &NSString::from_str("c"),
            );
            copy_item.setKeyEquivalentModifierMask(NSEventModifierFlags::Command);
            edit_menu.addItem(&copy_item);

            let paste_item = NSMenuItem::initWithTitle_action_keyEquivalent(
                NSMenuItem::alloc(mtm),
                &NSString::from_str("Paste"),
                Some(Sel::register(c"paste:")),
                &NSString::from_str("v"),
            );
            paste_item.setKeyEquivalentModifierMask(NSEventModifierFlags::Command);
            edit_menu.addItem(&paste_item);

            let select_all_item = NSMenuItem::initWithTitle_action_keyEquivalent(
                NSMenuItem::alloc(mtm),
                &NSString::from_str("Select All"),
                Some(Sel::register(c"selectAll:")),
                &NSString::from_str("a"),
            );
            select_all_item.setKeyEquivalentModifierMask(NSEventModifierFlags::Command);
            edit_menu.addItem(&select_all_item);

            edit_menu_item.setSubmenu(Some(&edit_menu));
            menu_bar.addItem(&edit_menu_item);
        }

        // Always add a Window menu with a "Show Main Window" item so users can
        // re-open the main window after closing it (required by App Store guidelines).
        {
            let window_menu_item = NSMenuItem::new(mtm);
            let window_menu =
                NSMenu::initWithTitle(NSMenu::alloc(mtm), &NSString::from_str("Window"));

            let minimize_item = NSMenuItem::initWithTitle_action_keyEquivalent(
                NSMenuItem::alloc(mtm),
                &NSString::from_str("Minimize"),
                Some(Sel::register(c"performMiniaturize:")),
                &NSString::from_str("m"),
            );
            minimize_item.setKeyEquivalentModifierMask(NSEventModifierFlags::Command);
            window_menu.addItem(&minimize_item);

            let zoom_item = NSMenuItem::initWithTitle_action_keyEquivalent(
                NSMenuItem::alloc(mtm),
                &NSString::from_str("Zoom"),
                Some(Sel::register(c"performZoom:")),
                &NSString::from_str(""),
            );
            window_menu.addItem(&zoom_item);

            window_menu.addItem(&NSMenuItem::separatorItem(mtm));

            let show_item = NSMenuItem::initWithTitle_action_keyEquivalent(
                NSMenuItem::alloc(mtm),
                &NSString::from_str("Show Main Window"),
                Some(Sel::register(c"perryShowMainWindow:")),
                &NSString::from_str(""),
            );
            // Target is the delegate so our custom action fires
            show_item.setTarget(None);
            window_menu.addItem(&show_item);

            window_menu_item.setSubmenu(Some(&window_menu));
            menu_bar.addItem(&window_menu_item);

            // Tell NSApplication about the Window menu so macOS manages it
            app.setWindowsMenu(Some(&window_menu));
        }

        app.setMainMenu(Some(&menu_bar));
    }
}

/// Run the application event loop (blocks).
pub fn app_run(_app_handle: i64) {
    // Install crash reporting hooks before anything else
    crate::crash_log::install_crash_hooks();

    // #6184 (2026-07-09 GC audit): install a libdispatch memory-pressure
    // source on the main queue so the runtime can collect under OS memory
    // pressure (WARN → minor, CRITICAL → full collect). See memory_pressure.rs.
    crate::memory_pressure::install();

    crate::state::install_runtime_hooks(widgets::toast::show);

    let mtm = MainThreadMarker::new().expect("perry/ui must run on the main thread");

    let app = NSApplication::sharedApplication(mtm);

    let policy = ActivationPolicy::current();
    apply_activation_policy(policy);

    // Apply pending dock icon
    PENDING_ICON_PATH.with(|p| {
        if let Some(path) = p.borrow().as_ref() {
            unsafe {
                let ns_path = NSString::from_str(&perry_ui_apple::assets::resolve(path));
                let image: Option<Retained<NSImage>> = msg_send![
                    NSImage::alloc(), initWithContentsOfFile: &*ns_path
                ];
                if let Some(img) = image {
                    let _: () = msg_send![&*app, setApplicationIconImage: &*img];
                }
            }
        }
    });

    // Set up menu bar with Cmd+Q support
    setup_menu_bar(&app, mtm);

    // Install any keyboard shortcuts that were registered before the menu existed
    flush_pending_shortcuts(mtm);

    APPS.with(|a| {
        let apps = a.borrow();
        for (_, entry) in apps.iter() {
            // Restore after body/style configuration and before showing. Centering
            // unconditionally here used to discard the saved position (#10170).
            let restored = entry.frame_autosave_name.as_ref().is_some_and(|name| {
                let name = NSString::from_str(name);
                let restored = entry.window.setFrameUsingName(&name);
                let _ = entry.window.setFrameAutosaveName(&name);
                restored
            });
            if !restored {
                entry.window.center();
            }

            // Validate window is on a visible screen — if the position was
            // restored from a previous session with a different display setup,
            // the window could be completely off-screen.
            unsafe {
                let frame: CGRect = msg_send![&*entry.window, frame];
                let screens: Retained<AnyObject> = msg_send![objc2::class!(NSScreen), screens];
                let screen_count: usize = msg_send![&*screens, count];

                let mut on_screen = false;
                for i in 0..screen_count {
                    let screen: *const AnyObject = msg_send![&*screens, objectAtIndex: i];
                    let visible_frame: CGRect = msg_send![screen, visibleFrame];
                    if frame.origin.x >= visible_frame.origin.x - frame.size.width * 0.5
                        && frame.origin.x < visible_frame.origin.x + visible_frame.size.width
                        && frame.origin.y >= visible_frame.origin.y - frame.size.height * 0.5
                        && frame.origin.y < visible_frame.origin.y + visible_frame.size.height
                    {
                        on_screen = true;
                        break;
                    }
                }

                if !on_screen {
                    entry.window.center();
                }
            }

            // Apply deferred rounded corners on the final content view (after vibrancy/body setup)
            if entry.rounded {
                unsafe {
                    let content_view: *mut AnyObject = msg_send![&*entry.window, contentView];
                    if !content_view.is_null() {
                        let _: () = msg_send![content_view, setWantsLayer: true];
                        let layer: *mut AnyObject = msg_send![content_view, layer];
                        if !layer.is_null() {
                            let _: () = msg_send![layer, setCornerRadius: 12.0_f64];
                            let _: () = msg_send![layer, setMasksToBounds: true];
                        }
                    }
                }
            }

            crate::pointer::follow_moves(&entry.window);

            if policy.hides_main_window() {
                continue;
            }

            entry.window.makeKeyAndOrderFront(None);

            // Issue #1280 — apply initial window state. zoom: is the AppKit
            // "green button" maximize (respects dock + menu bar). The
            // toggleFullScreen: path enters native fullscreen on its own
            // Space. Both need the window to be key+ordered front, which is
            // why this runs here rather than in the setter.
            if !restored {
                unsafe {
                    match entry.window_state {
                        WindowState::Normal => {}
                        WindowState::Maximized => {
                            let _: () =
                                msg_send![&*entry.window, zoom: std::ptr::null::<AnyObject>()];
                        }
                        WindowState::Fullscreen => {
                            let style_mask: usize = msg_send![&*entry.window, styleMask];
                            // Native fullscreen needs Resizable in the style
                            // mask; transient borderless / non-resizable
                            // windows can't enter it cleanly.
                            let resizable = NSWindowStyleMask::Resizable.0 as usize;
                            if style_mask & resizable != 0 {
                                let _: () = msg_send![
                                    &*entry.window,
                                    toggleFullScreen: std::ptr::null::<AnyObject>()
                                ];
                            } else {
                                // Fallback: zoom() to maximize within the screen.
                                let _: () = msg_send![
                                    &*entry.window,
                                    zoom: std::ptr::null::<AnyObject>()
                                ];
                            }
                        }
                    }
                }
            }
        }
    });

    // Set up app delegate for file open events
    unsafe {
        let delegate = PerryAppDelegate::new();
        let _: () = msg_send![&*app, setDelegate: &*delegate];
        // Issue #583: register the kAEGetURL handler so legacy URL-launch
        // pathways (older Spotlight, AppleScript `open location`) reach the
        // same dispatch as the AppKit application:openURLs: surface.
        crate::deeplinks::install_apple_event_handler(&*delegate as *const _ as *const AnyObject);
        std::mem::forget(delegate);
    }

    // Also check process argv for files passed on command line
    let args: Vec<String> = std::env::args().collect();
    if args.len() > 1 {
        PENDING_OPEN_FILES.with(|files| {
            let mut files = files.borrow_mut();
            for arg in args.iter().skip(1) {
                if !arg.starts_with('-') {
                    files.push(arg.clone());
                }
            }
        });
    }

    // Activate the app (bring to front)
    #[allow(deprecated)]
    app.activateIgnoringOtherApps(true);

    // Set up a recurring timer pump to drive setTimeout/setInterval callbacks.
    // Without this, TypeScript timer-based loops (event polling, animation) never fire.
    // ~8ms interval (120Hz) ensures responsive callback delivery.
    unsafe {
        let target = PerryPumpTarget::new();
        let sel = Sel::register(c"pump:");
        let _: Retained<AnyObject> = msg_send![
            objc2::class!(NSTimer),
            scheduledTimerWithTimeInterval: 0.008f64,
            target: &*target,
            selector: sel,
            userInfo: std::ptr::null::<AnyObject>(),
            repeats: true
        ];
        // Keep the target alive for the duration of the app
        std::mem::forget(target);
    }

    perry_ui::geisterhand::install(Some(perry_ui::geisterhand::Reader {
        scroll_to: crate::widgets::scrollview::scroll_to,
        value: crate::widgets::read_value,
        frames: crate::widgets::frames,
    }));

    crate::display_link::install();
    install_test_mode_exit_timer();

    app.run();
}

/// If `PERRY_UI_TEST_MODE=1`, schedule an NSTimer that captures a screenshot
/// (when `PERRY_UI_SCREENSHOT_PATH` is set) and exits the process cleanly.
/// This lets doc-example programs be verified in CI without a human.
fn install_test_mode_exit_timer() {
    if !perry_ui::test_mode::is_test_mode() {
        return;
    }
    let delay_secs = perry_ui::test_mode::exit_delay_ms() as f64 / 1000.0;
    unsafe {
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
                let ptr = crate::screenshot::perry_ui_screenshot_capture(&mut len as *mut usize);
                if !ptr.is_null() && len > 0 {
                    perry_ui::test_mode::write_screenshot_bytes(&path, ptr, len);
                    unsafe { libc::free(ptr as *mut libc::c_void); }
                }
            }
            // process::exit bypasses applicationWillTerminate:, so fire
            // the user's onTerminate hook manually to mirror a real quit.
            invoke_terminate_callback();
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

// ============================================
// Keyboard Shortcuts
// ============================================

/// Set the application dock icon from a file path.
/// Stores the path; the icon is applied in app_run after activation policy is set.
pub fn app_set_icon(path_ptr: *const u8) {
    let path = unsafe { str_from_header(path_ptr) };
    if !path.is_empty() {
        PENDING_ICON_PATH.with(|p| {
            *p.borrow_mut() = Some(path.to_string());
        });
    }
}

/// Register a system-wide global hotkey that fires even when the app is in the background.
/// Also registers a local event monitor for when the app is focused.
/// `key_ptr` is a StringHeader pointer to the key character (e.g., "q").
/// `modifiers` is a bitfield: 1=Cmd, 2=Shift, 4=Option, 8=Control.
/// `callback` is a NaN-boxed closure pointer.
pub fn register_global_hotkey(key_ptr: *const u8, modifiers: f64, callback: f64) {
    let key_str = unsafe { str_from_header(key_ptr) };
    if key_str.is_empty() {
        return;
    }

    let mod_bits = modifiers as u64;
    let target_key = key_str.to_lowercase();

    // Map Perry modifier bits to NSEventModifierFlags raw values
    // Cmd = 1<<20, Shift = 1<<17, Option = 1<<19, Control = 1<<18
    let mut ns_mods: u64 = 0;
    if mod_bits & 1 != 0 {
        ns_mods |= 1 << 20;
    } // Cmd
    if mod_bits & 2 != 0 {
        ns_mods |= 1 << 17;
    } // Shift
    if mod_bits & 4 != 0 {
        ns_mods |= 1 << 19;
    } // Option
    if mod_bits & 8 != 0 {
        ns_mods |= 1 << 18;
    } // Control

    /// The modifiers a hotkey can ask for. Caps Lock or Fn does not stop it.
    const MODIFIERS: u64 = 0xF << 17;
    const KEY_DOWN_MASK: u64 = 1 << 10;

    let callback = HeldCallback::new(callback);
    let pressed = move |event: *const AnyObject| unsafe {
        let key: Option<Retained<NSString>> = msg_send![event, charactersIgnoringModifiers];
        let flags: u64 = msg_send![event, modifierFlags];
        let is_key = key.is_some_and(|key| key.to_string().to_lowercase() == target_key);
        if is_key && flags & MODIFIERS == ns_mods {
            callback.call("global hotkey", None);
        }
    };
    // One monitor hears the keys of the other apps, and one those of this app.
    let others = block2::RcBlock::new(pressed.clone());
    let own = block2::RcBlock::new(move |event: *const AnyObject| {
        pressed(event);
        event
    });
    // AppKit copies a block, and a monitor runs until it is removed.
    unsafe {
        let _: Option<Retained<AnyObject>> = msg_send![
            objc2::class!(NSEvent),
            addGlobalMonitorForEventsMatchingMask: KEY_DOWN_MASK,
            handler: &*others
        ];
        let _: Option<Retained<AnyObject>> = msg_send![
            objc2::class!(NSEvent),
            addLocalMonitorForEventsMatchingMask: KEY_DOWN_MASK,
            handler: &*own
        ];
    }
}

/// Add a keyboard shortcut to the app menu.
/// `key_ptr` is a StringHeader pointer to the key character (e.g., "s" for Cmd+S).
/// `modifiers` is a bitfield: 1=Cmd, 2=Shift, 4=Option, 8=Control.
/// `callback` is a NaN-boxed closure pointer.
///
/// If the menu bar doesn't exist yet (called before `app_run`), the shortcut
/// is buffered and will be installed once the menu is created.
pub fn add_keyboard_shortcut(key_ptr: *const u8, modifiers: f64, callback: f64) {
    let mtm = MainThreadMarker::new().expect("perry/ui must run on the main thread");
    let app = NSApplication::sharedApplication(mtm);

    // If the menu bar exists, install immediately; otherwise buffer for later.
    let key = unsafe { str_from_header(key_ptr) }.to_string();
    let callback = HeldCallback::new(callback);
    let has_menu = app.mainMenu().is_some();
    if has_menu {
        install_keyboard_shortcut(&key, modifiers, callback, mtm);
    } else {
        PENDING_SHORTCUTS.with(|ps| {
            ps.borrow_mut().push(PendingShortcut {
                key,
                modifiers,
                callback,
            });
        });
    }
}

/// Install a single keyboard shortcut into the existing app menu.
fn install_keyboard_shortcut(
    key_str: &str,
    modifiers: f64,
    callback: HeldCallback,
    mtm: MainThreadMarker,
) {
    let app = NSApplication::sharedApplication(mtm);

    unsafe {
        let ns_key = NSString::from_str(&key_str);
        let title = NSString::from_str(&format!("Shortcut {}", key_str));
        let item = NSMenuItem::initWithTitle_action_keyEquivalent(
            NSMenuItem::alloc(mtm),
            &title,
            None,
            &ns_key,
        );

        // Build modifier flags
        let mod_bits = modifiers as u64;
        let mut flags = NSEventModifierFlags::empty();
        if mod_bits & 1 != 0 {
            flags |= NSEventModifierFlags::Command;
        }
        if mod_bits & 2 != 0 {
            flags |= NSEventModifierFlags::Shift;
        }
        if mod_bits & 4 != 0 {
            flags |= NSEventModifierFlags::Option;
        }
        if mod_bits & 8 != 0 {
            flags |= NSEventModifierFlags::Control;
        }
        item.setKeyEquivalentModifierMask(flags);

        on_action(&item, move |_| callback.call("keyboard shortcut", None));

        // Add to the app menu (first menu item's submenu)
        if let Some(main_menu) = app.mainMenu() {
            if main_menu.numberOfItems() > 0 {
                if let Some(app_menu_item) = main_menu.itemAtIndex(0) {
                    if let Some(submenu) = app_menu_item.submenu() {
                        submenu.addItem(&item);
                    }
                }
            }
        }
    }
}

/// Flush any keyboard shortcuts that were registered before the menu bar existed.
fn flush_pending_shortcuts(mtm: MainThreadMarker) {
    flush_pending_shortcuts_inner(mtm);
}

/// Public entry point for flushing pending shortcuts (called from menu::menubar_attach).
pub fn flush_pending_shortcuts_pub(mtm: MainThreadMarker) {
    flush_pending_shortcuts_inner(mtm);
}

fn flush_pending_shortcuts_inner(mtm: MainThreadMarker) {
    PENDING_SHORTCUTS.with(|ps| {
        let pending: Vec<PendingShortcut> = ps.borrow_mut().drain(..).collect();
        for shortcut in pending {
            install_keyboard_shortcut(&shortcut.key, shortcut.modifiers, shortcut.callback, mtm);
        }
    });
}

unsafe extern "C" {
    fn js_promise_run_microtasks() -> i32;
    fn js_callback_timer_tick() -> i32;
    fn js_interval_timer_tick() -> i32;
}

// ============================================
// Timer Pump — drives setTimeout/setInterval callbacks
// ============================================

// Separate target class for the run loop pump timer.
// Calls timer tick functions from perry-runtime (always linked) and optionally
// runs the stdlib pump (registered at init if perry-stdlib is linked).
pub struct PerryPumpTargetIvars;

define_class!(
    #[unsafe(super(NSObject))]
    #[name = "PerryPumpTarget"]
    #[ivars = PerryPumpTargetIvars]
    pub struct PerryPumpTarget;

    impl PerryPumpTarget {
        #[unsafe(method(pump:))]
        fn pump(&self, _sender: &AnyObject) {
            crate::catch_callback_panic("pump", std::panic::AssertUnwindSafe(|| {
                unsafe extern "C" {
                    fn js_run_stdlib_pump();
                    fn js_loop_turn_nonblocking();
                    // perry-runtime's embedder GC stepper: spends up to
                    // `budget_us` advancing an ACTIVE budgeted collection
                    // in bounded work units; a cheap status probe when no
                    // cycle is active (out=null is allowed).
                    fn js_gc_step_us(budget_us: u64, out: *mut u8) -> u32;
                }
                unsafe {
                    js_callback_timer_tick();
                    js_interval_timer_tick();
                    // Resumes the `onFrame` display link, or ticks frames
                    // itself while there is none.
                    crate::display_link::pump();
                    js_promise_run_microtasks();
                    // Turn this agent's turnloop once (non-blocking). Since the
                    // tokio removal, fetch / node:net / node:http complete on
                    // NET_* completions that only a loop turn collects. A CLI
                    // program turns it in `js_wait_for_event`; a UI app never
                    // calls that, so without this no network I/O ever finishes
                    // and `await fetch(...)` hangs forever.
                    {
                        unsafe extern "C" { fn js_loop_settle_once(); }
                        js_loop_settle_once();
                    }
                    // Process deferred promise resolutions from perry-stdlib tokio workers.
                    // No-op if perry-stdlib is not linked (function pointer not registered).
                    js_run_stdlib_pump();
                    // Turn this thread's turnloop: fetch / node:http progress only on a turn.
                    js_loop_turn_nonblocking();
                    // #6183 (2026-07-09 GC audit): spend a bounded idle
                    // budget on any active budgeted GC cycle at the pump
                    // boundary — the JS stack is fully unwound here, so
                    // this is a precise-root safepoint. 2 ms of the ~8 ms
                    // tick drains collection debt in slices instead of
                    // letting an alloc-point collection land unbounded on
                    // this (main/UI) thread mid-gesture.
                    js_gc_step_us(2_000, std::ptr::null_mut());
                    perry_ui::geisterhand::pump();
                }
            }));
        }
    }
);

impl PerryPumpTarget {
    fn new() -> Retained<Self> {
        let this = Self::alloc().set_ivars(PerryPumpTargetIvars);
        unsafe { msg_send![super(this), init] }
    }
}

// ============================================
// Application Delegate — handles file open events
// ============================================

pub struct PerryAppDelegateIvars;

define_class!(
    #[unsafe(super(NSObject))]
    #[name = "PerryAppDelegate"]
    #[ivars = PerryAppDelegateIvars]
    pub struct PerryAppDelegate;

    impl PerryAppDelegate {
        #[unsafe(method(applicationShouldTerminateAfterLastWindowClosed:))]
        fn application_should_terminate_after_last_window_closed(
            &self,
            _app: &NSApplication,
        ) -> bool {
            QUIT_ON_LAST_WINDOW_CLOSE.with(std::cell::Cell::get)
        }

        #[unsafe(method(application:openFile:))]
        fn application_open_file(&self, _app: &AnyObject, filename: &NSString) -> bool {
            let path = filename.to_string();
            PENDING_OPEN_FILES.with(|files| {
                files.borrow_mut().push(path);
            });
            true
        }

        /// Called when the user clicks the dock icon. Re-show the main window
        /// if no windows are visible (required by macOS App Store guidelines).
        #[unsafe(method(applicationShouldHandleReopen:hasVisibleWindows:))]
        fn application_should_handle_reopen(&self, _app: &AnyObject, has_visible_windows: bool) -> bool {
            if !has_visible_windows {
                if let Some(window) = main_window() {
                    window.makeKeyAndOrderFront(None);
                }
            }
            true
        }

        /// Action handler for the "Show Main Window" menu item.
        #[unsafe(method(perryShowMainWindow:))]
        fn perry_show_main_window(&self, _sender: &AnyObject) {
            if let Some(window) = main_window() {
                window.makeKeyAndOrderFront(None);
            }
        }

        /// Called by NSApplication just before the app exits. Invokes the
        /// user's `onTerminate` callback (if registered) so state/DB cleanup
        /// can run.
        #[unsafe(method(applicationWillTerminate:))]
        fn application_will_terminate(&self, _notification: &AnyObject) {
            invoke_terminate_callback();
        }

        /// Called when the app becomes the frontmost app (launch, dock click,
        /// cmd-tab). Invokes the user's `onActivate` callback if registered.
        #[unsafe(method(applicationDidBecomeActive:))]
        fn application_did_become_active(&self, _notification: &AnyObject) {
            invoke_activate_callback();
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
                perry_ui_apple::system::notifications::dispatch_device_token(
                    device_token as *const _ as *mut AnyObject,
                );
            }
        }

        /// APNs rejected the registration (missing entitlement, network
        /// error, …). Logged to stderr.
        #[unsafe(method(application:didFailToRegisterForRemoteNotificationsWithError:))]
        fn did_fail_to_register_for_remote_notifications(
            &self,
            _app: &AnyObject,
            error: &AnyObject,
        ) {
            unsafe {
                perry_ui_apple::system::notifications::dispatch_registration_failure(
                    error as *const _ as *mut AnyObject,
                );
            }
        }

        /// Foreground remote-notification payload. Background delivery is
        /// issue #98 (needs `fetchCompletionHandler:` variant).
        #[unsafe(method(application:didReceiveRemoteNotification:))]
        fn did_receive_remote_notification(
            &self,
            _app: &AnyObject,
            user_info: &AnyObject,
        ) {
            unsafe {
                perry_ui_apple::system::notifications::dispatch_remote_payload(
                    user_info as *const _ as *mut AnyObject,
                );
            }
        }

        /// Issue #583: AppKit URL delivery. AppKit calls this on launch
        /// (cold-start) and while the app is running (foreground). The
        /// dispatch helper inspects `mark_launched` to label the source.
        #[unsafe(method(application:openURLs:))]
        fn application_open_urls(&self, _app: &AnyObject, urls: &AnyObject) {
            unsafe {
                crate::deeplinks::dispatch_open_urls(urls as *const AnyObject);
            }
        }

        /// Issue #583: legacy `kAEGetURL` Apple Event. Some launchers
        /// (older Spotlight, AppleScript `open location`) deliver custom
        /// schemes through this surface instead of the AppKit method.
        #[unsafe(method(apple_event_get_url:withReplyEvent:))]
        fn apple_event_get_url(&self, event: &AnyObject, _reply: &AnyObject) {
            unsafe {
                crate::deeplinks::dispatch_apple_event_url(event as *const AnyObject);
            }
        }

        /// Issue #583: NSApplication finished launching — flip the
        /// cold-start gate. Subsequent URL deliveries get
        /// `source = "foreground"`.
        #[unsafe(method(applicationDidFinishLaunching:))]
        fn application_did_finish_launching(&self, _notification: &AnyObject) {
            crate::deeplinks::mark_launched();
        }
    }
);

fn invoke_terminate_callback() {
    if let Some(callback) = ON_TERMINATE_CALLBACK.with_borrow(Clone::clone) {
        callback.call("onTerminate", None);
    }
}

fn invoke_activate_callback() {
    if let Some(callback) = ON_ACTIVATE_CALLBACK.with_borrow(Clone::clone) {
        callback.call("onActivate", None);
    }
}

impl PerryAppDelegate {
    fn new() -> Retained<Self> {
        let this = Self::alloc().set_ivars(PerryAppDelegateIvars);
        unsafe { msg_send![super(this), init] }
    }
}

/// Poll for pending open-file requests. Returns the next file path or empty string.
pub fn poll_open_file() -> String {
    PENDING_OPEN_FILES.with(|files| {
        let mut files = files.borrow_mut();
        if files.is_empty() {
            String::new()
        } else {
            files.remove(0)
        }
    })
}

// ============================================
// Lifecycle Hooks
// ============================================

/// Register an onTerminate callback.
pub fn on_terminate(callback: f64) {
    ON_TERMINATE_CALLBACK.set(Some(HeldCallback::new(callback)));
}

/// Register an onActivate callback.
pub fn on_activate(callback: f64) {
    ON_ACTIVATE_CALLBACK.set(Some(HeldCallback::new(callback)));
}

// ============================================
// App Icon Retrieval
// ============================================

/// Get the icon for a file/application at the given path, returned as an NSImageView widget handle.
/// Uses NSWorkspace.iconForFile: to retrieve the system icon.
///
/// Safe to call during UI callbacks — wrapped in an autorelease pool and retains all
/// intermediate objects to prevent use-after-free during AppKit event dispatch.
pub fn get_app_icon(path_ptr: *const u8) -> i64 {
    let path = unsafe { str_from_header(path_ptr) };
    if path.is_empty() {
        return 0;
    }

    // Wrap in autorelease pool — required when called during callbacks where
    // AppKit may not have an active pool (e.g. TextField onChange).
    objc2::rc::autoreleasepool(|_pool| {
        unsafe {
            let ns_path = NSString::from_str(&path);

            // NSWorkspace.sharedWorkspace is a singleton — always valid on the main thread.
            let workspace: *const AnyObject =
                msg_send![objc2::class!(NSWorkspace), sharedWorkspace];
            if workspace.is_null() {
                return 0;
            }

            // iconForFile: returns an autoreleased NSImage.
            // Retain it immediately so it survives pool drain.
            let icon_raw: *const AnyObject = msg_send![
                workspace, iconForFile: &*ns_path
            ];
            if icon_raw.is_null() {
                return 0;
            }
            let icon: Retained<AnyObject> = match Retained::retain(icon_raw as *mut AnyObject) {
                Some(r) => r,
                None => return 0,
            };

            // Set icon size to 32x32 (reasonable default)
            let size = CGSize::new(32.0, 32.0);
            let _: () = msg_send![&*icon, setSize: size];

            // Create an NSImageView with the retained icon
            let image_view: Retained<AnyObject> = msg_send![
                objc2::class!(NSImageView), imageViewWithImage: &*icon
            ];

            // Set a default frame size
            let frame_size = CGSize::new(32.0, 32.0);
            let _: () = msg_send![&*image_view, setFrameSize: frame_size];

            // Cast to NSView and register as widget
            let view: Retained<objc2_app_kit::NSView> = Retained::cast_unchecked(image_view);
            widgets::register_widget(view)
        }
    })
}
