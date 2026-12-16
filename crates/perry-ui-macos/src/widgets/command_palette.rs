//! Command palette: a floating panel that holds a search field and a table with the rows of
//! `perry_ui::command_palette`.

use crate::srgb;
use objc2::rc::{Allocated, Retained};
use objc2::runtime::{AnyObject, Bool, Sel};
use objc2::{class, define_class, msg_send, sel, AnyThread, ClassType};
use objc2_app_kit::{NSBackingStoreType, NSPanel, NSView, NSWindowStyleMask};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::{NSObject, NSString};
use perry_ui::command_palette;
use std::cell::RefCell;

struct Open {
    panel: Retained<PalettePanel>,
    table: Retained<AnyObject>,
    /// The table and the search field hold it weakly.
    delegate: Retained<PerryCmdPaletteDelegate>,
}

thread_local! {
    static OPEN: RefCell<Option<Open>> = const { RefCell::new(None) };
}

/// Draw the rows again, when the palette is open.
pub fn refresh() {
    if let Some(table) = OPEN.with_borrow(|open| open.as_ref().map(|open| open.table.clone())) {
        let _: () = unsafe { msg_send![&*table, reloadData] };
    }
}

define_class!(
    #[unsafe(super(NSPanel))]
    #[name = "PerryCmdPalettePanel"]
    struct PalettePanel;

    impl PalettePanel {
        // AppKit refuses the keyboard to a window without a title bar, and the search field with it.
        #[unsafe(method(canBecomeKeyWindow))]
        fn can_become_key_window(&self) -> bool {
            true
        }

        // Escape.
        #[unsafe(method(cancelOperation:))]
        fn cancel_operation(&self, _sender: Option<&AnyObject>) {
            hide();
        }
    }
);

define_class!(
    #[unsafe(super(NSObject))]
    #[name = "PerryCmdPaletteDelegate"]
    struct PerryCmdPaletteDelegate;

    impl PerryCmdPaletteDelegate {
        #[unsafe(method(numberOfRowsInTableView:))]
        fn number_of_rows(&self, _table: &AnyObject) -> isize {
            command_palette::rows().len() as isize
        }

        #[unsafe(method(tableView:viewForTableColumn:row:))]
        fn view_for_column(
            &self,
            _table: &AnyObject,
            _column: Option<&AnyObject>,
            row: isize,
        ) -> *mut NSView {
            let rows = command_palette::rows();
            let text = rows.get(row as usize).map_or("", String::as_str);
            let label: Retained<NSView> = unsafe {
                msg_send![class!(NSTextField), labelWithString: &*NSString::from_str(text)]
            };
            Retained::autorelease_ptr(label)
        }

        #[unsafe(method(controlTextDidChange:))]
        fn search_text_changed(&self, notification: &AnyObject) {
            let query: Retained<NSString> = unsafe {
                let field: Retained<AnyObject> = msg_send![notification, object];
                msg_send![&*field, stringValue]
            };
            command_palette::set_query(&query.to_string());
            refresh();
        }

        // Return in the search field runs the first row.
        #[unsafe(method(control:textView:doCommandBySelector:))]
        fn do_command(&self, _field: &AnyObject, _editor: &AnyObject, command: Sel) -> Bool {
            if command == sel!(insertNewline:) {
                run(0);
            } else if command == sel!(cancelOperation:) {
                hide();
            } else {
                return Bool::NO;
            }
            Bool::YES
        }

        #[unsafe(method(rowDoubleClicked:))]
        fn row_double_clicked(&self, table: &AnyObject) {
            let row: isize = unsafe { msg_send![table, clickedRow] };
            if let Ok(row) = usize::try_from(row) {
                run(row);
            }
        }
    }
);

fn run(row: usize) {
    crate::catch_callback_panic(
        "command palette onRun",
        std::panic::AssertUnwindSafe(|| command_palette::run(row, hide)),
    );
}

pub fn show() {
    if OPEN.with_borrow(Option::is_some) {
        return;
    }
    command_palette::set_query("");

    unsafe {
        let size = CGSize::new(480.0, 380.0);
        // Centered in the screen, above the middle.
        let screen: Option<Retained<AnyObject>> = msg_send![class!(NSScreen), mainScreen];
        let origin = screen.map_or(CGPoint::new(200.0, 200.0), |screen| {
            let frame: CGRect = msg_send![&*screen, visibleFrame];
            CGPoint::new(
                frame.origin.x + (frame.size.width - size.width) / 2.0,
                frame.origin.y + (frame.size.height - size.height) * 0.66,
            )
        });
        let panel: Allocated<PalettePanel> = msg_send![PalettePanel::class(), alloc];
        let panel: Retained<PalettePanel> = msg_send![
            panel,
            initWithContentRect: CGRect::new(origin, size),
            styleMask: NSWindowStyleMask::Borderless,
            backing: NSBackingStoreType::Buffered,
            defer: false
        ];
        // NSFloatingWindowLevel = 3
        let _: () = msg_send![&*panel, setLevel: 3isize];
        let _: () = msg_send![&*panel, setOpaque: false];
        let _: () = msg_send![&*panel, setHasShadow: true];

        let content: Retained<NSView> = msg_send![&*panel, contentView];
        let _: () = msg_send![&*content, setWantsLayer: true];
        let layer: *mut AnyObject = msg_send![&*content, layer];
        let _: () = msg_send![layer, setCornerRadius: 12.0f64];
        let _: () = msg_send![layer, setMasksToBounds: true];
        let background = srgb::ns_color(0.96, 0.96, 0.96, 0.98);
        let background: *mut AnyObject = msg_send![&*background, CGColor];
        let _: () = msg_send![layer, setBackgroundColor: background];

        let search: Allocated<NSView> = msg_send![class!(NSSearchField), alloc];
        let frame = CGRect::new(
            CGPoint::new(12.0, size.height - 44.0),
            CGSize::new(size.width - 24.0, 32.0),
        );
        let search: Retained<NSView> = msg_send![search, initWithFrame: frame];
        let _: () =
            msg_send![&*search, setPlaceholderString: &*NSString::from_str("Type a command…")];
        let _: () = msg_send![&*content, addSubview: &*search];

        let scroll: Retained<NSView> = msg_send![class!(NSScrollView), new];
        let frame = CGRect::new(
            CGPoint::new(12.0, 12.0),
            CGSize::new(size.width - 24.0, size.height - 64.0),
        );
        let _: () = msg_send![&*scroll, setFrame: frame];
        let _: () = msg_send![&*scroll, setHasVerticalScroller: true];
        let _: () = msg_send![&*scroll, setHasHorizontalScroller: false];
        let table: Retained<AnyObject> = msg_send![class!(NSTableView), new];
        let column: Retained<AnyObject> = msg_send![class!(NSTableColumn), new];
        let _: () = msg_send![&*column, setIdentifier: &*NSString::from_str("cmd")];
        let _: () = msg_send![&*column, setWidth: size.width - 50.0];
        let _: () = msg_send![&*table, addTableColumn: &*column];
        let _: () = msg_send![&*table, setHeaderView: None::<&AnyObject>];
        let _: () = msg_send![&*scroll, setDocumentView: &*table];
        let _: () = msg_send![&*content, addSubview: &*scroll];

        let delegate = PerryCmdPaletteDelegate::alloc().set_ivars(());
        let delegate: Retained<PerryCmdPaletteDelegate> = msg_send![super(delegate), init];
        let _: () = msg_send![&*table, setDataSource: &*delegate];
        let _: () = msg_send![&*table, setDelegate: &*delegate];
        let _: () = msg_send![&*table, setTarget: &*delegate];
        let _: () = msg_send![&*table, setDoubleAction: sel!(rowDoubleClicked:)];
        let _: () = msg_send![&*search, setDelegate: &*delegate];

        let _: () = msg_send![&*panel, makeKeyAndOrderFront: None::<&AnyObject>];
        let _: bool = msg_send![&*panel, makeFirstResponder: &*search];
        OPEN.set(Some(Open {
            panel,
            table,
            delegate,
        }));
    }
}

pub fn hide() {
    if let Some(open) = OPEN.take() {
        let _: () = unsafe { msg_send![&*open.panel, close] };
        // An event of the palette can be what closes it, and returns through both.
        let _ = Retained::autorelease_ptr(open.panel);
        let _ = Retained::autorelease_ptr(open.delegate);
    }
}
