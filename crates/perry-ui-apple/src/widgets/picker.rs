//! The items of a `Picker`: an `NSPopUpButton` or a `UISegmentedControl`.

use super::{get_widget, NativeView};
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{class, msg_send};
use objc2_foundation::NSString;

/// The first item becomes the selected one.
pub fn add_item(handle: i64, title_ptr: *const u8) {
    let title = NSString::from_str(&unsafe { perry_ffi::copy_string_from_raw(title_ptr) });
    let Some(picker) = picker(handle) else {
        return;
    };
    let index = count(&picker);
    unsafe {
        #[cfg(target_os = "macos")]
        {
            // `addItemWithTitle:` of the button removes an item that has the same title.
            let menu: Retained<AnyObject> = msg_send![&*picker, menu];
            let _: Retained<AnyObject> = msg_send![
                &*menu,
                addItemWithTitle: &*title,
                action: None::<objc2::runtime::Sel>,
                keyEquivalent: &*NSString::new()
            ];
        }
        #[cfg(not(target_os = "macos"))]
        let _: () = msg_send![
            &*picker,
            insertSegmentWithTitle: &*title,
            atIndex: index as usize,
            animated: false
        ];
    }
    if index == 0 {
        select(&picker, 0);
    }
}

/// -1 selects nothing. An index without an item changes nothing.
pub fn set_selected(handle: i64, index: i64) {
    if let Some(picker) = picker(handle) {
        if (-1..count(&picker) as i64).contains(&index) {
            select(&picker, index as isize);
        }
    }
}

/// -1 when nothing is selected.
pub fn get_selected(handle: i64) -> i64 {
    picker(handle).map_or(-1, |picker| selected(&picker) as i64)
}

/// None for a widget of another kind, which would not know the selectors of a picker.
fn picker(handle: i64) -> Option<Retained<NativeView>> {
    #[cfg(target_os = "macos")]
    let class = class!(NSPopUpButton);
    #[cfg(not(target_os = "macos"))]
    let class = class!(UISegmentedControl);
    get_widget(handle).filter(|view| unsafe { msg_send![&**view, isKindOfClass: class] })
}

pub fn selected(picker: &AnyObject) -> isize {
    #[cfg(target_os = "macos")]
    return unsafe { msg_send![picker, indexOfSelectedItem] };
    #[cfg(not(target_os = "macos"))]
    return unsafe { msg_send![picker, selectedSegmentIndex] };
}

fn select(picker: &NativeView, index: isize) {
    #[cfg(target_os = "macos")]
    let _: () = unsafe { msg_send![picker, selectItemAtIndex: index] };
    #[cfg(not(target_os = "macos"))]
    let _: () = unsafe { msg_send![picker, setSelectedSegmentIndex: index] };
}

fn count(picker: &NativeView) -> isize {
    #[cfg(target_os = "macos")]
    return unsafe { msg_send![picker, numberOfItems] };
    #[cfg(not(target_os = "macos"))]
    {
        let count: usize = unsafe { msg_send![picker, numberOfSegments] };
        count as isize
    }
}
