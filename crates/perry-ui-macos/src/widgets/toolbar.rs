//! Toolbars: an `NSToolbar` whose items are buttons with a text.

use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::{define_class, msg_send, DefinedClass, MainThreadOnly};
use objc2_app_kit::{NSToolbar, NSToolbarDelegate, NSToolbarDisplayMode, NSToolbarItem, NSWindow};
use objc2_foundation::{MainThreadMarker, NSArray, NSObject, NSObjectProtocol, NSString};
use perry_ffi::copy_string_from_raw as str_from_header;
use perry_ui::callback::Callback;
use perry_ui::slots::Slots;
use perry_ui_apple::callbacks::action::on_action;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

define_class!(
    /// AppKit asks it for the items of a toolbar when a window gets the toolbar.
    #[unsafe(super(NSObject))]
    #[name = "PerryToolbarItems"]
    #[thread_kind = MainThreadOnly]
    #[ivars = RefCell<Vec<Retained<NSToolbarItem>>>]
    struct Items;

    unsafe impl NSObjectProtocol for Items {}

    unsafe impl NSToolbarDelegate for Items {
        #[unsafe(method_id(toolbar:itemForItemIdentifier:willBeInsertedIntoToolbar:))]
        fn item(
            &self,
            _toolbar: &NSToolbar,
            identifier: &NSString,
            _inserted: bool,
        ) -> Option<Retained<NSToolbarItem>> {
            let items = self.ivars().borrow();
            items
                .iter()
                .find(|item| &*item.itemIdentifier() == identifier)
                .cloned()
        }

        #[unsafe(method_id(toolbarDefaultItemIdentifiers:))]
        fn default_identifiers(&self, _toolbar: &NSToolbar) -> Retained<NSArray<NSString>> {
            self.identifiers()
        }

        #[unsafe(method_id(toolbarAllowedItemIdentifiers:))]
        fn allowed_identifiers(&self, _toolbar: &NSToolbar) -> Retained<NSArray<NSString>> {
            self.identifiers()
        }
    }
);

impl Items {
    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(RefCell::default());
        unsafe { msg_send![super(this), init] }
    }

    fn identifiers(&self) -> Retained<NSArray<NSString>> {
        let items = self.ivars().borrow();
        let identifiers: Vec<_> = items.iter().map(|item| item.itemIdentifier()).collect();
        NSArray::from_retained_slice(&identifiers)
    }
}

#[derive(Clone)]
struct Toolbar {
    native: Retained<NSToolbar>,
    /// `NSToolbar` does not keep its delegate alive.
    items: Retained<Items>,
    /// Whether a window had it. Only then AppKit has asked for the items.
    shown: Rc<Cell<bool>>,
}

thread_local! {
    static TOOLBARS: RefCell<Slots<Toolbar>> = const { RefCell::new(Slots::new()) };
    /// For the window of the app, when the program has not made it yet.
    static WAITING: RefCell<Option<Toolbar>> = const { RefCell::new(None) };
}

/// Out of the borrow, because AppKit can call the program.
fn get(toolbar: i64) -> Option<Toolbar> {
    TOOLBARS.with_borrow(|toolbars| toolbars.get(toolbar).cloned())
}

fn main_thread() -> MainThreadMarker {
    MainThreadMarker::new().expect("perry/ui must run on the main thread")
}

pub fn create() -> i64 {
    let mtm = main_thread();
    let items = Items::new(mtm);
    // AppKit keeps toolbars with the same identifier in sync.
    let identifier = NSString::from_str(&format!("PerryToolbar{:p}", &*items));
    let native = NSToolbar::initWithIdentifier(NSToolbar::alloc(mtm), &identifier);
    native.setDelegate(Some(ProtocolObject::from_ref(&*items)));
    // The button shows the label. Below it, AppKit would write it again.
    native.setDisplayMode(NSToolbarDisplayMode::IconOnly);
    TOOLBARS.with_borrow_mut(|toolbars| {
        toolbars.insert(Toolbar {
            native,
            items,
            shown: Rc::default(),
        })
    })
}

pub fn add_item(toolbar: i64, label: *const u8, callback: f64) {
    let Some(Toolbar {
        native,
        items,
        shown,
    }) = get(toolbar)
    else {
        return;
    };
    let index = items.ivars().borrow().len();
    let identifier = NSString::from_str(&format!("item{index}"));
    let item =
        NSToolbarItem::initWithItemIdentifier(NSToolbarItem::alloc(main_thread()), &identifier);
    let label = NSString::from_str(&unsafe { str_from_header(label) });
    item.setTitle(&label);
    item.setLabel(&label);
    item.setBordered(true);
    let clicked = Callback::new(callback);
    // SAFETY: an `NSToolbarItem` has a target and an action.
    unsafe { on_action(&item, move |_| clicked.run()) };
    items.ivars().borrow_mut().push(item);

    if shown.get() {
        native.insertItemWithItemIdentifier_atIndex(&identifier, index as isize);
    }
}

impl Toolbar {
    fn show_in(&self, window: &NSWindow) {
        window.setToolbar(Some(&self.native));
        self.shown.set(true);
    }
}

pub fn attach(toolbar: i64, window: Option<i64>) {
    let Some(toolbar) = get(toolbar) else {
        return;
    };
    let window = match window {
        Some(window) => crate::window::get(window),
        None => crate::app::main_window(),
    };
    // The last call decides, also when the window of the app does not exist yet.
    WAITING.with_borrow_mut(|waiting| waiting.take_if(|waiting| waiting.native == toolbar.native));
    match window {
        Some(window) => toolbar.show_in(&window),
        None => WAITING.set(Some(toolbar)),
    }
}

/// Give the window of the app the toolbar that waits for it.
pub(crate) fn attach_waiting(window: &NSWindow) {
    if let Some(toolbar) = WAITING.take() {
        toolbar.show_in(window);
    }
}
