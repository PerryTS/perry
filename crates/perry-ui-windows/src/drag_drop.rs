//! Drag and drop on Windows, with OLE.
//!
//! - A drop: an [`IDropTarget`] on the window of the widget reads `CF_UNICODETEXT` as text,
//!   `CF_HDROP` as files and `UniformResourceLocatorW` as a URL.
//! - A drag: a subclass of that window takes `WM_LBUTTONDOWN` when the widget offers something, and
//!   runs `DoDragDrop` with an [`IDataObject`] in the same formats. Other widgets keep the message.

use crate::wide::to_wide;
use perry_ui::drag_drop::{self, Dropped, Offer};
use std::sync::Once;

mod imp {
    use super::*;
    use windows::core::{implement, BOOL, PCWSTR};
    use windows::Win32::Foundation::{
        DRAGDROP_S_CANCEL, DRAGDROP_S_DROP, DRAGDROP_S_USEDEFAULTCURSORS, DV_E_FORMATETC,
        DV_E_TYMED, E_NOTIMPL, HGLOBAL, HWND, LPARAM, LRESULT, OLE_E_ADVISENOTSUPPORTED, POINT,
        POINTL, S_OK, WPARAM,
    };
    use windows::Win32::System::Com::{
        IAdviseSink, IDataObject, IDataObject_Impl, IEnumFORMATETC, IEnumSTATDATA,
        DVASPECT_CONTENT, FORMATETC, STGMEDIUM, TYMED_HGLOBAL,
    };
    use windows::Win32::System::DataExchange::RegisterClipboardFormatW;
    use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
    use windows::Win32::System::Ole::{
        DoDragDrop, IDropSource, IDropSource_Impl, IDropTarget, IDropTarget_Impl, OleInitialize,
        RegisterDragDrop, ReleaseStgMedium, CF_HDROP, CF_UNICODETEXT, DROPEFFECT, DROPEFFECT_COPY,
        DROPEFFECT_NONE,
    };
    use windows::Win32::System::SystemServices::{MK_LBUTTON, MODIFIERKEYS_FLAGS};
    use windows::Win32::UI::Shell::{DefSubclassProc, DragQueryFileW, SetWindowSubclass, HDROP};
    use windows::Win32::UI::WindowsAndMessaging::WM_LBUTTONDOWN;

    const DRAG_SUBCLASS_ID: usize = 0xDD_4773;

    /// Ensure the OLE drag-and-drop runtime is initialized for this thread.
    /// `OleInitialize` is idempotent per thread and returns `S_FALSE` /
    /// `RPC_E_CHANGED_MODE` when an apartment already exists (the file dialogs
    /// call `CoInitializeEx(APARTMENTTHREADED)`), both of which are fine — OLE
    /// drag-and-drop only requires an STA, which APARTMENTTHREADED provides.
    fn ensure_ole_initialized() {
        static OLE_INIT: Once = Once::new();
        OLE_INIT.call_once(|| unsafe {
            let _ = OleInitialize(None);
        });
    }

    /// The Windows shell URL clipboard format ("UniformResourceLocatorW").
    fn url_clipboard_format() -> u16 {
        let name = to_wide("UniformResourceLocatorW");
        unsafe { RegisterClipboardFormatW(PCWSTR(name.as_ptr())) as u16 }
    }

    /// Allocate a movable `HGLOBAL` holding `bytes` and return the handle.
    unsafe fn hglobal_from_bytes(bytes: &[u8]) -> windows::core::Result<HGLOBAL> {
        let h = GlobalAlloc(GMEM_MOVEABLE, bytes.len())?;
        let dst = GlobalLock(h);
        if !dst.is_null() {
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), dst as *mut u8, bytes.len());
            let _ = GlobalUnlock(h);
        }
        Ok(h)
    }

    // -----------------------------------------------------------------------
    // IDataObject — minimal in-process data object for the drag SOURCE.
    // -----------------------------------------------------------------------

    /// One offered representation: (clipboard format id, raw HGLOBAL bytes).
    struct StoredFormat {
        cf: u16,
        bytes: Vec<u8>,
    }

    #[implement(IDataObject)]
    struct PerryDataObject {
        formats: Vec<StoredFormat>,
    }

    impl PerryDataObject {
        fn matches(&self, fmt: &FORMATETC) -> Option<&StoredFormat> {
            if fmt.dwAspect != DVASPECT_CONTENT.0 as u32 {
                return None;
            }
            if fmt.tymed & TYMED_HGLOBAL.0 as u32 == 0 {
                return None;
            }
            self.formats
                .iter()
                .find(|f| f.cf as u32 == fmt.cfFormat as u32)
        }
    }

    #[allow(non_snake_case)]
    impl IDataObject_Impl for PerryDataObject_Impl {
        fn GetData(&self, pformatetcin: *const FORMATETC) -> windows::core::Result<STGMEDIUM> {
            let fmt = unsafe { &*pformatetcin };
            let Some(stored) = self.matches(fmt) else {
                return Err(DV_E_FORMATETC.into());
            };
            unsafe {
                let h = hglobal_from_bytes(&stored.bytes)?;
                Ok(STGMEDIUM {
                    tymed: TYMED_HGLOBAL.0 as u32,
                    u: windows::Win32::System::Com::STGMEDIUM_0 { hGlobal: h },
                    pUnkForRelease: std::mem::ManuallyDrop::new(None),
                })
            }
        }

        fn GetDataHere(
            &self,
            _pformatetc: *const FORMATETC,
            _pmedium: *mut STGMEDIUM,
        ) -> windows::core::Result<()> {
            Err(E_NOTIMPL.into())
        }

        fn QueryGetData(&self, pformatetc: *const FORMATETC) -> windows::core::HRESULT {
            let fmt = unsafe { &*pformatetc };
            if self.matches(fmt).is_some() {
                S_OK
            } else if fmt.tymed & TYMED_HGLOBAL.0 as u32 == 0 {
                DV_E_TYMED
            } else {
                DV_E_FORMATETC
            }
        }

        fn GetCanonicalFormatEtc(
            &self,
            _pformatectin: *const FORMATETC,
            pformatetcout: *mut FORMATETC,
        ) -> windows::core::HRESULT {
            if !pformatetcout.is_null() {
                unsafe {
                    (*pformatetcout).ptd = std::ptr::null_mut();
                }
            }
            E_NOTIMPL
        }

        fn SetData(
            &self,
            _pformatetc: *const FORMATETC,
            _pmedium: *const STGMEDIUM,
            _frelease: BOOL,
        ) -> windows::core::Result<()> {
            Err(E_NOTIMPL.into())
        }

        fn EnumFormatEtc(&self, _dwdirection: u32) -> windows::core::Result<IEnumFORMATETC> {
            // A real enumerator is optional for in-process source data objects;
            // targets we hand off to (Explorer, editors) call QueryGetData with
            // the formats they want. Return E_NOTIMPL like many sample sources.
            Err(E_NOTIMPL.into())
        }

        fn DAdvise(
            &self,
            _pformatetc: *const FORMATETC,
            _advf: u32,
            _padvsink: windows::core::Ref<'_, IAdviseSink>,
        ) -> windows::core::Result<u32> {
            Err(OLE_E_ADVISENOTSUPPORTED.into())
        }

        fn DUnadvise(&self, _dwconnection: u32) -> windows::core::Result<()> {
            Err(OLE_E_ADVISENOTSUPPORTED.into())
        }

        fn EnumDAdvise(&self) -> windows::core::Result<IEnumSTATDATA> {
            Err(OLE_E_ADVISENOTSUPPORTED.into())
        }
    }

    // -----------------------------------------------------------------------
    // IDropSource — copy-only, ends on left-button release.
    // -----------------------------------------------------------------------

    #[implement(IDropSource)]
    struct PerryDropSource;

    #[allow(non_snake_case)]
    impl IDropSource_Impl for PerryDropSource_Impl {
        fn QueryContinueDrag(
            &self,
            fescapepressed: BOOL,
            grfkeystate: MODIFIERKEYS_FLAGS,
        ) -> windows::core::HRESULT {
            if fescapepressed.as_bool() {
                return DRAGDROP_S_CANCEL;
            }
            // Left button released → drop.
            if grfkeystate.0 & MK_LBUTTON.0 == 0 {
                return DRAGDROP_S_DROP;
            }
            S_OK
        }

        fn GiveFeedback(&self, _dweffect: DROPEFFECT) -> windows::core::HRESULT {
            DRAGDROP_S_USEDEFAULTCURSORS
        }
    }

    // -----------------------------------------------------------------------
    // IDropTarget — accepts CF_UNICODETEXT / CF_HDROP / URL, copy effect.
    // -----------------------------------------------------------------------

    #[implement(IDropTarget)]
    struct PerryDropTarget {
        widget: i64,
    }

    #[allow(non_snake_case)]
    impl IDropTarget_Impl for PerryDropTarget_Impl {
        fn DragEnter(
            &self,
            _pdataobj: windows::core::Ref<'_, IDataObject>,
            _grfkeystate: MODIFIERKEYS_FLAGS,
            _pt: &POINTL,
            pdweffect: *mut DROPEFFECT,
        ) -> windows::core::Result<()> {
            unsafe {
                if !pdweffect.is_null() {
                    *pdweffect = DROPEFFECT_COPY;
                }
            }
            Ok(())
        }

        fn DragOver(
            &self,
            _grfkeystate: MODIFIERKEYS_FLAGS,
            _pt: &POINTL,
            pdweffect: *mut DROPEFFECT,
        ) -> windows::core::Result<()> {
            unsafe {
                if !pdweffect.is_null() {
                    *pdweffect = DROPEFFECT_COPY;
                }
            }
            Ok(())
        }

        fn DragLeave(&self) -> windows::core::Result<()> {
            Ok(())
        }

        fn Drop(
            &self,
            pdataobj: windows::core::Ref<'_, IDataObject>,
            _grfkeystate: MODIFIERKEYS_FLAGS,
            _pt: &POINTL,
            pdweffect: *mut DROPEFFECT,
        ) -> windows::core::Result<()> {
            unsafe {
                if !pdweffect.is_null() {
                    *pdweffect = DROPEFFECT_COPY;
                }
            }
            let Some(data) = pdataobj.as_ref() else {
                return Ok(());
            };
            let dropped = unsafe {
                Dropped {
                    text: read_text(data),
                    files: read_files(data),
                    urls: read_url(data).into_iter().collect(),
                }
            };
            drag_drop::deliver(self.widget, &dropped);
            Ok(())
        }
    }

    fn make_formatetc(cf: u16) -> FORMATETC {
        FORMATETC {
            cfFormat: cf,
            ptd: std::ptr::null_mut(),
            dwAspect: DVASPECT_CONTENT.0 as u32,
            lindex: -1,
            tymed: TYMED_HGLOBAL.0 as u32,
        }
    }

    /// Pull a UTF-16 string out of a CF-format HGLOBAL medium. The medium's
    /// payload is treated as a NUL-terminated wide string.
    unsafe fn read_wide_string(data: &IDataObject, cf: u16) -> Option<String> {
        let fmt = make_formatetc(cf);
        let medium = data.GetData(&fmt).ok()?;
        if medium.tymed != TYMED_HGLOBAL.0 as u32 {
            ReleaseStgMedium(&medium as *const _ as *mut _);
            return None;
        }
        let h = medium.u.hGlobal;
        let result = {
            let p = GlobalLock(h) as *const u16;
            if p.is_null() {
                None
            } else {
                let mut len = 0usize;
                while *p.add(len) != 0 {
                    len += 1;
                }
                let wide = std::slice::from_raw_parts(p, len);
                let s = String::from_utf16_lossy(wide);
                let _ = GlobalUnlock(h);
                Some(s)
            }
        };
        ReleaseStgMedium(&medium as *const _ as *mut _);
        result
    }

    unsafe fn read_text(data: &IDataObject) -> Option<String> {
        read_wide_string(data, CF_UNICODETEXT.0 as u16)
    }

    unsafe fn read_url(data: &IDataObject) -> Option<String> {
        read_wide_string(data, url_clipboard_format())
    }

    /// Read dropped file paths from a CF_HDROP medium via `DragQueryFileW`.
    unsafe fn read_files(data: &IDataObject) -> Vec<String> {
        let mut out = Vec::new();
        let fmt = make_formatetc(CF_HDROP.0 as u16);
        let Ok(medium) = data.GetData(&fmt) else {
            return out;
        };
        if medium.tymed == TYMED_HGLOBAL.0 as u32 {
            let h = medium.u.hGlobal;
            let locked = GlobalLock(h);
            if !locked.is_null() {
                let hdrop = HDROP(locked);
                let count = DragQueryFileW(hdrop, 0xFFFF_FFFF, None);
                for i in 0..count {
                    // First call with empty buffer returns the char count.
                    let needed = DragQueryFileW(hdrop, i, None);
                    if needed == 0 {
                        continue;
                    }
                    let mut buf = vec![0u16; needed as usize + 1];
                    let written = DragQueryFileW(hdrop, i, Some(&mut buf));
                    if written > 0 {
                        out.push(String::from_utf16_lossy(&buf[..written as usize]));
                    }
                }
                let _ = GlobalUnlock(h);
            }
        }
        ReleaseStgMedium(&medium as *const _ as *mut _);
        out
    }

    // -----------------------------------------------------------------------
    // Drag source: subclass the widget HWND to intercept WM_LBUTTONDOWN.
    // -----------------------------------------------------------------------

    pub(super) fn install_drag_subclass(hwnd: HWND) {
        unsafe {
            let _ = SetWindowSubclass(hwnd, Some(drag_subclass_proc), DRAG_SUBCLASS_ID, 0);
        }
    }

    unsafe extern "system" fn drag_subclass_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
        _id: usize,
        _refdata: usize,
    ) -> LRESULT {
        if msg == WM_LBUTTONDOWN {
            let widget = crate::widgets::find_handle_by_hwnd(hwnd);
            if drag_drop::is_source(widget) {
                start_drag(widget);
                // Drag handled the gesture; don't forward the button-down (the
                // OLE drag loop owns the mouse until release).
                return LRESULT(0);
            }
        }
        DefSubclassProc(hwnd, msg, wparam, lparam)
    }

    /// Run the OLE drag loop with what the program offers.
    fn start_drag(widget: i64) {
        let Some(dragged) = drag_drop::dragged(widget) else {
            return;
        };
        ensure_ole_initialized();

        let text = dragged.text.map(|text| StoredFormat {
            cf: CF_UNICODETEXT.0 as u16,
            bytes: wide_bytes(&text),
        });
        let file = dragged.file.map(|path| StoredFormat {
            cf: CF_HDROP.0 as u16,
            bytes: build_hdrop(&[path]),
        });
        let url = dragged.url.map(|url| StoredFormat {
            cf: url_clipboard_format(),
            bytes: wide_bytes(&url),
        });
        let formats = [text, file, url].into_iter().flatten().collect();

        let data: IDataObject = PerryDataObject { formats }.into();
        let source: IDropSource = PerryDropSource.into();
        let mut effect = DROPEFFECT_NONE;
        unsafe {
            let _ = DoDragDrop(&data, &source, DROPEFFECT_COPY, &mut effect);
        }
    }

    /// UTF-16 NUL-terminated bytes for a string (little-endian, native).
    fn wide_bytes(s: &str) -> Vec<u8> {
        let wide: Vec<u16> = to_wide(&s);
        let mut bytes = Vec::with_capacity(wide.len() * 2);
        for w in wide {
            bytes.extend_from_slice(&w.to_ne_bytes());
        }
        bytes
    }

    /// Build a CF_HDROP payload: a `DROPFILES` header followed by the
    /// double-NUL-terminated list of wide file paths.
    fn build_hdrop(paths: &[String]) -> Vec<u8> {
        use windows::Win32::UI::Shell::DROPFILES;
        let header_size = std::mem::size_of::<DROPFILES>();
        let mut list: Vec<u16> = Vec::new();
        for p in paths {
            list.extend(p.encode_utf16());
            list.push(0);
        }
        list.push(0); // final double-NUL terminator

        let mut out = vec![0u8; header_size + list.len() * 2];
        let df = DROPFILES {
            pFiles: header_size as u32,
            pt: POINT { x: 0, y: 0 },
            fNC: BOOL(0),
            fWide: BOOL(1),
        };
        unsafe {
            std::ptr::copy_nonoverlapping(
                &df as *const DROPFILES as *const u8,
                out.as_mut_ptr(),
                header_size,
            );
            std::ptr::copy_nonoverlapping(
                list.as_ptr() as *const u8,
                out.as_mut_ptr().add(header_size),
                list.len() * 2,
            );
        }
        out
    }

    // -----------------------------------------------------------------------
    // Drop target registration.
    // -----------------------------------------------------------------------

    pub(super) fn register_drop_target(hwnd: HWND, widget: i64) -> bool {
        ensure_ole_initialized();
        let target: IDropTarget = PerryDropTarget { widget }.into();
        unsafe {
            // It keeps its own reference to the target.
            RegisterDragDrop(hwnd, &target).is_ok()
        }
    }
}

perry_ui::export_drag_drop!(crate::drag_drop);

pub fn on_drop(widget: i64, callback: f64) {
    if let Some(hwnd) = crate::widgets::get_hwnd(widget) {
        if drag_drop::accept(widget, callback) && !imp::register_drop_target(hwnd, widget) {
            // Another call can try again.
            drag_drop::refuse(widget);
        }
    }
}

pub fn offer(widget: i64, offer: Offer, provider: f64) {
    if let Some(hwnd) = crate::widgets::get_hwnd(widget) {
        if drag_drop::offer(widget, offer, provider) {
            imp::install_drag_subclass(hwnd);
        }
    }
}
