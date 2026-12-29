//! App Intents in Apple app bundles. A program with `@tool` methods built as
//! a macOS or iOS app links the Swift source `--intents-format swift` writes,
//! and its bundle gets the `Metadata.appintents` the system reads to list the
//! intents, extracted before the bundle is signed.

use super::CompilationContext;
use anyhow::{Context, Result, anyhow};
use std::path::{Path, PathBuf};
use std::process::Command;

/// The Swift module the intents compile into; the metadata names its types.
const MODULE: &str = "PerryAppIntents";

/// The protocols whose conformances swiftc records as constant values for
/// the metadata processor.
const CONST_PROTOCOLS: &str = r#"["AppIntent", "AppShortcutsProvider", "AppEntity", "AppEnum",
"EntityQuery", "TransientEntity", "DynamicOptionsProvider", "AppIntentsPackage"]"#;

pub(super) struct Platform {
    sdk: &'static str,
    triple: String,
    family: &'static str,
    deployment: &'static str,
}

/// The App Intents platform of an app built for `target`. It needs a macOS
/// host, where `swiftc` and the SDKs are.
pub(super) fn platform(target: Option<&str>) -> Option<Platform> {
    let ios = |sdk, triple: &str| Platform {
        sdk,
        triple: triple.to_string(),
        family: "iOS",
        deployment: "17.0",
    };
    if !cfg!(target_os = "macos") {
        return None;
    }
    match target {
        Some("ios") => Some(ios("iphoneos", "arm64-apple-ios17.0")),
        Some("ios-simulator") => Some(ios("iphonesimulator", "arm64-apple-ios17.0-simulator")),
        None | Some("macos") => Some(Platform {
            sdk: "macosx",
            triple: format!(
                "{}-apple-macos13.0",
                if cfg!(target_arch = "x86_64") {
                    "x86_64"
                } else {
                    "arm64"
                }
            ),
            family: "macOS",
            deployment: "13.0",
        }),
        _ => None,
    }
}

/// The Swift source of the program's intents, when this build is an app
/// bundle that can carry them. A tool App Intents cannot carry leaves the
/// app without intents and says so.
pub(super) fn source_for_app(
    ctx: &CompilationContext,
    target: Option<&str>,
    output_type: &str,
) -> Option<String> {
    let ios = matches!(target, Some("ios" | "ios-simulator"));
    let macos_app = ctx.needs_ui && matches!(target, None | Some("macos"));
    if !ctx.declares_tools
        || output_type != "executable"
        || !(ios || macos_app)
        || super::link::extra_link_args_link_a_library()
    {
        return None;
    }
    if platform(target).is_none() {
        eprintln!("warning: the app has no App Intents: they build only on a macOS host");
        return None;
    }
    #[cfg(feature = "backend-swiftui")]
    let source = perry_codegen_widget::swiftui::emit_app_intents(
        ctx.native_modules.values().flat_map(|m| &m.tools),
    )
    .map_err(|e| e.to_string());
    #[cfg(not(feature = "backend-swiftui"))]
    let source = Err("this perry is built without the `backend-swiftui` feature".to_string());
    source
        .map_err(|e| eprintln!("warning: the app has no App Intents: {e}"))
        .ok()
}

fn xcrun(sdk: &str, args: &[&str]) -> Result<String> {
    let out = Command::new("xcrun")
        .arg("--sdk")
        .arg(sdk)
        .args(args)
        .output()
        .context("run xcrun")?;
    if !out.status.success() {
        return Err(anyhow!(
            "xcrun {} failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&out.stderr)
        ));
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// `.../XcodeDefault.xctoolchain`, from the `swiftc` inside it.
fn toolchain_dir(swiftc: &str) -> Result<PathBuf> {
    Path::new(swiftc)
        .ancestors()
        .nth(3)
        .map(Path::to_path_buf)
        .ok_or_else(|| anyhow!("no toolchain above {swiftc}"))
}

/// Where the intents' source, object and constant values live, one per
/// process so concurrent builds of a project do not share them. Absolute,
/// because the constant values name the source and the metadata processor
/// matches that name against its source list.
fn work_dir(ctx: &CompilationContext) -> Result<PathBuf> {
    let dir = ctx
        .cache_dir
        .join("app-intents")
        .join(std::process::id().to_string());
    std::fs::create_dir_all(&dir)?;
    Ok(dir.canonicalize()?)
}

/// Compiles the intents and returns the link inputs: the object and the
/// Swift library paths its autolinked libraries resolve from.
pub(super) fn link_inputs(ctx: &CompilationContext, platform: &Platform) -> Result<Vec<String>> {
    let Some(source) = &ctx.app_intents_swift else {
        return Ok(Vec::new());
    };
    let dir = work_dir(ctx)?;
    let swift = dir.join("Intents.swift");
    let protocols = dir.join("protocols.json");
    let object = dir.join("Intents.o");
    std::fs::write(&swift, source)?;
    std::fs::write(&protocols, CONST_PROTOCOLS)?;
    let sysroot = xcrun(platform.sdk, &["--show-sdk-path"])?;
    let swiftc = xcrun(platform.sdk, &["--find", "swiftc"])?;
    let out = Command::new(&swiftc)
        .args([
            "-parse-as-library",
            "-emit-object",
            "-O",
            "-module-name",
            MODULE,
        ])
        .args(["-target", &platform.triple, "-sdk", &sysroot])
        .arg("-emit-const-values-path")
        .arg(dir.join("Intents.swiftconstvalues"))
        .args(["-Xfrontend", "-const-gather-protocols-file", "-Xfrontend"])
        .arg(&protocols)
        .arg(&swift)
        .arg("-o")
        .arg(&object)
        .output()
        .context("run swiftc for the App Intents")?;
    if !out.status.success() {
        return Err(anyhow!(
            "swiftc failed compiling the App Intents:\n{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        ));
    }
    let toolchain = toolchain_dir(&swiftc)?;
    Ok(vec![
        object.display().to_string(),
        format!("-L{sysroot}/usr/lib/swift"),
        format!("-L{}/usr/lib/swift/{}", toolchain.display(), platform.sdk),
    ])
}

/// Writes `Metadata.appintents` into `resources` from the linked `binary`,
/// or removes one an earlier build left there when this build has no intents.
pub(super) fn extract_metadata(
    ctx: &CompilationContext,
    platform: &Platform,
    binary: &Path,
    resources: &Path,
) -> Result<()> {
    let metadata = resources.join("Metadata.appintents");
    if ctx.app_intents_swift.is_none() {
        return match std::fs::remove_dir_all(&metadata) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
            _ => Ok(()),
        };
    }
    let dir = work_dir(ctx)?;
    let sources = dir.join("sources.txt");
    let consts = dir.join("constvalues.txt");
    let none = dir.join("none.txt");
    std::fs::write(
        &sources,
        format!("{}\n", dir.join("Intents.swift").display()),
    )?;
    std::fs::write(
        &consts,
        format!("{}\n", dir.join("Intents.swiftconstvalues").display()),
    )?;
    std::fs::write(&none, "")?;
    let sysroot = xcrun(platform.sdk, &["--show-sdk-path"])?;
    let toolchain = toolchain_dir(&xcrun(platform.sdk, &["--find", "swiftc"])?)?;
    let xcode = Command::new("xcodebuild").arg("-version").output()?;
    let xcode = String::from_utf8_lossy(&xcode.stdout)
        .lines()
        .find_map(|l| l.strip_prefix("Build version ").map(str::to_string))
        .ok_or_else(|| anyhow!("`xcodebuild -version` reports no build version"))?;
    let out = Command::new("xcrun")
        .args(["--sdk", platform.sdk, "appintentsmetadataprocessor"])
        .arg("--output")
        .arg(resources)
        .arg("--toolchain-dir")
        .arg(&toolchain)
        .args(["--module-name", MODULE, "--sdk-root", &sysroot])
        .args([
            "--xcode-version",
            &xcode,
            "--platform-family",
            platform.family,
        ])
        .args(["--deployment-target", platform.deployment])
        .args(["--target-triple", &platform.triple])
        .arg("--binary-file")
        .arg(binary)
        .arg("--source-file-list")
        .arg(&sources)
        .arg("--swift-const-vals-list")
        .arg(&consts)
        .arg("--metadata-file-list")
        .arg(&none)
        .arg("--static-metadata-file-list")
        .arg(&none)
        .args([
            "--deployment-aware-processing",
            "--no-app-shortcuts-localization",
        ])
        .output()
        .context("run appintentsmetadataprocessor")?;
    if !out.status.success() || !metadata.exists() {
        return Err(anyhow!(
            "appintentsmetadataprocessor wrote no Metadata.appintents:\n{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        ));
    }
    std::fs::remove_dir_all(&dir)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tools_ctx(dir: &Path) -> CompilationContext {
        let mut ctx = CompilationContext::new(dir.to_path_buf());
        ctx.cache_dir = dir.join("cache");
        ctx.declares_tools = true;
        ctx
    }

    #[test]
    fn ios_apps_get_intents_only_on_a_macos_host_and_never_as_a_library() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = tools_ctx(dir.path());
        let ios = || source_for_app(&ctx, Some("ios"), "executable");
        assert_eq!(
            ios().is_some(),
            cfg!(all(target_os = "macos", feature = "backend-swiftui"))
        );
        // SAFETY: each test runs in its own process (`panic-abort-tests`).
        unsafe { std::env::set_var("PERRY_EXTRA_LINK_ARGS", "-dynamiclib") };
        assert!(ios().is_none());
    }

    #[test]
    fn a_build_without_intents_removes_stale_metadata() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = tools_ctx(dir.path());
        let stale = dir.path().join("Metadata.appintents");
        std::fs::create_dir_all(&stale).unwrap();
        std::fs::write(stale.join("extract.actionsdata"), "{}").unwrap();
        let platform = Platform {
            sdk: "macosx",
            triple: String::new(),
            family: "macOS",
            deployment: "13.0",
        };
        extract_metadata(&ctx, &platform, &dir.path().join("app"), dir.path()).unwrap();
        assert!(!stale.exists());
        extract_metadata(&ctx, &platform, &dir.path().join("app"), dir.path()).unwrap();
    }
}
