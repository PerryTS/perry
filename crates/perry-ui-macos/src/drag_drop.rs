//! macOS AppKit drag & drop (issue #4773).
//!
//! Widget-level drag/drop setters that attach behavior to an existing widget
//! handle. AppKit dragging-destination/source messages must be implemented by
//! the view's class, so we add them to the *specific* view instance via
//! KVO-style isa-swizzling: the first time `widgetOnDrop` / `widgetSetDrag*` is
//! called on a view, we look up (or create) a dynamic subclass of the view's
//! current class — `PerryDragDrop_<ClassName>` — that implements the dragging
//! methods, then `object_setClass` the instance to it. The subclass inherits
//! all original behavior (so an `NSButton` stays a button) and the added
//! methods find the callbacks in `perry_ui::drag_drop` by the address of the view. This is order-independent
//! and works regardless of where the widget sits in the view hierarchy.
//!
//! Drop destination: `draggingEntered:`/`draggingUpdated:` advertise a copy
//! operation, `performDragOperation:` reads `NSPasteboard` for
//! `public.utf8-plain-text` / `public.file-url` / `public.url`, builds a
//! `{ text?, files?, urls? }` object, and invokes the callback.
//!
//! Drag source: `mouseDown:` starts an `NSDraggingSession` whose
//! `NSPasteboardItem` is populated from whichever `widgetSetDrag*` providers
//! were registered; `draggingSession:sourceOperationMaskForDraggingContext:`
//! advertises copy. When no provider is set, `mouseDown:` forwards to the
//! original class's implementation so interactive controls keep working.

use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, Bool, ClassBuilder, Imp, Sel};
use objc2::{class, msg_send, sel};
use objc2_app_kit::NSView;
use objc2_core_foundation::CGRect;
use objc2_foundation::{NSArray, NSString};
use perry_ui::drag_drop::{self, Dragged, Dropped, Offer};
use perry_ui_apple::callbacks::action::when_gone;
use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::CString;

// NSDragOperation bits (NSDragOperationCopy = 1).
const NS_DRAG_OPERATION_NONE: usize = 0;
const NS_DRAG_OPERATION_COPY: usize = 1;

const UTI_TEXT: &str = "public.utf8-plain-text";
const UTI_FILE_URL: &str = "public.file-url";
const UTI_URL: &str = "public.url";

thread_local! {
    /// Original `mouseDown:` IMP per dynamic subclass pointer, for forwarding
    /// when the view is not (also) a drag source.
    static ORIG_MOUSEDOWN: RefCell<HashMap<usize, Imp>> = RefCell::new(HashMap::new());
}

// --- dynamic subclass management ---------------------------------------------

/// Look up or build the `PerryDragDrop_<orig>` subclass and isa-swizzle `view`
/// to it (idempotent).
unsafe fn ensure_swizzled(view: *mut AnyObject) {
    let cls = (*view).class();
    if drag_drop_class(cls).is_some() {
        return; // already swizzled
    }
    let sub = get_or_create_subclass(cls);
    objc2::ffi::object_setClass(view, sub as *const AnyClass as *mut AnyClass);
}

// Padding can add a subclass above ours. Find the class that owns our
// methods instead of wrapping it twice or losing mouseDown forwarding.
fn drag_drop_class(mut cls: &'static AnyClass) -> Option<&'static AnyClass> {
    loop {
        if cls.name().to_bytes().starts_with(b"PerryDragDrop_") {
            return Some(cls);
        }
        cls = cls.superclass()?;
    }
}

unsafe fn get_or_create_subclass(orig: &AnyClass) -> &'static AnyClass {
    let sub_name = format!("PerryDragDrop_{}", orig.name().to_str().unwrap_or("View"));
    let c_name = CString::new(sub_name).unwrap();
    if let Some(existing) = AnyClass::get(&c_name) {
        return existing;
    }
    let mut builder =
        ClassBuilder::new(&c_name, orig).expect("PerryDragDrop subclass name unexpectedly taken");

    // Destination protocol.
    builder.add_method(
        sel!(draggingEntered:),
        dragging_op as extern "C-unwind" fn(*mut AnyObject, Sel, *mut AnyObject) -> usize,
    );
    builder.add_method(
        sel!(draggingUpdated:),
        dragging_op as extern "C-unwind" fn(*mut AnyObject, Sel, *mut AnyObject) -> usize,
    );
    builder.add_method(
        sel!(prepareForDragOperation:),
        prepare_for_drag as extern "C-unwind" fn(*mut AnyObject, Sel, *mut AnyObject) -> Bool,
    );
    builder.add_method(
        sel!(performDragOperation:),
        perform_drag as extern "C-unwind" fn(*mut AnyObject, Sel, *mut AnyObject) -> Bool,
    );

    // Source protocol.
    builder.add_method(
        sel!(draggingSession:sourceOperationMaskForDraggingContext:),
        source_op_mask as extern "C-unwind" fn(*mut AnyObject, Sel, *mut AnyObject, usize) -> usize,
    );
    builder.add_method(
        sel!(mouseDown:),
        mouse_down as extern "C-unwind" fn(*mut AnyObject, Sel, *mut AnyObject),
    );

    let sub = builder.register();

    // Remember the original mouseDown IMP so non-source views can forward.
    if let Some(method) = orig.instance_method(sel!(mouseDown:)) {
        let imp = method.implementation();
        ORIG_MOUSEDOWN.with(|m| {
            m.borrow_mut().insert(sub as *const AnyClass as usize, imp);
        });
    }
    sub
}

// --- destination methods -----------------------------------------------------

extern "C-unwind" fn dragging_op(
    this: *mut AnyObject,
    _cmd: Sel,
    _sender: *mut AnyObject,
) -> usize {
    if drag_drop::accepted(this as i64).is_some() {
        NS_DRAG_OPERATION_COPY
    } else {
        NS_DRAG_OPERATION_NONE
    }
}

extern "C-unwind" fn prepare_for_drag(
    this: *mut AnyObject,
    _cmd: Sel,
    _sender: *mut AnyObject,
) -> Bool {
    Bool::new(drag_drop::accepted(this as i64).is_some())
}

extern "C-unwind" fn perform_drag(this: *mut AnyObject, _cmd: Sel, sender: *mut AnyObject) -> Bool {
    unsafe {
        let pasteboard: *mut AnyObject = msg_send![sender, draggingPasteboard];
        if pasteboard.is_null() {
            return Bool::NO;
        }

        let dropped = Dropped {
            text: read_string_for_type(pasteboard, UTI_TEXT),
            files: read_file_paths(pasteboard),
            urls: read_string_for_type(pasteboard, UTI_URL)
                .into_iter()
                .collect(),
        };
        drag_drop::deliver(this as i64, &dropped);
    }
    Bool::YES
}

unsafe fn read_string_for_type(pasteboard: *mut AnyObject, uti: &str) -> Option<String> {
    let ns_type = NSString::from_str(uti);
    let s: *mut NSString = msg_send![pasteboard, stringForType: &*ns_type];
    if s.is_null() {
        None
    } else {
        Some((*s).to_string())
    }
}

/// Read dropped file URLs from the pasteboard as absolute paths.
unsafe fn read_file_paths(pasteboard: *mut AnyObject) -> Vec<String> {
    let mut out = Vec::new();
    // `readObjectsForClasses:[NSURL] options:nil` returns NSArray<NSURL>.
    let url_class: &AnyClass = AnyClass::get(c"NSURL").unwrap();
    let classes = NSArray::from_slice(&[url_class]);
    let nil: *const AnyObject = std::ptr::null();
    let urls: *mut AnyObject =
        msg_send![pasteboard, readObjectsForClasses: &*classes, options: nil];
    if urls.is_null() {
        return out;
    }
    let count: usize = msg_send![urls, count];
    for i in 0..count {
        let url: *mut AnyObject = msg_send![urls, objectAtIndex: i];
        if url.is_null() {
            continue;
        }
        let is_file: Bool = msg_send![url, isFileURL];
        if !is_file.as_bool() {
            continue;
        }
        let path: *mut NSString = msg_send![url, path];
        if !path.is_null() {
            out.push((*path).to_string());
        }
    }
    out
}

// --- source methods ----------------------------------------------------------

extern "C-unwind" fn source_op_mask(
    _this: *mut AnyObject,
    _cmd: Sel,
    _session: *mut AnyObject,
    _ctx: usize,
) -> usize {
    NS_DRAG_OPERATION_COPY
}

extern "C-unwind" fn mouse_down(this: *mut AnyObject, cmd: Sel, event: *mut AnyObject) {
    if drag_drop::is_source(this as i64) {
        unsafe { start_drag(this, event) };
        return;
    }

    // Not a drag source — forward to the original class's mouseDown: so the
    // underlying control (button, text field, …) keeps behaving normally.
    unsafe {
        let sub = drag_drop_class((*this).class()).expect("drag/drop method owner");
        let imp =
            ORIG_MOUSEDOWN.with(|m| m.borrow().get(&(sub as *const AnyClass as usize)).copied());
        if let Some(imp) = imp {
            let f: extern "C-unwind" fn(*mut AnyObject, Sel, *mut AnyObject) =
                std::mem::transmute(imp);
            f(this, cmd, event);
        }
    }
}

unsafe fn start_drag(view: *mut AnyObject, event: *mut AnyObject) {
    let Some(Dragged { text, file, url }) = drag_drop::dragged(view as i64) else {
        return;
    };
    let item: Retained<AnyObject> = msg_send![class!(NSPasteboardItem), new];
    let set = |uti: &str, value: Option<Retained<NSString>>| {
        if let Some(value) = value {
            let uti = NSString::from_str(uti);
            let _: Bool = msg_send![&*item, setString: &*value, forType: &*uti];
        }
    };
    set(UTI_TEXT, text.map(|text| NSString::from_str(&text)));
    set(UTI_URL, url.map(|url| NSString::from_str(&url)));
    let file = file.and_then(|path| {
        let path = NSString::from_str(&path);
        let url: Option<Retained<AnyObject>> = msg_send![class!(NSURL), fileURLWithPath: &*path];
        url.and_then(|url| msg_send![&*url, absoluteString])
    });
    set(UTI_FILE_URL, file);

    // With a snapshot of the view under the pointer.
    let drag_item: Retained<AnyObject> = msg_send![
        msg_send![class!(NSDraggingItem), alloc],
        initWithPasteboardWriter: &*item
    ];
    let bounds: CGRect = msg_send![view, bounds];
    let image = snapshot_view(view, bounds);
    let _: () = msg_send![&*drag_item, setDraggingFrame: bounds, contents: image.as_deref()];

    let items = NSArray::from_slice(&[&*drag_item]);
    let _session: *mut AnyObject = msg_send![
        view,
        beginDraggingSessionWithItems: &*items,
        event: event,
        source: view
    ];
}

/// `None` drags without a preview.
unsafe fn snapshot_view(view: *mut AnyObject, bounds: CGRect) -> Option<Retained<AnyObject>> {
    let rep: Option<Retained<AnyObject>> =
        msg_send![view, bitmapImageRepForCachingDisplayInRect: bounds];
    let rep = rep?;
    let _: () = msg_send![view, cacheDisplayInRect: bounds, toBitmapImageRep: &*rep];
    let image: Option<Retained<AnyObject>> =
        msg_send![msg_send![class!(NSImage), alloc], initWithSize: bounds.size];
    let image = image?;
    let _: () = msg_send![&*image, addRepresentation: &*rep];
    Some(image)
}

// --- registration ----------------------------------------------------------

perry_ui::export_drag_drop!(crate::drag_drop);

fn view_ptr(handle: i64) -> Option<*mut AnyObject> {
    let view = crate::widgets::get_widget(handle)?;
    Some(Retained::as_ptr(&view) as *mut AnyObject)
}

/// The registry knows a view by its address, which a later view can get.
fn release_with(view: *mut AnyObject) {
    when_gone(unsafe { &*view }, move || drag_drop::release(view as i64));
}

pub fn on_drop(widget: i64, callback: f64) {
    let Some(ptr) = view_ptr(widget) else { return };
    if drag_drop::accept(ptr as i64, callback) {
        release_with(ptr);
    }
    unsafe {
        ensure_swizzled(ptr);
        let view: &NSView = &*(ptr as *const NSView);
        let types = NSArray::from_retained_slice(&[
            NSString::from_str(UTI_TEXT),
            NSString::from_str(UTI_FILE_URL),
            NSString::from_str(UTI_URL),
        ]);
        let _: () = msg_send![view, registerForDraggedTypes: &*types];
    }
}

pub fn offer(widget: i64, offer: Offer, provider: f64) {
    let Some(ptr) = view_ptr(widget) else { return };
    if drag_drop::offer(ptr as i64, offer, provider) {
        release_with(ptr);
    }
    unsafe { ensure_swizzled(ptr) };
}
