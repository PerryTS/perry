//! `path.resolve(a, b, ...)` over all of its arguments in one pass.
//!
//! Node walks the arguments from the last to the first and stops once the
//! path is resolved (`posix.resolve`, `win32.resolve` in `lib/path.js`):
//! POSIX at the first rooted argument, win32 only once it has both an
//! absolute path and a device (a rooted `\\leaf` has no device, so the walk
//! goes on). An argument before that point is never read, so it is never
//! validated either, and on win32 an argument on another drive is skipped
//! without disturbing the ones before it. Neither rule survives folding the
//! arguments pairwise from the left, so the compiled call and the dynamic
//! dispatch both land here with the NaN-boxed arguments as one slice.
//!
//! Like [`super::join`], this allocates nothing on the GC heap until the
//! result string. POSIX reads each argument's bytes in place; win32 copies
//! the parts it keeps.

use super::join::{Normalizer, args_slice, is_win32_sep, with_out};
use crate::string::{StringHeader, with_string_value_bytes};

/// Node's `validateString(paths[i], \`paths[${i}]\`)`, then `read`. A
/// non-string throws a TypeError naming `paths[i]`
/// (`reject_paths_operand`).
fn read_path<R>(args: &[f64], i: usize, read: impl FnOnce(&[u8]) -> R) -> R {
    with_string_value_bytes(args[i], read)
        .unwrap_or_else(|| super::reject_paths_operand(args[i], i))
}

pub(crate) fn posix_resolve_values(args: &[f64]) -> *mut StringHeader {
    let mut first = args.len();
    let mut absolute = false;
    let mut cap = 2;
    while first > 0 && !absolute {
        first -= 1;
        let (len, rooted) = read_path(args, first, |b| (b.len(), b.first() == Some(&b'/')));
        cap += len + 1;
        absolute = rooted;
    }
    let cwd = if absolute {
        String::new()
    } else {
        super::posix_cwd()
    };
    cap += cwd.len() + 1;
    let absolute = absolute || cwd.starts_with('/');
    with_out(cap, |out| {
        let start = usize::from(absolute);
        if absolute {
            out[0] = b'/';
        }
        let mut norm = Normalizer::new(out, start, !absolute);
        norm.path(cwd.as_bytes(), |c| c == b'/');
        for i in first..args.len() {
            read_path(args, i, |b| norm.path(b, |c| c == b'/'));
        }
        let len = norm.len();
        if len == 0 {
            out[0] = b'.';
            return 1;
        }
        len
    })
}

/// The root of a win32 path: its device (`C:`, `\\server\share`, `\\?`, or
/// none), where the rest begins, and whether it is absolute.
struct Win32Root {
    device: Vec<u8>,
    end: usize,
    absolute: bool,
}

fn win32_root(path: &[u8]) -> Win32Root {
    let root = |device: &[u8], end: usize, absolute: bool| Win32Root {
        device: device.to_vec(),
        end,
        absolute,
    };
    let sep_at = |i: usize| path.get(i).is_some_and(|&c| is_win32_sep(c));
    if sep_at(0) {
        if !sep_at(1) {
            return root(b"", 1, true);
        }
        // `\\name\share`: a UNC or device root, when both names are there.
        let run = |from: usize, sep: bool| {
            path[from..]
                .iter()
                .position(|&c| is_win32_sep(c) != sep)
                .map_or(path.len(), |n| from + n)
        };
        let name_end = run(2, false);
        let share = run(name_end, true);
        if name_end == 2 || share == name_end || share == path.len() {
            return root(b"", 0, true);
        }
        let share_end = run(share, false);
        let name = &path[2..name_end];
        if name == b"." || name == b"?" {
            return root(&[br"\\", name].concat(), 4, true);
        }
        let device = [br"\\", name, br"\", &path[share..share_end]].concat();
        return root(&device, share_end, true);
    }
    if path.len() >= 2 && path[0].is_ascii_alphabetic() && path[1] == b':' {
        let absolute = sep_at(2);
        return root(&path[..2], 2 + usize::from(absolute), absolute);
    }
    root(b"", 0, false)
}

/// The directory a path that names no absolute directory starts from: the
/// process's, or the one of drive `device` (its root when the process has none
/// there).
fn win32_cwd(device: &[u8]) -> Vec<u8> {
    // The agent's directory in an embedded agent, the process's otherwise.
    let process_cwd = || {
        crate::agent_state::cwd()
            .map(|cwd| cwd.to_string_lossy().into_owned().into_bytes())
            .unwrap_or_default()
    };
    if device.is_empty() {
        return process_cwd();
    }
    let drive_cwd = std::str::from_utf8(device)
        .ok()
        .and_then(|drive| crate::agent_state::env::std_var(format!("={drive}")).ok())
        .filter(|cwd| !cwd.is_empty());
    let cwd = drive_cwd.map_or_else(process_cwd, String::into_bytes);
    let on_drive = cwd
        .get(..2)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case(device));
    if !on_drive && cwd.get(2) == Some(&b'\\') {
        return [device, br"\"].concat();
    }
    cwd
}

pub(crate) fn win32_resolve_values(args: &[f64]) -> *mut StringHeader {
    // The parts are collected by a function that reports a non-string operand
    // instead of throwing, so its buffers are dropped before the TypeError:
    // a throw does not run destructors, and would leak what was collected.
    let Win32Parts {
        device,
        tail,
        absolute,
    } = match win32_resolve_parts(args) {
        Ok(parts) => parts,
        Err(index) => super::reject_paths_operand(args[index], index),
    };
    let cap = device.len() + 2 + tail.iter().map(|part| part.len() + 1).sum::<usize>();
    with_out(cap, |out| {
        out[..device.len()].copy_from_slice(&device);
        let mut start = device.len();
        if absolute {
            out[start] = b'\\';
            start += 1;
        }
        let mut norm = Normalizer::new(out, start, !absolute);
        for part in tail.iter().rev() {
            norm.path(part, is_win32_sep);
        }
        let len = norm.len();
        for c in &mut out[start..len] {
            if *c == b'/' {
                *c = b'\\';
            }
        }
        if len == 0 {
            out[0] = b'.';
            return 1;
        }
        len
    })
}

struct Win32Parts {
    device: Vec<u8>,
    /// Last one first.
    tail: Vec<Vec<u8>>,
    absolute: bool,
}

/// The parts of the resolved path, or the index of the first operand read
/// that is not a string.
fn win32_resolve_parts(args: &[f64]) -> Result<Win32Parts, usize> {
    let mut device: Vec<u8> = Vec::new();
    let mut tail: Vec<Vec<u8>> = Vec::new();
    let mut absolute = false;
    // Returns whether the path is fully resolved.
    let mut take = |device: &mut Vec<u8>, path: &[u8]| {
        let root = win32_root(path);
        if !root.device.is_empty() {
            if device.is_empty() {
                *device = root.device;
            } else if !device.eq_ignore_ascii_case(&root.device) {
                return false;
            }
        }
        if !absolute {
            tail.push(path[root.end..].to_vec());
            absolute = root.absolute;
        }
        absolute && !device.is_empty()
    };
    let mut done = false;
    for i in (0..args.len()).rev() {
        match with_string_value_bytes(args[i], |path| !path.is_empty() && take(&mut device, path)) {
            Some(true) => {
                done = true;
                break;
            }
            Some(false) => {}
            None => return Err(i),
        }
    }
    if !done {
        let cwd = win32_cwd(&device);
        take(&mut device, &cwd);
    }
    Ok(Win32Parts {
        device,
        tail,
        absolute,
    })
}

/// `path.resolve(...)` with the platform's semantics (win32 on Windows
/// targets).
pub(crate) fn resolve_values(args: &[f64]) -> *mut StringHeader {
    if cfg!(windows) {
        win32_resolve_values(args)
    } else {
        posix_resolve_values(args)
    }
}

/// Compiled `path.resolve(a, b, ...)`: `n` NaN-boxed arguments at `args`.
///
/// # Safety
/// `args` points to `n` NaN-boxed values.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_path_resolve_values(args: *const f64, n: u32) -> *mut StringHeader {
    resolve_values(args_slice(args, n))
}

/// Compiled `path.win32.resolve(a, b, ...)`.
///
/// # Safety
/// `args` points to `n` NaN-boxed values.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_path_win32_resolve_values(
    args: *const f64,
    n: u32,
) -> *mut StringHeader {
    win32_resolve_values(args_slice(args, n))
}

/// Keepalive anchors: emitted only from generated code.
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_PATH_RESOLVE_VALUES: unsafe extern "C" fn(*const f64, u32) -> *mut StringHeader =
    js_path_resolve_values;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_PATH_WIN32_RESOLVE_VALUES: unsafe extern "C" fn(*const f64, u32) -> *mut StringHeader =
    js_path_win32_resolve_values;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::string::js_string_from_bytes;
    use crate::value::JSValue;

    fn resolve(win32: bool, parts: &[&str]) -> String {
        let _suppress = crate::gc::GcSuppressScope::new();
        let args: Vec<f64> = parts
            .iter()
            .map(|s| match JSValue::try_short_string(s.as_bytes()) {
                Some(v) if v.is_short_string() => f64::from_bits(v.bits()),
                _ => {
                    let ptr = js_string_from_bytes(s.as_ptr(), s.len() as u32);
                    f64::from_bits(JSValue::string_ptr(ptr).bits())
                }
            })
            .collect();
        let ptr = if win32 {
            win32_resolve_values(&args)
        } else {
            posix_resolve_values(&args)
        };
        with_string_value_bytes(f64::from_bits(JSValue::string_ptr(ptr).bits()), |bytes| {
            String::from_utf8(bytes.to_vec()).unwrap()
        })
        .unwrap()
    }

    /// Expected values are node's `path.posix.resolve` (v26).
    #[test]
    fn posix_resolve_matches_node() {
        for (parts, expected) in [
            (&["/"][..], "/"),
            (&["/a", "b"], "/a/b"),
            (&["a", "/b"], "/b"),
            (&["", "", "/b"], "/b"),
            (&["/a", "", "b/"], "/a/b"),
            (&["/a", "../..", "..", "b"], "/b"),
            (&["/a", "..", ".."], "/"),
            (&["/a", "/b", "../c", "./d"], "/c/d"),
            (&["//a//b", "c"], "/a/b/c"),
        ] {
            assert_eq!(resolve(false, parts), expected, "posix.resolve{parts:?}");
        }
        // The cwd is read here and again inside the resolver: hold the lock a
        // test that changes the process directory takes.
        let _cwd_lock = crate::test_support::process_cwd_test_lock();
        let cwd = super::super::posix_cwd();
        assert_eq!(resolve(false, &[]), cwd);
        assert_eq!(resolve(false, &["", "."]), cwd);
        assert_eq!(resolve(false, &["a", "", "..", "./b/"]), format!("{cwd}/b"));
        let long = resolve(false, &[&format!("/{}", "a".repeat(600)), "b", ".."]);
        assert_eq!(long.len(), 601, "spilled output buffer");
    }

    /// Expected values are node's `path.win32.resolve` (v26).
    #[test]
    fn win32_resolve_matches_node() {
        for (parts, expected) in [
            (&[r"C:\a", r"..\b"][..], r"C:\b"),
            (&[r"C:\"], r"C:\"),
            (&[r"C:\a", "D:b", "C:c"], r"C:\a\c"),
            (&[r"C:\a", r"D:\b", "c:c"], r"c:\a\c"),
            (&[r"C:\a", r"D:\b", r"\c"], r"D:\c"),
            (&[r"C:\a", "D:", "C:"], r"C:\a"),
            (&[r"C:\a", r"\b", "c:d"], r"c:\b\d"),
            (&["c:/blah\\blah", "d:/games", "c:../a"], r"c:\blah\a"),
            (&[r"C:\a", r"\\srv\share", r"\c"], r"\\srv\share\c"),
            (&[r"C:\a", r"\\srv\share\x", "C:y"], r"C:\a\y"),
            (&["//srv//share//", "x"], r"\\srv\share\x"),
            (&["//srv/share", "///a"], r"\\srv\share\a"),
            (&["//srv/share"], r"\\srv\share\"),
            (&[r"C:\a", "//only"], r"C:\only"),
            (&[r"C:\a", "//?/d", "x"], r"\\?\d\x"),
            (&[r"\\?\C:\x", "..", "y"], r"\\?\C:\y"),
            (&[r"C:\a", r"\\.\PHYS", "b"], r"\\.\PHYS\b"),
            (&[r"D:\x", r"\a", "", "b"], r"D:\a\b"),
            (&[r"\\server\share\base", r"\leaf"], r"\\server\share\leaf"),
        ] {
            assert_eq!(resolve(true, parts), expected, "win32.resolve{parts:?}");
        }
    }

    fn rejection(win32: bool, args: &[f64]) -> String {
        let caught = crate::exception::catch_thrown(|| {
            if win32 {
                win32_resolve_values(args)
            } else {
                posix_resolve_values(args)
            }
        })
        .expect_err("a non-string operand that is read throws");
        let addr = crate::value::js_nanbox_get_pointer(caught.value()) as usize;
        unsafe {
            assert!(crate::error::ptr_is_native_error(addr), "not an Error");
            let err = addr as *const crate::error::ErrorHeader;
            assert_eq!((*err).error_kind, crate::error::ERROR_KIND_TYPE_ERROR);
            let msg = (*err).message;
            let bytes = std::slice::from_raw_parts(
                crate::string::string_data(msg),
                (*msg).byte_len as usize,
            );
            String::from_utf8(bytes.to_vec()).unwrap()
        }
    }

    /// Node's `validateString(paths[i], \`paths[${i}]\`)` names the operand
    /// that was read and rejected (v26: `path.posix.resolve("/a", undefined)`
    /// rejects `paths[1]`; `resolve(1, true, "c")` rejects `paths[1]`, never
    /// reaching `paths[0]`; `win32.resolve(undefined, "\\leaf")` rejects
    /// `paths[0]`, because a rooted operand without a device does not stop
    /// the walk).
    #[test]
    fn a_rejected_operand_is_named_by_its_index() {
        let _suppress = crate::gc::GcSuppressScope::new();
        let undefined = f64::from_bits(crate::value::TAG_UNDEFINED);
        let text = |s: &str| {
            let ptr = js_string_from_bytes(s.as_ptr(), s.len() as u32);
            f64::from_bits(JSValue::string_ptr(ptr).bits())
        };
        let expected = |i: usize, received: &str| {
            format!("The \"paths[{i}]\" argument must be of type string. Received {received}")
        };
        assert_eq!(
            rejection(false, &[text("/a"), undefined]),
            expected(1, "undefined")
        );
        assert_eq!(
            rejection(
                false,
                &[1.0, f64::from_bits(crate::value::TAG_TRUE), text("c")]
            ),
            expected(1, "type boolean (true)")
        );
        assert_eq!(
            rejection(true, &[undefined, text("\\leaf")]),
            expected(0, "undefined")
        );
        assert_eq!(
            rejection(true, &[text("C:\\a"), undefined, text("b")]),
            expected(1, "undefined")
        );
        // An operand the walk does not reach is not validated.
        for win32 in [false, true] {
            let args = [undefined, text(if win32 { r"C:\b" } else { "/b" })];
            let ptr = if win32 {
                win32_resolve_values(&args)
            } else {
                posix_resolve_values(&args)
            };
            let got =
                with_string_value_bytes(f64::from_bits(JSValue::string_ptr(ptr).bits()), |b| {
                    String::from_utf8(b.to_vec()).unwrap()
                });
            assert_eq!(got.as_deref(), Some(if win32 { r"C:\b" } else { "/b" }));
        }
    }
}
