use super::fd_ops::windows_statfs;
use super::*;
use crate::closure::JsThis;
use std::os::windows::{fs::OpenOptionsExt, io::AsRawHandle};
use windows_sys::Win32::Storage::FileSystem::{
    DELETE, FILE_DISPOSITION_INFO, FileDispositionInfo, SetFileInformationByHandle,
};

crate::perry_thread_local! {
    static CALLBACK_ERROR: std::cell::Cell<Option<f64>> = const { std::cell::Cell::new(None) };
}

extern "C" fn keep_error(_closure: *const ClosureHeader, _this: JsThis, error: f64) -> f64 {
    CALLBACK_ERROR.with(|kept| kept.set(Some(error)));
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

fn assert_eperm(form: &str, error: f64) {
    unsafe {
        let text = |field: &[u8]| options_string_field(error, field);
        assert_eq!(text(b"code").as_deref(), Some("EPERM"), "{form}");
        assert_eq!(text(b"syscall").as_deref(), Some("statfs"), "{form}");
        assert_eq!(
            options_number_field(error, b"errno"),
            Some(-4048.0),
            "{form}"
        );
    }
}

#[test]
fn a_directory_and_a_file_in_it_give_the_size_of_their_volume() {
    let exe = std::env::current_exe().unwrap();
    let of_file = windows_statfs(&exe).unwrap();
    let of_dir = windows_statfs(exe.parent().unwrap()).unwrap();
    assert!(of_dir.bsize.is_power_of_two(), "{}", of_dir.bsize);
    assert_eq!(of_dir.frsize, of_dir.bsize);
    assert!(of_dir.blocks > 0);
    assert!(of_dir.bavail <= of_dir.blocks && of_dir.bfree <= of_dir.blocks);
    assert_eq!(
        (of_file.bsize, of_file.blocks),
        (of_dir.bsize, of_dir.blocks)
    );
}

#[test]
fn a_missing_path_keeps_the_error_of_the_open() {
    let missing = std::env::current_exe().unwrap().with_file_name("no such");
    let err = windows_statfs(&missing).err().unwrap();
    assert_eq!(crate::io_error::io_error_code(&err), "ENOENT");
}

/// A file marked for deletion opens for nobody while a handle to it is left,
/// whatever the rights of the process, and its directory still lists it.
#[test]
fn a_path_that_does_not_open_fails_in_every_form() {
    let _global = crate::gc::global_side_table_test_lock();
    let _no_move = crate::gc::GcSuppressScope::new();
    let path = std::env::temp_dir().join(format!("perry-statfs-{}", std::process::id()));
    std::fs::write(&path, b"x").unwrap();
    let held = std::fs::OpenOptions::new()
        .access_mode(DELETE)
        .open(&path)
        .unwrap();
    let mark = FILE_DISPOSITION_INFO { DeleteFile: true };
    // SAFETY: the handle is open, and `mark` is of the class and size given.
    let marked = unsafe {
        SetFileInformationByHandle(
            held.as_raw_handle(),
            FileDispositionInfo,
            (&raw const mark).cast(),
            std::mem::size_of_val(&mark) as u32,
        )
    };
    assert_ne!(marked, 0, "{}", std::io::Error::last_os_error());
    assert!(fs::metadata(&path).is_ok(), "the probe must pass");
    assert!(windows_statfs(&path).is_err(), "the open must fail");

    let undefined = f64::from_bits(crate::value::TAG_UNDEFINED);
    let text = path.to_str().unwrap();
    let name = js_string_from_bytes(text.as_ptr(), text.len() as u32);
    let name = crate::value::js_nanbox_string(name as i64);

    let sync = crate::exception::catch_js_throw(|| js_fs_statfs_sync_options(name, undefined));
    assert_eperm("sync", sync.unwrap_err());

    let promise = crate::node_submodules::fs_promises::thunk_fs_promises_statfs(
        std::ptr::null(),
        JsThis::UNDEFINED,
        name,
        undefined,
    );
    let promise = crate::value::js_nanbox_get_pointer(promise) as *mut crate::promise::Promise;
    assert_eq!(crate::promise::js_promise_state(promise), 2);
    assert_eperm("promise", crate::promise::js_promise_reason(promise));

    let callback = crate::closure::js_closure_alloc(crate::fn_info!(keep_error, 1), 0);
    let callback = crate::value::js_nanbox_pointer(callback as i64);
    let call = |path| {
        crate::exception::catch_js_throw(|| js_fs_statfs_callback(path, callback, undefined))
    };
    assert!(call(1.0).is_err(), "an argument error is thrown");
    assert!(call(name).is_ok(), "a file system error is not thrown");
    assert!(
        CALLBACK_ERROR.with(|kept| kept.get()).is_none(),
        "called back too early"
    );
    for _ in 0..100 {
        crate::timer::js_callback_timer_tick();
        if CALLBACK_ERROR.with(|kept| kept.get()).is_some() {
            break;
        }
    }
    assert_eperm(
        "callback",
        CALLBACK_ERROR
            .with(|kept| kept.take())
            .expect("called back"),
    );
}
