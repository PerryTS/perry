//! UIKit drag & drop (issue #4773) for iOS and visionOS.
//!
//! Widget-level drag/drop setters that attach behavior to an existing widget
//! handle. Unlike AppKit, UIKit lets any `UIView` host drag/drop via
//! `addInteraction:` — no subclassing/swizzling. We create a shared
//! `UIDragInteraction` / `UIDropInteraction` delegate (one singleton each), add the
//! matching interaction to the target view, and find its callbacks in
//! `perry_ui::drag_drop` by the address of the view.
//!
//! Drop destination: the drop delegate advertises a copy operation and, on
//! `performDrop`, loads `NSString` (→ `text`) and `NSURL` (file URLs → `files`,
//! web URLs → `urls`) from the session via `loadObjectsOfClass:` and invokes
//! the callback with a `{ text?, files?, urls? }` object.
//!
//! Drag source: the drag delegate returns `UIDragItem`s built from
//! `NSItemProvider`s wrapping whichever `widgetSetDrag*` provider strings are
//! registered (text → `NSString`, file → file `NSURL`, url → web `NSURL`).
//!
//! NOTE: compile-checked for `aarch64-apple-ios` but not behaviorally verified
//! (drag gestures require a device/simulator session).

use crate::callbacks::action::when_gone;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject};
use objc2::{AnyThread, class, define_class, msg_send};
use objc2_foundation::{NSArray, NSString};
use perry_ui::callback::Callback;
use perry_ui::drag_drop::{self, Dropped, Offer};
use std::cell::RefCell;
use std::rc::Rc;

// UIDropOperationCopy = 2.
const UI_DROP_OPERATION_COPY: isize = 2;

/// The address of the view of an interaction finds its callbacks.
unsafe fn interaction_view_key(interaction: *mut AnyObject) -> i64 {
    let view: *mut AnyObject = msg_send![interaction, view];
    view as i64
}

// --- drop delegate -----------------------------------------------------------

/// None: the callbacks are in `perry_ui::drag_drop`.
pub struct DragDropIvars;

define_class!(
    #[unsafe(super(NSObject))]
    #[name = "PerryDropDelegate"]
    #[ivars = DragDropIvars]
    pub struct PerryDropDelegate;

    impl PerryDropDelegate {
        #[unsafe(method(dropInteraction:canHandleSession:))]
        fn can_handle(&self, interaction: *mut AnyObject, _session: *mut AnyObject) -> bool {
            let key = unsafe { interaction_view_key(interaction) };
            drag_drop::accepted(key).is_some()
        }

        #[unsafe(method(dropInteraction:sessionDidUpdate:))]
        fn session_did_update(
            &self,
            _interaction: *mut AnyObject,
            _session: *mut AnyObject,
        ) -> *mut AnyObject {
            // UIDropProposal(dropOperation: .copy), returned +0 (autoreleased).
            unsafe {
                let alloc: *mut AnyObject = msg_send![class!(UIDropProposal), alloc];
                let proposal: *mut AnyObject =
                    msg_send![alloc, initWithDropOperation: UI_DROP_OPERATION_COPY];
                match Retained::from_raw(proposal) {
                    Some(p) => Retained::autorelease_return(p),
                    None => std::ptr::null_mut(),
                }
            }
        }

        #[unsafe(method(dropInteraction:performDrop:))]
        fn perform_drop(&self, interaction: *mut AnyObject, session: *mut AnyObject) {
            unsafe { perform_drop_impl(interaction, session) };
        }
    }
);

impl PerryDropDelegate {
    fn new() -> Retained<Self> {
        let this = Self::alloc().set_ivars(DragDropIvars);
        unsafe { msg_send![super(this), init] }
    }
}

unsafe fn perform_drop_impl(interaction: *mut AnyObject, session: *mut AnyObject) {
    let key = interaction_view_key(interaction);
    let Some(callback) = drag_drop::accepted(key) else {
        return;
    };

    // Accumulate the two async loads (strings, urls); fire the JS callback when
    // both have completed.
    struct Accum {
        dropped: Dropped,
        pending: u8,
        callback: Callback,
    }
    let accum = Rc::new(RefCell::new(Accum {
        dropped: Dropped::default(),
        pending: 2,
        callback,
    }));

    unsafe fn finish(accum: &Rc<RefCell<Accum>>) {
        let mut a = accum.borrow_mut();
        a.pending -= 1;
        if a.pending != 0 {
            return;
        }
        let (dropped, callback) = (std::mem::take(&mut a.dropped), a.callback.clone());
        drop(a);
        callback.call(|| dropped.to_js());
    }

    // text
    let a_text = accum.clone();
    let block_text = block2::RcBlock::new(move |objs: *mut AnyObject| {
        if !objs.is_null() {
            let count: usize = unsafe { msg_send![objs, count] };
            if count > 0 {
                let s: *mut NSString = unsafe { msg_send![objs, objectAtIndex: 0usize] };
                if !s.is_null() {
                    a_text.borrow_mut().dropped.text = Some(unsafe { (*s).to_string() });
                }
            }
        }
        unsafe { finish(&a_text) };
    });
    let _: *mut AnyObject =
        msg_send![session, loadObjectsOfClass: class!(NSString), completion: &*block_text];

    // urls (classified into file paths vs web urls)
    let a_url = accum.clone();
    let block_url = block2::RcBlock::new(move |objs: *mut AnyObject| {
        if !objs.is_null() {
            let count: usize = unsafe { msg_send![objs, count] };
            for i in 0..count {
                let url: *mut AnyObject = unsafe { msg_send![objs, objectAtIndex: i] };
                if url.is_null() {
                    continue;
                }
                let is_file: bool = unsafe { msg_send![url, isFileURL] };
                let s: *mut NSString = if is_file {
                    unsafe { msg_send![url, path] }
                } else {
                    unsafe { msg_send![url, absoluteString] }
                };
                if !s.is_null() {
                    let rs = unsafe { (*s).to_string() };
                    if is_file {
                        a_url.borrow_mut().dropped.files.push(rs);
                    } else {
                        a_url.borrow_mut().dropped.urls.push(rs);
                    }
                }
            }
        }
        unsafe { finish(&a_url) };
    });
    let _: *mut AnyObject =
        msg_send![session, loadObjectsOfClass: class!(NSURL), completion: &*block_url];
}

// --- drag delegate -----------------------------------------------------------

define_class!(
    #[unsafe(super(NSObject))]
    #[name = "PerryDragDelegate"]
    #[ivars = DragDropIvars]
    pub struct PerryDragDelegate;

    impl PerryDragDelegate {
        #[unsafe(method(dragInteraction:itemsForBeginningSession:))]
        fn items_for_session(
            &self,
            interaction: *mut AnyObject,
            _session: *mut AnyObject,
        ) -> *mut NSArray {
            // Returned +0 (autoreleased).
            unsafe { Retained::autorelease_return(drag_items_impl(interaction)) }
        }
    }
);

impl PerryDragDelegate {
    fn new() -> Retained<Self> {
        let this = Self::alloc().set_ivars(DragDropIvars);
        unsafe { msg_send![super(this), init] }
    }
}

unsafe fn drag_items_impl(interaction: *mut AnyObject) -> Retained<NSArray> {
    let key = interaction_view_key(interaction);
    let mut items: Vec<Retained<AnyObject>> = Vec::new();

    let mut add_item = |obj: *mut AnyObject| {
        if obj.is_null() {
            return;
        }
        let provider: *mut AnyObject = msg_send![class!(NSItemProvider), alloc];
        let provider: *mut AnyObject = msg_send![provider, initWithObject: obj];
        // Adopt the +1 from `initWithObject:`; UIDragItem retains it, so the
        // provider is released back to that retain when `_provider` drops.
        let _provider: Option<Retained<AnyObject>> = Retained::from_raw(provider);
        let item: *mut AnyObject = msg_send![class!(UIDragItem), alloc];
        let item: *mut AnyObject = msg_send![item, initWithItemProvider: provider];
        // Adopt the +1 from `initWithItemProvider:`.
        if let Some(retained) = Retained::from_raw(item) {
            items.push(retained);
        }
    };

    let dragged = drag_drop::dragged(key).unwrap_or_default();
    if let Some(text) = dragged.text {
        let text = NSString::from_str(&text);
        add_item(Retained::as_ptr(&text) as *mut AnyObject);
    }
    if let Some(path) = dragged.file {
        add_item(msg_send![class!(NSURL), fileURLWithPath: &*NSString::from_str(&path)]);
    }
    if let Some(url) = dragged.url {
        add_item(msg_send![class!(NSURL), URLWithString: &*NSString::from_str(&url)]);
    }

    let refs: Vec<&AnyObject> = items.iter().map(|r| &**r).collect();
    NSArray::from_slice(&refs)
}

// --- shared singletons + view helpers ----------------------------------------

thread_local! {
    static DROP_DELEGATE: RefCell<Option<Retained<PerryDropDelegate>>> = const { RefCell::new(None) };
    static DRAG_DELEGATE: RefCell<Option<Retained<PerryDragDelegate>>> = const { RefCell::new(None) };
}

fn view_ptr(handle: i64) -> Option<*mut AnyObject> {
    let view = crate::uikit::get_widget(handle)?;
    Some(Retained::as_ptr(&view) as *mut AnyObject)
}

perry_ui::export_drag_drop!(crate::input::drag_drop);

/// The registry knows a view by its address, which a later view can get.
fn release_with(view: *mut AnyObject) {
    when_gone(unsafe { &*view }, move || drag_drop::release(view as i64));
}

pub fn on_drop(widget: i64, callback: f64) {
    let Some(view) = view_ptr(widget) else { return };
    if !drag_drop::accept(view as i64, callback) {
        return;
    }
    release_with(view);
    let delegate = DROP_DELEGATE
        .with_borrow_mut(|delegate| delegate.get_or_insert_with(PerryDropDelegate::new).clone());
    unsafe {
        let interaction: Retained<AnyObject> =
            msg_send![msg_send![class!(UIDropInteraction), alloc], initWithDelegate: &*delegate];
        let _: () = msg_send![view, addInteraction: &*interaction];
        // Labels and images ignore touches by default.
        let _: () = msg_send![view, setUserInteractionEnabled: true];
    }
}

pub fn offer(widget: i64, offer: Offer, provider: f64) {
    let Some(view) = view_ptr(widget) else { return };
    if !drag_drop::offer(view as i64, offer, provider) {
        return;
    }
    release_with(view);
    let delegate = DRAG_DELEGATE
        .with_borrow_mut(|delegate| delegate.get_or_insert_with(PerryDragDelegate::new).clone());
    unsafe {
        let interaction: Retained<AnyObject> =
            msg_send![msg_send![class!(UIDragInteraction), alloc], initWithDelegate: &*delegate];
        let _: () = msg_send![view, addInteraction: &*interaction];
        let _: () = msg_send![view, setUserInteractionEnabled: true];
        // On an iPhone it is off by default.
        let _: () = msg_send![&*interaction, setEnabled: true];
    }
}
