//! Dirent object + `readdirSync` + `unlinkSync`/`chmodSync`/`rmSync`
//! + `is_directory` + binary `readFileSync` helpers.

use crate::agent_state::fs;
#[cfg(unix)]
use std::os::unix::fs::FileTypeExt;
use std::path::Path;

use super::*;

// ---------- Dirent object ----------
//
// Issue #631: `fs.readdirSync(path, { withFileTypes: true })` returns
// `Dirent[]` instead of `string[]`. Each Dirent has a `name` field plus
// Node's seven `fs.Dirent` predicate methods. Predicate closures capture the
// pre-computed boolean so calling them is a single-slot read.

#[derive(Clone, Copy)]
pub(crate) struct DirentKind {
    is_file: bool,
    is_dir: bool,
    is_symlink: bool,
    is_block_device: bool,
    is_character_device: bool,
    is_fifo: bool,
    is_socket: bool,
}

impl DirentKind {
    pub(crate) fn from_file_type(ft: &fs::FileType) -> Self {
        Self {
            is_file: ft.is_file(),
            is_dir: ft.is_dir(),
            is_symlink: ft.is_symlink(),
            is_block_device: dirent_is_block_device(ft),
            is_character_device: dirent_is_character_device(ft),
            is_fifo: dirent_is_fifo(ft),
            is_socket: dirent_is_socket(ft),
        }
    }

    fn embedded(is_directory: bool) -> Self {
        Self {
            is_file: !is_directory,
            is_dir: is_directory,
            is_symlink: false,
            is_block_device: false,
            is_character_device: false,
            is_fifo: false,
            is_socket: false,
        }
    }

    #[cfg(feature = "regex-engine")]
    pub(crate) fn is_file(self) -> bool {
        self.is_file
    }
}

#[cfg(unix)]
fn dirent_is_block_device(ft: &fs::FileType) -> bool {
    ft.is_block_device()
}

#[cfg(not(unix))]
fn dirent_is_block_device(_ft: &fs::FileType) -> bool {
    false
}

#[cfg(unix)]
fn dirent_is_character_device(ft: &fs::FileType) -> bool {
    ft.is_char_device()
}

#[cfg(not(unix))]
fn dirent_is_character_device(_ft: &fs::FileType) -> bool {
    false
}

#[cfg(unix)]
fn dirent_is_fifo(ft: &fs::FileType) -> bool {
    ft.is_fifo()
}

#[cfg(not(unix))]
fn dirent_is_fifo(_ft: &fs::FileType) -> bool {
    false
}

#[cfg(unix)]
fn dirent_is_socket(ft: &fs::FileType) -> bool {
    ft.is_socket()
}

#[cfg(not(unix))]
fn dirent_is_socket(_ft: &fs::FileType) -> bool {
    false
}

pub(crate) unsafe fn build_dirent_object(
    name: &[u8],
    name_as_buffer: bool,
    parent_path: &[u8],
    parent_as_buffer: bool,
    kind: DirentKind,
) -> f64 {
    let obj = crate::object::js_object_alloc(CLASS_ID_FS_DIRENT, 10);

    let set = |field: &str, v: f64| {
        let key = crate::string::js_string_from_bytes(field.as_ptr(), field.len() as u32);
        crate::object::js_object_set_field_by_name(obj, key, v);
    };

    set("name", bytes_to_readdir_value(name, name_as_buffer));

    // `parentPath` is the new (Node 20+) name; `path` is the deprecated
    // alias still used by older code. Set both for compatibility.
    let pp_nan = bytes_to_readdir_value(parent_path, parent_as_buffer);
    set("parentPath", pp_nan);
    set("path", pp_nan);

    set("isFile", make_stats_predicate(kind.is_file));
    set("isDirectory", make_stats_predicate(kind.is_dir));
    set("isSymbolicLink", make_stats_predicate(kind.is_symlink));
    set("isBlockDevice", make_stats_predicate(kind.is_block_device));
    set(
        "isCharacterDevice",
        make_stats_predicate(kind.is_character_device),
    );
    set("isFIFO", make_stats_predicate(kind.is_fifo));
    set("isSocket", make_stats_predicate(kind.is_socket));

    const POINTER_TAG: u64 = 0x7FFD_0000_0000_0000;
    f64::from_bits(POINTER_TAG | (obj as u64 & 0x0000_FFFF_FFFF_FFFF))
}

/// Decode a NaN-boxed options value into a plain-object pointer.
///
/// Factored out because this file performs the decode in THREE places and
/// every one of them has to be re-done *after* any allocation (#7274): the
/// result is a bare address, so it says nothing once a collection has moved
/// the object. Keeping one copy is what stops the three from drifting.
///
/// # Not a root
///
/// This returns the address, it does not keep it alive. The caller owns the
/// `RuntimeHandleScope`; this must be called on a value read back OUT of a
/// live handle, never on a pre-allocation copy.
///
/// #7259: a POINTER_TAG payload can be a registry handle id rather than a heap
/// address, and `< 0x1000` sits an order of magnitude below `HANDLE_BAND_MAX`: a
/// fetch/zlib/proxy id would pass it and be dereferenced as an ObjectHeader (the
/// Linux-only fault class of #1843/#4004/#6271). `is_handle_band` also subsumes the null
/// check.
unsafe fn options_object_ptr(options_value: f64) -> Option<*const crate::object::ObjectHeader> {
    let bits = options_value.to_bits();
    let value = crate::value::JSValue::from_bits(bits);
    let raw_ptr = if value.is_pointer() {
        value.as_pointer::<crate::object::ObjectHeader>() as usize
    } else if bits >> 48 == 0x0000 {
        (bits & 0x0000_FFFF_FFFF_FFFF) as usize
    } else {
        return None;
    };
    if crate::value::addr_class::is_handle_band(raw_ptr) {
        return None;
    }
    Some(raw_ptr as *const crate::object::ObjectHeader)
}

/// Decode a NaN-boxed object's `withFileTypes` field as a boolean.
/// Returns false when the options arg is undefined / not an object /
/// the field is absent or falsy.
///
/// ★ #7274: `js_string_from_bytes` is a collection point, and under the C4b
/// evacuation policy that collection MOVES. The object pointer therefore cannot
/// be computed before it: a pre-collection address would read swept from-space or an
/// unrelated live object at the recycled address.
/// `{ withFileTypes: true }` is a fresh object literal at the call site, i.e.
/// exactly the young object a minor triggered by the very next allocation is
/// most likely to relocate.
///
/// The allocation is hoisted above the decode and `options_value` is rooted, so
/// the address is only ever produced from a slot the collector rewrote. This is
/// the shape `options_field_value` (below) uses.
pub(crate) unsafe fn options_with_file_types(options_value: f64) -> bool {
    let scope = crate::gc::RuntimeHandleScope::new();
    let options_handle = scope.root_nanbox_f64(options_value);
    // Allocate FIRST, decode after. `across_nanbox` binds the two together so
    // there is no pre-collection address in scope to reach for by accident.
    let (key, refreshed) = options_handle
        .across_nanbox(|| crate::string::js_string_from_bytes(b"withFileTypes".as_ptr(), 13));
    let Some(obj_ptr) = options_object_ptr(refreshed) else {
        return false;
    };
    let val = crate::object::js_object_get_field_by_name(obj_ptr, key);
    crate::value::js_is_truthy(f64::from_bits(val.bits())) != 0
}

pub(crate) unsafe fn options_bool_field(options_value: f64, field: &[u8]) -> bool {
    let Some(val) = options_field_value(options_value, field) else {
        return false;
    };
    crate::value::js_is_truthy(f64::from_bits(val.bits())) != 0
}

pub(crate) unsafe fn options_number_field(options_value: f64, field: &[u8]) -> Option<f64> {
    let val = options_field_value(options_value, field)?;
    let js = crate::value::JSValue::from_bits(val.bits());
    let n = f64::from_bits(val.bits());
    if js.is_number() && n.is_finite() {
        Some(n)
    } else {
        None
    }
}

pub(crate) unsafe fn options_has_field(options_value: f64, field: &[u8]) -> bool {
    options_field_value(options_value, field).is_some()
}

pub(crate) unsafe fn options_field_value(
    options_value: f64,
    field: &[u8],
) -> Option<crate::value::JSValue> {
    let scope = crate::gc::RuntimeHandleScope::new();
    let options_handle = scope.root_nanbox_f64(options_value);
    let obj_ptr = options_object_ptr(options_handle.get_nanbox_f64())?;
    let keys_view = crate::object::object_keys(obj_ptr);
    let keys = keys_view.arr();
    if !keys.is_null() {
        let key_count = keys_view.count() as usize;
        let mut scratch = [0u8; crate::value::SHORT_STRING_MAX_LEN];
        for i in 0..key_count {
            let key_val = crate::array::js_array_get_f64(keys, i as u32);
            if let Some((ptr, len)) = crate::string::str_bytes_from_jsvalue(key_val, &mut scratch) {
                if !ptr.is_null() && std::slice::from_raw_parts(ptr, len as usize) == field {
                    // Only a data descriptor permits a raw slot read. An
                    // accessor must use ordinary [[Get]] below, including its
                    // receiver, effects and throws. object_keys may collect.
                    let refreshed = options_object_ptr(options_handle.get_nanbox_f64())?;
                    if !crate::object::key_attrs::object_key_is_accessor(refreshed, field) {
                        return Some(crate::object::field_get_set::js_object_get_key_field(
                            refreshed, i as u32,
                        ));
                    }
                    break;
                }
            }
        }
    }
    // The key allocation is a collection point; `obj_ptr` above is stale after
    // it. `across_nanbox` re-reads the rooted options value and hands back the
    // post-collection address (#7274 factored this decode into one helper).
    let (key, refreshed) = options_handle
        .across_nanbox(|| crate::string::js_string_from_bytes(field.as_ptr(), field.len() as u32));
    let refreshed_obj_ptr = options_object_ptr(refreshed)?;
    let val = crate::object::js_object_get_field_by_name(refreshed_obj_ptr, key);
    if val.bits() == crate::value::TAG_UNDEFINED {
        None
    } else {
        Some(val)
    }
}

pub(crate) unsafe fn options_string_field(options_value: f64, field: &[u8]) -> Option<String> {
    let val = options_field_value(options_value, field)?;
    let val_bits = val.bits();
    if crate::string::asymmetric_key_meta(f64::from_bits(val_bits)).is_some() {
        return None;
    }
    let mut scratch = [0u8; crate::value::SHORT_STRING_MAX_LEN];
    if let Some((ptr, len)) =
        crate::string::str_bytes_from_jsvalue(f64::from_bits(val_bits), &mut scratch)
    {
        if ptr.is_null() {
            return Some(String::new());
        }
        return Some(
            String::from_utf8_lossy(std::slice::from_raw_parts(ptr, len as usize)).into_owned(),
        );
    }
    let ptr = if (val_bits >> 48) == 0 && val_bits > 4096 {
        (val_bits & POINTER_MASK) as *const StringHeader
    } else {
        extract_string_ptr(f64::from_bits(val_bits))
    };
    if ptr.is_null() {
        return None;
    }
    let len = (*ptr).byte_len as usize;
    let data = (ptr as *const u8).add(std::mem::size_of::<StringHeader>());
    Some(String::from_utf8_lossy(std::slice::from_raw_parts(data, len)).into_owned())
}

pub(crate) fn buffer_value_from_bytes(bytes: &[u8]) -> f64 {
    crate::buffer::bytes::from_slice(crate::buffer::bytes::Brand::Buffer, bytes)
}

/// A name as `readdir` returns it: its exact bytes, or Node's lossy text.
pub(crate) fn bytes_to_readdir_value(bytes: &[u8], as_buffer: bool) -> f64 {
    if as_buffer {
        buffer_value_from_bytes(bytes)
    } else {
        let str_ptr = crate::buffer::buf_bytes_to_utf8_string(bytes);
        crate::value::js_nanbox_string(str_ptr as i64)
    }
}

/// Entry names as the OS gives them, sorted by byte; one need not be UTF-8.
pub(crate) fn sorted_entry_name_bytes(entries: std::fs::ReadDir) -> Vec<Vec<u8>> {
    let mut names: Vec<Vec<u8>> = entries
        .flatten()
        .map(|e| e.file_name().as_encoded_bytes().to_vec())
        .collect();
    crate::cold_sort::sort_by(&mut names, |a, b| a.cmp(b));
    names
}

pub(crate) fn readdir_encoding_buffer(options_value: f64) -> bool {
    let value = crate::value::JSValue::from_bits(options_value.to_bits());
    if value.is_undefined() || value.is_null() {
        return false;
    }
    if let Some(s) = js_string_value(options_value) {
        return s == "buffer";
    }
    unsafe {
        options_field_value(options_value, b"encoding")
            .and_then(|v| js_string_value(f64::from_bits(v.bits())))
            .is_some_and(|s| s == "buffer")
    }
}

pub(crate) fn collect_readdir_recursive_strings(
    root: &Path,
    current: &Path,
    out: &mut Vec<Vec<u8>>,
) {
    let Ok(entries) = fs::read_dir(current) else {
        return;
    };
    // Capture (path, is_dir) from the DirEntry itself — calling `Path::is_dir`
    // later would issue a second stat syscall per entry.
    let mut items: Vec<(std::path::PathBuf, bool)> = entries
        .flatten()
        .filter_map(|e| {
            let is_dir = e.file_type().map(|ft| ft.is_dir()).unwrap_or(false);
            Some((e.path(), is_dir))
        })
        .collect();
    crate::cold_sort::sort_by(&mut items, |a, b| a.0.cmp(&b.0));
    for (path, _) in &items {
        #[cfg_attr(not(windows), allow(unused_mut))]
        let mut rel = path
            .strip_prefix(root)
            .unwrap_or(path)
            .as_os_str()
            .as_encoded_bytes()
            .to_vec();
        // Off Windows a backslash is an ordinary byte of the name.
        #[cfg(windows)]
        for byte in &mut rel {
            if *byte == b'\\' {
                *byte = b'/';
            }
        }
        out.push(rel);
    }
    for (path, is_dir) in items {
        if is_dir {
            collect_readdir_recursive_strings(root, &path, out);
        }
    }
}

/// Each entry carries whether it sits below the root: Node gives a nested
/// entry's `parentPath` in the requested encoding and a top-level one as text.
pub(crate) fn collect_readdir_recursive_dirents(
    current: &Path,
    nested: bool,
    out: &mut Vec<(Vec<u8>, Vec<u8>, bool, DirentKind)>,
) {
    let Ok(entries) = fs::read_dir(current) else {
        return;
    };
    let mut paths: Vec<std::path::PathBuf> = entries.flatten().map(|e| e.path()).collect();
    crate::cold_sort::sort_by(&mut paths, |a, b| a.cmp(b));
    let mut dirs = Vec::new();
    for path in &paths {
        let Ok(meta) = fs::symlink_metadata(path) else {
            continue;
        };
        let ft = meta.file_type();
        let Some(name) = path.file_name().map(|s| s.as_encoded_bytes().to_vec()) else {
            continue;
        };
        let parent = path
            .parent()
            .unwrap_or(current)
            .as_os_str()
            .as_encoded_bytes()
            .to_vec();
        out.push((name, parent, nested, DirentKind::from_file_type(&ft)));
        if ft.is_dir() {
            dirs.push(path.clone());
        }
    }
    for path in dirs {
        collect_readdir_recursive_dirents(&path, true, out);
    }
}

crate::realm_decl! { "node:fs.readdirSync", effects = { path(arg(0)); reads(field(arg(1), withFileTypes)); reads(field(arg(1), recursive)); reads(field(arg(1), encoding)); stores(fresh); returns(fresh(Array.prototype, elems = [prim(str) | fresh(Buffer.prototype) | fresh(Object.prototype, fields = {name: prim(str) | fresh(Buffer.prototype), parentPath: prim(str) | fresh(Buffer.prototype), path: prim(str) | fresh(Buffer.prototype), isFile: native("%FsStatsPredicate%"), isDirectory: native("%FsStatsPredicate%"), isSymbolicLink: native("%FsStatsPredicate%"), isBlockDevice: native("%FsStatsPredicate%"), isCharacterDevice: native("%FsStatsPredicate%"), isFIFO: native("%FsStatsPredicate%"), isSocket: native("%FsStatsPredicate%")})])) } }
/// Read directory entries synchronously. By default returns an array of
/// string filenames. With `{ withFileTypes: true }` as the second arg,
/// returns an array of Dirent objects (each with `name`, `parentPath`
/// and Node's seven `fs.Dirent` predicate methods),
/// matching Node's `fs.readdirSync(path, options)` shape (issue #631).
/// Throws a Node-shaped `scandir` error when the directory cannot be read.
#[unsafe(no_mangle)]
pub extern "C" fn js_fs_readdir_sync(path_value: f64, options_value: f64) -> f64 {
    crate::fs::validate::validate_path("path", path_value);
    crate::fs::validate::validate_string_or_object_options("options", options_value);
    use crate::array::{js_array_alloc, js_array_push_f64};

    unsafe {
        let path_str = match decode_path_value(path_value) {
            Some(s) => s,
            None => {
                let arr = js_array_alloc(0);
                return f64::from_bits(i64::cast_unsigned(arr as i64));
            }
        };

        let with_file_types = options_with_file_types(options_value);
        let recursive = options_bool_field(options_value, b"recursive");
        let encoding_buffer = readdir_encoding_buffer(options_value);

        if let Some(entries) = crate::embedded::read_dir(&path_str, recursive) {
            let mut arr = js_array_alloc(entries.len() as u32);
            for entry in &entries {
                let value = if with_file_types {
                    build_dirent_object(
                        entry.name.as_bytes(),
                        encoding_buffer,
                        entry.parent_path.as_bytes(),
                        encoding_buffer && entry.relative_path.contains('/'),
                        DirentKind::embedded(entry.is_directory),
                    )
                } else {
                    bytes_to_readdir_value(entry.relative_path.as_bytes(), encoding_buffer)
                };
                arr = js_array_push_f64(arr, value);
            }
            return f64::from_bits(i64::cast_unsigned(arr as i64));
        }

        match fs::read_dir(&path_str) {
            Ok(entries) => {
                if recursive && !with_file_types {
                    let mut names = Vec::new();
                    collect_readdir_recursive_strings(
                        Path::new(&path_str),
                        Path::new(&path_str),
                        &mut names,
                    );
                    let mut arr = js_array_alloc(names.len() as u32);
                    for bytes in &names {
                        arr =
                            js_array_push_f64(arr, bytes_to_readdir_value(bytes, encoding_buffer));
                    }
                    return f64::from_bits(i64::cast_unsigned(arr as i64));
                }
                if with_file_types {
                    if recursive {
                        let mut items = Vec::new();
                        collect_readdir_recursive_dirents(Path::new(&path_str), false, &mut items);
                        let mut arr = js_array_alloc(items.len() as u32);
                        for (name, parent, nested, kind) in &items {
                            let dirent = build_dirent_object(
                                name,
                                encoding_buffer,
                                parent,
                                encoding_buffer && *nested,
                                *kind,
                            );
                            arr = js_array_push_f64(arr, dirent);
                        }
                        return f64::from_bits(i64::cast_unsigned(arr as i64));
                    }
                    // Dirent path: collect (name, file_type) pairs first
                    // so we can sort by name without losing the type info.
                    let mut items: Vec<(Vec<u8>, std::fs::FileType)> = Vec::new();
                    for e in entries.flatten() {
                        if let Ok(ft) = e.file_type() {
                            items.push((e.file_name().as_encoded_bytes().to_vec(), ft));
                        }
                    }
                    crate::cold_sort::sort_by(&mut items, |a, b| a.0.cmp(&b.0));

                    let mut arr = js_array_alloc(items.len() as u32);
                    for (name, ft) in &items {
                        let dirent = build_dirent_object(
                            name,
                            encoding_buffer,
                            path_str.as_bytes(),
                            false,
                            DirentKind::from_file_type(ft),
                        );
                        arr = js_array_push_f64(arr, dirent);
                    }
                    f64::from_bits(i64::cast_unsigned(arr as i64))
                } else {
                    let names = sorted_entry_name_bytes(entries);
                    let mut arr = js_array_alloc(names.len() as u32);
                    for bytes in &names {
                        arr =
                            js_array_push_f64(arr, bytes_to_readdir_value(bytes, encoding_buffer));
                    }
                    f64::from_bits(i64::cast_unsigned(arr as i64))
                }
            }
            // Node throws `ENOENT: no such file or directory, scandir '<path>'`
            // (or ENOTDIR/EACCES); callers such as Next.js's recursiveReadDir
            // branch on `err.code`, so an empty array would read as an empty
            // directory that exists.
            Err(err) => crate::exception::throw_core(crate::fs::errors::fs_error(
                &err, "scandir", &path_str,
            )),
        }
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::sorted_entry_name_bytes;
    use crate::fs::FsPath;

    #[test]
    fn a_non_utf8_name_is_written_and_listed_with_its_exact_bytes() {
        let root = std::env::temp_dir().join(format!("perry-16806-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let mut path = root.as_os_str().as_encoded_bytes().to_vec();
        path.extend_from_slice(b"/f\xff.t");
        std::fs::write(FsPath::from_bytes(&path), "x").unwrap();
        std::fs::write(root.join("ok"), "y").unwrap();
        let names = sorted_entry_name_bytes(std::fs::read_dir(&root).unwrap());
        std::fs::remove_dir_all(&root).unwrap();
        assert_eq!(names, vec![b"f\xff.t".to_vec(), b"ok".to_vec()]);
    }
}
