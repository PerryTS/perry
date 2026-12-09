//! Path module - provides path manipulation utilities
//!
//! Node parity: on win32 `path === path.win32`, so the DEFAULT `js_path_*`
//! entry points dispatch on `cfg!(windows)` at runtime — win32 semantics on
//! Windows targets, POSIX everywhere else. The explicit sub-namespaces stay
//! pinned regardless of platform: `path.win32.*` → `js_path_win32_*`,
//! `path.posix.*` → the `js_path_posix_*` family (the pre-dispatch POSIX
//! bodies of the default entry points). `cfg!` (not `#[cfg]`) keeps both
//! families compiled on every host so neither side can rot unnoticed.

use std::path::Path;

use crate::string::{js_string_from_bytes, js_string_materialize_to_heap, StringHeader};

/// Helper to extract string from StringHeader pointer
unsafe fn string_from_header(ptr: *const StringHeader) -> Option<String> {
    let header = crate::value::addr_class::try_read_string_header(ptr)?;
    let len = header.byte_len as usize;
    let data_ptr = (ptr as *const u8).add(std::mem::size_of::<StringHeader>());
    let bytes = std::slice::from_raw_parts(data_ptr, len);
    std::str::from_utf8(bytes).ok().map(|s| s.to_string())
}

/// Helper to create a JS string from a Rust string
fn string_to_js(s: &str) -> *mut StringHeader {
    let bytes = s.as_bytes();
    js_string_from_bytes(bytes.as_ptr(), bytes.len() as u32)
}

fn split_extension(base: &str) -> (String, String) {
    if base.is_empty() || base == "." || base == ".." {
        return (String::new(), base.to_string());
    }
    match base.rfind('.') {
        Some(0) | None => (String::new(), base.to_string()),
        Some(dot) => (base[dot..].to_string(), base[..dot].to_string()),
    }
}

fn parse_posix_components(path_str: &str) -> (String, String, String, String, String) {
    if path_str.is_empty() {
        return (
            String::new(),
            String::new(),
            String::new(),
            String::new(),
            String::new(),
        );
    }

    let root = if path_str.starts_with('/') { "/" } else { "" }.to_string();
    let root_len = root.len();
    let bytes = path_str.as_bytes();
    let mut end = bytes.len();
    while end > root_len && bytes[end - 1] == b'/' {
        end -= 1;
    }
    if end == root_len && root_len > 0 {
        return (
            root.clone(),
            root,
            String::new(),
            String::new(),
            String::new(),
        );
    }

    let trimmed = &path_str[..end];
    let sep = trimmed.rfind('/');
    let base_start = sep.map_or(0, |idx| idx + 1);
    let base = trimmed[base_start..].to_string();
    let dir = match sep {
        Some(0) => "/".to_string(),
        Some(idx) => path_str[..idx].to_string(),
        None => String::new(),
    };
    let (ext, name) = split_extension(&base);
    (root, dir, base, ext, name)
}

pub(crate) fn throw_invalid_path_arg_type() -> ! {
    let msg = b"The \"path\" argument must be of type string.";
    let s = js_string_from_bytes(msg.as_ptr(), msg.len() as u32);
    crate::node_submodules::register_error_code_pub(s, "ERR_INVALID_ARG_TYPE");
    crate::exception::throw_core(crate::error::CoreError::type_error(s))
}

// The operands of a `path` method call (the dispatch arms of
// native_module_dispatch/dispatch_m_p.rs). A string operand is read as its
// text only (`js_string_materialize_to_heap`, `join::with_string_value_bytes`);
// another value throws a fresh TypeError ERR_INVALID_ARG_TYPE whose message
// names no operand (`throw_invalid_path_arg_type`): no property of an operand
// is read and none is coerced. Nothing is kept, nothing else is called, `this`
// is not read; `resolve` also reads the host's working directory.

/// Operand `n` as a string header; a missing or non-string one throws.
pub(crate) fn path_arg_str(args: &[f64], n: usize) -> *const StringHeader {
    if let Some(&v) = args.get(n) {
        let ptr = js_string_materialize_to_heap(v);
        if !ptr.is_null() {
            return ptr;
        }
    }
    throw_invalid_path_arg_type()
}

crate::realm_decl! { "node:path/posix.join", effects = { stores(fresh); returns(prim(str)) } }
/// `path.posix.join(...segments)`: string segments (else a TypeError, no
/// program code runs), a string.
pub(crate) fn path_posix_join_args(args: &[f64]) -> *mut StringHeader {
    path_join_args(args, false)
}

crate::realm_decl! { "node:path/win32.join", effects = { stores(fresh); returns(prim(str)) } }
/// `path.win32.join(...segments)`: as `path_posix_join_args`, win32 rules.
pub(crate) fn path_win32_join_args(args: &[f64]) -> *mut StringHeader {
    path_join_args(args, true)
}

crate::realm_decl! { "node:path.join", effects = { stores(fresh); returns(prim(str)) } }
/// `path.join(...segments)` of the posix or win32 family.
pub(crate) fn path_join_args(args: &[f64], win32: bool) -> *mut StringHeader {
    if win32 {
        join::win32_join_values(args)
    } else {
        join::posix_join_values(args)
    }
}

crate::realm_decl! { "node:path.resolve", effects = { stores(fresh); returns(prim(str)) } }
/// `path.resolve(...segments)`: `"."` with no operand, else each operand
/// joined with reset-on-absolute, then resolved against the working directory.
pub(crate) fn path_resolve_args(args: &[f64], win32: bool) -> *mut StringHeader {
    let mut result = if args.is_empty() {
        js_string_from_bytes(b".".as_ptr(), 1)
    } else {
        path_arg_str(args, 0) as *mut StringHeader
    };
    for i in 1..args.len() {
        let segment = path_arg_str(args, i);
        result = if win32 {
            js_path_win32_resolve_join(result, segment)
        } else {
            js_path_posix_resolve_join(result, segment)
        };
    }
    if win32 {
        js_path_win32_resolve(result)
    } else {
        js_path_posix_resolve(result)
    }
}

crate::realm_decl! { "node:path.basename", effects = { stores(fresh); returns(prim(str)) } }
/// `path.basename(path[, suffix])`: an undefined or missing suffix is none.
pub(crate) fn path_basename_args(args: &[f64], win32: bool) -> *mut StringHeader {
    let path = path_arg_str(args, 0);
    let ext = match args.get(1) {
        None => std::ptr::null(),
        Some(&v) if crate::value::JSValue::from_bits(v.to_bits()).is_undefined() => {
            std::ptr::null()
        }
        Some(_) => path_arg_str(args, 1),
    };
    match (win32, ext.is_null()) {
        (true, true) => js_path_win32_basename(path),
        (true, false) => js_path_win32_basename_ext(path, ext),
        (false, true) => js_path_posix_basename(path),
        (false, false) => js_path_posix_basename_ext(path, ext),
    }
}

fn string_from_header_or_throw(ptr: *const StringHeader) -> String {
    unsafe { string_from_header(ptr) }.unwrap_or_else(|| throw_invalid_path_arg_type())
}

fn optional_suffix_from_header_or_throw(ptr: *const StringHeader) -> String {
    let undefined_handle = (crate::value::TAG_UNDEFINED & crate::value::POINTER_MASK) as usize;
    if ptr as usize == undefined_handle {
        String::new()
    } else {
        string_from_header_or_throw(ptr)
    }
}

pub(crate) fn posix_cwd() -> String {
    let cwd = crate::agent_state::cwd()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default();
    #[cfg(windows)]
    {
        let cwd = cwd.replace('\\', "/");
        return cwd[cwd.find('/').unwrap_or(cwd.len())..].to_string();
    }
    #[cfg(not(windows))]
    cwd
}

pub(crate) fn resolve_posix_str(path_str: &str) -> String {
    let mut resolved = if path_str.is_empty() {
        posix_cwd()
    // POSIX absoluteness is lexical (a leading `/`). `Path::is_absolute()`
    // is byte-identical on Unix hosts but host-dependent on Windows (it
    // would treat `C:\x` as absolute and `/x` as relative), which would
    // break the pinned `path.posix.resolve` on Windows targets.
    } else if path_str.starts_with('/') {
        normalize_str(path_str)
    } else {
        normalize_str(&format!("{}/{}", posix_cwd(), path_str))
    };
    while resolved.len() > 1 && resolved.ends_with('/') {
        resolved.pop();
    }
    resolved
}

/// Result of splitting a win32 path into its root and remainder.
///
/// The `prefix` is the "root" portion in Node's sense:
///   - `""` for a drive-less relative path (`foo\bar`)
///   - `"C:"` for a drive-relative path (`C:foo`)
///   - `"C:\"` for a drive-absolute path (`C:\foo`)
///   - `"\"` for a rooted path with no drive (`\foo`) — uncommon but legal
///   - `"\\server\share\"` for a UNC path
///   - `"\\?\..."` device prefix preserved verbatim through to the next
///     separator after the namespace marker
///
/// `is_absolute` is true only when the prefix anchors the path
/// (drive+sep, UNC, device path, or a leading separator with no drive).
/// `rest` is everything after the prefix.
struct Win32Split<'a> {
    prefix: &'a str,
    is_absolute: bool,
    rest: &'a str,
}

fn is_win32_sep(c: char) -> bool {
    c == '\\' || c == '/'
}

fn split_win32(input: &str) -> Win32Split<'_> {
    let bytes = input.as_bytes();
    let len = bytes.len();

    // UNC or device path: starts with two separators.
    if len >= 2 && is_win32_sep(bytes[0] as char) && is_win32_sep(bytes[1] as char) {
        // Scan for the next two non-separator-bounded segments
        // (\\server\share).
        let mut i = 2;
        // Find end of server segment.
        let server_start = i;
        while i < len && !is_win32_sep(bytes[i] as char) {
            i += 1;
        }
        let server_end = i;
        // Skip separators between server and share.
        while i < len && is_win32_sep(bytes[i] as char) {
            i += 1;
        }
        let share_start = i;
        while i < len && !is_win32_sep(bytes[i] as char) {
            i += 1;
        }
        let share_end = i;
        if server_end > server_start && share_end > share_start {
            // Have both server and share — UNC root is the whole
            // prefix including a trailing backslash even if input had
            // no separator after the share.
            return Win32Split {
                prefix: &input[..share_end],
                is_absolute: true,
                rest: &input[share_end..],
            };
        }
        // Malformed UNC (no share) — treat the leading double-sep as
        // a root separator without a drive. This matches Node, which
        // returns rooted but non-UNC results for "\\\\foo" alone.
        return Win32Split {
            prefix: "",
            is_absolute: true,
            rest: input,
        };
    }

    // Drive letter: single ASCII letter followed by `:`.
    if len >= 2 && bytes[1] == b':' && (bytes[0] as char).is_ascii_alphabetic() {
        let drive = &input[..2];
        let after = &input[2..];
        if !after.is_empty() && is_win32_sep(after.as_bytes()[0] as char) {
            // "C:\foo" — drive-absolute.
            return Win32Split {
                prefix: drive,
                is_absolute: true,
                rest: after,
            };
        }
        // "C:foo" — drive-relative (NOT absolute).
        return Win32Split {
            prefix: drive,
            is_absolute: false,
            rest: after,
        };
    }

    // Leading separator with no drive ("\foo") — rooted but driveless.
    if len >= 1 && is_win32_sep(bytes[0] as char) {
        return Win32Split {
            prefix: "",
            is_absolute: true,
            rest: input,
        };
    }

    // Plain relative path.
    Win32Split {
        prefix: "",
        is_absolute: false,
        rest: input,
    }
}

fn is_win32_drive_prefix(prefix: &str) -> bool {
    let bytes = prefix.as_bytes();
    bytes.len() == 2 && bytes[1] == b':' && bytes[0].is_ascii_alphabetic()
}

/// Win32 normalization. Treats both `/` and `\` as separators (matching
/// Node), preserves a leading drive letter (`C:`), collapses repeated
/// separators, resolves `.` and `..`, and emits backslash separators.
fn normalize_win32_str(input: &str) -> String {
    if input.is_empty() {
        return ".".to_string();
    }
    // Node fast-path: a single char is either the root separator or itself.
    if input.len() == 1 {
        let c = input.as_bytes()[0] as char;
        return if is_win32_sep(c) {
            "\\".to_string()
        } else {
            input.to_string()
        };
    }

    let split = split_win32(input);
    let is_absolute = split.is_absolute;
    let rest = split.rest;
    // A non-empty prefix is Node's "device" — a drive (`C:`) or a
    // UNC/long-path root (`\\server\share`, `\\?\C:`).
    let has_device = !split.prefix.is_empty();
    let prefix_is_unc = split.prefix.starts_with('\\') || split.prefix.starts_with('/');
    let device: String = if prefix_is_unc {
        // Re-emit the UNC/device root with backslash separators.
        split
            .prefix
            .chars()
            .map(|c| if c == '/' { '\\' } else { c })
            .collect()
    } else {
        split.prefix.to_string()
    };

    // Collapse `.`/`..`/duplicate-separator segments in the remainder.
    let mut out: Vec<&str> = Vec::new();
    for seg in rest.split(is_win32_sep) {
        if seg.is_empty() || seg == "." {
            continue;
        }
        if seg == ".." {
            if let Some(last) = out.last() {
                if *last == ".." {
                    out.push("..");
                } else {
                    out.pop();
                }
            } else if !is_absolute {
                out.push("..");
            }
            continue;
        }
        out.push(seg);
    }
    let mut tail = out.join("\\");

    // #1728: an empty tail on a non-absolute ref becomes `.` — so `C:` → `C:.`
    // (the drive's cwd, not its root) and `.\` → `.`, never an empty string.
    if tail.is_empty() && !is_absolute {
        tail = ".".to_string();
    }
    // #1728: preserve a trailing separator the input carried, matching Node
    // (`.\` → `.\`, `C:\foo\` → `C:\foo\`). Only meaningful with a non-empty tail.
    let input_trailing_sep = input.chars().next_back().is_some_and(is_win32_sep);
    if !tail.is_empty() && input_trailing_sep {
        tail.push('\\');
    }

    // Assemble device + root separator + tail (mirrors Node's win32 normalize).
    if !has_device {
        if is_absolute {
            return if tail.is_empty() {
                "\\".to_string()
            } else {
                format!("\\{}", tail)
            };
        }
        return tail;
    }
    if is_absolute {
        // Drive-absolute (`C:\...`) or UNC/device root (`\\server\share`,
        // `\\?\C:`): a bare root still keeps its trailing separator (#1728).
        return if tail.is_empty() {
            format!("{}\\", device)
        } else {
            format!("{}\\{}", device, tail)
        };
    }
    // Drive-relative (`C:foo`, `C:.`) — no separator between device and tail.
    format!("{}{}", device, tail)
}

fn posix_cwd_as_win32_path() -> String {
    crate::agent_state::cwd()
        .map(|cwd| cwd.to_string_lossy().replace('/', "\\"))
        .unwrap_or_else(|_| "\\".to_string())
}

fn join_win32_paths(base: &str, tail: &str) -> String {
    if tail.is_empty() {
        base.to_string()
    } else if base.ends_with('\\') || base.ends_with('/') {
        format!("{}{}", base, tail)
    } else {
        format!("{}\\{}", base, tail)
    }
}

pub(crate) fn resolve_win32_str(path_str: &str) -> String {
    win32_resolve_inner(path_str)
}

fn win32_resolve_inner(path_str: &str) -> String {
    let split = split_win32(path_str);
    if split.is_absolute {
        if split.prefix.is_empty() {
            let cwd = posix_cwd_as_win32_path();
            let device = split_win32(&cwd).prefix;
            return normalize_win32_str(&format!("{}{}", device, path_str));
        }
        return normalize_win32_str(path_str);
    }

    let cwd = posix_cwd_as_win32_path();
    let path = if split.prefix.is_empty() {
        join_win32_paths(&cwd, path_str)
    } else {
        // Drive-relative input (`C:foo`) — Node resolves it against the cwd
        // of that drive.
        let cwd_split = split_win32(&cwd);
        if cwd_split.prefix.eq_ignore_ascii_case(split.prefix) {
            // Windows host: the cwd is already on the input's drive.
            join_win32_paths(&cwd, split.rest)
        } else if cwd_split.prefix.is_empty() {
            // POSIX host: the cwd is driveless — graft the input's drive
            // onto it (historical behavior, pinned by the fixtures).
            let drive_cwd = format!("{}{}", split.prefix, cwd);
            join_win32_paths(&drive_cwd, split.rest)
        } else {
            // Windows host, cwd on a DIFFERENT drive: fall back to that
            // drive's root, matching Node when it has no per-drive cwd.
            // (Pre-fix this grafted `C:` onto `C:\...`, yielding
            // `C:C:\...` garbage on Windows hosts.)
            join_win32_paths(&format!("{}\\", split.prefix), split.rest)
        }
    };
    normalize_win32_str(&path)
}

crate::realm_decl! { "node:path.dirname", effects = { stores(fresh); returns(prim(str)) } }
/// Get directory name from path — Node's `path.posix.dirname`, which is purely
/// lexical. The previous implementation delegated to Rust's `Path::parent()`,
/// whose OS path semantics normalize components away and disagree with Node
/// (`dirname("a/./b")` → `"a"` instead of `"a/."`, `dirname("a//b")` → `"a"`
/// instead of `"a/"`, `dirname("/.")` → `"."` instead of `"/"`). The root
/// (`"/"` → `"/"`, `"///"` → `"/"`) and the two-leading-slash case
/// (`"//foo"` → `"//"`) both fall out of the algorithm.
#[unsafe(no_mangle)]
pub extern "C" fn js_path_dirname(path_ptr: *const StringHeader) -> *mut StringHeader {
    if cfg!(windows) {
        let path_str = string_from_header_or_throw(path_ptr);
        return string_to_js(&win32_dirname_inner(&path_str));
    }
    js_path_posix_dirname(path_ptr)
}

/// Pinned `path.posix.dirname` — see the dirname doc comment above.
pub(crate) fn js_path_posix_dirname(path_ptr: *const StringHeader) -> *mut StringHeader {
    let path_str = string_from_header_or_throw(path_ptr);
    string_to_js(&posix_dirname_inner(&path_str))
}

/// Get base name (file name) from path
#[unsafe(no_mangle)]
pub extern "C" fn js_path_basename(path_ptr: *const StringHeader) -> *mut StringHeader {
    if cfg!(windows) {
        let path_str = string_from_header_or_throw(path_ptr);
        return string_to_js(&win32_basename_inner(&path_str));
    }
    js_path_posix_basename(path_ptr)
}

/// Pinned `path.posix.basename(path)`.
pub(crate) fn js_path_posix_basename(path_ptr: *const StringHeader) -> *mut StringHeader {
    let path_str = string_from_header_or_throw(path_ptr);
    string_to_js(posix_basename_inner(&path_str))
}

crate::realm_decl! { "node:path.extname", effects = { stores(fresh); returns(prim(str)) } }
/// Get file extension from path (including the dot)
#[unsafe(no_mangle)]
pub extern "C" fn js_path_extname(path_ptr: *const StringHeader) -> *mut StringHeader {
    if cfg!(windows) {
        let path_str = string_from_header_or_throw(path_ptr);
        let (ext, _) = split_extension(&win32_basename_inner(&path_str));
        return string_to_js(&ext);
    }
    js_path_posix_extname(path_ptr)
}

/// Pinned `path.posix.extname(path)`.
pub(crate) fn js_path_posix_extname(path_ptr: *const StringHeader) -> *mut StringHeader {
    let path_str = string_from_header_or_throw(path_ptr);

    let path = Path::new(&path_str);
    match path.extension() {
        Some(ext) => {
            let mut result = String::from(".");
            result.push_str(&ext.to_string_lossy());
            string_to_js(&result)
        }
        None => string_to_js(""),
    }
}

crate::realm_decl! { "node:path.isAbsolute", effects = { stores(fresh); returns(prim(bool)) } }
/// Check if path is absolute
#[unsafe(no_mangle)]
pub extern "C" fn js_path_is_absolute(path_ptr: *const StringHeader) -> i32 {
    if cfg!(windows) {
        let path_str = string_from_header_or_throw(path_ptr);
        return if !path_str.is_empty() && split_win32(&path_str).is_absolute {
            1
        } else {
            0
        };
    }
    js_path_posix_is_absolute(path_ptr)
}

// `node:path`'s own `isAbsolute` on a POSIX host (path === path.posix): a
// string argument (else a TypeError, no program code runs), a boolean.
crate::realm_decl! { "node:path/posix.isAbsolute", effects = { stores(fresh); returns(prim(bool)) } }
/// Pinned `path.posix.isAbsolute(path)` — lexical `/` prefix check.
/// (`Path::is_absolute()` is byte-identical on Unix hosts but would apply
/// win32 rules when the runtime is built for Windows.)
pub(crate) fn js_path_posix_is_absolute(path_ptr: *const StringHeader) -> i32 {
    let path_str = string_from_header_or_throw(path_ptr);
    if path_str.starts_with('/') {
        1
    } else {
        0
    }
}

/// Resolve path to absolute path
#[unsafe(no_mangle)]
pub extern "C" fn js_path_resolve(path_ptr: *const StringHeader) -> *mut StringHeader {
    if cfg!(windows) {
        let path_str = string_from_header_or_throw(path_ptr);
        return string_to_js(&win32_resolve_inner(&path_str));
    }
    js_path_posix_resolve(path_ptr)
}

/// Pinned `path.posix.resolve(path)`.
pub(crate) fn js_path_posix_resolve(path_ptr: *const StringHeader) -> *mut StringHeader {
    let path_str = string_from_header_or_throw(path_ptr);
    string_to_js(&resolve_posix_str(&path_str))
}

/// Normalize a path: collapse `.` segments, resolve `..`, dedupe separators.
fn normalize_str(input: &str) -> String {
    if input.is_empty() {
        return ".".to_string();
    }
    let is_absolute = input.starts_with('/');
    let trailing_slash = input.ends_with('/');
    let mut out: Vec<&str> = Vec::new();
    for seg in input.split('/') {
        if seg.is_empty() || seg == "." {
            continue;
        }
        if seg == ".." {
            // Pop unless we're at root and absolute, or the previous segment is also ".."
            if let Some(last) = out.last() {
                if *last == ".." {
                    out.push("..");
                } else {
                    out.pop();
                }
            } else if !is_absolute {
                out.push("..");
            }
            continue;
        }
        out.push(seg);
    }
    let mut result = if is_absolute {
        String::from("/")
    } else {
        String::new()
    };
    result.push_str(&out.join("/"));
    if result.is_empty() {
        // Node keeps the trailing separator even when everything normalized away:
        // `normalize("./") === "./"` (only a bare `normalize("") === "."`).
        return if trailing_slash {
            "./".to_string()
        } else {
            ".".to_string()
        };
    }
    if trailing_slash && !result.ends_with('/') {
        result.push('/');
    }
    result
}

/// Node's `path.posix.basename` is a purely LEXICAL string operation: the last
/// non-empty `/`-delimited segment, with `.` and `..` treated as ordinary segment
/// names (`basename(".") === "."`, `basename("a/..") === ".."`).
///
/// Rust's `Path::file_name()` applies OS path semantics instead and cannot be used
/// here: it returns `None` for `.`, `..`, and any path whose last component is
/// `..` (so those yielded `""`), and it silently DROPS a `.` component —
/// `Path::new("a/.").file_name()` is `Some("a")`, which returned the PARENT.
/// Mirrors [`win32_basename_inner`], which was already lexical (and correct).
fn posix_basename_inner(input: &str) -> &str {
    input.split('/').rfind(|s| !s.is_empty()).unwrap_or("")
}

/// Node's `path.posix.basename(path, ext)` — ported from `lib/path.js`, QUIRKS
/// INCLUDED. The ext branch is deliberately not "lexical basename minus the
/// suffix": Node scans backwards matching `ext` byte-by-byte and, when the match
/// is abandoned or the component start is reached, falls back to indices that can
/// span trailing separators. The observable consequence is
/// `basename("/x/", ".x") === "x/"` — trailing slash and all. A simplified
/// "strip the suffix" version disagrees with Node here.
fn posix_basename_ext_inner(path: &str, ext: &str) -> String {
    let bytes = path.as_bytes();
    let ext_b = ext.as_bytes();
    if ext_b.is_empty() || ext_b.len() > bytes.len() {
        return posix_basename_inner(path).to_string();
    }
    if ext == path {
        return String::new();
    }

    let mut start: usize = 0;
    let mut end: isize = -1;
    let mut matched_slash = true;
    let mut ext_idx: isize = ext_b.len() as isize - 1;
    let mut first_non_slash_end: isize = -1;

    for i in (0..bytes.len()).rev() {
        let code = bytes[i];
        if code == b'/' {
            // Only a separator that is NOT part of a trailing run ends the scan.
            if !matched_slash {
                start = i + 1;
                break;
            }
        } else {
            if first_non_slash_end == -1 {
                matched_slash = false;
                first_non_slash_end = (i + 1) as isize;
            }
            if ext_idx >= 0 {
                if code == ext_b[ext_idx as usize] {
                    ext_idx -= 1;
                    if ext_idx == -1 {
                        end = i as isize;
                    }
                } else {
                    // Suffix didn't match — the result is the whole component.
                    ext_idx = -1;
                    end = first_non_slash_end;
                }
            }
        }
    }

    if start as isize == end {
        end = first_non_slash_end;
    } else if end == -1 {
        end = bytes.len() as isize;
    }
    let end = end.max(0) as usize;
    // Byte indices land on char boundaries for well-formed input, but never risk a
    // panic on an odd UTF-8 split: fall back to the plain lexical basename.
    if start > end || !path.is_char_boundary(start) || !path.is_char_boundary(end) {
        return posix_basename_inner(path).to_string();
    }
    path[start..end].to_string()
}

/// Node's `path.posix.dirname`, ported from `lib/path.js`. Also purely lexical —
/// `dirname("a/./b") === "a/."` and `dirname("a//b") === "a/"`, neither of which
/// Rust's `Path::parent()` produces (it normalizes the `.` and the empty segment
/// away, giving `"a"` for both).
fn posix_dirname_inner(path: &str) -> String {
    if path.is_empty() {
        return ".".to_string();
    }
    let bytes = path.as_bytes();
    let has_root = bytes[0] == b'/';
    let mut end: Option<usize> = None;
    let mut matched_slash = true;
    // Scan back to index 1 (never 0 — a leading `/` is the root, not a separator).
    for i in (1..bytes.len()).rev() {
        if bytes[i] == b'/' {
            if !matched_slash {
                end = Some(i);
                break;
            }
        } else {
            matched_slash = false;
        }
    }
    match end {
        None => {
            if has_root {
                "/".to_string()
            } else {
                ".".to_string()
            }
        }
        // Node preserves exactly two leading slashes: `dirname("//foo") === "//"`.
        Some(1) if has_root => "//".to_string(),
        // `end` is the byte index of an ASCII `/`, so this is a char boundary.
        Some(end) => path[..end].to_string(),
    }
}

crate::realm_decl! { "node:path.normalize", effects = { stores(fresh); returns(prim(str)) } }
#[unsafe(no_mangle)]
pub extern "C" fn js_path_normalize(path_ptr: *const StringHeader) -> *mut StringHeader {
    if cfg!(windows) {
        let path_str = string_from_header_or_throw(path_ptr);
        return string_to_js(&normalize_win32_str(&path_str));
    }
    js_path_posix_normalize(path_ptr)
}

/// Pinned `path.posix.normalize(path)`.
pub(crate) fn js_path_posix_normalize(path_ptr: *const StringHeader) -> *mut StringHeader {
    let path_str = string_from_header_or_throw(path_ptr);
    string_to_js(&normalize_str(&path_str))
}

/// Validate that a `path.relative` operand is a string, materializing it to a
/// heap `StringHeader`. Throws `TypeError [ERR_INVALID_ARG_TYPE]` naming the
/// offending argument (`from` / `to`) for non-string values, matching Node.
fn require_relative_arg(value: f64, arg_name: &str) -> *const StringHeader {
    let jv = crate::value::JSValue::from_bits(value.to_bits());
    if jv.is_any_string() {
        let ptr = js_string_materialize_to_heap(value);
        if !ptr.is_null() {
            return ptr;
        }
    }
    let message = format!(
        "The \"{}\" argument must be of type string. Received {}",
        arg_name,
        crate::fs::validate::describe_received(value)
    );
    crate::fs::validate::throw_type_error_with_code(&message, "ERR_INVALID_ARG_TYPE")
}

/// Validating entry point for the compiled `path.relative(from, to)` fast path.
/// Both operands arrive NaN-boxed so their type can be checked before the
/// underlying string-only helper is invoked (#2995).
#[unsafe(no_mangle)]
pub extern "C" fn js_path_relative_checked(from_f64: f64, to_f64: f64) -> *mut StringHeader {
    if cfg!(windows) {
        return js_path_win32_relative_checked(from_f64, to_f64);
    }
    let from = require_relative_arg(from_f64, "from");
    let to = require_relative_arg(to_f64, "to");
    js_path_posix_relative(from, to)
}

/// `path.win32.relative(from, to)` validating entry point — see
/// [`js_path_relative_checked`].
#[unsafe(no_mangle)]
pub extern "C" fn js_path_win32_relative_checked(from_f64: f64, to_f64: f64) -> *mut StringHeader {
    let from = require_relative_arg(from_f64, "from");
    let to = require_relative_arg(to_f64, "to");
    js_path_win32_relative(from, to)
}

/// Keepalive anchors: these are emitted only from generated code, so the
/// whole-program auto-optimize bitcode pass would otherwise dead-strip them.
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_PATH_RELATIVE_CHECKED: extern "C" fn(f64, f64) -> *mut StringHeader =
    js_path_relative_checked;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_PATH_WIN32_RELATIVE_CHECKED: extern "C" fn(f64, f64) -> *mut StringHeader =
    js_path_win32_relative_checked;

crate::realm_decl! { "node:path.relative", effects = { stores(fresh); returns(prim(str)) } }
#[unsafe(no_mangle)]
pub extern "C" fn js_path_relative(
    from_ptr: *const StringHeader,
    to_ptr: *const StringHeader,
) -> *mut StringHeader {
    if cfg!(windows) {
        return js_path_win32_relative(from_ptr, to_ptr);
    }
    js_path_posix_relative(from_ptr, to_ptr)
}

/// Pinned `path.posix.relative(from, to)`.
pub(crate) fn js_path_posix_relative(
    from_ptr: *const StringHeader,
    to_ptr: *const StringHeader,
) -> *mut StringHeader {
    let from = string_from_header_or_throw(from_ptr);
    let to = string_from_header_or_throw(to_ptr);
    let from_norm = resolve_posix_str(&from);
    let to_norm = resolve_posix_str(&to);
    let from_segs: Vec<&str> = from_norm.split('/').filter(|s| !s.is_empty()).collect();
    let to_segs: Vec<&str> = to_norm.split('/').filter(|s| !s.is_empty()).collect();
    let common = from_segs
        .iter()
        .zip(to_segs.iter())
        .take_while(|(a, b)| a == b)
        .count();
    let ups = from_segs.len() - common;
    let mut parts: Vec<&str> = std::iter::repeat_n("..", ups).collect();
    parts.extend(to_segs[common..].iter().copied());
    let result = parts.join("/");
    string_to_js(&result)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_path_basename_ext(
    path_ptr: *const StringHeader,
    ext_ptr: *const StringHeader,
) -> *mut StringHeader {
    if cfg!(windows) {
        return js_path_win32_basename_ext(path_ptr, ext_ptr);
    }
    js_path_posix_basename_ext(path_ptr, ext_ptr)
}

/// Pinned `path.posix.basename(path, ext)`.
pub(crate) fn js_path_posix_basename_ext(
    path_ptr: *const StringHeader,
    ext_ptr: *const StringHeader,
) -> *mut StringHeader {
    let path_str = string_from_header_or_throw(path_ptr);
    let ext_str = optional_suffix_from_header_or_throw(ext_ptr);
    if !ext_str.is_empty() && ext_str == path_str {
        return string_to_js("");
    }
    string_to_js(&posix_basename_ext_inner(&path_str, &ext_str))
}

crate::realm_decl! { "node:path.parse", effects = { stores(fresh); returns(fresh(Object.prototype, fields = {root: prim(str), dir: prim(str), base: prim(str), ext: prim(str), name: prim(str)})) } }
/// Returns a `{ root, dir, base, ext, name }` object describing the path.
#[unsafe(no_mangle)]
pub extern "C" fn js_path_parse(path_ptr: *const StringHeader) -> *mut crate::object::ObjectHeader {
    if cfg!(windows) {
        return js_path_win32_parse(path_ptr);
    }
    js_path_posix_parse(path_ptr)
}

/// Pinned `path.posix.parse(path)`.
pub(crate) fn js_path_posix_parse(
    path_ptr: *const StringHeader,
) -> *mut crate::object::ObjectHeader {
    use crate::value::JSValue;

    let path_str = unsafe { string_from_header(path_ptr) }.unwrap_or_default();
    let (root, dir, base, ext, name) = parse_posix_components(&path_str);

    // Fill the declared record slots
    crate::object::runtime_layouts::runtime_record!(obj, RECORD_F418_0);
    let nb = |s: &str| -> f64 {
        let ptr = string_to_js(s);
        crate::value::js_nanbox_string(ptr as i64)
    };
    obj.set(0, JSValue::from_bits(nb(&root).to_bits()));
    obj.set(1, JSValue::from_bits(nb(&dir).to_bits()));
    obj.set(2, JSValue::from_bits(nb(&base).to_bits()));
    obj.set(3, JSValue::from_bits(nb(&ext).to_bits()));
    obj.set(4, JSValue::from_bits(nb(&name).to_bits()));
    obj.finish()
}

/// Throw `TypeError [ERR_INVALID_ARG_TYPE]` for a `path.format` descriptor that
/// is not an object (Node validates the top-level `pathObject` argument).
fn throw_invalid_path_object(value: f64) -> ! {
    let message = format!(
        "The \"pathObject\" argument must be of type object. Received {}",
        crate::fs::validate::describe_received(value)
    );
    crate::fs::validate::throw_type_error_with_code(&message, "ERR_INVALID_ARG_TYPE")
}

/// A single descriptor field read from a `path.format` argument: its
/// Node-`ToString`-coerced text and whether the raw value is truthy.
/// Node's `_format` uses `pathObject.field || ''`, so falsy fields (including
/// `0`, `false`, `null`, `""`) contribute nothing.
struct FormatField {
    coerced: String,
    truthy: bool,
}

/// Read a descriptor field by name and coerce it the way Node does (template
/// literal / `||` semantics): truthy values are stringified via the standard
/// `ToString`, falsy values become empty.
fn read_format_field(obj_ptr: *mut crate::object::ObjectHeader, name: &str) -> FormatField {
    use crate::object::js_object_get_field_by_name;
    let key_ptr = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
    let val = js_object_get_field_by_name(obj_ptr, key_ptr);
    let raw = f64::from_bits(val.bits());
    if crate::value::js_is_truthy(raw) == 0 {
        return FormatField {
            coerced: String::new(),
            truthy: false,
        };
    }
    let s_ptr = crate::value::js_jsvalue_to_string(raw);
    let coerced = unsafe { string_from_header(s_ptr) }.unwrap_or_default();
    FormatField {
        coerced,
        truthy: true,
    }
}

/// Shared `path.format` implementation for both posix (`sep = '/'`) and win32
/// (`sep = '\\'`). Mirrors Node's `_format`:
/// `dir = pathObject.dir || pathObject.root; base = pathObject.base ||
/// `${name||''}${formatExt(ext)}`; if (!dir) return base; return dir ===
/// pathObject.root ? dir+base : dir+sep+base;`
fn format_descriptor(obj_f64: f64, sep: char) -> String {
    use crate::value::js_nanbox_get_pointer;

    let jv = crate::value::JSValue::from_bits(obj_f64.to_bits());
    // Node: typeof pathObject !== 'object' || pathObject === null throws.
    // Objects and arrays are POINTER_TAG values; strings/numbers/bool/null/
    // undefined are not.
    if !jv.is_pointer() {
        throw_invalid_path_object(obj_f64);
    }
    let obj_ptr = js_nanbox_get_pointer(obj_f64) as *mut crate::object::ObjectHeader;
    if obj_ptr.is_null() {
        throw_invalid_path_object(obj_f64);
    }

    let dir_f = read_format_field(obj_ptr, "dir");
    let root_f = read_format_field(obj_ptr, "root");
    let base_f = read_format_field(obj_ptr, "base");
    let name_f = read_format_field(obj_ptr, "name");
    let ext_f = read_format_field(obj_ptr, "ext");

    // formatExt: ensure a leading dot when ext is truthy.
    let ext = if ext_f.truthy && !ext_f.coerced.starts_with('.') {
        format!(".{}", ext_f.coerced)
    } else {
        ext_f.coerced.clone()
    };

    // base = pathObject.base || `${name||''}${formatExt(ext)}`
    let base = if base_f.truthy {
        base_f.coerced.clone()
    } else {
        format!("{}{}", name_f.coerced, ext)
    };

    // dir = pathObject.dir || pathObject.root
    let (dir, dir_from_root) = if dir_f.truthy {
        (dir_f.coerced.clone(), false)
    } else {
        (root_f.coerced.clone(), true)
    };

    if dir.is_empty() {
        return base;
    }

    // dir === pathObject.root ? dir+base : dir+sep+base. dir equals root when
    // it fell through to root, or when the (string) dir and root values match.
    let no_sep = dir_from_root || (dir_f.truthy && root_f.truthy && dir == root_f.coerced);
    if no_sep {
        format!("{dir}{base}")
    } else {
        format!("{dir}{sep}{base}")
    }
}

crate::realm_decl! { "node:path.format", effects = { coerce(arg(0), ShallowInspect); reads(field(arg(0), dir), field(arg(0), root), field(arg(0), base), field(arg(0), name), field(arg(0), ext)); coerce(field(arg(0), dir), ToPrimitive); coerce(field(arg(0), root), ToPrimitive); coerce(field(arg(0), base), ToPrimitive); coerce(field(arg(0), name), ToPrimitive); coerce(field(arg(0), ext), ToPrimitive); stores(fresh); returns(prim(str)) } }
/// Build a path from a `{ dir, base, root, name, ext }` descriptor.
#[unsafe(no_mangle)]
pub extern "C" fn js_path_format(obj_f64: f64) -> *mut StringHeader {
    if cfg!(windows) {
        return js_path_win32_format(obj_f64);
    }
    js_path_posix_format(obj_f64)
}

/// Pinned `path.posix.format(pathObject)`.
pub(crate) fn js_path_posix_format(obj_f64: f64) -> *mut StringHeader {
    string_to_js(&format_descriptor(obj_f64, '/'))
}

#[unsafe(no_mangle)]
pub extern "C" fn js_path_sep_get() -> *mut StringHeader {
    string_to_js(if cfg!(windows) { "\\" } else { "/" })
}

#[unsafe(no_mangle)]
pub extern "C" fn js_path_delimiter_get() -> *mut StringHeader {
    string_to_js(if cfg!(windows) { ";" } else { ":" })
}

/// Internal helper for `path.resolve(a, b)` — like `js_path_join` but with
/// reset-on-absolute semantics (Node's `path.resolve` rule: when a later
/// segment is absolute, prior segments are discarded). Normalizes the
/// result. Used by the multi-arg `path.resolve` lowering to chain pairs.
#[unsafe(no_mangle)]
pub extern "C" fn js_path_resolve_join(
    a_ptr: *const StringHeader,
    b_ptr: *const StringHeader,
) -> *mut StringHeader {
    if cfg!(windows) {
        return js_path_win32_resolve_join(a_ptr, b_ptr);
    }
    js_path_posix_resolve_join(a_ptr, b_ptr)
}

/// Pinned POSIX `resolve`-join step — see [`js_path_resolve_join`].
pub(crate) fn js_path_posix_resolve_join(
    a_ptr: *const StringHeader,
    b_ptr: *const StringHeader,
) -> *mut StringHeader {
    let a = string_from_header_or_throw(a_ptr);
    let b = string_from_header_or_throw(b_ptr);

    let joined = if b.starts_with('/') {
        b
    } else if a.is_empty() {
        b
    } else if b.is_empty() {
        a
    } else {
        format!("{}/{}", a, b)
    };
    string_to_js(&normalize_str(&joined))
}

/// `path.toNamespacedPath(path)` — Windows-only effect on Node: on win32 it
/// resolves and `\\?\`-prefixes drive/UNC paths; on POSIX it is a no-op that
/// returns the input unchanged. Platform-dispatching like the rest of the
/// default family.
#[unsafe(no_mangle)]
pub extern "C" fn js_path_to_namespaced_path(path_ptr: *const StringHeader) -> *mut StringHeader {
    unsafe {
        let s = string_from_header(path_ptr).unwrap_or_default();
        if cfg!(windows) {
            string_to_js(&win32_to_namespaced_path(&s))
        } else {
            string_to_js(&s)
        }
    }
}

fn string_value_to_namespaced_path(value: f64, win32: bool) -> f64 {
    let path_ptr = js_string_materialize_to_heap(value);
    if path_ptr.is_null() {
        return value;
    }

    let Some(path) = (unsafe { string_from_header(path_ptr as *const StringHeader) }) else {
        return value;
    };
    let result = if win32 {
        win32_to_namespaced_path(&path)
    } else {
        path
    };
    f64::from_bits(crate::value::JSValue::string_ptr(string_to_js(&result)).bits())
}

crate::realm_decl! { "node:path._makeLong", effects = { stores(fresh); returns(arg(0) | prim(str)) } }
#[unsafe(no_mangle)]
pub extern "C" fn js_path_to_namespaced_path_value(value: f64) -> f64 {
    string_value_to_namespaced_path(value, cfg!(windows))
}

/// Pinned `path.posix.toNamespacedPath(value)` — always the POSIX no-op.
pub(crate) fn js_path_posix_to_namespaced_path_value(value: f64) -> f64 {
    string_value_to_namespaced_path(value, false)
}

/// The texts of the `matchesGlob` operands, `""` for a non-string. A lone surrogate
/// (WTF-8 `ED A0..BF xx`) is spelled as a private-use character at the same offset in
/// the first 2048-character block of U+E000..U+F7FF that neither operand uses: also one
/// UTF-16 unit and in the same POSIX classes, and distinct from the operands' own text.
#[cfg(feature = "regex-engine")]
unsafe fn glob_texts(path: *const StringHeader, pattern: *const StringHeader) -> (String, String) {
    let bytes = |ptr: *const StringHeader| {
        if crate::value::addr_class::try_read_string_header(ptr).is_none() {
            Vec::new()
        } else {
            crate::regex::string_as_bytes(ptr).to_vec()
        }
    };
    let mut texts = [bytes(path), bytes(pattern)];
    let used = |lead: u8, low: u8| {
        texts.iter().any(|t| {
            t.windows(2)
                .any(|w| w[0] == lead && (low..low + 0x20).contains(&w[1]))
        })
    };
    // shortcut: when the operands use all three blocks, a surrogate may equal their text.
    let (lead, low) = [(0xEE, 0x80), (0xEE, 0xA0), (0xEF, 0x80)]
        .into_iter()
        .find(|&(lead, low)| !used(lead, low))
        .unwrap_or((0xEE, 0x80));
    let [path, pattern] = texts.each_mut().map(|t| {
        for i in 1..t.len() {
            if t[i - 1] == 0xED && t[i] >= 0xA0 {
                t[i - 1] = lead;
                t[i] = t[i] - 0xA0 + low;
            }
        }
        String::from_utf8(std::mem::take(t)).unwrap_or_default()
    });
    (path, pattern)
}

/// `matchesGlob` with each segment pattern compiled to a Perex program
/// (`path/glob.rs` owns the algorithm). A non-string subject matches as `""`.
#[cfg(feature = "regex-engine")]
fn perex_path_matches_glob(
    path: *const StringHeader,
    pattern: *const StringHeader,
    win32: bool,
) -> Result<i32, crate::regex::perex_runtime::EngineError> {
    use crate::regex::{perex_glob::GlobProgram, perex_runtime::EngineError};
    use perex::compiler::CompileError;
    let (path, pattern) = unsafe { glob_texts(path, pattern) };
    let scope = crate::gc::RuntimeHandleScope::new();
    // A segment that does not compile matches nothing, as minimatch's `$.` does.
    let mut compile = |source: &str, unicode: bool| match GlobProgram::new_with_flags(
        &scope,
        source,
        if unicode { "u" } else { "" },
    ) {
        Ok(program) => Ok(Some(program)),
        Err(EngineError::Compile(CompileError::Syntax { .. })) => Ok(None),
        Err(error) => Err(error),
    };
    let mut test = |program: &Option<GlobProgram<'_>>, segment: &str| match program {
        Some(program) => program.is_match(segment),
        None => Ok(false),
    };
    match glob::matches(&path, &pattern, win32, &mut compile, &mut test) {
        Ok(answer) => Ok(i32::from(answer)),
        Err(glob::GlobError::Engine(error)) => Err(error),
        Err(glob::GlobError::PatternTooLong) => Err(EngineError::Type("pattern is too long")),
        Err(glob::GlobError::TooLarge) => Err(EngineError::Compile(CompileError::Unsupported {
            feature: "Invalid regular expression: Regular expression too large",
            utf16_offset: 0,
        })),
    }
}

crate::realm_decl! { "node:path.matchesGlob", effects = { stores(fresh); returns(prim(bool)) } }
/// `path.matchesGlob(path, pattern)` — Node 22.5+ API. Returns whether the
/// given path matches the given glob pattern.
#[unsafe(no_mangle)]
pub extern "C" fn js_path_matches_glob(
    path_ptr: *const StringHeader,
    pattern_ptr: *const StringHeader,
) -> i32 {
    if cfg!(windows) {
        return js_path_win32_matches_glob(path_ptr, pattern_ptr);
    }
    js_path_posix_matches_glob(path_ptr, pattern_ptr)
}

/// Pinned `path.posix.matchesGlob(path, pattern)`.
pub(crate) fn js_path_posix_matches_glob(
    path_ptr: *const StringHeader,
    pattern_ptr: *const StringHeader,
) -> i32 {
    #[cfg(feature = "regex-engine")]
    {
        crate::regex::perex_api::finish(perex_path_matches_glob(path_ptr, pattern_ptr, false))
    }
    // Glob matching is built on the regex engine; with it gated off, report
    // "no match" (a program that calls `path.matchesGlob` forces the engine on).
    #[cfg(not(feature = "regex-engine"))]
    {
        let _ = (path_ptr, pattern_ptr);
        0
    }
}

// ===================================================================
// Win32 sub-namespace (issue #1162)
// ===================================================================

/// Last segment of a win32 path, matching Node's `win32.basename`: skip a
/// leading drive letter, then take the final non-empty separator-delimited
/// segment (`\` or `/`). UNC server/share segments are ordinary segments, so
/// `\\server\share\` yields `share`.
fn win32_basename_inner(input: &str) -> String {
    if input.is_empty() {
        return String::new();
    }
    // Node skips a leading drive letter (`C:`) so its colon/separator isn't
    // mistaken for a path separator, then takes the last non-empty segment.
    let bytes = input.as_bytes();
    let scan = if bytes.len() >= 2 && (bytes[0] as char).is_ascii_alphabetic() && bytes[1] == b':' {
        &input[2..]
    } else {
        input
    };
    // #1728: UNC server/share segments count as ordinary segments here, so
    // `\\server\share\` → `share` rather than the old root-stripped empty.
    scan.split(is_win32_sep)
        .rfind(|s| !s.is_empty())
        .unwrap_or("")
        .to_string()
}

#[unsafe(no_mangle)]
pub extern "C" fn js_path_win32_basename(path_ptr: *const StringHeader) -> *mut StringHeader {
    unsafe {
        let path_str = match string_from_header(path_ptr) {
            Some(s) => s,
            None => return string_to_js(""),
        };
        string_to_js(&win32_basename_inner(&path_str))
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn js_path_win32_basename_ext(
    path_ptr: *const StringHeader,
    ext_ptr: *const StringHeader,
) -> *mut StringHeader {
    let path_str = string_from_header_or_throw(path_ptr);
    let ext_str = optional_suffix_from_header_or_throw(ext_ptr);
    if !ext_str.is_empty() && ext_str == path_str {
        return string_to_js("");
    }
    let base = win32_basename_inner(&path_str);
    if !ext_str.is_empty() && base.ends_with(&ext_str) && base.len() > ext_str.len() {
        string_to_js(&base[..base.len() - ext_str.len()])
    } else {
        string_to_js(&base)
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn js_path_win32_dirname(path_ptr: *const StringHeader) -> *mut StringHeader {
    unsafe {
        let path_str = match string_from_header(path_ptr) {
            Some(s) => s,
            None => return string_to_js("."),
        };
        string_to_js(&win32_dirname_inner(&path_str))
    }
}

fn win32_dirname_inner(path_str: &str) -> String {
    let bytes = path_str.as_bytes();
    let len = bytes.len();
    if len == 0 {
        return ".".to_string();
    }
    if len == 1 {
        return if is_win32_sep(bytes[0] as char) {
            path_str.to_string()
        } else {
            ".".to_string()
        };
    }

    let mut root_end: Option<usize> = None;
    let mut offset = 0usize;

    if is_win32_sep(bytes[0] as char) {
        root_end = Some(1);
        offset = 1;
        if is_win32_sep(bytes[1] as char) {
            let mut j = 2usize;
            let mut last = j;
            while j < len && !is_win32_sep(bytes[j] as char) {
                j += 1;
            }
            if j < len && j != last {
                last = j;
                while j < len && is_win32_sep(bytes[j] as char) {
                    j += 1;
                }
                if j < len && j != last {
                    last = j;
                    while j < len && !is_win32_sep(bytes[j] as char) {
                        j += 1;
                    }
                    if j == len {
                        return path_str.to_string();
                    }
                    if j != last {
                        root_end = Some(j + 1);
                        offset = j + 1;
                    }
                }
            }
        }
    } else if len >= 2 && bytes[1] == b':' && (bytes[0] as char).is_ascii_alphabetic() {
        let end = if len > 2 && is_win32_sep(bytes[2] as char) {
            3
        } else {
            2
        };
        root_end = Some(end);
        offset = end;
    }

    let mut end = None;
    let mut matched_slash = true;
    for i in (offset..len).rev() {
        if is_win32_sep(bytes[i] as char) {
            if !matched_slash {
                end = Some(i);
                break;
            }
        } else {
            matched_slash = false;
        }
    }

    match end.or(root_end) {
        Some(end) => path_str[..end].to_string(),
        None => ".".to_string(),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn js_path_win32_extname(path_ptr: *const StringHeader) -> *mut StringHeader {
    unsafe {
        let path_str = match string_from_header(path_ptr) {
            Some(s) => s,
            None => return string_to_js(""),
        };
        let base = win32_basename_inner(&path_str);
        let (ext, _) = split_extension(&base);
        string_to_js(&ext)
    }
}

// `path.win32.isAbsolute`: a string argument (the dispatch arm's
// `require_path_str_ptr`: else a TypeError, no program code runs), a boolean.
crate::realm_decl! { "node:path/win32.isAbsolute", effects = { stores(fresh); returns(prim(bool)) } }
#[unsafe(no_mangle)]
pub extern "C" fn js_path_win32_is_absolute(path_ptr: *const StringHeader) -> i32 {
    unsafe {
        let path_str = match string_from_header(path_ptr) {
            Some(s) => s,
            None => return 0,
        };
        if path_str.is_empty() {
            return 0;
        }
        if split_win32(&path_str).is_absolute {
            1
        } else {
            0
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn js_path_win32_normalize(path_ptr: *const StringHeader) -> *mut StringHeader {
    unsafe {
        let path_str = match string_from_header(path_ptr) {
            Some(s) => s,
            None => return string_to_js("."),
        };
        string_to_js(&normalize_win32_str(&path_str))
    }
}

/// `path.win32.parse(p)` → `{ root, dir, base, ext, name }`.
#[unsafe(no_mangle)]
pub extern "C" fn js_path_win32_parse(
    path_ptr: *const StringHeader,
) -> *mut crate::object::ObjectHeader {
    use crate::value::JSValue;

    let path_str = unsafe { string_from_header(path_ptr) }.unwrap_or_default();
    let fields = win32_parse::parse_components(&path_str);
    crate::object::runtime_layouts::runtime_record!(obj, RECORD_F418_0);
    for (index, field) in fields.iter().enumerate() {
        obj.set(index as u32, JSValue::string_ptr(string_to_js(field)));
    }
    obj.finish()
}

/// `path.win32.format({ dir, root, base, name, ext })` — like the POSIX
/// version but emits backslash separators.
#[unsafe(no_mangle)]
pub extern "C" fn js_path_win32_format(obj_f64: f64) -> *mut StringHeader {
    string_to_js(&format_descriptor(obj_f64, '\\'))
}

fn current_dir_as_win32() -> Option<String> {
    crate::agent_state::cwd()
        .ok()
        .map(|cwd| normalize_win32_str(&cwd.to_string_lossy()))
}

fn resolve_win32_for_namespace(path_str: &str) -> String {
    if cfg!(windows) {
        return win32_resolve_inner(path_str);
    }
    let normalized = normalize_win32_str(path_str);
    let split = split_win32(&normalized);
    if split.is_absolute {
        return normalized;
    }

    if !split.prefix.is_empty() {
        let cwd = current_dir_as_win32().unwrap_or_else(|| "\\".to_string());
        let cwd_tail = cwd.trim_start_matches('\\');
        if split.rest.is_empty() || split.rest == "." {
            return normalize_win32_str(&format!("{}\\{}", split.prefix, cwd_tail));
        }
        return normalize_win32_str(&format!("{}\\{}\\{}", split.prefix, cwd_tail, split.rest));
    }

    let cwd = current_dir_as_win32().unwrap_or_default();
    if cwd.is_empty() {
        normalized
    } else if cwd.ends_with('\\') {
        normalize_win32_str(&format!("{}{}", cwd, normalized))
    } else {
        normalize_win32_str(&format!("{}\\{}", cwd, normalized))
    }
}

fn win32_to_namespaced_path(path_str: &str) -> String {
    if path_str.is_empty() {
        return String::new();
    }
    let normalized = normalize_win32_str(path_str);
    if normalized.starts_with("\\\\?\\") || normalized.starts_with("\\\\.\\") {
        return normalized;
    }

    let resolved = resolve_win32_for_namespace(path_str);
    if resolved.len() <= 2 {
        return path_str.to_string();
    }
    if let Some(stripped) = resolved.strip_prefix("\\\\") {
        let third = stripped.as_bytes().first().copied();
        if third != Some(b'?') && third != Some(b'.') {
            return format!("\\\\?\\UNC\\{}", stripped);
        }
    }

    let split = split_win32(&resolved);
    if split.is_absolute
        && split.prefix.len() == 2
        && split.prefix.as_bytes()[1] == b':'
        && split.prefix.as_bytes()[0].is_ascii_alphabetic()
    {
        return format!("\\\\?\\{}", resolved);
    }

    resolved
}

#[unsafe(no_mangle)]
pub extern "C" fn js_path_win32_to_namespaced_path(
    path_ptr: *const StringHeader,
) -> *mut StringHeader {
    unsafe {
        let s = string_from_header(path_ptr).unwrap_or_default();
        string_to_js(&win32_to_namespaced_path(&s))
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn js_path_win32_to_namespaced_path_value(value: f64) -> f64 {
    string_value_to_namespaced_path(value, true)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_path_win32_matches_glob(
    path_ptr: *const StringHeader,
    pattern_ptr: *const StringHeader,
) -> i32 {
    #[cfg(feature = "regex-engine")]
    {
        crate::regex::perex_api::finish(perex_path_matches_glob(path_ptr, pattern_ptr, true))
    }
    #[cfg(not(feature = "regex-engine"))]
    {
        let _ = (path_ptr, pattern_ptr);
        0
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn js_path_win32_sep_get() -> *mut StringHeader {
    string_to_js("\\")
}

#[unsafe(no_mangle)]
pub extern "C" fn js_path_win32_delimiter_get() -> *mut StringHeader {
    string_to_js(";")
}

/// `path.win32.resolve(...)` chains via this binary helper, mirroring the
/// POSIX `js_path_resolve_join` rule: if `b` is absolute, reset the directory;
/// retain `a`'s device when `b` has none. Else concatenate with `\` and normalize.
/// Drive-relative segments (`C:foo`)
/// inherit the prior absolute prefix only if the drives match Node's rule
/// (we treat them as restart-of-drive for simplicity — see test fixtures).
#[unsafe(no_mangle)]
pub extern "C" fn js_path_win32_resolve_join(
    a_ptr: *const StringHeader,
    b_ptr: *const StringHeader,
) -> *mut StringHeader {
    let a = string_from_header_or_throw(a_ptr);
    let b = string_from_header_or_throw(b_ptr);
    let b_split = split_win32(&b);
    let joined = if b_split.is_absolute {
        // A rooted RHS resets the directory, but keeps an earlier device.
        // `resolve('D:\\base', '\\leaf')` must remain on D:, even if cwd is C:.
        let a_split = split_win32(&a);
        if b_split.prefix.is_empty() && !a_split.prefix.is_empty() {
            format!("{}{}", a_split.prefix, b)
        } else {
            b.clone()
        }
    } else if b.is_empty() {
        a.clone()
    } else if is_win32_drive_prefix(b_split.prefix) {
        let a_split = split_win32(&a);
        let same_drive = a_split.prefix.eq_ignore_ascii_case(b_split.prefix);
        if a.is_empty() {
            b.clone()
        } else if a_split.is_absolute && (a_split.prefix.is_empty() || same_drive) {
            let base = if a_split.prefix.is_empty() {
                format!("{}{}", b_split.prefix, a_split.rest)
            } else {
                a.clone()
            };
            if b_split.rest.is_empty() || b_split.rest == "." {
                base
            } else {
                join_win32_paths(&base, b_split.rest)
            }
        } else if !a_split.is_absolute && (a_split.prefix.is_empty() || same_drive) {
            let base = if a_split.prefix.is_empty() {
                format!("{}{}", b_split.prefix, a)
            } else {
                a.clone()
            };
            if b_split.rest.is_empty() || b_split.rest == "." {
                base
            } else {
                join_win32_paths(&base, b_split.rest)
            }
        } else {
            b.clone()
        }
    } else if a.is_empty() {
        b.clone()
    } else if a.ends_with('\\') || a.ends_with('/') {
        format!("{}{}", a, b)
    } else {
        format!("{}\\{}", a, b)
    };
    string_to_js(&normalize_win32_str(&joined))
}

/// Resolve a win32 path to an absolute form. Non-absolute inputs resolve
/// against the host cwd (`win32_resolve_inner`) — drive-aware on Windows
/// hosts, drive-grafting on POSIX hosts. The parity fixtures only exercise
/// inputs whose first arg is already drive-absolute.
#[unsafe(no_mangle)]
pub extern "C" fn js_path_win32_resolve(path_ptr: *const StringHeader) -> *mut StringHeader {
    unsafe {
        let path_str = match string_from_header(path_ptr) {
            Some(s) => s,
            None => return string_to_js(""),
        };
        string_to_js(&win32_resolve_inner(&path_str))
    }
}

/// `path.win32.relative(from, to)` — both arguments are first resolved to
/// absolute win32 paths; result is the relative path from `from` to `to`
/// using `..` as needed and `\` separators.
#[unsafe(no_mangle)]
pub extern "C" fn js_path_win32_relative(
    from_ptr: *const StringHeader,
    to_ptr: *const StringHeader,
) -> *mut StringHeader {
    let from = string_from_header_or_throw(from_ptr);
    let to = string_from_header_or_throw(to_ptr);
    let from_abs = win32_resolve_inner(&from);
    let to_abs = win32_resolve_inner(&to);
    let from_split = split_win32(&from_abs);
    let to_split = split_win32(&to_abs);
    // Different roots (e.g. different drives, or drive vs UNC) → return
    // `to` unchanged, matching Node's behavior.
    if !from_split.prefix.eq_ignore_ascii_case(to_split.prefix) {
        return string_to_js(&to_abs);
    }
    let from_segs: Vec<&str> = from_split
        .rest
        .split(is_win32_sep)
        .filter(|s| !s.is_empty())
        .collect();
    let to_segs: Vec<&str> = to_split
        .rest
        .split(is_win32_sep)
        .filter(|s| !s.is_empty())
        .collect();
    let common = from_segs
        .iter()
        .zip(to_segs.iter())
        .take_while(|(a, b)| a.eq_ignore_ascii_case(b))
        .count();
    let ups = from_segs.len() - common;
    let mut parts: Vec<&str> = std::iter::repeat_n("..", ups).collect();
    parts.extend(to_segs[common..].iter().copied());
    string_to_js(&parts.join("\\"))
}

/// `path.join` over all of its arguments in one pass.
pub(crate) mod join;

#[cfg(feature = "regex-engine")]
mod glob;

/// NaN-boxed operand entry points (#7621) — see the child module's docs.
pub mod value_args;

#[cfg(test)]
mod tests;

mod win32_parse;
