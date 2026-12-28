//! Glob consumers of the one Perex compiler/matcher and program owner.
use super::*;
use crate::regex::perex_glob::{GlobProgram, NativeText};
use crate::regex::perex_memory::MemoryBudget;
use crate::regex::perex_runtime::EngineError;
use crate::value::{TAG_FALSE, js_nanbox_get_pointer, js_nanbox_pointer, js_nanbox_string};
use perex::binding::BoundSubject;
use perex::{Budget, executor::ExecError};

fn text<'s>(scope: &'s RuntimeHandleScope, text: &str) -> RuntimeHandle<'s> {
    scope.root_nanbox_f64(js_nanbox_string(crate::string::js_string_from_bytes(
        text.as_ptr(),
        text.len() as u32,
    ) as i64))
}
fn bytes(value: f64) -> Vec<u8> {
    let mut short = [0; crate::value::SHORT_STRING_MAX_LEN];
    let (p, n) = crate::string::str_bytes_from_jsvalue(value, &mut short).unwrap();
    unsafe { std::slice::from_raw_parts(p, n as usize).to_vec() }
}
fn set(owner: &RuntimeHandle<'_>, name: &[u8], value: f64) {
    let scope = RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(value);
    let key = crate::string::canonical_key(name);
    assert!(crate::proxy::create_data_property(
        owner.get_nanbox_f64(),
        js_nanbox_string(key as i64),
        value.get_nanbox_f64()
    ));
}

#[test]
fn perex_glob_path_modes_match_original_unicode_and_absolute_end() {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    super::perex_public::register_host_roots();
    for (path, pattern, win32, expected) in [
        ("src/é.ts", "src/é.ts", false, 1),
        ("src/😀.ts", "src/{😀,é}.ts", false, 1),
        ("src/a.ts", "src/*.ts", false, 1),
        ("src/a.ts\n", "src/*.ts", false, 0),
        ("src/a\nb.ts", "src/*.ts", false, 1),
        ("src/a.ts\u{2028}", "src/*.ts", false, 0),
        (r"src\é.ts", "src/é.ts", true, 1),
        (r"src\nested\a.ts", "src/**/*.ts", true, 1),
        (r"src\nested\a.ts", "src/*.ts", true, 0),
        (r"src\a.ts", "src/*.ts", false, 0),
    ] {
        let scope = RuntimeHandleScope::new();
        let path_value = text(&scope, path);
        let pattern_value = text(&scope, pattern);
        let value = if win32 {
            crate::path::js_path_win32_matches_glob(
                js_nanbox_get_pointer(path_value.get_nanbox_f64()) as *const _,
                js_nanbox_get_pointer(pattern_value.get_nanbox_f64()) as *const _,
            )
        } else {
            crate::path::js_path_posix_matches_glob(
                js_nanbox_get_pointer(path_value.get_nanbox_f64()) as *const _,
                js_nanbox_get_pointer(pattern_value.get_nanbox_f64()) as *const _,
            )
        };
        assert_eq!(value, expected, "{path:?} / {pattern:?} win32={win32}");
        assert_eq!(bytes(path_value.get_nanbox_f64()), path.as_bytes());
    }
}

struct Directory(std::path::PathBuf);
impl Directory {
    fn new() -> Self {
        let suffix = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!("perex-glob-{}-{suffix}", std::process::id()));
        std::fs::create_dir(&path).unwrap();
        for name in ["keep.txt", "skip.txt", "other.md"] {
            std::fs::write(path.join(name), b"test").unwrap();
        }
        Self(path)
    }
}
impl Drop for Directory {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).unwrap();
    }
}
extern "C" fn exclude(
    _: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    arg: f64,
) -> f64 {
    let scope = RuntimeHandleScope::new();
    let arg = scope.root_nanbox_f64(arg);
    gc_collect_minor();
    let pattern = text(&scope, "*.*");
    assert!(crate::fs::bun_glob_matches(pattern.get_nanbox_f64(), arg.get_nanbox_f64()).unwrap());
    gc_collect_minor();
    f64::from_bits(if bytes(arg.get_nanbox_f64()) == b"skip.txt" {
        crate::value::TAG_TRUE
    } else {
        TAG_FALSE
    })
}
extern "C" fn throw_exclude(
    _: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    _: f64,
) -> f64 {
    gc_collect_minor();
    crate::exception::test_throw(991.0)
}
