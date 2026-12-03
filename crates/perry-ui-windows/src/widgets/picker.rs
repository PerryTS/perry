//! Picker widget — Win32 COMBOBOX control (CBS_DROPDOWNLIST)

use std::cell::RefCell;
use std::collections::HashMap;

#[cfg(target_os = "windows")]
use windows::Win32::Foundation::*;
#[cfg(target_os = "windows")]
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
#[cfg(target_os = "windows")]
use windows::Win32::UI::WindowsAndMessaging::*;

use super::{alloc_control_id, register_widget, WidgetKind};

unsafe extern "C" {
    fn js_closure_call1(closure: *const u8, this: perry_ffi::JsThis, arg: f64) -> f64;
    fn js_nanbox_get_pointer(value: f64) -> i64;
}

use perry_ffi::copy_string_from_raw as str_from_header;

#[cfg(target_os = "windows")]
fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

// Combobox messages
#[cfg(target_os = "windows")]
const CB_ADDSTRING: u32 = 0x0143;
#[cfg(target_os = "windows")]
const CB_SETCURSEL: u32 = 0x014E;
#[cfg(target_os = "windows")]
const CB_GETCURSEL: u32 = 0x0147;

thread_local! {
    static PICKER_CALLBACKS: RefCell<HashMap<i64, *const u8>> = RefCell::new(HashMap::new());
}

/// Create a Picker (combo box). Returns widget handle.
/// label_ptr is currently unused (Win32 combobox has no built-in label).
/// on_change is a NaN-boxed closure called with the selected index on CBN_SELCHANGE.
/// style is reserved for future use (e.g., CBS_DROPDOWN vs CBS_DROPDOWNLIST).
pub fn create(label_ptr: *const u8, on_change: f64, _style: i64) -> i64 {
    let _label = unsafe { str_from_header(label_ptr) };
    let callback_ptr = unsafe { js_nanbox_get_pointer(on_change) } as *const u8;
    let control_id = alloc_control_id();

    #[cfg(target_os = "windows")]
    {
        let class_name = to_wide("COMBOBOX");
        let window_text = to_wide("");
        unsafe {
            let hinstance = GetModuleHandleW(None).unwrap();
            let hwnd = CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                windows::core::PCWSTR(class_name.as_ptr()),
                windows::core::PCWSTR(window_text.as_ptr()),
                WINDOW_STYLE(
                    CBS_DROPDOWNLIST as u32
                        | WS_CHILD.0
                        | WS_VISIBLE.0
                        | WS_TABSTOP.0
                        | WS_VSCROLL.0,
                ),
                0,
                0,
                200,
                200, // height includes dropdown area
                // WS_CHILD requires a parent HWND — the main app window
                // doesn't exist yet when widgets are constructed during
                // the body-builder closure, so use the parking window
                // (same approach as button/textfield/toggle/slider/etc).
                // layout::relayout() moves the widget to its real parent
                // once the App() container hierarchy is resolved.
                Some(super::get_parking_hwnd()),
                Some(HMENU(control_id as *mut _)),
                Some(HINSTANCE::from(hinstance)),
                None,
            )
            .unwrap();

            // The layout pass sizes the combo to one row, which would also
            // shrink its drop-down list; ask for a list of up to 10 rows.
            const CB_SETMINVISIBLE: u32 = 0x1701;
            SendMessageW(hwnd, CB_SETMINVISIBLE, Some(WPARAM(10)), Some(LPARAM(0)));
            let handle = register_widget(hwnd, WidgetKind::Picker, control_id);
            PICKER_CALLBACKS.with(|cb| {
                cb.borrow_mut().insert(handle, callback_ptr);
            });

            #[cfg(feature = "geisterhand")]
            {
                unsafe extern "C" {
                    fn perry_geisterhand_register(
                        handle: i64,
                        widget_type: u8,
                        callback_kind: u8,
                        closure_f64: f64,
                        label_ptr: *const u8,
                    );
                }
                perry_geisterhand_register(handle, 4, 1, on_change, std::ptr::null());
            }

            handle
        }
    }

    #[cfg(not(target_os = "windows"))]
    {
        let handle = register_widget(0, WidgetKind::Picker, control_id);
        PICKER_CALLBACKS.with(|cb| {
            cb.borrow_mut().insert(handle, callback_ptr);
        });

        #[cfg(feature = "geisterhand")]
        {
            unsafe extern "C" {
                fn perry_geisterhand_register(
                    handle: i64,
                    widget_type: u8,
                    callback_kind: u8,
                    closure_f64: f64,
                    label_ptr: *const u8,
                );
            }
            unsafe {
                perry_geisterhand_register(handle, 4, 1, on_change, std::ptr::null());
            }
        }

        handle
    }
}

/// Add an item to the picker's dropdown list.
pub fn add_item(handle: i64, title_ptr: *const u8) {
    let title = unsafe { str_from_header(title_ptr) };

    #[cfg(target_os = "windows")]
    {
        if let Some(hwnd) = super::get_hwnd(handle) {
            let wide = to_wide(&title);
            unsafe {
                SendMessageW(
                    hwnd,
                    CB_ADDSTRING,
                    Some(WPARAM(0)),
                    Some(LPARAM(wide.as_ptr() as isize)),
                );
            }
        }
    }

    #[cfg(not(target_os = "windows"))]
    {
        let _ = (handle, title);
    }
}

/// Set the selected index of the picker.
pub fn set_selected(handle: i64, index: i64) {
    #[cfg(target_os = "windows")]
    {
        if let Some(hwnd) = super::get_hwnd(handle) {
            unsafe {
                SendMessageW(
                    hwnd,
                    CB_SETCURSEL,
                    Some(WPARAM(index as usize)),
                    Some(LPARAM(0)),
                );
            }
        }
    }

    #[cfg(not(target_os = "windows"))]
    {
        let _ = (handle, index);
    }
}

/// Get the currently selected index of the picker. Returns -1 if no selection.
pub fn get_selected(handle: i64) -> i64 {
    #[cfg(target_os = "windows")]
    {
        if let Some(hwnd) = super::get_hwnd(handle) {
            let result =
                unsafe { SendMessageW(hwnd, CB_GETCURSEL, Some(WPARAM(0)), Some(LPARAM(0))) };
            return result.0 as i64;
        }
        -1
    }

    #[cfg(not(target_os = "windows"))]
    {
        let _ = handle;
        -1
    }
}

/// Handle CBN_SELCHANGE notification (notify_code == 1) from WM_COMMAND.
pub fn handle_selchange(handle: i64) {
    let index = get_selected(handle);

    // Copy the callback out first: it may rebuild the screen and create
    // pickers, which borrows PICKER_CALLBACKS mutably.
    let ptr = PICKER_CALLBACKS.with(|cb| cb.borrow().get(&handle).copied());
    if let Some(ptr) = ptr {
        unsafe { js_closure_call1(ptr, perry_ffi::JsThis::UNDEFINED, index as f64) };
    }
}
