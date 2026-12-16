//! Photo-library image picker (issue #552) — macOS NSOpenPanel filtered
//! to common image UTIs. Returns an array of absolute filesystem paths.

use objc2::msg_send;
use objc2_app_kit::NSOpenPanel;
use objc2_foundation::{MainThreadMarker, NSArray, NSString};

unsafe extern "C" {
    fn js_run_stdlib_pump();
    fn js_promise_run_microtasks() -> i32;
}

pub fn pick(max_count: f64, allow_multiple: f64, callback: f64) {
    let _mtm = MainThreadMarker::new().expect("perry/ui must run on the main thread");
    let allow_multi = !allow_multiple.is_nan() && allow_multiple != 0.0
        || allow_multiple.to_bits() == 0x7FFC_0000_0000_0004; // TAG_TRUE
    let max = if max_count > 0.0 {
        max_count as usize
    } else {
        0
    };

    unsafe {
        let panel: objc2::rc::Retained<NSOpenPanel> = msg_send![
            objc2::runtime::AnyClass::get(c"NSOpenPanel").unwrap(),
            openPanel
        ];
        panel.setCanChooseFiles(true);
        panel.setCanChooseDirectories(false);
        panel.setAllowsMultipleSelection(allow_multi);

        // Restrict to common image extensions. Keeps the impl simple and
        // avoids the deprecated NSImage.imageTypes (UTType) ladder.
        let extensions = [
            "jpg", "jpeg", "png", "gif", "heic", "heif", "webp", "tiff", "bmp",
        ];
        let ns_strings: Vec<objc2::rc::Retained<NSString>> =
            extensions.iter().map(|s| NSString::from_str(s)).collect();
        let refs: Vec<&NSString> = ns_strings.iter().map(|s| s.as_ref()).collect();
        let array = NSArray::from_slice(&refs);
        let _: () = msg_send![&*panel, setAllowedFileTypes: &*array];

        let response: isize = msg_send![&*panel, runModal];

        // Build result array.
        let mut paths: Vec<String> = Vec::new();
        if response == 1 {
            let urls = panel.URLs();
            let len = urls.len();
            for i in 0..len {
                if max > 0 && paths.len() >= max {
                    break;
                }
                let url = &urls.objectAtIndex(i);
                let path_str: objc2::rc::Retained<NSString> = msg_send![url, path];
                paths.push(path_str.to_string());
            }
        }

        js_run_stdlib_pump();
        js_promise_run_microtasks();

        perry_ui::js::call(callback, || perry_ui::js::strings(&paths));
    }
}
