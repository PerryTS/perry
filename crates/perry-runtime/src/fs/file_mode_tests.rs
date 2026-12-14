//! A `mode` argument reaches `open(2)` / `mkdir(2)`: it is masked by the
//! umask, applies only to what the call creates, and never widens an
//! existing entry.
use super::*;
use std::os::unix::fs::PermissionsExt;

fn boxed(text: &str) -> f64 {
    crate::value::js_nanbox_string(js_string_from_bytes(text.as_ptr(), text.len() as u32) as i64)
}

fn mode_of(path: &std::path::Path) -> u32 {
    std::fs::metadata(path).unwrap().permissions().mode() & 0o777
}

fn scratch(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "perry-file-mode-{name}-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn with_umask(mask: libc::mode_t, f: impl FnOnce()) {
    let previous = unsafe { libc::umask(mask) };
    f();
    unsafe { libc::umask(previous) };
}

#[test]
fn open_sync_creates_with_the_mode_under_the_umask() {
    let dir = scratch("open");
    with_umask(0o022, || {
        for (name, flags, mode, expected) in [
            ("a", "wx", 0o600 as f64, 0o600),
            ("b", "w", 0o777 as f64, 0o755),
            ("c", "w", f64::from_bits(crate::value::TAG_UNDEFINED), 0o644),
        ] {
            let path = dir.join(name);
            let fd = js_fs_open_sync(boxed(path.to_str().unwrap()), boxed(flags), mode);
            js_fs_close_sync(fd);
            assert_eq!(mode_of(&path), expected, "{name}");
        }
        let octal = dir.join("d");
        let fd = js_fs_open_sync(boxed(octal.to_str().unwrap()), boxed("w"), boxed("640"));
        js_fs_close_sync(fd);
        assert_eq!(mode_of(&octal), 0o640);
        for (mode, code) in [
            (4294967296.0, "ERR_OUT_OF_RANGE"),
            (boxed("9"), "ERR_INVALID_ARG_VALUE"),
        ] {
            let rejected = dir.join("e");
            let error = crate::exception::catch_js_throw(|| {
                js_fs_open_sync(boxed(rejected.to_str().unwrap()), boxed("w"), mode)
            })
            .expect_err("an invalid mode throws");
            let scope = crate::gc::RuntimeHandleScope::new();
            let error = scope.root_nanbox_f64(error);
            let code_key = boxed("code");
            let thrown = unsafe {
                crate::object::js_object_get_property_key(error.get_nanbox_f64(), code_key)
            };
            assert_eq!(string_value(thrown).as_deref(), Some(code));
            assert!(!rejected.exists(), "an invalid mode creates nothing");
        }
        let existing = dir.join("a");
        let fd = js_fs_open_sync(boxed(existing.to_str().unwrap()), boxed("w"), 0o777 as f64);
        js_fs_close_sync(fd);
        assert_eq!(mode_of(&existing), 0o600);
    });
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn mkdir_mode_is_masked_reaches_parents_and_spares_existing_dirs() {
    let dir = scratch("mkdir");
    with_umask(0o022, || {
        let wide = dir.join("wide");
        js_fs_mkdir_sync_options(boxed(wide.to_str().unwrap()), 0o777 as f64);
        assert_eq!(mode_of(&wide), 0o755);

        let leaf = dir.join("p").join("q");
        let options = crate::object::js_object_alloc(0, 2);
        let scope = crate::gc::RuntimeHandleScope::new();
        let options = scope.root_raw_mut_ptr(options);
        crate::object::js_object_set_field_by_name(
            options.get_raw_mut_ptr(),
            crate::string::canonical_key(b"recursive"),
            f64::from_bits(crate::value::JSValue::bool(true).bits()),
        );
        crate::object::js_object_set_field_by_name(
            options.get_raw_mut_ptr(),
            crate::string::canonical_key(b"mode"),
            0o700 as f64,
        );
        let value = || crate::value::js_nanbox_pointer(options.get_raw_mut_ptr::<u8>() as i64);
        js_fs_mkdir_sync_options(boxed(leaf.to_str().unwrap()), value());
        assert_eq!(mode_of(&dir.join("p")), 0o700);
        assert_eq!(mode_of(&leaf), 0o700);

        js_fs_mkdir_sync_options(boxed(wide.to_str().unwrap()), value());
        assert_eq!(mode_of(&wide), 0o755);
    });
    let _ = std::fs::remove_dir_all(&dir);
}
