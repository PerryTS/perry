//! Windows-specific link helpers for the Win32 link step (`is_windows`
//! branch of `build_and_run_link`). Holds the system-library link line and the
//! comctl32 v6 application-manifest embed. Extracted from `link/mod.rs` to keep
//! that file under the 2000-line CI gate (`scripts/check/check_file_size.sh`).
//!
//! Compiled Windows UI apps bound comctl32 v5 because Perry embedded no
//! application manifest into the linked `.exe`, so every common control
//! (buttons, list views, edit boxes…) rendered in the unthemed Win95/classic
//! style regardless of the OS theme. Embedding a manifest that declares the
//! `Microsoft.Windows.Common-Controls` v6 side-by-side dependency activates
//! visual styles (the Fluent look) on Windows 10/11. See issue #4681 /
//! discussion #3486.

use super::{
    find_lld_link, find_msvc_lib_paths, find_msvc_link_exe, find_perry_windows_sdk,
    is_native_windows_target,
};
use anyhow::{Result, anyhow};
use std::path::{Path, PathBuf};
use std::process::Command;

#[cfg(target_os = "windows")]
use super::super::library_search::find_windows_sdk_mt_dir;

/// Win32 application manifest embedded into UI executables. Declares the
/// comctl32 v6 (`Microsoft.Windows.Common-Controls`) side-by-side dependency
/// so common controls render with visual styles instead of the unthemed
/// classic style, plus an `asInvoker` execution level.
pub(crate) const WINDOWS_APP_MANIFEST: &str = include_str!("windows_app.manifest");

/// The linker for a Windows target. Two are supported:
///   Lightweight: lld-link (from LLVM) + xwin'd sysroot (from `perry setup windows`)
///   MSVC:        link.exe + Visual Studio's VCTools + Windows SDK
///
/// Precedence on native Windows:
///   1. PERRY_LLD_LINK env var (explicit override — always wins)
///   2. xwin'd sysroot present at %LOCALAPPDATA%\perry\windows-sdk → lld-link
///      (if user ran `perry setup windows`, they've opted into this path)
///   3. vswhere finds VCTools-enabled VS install → MSVC link.exe
///   4. Bail with two-option install hint
pub(crate) fn find_linker(target: Option<&str>, is_cross_windows: bool) -> Result<PathBuf> {
    Ok(if let Ok(lld) = std::env::var("PERRY_LLD_LINK") {
        PathBuf::from(lld)
    } else if !is_cross_windows && find_perry_windows_sdk().is_some() {
        // User ran `perry setup windows`. Use LLVM's lld-link.
        match find_lld_link() {
            Some(p) => p,
            None => {
                return Err(anyhow!(
                    "`perry setup windows` has populated a Windows SDK at {} but \
                     LLVM's lld-link.exe is missing. Install LLVM via:\n\
                     \x20  winget install LLVM.LLVM\n\
                     then open a new terminal and retry.",
                    find_perry_windows_sdk().unwrap().display()
                ));
            }
        }
    } else if let Some(path) = find_msvc_link_exe(target) {
        path
    } else if is_cross_windows {
        eprintln!(
            "Warning: lld-link not found for cross-compilation. Install: rustup component add llvm-tools"
        );
        PathBuf::from("link.exe")
    } else {
        // Native Windows: neither MSVC (via vswhere) nor the xwin'd sysroot
        // is present. Fail fast with both install paths — matches the
        // `find_clang` context pattern in perry-codegen/src/linker.rs.
        return Err(anyhow!(
            "No Windows linker toolchain found. Perry needs either MSVC link.exe + \
             Windows SDK, or LLVM's lld-link + the xwin'd sysroot from `perry setup \
             windows`. Pick whichever is lighter for you:\n\
             \n\
             \x20  A) Lightweight (LLVM + xwin, ~1.5 GB, no Visual Studio needed):\n\
             \x20       winget install LLVM.LLVM\n\
             \x20       perry setup windows\n\
             \n\
             \x20  B) MSVC (Visual Studio Build Tools + C++ workload, ~8 GB):\n\
             \x20       Visual Studio Installer → Modify → \"Desktop development with C++\"\n\
             \x20       or: winget install Microsoft.VisualStudio.2022.BuildTools --override \
             \"--quiet --wait --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended\"\n\
             \n\
             Then open a new terminal and retry. Run `perry doctor` to verify."
        ));
    })
}

/// Tells the linker where the libraries of C and of Windows are.
///
/// A developer shell's LIB points at the host architecture. Always
/// replace it for cross-architecture Windows targets; otherwise an x64
/// prompt silently feeds x64 import libraries to an ARM64 link.
pub(crate) fn set_library_paths(cmd: &mut Command, target: Option<&str>, is_cross_windows: bool) {
    if std::env::var("LIB").is_err() || !is_native_windows_target(target) {
        if let Some(lib_paths) = find_msvc_lib_paths(target) {
            cmd.env("LIB", lib_paths);
        } else if is_cross_windows {
            eprintln!(
                "Warning: No Windows SDK library paths found. Set PERRY_WINDOWS_SYSROOT to your xwin sysroot."
            );
        }
    }
}

/// Append the Windows system import libraries the runtime/UI/stdlib link
/// against: the Win32 GUI + shell stack, the MSVC dynamic CRT, and the extra
/// API libs the Rust runtime pulls in. Always emitted on Windows targets (the
/// `whoami`/`winhttp`/etc. symbols are needed even by console binaries through
/// `perry-stdlib`).
pub(super) fn add_system_libs(cmd: &mut Command, target: Option<&str>) {
    // Win32 GUI + shell system libraries.
    cmd.arg("user32.lib")
        .arg("gdi32.lib")
        .arg("gdiplus.lib")
        .arg("msimg32.lib")
        .arg("kernel32.lib")
        .arg("shell32.lib")
        // shlwapi.lib exports SHCreateMemStream, used by the Windows Image
        // widget to hand downloaded bytes to GDI+. Like WinHTTP below, the
        // windows-rs #[link] metadata is lost through perry-ui-windows's
        // staticlib boundary; omitting this import library made every UI
        // doc-test fail with LNK2019.
        .arg("shlwapi.lib")
        .arg("ole32.lib")
        .arg("comctl32.lib")
        // Perry strips bundled `.dll` import-library members from the UI
        // staticlib during runtime deduplication. Keep every UI import explicit
        // here so the trimmed archive remains self-contained at final link:
        // uxtheme provides SetWindowTheme, winspool supplies the print-dialog
        // imports, and rpcrt4 provides UuidCreate (windows-core GUID::new).
        .arg("uxtheme.lib")
        .arg("winspool.lib")
        .arg("rpcrt4.lib")
        .arg("advapi32.lib")
        .arg("comdlg32.lib")
        .arg("ws2_32.lib")
        .arg("dwmapi.lib");
    // MSVC CRT (dynamic) and additional Windows API libraries needed by the Rust runtime.
    cmd.arg("msvcrt.lib")
        .arg("vcruntime.lib")
        .arg("ucrt.lib")
        .arg("bcrypt.lib")
        .arg("ntdll.lib")
        .arg("userenv.lib")
        // secur32.lib exports `GetUserNameExW`, called by the `whoami`
        // crate (transitively pulled in via `sqlx-mysql`/`sqlx-postgres`
        // through `perry-stdlib`). Without it, every doc-test that
        // touches stdlib fails on the Windows runner with
        // `LNK2019: unresolved external symbol __imp_GetUserNameExW`.
        // Closes #220.
        .arg("secur32.lib")
        .arg("oleaut32.lib")
        .arg("propsys.lib")
        .arg("runtimeobject.lib")
        .arg("iphlpapi.lib")
        // winhttp.lib — perry-ui-windows::widgets::image::fetch_url_blocking
        // uses WinHttpOpen/Connect/OpenRequest/SendRequest/ReceiveResponse
        // to fetch Image(url) bytes. The `windows` crate's `Win32_Networking_WinHttp`
        // feature emits #[link] attrs in the rlib, but those don't propagate
        // through perry-ui-windows's `staticlib` crate-type to perry's final
        // link line. Closes #732.
        .arg("winhttp.lib");
    if super::windows_target_arch(target) == Some(super::WindowsTargetArch::Aarch64) {
        // MSVC's ARM64 setjmp is a compiler intrinsic whose implementation
        // lives in the static VCRuntime archive. Perry's Rust staticlib cannot
        // propagate that native-link directive through to this final PE link.
        cmd.arg("libvcruntime.lib");
    }
}

/// Embed the comctl32 v6 application manifest into a UI executable so common
/// controls render with visual styles (Fluent look) instead of the unthemed
/// Win95/classic style. Without the side-by-side
/// `Microsoft.Windows.Common-Controls` v6 dependency the process binds comctl32
/// v5 and every button/list/edit box looks decades old — issue #4681 /
/// discussion #3486. No-op unless `needs_ui` so console-only binaries stay
/// manifest-free.
///
/// `lld-link` embeds `/MANIFESTINPUT:` content via `/MANIFEST:EMBED` entirely
/// in-process, but MSVC `link.exe` shells out to the Windows SDK's `mt.exe` to
/// merge the manifest. Perry runs a vswhere-located `link.exe` from a plain
/// shell (no `vcvars64.bat` PATH), so `mt.exe` is normally unreachable and the
/// link died with `LNK1158: cannot run 'mt.exe'` on every UI build since this
/// embed landed (v0.5.1129 / #4683) — issue #6023. For MSVC we now put the SDK
/// bin dir holding `mt.exe` on the child's PATH, and if `mt.exe` can't be
/// found at all we skip the embed with a warning (an unthemed app that builds
/// beats a fatal LNK1158). `/MANIFESTUAC:NO` suppresses the linker's
/// auto-generated UAC fragment so it can't produce a second `trustInfo`
/// element alongside the one in our input manifest (which already declares
/// `asInvoker`).
pub(crate) fn embed_app_manifest(cmd: &mut Command, needs_ui: bool) {
    if !needs_ui {
        return;
    }
    if linker_is_msvc_link_exe(cmd) && !ensure_mt_exe_reachable(cmd) {
        eprintln!(
            "Warning: mt.exe (Windows SDK manifest tool) not found on PATH or under \
             Windows Kits\\10\\bin — linking without the comctl32 v6 application \
             manifest so the build can succeed (MSVC link.exe would otherwise fail \
             with LNK1158, issue #6023). Common controls will render in the \
             unthemed classic style. Fix: install the Windows 10/11 SDK via the \
             Visual Studio Installer, or compile from a vcvars64.bat developer \
             prompt."
        );
        return;
    }
    let manifest_path = std::env::temp_dir().join(format!(
        "perry_app_manifest_{}.manifest",
        std::process::id()
    ));
    match std::fs::write(&manifest_path, WINDOWS_APP_MANIFEST) {
        Ok(()) => {
            cmd.arg("/MANIFEST:EMBED")
                .arg("/MANIFESTUAC:NO")
                .arg(format!("/MANIFESTINPUT:{}", manifest_path.display()));
        }
        Err(e) => {
            eprintln!(
                "Warning: could not write Windows application manifest to {} ({e}); \
                 common controls will render in the unthemed classic style.",
                manifest_path.display()
            );
        }
    }
}

/// True when the link command runs MSVC `link.exe` (as opposed to `lld-link`
/// or a cc driver) — the only linker whose manifest embed depends on `mt.exe`.
/// Matches on the program's file stem so both bare (`link.exe`, cross-compile
/// fallback) and vswhere-resolved absolute paths classify correctly.
pub(crate) fn linker_is_msvc_link_exe(cmd: &Command) -> bool {
    Path::new(cmd.get_program())
        .file_stem()
        .and_then(|s| s.to_str())
        .is_some_and(|s| s.eq_ignore_ascii_case("link"))
}

/// Make sure `link.exe` will be able to spawn `mt.exe` (#6023): if it's
/// already on PATH (developer prompt) do nothing; otherwise locate the
/// Windows SDK bin dir that holds it and prepend that to the child's PATH.
/// Returns false only when `mt.exe` can't be found anywhere, in which case
/// the caller skips the manifest embed entirely.
#[cfg(target_os = "windows")]
fn ensure_mt_exe_reachable(cmd: &mut Command) -> bool {
    let on_path = Command::new("where")
        .arg("mt.exe")
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false);
    if on_path {
        return true;
    }
    if let Some(dir) = find_windows_sdk_mt_dir() {
        let mut parts = vec![dir];
        if let Some(existing) = std::env::var_os("PATH") {
            parts.extend(std::env::split_paths(&existing));
        }
        if let Ok(joined) = std::env::join_paths(parts) {
            cmd.env("PATH", joined);
            return true;
        }
    }
    false
}

/// Non-Windows hosts can't probe a Windows SDK, and the cross-compile path
/// links with lld-link anyway (the bare `link.exe` fallback only fires after
/// a loud lld-link-missing warning), so always embed.
#[cfg(not(target_os = "windows"))]
fn ensure_mt_exe_reachable(_cmd: &mut Command) -> bool {
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_ui_system_imports_survive_the_staticlib_boundary() {
        let mut command = Command::new("link.exe");
        add_system_libs(&mut command, Some("windows-aarch64"));
        let args: Vec<_> = command
            .get_args()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect();
        assert!(args.iter().any(|arg| arg == "shlwapi.lib"));
        assert!(args.iter().any(|arg| arg == "winhttp.lib"));
        assert!(args.iter().any(|arg| arg == "uxtheme.lib"));
        assert!(args.iter().any(|arg| arg == "winspool.lib"));
        assert!(args.iter().any(|arg| arg == "rpcrt4.lib"));
        assert!(args.iter().any(|arg| arg == "libvcruntime.lib"));

        let mut x64_command = Command::new("link.exe");
        add_system_libs(&mut x64_command, Some("windows-x86_64"));
        assert!(!x64_command.get_args().any(|arg| arg == "libvcruntime.lib"));
    }
}
