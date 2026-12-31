//! The default output path for a compile — the file `perry app.ts` writes when
//! the user gave no `-o`.
//!
//! One source of truth, shared by the compile pipeline (`run_pipeline`, which
//! links to this path) and the build cache (`build_cache`, which fingerprints
//! it to decide whether a rebuild is needed). Two independent copies would drift apart;
//! one place is what keeps the Android arm below correct in both.

use std::path::PathBuf;

use super::wasi_flavour::Flavour;
use super::{is_android_target, is_windows_target, windows_default_output_extension};

/// The output file a compile targets when no `-o` was given.
///
/// `stem` is the already-sanitized entry-file stem (`app.ts` → `app`).
pub(super) fn default_output_path(
    is_dylib: bool,
    is_staticlib: bool,
    target: Option<&str>,
    stem: &str,
) -> PathBuf {
    if is_dylib {
        // #4771 — keyed on the target like the rest of this file (host is
        // only the fallback when no `--target` was given), not on host cfg
        // alone: `--target windows` must yield `.dll` regardless of host.
        // Same by-output-type table as `windows_default_output_extension`, which
        // covers the `-o NAME` path; this covers the no-`-o` default.
        if is_windows_target(target) {
            PathBuf::from(format!("{}.dll", stem))
        } else if is_apple_target(target) {
            PathBuf::from(format!("{}.dylib", stem))
        } else {
            PathBuf::from(format!("{}.so", stem))
        }
    } else if is_staticlib {
        // #1088 — Windows hosts expect `.lib`; everywhere else uses
        // the Unix `lib<stem>.a` convention so the archive is reachable
        // from `-l<stem>` at the host's link step.
        if is_windows_target(target) {
            PathBuf::from(format!("{}.lib", stem))
        } else {
            PathBuf::from(format!("lib{}.a", stem))
        }
    } else if matches!(target, Some("harmonyos") | Some("harmonyos-simulator"))
        || is_android_target(target)
    {
        // #5740 — Android targets link with `-shared` and ship as a `.so`
        // that `PerryActivity` dlopens; there is no standalone executable
        // shipping shape.
        // HarmonyOS apps ship as .so loaded by the ArkTS runtime via
        // napi_module_register — there is no standalone executable
        // shipping shape. `lib` prefix matches the dlopen name used by
        // the generated ArkTS shim (`import entry from 'libapp.so'`),
        // and the Android/Wear OS jniLibs copy expects a `.so` too.
        PathBuf::from(format!("lib{}.so", stem))
    } else if is_windows_target(target) {
        PathBuf::from(format!("{}.exe", stem))
    } else if target.is_some_and(|t| Flavour::from_target(t).is_some()) {
        PathBuf::from(format!("{}.wasm", stem))
    } else {
        PathBuf::from(stem)
    }
}

/// The file that `-o output` names. PowerShell and cmd do not launch a file
/// without an extension, so on a Windows target such a name gets the one of
/// its output type; a name with an extension stays as it is.
pub(super) fn requested_output_path(
    output: PathBuf,
    is_dylib: bool,
    is_staticlib: bool,
    target: Option<&str>,
) -> PathBuf {
    if is_windows_target(target) && output.extension().is_none() {
        output.with_extension(windows_default_output_extension(is_dylib, is_staticlib))
    } else {
        output
    }
}

/// The file of a static C library (`--output-type cstaticlib`) when no `-o`
/// was given.
pub(super) fn c_archive_path(target: Option<&str>, stem: &str) -> PathBuf {
    match is_windows_target(target) {
        true => PathBuf::from(format!("{stem}.lib")),
        false => PathBuf::from(format!("lib{stem}.a")),
    }
}

/// The file of a C library (`--output-type cdylib`) when no `-o` was given:
/// the name a C compiler looks for with `-l<stem>`.
pub(super) fn c_library_path(target: Option<&str>, stem: &str) -> PathBuf {
    if is_windows_target(target) {
        PathBuf::from(format!("{stem}.dll"))
    } else if is_apple_target(target) {
        PathBuf::from(format!("lib{stem}.dylib"))
    } else {
        PathBuf::from(format!("lib{stem}.so"))
    }
}

/// `--target macos` or any embedded-Apple target, or a native build on a
/// macOS host — the platforms whose shared-library convention is `.dylib`.
fn is_apple_target(target: Option<&str>) -> bool {
    matches!(
        target,
        Some(
            "macos"
                | "ios"
                | "ios-simulator"
                | "tvos"
                | "tvos-simulator"
                | "watchos"
                | "watchos-simulator"
                | "visionos"
                | "visionos-simulator"
        )
    ) || (target.is_none() && cfg!(target_os = "macos"))
}

#[cfg(test)]
mod tests {
    use super::default_output_path;
    use std::path::PathBuf;

    fn exe(target: Option<&str>, stem: &str) -> PathBuf {
        default_output_path(false, false, target, stem)
    }

    /// #5740 bug 4: `--target android` must not yield the bare stem, or the link runs with
    /// `-o app` inside an Android project where `app/` is a directory:
    /// `ld.lld: cannot open output file app: Is a directory`.
    #[test]
    fn android_defaults_to_shared_library() {
        assert_eq!(exe(Some("android"), "app"), PathBuf::from("libapp.so"));
        assert_eq!(exe(Some("android"), "hello"), PathBuf::from("libhello.so"));
        assert_eq!(
            exe(Some("android-x86_64"), "app"),
            PathBuf::from("libapp.so")
        );
    }

    #[test]
    fn a_requested_name_without_extension_gets_one_on_windows_only() {
        use super::requested_output_path;
        let exe = |name: &str, target| requested_output_path(name.into(), false, false, target);
        assert_eq!(
            exe("out/app", Some("windows")),
            PathBuf::from("out/app.exe")
        );
        assert_eq!(exe("app.appx", Some("windows")), PathBuf::from("app.appx"));
        assert_eq!(exe("app", Some("linux")), PathBuf::from("app"));
        assert_eq!(
            requested_output_path("app".into(), true, false, Some("windows")),
            PathBuf::from("app.dll")
        );
    }

    /// Wear OS links exactly like Android (same NDK, triple, cdylib + TLS
    /// model — see `link::build_and_run`'s `is_android`), so it needs the
    /// same default.
    #[test]
    fn wearos_defaults_to_shared_library() {
        assert_eq!(exe(Some("wearos"), "app"), PathBuf::from("libapp.so"));
    }

    #[test]
    fn a_c_library_has_the_name_a_c_compiler_looks_for() {
        use super::c_library_path;
        let path = |target| c_library_path(Some(target), "calc");
        assert_eq!(path("macos"), PathBuf::from("libcalc.dylib"));
        assert_eq!(path("ios"), PathBuf::from("libcalc.dylib"));
        assert_eq!(path("linux"), PathBuf::from("libcalc.so"));
        assert_eq!(path("android"), PathBuf::from("libcalc.so"));
        assert_eq!(path("windows"), PathBuf::from("calc.dll"));
        let archive = |target| super::c_archive_path(Some(target), "calc");
        assert_eq!(archive("linux"), PathBuf::from("libcalc.a"));
        assert_eq!(archive("windows"), PathBuf::from("calc.lib"));
        let here = match cfg!(target_os = "macos") {
            true => "libcalc.dylib",
            false if cfg!(windows) => "calc.dll",
            false => "libcalc.so",
        };
        assert_eq!(c_library_path(None, "calc"), PathBuf::from(here));
    }

    #[test]
    fn harmonyos_still_defaults_to_shared_library() {
        assert_eq!(exe(Some("harmonyos"), "app"), PathBuf::from("libapp.so"));
        assert_eq!(
            exe(Some("harmonyos-simulator"), "app"),
            PathBuf::from("libapp.so")
        );
    }

    #[test]
    fn windows_target_defaults_to_exe() {
        assert_eq!(exe(Some("windows"), "app"), PathBuf::from("app.exe"));
        assert_eq!(exe(Some("windows-winui"), "app"), PathBuf::from("app.exe"));
        assert_eq!(
            exe(Some("windows-aarch64"), "app"),
            PathBuf::from("app.exe")
        );
    }

    /// The unix/native executable shape must stay a bare, extension-less name.
    #[test]
    fn unix_targets_default_to_bare_stem() {
        assert_eq!(exe(Some("linux"), "app"), PathBuf::from("app"));
        assert_eq!(exe(Some("macos"), "app"), PathBuf::from("app"));
        #[cfg(not(target_os = "windows"))]
        assert_eq!(exe(None, "app"), PathBuf::from("app"));
    }

    #[test]
    fn staticlib_keeps_its_conventions() {
        assert_eq!(
            default_output_path(false, true, Some("linux"), "app"),
            PathBuf::from("libapp.a")
        );
        assert_eq!(
            default_output_path(false, true, Some("windows"), "app"),
            PathBuf::from("app.lib")
        );
    }

    /// #4771 finish — an extension-less `--output-type dylib` build keys the
    /// extension on the target: `.dll` for Windows, `.dylib` for the Apple family, `.so`
    /// elsewhere.
    #[test]
    fn dylib_extension_keys_on_target() {
        let dylib = |target| default_output_path(true, false, target, "app");
        assert_eq!(dylib(Some("windows")), PathBuf::from("app.dll"));
        assert_eq!(dylib(Some("windows-winui")), PathBuf::from("app.dll"));
        assert_eq!(dylib(Some("macos")), PathBuf::from("app.dylib"));
        assert_eq!(dylib(Some("ios")), PathBuf::from("app.dylib"));
        assert_eq!(dylib(Some("ios-simulator")), PathBuf::from("app.dylib"));
        assert_eq!(dylib(Some("linux")), PathBuf::from("app.so"));
    }

    /// No `--target` falls back to the host's shared-library convention.
    #[test]
    fn dylib_uses_the_host_shared_library_extension() {
        let out = default_output_path(true, false, None, "app");
        #[cfg(target_os = "macos")]
        assert_eq!(out, PathBuf::from("app.dylib"));
        #[cfg(target_os = "windows")]
        assert_eq!(out, PathBuf::from("app.dll"));
        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        assert_eq!(out, PathBuf::from("app.so"));
    }
}
