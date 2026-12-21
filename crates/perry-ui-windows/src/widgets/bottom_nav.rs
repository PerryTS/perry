//! `BottomNavigation` on Win32: a STATIC with one BUTTON per tab. The selected one is bold and a
//! badge goes after the label. A standard BUTTON draws its text in the colours of the system, so
//! the tints have no effect.

use crate::wide::to_wide;
use std::cell::RefCell;
use std::rc::Rc;

use perry_ffi::copy_string_from_raw as str_from_header;
use perry_ui::bottom_nav::{Bars, Tab};
use perry_ui::color::Color;
use windows::Win32::Foundation::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::*;

use super::{alloc_control_id, register_widget, WidgetKind};

#[derive(Clone)]
struct Item {
    button: HWND,
    label: Rc<str>,
}

thread_local! {
    static BARS: Bars<Item> = const { Bars::new() };
    /// (regular, bold) item fonts, made once from the first button's font.
    static ITEM_FONTS: RefCell<Option<(isize, isize)>> = const { RefCell::new(None) };
}

perry_ui::bottom_nav!(BARS);

pub fn create(on_select: f64) -> i64 {
    let control_id = alloc_control_id();

    let class_name = to_wide("STATIC");
    let window_text = to_wide("");
    unsafe {
        let hinstance = GetModuleHandleW(None).unwrap();
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            windows::core::PCWSTR(class_name.as_ptr()),
            windows::core::PCWSTR(window_text.as_ptr()),
            WINDOW_STYLE(WS_CHILD.0 | WS_VISIBLE.0),
            0,
            0,
            400,
            56,
            Some(super::get_parking_hwnd()),
            Some(HMENU(control_id as *mut _)),
            Some(HINSTANCE::from(hinstance)),
            None,
        )
        .unwrap();

        let handle = register_widget(hwnd, WidgetKind::HStack, control_id);
        BARS.with(|bars| bars.insert(handle, on_select));
        // Its buttons aren't registered widgets, so the stack layout
        // would measure the bar as empty (0 tall) or stretch it to fill
        // the window: give it a tab bar's height.
        super::set_fixed_height(handle, (48.0 * crate::app::get_dpi_scale()).round() as i32);
        // The item BUTTONs are children of this STATIC, so their
        // BN_CLICKED goes to it (a STATIC drops WM_COMMAND) and the
        // window's WM_COMMAND dispatch never sees them; the layout pass
        // sizes the STATIC but knows nothing of the buttons. Handle both.
        let _ = windows::Win32::UI::Shell::SetWindowSubclass(
            hwnd,
            Some(nav_subclass_proc),
            NAV_SUBCLASS_ID,
            handle as usize,
        );
        handle
    }
}

pub fn add_item(handle: i64, _icon: *const u8, label: *const u8) {
    // The icon is the name of an SF Symbol, and Win32 has nothing to draw it with.
    let label = unsafe { str_from_header(label) };
    let Some(bar) = super::get_hwnd(handle) else {
        return;
    };
    BARS.with(|bars| bars.add(handle, |_| Item::new(bar, &label)));
    layout_buttons(handle);
}

impl Item {
    fn new(bar: HWND, label: &str) -> Option<Self> {
        let class_name = to_wide("BUTTON");
        let text = to_wide(label);
        let button = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                windows::core::PCWSTR(class_name.as_ptr()),
                windows::core::PCWSTR(text.as_ptr()),
                WS_CHILD | WS_VISIBLE | WS_TABSTOP,
                0,
                0,
                80,
                48,
                Some(bar),
                Some(HMENU(alloc_control_id() as *mut _)),
                Some(HINSTANCE::from(GetModuleHandleW(None).unwrap())),
                None,
            )
        }
        .ok()?;
        crate::theme::apply_control_theme(button);
        Some(Self {
            button,
            label: label.into(),
        })
    }
}

impl Tab for Item {
    fn style(&self, selected: bool, _tint: Option<Color>) {
        use windows::Win32::Graphics::Gdi::HFONT;
        let Some((regular, bold)) = item_fonts(self.button) else {
            return;
        };
        let font = HFONT(if selected { bold } else { regular } as *mut _);
        unsafe {
            SendMessageW(
                self.button,
                WM_SETFONT,
                Some(WPARAM(font.0 as usize)),
                Some(LPARAM(1)),
            );
        }
    }

    fn set_badge(&self, badge: &str) {
        let text = if badge.is_empty() {
            to_wide(&self.label)
        } else {
            to_wide(&format!("{} ({badge})", self.label))
        };
        unsafe {
            let _ = SetWindowTextW(self.button, windows::core::PCWSTR(text.as_ptr()));
        }
    }
}

fn layout_buttons(handle: i64) {
    let Some(bar) = super::get_hwnd(handle) else {
        return;
    };
    let tabs = BARS.with(|bars| bars.tabs(handle));
    let mut area = RECT::default();
    unsafe {
        let _ = GetClientRect(bar, &mut area);
    }
    let width = (area.right - area.left).max(1) / (tabs.len() as i32).max(1);
    let height = (area.bottom - area.top).max(48);
    for (index, tab) in (0..).zip(&tabs) {
        unsafe {
            let _ = SetWindowPos(
                tab.button,
                None,
                area.left + index * width,
                area.top,
                width,
                height,
                SWP_NOZORDER,
            );
        }
    }
}

const NAV_SUBCLASS_ID: usize = 0xB07_7A40;

unsafe extern "system" fn nav_subclass_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _id: usize,
    refdata: usize,
) -> LRESULT {
    let handle = refdata as i64;
    match msg {
        WM_COMMAND if ((wparam.0 >> 16) & 0xffff) == BN_CLICKED as usize => {
            let button = HWND(lparam.0 as *mut _);
            let tabs = BARS.with(|bars| bars.tabs(handle));
            if let Some(index) = tabs.iter().position(|tab| tab.button == button) {
                BARS.with(|bars| bars.tapped(handle, index as i64));
                return LRESULT(0);
            }
        }
        WM_SIZE => layout_buttons(handle),
        _ => {}
    }
    windows::Win32::UI::Shell::DefSubclassProc(hwnd, msg, wparam, lparam)
}

fn item_fonts(button: HWND) -> Option<(isize, isize)> {
    use windows::Win32::Graphics::Gdi::{
        CreateFontIndirectW, GetObjectW, GetStockObject, DEFAULT_GUI_FONT, HGDIOBJ, LOGFONTW,
    };
    ITEM_FONTS.with(|f| {
        if let Some(pair) = *f.borrow() {
            return Some(pair);
        }
        unsafe {
            let current = SendMessageW(button, WM_GETFONT, None, None).0;
            let base = if current != 0 {
                HGDIOBJ(current as *mut _)
            } else {
                GetStockObject(DEFAULT_GUI_FONT)
            };
            let mut lf = LOGFONTW::default();
            if GetObjectW(
                base,
                std::mem::size_of::<LOGFONTW>() as i32,
                Some(&mut lf as *mut _ as *mut _),
            ) == 0
            {
                return None;
            }
            lf.lfWeight = 400;
            let regular = CreateFontIndirectW(&lf);
            lf.lfWeight = 700;
            let bold = CreateFontIndirectW(&lf);
            if regular.is_invalid() || bold.is_invalid() {
                return None;
            }
            let pair = (regular.0 as isize, bold.0 as isize);
            *f.borrow_mut() = Some(pair);
            Some(pair)
        }
    })
}
