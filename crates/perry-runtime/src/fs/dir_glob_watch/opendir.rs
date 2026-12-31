use super::*;
// The fs-module helpers (`decode_path_value`, `build_dirent_object`,
// `DirentKind`, `build_dir_object`, `alloc_dir_state`, `fs_error*`,
// `fs_encoding_option`, `encoded_string_ptr`, `options_*`, `validate`,
// `metadata_*`, `build_stats_object`, `extract_closure_ptr`,
// `js_string_from_bytes`, ...) live in the parent `fs` module; the trunk
// reached them via `use super::*` when it was a direct child of `fs`. As a
// grandchild we glob the `fs` module directly. `fs_encoding_option` /
// `encoded_string_ptr` are private to `fs/mod.rs` but reachable here as a
// descendant module, so name them explicitly in case the glob skips privates.

use crate::agent_state::fs;

/// `fs.opendirSync(path[, options])` — codegen emits a direct call to the unmangled
/// `js_fs_opendir_sync` symbol (runtime_decls/strings.rs). Without `#[unsafe(no_mangle)]`
/// the symbol is Rust-mangled and the linker can't resolve it, so any program
/// using `opendirSync` failed with `Undefined symbols: _js_fs_opendir_sync`
/// (#4003-sibling found via #3964). The async/promises Dir paths reach the
/// shared `js_fs_opendir_value_with_path` helper directly, which is why only the sync
/// entry point was affected.
#[unsafe(no_mangle)]
pub extern "C" fn js_fs_opendir_sync(path_value: f64, options_value: f64) -> f64 {
    match js_fs_opendir_value_inner(path_value, options_value, false) {
        Ok(dir) => dir,
        Err(err) => crate::exception::throw_core(err),
    }
}

pub(crate) fn js_fs_opendir_value_with_path(
    path_value: f64,
    options_value: f64,
) -> Result<f64, crate::error::CoreError> {
    js_fs_opendir_value_inner(path_value, options_value, true)
}

fn js_fs_opendir_value_inner(
    path_value: f64,
    options_value: f64,
    include_path: bool,
) -> Result<f64, crate::error::CoreError> {
    validate::validate_path("path", path_value);
    let options_value = validate::validate_string_or_object_options("options", options_value);
    let encoding_buffer = readdir_encoding_buffer(options_value);
    let recursive = unsafe { options_bool_field(options_value, b"recursive") };
    unsafe {
        let path = match decode_path_value(path_value) {
            Some(path) => path,
            None => validate::throw_invalid_path_arg("path", path_value),
        };
        let read_dir = match fs::read_dir(&path) {
            Ok(read_dir) => read_dir,
            Err(err) => {
                return Err(if include_path {
                    fs_error(&err, "opendir", &path)
                } else {
                    fs_error_no_path(&err, "opendir")
                });
            }
        };
        let mut items = Vec::new();
        if recursive {
            collect_readdir_recursive_dirents(path.as_path(), false, &mut items);
        } else {
            for entry in read_dir.flatten() {
                if let Ok(ft) = entry.file_type() {
                    let name = entry.file_name().as_encoded_bytes().to_vec();
                    let kind = DirentKind::from_file_type(&ft);
                    items.push((name, path.as_bytes().to_vec(), false, kind));
                }
            }
            crate::cold_sort::sort_by(&mut items, |a, b| a.0.cmp(&b.0));
        }
        // The building of the next entry can collect: the list roots the finished ones.
        let scope = crate::gc::RuntimeHandleScope::new();
        let mut entries = crate::gc::RootedValues::new(&scope);
        for (name, parent, nested, kind) in &items {
            entries.push(build_dirent_object(
                name,
                encoding_buffer,
                parent,
                encoding_buffer && *nested,
                *kind,
            ));
        }
        Ok(build_dir_object(
            alloc_dir_state(entries.iter().collect()),
            &path,
        ))
    }
}

#[cfg(test)]
#[path = "opendir_birth_tests.rs"]
mod birth_tests;
