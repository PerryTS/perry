//! The install root of a program compiled with `--source-root-target @entry`.
//!
//! Such a program bakes no absolute module path. Every module path is baked as
//! [`INSTALL_ROOT_MARK`] followed by its path below `--source-root`, and the
//! mark stands for the directory the program is installed in, which is known
//! only at run time: the directory of the image that holds the program's
//! compiled code (an executable's directory, an agent framework's directory,
//! the app dylib's directory when the runtime comes from a separate provider
//! dylib). An iOS app's container path changes with every install and a Mac
//! app can be moved, so `__dirname` follows the image the way Node's follows
//! the file.
//!
//! Every entry point that receives marked text also receives an address in the
//! program's image: the constant the path is baked in, the frame's code
//! address, or the call site of [`js_install_path_literal`]. A runtime serves
//! one program, so the first such address fixes the root.
//!
//! The compiler routes every baked path through this module before the
//! program or a runtime registry sees it: string literals that carry the mark
//! go through [`js_install_path_literal`], and the path constants the runtime
//! is handed (module registrations, the entry path, frame labels) through
//! [`resolve`]. A program compiled without `@entry` carries no mark, so for it
//! [`resolve`] returns its input.

use std::borrow::Cow;
use std::path::PathBuf;
use std::sync::OnceLock;

/// Stands for the install root in baked paths. Led by a Unicode noncharacter,
/// so no real path or source text spells it by accident. The compiler's copy
/// is `perry_hir::source_remap::INSTALL_ROOT_MARK`; the two must agree.
pub const INSTALL_ROOT_MARK: &str = "\u{FDD0}perry:@entry";

static INSTALL_ROOT: OnceLock<String> = OnceLock::new();

/// The canonical directory of the image file that holds `program_addr`, an
/// address in the program's compiled code or constant data. Module keys are
/// canonical paths (`module_lookup_key`), so the root is too: on iOS `/var` is
/// a link to `/private/var`.
pub fn install_root(program_addr: *const u8) -> &'static str {
    INSTALL_ROOT.get_or_init(|| {
        // The image file itself is resolved first: a Mac framework is opened
        // through its `PerryCodeMain -> Versions/Current/PerryCodeMain` link,
        // and its code lives in `Versions/A`.
        let image = image_path_of(program_addr).map(|p| std::fs::canonicalize(&p).unwrap_or(p));
        let dir = image
            .as_ref()
            .and_then(|p| p.parent())
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("/"));
        root_text(&dir.to_string_lossy())
    })
}

/// `dir` the way baked paths are spelled: `/` between components, none at the
/// end, and without the verbatim prefix a canonical Windows path has, which
/// Node never shows.
fn root_text(dir: &str) -> String {
    let text = dir.replace('\\', "/");
    let text = match text.strip_prefix("//?/UNC/") {
        Some(share) => format!("//{share}"),
        None => text.strip_prefix("//?/").unwrap_or(&text).to_string(),
    };
    text.trim_end_matches('/').to_string()
}

/// `text` with `file://` + mark replaced by the URL of `root` (a drive path
/// needs a third slash, a share is the host), and every other mark by `root`.
fn replace_marks(text: &str, root: &str) -> String {
    let url = if root.starts_with("//") {
        format!("file:{root}")
    } else if root.as_bytes().get(1) == Some(&b':') {
        format!("file:///{root}")
    } else {
        format!("file://{root}")
    };
    text.replace(&format!("file://{INSTALL_ROOT_MARK}"), &url)
        .replace(INSTALL_ROOT_MARK, root)
}

/// `text` with every install-root mark replaced by the install root of the
/// program whose image holds `program_addr`.
pub fn resolve(text: &str, program_addr: *const u8) -> Cow<'_, str> {
    if text.contains(INSTALL_ROOT_MARK) {
        Cow::Owned(replace_marks(text, install_root(program_addr)))
    } else {
        Cow::Borrowed(text)
    }
}

/// A stack frame label: a `file://` URL label gets the root in URL form
/// (percent-encoded the way the compiler encodes the rest of the path), any
/// other label the root as is.
pub fn resolve_frame_label(label: &str, program_addr: *const u8) -> Cow<'_, str> {
    if !label.contains(INSTALL_ROOT_MARK) {
        return Cow::Borrowed(label);
    }
    if !label.starts_with("file://") {
        return resolve(label, program_addr);
    }
    let mut root = String::new();
    for byte in install_root(program_addr).bytes() {
        if byte <= b' ' || byte >= 0x7f || b"\"#%<>?`{}".contains(&byte) {
            root.push_str(&format!("%{byte:02X}"));
        } else {
            root.push(char::from(byte));
        }
    }
    Cow::Owned(replace_marks(label, &root))
}

/// [`resolve`] for a codegen byte constant.
pub fn resolve_bytes(bytes: &[u8], program_addr: *const u8) -> Cow<'_, str> {
    match String::from_utf8_lossy(bytes) {
        Cow::Borrowed(text) => resolve(text, program_addr),
        Cow::Owned(text) => Cow::Owned(resolve(&text, program_addr).into_owned()),
    }
}

/// Codegen FFI: the run-time value of a string literal that carries the
/// install-root mark (a baked `__dirname`, `import.meta.url`, CommonJS cache
/// key, ...). The compiler emits this call only for such literals, in program
/// code, so its call site names the program's image.
#[unsafe(no_mangle)]
#[inline(never)]
pub extern "C" fn js_install_path_literal(literal: f64) -> f64 {
    // SAFETY: level 0 is this frame's own return address. WebAssembly has no
    // return address and no image file; there the root falls back to "/".
    #[cfg(not(target_family = "wasm"))]
    let call_site = unsafe { llvm_returnaddress(0) };
    #[cfg(target_family = "wasm")]
    let call_site = std::ptr::null();
    let jv = crate::value::JSValue::from_bits(literal.to_bits());
    let mut sso = [0u8; crate::value::SHORT_STRING_MAX_LEN];
    let Some(bytes) = (unsafe { crate::string::js_string_key_bytes(jv, &mut sso) }) else {
        return literal;
    };
    let text = resolve_bytes(bytes, call_site).into_owned();
    let ptr = crate::string::js_string_from_bytes(text.as_ptr(), text.len() as u32);
    f64::from_bits(crate::value::JSValue::string_ptr(ptr).bits())
}

#[cfg(not(target_family = "wasm"))]
unsafe extern "llvm-intrinsic" {
    #[link_name = "llvm.returnaddress"]
    fn llvm_returnaddress(level: i32) -> *const u8;
}

/// The file of the image that holds `addr`.
#[cfg(unix)]
fn image_path_of(addr: *const u8) -> Option<PathBuf> {
    use std::os::unix::ffi::OsStrExt;
    let mut info: libc::Dl_info = unsafe { std::mem::zeroed() };
    let anchor = addr as *const libc::c_void;
    if unsafe { libc::dladdr(anchor, &mut info) } == 0 || info.dli_fname.is_null() {
        return std::env::current_exe().ok();
    }
    let name = unsafe { std::ffi::CStr::from_ptr(info.dli_fname) };
    let path = PathBuf::from(std::ffi::OsStr::from_bytes(name.to_bytes()));
    // glibc names the main executable by its argv[0] spelling (possibly
    // relative); the kernel's answer is absolute.
    if path.is_absolute() {
        Some(path)
    } else {
        std::env::current_exe().ok()
    }
}

#[cfg(windows)]
fn image_path_of(addr: *const u8) -> Option<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::System::LibraryLoader::{
        GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
        GetModuleFileNameW, GetModuleHandleExW,
    };
    let mut module = std::ptr::null_mut();
    let anchor = addr as *const u16;
    let flags =
        GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT;
    if unsafe { GetModuleHandleExW(flags, anchor, &mut module) } == 0 {
        return std::env::current_exe().ok();
    }
    let mut buf = vec![0u16; 32768];
    let n = unsafe { GetModuleFileNameW(module, buf.as_mut_ptr(), buf.len() as u32) } as usize;
    if n == 0 || n >= buf.len() {
        return std::env::current_exe().ok();
    }
    Some(PathBuf::from(std::ffi::OsString::from_wide(&buf[..n])))
}

#[cfg(not(any(unix, windows)))]
fn image_path_of(_addr: *const u8) -> Option<PathBuf> {
    std::env::current_exe().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unmarked_text_is_returned_as_is() {
        let here = unmarked_text_is_returned_as_is as *const u8;
        assert!(matches!(
            resolve("/srv/app/main.js", here),
            Cow::Borrowed(_)
        ));
    }

    #[test]
    fn every_mark_becomes_the_directory_of_this_image() {
        let exe_dir = std::fs::canonicalize(std::env::current_exe().unwrap().parent().unwrap());
        let exe_dir = root_text(&exe_dir.unwrap().to_string_lossy());
        let here = every_mark_becomes_the_directory_of_this_image as *const u8;
        assert_eq!(install_root(here), exe_dir);
        let baked = format!("file://{INSTALL_ROOT_MARK}/app/main.js {INSTALL_ROOT_MARK}");
        assert_eq!(
            resolve(&baked, here),
            replace_marks(&baked, &exe_dir)
        );
    }

    #[test]
    fn a_root_and_its_url_read_as_node_spells_them() {
        let baked = format!("file://{INSTALL_ROOT_MARK}/a.mjs {INSTALL_ROOT_MARK}/a.mjs");
        for (dir, expected) in [
            ("/srv/app/", "file:///srv/app/a.mjs /srv/app/a.mjs"),
            (r"\\?\C:\app", "file:///C:/app/a.mjs C:/app/a.mjs"),
            (
                r"\\?\UNC\host\share",
                "file://host/share/a.mjs //host/share/a.mjs",
            ),
        ] {
            assert_eq!(replace_marks(&baked, &root_text(dir)), expected);
        }
    }

    #[test]
    fn a_frame_url_gets_the_root_in_url_form() {
        let here = a_frame_url_gets_the_root_in_url_form as *const u8;
        let root = install_root(here).replace(' ', "%20");
        let label = format!("file://{INSTALL_ROOT_MARK}/lib/a%20b.mjs");
        assert_eq!(
            resolve_frame_label(&label, here),
            replace_marks(&format!("file://{INSTALL_ROOT_MARK}/lib/a%20b.mjs"), &root)
        );
        assert_eq!(resolve_frame_label("main", here), "main");
    }
}
