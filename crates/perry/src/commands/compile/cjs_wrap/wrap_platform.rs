//! Target-dependent CommonJS platform and native-watcher resolution.

use super::super::super::package_wildcard::RequirePackages;

pub(super) fn target_node_platform(target: Option<&str>) -> Option<&'static str> {
    if crate::commands::compile::is_windows_target(target) {
        return Some("win32");
    }
    match target {
        Some("linux") | Some("linux-x86_64") | Some("linux-arm64") | Some("linux-aarch64")
        // musl shares node's `process.platform === "linux"` (#4826).
        | Some("linux-musl") | Some("linux-x86_64-musl") | Some("linux-aarch64-musl") => {
            Some("linux")
        }
        Some("macos")
        | Some("ios")
        | Some("ios-simulator")
        | Some("ios-widget")
        | Some("ios-widget-simulator")
        | Some("visionos")
        | Some("visionos-simulator")
        | Some("watchos")
        | Some("watchos-simulator")
        | Some("watchos-widget")
        | Some("watchos-widget-simulator")
        | Some("tvos")
        | Some("tvos-simulator") => Some("darwin"),
        Some(_) => None,
        None => {
            #[cfg(target_os = "windows")]
            {
                Some("win32")
            }
            #[cfg(target_os = "linux")]
            {
                Some("linux")
            }
            #[cfg(any(target_os = "macos", target_os = "ios"))]
            {
                Some("darwin")
            }
            #[cfg(not(any(
                target_os = "windows",
                target_os = "linux",
                target_os = "macos",
                target_os = "ios"
            )))]
            {
                None
            }
        }
    }
}

fn target_node_arch(target: Option<&str>) -> Option<&'static str> {
    match target {
        Some(value) if value.contains("x86_64") || value.contains("x64") => Some("x64"),
        Some(value) if value.contains("aarch64") || value.contains("arm64") => Some("arm64"),
        Some("windows") | Some("linux") | Some("linux-musl") | Some("macos") => host_node_arch(),
        Some(_) => None,
        None => host_node_arch(),
    }
}

fn host_node_arch() -> Option<&'static str> {
    if cfg!(target_arch = "x86_64") {
        Some("x64")
    } else if cfg!(target_arch = "aarch64") {
        Some("arm64")
    } else {
        None
    }
}

/// The registered `@parcel/watcher` facade entry points. They stay native even
/// under an explicit `compilePackages` opt-in, so both the generated import and
/// the generated `require.resolve` identity keep the package specifier instead
/// of resolving it to `watcher.node`. Only `@parcel/watcher` itself gives way,
/// to an approved npm original.
pub(super) fn is_watcher_facade(spec: &str, packages: Option<RequirePackages<'_>>) -> bool {
    perry_hir::is_native_module(spec)
        && (spec.starts_with("@parcel/watcher-")
            || (spec == "@parcel/watcher"
                && !packages.is_some_and(|packages| packages.watcher_original)))
}

/// Fold OpenCode's target-dependent @parcel/watcher sidecar require before
/// the ordinary literal-require extractor runs. Native build targets make
/// process.platform/process.arch/libc constants, so this is the same branch
/// selection Node's package loader would perform at startup.
pub(super) fn fold_parcel_watcher_template_require(
    source: &str,
    target: Option<&str>,
) -> Option<String> {
    let platform = target_node_platform(target)?;
    let arch = target_node_arch(target)?;
    let suffix = if platform == "linux" {
        if target.is_some_and(|value| value.contains("musl")) {
            "-musl"
        } else {
            "-glibc"
        }
    } else {
        ""
    };
    let specifier = format!("@parcel/watcher-{platform}-{arch}{suffix}");
    let template = perry_perex::tooling::Regex::new(
        r#"`@parcel/watcher-\$\{process\.platform\}-\$\{process\.arch\}\$\{process\.platform\s*===\s*[\"']linux[\"']\s*\?\s*`-\$\{libc\s*\|\|\s*[\"']glibc[\"']\}`\s*:\s*[\"'][\"']\}`"#,
    )
    .expect("parcel watcher template regex");
    if !template.is_match(source) {
        return None;
    }
    Some(
        template
            .replace_all(source, format!("\"{specifier}\"").as_str())
            .into_owned(),
    )
}
