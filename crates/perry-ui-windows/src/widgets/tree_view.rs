//! Tree view: a `SysTreeView32` filled from `perry_ui::tree`. The `lParam` of an item is its node.

use crate::wide::to_wide;
use perry_ui::callback::Callback;
use perry_ui::{js, tree};
use std::cell::RefCell;
use std::collections::HashMap;
use windows::Win32::Foundation::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::*;

use super::{alloc_control_id, register_widget, WidgetKind};

thread_local! {
    static CALLBACKS: RefCell<HashMap<i64, Callback>> = RefCell::new(HashMap::new());
}

// CommCtrl.h
const TV_FIRST: u32 = 0x1100;
const TVM_INSERTITEMW: u32 = TV_FIRST + 50;
const TVM_GETNEXTITEM: u32 = TV_FIRST + 10;
const TVM_GETITEMW: u32 = TV_FIRST + 62;
const TVM_EXPAND: u32 = TV_FIRST + 2;
const TVI_ROOT: isize = -0x10000;
const TVI_LAST: isize = -0xFFFE;
const TVGN_ROOT: usize = 0;
const TVGN_NEXT: usize = 1;
const TVGN_CHILD: usize = 4;
const TVGN_CARET: usize = 9;
const TVIF_TEXT: u32 = 0x0001;
const TVIF_PARAM: u32 = 0x0004;
const TVE_EXPAND: usize = 2;
const TVE_COLLAPSE: usize = 1;
const TVS_HASLINES: u32 = 0x0002;
const TVS_LINESATROOT: u32 = 0x0004;
const TVS_HASBUTTONS: u32 = 0x0001;
const TVS_SHOWSELALWAYS: u32 = 0x0020;

#[repr(C)]
struct TvItemW {
    mask: u32,
    h_item: isize,
    state: u32,
    state_mask: u32,
    psz_text: *mut u16,
    cch_text_max: i32,
    i_image: i32,
    i_selected_image: i32,
    c_children: i32,
    l_param: isize,
}

#[repr(C)]
struct TvInsertStructW {
    h_parent: isize,
    h_insert_after: isize,
    item: TvItemW,
}

unsafe fn insert(hwnd: HWND, h_parent: isize, node: i64) -> isize {
    let Some(label) = tree::label(node) else {
        return 0;
    };
    let mut wide = to_wide(&label);
    let item = TvItemW {
        mask: TVIF_TEXT | TVIF_PARAM,
        h_item: 0,
        state: 0,
        state_mask: 0,
        psz_text: wide.as_mut_ptr(),
        cch_text_max: 0,
        i_image: 0,
        i_selected_image: 0,
        c_children: 0,
        l_param: node as isize,
    };
    let ins = TvInsertStructW {
        h_parent,
        h_insert_after: TVI_LAST,
        item,
    };
    let h: isize = SendMessageW(
        hwnd,
        TVM_INSERTITEMW,
        Some(WPARAM(0)),
        Some(LPARAM(&ins as *const _ as isize)),
    )
    .0;
    for child in tree::children(node) {
        insert(hwnd, h, child);
    }
    h
}

pub fn create(root: i64, on_select: f64) -> i64 {
    let control_id = alloc_control_id();
    let class_name = to_wide("SysTreeView32");
    unsafe {
        let hinstance = GetModuleHandleW(None).unwrap();
        let style = WINDOW_STYLE(
            WS_CHILD.0
                | WS_VISIBLE.0
                | WS_TABSTOP.0
                | TVS_HASLINES
                | TVS_HASBUTTONS
                | TVS_LINESATROOT
                | TVS_SHOWSELALWAYS,
        );
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            windows::core::PCWSTR(class_name.as_ptr()),
            windows::core::PCWSTR(std::ptr::null()),
            style,
            0,
            0,
            240,
            320,
            Some(super::get_parking_hwnd()),
            Some(HMENU(control_id as *mut _)),
            Some(HINSTANCE::from(hinstance)),
            None,
        );
        let Ok(hwnd) = hwnd else {
            return register_widget(HWND(std::ptr::null_mut()), WidgetKind::TreeView, control_id);
        };
        let handle = register_widget(hwnd, WidgetKind::TreeView, control_id);
        let on_select = Callback::new(on_select);
        CALLBACKS.with_borrow_mut(|callbacks| callbacks.insert(handle, on_select));
        let root = insert(hwnd, TVI_ROOT, root);
        set_open(hwnd, root, TVE_EXPAND);
        handle
    }
}

unsafe fn next(hwnd: HWND, relation: usize, item: isize) -> isize {
    SendMessageW(
        hwnd,
        TVM_GETNEXTITEM,
        Some(WPARAM(relation)),
        Some(LPARAM(item)),
    )
    .0
}

unsafe fn set_open(hwnd: HWND, item: isize, action: usize) {
    SendMessageW(hwnd, TVM_EXPAND, Some(WPARAM(action)), Some(LPARAM(item)));
}

unsafe fn set_open_below(hwnd: HWND, item: isize, action: usize) {
    let mut child = next(hwnd, TVGN_CHILD, item);
    while child != 0 {
        set_open(hwnd, child, action);
        set_open_below(hwnd, child, action);
        child = next(hwnd, TVGN_NEXT, child);
    }
}

pub fn expand_all(handle: i64) {
    if let Some(hwnd) = super::get_hwnd(handle) {
        unsafe {
            let root = next(hwnd, TVGN_ROOT, 0);
            set_open(hwnd, root, TVE_EXPAND);
            set_open_below(hwnd, root, TVE_EXPAND);
        }
    }
}

/// The root stays open.
pub fn collapse_all(handle: i64) {
    if let Some(hwnd) = super::get_hwnd(handle) {
        unsafe {
            let root = next(hwnd, TVGN_ROOT, 0);
            set_open_below(hwnd, root, TVE_COLLAPSE);
            set_open(hwnd, root, TVE_EXPAND);
        }
    }
}

unsafe fn selected_id(hwnd: HWND) -> Option<String> {
    let h_item = next(hwnd, TVGN_CARET, 0);
    if h_item == 0 {
        return None;
    }
    let mut item = TvItemW {
        mask: TVIF_PARAM,
        h_item,
        state: 0,
        state_mask: 0,
        psz_text: std::ptr::null_mut(),
        cch_text_max: 0,
        i_image: 0,
        i_selected_image: 0,
        c_children: 0,
        l_param: 0,
    };
    let ok = SendMessageW(
        hwnd,
        TVM_GETITEMW,
        Some(WPARAM(0)),
        Some(LPARAM(&mut item as *mut _ as isize)),
    )
    .0;
    if ok == 0 {
        return None;
    }
    tree::id(item.l_param as i64)
}

/// The id of the selected node, or `undefined` without one.
pub fn get_selected_id(handle: i64) -> f64 {
    let id = super::get_hwnd(handle).and_then(|hwnd| unsafe { selected_id(hwnd) });
    js::optional_string(id.as_deref())
}

/// The window that gets `WM_NOTIFY` calls it for `TVN_SELCHANGEDW`.
pub fn handle_selection_change(handle: i64) {
    let on_select = CALLBACKS.with_borrow(|callbacks| callbacks.get(&handle).cloned());
    let id = super::get_hwnd(handle).and_then(|hwnd| unsafe { selected_id(hwnd) });
    if let (Some(on_select), Some(id)) = (on_select, id) {
        on_select.call(|| js::string(&id));
    }
}
