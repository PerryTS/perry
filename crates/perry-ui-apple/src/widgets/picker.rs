//! The items of a `Picker`: an `NSPopUpButton` or a `UISegmentedControl`.

use super::{get_widget, NativeView};
use objc2::msg_send;
use objc2::runtime::AnyObject;
use objc2_foundation::NSString;

/// The first item becomes the selected one.
pub fn add_item(handle: i64, title_ptr: *const u8) {
    let title = NSString::from_str(&unsafe { perry_ffi::copy_string_from_raw(title_ptr) });
    let Some(picker) = get_widget(handle) else {
        return;
    };
    let index = count(&picker);
    unsafe {
        #[cfg(target_os = "macos")]
        {
            // `addItemWithTitle:` of the button removes an item that has the same title.
            let menu: objc2::rc::Retained<AnyObject> = msg_send![&*picker, menu];
            let _: objc2::rc::Retained<AnyObject> = msg_send![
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
    if let Some(picker) = get_widget(handle) {
        if (-1..count(&picker) as i64).contains(&index) {
            select(&picker, index as isize);
        }
    }
}

/// -1 when nothing is selected.
pub fn get_selected(handle: i64) -> i64 {
    get_widget(handle).map_or(-1, |picker| selected(&picker) as i64)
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
